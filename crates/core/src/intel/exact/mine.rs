//! A language's own tool that the person named themselves, or their agent: the `[tool]` of a `languages/<name>/language.toml`
//! (`intel::taught`). Nobody here checked it, so its row is held to its hash. What a try passed is kept beside the languages,
//! only that is ever started, and a yes to it is for one repository and for the row as it was then: another row is another
//! question. Nothing in a repository is read for any of it.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::setup::{self, Env, Needs};
use super::tool::{Fetch, Part, Server, lock_at, remove_all};
use super::yes::{allowed, may_by, repositories_at};
use super::{Keeper, Limits, Question, Repository, Says, Shelf, Waiting, tools_dir};
use crate::config::Config;
use crate::intel::deps::plain;
use crate::intel::pack_source::http_get;
use crate::intel::peek::Declaration;
use crate::text::one_line;

/// Beside the languages: the rows that passed.
const KEPT: &str = "tools.toml";
const MOST_KEPT: u64 = 16 << 20;
/// Programs that fetch or install what they run, or run whatever they are told: a hint for the agent that writes the row. No list
/// of names is a wall. That is the person's yes, to all of what is started.
const RUNNERS: [&str; 26] = [
    "npx", "pnpx", "bunx", "uvx", "pipx", "npm", "pnpm", "yarn", "uv", "pip", "pip3", "brew", "docker",
    "podman", "nix", "mise", "asdf", "apt", "sudo", "env", "sh", "bash", "zsh", "fish", "dash", "pwsh",
];
/// The first answer in a sample: it starts, and reads it.
const FIRST: Duration = Duration::from_secs(90);

/// `[tool]`. The fields are those of `servers.toml`, but for what only a tool that this app's makers read can have.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// Of the person's own, by its name, or a path in what is fetched.
    pub program: String,
    #[serde(default)]
    args: Vec<String>,
    /// What it calls the language, where that is another name.
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    also: BTreeMap<String, String>,
    #[serde(default)]
    libraries: Vec<String>,
    #[serde(default)]
    told: Vec<String>,
    #[serde(default)]
    from_disk: bool,
    #[serde(default)]
    init: Option<String>,
    #[serde(default)]
    settings: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    as_person: bool,
    #[serde(default = "two_gigabytes")]
    most_memory_mb: u64,
    #[serde(default)]
    slowest_secs: Option<u64>,
    #[serde(default)]
    parts: Vec<Part>,
    #[serde(default)]
    fetch: BTreeMap<String, Fetch>,
}

fn two_gigabytes() -> u64 {
    2048
}

/// Which row it is, as a question names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mine {
    /// The language, by the name of its folder.
    pub language: String,
    /// The hash of its row.
    pub row: String,
    /// What it starts, on one line: `tally lsp`.
    pub runs: String,
    /// What that is told besides, on one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<String>,
    /// Whatever else its row says, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub besides: Option<String>,
}

impl Mine {
    /// What a yes to it is kept as.
    fn key(&self) -> String {
        format!("{} {}", self.language, self.row)
    }

    /// All that a yes to it is for, each part with what it is.
    pub fn says(&self) -> Vec<(&'static str, &str)> {
        let settings =
            self.settings.iter().map(|settings| ("and gives it these settings:", settings.as_str()));
        let besides = self.besides.iter().map(|besides| ("and it", besides.as_str()));
        [("It starts", self.runs.as_str())].into_iter().chain(settings).chain(besides).collect()
    }
}

/// A person's yes: these rows may run in the repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rows {
    #[serde(flatten)]
    pub repository: Repository,
    /// Each a language and the hash of its row.
    pub tools: Vec<String>,
}

/// A row that passed.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    title: String,
    tool: toml::Value,
}

impl Row {
    /// Why it is no row that may be used, and what to write instead.
    pub fn check(&self) -> Result<()> {
        let is_inside = |path: &str| {
            !path.is_empty() && Path::new(path).components().all(|part| matches!(part, Component::Normal(_)))
        };
        if self.fetch.is_empty() {
            ensure!(
                !self.program.is_empty()
                    && !self.program.contains(['/', '\\'])
                    && !self.program.contains(char::is_whitespace),
                "`program` is a program that the person has, by its name alone, as \"tally\". What it is started with goes in \
                 `args`"
            );
            ensure!(
                !RUNNERS.contains(&self.program.as_str()),
                "{} runs, fetches or installs another program. Name the tool itself, or fetch it by its hash with [tool.fetch.any]",
                self.program
            );
            ensure!(
                self.parts.is_empty(),
                "`parts` are of what is fetched: they need a [tool.fetch.any] with its `sha256`"
            );
        } else {
            ensure!(
                is_inside(&self.program),
                "`program` is the path of the program in what is fetched, as \"bin/tool\""
            );
        }
        for part in self.parts.iter().chain(self.fetch.values().flat_map(|fetch| &fetch.parts)) {
            ensure!(part.url.starts_with("https://"), "{}: only https is fetched", part.url);
            // It stands in the question, where it is to read as one address.
            ensure!(
                part.url.chars().all(|c| c.is_ascii_graphic()),
                "{}: write it without spaces, each odd sign as %20 is",
                part.url
            );
            ensure!(
                is_hash(&part.sha256),
                "{}: write the sha256 of the file, 64 letters and digits",
                part.url
            );
            for path in [&part.into, &part.under].into_iter().filter(|path| !path.is_empty()) {
                ensure!(is_inside(path), "`{path}` leads out of its folder");
            }
        }
        for fetch in self.fetch.values() {
            ensure!(
                is_hash(&fetch.sha256),
                "`sha256` of a [tool.fetch…] is of all that is in its folder, 64 letters and digits"
            );
        }
        for (what, said) in [("init", &self.init), ("settings", &self.settings)] {
            if let Some(Err(e)) = said.as_deref().map(serde_json::from_str::<serde_json::Value>) {
                bail!("`{what}` is no JSON: {e}");
            }
        }
        Ok(())
    }

    /// The hash of all that is fetched for this computer.
    fn fetched(&self) -> Option<String> {
        let parts: Vec<&str> = self.parts.iter().map(|part| part.sha256.as_str()).collect();
        let all = self.fetch.iter().map(|(system, fetch)| format!("{system} {}", fetch.sha256));
        let all: Vec<String> = all.collect();
        let is_any = !all.is_empty();
        is_any.then(|| crate::text::sha256(format!("{}\n{}", all.join("\n"), parts.join("\n"))))
    }

    /// `MODE=fast bin/tool lsp, fetched from example.org`
    fn runs(&self) -> String {
        let env = self.env.iter().map(|(name, value)| format!("{}={}", word(name), word(value)));
        let program = env.chain([word(&self.program)]).chain(self.args.iter().map(|arg| word(arg)));
        let program = one_line(&program.collect::<Vec<_>>().join(" "));
        let parts = self.parts.iter().chain(self.fetch.values().flat_map(|fetch| &fetch.parts));
        let host = |part: &Part| Some(one_line(part.url.strip_prefix("https://")?.split('/').next()?));
        let mut hosts: Vec<String> = parts.filter_map(host).collect();
        hosts.sort();
        hosts.dedup();
        match hosts.is_empty() {
            true => program,
            false => format!("{program}, fetched from {}", crate::text::some(&hosts, usize::MAX)),
        }
    }
}

impl Row {
    /// What a question has to say of it beside what is started and told.
    fn besides(&self) -> Option<String> {
        // Each by its name, so that a new one is not left out. The first are in `runs` and `settings`.
        let Row {
            program: _,
            args: _,
            env: _,
            init: _,
            settings: _,
            parts,
            fetch,
            language,
            also,
            libraries,
            told,
            from_disk,
            as_person,
            most_memory_mb,
            slowest_secs,
        } = self;
        let mut out = Vec::new();
        out.extend(
            (*as_person && !fetch.is_empty())
                .then(|| "runs with your own home, settings and programs".into()),
        );
        out.extend(language.as_ref().map(|language| format!("calls the language {}", word(language))));
        out.extend(also.iter().map(|(ending, is)| format!("reads .{} as {}", word(ending), word(is))));
        let all = |names: &[String]| names.iter().map(|name| word(name)).collect::<Vec<_>>().join(", ");
        out.extend((!told.is_empty()).then(|| format!("is told when these change: {}", all(told))));
        out.extend(
            (!libraries.is_empty()).then(|| format!("starts again when these change: {}", all(libraries))),
        );
        out.extend(from_disk.then(|| "is not asked about a file that only a commit has".into()));
        let is_usual = *most_memory_mb == two_gigabytes();
        out.extend((!is_usual).then(|| format!("may take {most_memory_mb} MB of memory")));
        out.extend(slowest_secs.map(|secs| format!("may take {secs} seconds to answer")));
        // What else a part says decides only what is in the folder, and the hash is of all of that.
        for (system, Fetch { sha256, words, parts: own }) in fetch {
            let urls: Vec<&str> = parts.iter().chain(own).map(|part| part.url.as_str()).collect();
            out.push(format!(
                "is made for {} of {}, held to the sha256 {sha256}",
                word(system),
                urls.join(", ")
            ));
            out.extend(
                words.iter().map(|(name, is)| format!("reads {{{}}} there as {}", word(name), word(is))),
            );
        }
        (!out.is_empty()).then(|| one_line(&out.join("; ")))
    }
}

/// Two words are not to read as one, nor one as two.
fn word(said: &str) -> String {
    match said.is_empty() || said.contains(|c: char| c.is_whitespace() || "'\"".contains(c)) {
        true => crate::text::shell_word(said),
        false => said.to_string(),
    }
}

/// As the tool gets it: the same value written in another way is no other.
fn told(what: &str, said: Option<&String>) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(said?).ok()?;
    Some(format!("{what} {}", one_line(&value.to_string())))
}

fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

impl Kept {
    /// The tool that it is for `language`.
    fn server(&self, language: &str) -> Result<Server> {
        let text = toml::to_string(&self.tool)?;
        let row: Row = toml::from_str(&text)?;
        row.check()?;
        let of = Sha256::digest(format!("{language}\n{}\n{text}", self.title));
        let hash = crate::text::hex(&of);
        let runs = row.runs();
        let settings = [told("init", row.init.as_ref()), told("settings", row.settings.as_ref())];
        let settings: Vec<String> = settings.into_iter().flatten().collect();
        let settings = (!settings.is_empty()).then(|| settings.join(", "));
        let besides = row.besides();
        let is_theirs = row.fetch.is_empty();
        let own = || Needs {
            title: row.program.clone(),
            program: row.program.clone(),
            args: Vec::new(),
            env: BTreeMap::new(),
            project: Vec::new(),
            names: None,
            kept: None,
            also: None,
        };
        let needs = is_theirs.then(own);
        let mut server = Server {
            name: format!("own-{language}-{}", &hash[..12]),
            title: one_line(&self.title),
            // Of what is fetched, so that another word in the row does not fetch it again.
            version: row.fetched().map_or_else(|| "1".into(), |hash| hash[..12].to_string()),
            languages: BTreeMap::from([(
                language.to_string(),
                row.language.unwrap_or_else(|| language.to_string()),
            )]),
            also: row.also,
            libraries: row.libraries,
            told: row.told,
            from_disk: row.from_disk,
            args: row.args,
            init: row.init,
            settings: row.settings,
            as_person: row.as_person || is_theirs,
            env: row.env,
            needs,
            most_memory_mb: row.most_memory_mb,
            slowest_secs: row.slowest_secs,
            parts: row.parts,
            fetch: row.fetch,
            mine: Some(Mine { language: language.to_string(), row: hash, runs, settings, besides }),
            ..Server::nothing(&row.program)
        };
        super::tool::never_installs(&mut server);
        Ok(server)
    }
}

fn rows(languages: &Path) -> BTreeMap<String, Kept> {
    let text = plain::bytes(&languages.join(KEPT), true, MOST_KEPT).map(String::from_utf8);
    let Some(Ok(text)) = text else { return BTreeMap::new() };
    toml::from_str(&text).unwrap_or_else(|e| {
        tracing::warn!(target: "murdock::intel", "{KEPT}: {}", e.message());
        BTreeMap::new()
    })
}

fn here() -> Option<PathBuf> {
    crate::intel::taught::folder()
}

/// The person's own tool for `language`, as it passed.
pub(super) fn of(language: &str) -> Option<Server> {
    let kept = rows(&here()?).remove(language)?;
    kept.server(language).inspect_err(|e| tracing::warn!(target: "murdock::intel", "{language}: {e:#}")).ok()
}

/// All of them that passed, by the languages in `languages`.
pub fn all_in(languages: &Path) -> Vec<Mine> {
    let of = |(name, kept): (String, Kept)| kept.server(&name).ok()?.mine;
    rows(languages).into_iter().filter_map(of).collect()
}

pub(super) fn servers() -> Vec<Server> {
    let all = here().map(|languages| rows(&languages)).unwrap_or_default();
    all.into_iter().filter_map(|(name, kept)| kept.server(&name).ok()).collect()
}

/// Which row `tool` is, whether or not it passed.
pub fn which(language: &str, title: &str, tool: &toml::Value) -> Result<Mine> {
    let kept = Kept { title: title.into(), tool: tool.clone() };
    kept.server(language)?.mine.context("it is a person's own")
}

/// Whether a person said yes to this row for the repository at `root`, and for each one it lies in. Their yes to the tools
/// of those repositories is asked apart (`may`).
pub(super) fn may(root: &Path, mine: &Mine) -> bool {
    // Another program may have taken the row out or put another in its place.
    if of(&mine.language).and_then(|server| server.mine).as_ref() != Some(mine) {
        return false;
    }
    let yeses = Config::load().map(|cfg| cfg.runs_own_tools).unwrap_or_default();
    let has_it =
        |at: &Repository| yeses.iter().any(|yes| yes.repository == *at && yes.tools.contains(&mine.key()));
    let all = repositories_at(root);
    !all.is_empty() && all.iter().all(has_it)
}

/// The person's own tools for the languages of the checkout at `root`, each with whether it may run there.
pub fn mine_in(root: &Path) -> Vec<(Mine, bool)> {
    let all = here().map(|languages| all_in(&languages)).unwrap_or_default();
    if all.is_empty() {
        return Vec::new();
    }
    let files = crate::intel::lang::repo_files(root);
    let lang = |path: &String| crate::intel::Lang::of_path_in(root, path).map(crate::intel::Lang::name);
    let languages: std::collections::BTreeSet<&str> = files.iter().filter_map(lang).collect();
    let may_any = may_by(root, &allowed());
    let of = all.into_iter().filter(|mine| languages.contains(mine.language.as_str()));
    of.map(|mine| (mine.clone(), may_any && may(root, &mine))).collect()
}

/// The person's own tools that may run in the repository at `root`, as far as the yeses to their rows go.
pub fn servers_by_a_yes(root: &Path) -> Vec<Server> {
    let is_allowed = |server: &Server| server.mine.as_ref().is_some_and(|mine| may(root, mine));
    servers().into_iter().filter(is_allowed).collect()
}

/// Keeps the yes of `yes::allow` for these rows too, which the question named. Only what a person pressed or typed may call it.
pub fn allow_mine(root: &Path, around: &[String], mine: &[Mine]) -> Result<Repository> {
    // Without the other, which comes after, none of them runs.
    let is_named = |(n, at): &(usize, Repository)| *n == 0 || around.contains(&at.name());
    for (_, repository) in repositories_at(root).into_iter().enumerate().filter(is_named) {
        for one in mine {
            Config::write_runs_own_tool(&repository, Some((&one.language, &one.key())))?;
        }
    }
    super::yes::allow(root, around)
}

/// Clicks a sample, which is the person's own and holds nobody's project, so that no yes is asked for.
pub struct Tries {
    keeper: Keeper,
    pub mine: Mine,
}

struct Sample {
    tools: PathBuf,
}

impl Shelf for Sample {
    fn folder(&self, server: &Server) -> Result<PathBuf> {
        server.checked(&self.tools)
    }

    fn is_here(&self, server: &Server) -> bool {
        server.is_here(&self.tools)
    }

    fn may(&self, _: &Path) -> bool {
        true
    }

    fn may_mine(&self, _: &Mine, _: &Path) -> bool {
        true
    }

    fn theirs(&self, root: &Path) -> Env {
        setup::theirs(root, false)
    }
}

impl Tries {
    /// Fetches it where it is to be fetched. `cache` goes with the try.
    pub fn new(language: &str, title: &str, tool: &toml::Value, cache: &Path) -> Result<Tries> {
        let server = Kept { title: title.into(), tool: tool.clone() }.server(language)?;
        let mine = server.mine.clone().context("it is a person's own")?;
        let tools = tools_dir().context("no folder to keep a tool in")?;
        if !server.is_here(&tools) {
            server.bring(&tools, &http_get, None)?;
        }
        super::look_after();
        let keeper = Keeper::new(vec![server], Sample { tools }, cache.to_path_buf(), Limits::default());
        Ok(Tries { keeper, mine })
    }

    /// Where it says that the name is declared, or why it says nothing.
    pub fn look_up(&self, question: Question) -> Result<Vec<Declaration>, String> {
        let waiting = self.keeper.ask(question).ok_or("it was not asked")?;
        let over = |says: Says| says.is_over().unwrap_or_else(|| "it gives no answer".into());
        match Waiting::answer(&waiting, FIRST) {
            Some(answer) => answer.map_err(over),
            None => Err(waiting
                .says()
                .map_or_else(|| format!("it gave no answer in {} seconds", FIRST.as_secs()), over)),
        }
    }
}

/// How a try of a row went.
pub struct Went<'a> {
    pub title: &'a str,
    pub tool: &'a toml::Value,
    pub passed: bool,
}

/// Keeps the row of a language that passed, or takes the one away that is there. What was fetched for another row goes, but not
/// what one that failed had: it is tried again.
pub fn keep(languages: &Path, language: &str, went: Option<Went>) -> Result<()> {
    let _alone = lock_at(&languages.join(format!(".{KEPT}.lock")))?;
    _alone.lock()?;
    let mut all = rows(languages);
    let was = all.remove(language);
    let kept = went.as_ref().map(|went| Kept { title: went.title.into(), tool: went.tool.clone() });
    let is_new = went.is_some_and(|went| went.passed);
    all.extend(kept.clone().filter(|_| is_new).map(|kept| (language.to_string(), kept)));
    if was.is_some() || is_new {
        crate::remote::write_private(&languages.join(KEPT), &toml::to_string(&all)?)?;
    }
    let server = |kept: Kept| kept.server(language).ok();
    let (was, tried) = (was.and_then(server), kept.and_then(server));
    let now = tried.as_ref().filter(|_| is_new);
    let mut gone = tools_dir().map(|tools| others(&tools, language, tried.as_ref())).unwrap_or_default();
    if let Some(was) = was.filter(|was| now.is_none_or(|now| now.name != was.name)) {
        if let Some(ours) = super::ours() {
            ours.end_every(&was.name);
        }
        gone.extend(super::yes::kept_of(&was));
    }
    for folder in gone {
        if let Err(e) = remove_all(&folder) {
            tracing::info!(target: "murdock::intel", "{} stays for now: {e}", folder.display());
        }
    }
    Ok(())
}

/// What was fetched for `language` that `server` does not run.
fn others(tools: &Path, language: &str, server: Option<&Server>) -> Vec<PathBuf> {
    let its = server.map(|server| server.folder(tools));
    let is_one = |at: &PathBuf| {
        let name = at.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let hash = name.strip_prefix("own-").and_then(|name| name.strip_prefix(language)?.strip_prefix('-'));
        hash.is_some_and(|hash| hash.len() == 12 && hash.chars().all(|c| c.is_ascii_hexdigit()))
    };
    let all = std::fs::read_dir(tools).into_iter().flatten().flatten().map(|entry| entry.path());
    all.filter(|at| is_one(at) && Some(at) != its.as_ref()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://example.org/tool";

    fn server(sha256: &str, args: &str) -> Server {
        let of = |bytes: &[u8]| crate::text::sha256(bytes);
        let text = format!(
            "program = 'bin'\nargs = ['{args}']\n[fetch.any]\nsha256 = '{sha256}'\n\
             parts = [{{ url = '{URL}', sha256 = '{}', bytes = 4, plain = true, into = 'bin' }}]\n",
            of(b"tool")
        );
        Kept { title: "Tally".into(), tool: toml::from_str(&text).unwrap() }.server("tally").unwrap()
    }

    fn bring(server: &Server, tools: &Path, bytes: &'static [u8]) -> Result<()> {
        server.bring(tools, &|url: &str| Ok((url == URL).then(|| bytes.to_vec())), None)
    }

    fn mine(rest: &str) -> Mine {
        which("tally", "Tally", &toml::from_str(&format!("program = 'tally'\n{rest}")).unwrap()).unwrap()
    }

    #[test]
    fn a_question_shows_all_of_a_row_and_no_sign_that_hides() {
        let said = |rest: &str| -> Vec<String> {
            mine(rest).says().iter().map(|(what, is)| format!("{what} {is}")).collect()
        };
        assert_eq!(said("args = ['lsp']")[0], "It starts tally lsp");
        // Text that turns, hides or begins a new line, in each field that is shown.
        for sign in ['\u{202e}', '\u{2066}', '\u{200b}', '\u{2028}', '\u{feff}', '\u{1b}', '\n', '\t'] {
            let text = format!("a{sign}b");
            let json = serde_json::json!({ "a": &text }).to_string();
            let row = serde_json::json!({
                "program": "tally", "language": text, "told": [text], "args": [text], "env": { "MODE": text },
                "init": json, "settings": json,
            });
            let row = toml::Value::try_from(row).unwrap();
            let all: String = which("tally", &text, &row).unwrap().says().iter().map(|(_, is)| *is).collect();
            assert!(
                !all.contains(sign) && all.contains("tally") && all.matches('b').count() >= 6,
                "{sign:?}: {all:?}"
            );
        }
        // Rows that are not the same never read the same.
        let init = |path: &str| format!("init = '{{\"server\": {{\"path\": \"{path}\"}}}}'");
        let rows = [
            "args = ['a b']".into(),
            "args = ['a', 'b']".into(),
            "args = ['a', 'b', '']".into(),
            "args = ['b']\nenv = { A = '1 a' }".into(),
            init("/one"),
            init("/two"),
            init("/one").replace("init", "settings"),
            "most_memory_mb = 9".into(),
            "slowest_secs = 9".into(),
            "from_disk = true".into(),
            "language = 'other'".into(),
            "also = { a = 'b' }".into(),
            "told = ['a']".into(),
            "libraries = ['a']".into(),
        ];
        let mut all: Vec<String> = rows.iter().map(|row| said(row).join("\n")).collect();
        let settings = "and gives it these settings: init {\"server\":{\"path\":\"/one\"}}";
        assert!(all[4].contains(settings), "{}", all[4]);
        all.sort();
        all.dedup();
        assert_eq!(all.len(), rows.len());
    }

    #[test]
    fn what_a_row_fetches_is_held_to_its_hashes_and_the_right_one_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let guess = server(&"0".repeat(64), "lsp");
        let says = format!("{:#}", bring(&guess, dir.path(), b"tool").unwrap_err());
        let right = says.rsplit(' ').next().unwrap();
        assert!(is_hash(right) && says.contains("its row says"), "{says}");
        assert!(!guess.is_here(dir.path()));

        let row = server(right, "lsp");
        let says = format!("{:#}", bring(&row, dir.path(), b"another").unwrap_err());
        assert!(says.contains("what example.org sent is not the file its row says"), "{says}");
        assert!(!row.is_here(dir.path()));
        bring(&row, dir.path(), b"tool").unwrap();
        assert_eq!(row.checked(dir.path()).unwrap(), row.folder(dir.path()));
        let mine = row.mine.as_ref().unwrap();
        assert_eq!(mine.runs, "bin lsp, fetched from example.org");
        let held = format!("is made for any of {URL}, held to the sha256 {right}");
        assert_eq!(mine.besides.as_ref(), Some(&held));

        let locks = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name());
        let locks: Vec<_> = locks.filter(|name| name.to_string_lossy().starts_with('.')).collect();
        assert_eq!(locks, [".own.lock"], "one for all rows");

        // Another word in the row is another row, and the same files.
        let other = server(right, "serve");
        assert_ne!(other.name, row.name);
        assert!(other.is_here(dir.path()));
        assert_eq!(others(dir.path(), "tally", Some(&other)), [] as [PathBuf; 0]);
        assert_eq!(others(dir.path(), "tally", None), [row.folder(dir.path())]);

        std::fs::write(row.folder(dir.path()).join("bin"), "changed").unwrap();
        assert!(row.checked(dir.path()).is_err());
    }
}
