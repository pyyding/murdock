//! Which languages the picked repositories are written in, and which of them can be coloured now.
//!
//! One answer, `Ready`, read by the window and by `packs status`: each language is here, being fetched, failed with a
//! reason, or known and without a parser, and so is each tool that says where a name is declared (`intel::exact`). `catch_up` gets what is missing: it looks at every repository, a few at a
//! time, and fetches a few languages at a time, each once however many ask for it.
//!
//! What is under way and what failed is kept in files, not in memory, so that the window, the command line and a
//! second window say the same. A language is being fetched while somebody holds its lock, so a program that dies
//! leaves nothing behind that says it still is.

use crate::now;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::deps::{library, plain};
use super::exact::{self, Server, Stands};
use super::lang::{self, Lang, Unmet};
use super::listed;
use super::pack;
use super::pack_source::{self as source, Entry, Trouble, What};
use super::peek::How;
use super::taught;
use crate::config::Config;
use crate::session::repositories::Place;

/// What is there for the picked repositories, and what is not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Ready {
    /// Whether what is missing is fetched without asking (`[ui] auto_packs`).
    pub auto: bool,
    /// Every language a file of theirs is in and that is here or can be fetched, the one with most files first.
    pub languages: Vec<Language>,
    /// Languages that are known and that nothing here can read: their files stay plain.
    pub without: Vec<Plain>,
    /// The languages' own tools that read files of the ones a person said yes for.
    pub tools: Vec<Tool>,
    /// Repositories that a person said yes for and whose clone is none of `repositories`: hidden, taken off or gone.
    pub elsewhere: Vec<exact::Repository>,
    /// The names of libraries that a person lets their registry be told, by repository.
    pub tells: Vec<library::Told>,
    pub repositories: Vec<Looked>,
    /// The fetched list of languages, where there is one to fetch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<TheList>,
    /// Versions a repository asks for in its own `packs.toml` that are not here. Never fetched without asking.
    pub pins: Vec<Pin>,
    /// The languages that the person had taught (`intel::taught`).
    pub taught: Vec<taught::Row>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Language {
    pub name: String,
    pub files: usize,
    pub repositories: Vec<String>,
    #[serde(flatten)]
    pub state: State,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tool {
    pub name: String,
    pub title: String,
    pub version: String,
    pub files: usize,
    pub repositories: Vec<String>,
    #[serde(flatten)]
    pub state: State,
    /// Why it gave no answers the last time, where it is here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    Here,
    Fetching,
    /// `offline`: nothing answered. It is tried again by itself either way.
    Failed {
        why: String,
        offline: bool,
    },
    /// Not fetched without asking: a person removed it, or it hung.
    KeptOut {
        why: String,
    },
    /// Not fetched, since what it needs of the person's own is not on the computer.
    Lacks {
        why: String,
    },
    /// Not here, and nobody is getting it: a moment before it is fetched, or `Ready::auto` is off.
    Missing,
}

/// The fetched list of languages (`intel::listed`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TheList {
    /// Of the one that is read, 0 for none.
    pub number: u64,
    /// `Failed` also where an older one is read meanwhile.
    #[serde(flatten)]
    pub state: State,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plain {
    pub name: String,
    pub files: usize,
    pub repositories: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Looked {
    pub repository: String,
    #[serde(flatten)]
    pub look: Look,
    /// How well a name in it can be looked up, by what its files are in, the most files first.
    pub code: Vec<Code>,
    /// Whether a person said yes to the languages' own tools for its clone. None without one.
    pub runs_tools: Option<bool>,
    /// The repositories that the clone lies in, by name: a yes for it is one for them too.
    pub inside: Vec<String>,
    /// What those tools need of the person's own and is not on the computer, and why one gave no answers, a sentence for each.
    pub lacks: Vec<String>,
    /// The same in one line, as the window and the terminal say it. None while nobody knows what is in it.
    pub says: Option<String>,
}

/// The files of one language in a repository, and how a click on a name in them is answered now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Code {
    /// The language as people write it, or the ending of files that nobody knows: `.tly`.
    pub name: String,
    pub files: usize,
    /// None without a clone: there is nothing to look a name up in.
    pub how: Option<How>,
    /// Its files hold no names that code calls, as its pack says: Markdown, JSON.
    pub is_plain: bool,
}

/// "Java exact · Kotlin by name · SQL and YAML by word", first what most files are in.
fn in_a_line(code: &[Code], is_cloned: bool) -> String {
    if code.is_empty() {
        return "No code yet".to_string();
    }
    // They are in nearly every repository, and told only where there is nothing else.
    let is_all_plain = code.iter().all(|c| c.is_plain);
    let named = |how: Option<How>| {
        let of = code.iter().filter(|c| c.how == how && (is_all_plain || !c.is_plain));
        let (names, files): (Vec<String>, Vec<usize>) = of.map(|c| (c.name.clone(), c.files)).unzip();
        (crate::text::some(&names, NAMED), files.iter().sum::<usize>())
    };
    if !is_cloned {
        return format!("{} · clone it to look names up", named(None).0);
    }
    let each = [How::Exact, How::Ready, How::ByName, How::ByWord].map(|how| (named(Some(how)), how.label()));
    let mut each: Vec<_> = each.into_iter().filter(|((_, files), _)| *files > 0).collect();
    each.sort_by_key(|((_, files), _)| std::cmp::Reverse(*files));
    let each: Vec<String> = each.into_iter().map(|((names, _), how)| format!("{names} {how}")).collect();
    each.join(" · ")
}

/// Languages named for each of the three before the rest is counted.
const NAMED: usize = 3;

/// Whether the files of a repository are known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "look", rename_all = "snake_case")]
pub enum Look {
    Known {
        files: usize,
    },
    Looking,
    /// There is no clone here, and its host did not say what is in it. Its first change will.
    Unknown {
        why: String,
        offline: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pin {
    pub repository: String,
    pub language: String,
    pub version: String,
}

/// A language's name as people write it, where a pack's name is not that already.
pub fn written(name: &str) -> String {
    if let Some(listed) = source::known(name).and_then(|e| e.listed.as_ref()) {
        return listed.title.clone();
    }
    if let Some(title) = Lang::named(name).and_then(|lang| lang.pack().manifest.source.get("title")) {
        return title.clone();
    }
    let known = match name {
        "bash" => "Bash",
        "cpp" => "C++",
        "csharp" => "C#",
        "css" => "CSS",
        "html" => "HTML",
        "javascript" => "JavaScript",
        "json" => "JSON",
        "objc" => "Objective-C",
        "php" => "PHP",
        "proto" => "Protocol Buffers",
        "scss" => "SCSS",
        "toml" => "TOML",
        "tsx" => "TSX",
        "typescript" => "TypeScript",
        "xml" => "XML",
        "yaml" => "YAML",
        _ => return crate::text::capital(name),
    };
    known.to_string()
}

impl Ready {
    fn states(&self) -> impl Iterator<Item = &State> {
        let named = self.languages.iter().map(|l| &l.state).chain(self.tools.iter().map(|t| &t.state));
        named.chain(self.list.iter().map(|l| &l.state))
    }

    /// Something is on its way.
    pub fn busy(&self) -> bool {
        self.states().any(|s| *s == State::Fetching)
            || self.repositories.iter().any(|r| r.look == Look::Looking)
    }

    /// Something failed that is to be tried again.
    pub fn failed(&self) -> bool {
        self.states().any(|s| matches!(s, State::Failed { .. }))
            || self.repositories.iter().any(|r| matches!(r.look, Look::Unknown { .. }))
    }

    /// Its files are plain now, and it is tried again.
    pub fn waits_for(&self, name: &str) -> bool {
        let state = self.of(name).map(|l| &l.state);
        self.auto && matches!(state, Some(State::Failed { .. } | State::Fetching))
    }

    /// Every repository was looked at, and nothing that is fetched without asking is left.
    pub fn complete(&self) -> bool {
        self.states().all(|s| matches!(s, State::Here | State::KeptOut { .. } | State::Lacks { .. }))
            && self.repositories.iter().all(|r| matches!(r.look, Look::Known { .. }))
    }

    pub fn of(&self, name: &str) -> Option<&Language> {
        self.languages.iter().find(|l| l.name == name)
    }
}

/// A repository somebody picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picked {
    pub name: String,
    pub at: At,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    Clone(PathBuf),
    /// No clone here: where git reads it.
    Host(String),
}

/// Whose languages are wanted.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub auto: bool,
    pub repositories: Vec<Picked>,
    /// Languages of an opened change, with how many of its files: they may be in no picked repository's trunk.
    pub also: BTreeMap<String, usize>,
    /// The repositories a person lets the languages' own tools run for.
    pub yeses: Vec<exact::Repository>,
    /// What else they said yes to, which is only shown.
    pub tells: Vec<library::Told>,
    /// Checkouts where a name was clicked in a language, which may be in no file on disk: a pull request brings it.
    pub clicked: BTreeSet<(PathBuf, String)>,
}

/// A tool that may run, and the repositories that is for.
struct For<'a> {
    server: &'a Server,
    /// How many files of theirs it reads.
    files: usize,
    names: Vec<String>,
    /// A checkout of each.
    roots: Vec<PathBuf>,
}

impl Wanted {
    /// Every repository whose tools may run, by its name and with a checkout. A yes may be for one that is not picked.
    fn may_run(&self) -> Vec<(exact::Repository, String, PathBuf)> {
        let mut all = Vec::new();
        for repo in &self.repositories {
            if let At::Clone(root) = &repo.at
                && exact::may_by(root, &self.yeses)
                && let Some(yes) = exact::repository_of(root)
            {
                all.push((yes, repo.name.clone(), root.clone()));
            }
        }
        for one in &self.yeses {
            if !all.iter().any(|(r, ..)| r == one)
                && let Some(folder) = one.a_checkout(&self.yeses)
                && exact::may_by(&folder, &self.yeses)
            {
                all.push((one.clone(), one.name(), folder));
            }
        }
        all
    }

    fn tools<'a>(&'a self, shelf: &'a Shelf) -> Vec<For<'a>> {
        let none = |server| For { server, files: 0, names: Vec::new(), roots: Vec::new() };
        let mut all: Vec<_> = shelf.servers.iter().map(none).collect();
        // For those the person's own is asked, and none of these.
        let own = exact::all_in(&shelf.taught);
        let is_own = |language: &str| own.iter().any(|mine| mine.language == language);
        for (yes, name, root) in self.may_run() {
            let files = sorted(&clone_files(&root), Some(&root));
            let clicked =
                self.clicked.iter().filter(|(at, _)| exact::repository_of(at).as_ref() == Some(&yes));
            let clicked: Vec<&str> = clicked.map(|(_, language)| language.as_str()).collect();
            // Nor where the computer has one already, until that failed there.
            let programs = (shelf.programs)(&root);
            let mut there: BTreeMap<String, bool> = BTreeMap::new();
            let mut is_there = |language: &str| {
                let looks = || {
                    let theirs = programs.there(language);
                    let failed = exact::stood(&root, language).map(|stood| stood.failed).unwrap_or_default();
                    theirs.iter().any(|server| !failed.contains_key(&server.name))
                };
                *there.entry(language.to_string()).or_insert_with(looks)
            };
            for tool in &mut all {
                let mut reads = |language: &str| {
                    tool.server.languages.contains_key(language) && !is_own(language) && !is_there(language)
                };
                let its = files.iter().filter(|(by, _)| by.language().is_some_and(&mut reads));
                let its: usize = its.map(|(_, n)| n).sum();
                if its > 0 || clicked.iter().any(|language| reads(language)) {
                    tool.files += its;
                    tool.names.push(name.clone());
                    tool.roots.push(root.clone());
                }
            }
        }
        all.retain(|tool| !tool.roots.is_empty());
        all
    }

    /// Every repository on the list, as `cfg` has it.
    pub fn of(cfg: &Config) -> Wanted {
        let all = crate::session::repositories::repositories(cfg);
        let picked = all.into_iter().filter(|l| l.place != Place::Hidden).filter_map(|l| {
            let at = match l.path {
                Some(path) => At::Clone(path),
                None if l.repo.is_local() => return None,
                None => At::Host(crate::session::address(cfg, &l.repo)),
            };
            Some(Picked { name: l.repo.full_name(), at })
        });
        Wanted {
            auto: cfg.ui.auto_packs(),
            repositories: picked.collect(),
            yeses: exact::given(cfg),
            tells: cfg.tells_names.clone(),
            ..Wanted::default()
        }
    }
}

/// What this asks of the world, so that the rules are tested without one.
pub trait Net: Sync {
    fn get(&self, url: &str) -> Result<Option<Vec<u8>>>;
    /// The same, for a file that takes minutes on a slow line.
    fn get_large(&self, url: &str) -> Result<Option<Vec<u8>>> {
        self.get(url)
    }
    /// Whether github.com can be reached now.
    fn reaches(&self) -> bool;
    /// The files of the repository at `address`. `into` is a folder for this call alone.
    fn files(&self, address: &str, into: &Path) -> Result<Vec<String>>;
}

pub struct Online;

impl Net for Online {
    fn get(&self, url: &str) -> Result<Option<Vec<u8>>> {
        source::http_get(url)
    }

    fn get_large(&self, url: &str) -> Result<Option<Vec<u8>>> {
        source::http_get_within(url, Duration::from_secs(900), 128 * 1024 * 1024)
    }

    fn reaches(&self) -> bool {
        use std::net::{TcpStream, ToSocketAddrs};
        let made_up = std::env::var(source::HOST_ENV).ok();
        let host = made_up.as_deref().and_then(|h| h.strip_prefix("http://")).unwrap_or("github.com:443");
        let within = Duration::from_secs(3);
        host.to_socket_addrs()
            .is_ok_and(|mut all| all.any(|a| TcpStream::connect_timeout(&a, within).is_ok()))
    }

    fn files(&self, address: &str, into: &Path) -> Result<Vec<String>> {
        crate::git::Git::trunk_files_of(address, into)
    }
}

/// Whether this run may download by itself: a test and the fake host ask nobody, unless a server of their own is named.
pub fn may_download() -> bool {
    !crate::brand::rehearsed() || std::env::var_os(source::HOST_ENV).is_some()
}

/// Where the packs are, and what is noted about those that are not.
#[derive(Debug, Clone)]
pub struct Shelf {
    packs: PathBuf,
    /// Where the person's own languages are written.
    taught: PathBuf,
    notes: PathBuf,
    tools: PathBuf,
    servers: Vec<Server>,
    /// The person's own programs, for the project at a folder.
    programs: fn(&Path) -> exact::Programs,
}

impl Shelf {
    pub fn here() -> Option<Shelf> {
        Some(Shelf {
            packs: pack::installed_dir()?,
            taught: taught::folder()?,
            notes: crate::brand::cache_dir()?.join("languages"),
            tools: exact::tools_dir()?,
            servers: exact::servers().to_vec(),
            programs: exact::Programs::known,
        })
    }

    /// The same, for other tools.
    pub fn with_tools(self, servers: Vec<Server>) -> Shelf {
        Shelf { servers, ..self }
    }

    /// What the notes and the lock of a tool are called: a language may have its name.
    fn tool(server: &Server) -> String {
        format!("tool-{}", server.name)
    }

    fn note(&self, name: &str) -> PathBuf {
        self.notes.join(format!("{name}.failed"))
    }

    fn lock(&self, name: &str) -> PathBuf {
        self.notes.join(format!("{name}.lock"))
    }

    /// Where it is kept what the last look at a tool's toolchain said, for the clone that `root` is of.
    fn look(&self, server: &Server, root: &Path) -> Option<PathBuf> {
        let clone = exact::repository_of(root)?.clone;
        let clone = crate::text::sha256(clone.as_os_str().as_encoded_bytes());
        Some(self.notes.join(format!("{}-{}.look", Self::tool(server), &clone[..16])))
    }

    /// Why a tool cannot run for the project at `root`, where the last look said so.
    pub fn lacks(&self, server: &Server, root: &Path) -> Option<String> {
        server.needs.as_ref()?;
        read_json::<Toolchain>(&self.look(server, root)?)?.lacks
    }

    /// What a look at its toolchain said.
    pub fn looked(&self, server: &Server, root: &Path, found: &exact::Found) {
        if let Some(path) = self.look(server, root) {
            write_json(&path, &Toolchain { lacks: found.as_ref().err().cloned() });
        }
    }

    fn listing(address: &str) -> String {
        format!("at-{}", &crate::text::sha256(address)[..16])
    }

    fn listed(&self, address: &str) -> Option<Listing> {
        read_json(&self.notes.join(format!("{}.json", Self::listing(address))))
    }
}

pub(super) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub(super) fn write_json(path: &Path, what: &impl Serialize) {
    let wrote = serde_json::to_string(what)
        .map_err(anyhow::Error::from)
        .and_then(|text| crate::remote::write_private(path, &text));
    if let Err(e) = wrote {
        tracing::warn!(target: "murdock::intel", "{}: {e:#}", path.display());
    }
}

/// The last look at a toolchain. `lacks`: why it cannot be used.
#[derive(Serialize, Deserialize)]
struct Toolchain {
    lacks: Option<String>,
}

/// The last try at something that failed.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Failure {
    why: String,
    offline: bool,
    at: u64,
    tries: u32,
}

impl Failure {
    fn new(why: String, offline: bool, before: Option<Failure>, net: &dyn Net) -> Failure {
        // While there is no network a try says nothing about the next one, which is due as soon as it is back.
        let tries = match before {
            Some(before) if !(offline && !net.reaches()) => before.tries + 1,
            _ => 1,
        };
        Failure { why, offline, at: now(), tries }
    }

    /// 15 seconds, a minute, 4 minutes, then every 10.
    fn due(&self) -> bool {
        let wait = 15u64.saturating_mul(4u64.saturating_pow(self.tries.saturating_sub(1))).min(600);
        now().saturating_sub(self.at) >= wait
    }
}

/// What a repository without a clone has, as its host said it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Listing {
    at: u64,
    /// The number of the list of languages then: another may know a file by a name that was not kept.
    list: u64,
    files: BTreeMap<String, usize>,
}

/// How long it is taken for what is there. A new language in it is seen in its first change at the latest.
const LISTING_LASTS: u64 = 24 * 60 * 60;

/// The file names of a repository by what a language is told from, with how many there are of each. `src/user.rb` is
/// `x.rb`, `a/books.component.html` is `x.component.html`, and a file known by its whole name keeps it.
fn endings<'a>(paths: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    let names = Names::known();
    for path in paths {
        let file = path.rsplit('/').next().unwrap_or(path);
        let parts: Vec<&str> = file.split('.').collect();
        let kept = match parts.as_slice() {
            [name] => name.to_string(),
            _ if names.has(file) => file.to_string(),
            [first, rest @ ..] => {
                let whole = first.is_empty() || names.starts(first);
                let last = &rest[rest.len().saturating_sub(2)..];
                format!("{}.{}", if whole { first } else { "x" }, last.join("."))
            }
            [] => continue,
        };
        *out.entry(kept).or_default() += 1;
    }
    out
}

/// The names languages claim files by.
#[derive(Default)]
struct Names {
    /// As Make does `Makefile`, in small letters: a file may be called so in any, and go on after a dot.
    any_case: HashSet<String>,
    /// `/go.mod`.
    whole: HashSet<&'static str>,
    /// `/.env.*`.
    begin: Vec<&'static str>,
}

impl Names {
    fn known() -> Names {
        let mut out = Names::default();
        let here = Lang::all().into_iter().flat_map(|lang| &lang.pack().manifest.extensions);
        let claims = here.chain(source::every().flat_map(|e| e.claims()));
        for claim in claims.chain(source::without().iter().flat_map(|w| &w.files)) {
            match claim.strip_prefix('/') {
                Some(whole) => match whole.strip_suffix('*') {
                    Some(start) => out.begin.push(start),
                    None => _ = out.whole.insert(whole),
                },
                None if lang::is_a_name(claim) => _ = out.any_case.insert(claim.to_ascii_lowercase()),
                None => {}
            }
        }
        out
    }

    fn has(&self, file: &str) -> bool {
        self.whole.contains(file) || self.begin.iter().any(|start| file.starts_with(start))
    }

    fn starts(&self, first: &str) -> bool {
        self.any_case.contains(&first.to_ascii_lowercase())
    }
}

/// What reads the file, or would.
pub enum Reads {
    Here(String),
    Fetched(&'static Entry),
    Nothing(&'static source::Without),
}

impl Reads {
    fn language(&self) -> Option<&str> {
        match self {
            Reads::Here(name) => Some(name),
            Reads::Fetched(entry) => Some(&entry.name),
            Reads::Nothing(_) => None,
        }
    }
}

fn reads(path: &str, prefer: &BTreeMap<String, String>) -> Option<Reads> {
    let ending = path.rsplit_once('.').map(|(_, e)| e);
    if let Some(name) = ending.and_then(|e| prefer.get(e)) {
        if Lang::named(name).is_some() {
            return Some(Reads::Here(name.clone()));
        }
        if let Some(entry) = source::known(name) {
            return Some(Reads::Fetched(entry));
        }
    }
    if let Some(lang) = Lang::of_path(path) {
        return Some(
            source::closer(path).map_or_else(|| Reads::Here(lang.name().to_string()), Reads::Fetched),
        );
    }
    if let Some(entry) = lang::best_claim(path, source::every().map(|e| (e, e.claims()))) {
        return Some(Reads::Fetched(entry));
    }
    lang::best_claim(path, source::without().iter().map(|w| (w, w.files.as_slice()))).map(Reads::Nothing)
}

/// The files of one repository by what reads them.
fn sorted(files: &BTreeMap<String, usize>, root: Option<&Path>) -> Vec<(Reads, usize)> {
    let mut prefer = lang::decide_of(files.iter().map(|(path, n)| (path.as_str(), *n)));
    if let Some(root) = root {
        prefer.extend(lang::project_pins(root).extensions.clone());
    }
    files.iter().filter_map(|(path, n)| Some((reads(path, &prefer)?, *n))).collect()
}

/// What reads the file `path` of the checkout at `root`, or would.
pub fn reads_in(root: &Path, path: &str) -> Option<Reads> {
    match Lang::of_path_in(root, path) {
        Some(lang) if Lang::of_path(path) != Some(lang) => Some(Reads::Here(lang.name().to_string())),
        _ => reads(path, &lang::project_pins(root).extensions),
    }
}

/// How a language stands on this computer.
pub fn state(name: &str) -> State {
    match Shelf::here() {
        Some(shelf) => state_of(name, &shelf),
        None if Lang::named(name).is_some() => State::Here,
        None => State::Missing,
    }
}

/// Whether a missing language is fetched without asking.
pub fn fetches() -> bool {
    Config::load().map_or(true, |cfg| cfg.ui.auto_packs())
}

fn missing(sorted: &[(Reads, usize)]) -> BTreeSet<&'static str> {
    let fetched = |r: &(Reads, usize)| match r.0 {
        Reads::Fetched(entry) => Some(entry.name.as_str()),
        _ => None,
    };
    sorted.iter().filter_map(fetched).collect()
}

fn of_languages(sorted: &[(Reads, usize)]) -> BTreeSet<&str> {
    sorted.iter().filter_map(|(reads, _)| reads.language()).collect()
}

/// Those that are read inside files of `names`, inside those again, and so on: an .erb file is Ruby and HTML.
fn inside<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'static str> {
    let of = |name: &str| source::known(name)?.listed.as_ref().map(|l| l.inside.iter());
    let mut todo: Vec<&str> = names.into_iter().filter_map(of).flatten().map(String::as_str).collect();
    let mut out = BTreeSet::new();
    while let Some(name) = todo.pop() {
        // One that nothing here knows stays in the colours of the file around it.
        let Some(name) = source::known(name).map(|e| e.name.as_str()) else { continue };
        if out.insert(name) {
            todo.extend(of(name).into_iter().flatten().map(String::as_str));
        }
    }
    out
}

/// What of these files' languages, and of those inside them, is not here.
fn needed(sorted: &[(Reads, usize)]) -> BTreeSet<&'static str> {
    let mut out = missing(sorted);
    out.extend(inside(of_languages(sorted)));
    out
}

/// The languages of the catalog that `paths`, the files of a change, are read by and that are not here, each with how
/// many of the files it is for.
pub fn lacking(paths: &[String]) -> BTreeMap<String, usize> {
    let missing = source::missing_for(paths.iter().map(String::as_str));
    missing.into_iter().map(|(entry, n)| (entry.name.clone(), n)).collect()
}

fn clone_files(root: &Path) -> BTreeMap<String, usize> {
    endings(lang::repo_files(root).iter().map(String::as_str))
}

/// The endings of so many of a clone's files that it is written in them, and that nothing here knows.
fn unknown(files: &BTreeMap<String, usize>, root: &Path) -> Vec<(String, usize)> {
    let mut all: BTreeMap<&str, usize> = BTreeMap::new();
    for (path, n) in files.iter().filter(|(path, _)| reads(path, &BTreeMap::new()).is_none()) {
        if let Some((_, ending)) = path.rsplit_once('.').filter(|(before, _)| !before.is_empty()) {
            *all.entry(ending).or_default() += n;
        }
    }
    let least = (files.values().sum::<usize>() / 20).max(3);
    let paths = lang::repo_files(root);
    let is_text = |ending: &str| {
        let mut start = Vec::new();
        let first = paths.iter().find(|p| p.rsplit_once('.').is_some_and(|(_, e)| e == ending));
        let read = first
            .and_then(|path| plain::open(&root.join(path), true))
            .map(|f| f.take(8000).read_to_end(&mut start));
        read.is_some_and(|read| read.is_ok()) && !start.is_empty() && !start.contains(&0)
    };
    let many = all.into_iter().filter(|(ending, n)| *n >= least && is_text(ending));
    many.map(|(ending, n)| (format!(".{ending}"), n)).collect()
}

/// The endings that nothing here reads in the clone at `root`, the most files first.
pub fn unread(root: &Path) -> Vec<(String, usize)> {
    let mut all = unknown(&clone_files(root), root);
    all.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    all
}

/// Whether the language's pack says that its files are not worth an index. One of ours in the catalog says it once it is here.
fn is_plain(reads: &Reads) -> bool {
    match reads {
        Reads::Here(name) => Lang::named(name).is_some_and(|lang| !lang.indexed()),
        Reads::Fetched(entry) => entry.pack.is_none() && !entry.indexed,
        Reads::Nothing(_) => false,
    }
}

/// How a name in files of the language `name` is looked up in a clone where its own tools stand so.
fn how(name: &str, stands: Stands) -> How {
    let lang = Lang::named(name);
    match stands {
        Stands::Exact if lang.is_some() => How::Exact,
        Stands::Ready if lang.is_some() => How::Ready,
        _ if lang.is_some_and(Lang::looks_up) => How::ByName,
        _ => How::ByWord,
    }
}

/// How it stands now. Reads files and git, asks nobody and starts nothing.
pub fn read(wanted: &Wanted, shelf: &Shelf) -> Ready {
    #[derive(Default)]
    struct Of(usize, Vec<String>);
    let mut languages: BTreeMap<String, Of> = BTreeMap::new();
    let mut without: BTreeMap<&str, Of> = BTreeMap::new();
    let (elsewhere, tells) = (wanted.yeses.clone(), wanted.tells.clone());
    let mut out = Ready { auto: wanted.auto, elsewhere, tells, ..Ready::default() };
    out.taught = taught::all(&shelf.taught, &shelf.packs);
    let tools: Vec<&Server> = shelf.servers.iter().filter(|s| s.is_here(&shelf.tools)).collect();
    for repo in &wanted.repositories {
        let (files, root) = match &repo.at {
            At::Clone(root) => {
                let pins = lang::unmet_pins(root).into_iter().map(|Unmet { name, version }| Pin {
                    repository: repo.name.clone(),
                    language: name,
                    version,
                });
                out.pins.extend(pins);
                (Some(clone_files(root)), Some(root.as_path()))
            }
            At::Host(address) => (shelf.listed(address).map(|l| l.files), None),
        };
        let look = match (&files, &repo.at) {
            (Some(files), _) => Look::Known { files: files.values().sum() },
            (None, At::Clone(_)) => Look::Looking,
            (None, At::Host(address)) => {
                let name = Shelf::listing(address);
                match read_json::<Failure>(&shelf.note(&name)) {
                    Some(f) if !held(&shelf.lock(&name)) => Look::Unknown { why: f.why, offline: f.offline },
                    _ => Look::Looking,
                }
            }
        };
        let yes = root.filter(|_| !wanted.yeses.is_empty()).and_then(exact::repository_of);
        let runs_tools = root.map(|root| exact::may_by(root, &wanted.yeses));
        let inside = root.map(exact::around).unwrap_or_default();
        // Where one it lies in has none, its row stands off, and its own yes would be out of sight.
        out.elsewhere.retain(|r| runs_tools != Some(true) || Some(r) != yes.as_ref());
        let is_here = |s: &&Server| root.is_some_and(|root| shelf.lacks(s, root).is_none());
        let mine = root.filter(|_| runs_tools == Some(true)).map(exact::servers_by_a_yes).unwrap_or_default();
        let tools: Vec<&Server> = match runs_tools {
            Some(true) => tools.iter().copied().filter(is_here).collect(),
            _ => Vec::new(),
        };
        let theirs = root.filter(|_| runs_tools == Some(true));
        let theirs = theirs.map(shelf.programs);
        // Those that are there for a language, in the order they are asked.
        let readers = |name: &str| {
            let reads = |s: &&Server| s.languages.contains_key(name);
            if let Some(mine) = mine.iter().find(reads) {
                return vec![mine.clone()];
            }
            let mut all = theirs.as_ref().map(|programs| programs.there(name)).unwrap_or_default();
            all.extend(tools.iter().copied().filter(reads).cloned());
            all
        };
        let is_known = files.is_some();
        let files = files.unwrap_or_default();
        let mut code: BTreeMap<String, (usize, Option<How>, bool)> = BTreeMap::new();
        let mut lacks: BTreeSet<String> = BTreeSet::new();
        for (reads, n) in sorted(&files, root) {
            let is_plain = is_plain(&reads);
            let (name, of) = match reads {
                Reads::Here(name) => (name.clone(), languages.entry(name).or_default()),
                Reads::Fetched(entry) => {
                    (entry.name.clone(), languages.entry(entry.name.clone()).or_default())
                }
                Reads::Nothing(w) => (w.name.clone(), without.entry(&w.name).or_default()),
            };
            let readers = readers(&name);
            let stood = root.filter(|_| !readers.is_empty()).and_then(|root| exact::stood(root, &name));
            let stands = exact::stands(&readers, stood.as_ref());
            let look = || root.map(|_| how(&name, stands));
            code.entry(written(&name)).or_insert_with(|| (0, look(), is_plain)).0 += n;
            lacks.extend(stood.map(|stood| stood.failures(&readers)).unwrap_or_default());
            if let Some(root) = root.filter(|_| runs_tools == Some(true) && stands == Stands::Not) {
                let its = shelf.servers.iter().filter(|s| s.languages.contains_key(&name));
                lacks.extend(its.filter_map(|s| shelf.lacks(s, root)));
            }
            of.0 += n;
            if of.1.last() != Some(&repo.name) {
                of.1.push(repo.name.clone());
            }
        }
        if let Some(root) = root {
            code.extend(
                unknown(&files, root).into_iter().map(|(ending, n)| (ending, (n, Some(How::ByWord), false))),
            );
        }
        let mut code: Vec<Code> = code
            .into_iter()
            .map(|(name, (files, how, is_plain))| Code { name, files, how, is_plain })
            .collect();
        code.sort_by(|a, b| b.files.cmp(&a.files).then_with(|| a.name.cmp(&b.name)));
        let lacks = lacks.into_iter().collect::<Vec<_>>();
        let says = is_known.then(|| {
            let says = std::iter::once(in_a_line(&code, root.is_some()));
            says.chain(lacks.iter().cloned()).collect::<Vec<_>>().join(" · ")
        });
        out.repositories.push(Looked {
            repository: repo.name.clone(),
            look,
            code,
            runs_tools,
            inside,
            lacks,
            says,
        });
    }
    for (name, n) in &wanted.also {
        let of = languages.entry(name.clone()).or_default();
        of.0 = of.0.max(*n);
    }
    for For { server, files, names, roots, .. } in wanted.tools(shelf) {
        let state = nowhere(server, &roots, shelf).unwrap_or_else(|| state_of_tool(server, shelf));
        out.tools.push(Tool {
            name: server.name.clone(),
            title: server.title.clone(),
            version: server.version.clone(),
            files,
            repositories: names,
            trouble: (state == State::Here).then(|| exact::trouble(server)).flatten(),
            state,
        });
    }
    let outer: Vec<(String, usize, Vec<String>)> = languages
        .iter()
        .map(|(name, Of(n, repositories))| (name.clone(), *n, repositories.clone()))
        .collect();
    for (name, n, repositories) in outer {
        for inner in inside([name.as_str()]) {
            languages.entry(inner.to_string()).or_insert_with(|| Of(n, repositories.clone()));
        }
    }
    out.list = listed::site().map(|_| {
        let number = listed::number();
        let state = match held(&shelf.lock(THE_LIST)) {
            true => State::Fetching,
            false => match noted(THE_LIST, shelf) {
                State::Missing if number > 0 => State::Here,
                state => state,
            },
        };
        TheList { number, state }
    });
    out.languages = languages
        .into_iter()
        .map(|(name, Of(files, repositories))| {
            let state = state_of(&name, shelf);
            Language { name, files, repositories, state }
        })
        .collect();
    out.languages.sort_by(|a, b| b.files.cmp(&a.files).then_with(|| a.name.cmp(&b.name)));
    out.without = without
        .into_iter()
        .map(|(name, Of(files, repositories))| Plain { name: name.to_string(), files, repositories })
        .collect();
    out.without.sort_by(|a, b| b.files.cmp(&a.files).then_with(|| a.name.cmp(&b.name)));
    out
}

fn state_of(name: &str, shelf: &Shelf) -> State {
    if Lang::named(name).is_some() {
        return State::Here;
    }
    if held(&shelf.lock(name)) {
        return State::Fetching;
    }
    let known = source::known(name);
    if let Some(why) = known.and_then(|e| pack::kept_out(name, &e.version(), &shelf.packs)) {
        return State::KeptOut { why };
    }
    noted(name, shelf)
}

fn state_of_tool(server: &Server, shelf: &Shelf) -> State {
    let name = Shelf::tool(server);
    match held(&shelf.lock(&name)) {
        true => State::Fetching,
        false if server.is_here(&shelf.tools) => State::Here,
        false => noted(&name, shelf),
    }
}

/// Where nothing that it is wanted for has what it needs of the person's own.
fn nowhere(server: &Server, roots: &[PathBuf], shelf: &Shelf) -> Option<State> {
    let all: Vec<_> = roots.iter().map(|root| shelf.lacks(server, root)).collect();
    if all.iter().any(Option::is_none) {
        return None;
    }
    all.into_iter().flatten().next().map(|why| State::Lacks { why })
}

/// How it stands with a tool of this app's own.
pub(crate) fn tool_state(server: &Server) -> State {
    Shelf::here().map_or(State::Missing, |shelf| state_of_tool(server, &shelf))
}

fn noted(name: &str, shelf: &Shelf) -> State {
    match read_json::<Failure>(&shelf.note(name)) {
        Some(f) => State::Failed { why: f.why, offline: f.offline },
        None => State::Missing,
    }
}

/// Whether somebody holds the lock at `path`, here or in another program.
fn held(path: &Path) -> bool {
    // Shared, so that two who look at once do not take each other for the holder.
    File::open(path).is_ok_and(|f| matches!(f.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)))
}

/// What this process has under way: another call for the same leaves it to the first.
static UNDER_WAY: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

struct Turn {
    path: PathBuf,
    _lock: File,
}

impl Turn {
    /// Waits for another program that is at it. None where this one is already.
    fn take(path: PathBuf) -> Result<Option<Turn>> {
        let mut under_way = UNDER_WAY.lock().unwrap_or_else(|e| e.into_inner());
        if !under_way.insert(path.clone()) {
            return Ok(None);
        }
        drop(under_way);
        let lock = || -> std::io::Result<File> {
            std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
            let file = File::create(&path)?;
            file.lock()?;
            Ok(file)
        };
        match lock() {
            Ok(lock) => Ok(Some(Turn { path, _lock: lock })),
            Err(e) => {
                UNDER_WAY.lock().unwrap_or_else(|e| e.into_inner()).remove(&path);
                Err(e).with_context(|| path.display().to_string())
            }
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        UNDER_WAY.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.path);
    }
}

/// So many at a time, for the whole process.
struct Slots {
    left: Mutex<usize>,
    freed: Condvar,
}

static DOWNLOADS: Slots = Slots { left: Mutex::new(4), freed: Condvar::new() };
static LISTINGS: Slots = Slots { left: Mutex::new(4), freed: Condvar::new() };

impl Slots {
    fn with<T>(&self, f: impl FnOnce() -> T) -> T {
        struct Slot<'a>(&'a Slots);
        impl Drop for Slot<'_> {
            fn drop(&mut self) {
                *self.0.left.lock().unwrap_or_else(|e| e.into_inner()) += 1;
                self.0.freed.notify_one();
            }
        }
        let left = self.left.lock().unwrap_or_else(|e| e.into_inner());
        *self.freed.wait_while(left, |left| *left == 0).unwrap_or_else(|e| e.into_inner()) -= 1;
        let _slot = Slot(self);
        f()
    }
}

/// What failed before is tried when its time has come, or at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    WhenDue,
    Now,
}

/// Something `read` answers differently now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    Looked(String),
    Fetching(String),
    Landed(String),
    Failed {
        name: String,
        why: String,
    },
    /// Another list of languages is read now.
    Listed,
    /// A tool, by its title, stands otherwise now: it is being fetched, came or failed.
    Tool {
        title: String,
        now: State,
    },
}

/// Looks at every wanted repository and fetches the languages and tools that are missing. Returns when nothing is left to do or
/// it failed. Each step is told as it happens, from another thread.
pub fn catch_up<'w>(
    wanted: &'w Wanted,
    shelf: &'w Shelf,
    net: &'w dyn Net,
    pace: Pace,
    tell: &'w (dyn Fn(Told) + Sync),
) {
    let taken: Mutex<BTreeSet<&'static str>> = Mutex::default();
    let taken = &taken;
    exact::look_after();
    // What a yes that was taken back left behind.
    exact::clear(&shelf.servers);
    exact::clear_all();
    std::thread::scope(|s| {
        let fetch = move |names: BTreeSet<&'static str>| {
            for name in names {
                let first = taken.lock().unwrap_or_else(|e| e.into_inner()).insert(name);
                // One here at another version may not claim every file this catalog's does.
                let wants = first && wanted.auto && Lang::named(name).is_none();
                if let Some(entry) = source::known(name).filter(|_| wants) {
                    crate::work::spawn_scoped(s, "packs", move || bring(entry, shelf, net, pace, tell));
                }
            }
        };
        crate::work::spawn_scoped(s, "packs", move || {
            for tool in wanted.tools(shelf) {
                crate::work::spawn_scoped(s, "packs", move || bring_tool(&tool, shelf, net, pace, tell));
            }
        });
        let mut also: BTreeSet<&'static str> =
            wanted.also.keys().filter_map(|n| Some(source::known(n)?.name.as_str())).collect();
        also.extend(inside(wanted.also.keys().map(String::as_str)));
        fetch(also);
        let look = move |repo: &'w Picked| match &repo.at {
            At::Host(address) => {
                _ = crate::work::spawn_scoped(s, "packs", move || {
                    if let Some(files) = list(repo, address, shelf, net, pace, tell) {
                        fetch(needed(&sorted(&files, None)));
                    }
                })
            }
            At::Clone(root) => {
                fetch(needed(&sorted(&clone_files(root), Some(root))));
                tell(Told::Looked(repo.name.clone()));
            }
        };
        // Beside the rest: what is known without it waits for nobody.
        if let Some(site) = listed::site().filter(|_| wanted.auto) {
            crate::work::spawn_scoped(s, "packs", move || {
                if relist(site, shelf, net, pace) {
                    tell(Told::Listed);
                    wanted.repositories.iter().for_each(look);
                }
            });
        }
        wanted.repositories.iter().for_each(look);
    });
}

/// What its note and its lock are called.
const THE_LIST: &str = "the-list";

/// Asks for a newer list of languages, once a day, or where there is none. Whether another is read now.
fn relist(site: &listed::Site, shelf: &Shelf, net: &dyn Net, pace: Pace) -> bool {
    let asked = shelf.notes.join(format!("{THE_LIST}.json"));
    let is_due = || {
        let asked = read_json(&asked).filter(|_| listed::number() > 0);
        pace == Pace::Now || asked.is_none_or(|at: u64| now().saturating_sub(at) >= LISTING_LASTS)
    };
    if !is_due() {
        return false;
    }
    let mut came = false;
    let done = one_try(
        THE_LIST,
        shelf,
        net,
        pace,
        is_due,
        || {},
        || {
            came = crate::trace::Flow::run("packs-relist", &site.repo, || {
                listed::renew(site, &shelf.packs, &|url| net.get(url))
            })?;
            write_json(&asked, &now());
            Ok(())
        },
    );
    matches!(done, Some(Ok(()))) && came
}

/// What a repository without a clone has: as it was said last, or asked for again where that is old.
fn list(
    repo: &Picked,
    address: &str,
    shelf: &Shelf,
    net: &dyn Net,
    pace: Pace,
    tell: &(dyn Fn(Told) + Sync),
) -> Option<BTreeMap<String, usize>> {
    let name = Shelf::listing(address);
    // Read once it is this one's turn: another may just have asked.
    let turn = Turn::take(shelf.lock(&name)).ok()??;
    let had = shelf.listed(address);
    let before = read_json::<Failure>(&shelf.note(&name));
    let number = listed::number();
    let fresh = had.as_ref().is_some_and(|l| l.list == number && now().saturating_sub(l.at) < LISTING_LASTS);
    let had = had.map(|l| l.files);
    if fresh || (pace == Pace::WhenDue && before.as_ref().is_some_and(|f| !f.due())) {
        return had;
    }
    let into = shelf.notes.join(format!("{name}-{}", std::process::id()));
    let asked =
        LISTINGS.with(|| crate::trace::Flow::run("packs-list", &repo.name, || net.files(address, &into)));
    let files = match asked {
        Ok(files) => {
            let files = endings(files.iter().map(String::as_str));
            let listing = Listing { at: now(), list: number, files };
            write_json(&shelf.notes.join(format!("{name}.json")), &listing);
            let _ = std::fs::remove_file(shelf.note(&name));
            Some(listing.files)
        }
        Err(e) => {
            tracing::info!(target: "murdock::intel", "{}: its files are not known: {e:#}", repo.name);
            let said = format!("{e:#}");
            let offline = crate::notice::unreachable(&said);
            let why = match offline {
                true => "its host did not answer".to_string(),
                false => "its host did not say what is in it".to_string(),
            };
            write_json(&shelf.note(&name), &Failure::new(why, offline, before, net));
            had
        }
    };
    drop(turn);
    tell(Told::Looked(repo.name.clone()));
    files
}

/// Fetches one language and reads it from then on.
fn bring(entry: &Entry, shelf: &Shelf, net: &dyn Net, pace: Pace, tell: &(dyn Fn(Told) + Sync)) {
    let name = entry.name.as_str();
    let told = one_try(
        name,
        shelf,
        net,
        pace,
        || pack::kept_out(name, &entry.version(), &shelf.packs).is_none(),
        || tell(Told::Fetching(name.to_string())),
        || {
            // Another program may have brought it while this one waited.
            if pack::trusted_digest(&format!("{name}@{}", entry.version()), &shelf.packs).is_some() {
                lang::reload();
            }
            if Lang::named(name).is_some() {
                return Ok(());
            }
            crate::trace::Flow::run("packs-auto", name, || {
                let fetched = source::from_catalog(entry, &|url| net.get(url))?;
                pack::install(&fetched.pack, &shelf.packs)?;
                lang::reload();
                ensure!(Lang::named(name).is_some(), "it was fetched and does not load");
                Ok(())
            })
        },
    );
    match told {
        Some(Ok(())) => tell(Told::Landed(name.to_string())),
        Some(Err(why)) => tell(Told::Failed { name: name.to_string(), why }),
        None => {}
    }
}

/// How long a tool may be built. The first time all it is made of is fetched too.
const BUILDS: Duration = Duration::from_secs(20 * 60);

/// Fetches one tool, unless it is here as this app knows it.
fn bring_tool(tool: &For, shelf: &Shelf, net: &dyn Net, pace: Pace, tell: &(dyn Fn(Told) + Sync)) {
    let server = tool.server;
    let roots = tool.roots.clone();
    let is_wanted = move || {
        let yeses = exact::allowed();
        roots.iter().any(|root| exact::may_by(root, &yeses))
    };
    let is_whole = || server.checked(&shelf.tools).is_ok();
    let is_done = pace == Pace::WhenDue && server.was_checked(&shelf.tools) || is_whole();
    let (mut with, mut is_found) = (None, false);
    if let Some(needs) = &server.needs {
        for root in tool.roots.iter().filter(|root| exact::may(root)) {
            // One that is there is looked at again when it is started.
            let look = shelf.look(server, root).and_then(|at| read_json::<Toolchain>(&at));
            let lacked = look.map(|look| look.lacks.is_some());
            if is_done && lacked == Some(false) {
                continue;
            }
            let env = exact::theirs(root, true);
            // The shell may have taken long to say it.
            if !exact::may(root) {
                continue;
            }
            let found = exact::found(needs, &env, root);
            shelf.looked(server, root, &found);
            is_found |= lacked == Some(true) && found.is_ok();
            if let (None, Ok(toolchain)) = (&with, found) {
                let may = std::sync::Arc::new(is_wanted.clone());
                with = Some(exact::With { toolchain, env, may, limit: BUILDS });
            }
        }
        if let Some(state) = nowhere(server, &tool.roots, shelf) {
            return tell(Told::Tool { title: server.title.clone(), now: state });
        }
    }
    let told = |now| tell(Told::Tool { title: server.title.clone(), now });
    if is_done {
        // Whoever was told that it lacks something asks it now.
        if is_found {
            told(State::Here);
        }
        return;
    }
    let name = Shelf::tool(server);
    let done = one_try(
        &name,
        shelf,
        net,
        pace,
        &is_wanted,
        || told(State::Fetching),
        || match is_whole() {
            true => Ok(()),
            false => crate::trace::Flow::run("tool-auto", &server.name, || {
                let get = |url: &str| match is_wanted() {
                    true => net.get_large(url),
                    false => bail!("the yes to it was taken back"),
                };
                server.bring(&shelf.tools, &get, with.as_ref())
            }),
        },
    );
    if !is_wanted() {
        exact::clear(std::slice::from_ref(server));
    }
    match done {
        Some(Ok(())) => told(State::Here),
        Some(Err(_)) => told(state_of_tool(server, shelf)),
        None => {}
    }
}

/// Gets one thing, once however many ask, and keeps why it failed. `None` where it is not its time, or another is
/// at it.
fn one_try(
    name: &str,
    shelf: &Shelf,
    net: &dyn Net,
    pace: Pace,
    is_wanted: impl Fn() -> bool,
    begins: impl Fn(),
    get: impl FnOnce() -> Result<()>,
) -> Option<Result<(), String>> {
    let turn = match Turn::take(shelf.lock(name)) {
        Ok(turn) => turn?,
        Err(e) => return Some(Err(format!("{e:#}"))),
    };
    let before = read_json::<Failure>(&shelf.note(name));
    if pace == Pace::WhenDue && before.as_ref().is_some_and(|f| !f.due()) || !is_wanted() {
        return None;
    }
    begins();
    let done = match DOWNLOADS.with(get) {
        Ok(()) => {
            let _ = std::fs::remove_file(shelf.note(name));
            Ok(())
        }
        Err(e) => {
            let trouble = e.downcast_ref::<Trouble>();
            let why =
                trouble.map_or_else(|| crate::text::without_secrets(&format!("{e:#}")), ToString::to_string);
            tracing::warn!(target: "murdock::intel", "{name} was not fetched: {why}");
            let offline = trouble.is_some_and(|t| matches!(t.what, What::NoAnswer | What::TooSlow(_)));
            write_json(&shelf.note(name), &Failure::new(why.clone(), offline, before, net));
            Err(why)
        }
    };
    // First, so that whoever reads the state when told finds it done.
    drop(turn);
    Some(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_told_from_what_is_kept_of_a_name() {
        let paths = [
            "a/user.rb",
            "b/order.rb",
            "web/books.component.html",
            "web/a.b.c.component.html",
            ".env",
            "docker/Dockerfile.dev",
            "Dockerfile",
            "LICENSE",
            "release.2024.tar.gz",
        ];
        let kept = endings(paths);
        let kept: Vec<(&str, usize)> = kept.iter().map(|(e, n)| (e.as_str(), *n)).collect();
        assert_eq!(
            kept,
            [
                (".env", 1),
                ("Dockerfile", 1),
                ("Dockerfile.dev", 1),
                ("LICENSE", 1),
                ("x.component.html", 2),
                ("x.rb", 2),
                ("x.tar.gz", 1),
            ]
        );
    }

    /// What a repository is said to be is what a click in it answers.
    #[test]
    fn a_repository_stands_as_its_clicks_do() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shop");
        let server = "[[server]]\nname = 'tool'\ntitle = 'Tool'\nversion = '1'\nlicence = 'MIT'\n\
                      languages = { typescript = 'ts' }\nmost_memory_mb = 1\nprogram = 'tool'\nfetch = {}\n";
        let shelf = |servers| Shelf {
            packs: dir.path().join("packs"),
            taught: dir.path().join("taught"),
            notes: dir.path().join("notes"),
            tools: dir.path().join("tools"),
            servers,
            programs: |root| exact::Programs::of("".as_ref(), root),
        };
        std::fs::create_dir_all(&root).unwrap();
        let git = |root: &Path, args: &[&str]| {
            let done = std::process::Command::new("git").arg("-C").arg(root).args(args).output().unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        git(&root, &["init", "-q"]);
        let at = |at| Wanted { repositories: vec![Picked { name: "shop".into(), at }], ..Wanted::default() };
        let here = || at(At::Clone(root.clone()));
        let says = |wanted: &Wanted, shelf: &Shelf| read(wanted, shelf).repositories[0].says.clone().unwrap();
        let notes = dir.path().join("notes only");
        std::fs::create_dir(&notes).unwrap();
        std::fs::write(notes.join("a.md"), "").unwrap();
        git(&notes, &["init", "-q"]);
        git(&notes, &["add", "-A"]);
        assert_eq!(says(&at(At::Clone(notes)), &shelf(Vec::new())), "Markdown by word");
        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        git(&empty, &["init", "-q"]);
        assert_eq!(says(&at(At::Clone(empty)), &shelf(Vec::new())), "No code yet");

        for n in 0..4 {
            std::fs::write(root.join(format!("{n}.tly")), "rule one\n").unwrap();
            std::fs::write(root.join(format!("{n}.pack")), [0, 1, 2]).unwrap();
        }
        for (path, text) in
            [("a.ts", ""), ("b.ts", ""), ("c.rs", ""), ("d.sql", ""), ("one.odd", "x\n"), ("LICENSE", "x\n")]
        {
            std::fs::write(root.join(path), text).unwrap();
        }
        for n in 0..9 {
            std::fs::write(root.join(format!("{n}.md")), "").unwrap();
        }
        git(&root, &["add", "-A"]);
        let tools = shelf(exact::read_servers(server).unwrap());
        assert_eq!(says(&here(), &tools), ".tly and SQL by word · TypeScript and Rust by name");
        let is_read = |path: &str| super::super::word::is_read(&root, path);
        for code in &read(&here(), &tools).repositories[0].code {
            let path = match code.name.as_str() {
                ".tly" => "0.tly",
                "SQL" => "d.sql",
                "TypeScript" => "a.ts",
                "Markdown" => "1.md",
                _ => "c.rs",
            };
            assert_eq!(code.how, Some(if is_read(path) { How::ByName } else { How::ByWord }), "{path}");
        }

        // It is only for the clone a person said yes for, once it is here.
        let repository = exact::repository_of(&root).unwrap();
        let other = exact::Repository { clone: "/other/.git".into(), ..repository.clone() };
        let yes = |repository: &exact::Repository| Wanted { yeses: vec![repository.clone()], ..here() };
        assert!(!says(&yes(&repository), &tools).contains("ready"));
        let folder = tools.servers[0].folder(&tools.tools);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("tool"), "").unwrap();
        assert_eq!(says(&yes(&repository), &tools), ".tly and SQL by word · TypeScript ready · Rust by name");
        assert!(!says(&here(), &tools).contains("ready") && !says(&yes(&other), &tools).contains("ready"));
        let runs = |wanted: &Wanted| read(wanted, &tools).repositories[0].runs_tools;
        assert_eq!(
            [runs(&here()), runs(&yes(&other)), runs(&yes(&repository))],
            [Some(false), Some(false), Some(true)]
        );
        // A yes that is for no clone of the list is still told of.
        let elsewhere = |wanted: &Wanted| read(wanted, &tools).elsewhere;
        assert_eq!(elsewhere(&yes(&other)), vec![other.clone()]);
        assert_eq!(elsewhere(&yes(&repository)), []);
        // So is one that does not count while the repository around it has none.
        let outer = root.parent().unwrap();
        git(outer, &["init", "-q"]);
        assert_eq!(elsewhere(&yes(&repository)), vec![repository.clone()]);
        let both = vec![repository.clone(), exact::repository_of(outer).unwrap()];
        assert_eq!(elsewhere(&Wanted { yeses: both.clone(), ..here() }), both[1..]);
        std::fs::remove_dir_all(outer.join(".git")).unwrap();
        let alone = Wanted { yeses: vec![repository.clone()], ..Wanted::default() };
        assert_eq!(elsewhere(&alone), vec![repository.clone()]);

        // Also where nothing here says what the language declares, as in Angular's templates.
        let mut of_html = tools.servers.clone();
        of_html[0].languages = BTreeMap::from([("html".into(), "html".into())]);
        let stood = |why: Option<&str>| exact::Stood {
            tool: "tool".into(),
            version: "1".into(),
            why: why.map(str::to_string),
            failed: BTreeMap::new(),
        };
        let html = |readers: &[Server], last: Option<exact::Stood>| {
            how("html", exact::stands(readers, last.as_ref()))
        };
        assert_eq!(html(&of_html, None), How::Ready, "it is there, and nobody asked it");
        assert_eq!(html(&of_html, Some(stood(None))), How::Exact);
        assert_eq!(html(&of_html, Some(stood(Some("it ended")))), How::ByWord);
        assert_eq!(html(&[], Some(stood(None))), How::ByWord, "it is gone");

        let address = "https://host.example/shop.git";
        assert_eq!(read(&at(At::Host(address.into())), &tools).repositories[0].says, None);
        let files = BTreeMap::from([("x.ts".to_string(), 2), ("x.rs".to_string(), 1)]);
        let listing = tools.notes.join(format!("{}.json", Shelf::listing(address)));
        write_json(&listing, &Listing { at: now(), list: 0, files });
        let host = at(At::Host(address.into()));
        assert_eq!(says(&host, &tools), "TypeScript and Rust · clone it to look names up");
    }

    /// What is kept of a file's name says the same language as the name, whichever of them claims it.
    #[test]
    fn a_language_is_told_alike_from_a_name_and_from_what_is_kept_of_it() {
        let by = |path: &str| reads(path, &BTreeMap::new()).and_then(|r| r.language().map(str::to_string));
        for lang in Lang::all() {
            for claim in &lang.pack().manifest.extensions {
                let bare = claim.trim_matches(['/', '*']);
                for name in
                    [bare.to_string(), format!("a.{bare}"), format!("a.b.{bare}"), format!("{bare}.local")]
                {
                    let path = format!("in/{name}");
                    let kept = endings([path.as_str()]).into_keys().next().unwrap();
                    assert_eq!(by(&kept), by(&path), "{path}, kept as {kept}");
                }
            }
        }
    }

    #[test]
    fn what_no_pack_reads_is_named_and_the_rest_is_not() {
        let named = |path: &str| match reads(path, &BTreeMap::new()) {
            Some(Reads::Nothing(w)) => Some(w.name.as_str()),
            _ => None,
        };
        assert_eq!(named("x.adoc"), Some("AsciiDoc"));
        assert_eq!(named("x.sql"), None);
        assert_eq!(named("Jenkinsfile"), None);
        assert_eq!(named("x.png"), None);
        assert_eq!(named("LICENSE"), None);
    }

    #[test]
    fn a_failure_waits_longer_each_time_but_not_for_a_network_that_was_away() {
        struct Away(bool);
        impl Net for Away {
            fn get(&self, _: &str) -> Result<Option<Vec<u8>>> {
                unreachable!()
            }
            fn reaches(&self) -> bool {
                !self.0
            }
            fn files(&self, _: &str, _: &Path) -> Result<Vec<String>> {
                unreachable!()
            }
        }
        let after = |offline: bool, away: bool, tries: u32| {
            let mut f = None;
            for _ in 0..tries {
                f = Some(Failure::new(String::new(), offline, f, &Away(away)));
            }
            f.unwrap().tries
        };
        assert_eq!(after(true, true, 5), 1);
        assert_eq!(after(true, false, 5), 5);
        assert_eq!(after(false, true, 3), 3);
        let at = |secs: u64, tries: u32| {
            Failure { why: String::new(), offline: false, at: now() - secs, tries }.due()
        };
        assert!(!at(5, 1) && at(20, 1) && !at(20, 2) && at(70, 2) && !at(500, 9) && at(610, 9));
    }
}
