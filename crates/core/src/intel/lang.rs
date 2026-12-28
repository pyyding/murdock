//! The language a file is read as, and the pack that reads it.
//!
//! A language is a **pack** (`intel::pack`): a grammar compiled to WebAssembly, its highlight
//! query, its declaration query and the file names it claims. One registry, used twice: the
//! diff's colours (`desktop::highlight`) and this module's structure, so the settings screen
//! cannot tell the user something the parser disagrees with.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::SystemTime;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tree_sitter::Language;

use super::deps::plain;
use super::pack::{self, Pack};

/// A file this big is a build artefact, a lockfile or a vendored blob; parsing it would cost
/// more than reading it is worth.
pub const MAX_BYTES: usize = 512 * 1024;

/// One loaded pack, by its place in the registry. Cheap to copy and compare; what it is
/// called and what it reads are on the pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Lang(u16);

/// Every pack this process has loaded, never shrinking — a `Lang` is a place in it and stays
/// one — and the one of each language that reads files where nothing else is said.
#[derive(Default)]
struct Registry {
    packs: Vec<&'static Pack>,
    /// What the last load found, in its order: a removed, refused or retried pack is not in
    /// it, even though its `Lang` stays valid for whoever still holds one.
    current: Vec<Lang>,
    active: Vec<Lang>,
    claims: Claims,
    /// The languages of the app that are kept out (`pack::Loaded`).
    away: Vec<&'static str>,
}

/// The claims of the active packs, by what a file's name has to have in it: there are over a thousand, and every file
/// of a repository is asked about.
#[derive(Default)]
struct Claims {
    all: Vec<(Lang, &'static String)>,
    /// `.rb` for what a name ends in, `/go.mod` for a whole one, and `makefile` for one in any case.
    by: HashMap<String, Vec<usize>>,
    begin: Vec<usize>,
}

impl Claims {
    fn of(packs: impl Iterator<Item = (Lang, &'static Pack)>) -> Claims {
        let mut out = Claims::default();
        for (lang, claim) in packs.flat_map(|(l, p)| p.manifest.extensions.iter().map(move |c| (l, c))) {
            let at = out.all.len();
            out.all.push((lang, claim));
            if claim.starts_with('/') && claim.ends_with('*') {
                out.begin.push(at);
                continue;
            }
            let whole = claim.starts_with('/').then(|| claim.clone());
            out.by.entry(whole.unwrap_or_else(|| format!(".{claim}"))).or_default().push(at);
            if is_a_name(claim) {
                out.by.entry(claim.to_ascii_lowercase()).or_default().push(at);
            }
        }
        out
    }

    /// As `best_claim` says of all of them.
    fn best(&self, path: &str) -> Option<Lang> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let mut found = self.begin.clone();
        let mut look = |key: &str| found.extend(self.by.get(key).into_iter().flatten());
        look(&format!("/{name}"));
        let small = name.to_ascii_lowercase();
        look(&small);
        for (at, _) in name.match_indices('.') {
            look(&name[at..]);
            look(&small[..at]);
        }
        // Of two that claim it alike, the first.
        found.sort_unstable();
        best_claim(path, found.iter().map(|at| (self.all[*at].0, std::slice::from_ref(self.all[*at].1))))
    }
}

fn registry() -> &'static RwLock<Registry> {
    static REGISTRY: OnceLock<RwLock<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut reg = Registry::default();
        reg.take(pack::load_all());
        RwLock::new(reg)
    })
}

impl Registry {
    /// Fold a load in: a pack already held (same digest, same place) keeps its `Lang` unless it
    /// was put away as hung — a retried pack is read afresh — a new one is added, and the
    /// current and active sets are what this load found.
    fn take(&mut self, loaded: pack::Loaded) {
        let mut found = Vec::new();
        for p in loaded.packs {
            let same =
                self.packs.iter().position(|q| q.digest == p.digest && q.origin == p.origin && !q.is_hung());
            let ix = match same {
                Some(ix) => ix,
                None => {
                    self.packs.push(Box::leak(Box::new(p)));
                    self.packs.len() - 1
                }
            };
            found.push(Lang(ix as u16));
        }
        // Per language, in the order first seen: the version `[use]` names, else the last one
        // trusted (installed after bundled), so a fresh install reads at once.
        let mut names: Vec<&str> = Vec::new();
        for l in &found {
            let name = self.packs[l.0 as usize].manifest.name.as_str();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let active = names
            .iter()
            .filter_map(|name| {
                let of: Vec<Lang> = found
                    .iter()
                    .copied()
                    .filter(|l| self.packs[l.0 as usize].manifest.name == *name)
                    .collect();
                let picked = loaded.uses.get(*name).and_then(|v| {
                    of.iter().rev().copied().find(|l| &self.packs[l.0 as usize].manifest.version == v)
                });
                picked.or_else(|| of.last().copied())
            })
            .collect();
        self.active = active;
        self.current = found;
        self.away = loaded.away;
        // What a person added goes before a language of the app that claims the same files.
        let of = |l: &Lang| (*l, self.packs[l.0 as usize]);
        let (own, added): (Vec<_>, Vec<_>) =
            self.active.iter().map(of).partition(|(_, p)| p.origin == pack::Origin::Bundled);
        self.claims = Claims::of(added.into_iter().chain(own));
    }
}

/// Read the installed packs again — after `packs add`, `remove` or `use`, in this process or
/// another (`murdock://sync/packs`) — and forget every project's pins, read again on next use.
pub fn reload() {
    // Two at once: the one that read the folder first must not be the last to say what is in it.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    super::listed::reload();
    let loaded = pack::load_all();
    if let Ok(mut reg) = registry().write() {
        reg.take(loaded);
    }
    if let Ok(mut pins) = pins().lock() {
        pins.clear();
    }
    if let Ok(mut d) = decided_cache().lock() {
        d.clear();
    }
}

/// Reads files by `pack` as well, in this process and until the next `reload`: how one is tried before it is installed. A
/// language of the same name goes, and any other keeps the files it claims.
pub(super) fn with(pack: Pack) -> Lang {
    let (name, digest) = (pack.manifest.name.clone(), pack.digest.clone());
    let mut loaded = pack::load_all();
    loaded.packs.retain(|p| p.manifest.name != name);
    loaded.uses.remove(&name);
    loaded.packs.push(pack);
    let mut reg = registry().write().unwrap_or_else(|e| e.into_inner());
    reg.take(loaded);
    let is_it = |l: &&Lang| reg.packs[l.0 as usize].digest == digest;
    *reg.current.iter().rev().find(is_it).expect("it was taken")
}

/// What a project asks for in `.murdock/packs.toml`: `[use] java = "0.21.0"`. A project's file
/// only chooses among packs this machine already trusts; it never makes Murdock fetch or load a
/// grammar.
#[derive(Debug, Default, Clone, Deserialize)]
pub struct Pins {
    #[serde(default, rename = "use")]
    pub uses: BTreeMap<String, String>,
    /// `[extensions] h = "cpp"`: the language a file extension is read as in this project, over
    /// what the repository's own files suggest (`AMBIGUOUS`) and over the machine's claims.
    #[serde(default)]
    pub extensions: BTreeMap<String, String>,
}

/// A language and the extensions only it writes.
pub type Evidence = (&'static str, &'static [&'static str]);

/// Extensions more than one language writes, with the languages that do and the extensions
/// that only each of them writes: the evidence a repository's own files give. A `.h` in a
/// repository of `.cpp` files is C++; in one of `.c` files, C. Where both are found the one with
/// more files wins, as GitHub's linguist decides; where neither is, the machine's claim stands.
pub const AMBIGUOUS: &[(&str, &[Evidence])] = &[
    ("h", &[("cpp", &["cpp", "cc", "cxx", "hpp", "hxx"]), ("c", &["c"]), ("objc", &["m", "mm"])]),
    ("m", &[("objc", &["mm"]), ("matlab", &["mlx", "mat"])]),
    ("pl", &[("perl", &["pm", "t"]), ("prolog", &["pro"])]),
];

/// Of `AMBIGUOUS`, what a repository's files decide: extension → language name. Pure, so it
/// is tested on lists of paths.
pub fn decide<'a>(paths: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, String> {
    decide_of(paths.into_iter().map(|path| (path, 1)))
}

/// `decide`, of paths that each stand for a number of files.
pub fn decide_of<'a>(paths: impl IntoIterator<Item = (&'a str, usize)>) -> BTreeMap<String, String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (path, n) in paths {
        let file = path.rsplit('/').next().unwrap_or(path);
        if let Some((_, ext)) = file.rsplit_once('.') {
            *counts.entry(ext).or_default() += n;
        }
    }
    let mut out = BTreeMap::new();
    for (ext, langs) in AMBIGUOUS {
        let scored = langs.iter().map(|(name, own)| {
            (*name, own.iter().map(|e| counts.get(e).copied().unwrap_or(0)).sum::<usize>())
        });
        // The first listed wins a tie: C++ over C, since C++ headers are the ones C reads wrong.
        let best = scored.fold(None::<(&str, usize)>, |best, (name, n)| match best {
            Some((_, m)) if m >= n => best,
            _ if n > 0 => Some((name, n)),
            _ => best,
        });
        if let Some((name, _)) = best {
            out.insert(ext.to_string(), name.to_string());
        }
    }
    out
}

/// Each repository's decisions, by its root.
type Decided = Mutex<HashMap<PathBuf, Arc<BTreeMap<String, String>>>>;

fn decided_cache() -> &'static Decided {
    static DECIDED: OnceLock<Decided> = OnceLock::new();
    DECIDED.get_or_init(Default::default)
}

/// What the repository at `root` decides for its ambiguous extensions, worked out once a run
/// (one `git ls-files`) and again after `reload`.
pub fn decided(root: &Path) -> Arc<BTreeMap<String, String>> {
    if let Ok(cache) = decided_cache().lock()
        && let Some(d) = cache.get(root)
    {
        return d.clone();
    }
    let files = repo_files(root);
    let d = Arc::new(decide(files.iter().map(String::as_str)));
    if let Ok(mut cache) = decided_cache().lock() {
        cache.insert(root.to_path_buf(), d.clone());
    }
    d
}

/// How long a repository's file list is trusted before it is listed again: the survey and the
/// `.h` decision both read it, and Settings opens and closes far more often than files are added.
const FILES_FRESH: std::time::Duration = std::time::Duration::from_secs(60);

type FileCache = Mutex<HashMap<PathBuf, (std::time::Instant, Arc<Vec<String>>)>>;

fn files_cache() -> &'static FileCache {
    static FILES: OnceLock<FileCache> = OnceLock::new();
    FILES.get_or_init(Default::default)
}

/// The repository's tracked files, one `git ls-files` a minute at most, shared by everything that
/// asks: which languages are there (`ready`) and the ambiguous extensions (`decided`).
pub fn repo_files(root: &Path) -> Arc<Vec<String>> {
    if let Ok(cache) = files_cache().lock()
        && let Some((at, files)) = cache.get(root)
        && at.elapsed() < FILES_FRESH
    {
        return files.clone();
    }
    // What could not be listed is asked again: a clone may be on its way there.
    let Ok(files) = crate::git::Git::open(root).and_then(|g| g.tracked_files()) else {
        return Arc::default();
    };
    let files = Arc::new(files);
    if let Ok(mut cache) = files_cache().lock() {
        cache.insert(root.to_path_buf(), (std::time::Instant::now(), files.clone()));
    }
    files
}

/// The pins file of the project at `root`.
pub fn pins_file(root: &Path) -> PathBuf {
    crate::brand::shared(root, "packs.toml")
}

/// Each project's pins as last read, with the file's mtime then.
type PinCache = Mutex<HashMap<PathBuf, (Option<SystemTime>, std::time::Instant, Arc<Pins>)>>;

/// How long a project's pins file is taken as unchanged before it is stat'ed again.
const PINS_FRESH: std::time::Duration = std::time::Duration::from_secs(1);

fn pins() -> &'static PinCache {
    static PINS: OnceLock<PinCache> = OnceLock::new();
    PINS.get_or_init(Default::default)
}

/// The project's pins, read again when the file changes. A file that does not parse pins
/// nothing, and says so once in the log.
pub fn project_pins(root: &Path) -> Arc<Pins> {
    // Looked at for every file an index build reads: the file is stat'ed at most once a second,
    // not once a file.
    if let Ok(cache) = pins().lock()
        && let Some((_, checked, p)) = cache.get(root)
        && checked.elapsed() < PINS_FRESH
    {
        return p.clone();
    }
    let path = pins_file(root);
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    if let Ok(mut cache) = pins().lock()
        && let Some((at, checked, p)) = cache.get_mut(root)
        && *at == modified
    {
        *checked = std::time::Instant::now();
        return p.clone();
    }
    let read = match modified {
        None => Pins::default(),
        Some(_) => plain::text(&path)
            .map_err(anyhow::Error::from)
            .and_then(|t| toml::from_str::<Pins>(&t).map_err(anyhow::Error::from))
            .unwrap_or_else(|e| {
                tracing::warn!(target: "murdock::intel", "{}: {e:#}; no version pinned", path.display());
                Pins::default()
            }),
    };
    let read = Arc::new(read);
    if let Ok(mut cache) = pins().lock() {
        cache.insert(root.to_path_buf(), (modified, std::time::Instant::now(), read.clone()));
    }
    read
}

/// Pin `name` to `version` in the project at `root` (`None` takes the pin out): the file a
/// team commits so everyone reads its code with the same grammar. Comments in it survive.
pub fn set_pin(root: &Path, name: &str, version: Option<&str>) -> anyhow::Result<()> {
    use anyhow::Context as _;
    let path = pins_file(root);
    let text = match plain::text(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => format!(
            "# The grammar version {} reads this project's languages with, where it is not the\n\
             # machine's own pick. Only packs a machine already trusts are used: add one with\n\
             # `{} packs add NAME --rev TAG`.\n\n[use]\n",
            crate::brand::NAME,
            crate::brand::CLI
        ),
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    let mut doc: toml_edit::DocumentMut = text.parse().with_context(|| path.display().to_string())?;
    let table = doc
        .entry("use")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .with_context(|| format!("{}: [use] is not a table", path.display()))?;
    match version {
        Some(v) => {
            table.insert(name, toml_edit::value(v));
        }
        None => {
            table.remove(name);
        }
    }
    std::fs::create_dir_all(path.parent().expect("a .murdock directory"))?;
    std::fs::write(&path, doc.to_string()).with_context(|| path.display().to_string())?;
    Ok(())
}

/// A project's pin this machine cannot honour: the version it names is not installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmet {
    pub name: String,
    pub version: String,
}

/// The pins of the project at `root` that no loaded pack meets.
pub fn unmet_pins(root: &Path) -> Vec<Unmet> {
    project_pins(root)
        .uses
        .iter()
        .filter(|(name, version)| Lang::version(name, version).is_none())
        .map(|(name, version)| Unmet { name: name.clone(), version: version.clone() })
        .collect()
}

/// Of `claimants`, the one that claims `path`. The one rule for which pack reads a file, also used to say which catalog
/// language a file would be read by.
///
/// The longest suffix wins: `.component.html` over `.html`. A claim that begins with a capital is a file's name as well,
/// in either case: `Makefile` claims `makefile`, over any suffix, and `Makefile.local` where no suffix does. One behind a
/// slash is a name and nothing else: `/go.mod`, or, where no suffix is claimed, what one begins with: `/.env.*`.
pub fn best_claim<'a, T: Copy>(
    path: &str,
    claimants: impl IntoIterator<Item = (T, &'a [String])>,
) -> Option<T> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut best: Option<((u8, usize), T)> = None;
    for (who, claims) in claimants {
        for claim in claims {
            let Some(strength) = claimed(name, claim) else { continue };
            if best.is_none_or(|(had, _)| (strength, claim.len()) > had) {
                best = Some(((strength, claim.len()), who));
            }
        }
    }
    best.map(|(_, who)| who)
}

fn claimed(name: &str, claim: &str) -> Option<u8> {
    if let Some(whole) = claim.strip_prefix('/') {
        // What a name begins with says less than what it ends in: `BUILD.md` is Markdown, not Bazel's.
        return match whole.strip_suffix('*') {
            Some(start) => name.starts_with(start).then_some(0),
            None => (name == whole).then_some(2),
        };
    }
    let before = |at: usize| at > 0 && name.as_bytes()[at - 1] == b'.';
    let suffix = name.ends_with(claim) && before(name.len() - claim.len());
    if !is_a_name(claim) {
        return suffix.then_some(1);
    }
    let start = name.get(..claim.len()).filter(|s| s.eq_ignore_ascii_case(claim));
    match start.map(|_| name.as_bytes().get(claim.len())) {
        Some(None) => Some(2),
        _ if suffix => Some(1),
        Some(Some(b'.')) => Some(0),
        _ => None,
    }
}

/// Whether a claim is a file's whole name, and not only what one ends in. One letter is an ending: `R`.
pub fn is_a_name(claim: &str) -> bool {
    claim.len() > 1 && claim.starts_with(|c: char| c.is_ascii_uppercase())
}

/// A claim as it is shown: `.rb`, `Makefile`.
pub fn shown(claim: &str) -> String {
    if let Some(whole) = claim.strip_prefix('/') {
        return whole.to_string();
    }
    if is_a_name(claim) { claim.to_string() } else { format!(".{claim}") }
}

impl Lang {
    /// Every language this run of Murdock reads, one pack each: the bundled packs, and the ones
    /// the user has installed and trusted (`murdock packs`). Printed by `murdock intel index`
    /// and listed in **Settings › Languages**.
    pub fn all() -> Vec<Lang> {
        registry().read().map(|r| r.active.clone()).unwrap_or_default()
    }

    /// Every pack the last load found, other versions of a language included: what a
    /// project's pin can pick from.
    pub fn every() -> Vec<Lang> {
        registry().read().map(|r| r.current.clone()).unwrap_or_default()
    }

    /// Let go of every grammar nobody has read with for `idle` (`pack::sweep`). How many went.
    pub fn sweep(idle: std::time::Duration) -> usize {
        let packs: Vec<&'static Pack> = registry().read().map(|r| r.packs.clone()).unwrap_or_default();
        super::pack::sweep(&packs, idle)
    }

    pub fn pack(self) -> &'static Pack {
        registry().read().map(|r| r.packs[self.0 as usize]).expect("language registry")
    }

    /// The language of that name, as `murdock highlight` prints it.
    pub fn named(name: &str) -> Option<Lang> {
        // Under the lock, without copying the list: asked once per injected range.
        let reg = registry().read().ok()?;
        reg.active.iter().copied().find(|l| reg.packs[l.0 as usize].manifest.name == name)
    }

    /// That version of a language, if a loaded pack is it — the bundled one, or an installed
    /// one whether or not it is the version read by default.
    pub fn version(name: &str, version: &str) -> Option<Lang> {
        let every = Lang::every();
        // A version both bundled and installed is read from the installed copy, as `all` does.
        every.into_iter().rev().find(|l| l.name() == name && l.pack().manifest.version == version)
    }

    /// The language a path is in, or `None` for one no pack reads. The longest suffix wins,
    /// so `books.component.html` is Angular's while `index.html` stays HTML's.
    pub fn of_path(path: &str) -> Option<Lang> {
        // Read under the lock rather than through `all`: this runs for every file of a change.
        registry().read().ok()?.claims.best(path)
    }

    /// The other language that claims the file as closely as this one, or closer.
    pub(super) fn rival(self, path: &str) -> Option<Lang> {
        let claims = |l: Lang| (l, l.pack().manifest.extensions.as_slice());
        let others = Lang::all().into_iter().filter(|l| *l != self);
        best_claim(path, others.chain([self]).map(claims)).filter(|l| *l != self)
    }

    /// The languages of the app that are kept out, by name.
    pub(super) fn away() -> Vec<&'static str> {
        registry().read().map(|r| r.away.clone()).unwrap_or_default()
    }

    /// The language an injection names — `javascript` from HTML's `<script>`, `py` or `rust` off
    /// a Markdown fence: a pack's name, a common alias, or a file extension a pack claims. Case is
    /// ignored; `None` leaves that range in the host language's colours.
    pub fn injected(name: &str) -> Option<Lang> {
        let name = name.trim().to_ascii_lowercase();
        let alias = match name.as_str() {
            "js" | "node" | "mjs" | "cjs" => "javascript",
            "ts" => "typescript",
            "jsx" => "javascript",
            "css" | "sass" => "scss",
            "sh" | "shell" | "zsh" | "console" => "bash",
            "py" | "python3" => "python",
            "rs" => "rust",
            "yml" => "yaml",
            "cs" | "c#" => "csharp",
            "golang" => "go",
            "c++" | "cxx" | "cc" => "cpp",
            "md" => "markdown",
            "jsonc" | "json5" => "json",
            other => other,
        };
        Lang::named(alias).or_else(|| Lang::of_path(&format!("x.{name}")))
    }

    /// The language that the project at `root` names for the file's extension, or that its files decide on, where this
    /// machine has it.
    pub(super) fn chosen_in(root: &Path, path: &str) -> Option<Lang> {
        let (_, ext) = path.rsplit('/').next()?.rsplit_once('.')?;
        let by_files =
            || AMBIGUOUS.iter().any(|(e, _)| *e == ext).then(|| decided(root).get(ext).cloned()).flatten();
        Lang::named(&project_pins(root).extensions.get(ext).cloned().or_else(by_files)?)
    }

    /// The language a path of the project at `root` is in: as `of_path`, read with the version
    /// the project pins where this machine has it.
    pub fn of_path_in(root: &Path, path: &str) -> Option<Lang> {
        let pins = project_pins(root);
        let lang = Lang::chosen_in(root, path).or_else(|| Lang::of_path(path))?;
        match pins.uses.get(lang.name()) {
            Some(v) if &lang.pack().manifest.version != v => {
                Some(Lang::version(lang.name(), v).unwrap_or(lang))
            }
            _ => Some(lang),
        }
    }

    /// The file extensions read as this language, in the order the settings screen lists them.
    pub fn extensions(self) -> Vec<&'static str> {
        self.pack().manifest.extensions.iter().map(String::as_str).collect()
    }

    /// What a reader gets from this grammar, in the app's own words.
    pub fn note(self) -> &'static str {
        &self.pack().manifest.note
    }

    /// The grammar's name, as `murdock highlight` and `murdock intel` print it.
    pub fn name(self) -> &'static str {
        &self.pack().manifest.name
    }

    /// The languages whose code calls each other's by name, under one name (`[conventions] family`).
    pub fn family(self) -> &'static str {
        match self.pack().manifest.conventions.family.as_str() {
            "" => self.name(),
            family => family,
        }
    }

    /// Whether the code index reads this language at all. A `package-lock.json` and a
    /// changelog hold no declaration and no name anybody calls; parsing them is work whose
    /// result is an empty entry.
    pub fn indexed(self) -> bool {
        self.pack().manifest.indexed
    }

    /// Whether the pack names this language's declarations — the languages whose changed
    /// lines resolve to a symbol rather than to a file.
    pub fn declares(self) -> bool {
        let pack = self.pack();
        pack.tags.is_some() || pack.words.as_ref().is_some_and(super::words::Words::declares)
    }

    /// Whether names in its files are looked up by what is declared.
    pub fn looks_up(self) -> bool {
        self.indexed() && self.declares()
    }

    /// Whether a name that is not found there is known to be nothing else: its variables are read too.
    pub fn reads_variables(self) -> bool {
        self.looks_up() && self.pack().locals.is_some()
    }

    /// Whether what is declared under a name goes before any line that only writes it: its variables are known.
    pub fn knows_locals(self) -> bool {
        self.reads_variables()
            || self.looks_up() && self.pack().words.as_ref().is_some_and(super::words::Words::knows_locals)
    }

    /// Case tells no two names of it apart: `Total` is `TOTAL`.
    pub fn any_case(self) -> bool {
        self.pack().words.as_ref().is_some_and(|words| words.rules.any_case)
    }

    /// The grammar, loaded on first use. `None` when the pack's parser would not load, with the
    /// reason logged once and shown by `murdock packs`, and for a language read by its words.
    pub fn language(self) -> Option<Language> {
        self.pack().language()
    }
}

impl Serialize for Lang {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Lang {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Lang, D::Error> {
        let name = String::deserialize(d)?;
        Lang::named(&name).ok_or_else(|| serde::de::Error::custom(format!("no language pack {name:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_claimed_by_its_name_then_its_ending_then_what_its_name_starts_with() {
        let claims: [(&str, Vec<String>); 5] = [
            ("html", vec!["html".into()]),
            ("angular", vec!["component.html".into()]),
            ("make", vec!["mk".into(), "Makefile".into()]),
            ("toml", vec!["toml".into(), "lock".into()]),
            ("r", vec!["r".into(), "R".into()]),
        ];
        let of = |path: &str| best_claim(path, claims.iter().map(|(who, c)| (*who, c.as_slice())));
        assert_eq!(of("a/books.component.html"), Some("angular"));
        assert_eq!(of("index.html"), Some("html"));
        assert_eq!(of("src/Makefile"), Some("make"));
        assert_eq!(of("makefile"), Some("make"));
        assert_eq!(of("Makefile.local"), Some("make"));
        assert_eq!(of("Makefile.toml"), Some("toml"), "cargo-make's file is no Makefile");
        assert_eq!(of("Makefiles"), None);
        assert_eq!(of("a/plot.R"), Some("r"));
        assert_eq!((of("gen/R.txt"), of("R")), (None, None), "Android's file is no R");
        assert_eq!(of("html"), None);
        let claims = [
            ("go", vec!["/go.mod".to_string()]),
            ("env", vec!["/.env".into(), "/.env.*".into()]),
            ("md", vec!["md".into()]),
        ];
        let of = |path: &str| best_claim(path, claims.iter().map(|(who, c)| (*who, c.as_slice())));
        assert_eq!((of("a/go.mod"), of("cargo.mod"), of("x.go.mod")), (Some("go"), None, None));
        assert_eq!((of(".env"), of(".env.local"), of("a.env")), (Some("env"), Some("env"), None));
        assert_eq!(of(".env.md"), Some("md"), "an ending says more");
        assert_eq!(of("été"), None);
    }

    /// Whatever a file is called, the one who reads it is the one that `best_claim` says of all that are here.
    #[test]
    fn a_name_is_looked_up_as_every_claim_would_say() {
        let all = Lang::all();
        assert!(all.len() > 200, "{}", all.len());
        let slow =
            |path: &str| best_claim(path, all.iter().map(|l| (*l, l.pack().manifest.extensions.as_slice())));
        let claims: Vec<&String> = all.iter().flat_map(|l| &l.pack().manifest.extensions).collect();
        for claim in &claims {
            let bare = claim.trim_matches(['/', '*']);
            for name in [
                bare.to_string(),
                format!("x.{bare}"),
                format!("X.y.{bare}"),
                format!("{bare}.local"),
                format!("{bare}.md"),
                format!("{bare}x"),
                format!("x{bare}"),
                format!(".{bare}"),
                bare.to_ascii_lowercase(),
                bare.to_ascii_uppercase(),
                format!("é.{bare}"),
            ] {
                let path = format!("a.b/{name}");
                assert_eq!(Lang::of_path(&path).map(Lang::name), slow(&path).map(Lang::name), "{path}");
            }
        }
    }

    /// The person's own pack goes before one of the app that claims the same files.
    #[test]
    fn what_a_person_added_reads_its_files_before_the_app_does() {
        let bundled = Lang::named("angular").unwrap().pack();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/scss");
        let mut own = pack::read_dir(&dir, pack::Origin::Installed(dir.clone())).unwrap();
        own.manifest.extensions = bundled.manifest.extensions.clone();
        let mut packs = pack::load_all();
        packs.packs.push(own);
        packs.packs.last_mut().unwrap().manifest.name = "mine".into();
        let mut reg = Registry::default();
        reg.take(packs);
        let by = reg.claims.best("a.component.html").unwrap();
        assert_eq!(reg.packs[by.0 as usize].manifest.name, "mine");
    }

    #[test]
    fn a_repository_decides_what_its_headers_are() {
        let d = |paths: &[&str]| decide(paths.iter().copied()).get("h").cloned();
        assert_eq!(d(&["src/a.cpp", "src/a.h", "src/b.hpp"]).as_deref(), Some("cpp"));
        assert_eq!(d(&["src/a.c", "src/a.h"]).as_deref(), Some("c"));
        assert_eq!(d(&["a.c", "b.c", "c.c", "d.cpp", "x.h"]).as_deref(), Some("c"), "more C files");
        assert_eq!(d(&["a.c", "b.cc", "x.h"]).as_deref(), Some("cpp"), "a tie is C++'s");
        assert_eq!(d(&["x.h", "README.md"]), None, "no evidence: the machine's claim stands");
    }

    /// `[extensions]` in the project's file names the language outright, over the evidence.
    #[test]
    fn a_project_can_name_an_extensions_language() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".murdock")).unwrap();
        // Not a checkout: no evidence, so `.rs` is Rust's as on the machine...
        assert_eq!(Lang::of_path_in(root, "a.rs").map(|l| l.name()), Some("rust"));
        // ...until the project says `.rs` is read as TOML, a language this build has.
        std::fs::write(pins_file(root), "[extensions]\nrs = \"toml\"\n").unwrap();
        pins().lock().unwrap().clear();
        assert_eq!(Lang::of_path_in(root, "a.rs").map(|l| l.name()), Some("toml"));
        // A language the machine does not read leaves the file to what claims it.
        std::fs::write(pins_file(root), "[extensions]\nrs = \"nosuch\"\n").unwrap();
        pins().lock().unwrap().clear();
        assert_eq!(Lang::of_path_in(root, "a.rs").map(|l| l.name()), Some("rust"));
    }

    /// A pack the last load did not find — removed, refused, or put away as hung and retried —
    /// is no longer one a pin can pick, and a retried pack is read afresh.
    #[test]
    fn a_reload_forgets_what_it_no_longer_finds() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/angular");
        let read = || pack::read_dir(&dir, pack::Origin::Installed(dir.clone())).unwrap();
        let loaded = |packs: Vec<Pack>| pack::Loaded { packs, uses: BTreeMap::new(), away: Vec::new() };
        let mut reg = Registry::default();
        reg.take(loaded(vec![read()]));
        assert_eq!(reg.current.len(), 1);
        let first = reg.current[0];

        reg.take(loaded(vec![]));
        assert!(reg.current.is_empty() && reg.active.is_empty(), "removed: nothing to pick");

        reg.take(loaded(vec![read()]));
        assert_eq!(reg.current, vec![first], "the same bytes keep their place");

        let held = reg.packs[first.0 as usize];
        // Mark it hung the way the watch does, then load it again as `packs retry` would.
        pack::mark_hung_for_test(held);
        reg.take(loaded(vec![read()]));
        assert_ne!(reg.current, vec![first], "a hung pack is not reused");
        assert!(!reg.packs[reg.current[0].0 as usize].is_hung());
    }

    #[test]
    fn a_project_pins_only_among_packs_this_machine_has() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let rust = Lang::named("rust").unwrap();
        let version = rust.pack().manifest.version.clone();
        assert_eq!(Lang::of_path_in(root, "src/main.rs"), Some(rust), "no pins file: the machine's pick");

        set_pin(root, "rust", Some(&version)).unwrap();
        assert_eq!(Lang::of_path_in(root, "src/main.rs"), Some(rust));
        assert!(unmet_pins(root).is_empty());

        // A version nobody installed: still read, with what is here, and said to be missing.
        // The mtime check reads the file again; a second write in the same tick is not trusted
        // to change it, so the cache is cleared the way `reload` does.
        set_pin(root, "rust", Some("0.0.1")).unwrap();
        pins().lock().unwrap().clear();
        assert_eq!(Lang::of_path_in(root, "src/main.rs"), Some(rust));
        assert_eq!(unmet_pins(root), vec![Unmet { name: "rust".into(), version: "0.0.1".into() }]);

        let text = std::fs::read_to_string(pins_file(root)).unwrap();
        assert!(text.starts_with("# ") && text.contains("rust = \"0.0.1\""), "{text}");
        set_pin(root, "rust", None).unwrap();
        pins().lock().unwrap().clear();
        assert!(unmet_pins(root).is_empty());
    }
}
