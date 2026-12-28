use crate::remote::{device_names, machine, usage};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

#[derive(Debug, Clone, Default)]
pub struct Scrub {
    names: Option<Regex>,
    people: People,
    devices: Vec<String>,
    shut: bool,
}

const SHORTEST: usize = 3;

const KINDS: &str = "iphone ipad macbook imac mac pro air mini studio pixel galaxy android phone tablet laptop \
    desktop notebook computer machine server pc mbp local localhost net com org the this and";

const PUBLIC: [&str; 7] =
    [crate::brand::ID, "github", "gitlab", "bitbucket", "github.com", "gitlab.com", "bitbucket.org"];

const APOSTROPHES: &str = "'’‘ʼ";

type Shape = (Regex, &'static str, fn(&str) -> bool);

static SHAPES: LazyLock<Vec<Shape>> = LazyLock::new(|| {
    let any: fn(&str) -> bool = |_| true;
    let theirs: fn(&str) -> bool = |p| p.len() > 1 && !OURS.iter().any(|ours| p.starts_with(ours));
    let digit: fn(&str) -> bool = |run| run.bytes().any(|b| b.is_ascii_digit());
    [
        (r#"[A-Za-z][A-Za-z0-9+.-]*://[^\s"'`<>]+"#, "<url>", any),
        (r#"[A-Za-z0-9_.+-]+@[A-Za-z0-9_.-]+:[^\s"'`<>]+"#, "<url>", any),
        (r"[A-Za-z0-9_.%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*", "<email>", any),
        (r#"(?i)(?P<keep>\b(?:bearer|basic)\s+|--[a-z-]*(?:token|password|secret|key)\s+|(?:\b|_)(?:authorization|[a-z_-]*token|password|passwd|secret|api[_-]?key)["']?\s*[:=]\s*(?:Some\()?["']?(?:(?:bearer|basic|token)\s+)?)(?P<gone>[^\s"',;<>()]+)"#, "<secret>", any),
        (r"(?i)\b(?P<keep>(?:set-)?cookie\s*[:=]\s*)(?P<gone>.+)", "<secret>", any),
        (r#"(?m)\b(?P<keep>user\.name[\s=]+["']?)(?P<gone>.+?)(?:[",`]|\s\(slow\)|\sms=|$)"#, "<name>", any),
        (r"(?:gh[a-z]_|github_pat_|glpat-|gl[a-z]{2,4}-|AT[A-Z]TT|xox[a-z]-|sk-|AKIA|eyJ)[A-Za-z0-9_.=/+-]{6,}", "<secret>", any),
        (r#"(?P<keep>^|[\s"'`(\[{=:,<>])(?P<gone>(?:~|/)[^\s"'`:,;()\[\]{}<>]*)"#, "<path>", theirs),
        (r"[A-Za-z0-9_+=-]{20,}", "<secret>", digit),
    ]
    .into_iter()
    .map(|(shape, left, takes)| (Regex::new(shape).expect("a shape"), left, takes))
    .collect()
});

const OURS: [&str; 14] = [
    "/murdock/",
    "/cargo/",
    "/rustc/",
    "/usr/lib",
    "/usr/bin/",
    "/usr/include/",
    "/usr/share/",
    "/lib/",
    "/lib64/",
    "/proc/",
    "/dev/null",
    "/dev/dri/",
    "/System/",
    "/Applications/",
];

/// Words the log's own lines begin with or turn on. Nobody's name is worth a log with none of them.
const LOG_WORDS: &str = "error warn info debug trace git http ui timing stack remote review intel reports update secrets \
    main master head origin merge push pull fetch commit branch host true false slow api user app bot admin";

/// Teammates, by each way they are written. Looked up word by word, so a company's worth costs no more than one.
#[derive(Debug, Clone, Default)]
struct People {
    /// Lowercase, with one space between the words.
    written: HashSet<String>,
    /// The most words of one.
    words: usize,
}

impl People {
    fn new(names: impl IntoIterator<Item = String>) -> People {
        let mut all = People::default();
        for name in names {
            all.add(&name);
            let parts: Vec<&str> = name.split_whitespace().collect();
            let [first, .., last] = &parts[..] else { continue };
            // `Anna Berg` is also `anna`, `annaberg`, `aberg` and `annab`. A handle is nobody's words but whole.
            let initial = |part: &str| part.chars().next().map(String::from).unwrap_or_default();
            all.add(&parts.concat());
            all.add(&format!("{}{last}", initial(first)));
            all.add(&format!("{first}{}", initial(last)));
            words_of(&name).for_each(|(_, word)| all.add(word));
        }
        all
    }

    fn add(&mut self, name: &str) {
        let words: Vec<String> = words_of(name).map(|(_, w)| w.to_lowercase()).collect();
        let joined = words.concat();
        let short = joined.is_ascii() && joined.len() < SHORTEST;
        let plain = LOG_WORDS.split(' ').chain(PUBLIC).any(|w| w == joined);
        if !short && !plain && !joined.bytes().all(|b| b.is_ascii_digit()) {
            self.words = self.words.max(words.len());
            self.written.extend([words.join(" "), joined]);
        }
    }

    /// Where they stand in `text`, the longest that begins at each word.
    fn find(&self, text: &str) -> Vec<Range<usize>> {
        let words: Vec<(usize, &str)> = words_of(text).collect();
        let lower: Vec<String> = words.iter().map(|(_, w)| w.to_lowercase()).collect();
        let end = |i: usize| words[i].0 + words[i].1.len();
        let is_next = |i: usize| text[end(i)..words[i + 1].0].chars().count() == 1;
        let from = |i: usize| {
            let run = (i + 1..words.len())
                .take(self.words.saturating_sub(1))
                .take_while(|n| is_next(n - 1))
                .count();
            let last = (i..=i + run).rev().find(|last| self.written.contains(&lower[i..=*last].join(" ")))?;
            Some(words[i].0..end(last))
        };
        (0..words.len()).filter_map(from).collect()
    }
}

/// The words of `text` and where they start: letters and digits, with anything else between.
fn words_of(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    words.map(|w| (w.as_ptr() as usize - text.as_ptr() as usize, w))
}

impl Scrub {
    /// For a report's log: without the people this computer has heard of too. They are read now, as a log is
    /// not waited for by a crash.
    pub fn of_a_log(config: &crate::config::Config, machine_dir: &Path) -> Scrub {
        match crate::people::known() {
            Ok(people) => Scrub::of(config, machine_dir).and_people(people),
            Err(_) => Scrub::shut(),
        }
    }

    pub fn and_people(self, names: impl IntoIterator<Item = String>) -> Scrub {
        Scrub { people: People::new(names), ..self }
    }

    pub fn of(config: &crate::config::Config, machine_dir: &Path) -> Scrub {
        let others = usage::names().into_iter().chain([machine::hostname()]);
        Scrub::told(config, machine_dir, others, crate::git::person())
    }

    pub fn told(
        config: &crate::config::Config,
        machine_dir: &Path,
        devices: impl IntoIterator<Item = String>,
        person: impl IntoIterator<Item = String>,
    ) -> Scrub {
        let Ok(kept) = device_names(machine_dir) else { return Scrub::shut() };
        let mut names: Vec<Name> = in_config(config).iter().map(|n| Name::whole(n)).collect();
        for name in kept.iter().cloned().chain(devices) {
            names.extend(Name::words(&name, |word| KINDS.split(' ').any(|k| word.eq_ignore_ascii_case(k))));
        }
        names.extend(person.into_iter().flat_map(|name| Name::words(&name, |_| false)));
        Scrub { devices: kept, ..Scrub::made(names) }
    }

    pub fn knows(&self, machine_dir: &Path) -> bool {
        match device_names(machine_dir) {
            Ok(now) => !self.shut && now == self.devices,
            Err(_) => self.shut,
        }
    }

    pub fn shut() -> Scrub {
        Scrub { shut: true, ..Scrub::default() }
    }

    pub fn new(names: impl IntoIterator<Item = impl AsRef<str>>) -> Scrub {
        Scrub::made(names.into_iter().map(|n| Name::whole(n.as_ref())).collect())
    }

    fn made(mut names: Vec<Name>) -> Scrub {
        names.retain(|n| n.letters >= SHORTEST);
        names.sort_by(|a, b| (b.letters, &b.shape).cmp(&(a.letters, &a.shape)));
        names.dedup();
        let any = names.iter().map(|n| n.shape.as_str()).collect::<Vec<_>>().join("|");
        let edge = r"[^\p{Alphabetic}\p{N}]";
        let names =
            (!any.is_empty()).then(|| Regex::new(&format!("(?:^|{edge})(?P<gone>(?i:{any}))(?:$|{edge})")));
        Scrub { shut: matches!(names, Some(Err(_))), names: names.and_then(Result::ok), ..Scrub::default() }
    }

    /// Everything is looked for in the text as it came, and what overlaps goes as one. Cut out one kind after the
    /// other, a key that seems to begin inside a name left the rest of that name standing.
    pub fn clean(&self, text: &str) -> String {
        if self.shut {
            return "<withheld>".into();
        }
        let mut marks = shapes_in(text);
        marks.extend(self.names_in(text).chain(self.people.find(text)).map(|at| (at, "<name>")));
        replaced(text, marks)
    }

    /// The names, also two that share letters: the next is looked for from inside the last.
    fn names_in<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        let mut at = 0;
        std::iter::from_fn(move || {
            let found = self.names.as_ref()?.captures_at(text, at)?;
            let from = found.get(0)?.start();
            at = from + text[from..].chars().next()?.len_utf8();
            Some(found.name("gone")?.range())
        })
    }
}

fn in_config(config: &crate::config::Config) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let last = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    names.extend(crate::brand::home().as_deref().and_then(last));
    let account = |names: &mut Vec<String>, auth: &crate::config::ProviderAuth| {
        names.extend([&auth.token, &auth.email, &auth.host].into_iter().flatten().cloned());
        names.extend(auth.email.iter().filter_map(|e| Some(e.split_once('@')?.0.to_string())));
    };
    names.extend(config.env_tokens.values().cloned());
    for c in &config.connections {
        account(&mut names, &c.auth);
        names.extend(c.name.iter().chain(&c.workspaces).cloned());
        names.extend(c.tracker.iter().flat_map(|t| [&t.site, &t.email, &t.token]).flatten().cloned());
    }
    names.extend(config.repos.iter().filter_map(|r| r.path.as_deref().and_then(last)));
    for r in config.repos.iter().map(|r| &r.repo).chain(&config.ui.favourites).chain(config.ui.order.named())
    {
        names.push(r.repo.clone());
        if !r.is_local() {
            names.extend(r.workspace.split('/').map(str::to_string));
            names.push(r.workspace.clone());
        }
    }
    names.retain(|n| !PUBLIC.iter().any(|p| n.eq_ignore_ascii_case(p)));
    names
}

#[derive(PartialEq, Eq)]
struct Name {
    shape: String,
    letters: usize,
}

impl Name {
    fn whole(name: &str) -> Name {
        let name = name.trim();
        let any = format!("[{APOSTROPHES}]");
        let shape = regex::escape(name).replace(|c| APOSTROPHES.contains(c), &any);
        let letters = if name.is_ascii() { name.chars().count() } else { name.chars().count().max(SHORTEST) };
        Name { shape, letters }
    }

    fn owner(name: &str) -> Name {
        let Name { shape, letters } = Name::whole(name);
        match letters >= SHORTEST {
            true => Name { shape: format!("{shape}(?:[{APOSTROPHES}]?s)?"), letters },
            false => Name { shape: format!("{shape}[{APOSTROPHES}]?s"), letters: letters + 1 },
        }
    }

    fn words(name: &str, public: impl Fn(&str) -> bool) -> Vec<Name> {
        let mut found: Vec<Name> = Vec::new();
        for word in name.split(|c: char| !c.is_alphanumeric() && !APOSTROPHES.contains(c)) {
            let word = word.trim_matches(|c| APOSTROPHES.contains(c));
            let owned = word.strip_suffix(['s', 'S']);
            let owner = owned.map(|w| w.trim_end_matches(|c| APOSTROPHES.contains(c)));
            let apostrophe = owner != owned;
            let nobody = !apostrophe && (public(word) || PUBLIC.iter().any(|p| word.eq_ignore_ascii_case(p)));
            if word.is_empty() || nobody || word.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            found.push(Name::owner(owner.filter(|w| !w.is_empty()).unwrap_or(word)));
        }
        if !found.is_empty() {
            found.push(Name::whole(name));
        }
        found
    }
}

const SAYS: &str = r"^(?:index out of bounds: the len is \d+ but the index is \d+|attempt to [a-z -]+|called `[A-Za-z:]+\(\)` on an? `(?:None|Some|Ok|Err)` value|range (?:start|end) index \d+ out of range for slice of length \d+|slice index starts at \d+ but ends at \d+|(?:start |end )?byte index \d+ is (?:not a char boundary|out of bounds)|(?:start|end) of range [a-z ]+|already (?:mutably )?borrowed(?:: Borrow(?:Mut)?Error)?|RefCell already (?:mutably )?borrowed|assertion `left (?:==|!=) right` failed|internal error: entered unreachable code|not (?:yet )?implemented|explicit panic|capacity overflow|cannot access a Thread Local Storage value during or after destruction)";

pub(super) fn known(message: &str) -> String {
    static SAID: LazyLock<Regex> = LazyLock::new(|| Regex::new(SAYS).expect("a shape"));
    let (at, said) = message.split_once('\n').unwrap_or(("", message));
    let kept = SAID.find(said).map_or("", |f| f.as_str());
    let rest = if kept.len() == said.trim_end().len() { "" } else { " <text>" };
    format!("{at}\n{kept}{rest}").replace("\n ", "\n").trim().to_string()
}

type Mark = (Range<usize>, &'static str);

fn shapes_in(text: &str) -> Vec<Mark> {
    // `token=` is kept, so a run of letters that begins with it begins behind it.
    let (mut marks, mut kept) = (Vec::new(), HashMap::new());
    for (shape, left, takes) in SHAPES.iter() {
        let mut at = 0;
        while let Some(found) = shape.captures_at(text, at) {
            let gone = found.name("gone").or(found.get(0)).expect("a match has its whole");
            at = gone.end();
            if !takes(gone.as_str()) {
                continue;
            }
            if let Some(keep) = found.name("keep") {
                let behind = kept.entry(keep.start()).or_insert(keep.end());
                *behind = keep.end().max(*behind);
            }
            let start = kept.get(&gone.start()).copied().unwrap_or(gone.start());
            if start < gone.end() {
                marks.push((start..gone.end(), *left));
            }
        }
    }
    marks
}

/// `text` with one word for all that overlaps or touches, the word of the widest of it.
fn replaced(text: &str, mut marks: Vec<Mark>) -> String {
    marks.sort_by_key(|(at, _)| at.start);
    let (mut out, mut open) = (String::with_capacity(text.len()), 0);
    let mut marks = marks.into_iter().peekable();
    while let Some((mut whole, mut left)) = marks.next() {
        let mut widest = whole.len();
        while let Some((at, its)) = marks.next_if(|(at, _)| at.start <= whole.end) {
            whole.end = whole.end.max(at.end);
            if at.len() > widest {
                (widest, left) = (at.len(), its);
            }
        }
        out.push_str(&text[open..whole.start]);
        out.push_str(left);
        open = whole.end;
    }
    out.push_str(&text[open..]);
    out
}

#[cfg(test)]
mod tests {
    use super::OURS;

    #[test]
    fn what_a_release_build_calls_its_own_source_reads_as_ours() {
        let script = include_str!("../../../../scripts/release-env.sh");
        let mapped: Vec<&str> = script
            .split("--remap-path-prefix=")
            .skip(1)
            .filter_map(|m| m.split_whitespace().next()?.rsplit_once('='))
            .filter(|(from, _)| from.starts_with("$REPO") || from.starts_with("${CARGO"))
            .map(|(_, to)| to.trim_end_matches('"'))
            .collect();
        assert_eq!(mapped, ["/cargo", "/murdock"]);
        for to in mapped {
            assert!(OURS.contains(&format!("{to}/").as_str()), "{to} is missing from OURS");
        }
    }
}
