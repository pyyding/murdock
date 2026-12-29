//! Language packs: a grammar and its queries, loaded at runtime.
//!
//! A pack is a directory — `pack.toml`, `parser.wasm`, `highlights.scm` and, when the language
//! has declarations worth naming, `tags.scm` (`docs/code-intelligence.md`, "Language packs"). One of a
//! language with no parser has `words.toml` in their place (`intel::words`).
//! The parser is WebAssembly run by tree-sitter's own wasmtime store, so a pack never puts
//! native code in Murdock's process: the worst a bad one can do is parse wrongly or slowly.
//!
//! Two sources, and nothing else is ever read:
//!
//! - **Bundled** packs are `packs/` of Murdock's own repository, carried in the binary by
//!   `build.rs`. They are as trusted as the binary is. A parser is packed there, and is unpacked and checked
//!   when a file needs it.
//! - **Installed** packs are the ones the user put under `~/.config/<ID>/packs/` with
//!   `murdock packs install DIR`, which records the pack's digest in `trusted.toml`. A pack
//!   whose files no longer hash to what was trusted is not loaded. A repository's own files
//!   are never a pack source: a cloned project cannot make Murdock load a grammar.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tree_sitter::wasmtime::Engine;
use tree_sitter::{Language, ParseOptions, ParseState, Parser, Query, Tree, WasmStore};
use tree_sitter_highlight::HighlightConfiguration;

use super::words::Words;
use crate::work::Ran;

/// The `format` of `pack.toml` this Murdock reads. A pack written for a later one is refused
/// rather than half-read.
pub const FORMAT: u32 = 1;

/// The files a pack is made of. Anything else in its directory is not read, not copied on
/// install and not part of its digest.
pub const FILES: &[&str] = &[
    "pack.toml",
    "parser.wasm",
    "highlights.scm",
    "tags.scm",
    "injections.scm",
    "refs.scm",
    "locals.scm",
    WORDS,
];

/// In the place of a parser: the rules by which a language is read that has none (`intel::words`).
pub const WORDS: &str = "words.toml";

/// A pack the binary carries: its files but the parser, by name, and that.
struct Carried {
    name: &'static str,
    /// None where it is fetched: only in a build without `packs/inside`.
    parser: Option<Wasm>,
    files: &'static [(&'static str, &'static str)],
}

/// A build has only the first where `packs/inside` is gone, and a release that has it only the second.
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum Wasm {
    Whole(&'static [u8]),
    /// By zstd.
    Packed(&'static [u8]),
}

const CARRIED: &[Carried] = include!(concat!(env!("OUT_DIR"), "/carried_packs.rs"));

/// What the binary carries where there is no `packs/inside`.
#[cfg(debug_assertions)]
const WITHOUT_INSIDE: &[Carried] = include!(concat!(env!("OUT_DIR"), "/carried_without_inside.rs"));

/// Set, a debug build is as one without `packs/inside`: its languages come by download.
pub const BY_DOWNLOAD: &str = crate::env_var!("PACKS_BY_DOWNLOAD");

fn carried() -> &'static [Carried] {
    #[cfg(debug_assertions)]
    if std::env::var_os(BY_DOWNLOAD).is_some() {
        return WITHOUT_INSIDE;
    }
    CARRIED
}

/// Whether the binary carries a pack of that name, with its parser or without.
pub(super) fn is_carried(name: &str) -> bool {
    carried().iter().any(|c| c.name == name)
}

/// Whether a language of that name is in the app whole, and nothing of it has to be fetched.
pub fn is_inside(name: &str) -> bool {
    carried().iter().any(|c| c.name == name && c.parser.is_some())
}

/// The carried files of the pack `name`, without its parser.
pub fn catalog_pack(name: &str) -> Option<BTreeMap<String, Vec<u8>>> {
    let carried = carried().iter().find(|c| c.name == name)?;
    Some(carried.files.iter().map(|(n, text)| (n.to_string(), text.as_bytes().to_vec())).collect())
}

/// What the pack `name` says of itself, where the language is in the app whole.
pub(super) fn inside(name: &str) -> Option<Manifest> {
    let carried = carried().iter().find(|c| c.name == name && c.parser.is_some())?;
    toml::from_str(carried.files.iter().find(|(n, _)| *n == "pack.toml")?.1).ok()
}

/// A parser as it was before it was packed, or why these bytes are not that one: `sha256` is of the parser.
pub fn unpacked(packed: &[u8], sha256: &str) -> Result<Vec<u8>> {
    let mut wasm = Vec::new();
    let read = ruzstd::decoding::StreamingDecoder::new(packed)
        .map_err(|e| anyhow!("{e}"))
        .and_then(|mut stream| Ok(std::io::Read::read_to_end(&mut stream, &mut wasm)?));
    read.context("it is damaged and cannot be unpacked")?;
    is_the_one(&wasm, sha256)?;
    Ok(wasm)
}

fn is_the_one(wasm: &[u8], sha256: &str) -> Result<()> {
    let is = crate::text::sha256(wasm);
    if is != sha256 {
        bail!("parser.wasm hashes to {is}, not the parser_sha256 its pack.toml names");
    }
    Ok(())
}

/// `[conventions]` of a `pack.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Conventions {
    /// What sits between a receiver and the member it reaches: `.`, `::`, `->` (`?.` and `!!.`
    /// are `.` with a mark on the receiver). `->` counts only written against its receiver, as
    /// a spaced one is an arrow.
    pub member_access: Vec<String>,
    /// The words for the object a method runs on, or its base: a call on one is the class's own.
    pub self_words: Vec<String>,
    /// What opens an annotation or decorator (`@Query()`): the word after it is not a type of
    /// the header it sits in. Empty for a language that has none.
    pub annotation: String,
    /// Whether the language's types are capitalised by convention: a lowercase word read where
    /// a type would be (`private readonly svc = …`) is then a modifier, not a type. False for a
    /// language whose types are not (C, Go).
    pub types_capitalised: bool,
    /// The languages that call each other's code by name share a family (`web`, `jvm`,
    /// `native`): a call stays inside its own. Empty: the language is a family of its own.
    pub family: String,
    /// Whether an object is made by calling its type, with no `new` (`Svc()` in Kotlin and Swift).
    pub constructs_by_call: bool,
    /// The names a constructor is declared by, beside the class's own name (Java's).
    pub constructors: Vec<String>,
    /// What a function that makes the type named after it starts with: Go's `NewServer()` makes a
    /// `Server`. Empty for a language with no such custom.
    pub makers: Vec<String>,
    /// Whether a method is only ever called on a receiver or a path, never bare (Rust's
    /// `self.load()`, `Self::load()`), and a free function never after a `.`.
    pub methods_need_receiver: bool,
    /// Whether one type's methods are spread over many files that each name it (Rust's `impl`):
    /// two files declaring a type of one name are then the same type.
    pub types_span_files: bool,
    /// The generic types whose members are those of what they hold (Rust's `Box<T>`, `Arc<T>`).
    pub holders: Vec<String>,
    /// The methods of a library's type that hand the function they are given the one thing the type
    /// holds, first: `map` of `Option<Plan>`.
    pub hands_on: Vec<String>,
    /// The generic types that one value is taken out of before it is used (Rust's `Result<T>` by
    /// `?`, TypeScript's `Promise<T>` by `await`), as `@open` and `@opened` say where.
    pub openers: Vec<String>,
    /// The nodes between the key of an object (`@def.key`) and the declaration it is a part of: with any other between,
    /// it is a key of something else.
    pub keys_through: Vec<String>,
}

impl Default for Conventions {
    fn default() -> Self {
        Conventions {
            member_access: vec![".".into(), "::".into(), "->".into()],
            self_words: ["this", "self", "Self", "super"].iter().map(|w| w.to_string()).collect(),
            annotation: "@".into(),
            types_capitalised: true,
            family: String::new(),
            constructs_by_call: false,
            constructors: ["constructor", "init", "__init__"].iter().map(|w| w.to_string()).collect(),
            makers: Vec::new(),
            methods_need_receiver: false,
            types_span_files: false,
            holders: Vec::new(),
            hands_on: Vec::new(),
            openers: Vec::new(),
            keys_through: Vec::new(),
        }
    }
}

impl Conventions {
    pub fn is_default(&self) -> bool {
        *self == Conventions::default()
    }
}

/// `pack.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    /// What Murdock calls the language; also the key an installed pack replaces a bundled one by.
    pub name: String,
    /// The pack's own version, printed beside it and part of the index's cache key.
    pub version: String,
    /// The grammar's export: the wasm module defines `tree_sitter_<grammar>`.
    pub grammar: String,
    /// sha256 of `parser.wasm`, written by `scripts/build-packs.sh`: a pack whose parser is not
    /// the one its manifest names is refused, so a bundled binary stays tied to its `[source]`.
    pub parser_sha256: String,
    /// File-name suffixes after a `.`: `rs`, `component.html`. The longest claim wins. None for a language that is only
    /// written inside others.
    pub extensions: Vec<String>,
    /// Whether the code index reads files of this language.
    #[serde(default)]
    pub indexed: bool,
    /// Node kinds whose text is searched for identifier-shaped words, for grammars that hand
    /// code back as text (an HTML attribute value holding an Angular expression).
    #[serde(default)]
    pub text_nodes: Vec<String>,
    /// One line for **Settings › Languages**.
    #[serde(default)]
    pub note: String,
    /// How the language writes what the walk to front doors reads as text: member access,
    /// the object a method runs on, annotations. The defaults are what most languages share; a
    /// language that differs says so here, not in Murdock's code.
    #[serde(default, skip_serializing_if = "Conventions::is_default")]
    pub conventions: Conventions,
    /// Where the grammar was built from: `crate` (at `version`) and `crate_sha256`, or `git`
    /// and `rev`, with `subdir` and `license`. `scripts/build-packs.sh` reads it.
    #[serde(default)]
    pub source: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Bundled,
    Installed(PathBuf),
    /// Downloaded by `packs add` and not yet installed: where it came from.
    Downloaded(String),
}

impl Origin {
    pub fn label(&self) -> String {
        match self {
            Origin::Bundled => "bundled".into(),
            Origin::Installed(p) => format!("installed at {}", p.display()),
            Origin::Downloaded(from) => format!("downloaded from {from}"),
        }
    }
}

/// A query as it is in the binary, or as it was read.
type Text = Cow<'static, str>;
/// The text files of a pack, by name.
type Texts = BTreeMap<String, Text>;

pub struct Pack {
    pub manifest: Manifest,
    pub highlights: Text,
    pub tags: Option<Text>,
    /// `injections.scm`: the ranges of a file that another language reads — a `<script>` in
    /// HTML, a fenced block in Markdown — by that language's name (`Lang::injected`).
    pub injections: Option<Text>,
    /// `refs.scm` and `locals.scm`: what each reference does and the locals it may mean
    /// (`intel::facts`). The walk to front doors reads these instead of a line's text.
    pub refs: Option<Text>,
    pub locals: Option<Text>,
    /// How it is read where it has no parser. Then it has no queries either.
    pub words: Option<Words>,
    pub origin: Origin,
    /// sha256 over the pack's files; what `trusted.toml` records for an installed pack.
    pub digest: String,
    /// The files exactly as read, which is what install writes: the bytes hashed, shown and
    /// trusted are the bytes that land, with no second read of the source. Empty for one the binary carries.
    files: BTreeMap<String, Vec<u8>>,
    /// Where the binary has its parser. What is unpacked goes again once the grammar is loaded.
    carried: Option<Wasm>,
    /// The grammar and its queries compiled against it, each on first use: loading a grammar
    /// compiles its WebAssembly, which a run that reads no file of the language never pays.
    /// Let go of once nothing has used it for a while (`sweep`): a big grammar's tables are tens
    /// of megabytes, and a page of another language may be all that is read for hours.
    loaded: Mutex<Option<Held>>,
    /// Why the grammar did not load: kept, so it is not tried again.
    failed: OnceLock<String>,
    /// A parse with this grammar never came back (`busy`): it reads nothing more this run, and
    /// where it `stays_away`, `hung.toml` keeps an installed one from loading again until `packs retry`.
    hung: AtomicBool,
    stays_away: AtomicBool,
}

/// A loaded grammar, its queries as they are asked for, and when it was last used.
struct Held {
    language: Language,
    highlight: Option<Option<Arc<HighlightConfiguration>>>,
    tags: Option<Option<Arc<Query>>>,
    facts: Option<Option<Arc<Query>>>,
    used: Instant,
}

impl std::fmt::Debug for Pack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let m = &self.manifest;
        f.debug_struct("Pack").field("name", &m.name).field("version", &m.version).finish()
    }
}

impl Pack {
    /// `name@version+digest`: changes whenever anything that decides what a parse returns does,
    /// which is what the code index keys its entries on.
    pub fn fingerprint(&self) -> String {
        let m = &self.manifest;
        format!("{}@{}+{}", m.name, m.version, &self.digest[..12.min(self.digest.len())])
    }

    pub fn language(&self) -> Option<Language> {
        self.held(|h| h.language.clone())
    }

    /// `f` over the loaded grammar, loading it first; `None` where it does not load.
    fn held<T>(&self, f: impl FnOnce(&mut Held) -> T) -> Option<T> {
        if self.is_hung() || self.failed.get().is_some() || self.words.is_some() {
            return None;
        }
        let mut held = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_none() {
            let started = std::time::Instant::now();
            match self.load() {
                Ok(language) => {
                    tracing::debug!(
                        target: "murdock::intel",
                        ms = started.elapsed().as_millis(),
                        "loaded language pack {}", self.fingerprint()
                    );
                    *held = Some(Held {
                        language,
                        highlight: None,
                        tags: None,
                        facts: None,
                        used: Instant::now(),
                    });
                }
                Err(e) => {
                    tracing::error!(target: "murdock::intel", "language pack {}: {e}", self.manifest.name);
                    let _ = self.failed.set(e);
                    return None;
                }
            }
        }
        let h = held.as_mut()?;
        h.used = Instant::now();
        Some(f(h))
    }

    /// Let go of the grammar if nothing has used it for `idle` and nothing is reading with it
    /// now. True when it was let go of; the next use loads it again.
    pub fn sweep(&self, idle: Duration) -> bool {
        let reading = running().lock().is_ok_and(|r| r.iter().any(|r| std::ptr::eq(r.pack, self)));
        let Ok(mut held) = self.loaded.try_lock() else { return false };
        if reading || held.as_ref().is_none_or(|h| h.used.elapsed() < idle) {
            return false;
        }
        *held = None;
        tracing::debug!(target: "murdock::intel", "let go of language pack {}", self.fingerprint());
        true
    }

    /// `name@version`: how an installed pack is keyed in `trusted.toml` and named on disk.
    pub fn key(&self) -> String {
        format!("{}@{}", self.manifest.name, self.manifest.version)
    }

    /// The person's own agent wrote it, on this computer.
    pub fn is_taught(&self) -> bool {
        self.manifest.source.contains_key("taught")
    }

    pub fn is_hung(&self) -> bool {
        self.hung.load(Ordering::Relaxed)
    }

    /// What has a pack that hung read again.
    pub fn again(&self) -> String {
        match self.stays_away.load(Ordering::Relaxed) {
            true => format!("`{} packs retry {}` reads it again", crate::brand::CLI, self.manifest.name),
            false => format!("it is read again once {} is started anew", crate::brand::NAME),
        }
    }

    /// Mark a parse with this grammar as running until the guard drops. One that is still
    /// running at `HANG_FACTOR` times its budget never returned from the grammar's own code — the one
    /// thing the budget cannot stop — and the pack is put away (`watch_hangs`).
    /// `timed` says what the guard covers (`Timed`), which decides whether a hang outlives the run.
    pub fn busy(&'static self, what: &str, timed: Timed) -> Busy {
        let id = NEXT_BUSY.fetch_add(1, Ordering::Relaxed);
        let at = Some(Instant::now() + TIMES.get().hung.max(HANG_FLOOR));
        if let Ok(mut running) = running().lock() {
            running.push(Running {
                id,
                at,
                pack: self,
                what: what.to_string(),
                persist: timed == Timed::Grammar,
            });
            HANG_WAKE.notify_one();
        }
        watch_hangs();
        Busy { id }
    }

    /// Why the pack's parser would not load, if it would not. Loads it to find out.
    pub fn problem(&self) -> Option<String> {
        let _ = self.language();
        self.known_problem()
    }

    /// Why the parser did not load, if something already tried: what a screen can show
    /// without paying for a grammar nobody has read yet.
    pub fn known_problem(&self) -> Option<String> {
        self.failed.get().cloned()
    }

    fn load(&self) -> Result<Language, String> {
        let sha256 = &self.manifest.parser_sha256;
        let wasm = match self.carried {
            Some(Wasm::Packed(bytes)) => unpacked(bytes, sha256).map(Cow::Owned),
            Some(Wasm::Whole(bytes)) => is_the_one(bytes, sha256).map(|()| Cow::Borrowed(bytes)),
            // Checked when it was read.
            None => Ok(Cow::Borrowed(self.files["parser.wasm"].as_slice())),
        };
        let wasm = wasm.map_err(|e| format!("parser.wasm: {e:#}"))?;
        let mut store = WasmStore::new(engine()).map_err(|e| format!("wasm store: {}", e.message))?;
        let language = store
            .load_language(&self.manifest.grammar, &wasm)
            .map_err(|e| format!("parser.wasm: {:?}: {}", e.kind, e.message))?;
        let abi = language.abi_version();
        if !(tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION..=tree_sitter::LANGUAGE_VERSION).contains(&abi) {
            return Err(format!(
                "grammar ABI {abi}; this Murdock reads {}–{}",
                tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION,
                tree_sitter::LANGUAGE_VERSION
            ));
        }
        Ok(language)
    }

    /// The highlight query compiled for `tree-sitter-highlight`, its captures reduced to
    /// `names` (the colour roles). `None` when
    /// the grammar does not load or the query does not compile; the reason is logged once.
    pub fn highlight_config(&self, names: &[&str]) -> Option<Arc<HighlightConfiguration>> {
        self.held(|h| self.once(&mut h.highlight, || self.compile_highlights(&h.language, names).map(Some)))
            .flatten()
    }

    /// The declaration query, `None` for a pack without `tags.scm` or one whose query does
    /// not compile — that language keeps its mentions and loses its declarations.
    pub fn tags_query(&self) -> Option<Arc<Query>> {
        self.held(|h| self.once(&mut h.tags, || self.compile_tags(&h.language))).flatten()
    }

    /// `refs.scm` and `locals.scm` compiled as one query, `None` for a pack with neither or one
    /// whose queries do not compile: the walk then reads that language's lines as text.
    pub fn facts_query(&self) -> Option<Arc<Query>> {
        self.held(|h| self.once(&mut h.facts, || self.compile_facts(&h.language))).flatten()
    }

    /// What `compile` makes, made once and kept in `slot`. A failure is logged and is none.
    fn once<T>(
        &self,
        slot: &mut Option<Option<Arc<T>>>,
        compile: impl FnOnce() -> Result<Option<T>>,
    ) -> Option<Arc<T>> {
        let failed = |e| tracing::error!(target: "murdock::intel", "{}: {e:#}", self.manifest.name);
        slot.get_or_insert_with(|| compile().map_err(failed).ok().flatten().map(Arc::new)).clone()
    }

    /// What the pack has of `refs.scm` and `locals.scm`, compiled together.
    fn compile_facts(&self, language: &Language) -> Result<Option<Query>> {
        if self.refs.is_none() && self.locals.is_none() {
            return Ok(None);
        }
        let of = |query: &Option<Text>| query.clone().unwrap_or_default();
        let text = format!("{}\n{}", of(&self.refs), of(&self.locals));
        let made = Query::new(language, &text).map_err(|mut e| {
            let of_refs = of(&self.refs).matches('\n').count() + 1;
            if e.row < of_refs {
                return anyhow!("refs.scm: {e}");
            }
            e.row -= of_refs;
            anyhow!("locals.scm: {e}")
        });
        Ok(Some(made?))
    }

    /// `highlights.scm` as highlighting reads it. The one compile, for the cache above and for
    /// `validate`.
    fn compile_highlights(&self, language: &Language, names: &[&str]) -> Result<HighlightConfiguration> {
        // Neovim's own regular expressions, which are the common ones wherever a grammar uses them.
        let highlights = self.highlights.replace("lua-match?", "match?");
        let mut config = HighlightConfiguration::new(
            language.clone(),
            &self.manifest.name,
            &highlights,
            self.injections.as_deref().unwrap_or(""),
            "",
        )
        .map_err(|e| anyhow!("highlights.scm: {e}"))?;
        // A condition that is not known here would hold everywhere: `#has-ancestor?` would colour every name.
        for i in 0..config.query.pattern_count() {
            if config.query.general_predicates(i).iter().any(|p| p.operator.ends_with('?')) {
                config.query.disable_pattern(i);
            }
        }
        // What an editor checks the spelling of. As a name without a colour it would take the comment's away.
        config.query.disable_capture("spell");
        config.query.disable_capture("nospell");
        config.configure(names);
        Ok(config)
    }

    /// `tags.scm` compiled, `None` for a pack without one.
    fn compile_tags(&self, language: &Language) -> Result<Option<Query>> {
        let Some(tags) = &self.tags else { return Ok(None) };
        Ok(Some(Query::new(language, tags).map_err(|e| anyhow!("tags.scm: {e}"))?))
    }

    /// Load the parser and compile the queries the way highlighting and the index do: what
    /// install checks before it trusts a pack, and what `murdock packs` reports. The compiled
    /// queries are dropped, not cached, so the caches above stay what their callers configure.
    pub fn validate(&self) -> Result<()> {
        if let Some(words) = &self.words {
            return words.check().context(WORDS);
        }
        let language = self.language().ok_or_else(|| anyhow!(self.problem().unwrap_or_default()))?;
        self.compile_highlights(&language, &[])?;
        self.compile_tags(&language)?;
        self.compile_facts(&language)?;
        Ok(())
    }
}

/// One engine for the process: compiled grammar code lives in it, and every thread's store
/// is made from it.
fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        // A grammar's memory cannot grow past `MEMORY_CAP`: an allocation past it fails inside
        // the grammar, which traps, and tree-sitter reads a trap as a failed parse.
        let mut config = tree_sitter::wasmtime::Config::new();
        config.memory_reservation(MEMORY_CAP).memory_may_move(false).memory_reservation_for_growth(0);
        Engine::new(&config).unwrap_or_else(|e| {
            tracing::error!(target: "murdock::intel", "wasm engine with a memory cap: {e}; running without one");
            Engine::default()
        })
    })
}

/// The most memory one grammar's store may use.
pub const MEMORY_CAP: u64 = 256 * 1024 * 1024;

/// A parse still running at this many times its budget is taken as hung: generous, because the
/// clock is the wall's and a busy machine can starve a thread that is not stuck.
const HANG_FACTOR: u32 = 15;

static NEXT_BUSY: AtomicUsize = AtomicUsize::new(0);

/// The least a parse may run before it counts as hung, whatever its budget: a budget of zero
/// (a test's, or a cancelled colouring) is "stop at once", never "already hung".
const HANG_FLOOR: Duration = Duration::from_secs(1);

/// Wakes the hang watch when a parse starts, so its sleep is always until the earliest deadline.
static HANG_WAKE: Condvar = Condvar::new();

struct Running {
    id: usize,
    /// Hung from then on. Never while it loads another language (`Busy::loads`).
    at: Option<Instant>,
    pack: &'static Pack,
    what: String,
    persist: bool,
}

fn running() -> &'static Mutex<Vec<Running>> {
    static RUNNING: Mutex<Vec<Running>> = Mutex::new(Vec::new());
    &RUNNING
}

/// What a `Pack::busy` guard covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timed {
    /// The grammar's parse and nothing of Murdock's own: a hang is the grammar's, and is written
    /// to `hung.toml`.
    Grammar,
    /// The parse with Murdock's own work around it (colouring, whose parse cannot be timed
    /// apart): a hang puts the pack away for this run only.
    WithHost,
}

/// A parse in flight (`Pack::busy`); dropping it says the parse came back.
pub struct Busy {
    id: usize,
}

impl Busy {
    /// `f` loads another language, whose time is not this one's.
    pub fn loads<R>(&self, f: impl FnOnce() -> R) -> R {
        let began = Instant::now();
        let set = |at: Option<Instant>| {
            let mut running = running().lock().ok()?;
            let mine = running.iter_mut().find(|r| r.id == self.id)?;
            let was = std::mem::replace(&mut mine.at, at);
            HANG_WAKE.notify_one();
            was
        };
        let at = set(None);
        let out = f();
        set(at.map(|at| at + began.elapsed()));
        out
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        if let Ok(mut running) = running().lock() {
            running.retain(|r| r.id != self.id);
        }
    }
}

/// One thread for the process sleeps until the earliest parse in flight is due — indefinitely
/// when none is — and puts away the pack of any that is past its hang time. The parse's thread stays where it
/// is — nothing can take it back out of the grammar — but nothing else is handed to that pack.
fn watch_hangs() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = crate::work::try_spawn("parse-hangs", || {
            loop {
                let hung: Vec<Running> = {
                    let Ok(mut running) = running().lock() else { return };
                    loop {
                        let now = Instant::now();
                        if running.iter().any(|r| r.at.is_some_and(|at| at <= now)) {
                            break;
                        }
                        // A new parse wakes it (`busy`); one finishing early only makes it wake
                        // for nothing at a deadline that has gone.
                        let next = running.iter().filter_map(|r| r.at).min();
                        running = match next {
                            Some(at) => match HANG_WAKE.wait_timeout(running, at - now) {
                                Ok((r, _)) => r,
                                Err(_) => return,
                            },
                            None => match HANG_WAKE.wait(running) {
                                Ok(r) => r,
                                Err(_) => return,
                            },
                        };
                    }
                    let now = Instant::now();
                    let (late, ok): (Vec<_>, Vec<_>) =
                        running.drain(..).partition(|r| r.at.is_some_and(|at| at <= now));
                    *running = ok;
                    late
                };
                for r in hung {
                    if !r.pack.hung.swap(true, Ordering::Relaxed) {
                        quarantine(r.pack, &r.what, r.persist);
                    }
                }
            }
        });
    });
}

/// Say a pack hung. An installed pack is kept from loading again (`hung.toml`, beside
/// `trusted.toml`); one of the app's is put away for this run only, since it was tried before the release and a
/// starved thread is likelier than a broken grammar.
fn quarantine(pack: &Pack, what: &str, persist: bool) {
    let dir = installed_dir().filter(|_| persist && pack.origin != Origin::Bundled);
    pack.stays_away.store(dir.is_some(), Ordering::Relaxed);
    let Manifest { name, version, .. } = &pack.manifest;
    let why = format!("a parse of {what} never came back ({name} {version}); {}", pack.again());
    tracing::error!(target: "murdock::intel", "language pack {}: {why}", pack.key());
    refuse(pack.key(), why.clone());
    if let Some(dir) = dir
        && let Err(e) = keep_away(pack, &why, &dir)
    {
        tracing::error!(target: "murdock::intel", "hung.toml: {e:#}");
    }
}

fn keep_away(pack: &Pack, why: &str, dir: &Path) -> Result<()> {
    let _writing = writing(dir)?;
    let mut hung = Hung::read(dir);
    let Manifest { name, version, .. } = &pack.manifest;
    hung.0.insert(
        pack.digest.clone(),
        HungEntry { name: name.clone(), version: version.clone(), why: why.to_string() },
    );
    hung.write(dir)
}

/// `hung.toml`: packs whose parse never came back, by digest, with what happened. A pack named
/// here is refused at load until `packs retry NAME` takes it out.
#[derive(Default)]
struct Hung(BTreeMap<String, HungEntry>);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HungEntry {
    name: String,
    version: String,
    why: String,
}

impl Hung {
    fn read(dir: &Path) -> Hung {
        #[derive(Deserialize)]
        struct File {
            #[serde(default)]
            hung: BTreeMap<String, HungEntry>,
        }
        std::fs::read_to_string(dir.join("hung.toml"))
            .ok()
            .and_then(|t| toml::from_str::<File>(&t).ok())
            .map(|f| Hung(f.hung))
            .unwrap_or_default()
    }

    fn write(&self, dir: &Path) -> Result<()> {
        #[derive(Serialize)]
        struct File<'a> {
            hung: &'a BTreeMap<String, HungEntry>,
        }
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
        crate::remote::write_private(&dir.join("hung.toml"), &toml::to_string(&File { hung: &self.0 })?)
    }

    fn why(&self, pack: &Pack) -> Option<String> {
        self.0.get(&pack.digest).map(|e| e.why.clone())
    }
}

/// Whether its queries were written here, and not put together from public lists.
#[cfg(test)]
pub(super) fn is_by_hand(name: &str) -> bool {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs").join(name).join("pack.toml").is_file()
}

#[cfg(test)]
pub(super) fn mark_hung_for_test(pack: &Pack) {
    pack.hung.store(true, Ordering::Relaxed);
}

/// Read a pack put away as hung again: the next start (or `reload`) tries it.
pub fn retry(name: &str, into: &Path) -> Result<usize> {
    check_name(name)?;
    let _writing = writing(into)?;
    forget_hung(name, into)
}

fn forget_hung(name: &str, into: &Path) -> Result<usize> {
    let mut hung = Hung::read(into);
    let before = hung.0.len();
    hung.0.retain(|_, e| e.name != name);
    let freed = before - hung.0.len();
    if freed > 0 {
        hung.write(into)?;
    }
    Ok(freed)
}

/// How long one parse, highlight or declaration query may take before it is abandoned and the
/// file left plain. A real file takes milliseconds. Every caller reads it through `budget()`.
///
/// It is checked between parse steps, so it stops a grammar that takes too many of them. It does
/// not interrupt one call into a pack's WebAssembly that never returns (a looping external
/// scanner): tree-sitter's `WasmStore` does not expose wasmtime's epoch or fuel limits, so such
/// a pack holds its thread until it is removed.
pub const PARSE_BUDGET: Duration = Duration::from_secs(2);

thread_local! {
    static TIMES: std::cell::Cell<Times> = const { std::cell::Cell::new(Times::of(PARSE_BUDGET)) };
}

#[derive(Clone, Copy)]
pub(crate) struct Times {
    pub budget: Duration,
    /// A parse that still runs then counts as hung.
    pub hung: Duration,
}

impl Times {
    const fn of(budget: Duration) -> Times {
        Times { budget, hung: budget.saturating_mul(HANG_FACTOR) }
    }
}

/// This thread's budget: `PARSE_BUDGET` unless `with_budget` set another.
pub fn budget() -> Duration {
    TIMES.get().budget
}

/// Run `f` with this thread's budget set to `budget`: how a test makes a parse run out without
/// timing a large input.
#[doc(hidden)]
pub fn with_budget<R>(budget: Duration, f: impl FnOnce() -> R) -> R {
    with_times(Times::of(budget), f)
}

/// The same, for a test that also says when a parse counts as hung.
pub(crate) fn with_times<R>(times: Times, f: impl FnOnce() -> R) -> R {
    let was = TIMES.replace(times);
    let out = f();
    TIMES.set(was);
    out
}

/// A progress check that breaks once its thread has run for `budget()` since it was made, and remembers that it
/// did. The one deadline of the parser, the declaration query and the colours. Time spent waiting for a core does not
/// count: a file read behind a busy machine's other work would be held as empty.
pub struct Deadline {
    budget: Duration,
    /// It is over then, well before a hang is called, whatever the machine is doing.
    longest: Duration,
    started: Instant,
    thread: Ran,
    /// What the thread had run by then.
    ran: Duration,
    /// When to look again at what it has run.
    look: Instant,
    /// Since when, and since what the thread had run, nothing counts (`Allowed::loads`).
    stopped: Option<(Instant, Duration)>,
    pub over: bool,
    /// Over by its own work, as it would be the next time.
    is_spent: bool,
}

impl Deadline {
    pub fn start() -> Deadline {
        let (Times { budget, hung }, started, thread) = (TIMES.get(), Instant::now(), Ran::of_this_thread());
        Deadline {
            budget,
            longest: hung / 2,
            started,
            thread,
            ran: thread.get(),
            look: started + budget,
            stopped: None,
            over: false,
            is_spent: false,
        }
    }

    pub fn check(&mut self) -> ControlFlow<()> {
        let now = Instant::now();
        if !self.over && self.stopped.is_none() && now >= self.look {
            let left = self.budget.saturating_sub(self.thread.get().saturating_sub(self.ran));
            self.is_spent = left.is_zero();
            self.over = self.is_spent || now - self.started >= self.longest;
            // With next to nothing left, a thread that waits for a core would be looked at without a pause.
            self.look = now + left.max(Duration::from_millis(1));
        }
        if self.over { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    }

    fn stop(&mut self) {
        self.stopped = Some((Instant::now(), self.thread.get()));
    }

    fn go_on(&mut self) {
        if let Some((at, ran)) = self.stopped.take() {
            let took = at.elapsed();
            (self.started, self.look) = (self.started + took, self.look + took);
            self.ran += self.thread.get().saturating_sub(ran);
        }
    }

    /// Whether it ran out. Where that was by its own work, `text` is not read by `by` again (`slow`).
    pub fn ran_out(&self, by: &str, text: &str) -> bool {
        if self.is_spent {
            super::slow::remember(by, text);
        }
        self.over
    }
}

/// Parse `text` with `parser`, the one of `by`, a pack's fingerprint, within `budget()`. `None` when it ran out (logged),
/// now or before, or the parser would not start.
pub fn parse_within(parser: &mut Parser, text: &str, by: &str) -> Option<Tree> {
    if super::slow::is_known(|| by.to_string(), text) {
        return None;
    }
    let mut deadline = Deadline::start();
    let mut check = |_: &ParseState| deadline.check();
    let bytes = text.as_bytes();
    let tree = parser.parse_with_options(
        &mut |i, _| if i < bytes.len() { &bytes[i..] } else { &[] },
        None,
        Some(ParseOptions::new().progress_callback(&mut check)),
    );
    if deadline.ran_out(by, text) {
        tracing::warn!(target: "murdock::intel", ms = budget().as_millis(), "{by}: parse abandoned past its budget, left plain");
        return None;
    }
    tree
}

/// What `within_budget` gives: a flag that turns non-zero once the time is over.
pub struct Allowed {
    pub flag: AtomicUsize,
    deadline: Mutex<Deadline>,
}

impl Allowed {
    fn deadline(&self) -> std::sync::MutexGuard<'_, Deadline> {
        self.deadline.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Raises the flag if the time is over, or says when to look again: never while nothing counts.
    fn look(&self) -> ControlFlow<(), Option<Instant>> {
        let mut deadline = self.deadline();
        if deadline.check().is_break() {
            self.flag.store(1, Ordering::Relaxed);
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(deadline.stopped.is_none().then_some(deadline.look))
    }

    /// `f` loads a language, which is done once, so its time is not the text's.
    pub fn loads<R>(&self, f: impl FnOnce() -> R) -> R {
        self.deadline().stop();
        let out = f();
        self.deadline().go_on();
        watchdog().look_again();
        out
    }

    /// Whether it is over by its own work, as it would be the next time.
    pub fn is_spent(&self) -> bool {
        self.deadline().is_spent
    }
}

/// Run `f` with a flag that turns non-zero once `budget()` has passed (`Deadline`): the cancellation
/// `tree-sitter-highlight` checks while it parses and walks, which cannot take a deadline.
/// One watchdog thread for the process raises every flag whose time is up.
pub fn within_budget<R>(f: impl FnOnce(&Allowed) -> R) -> R {
    let allowed = Arc::new(Allowed { flag: AtomicUsize::new(0), deadline: Mutex::new(Deadline::start()) });
    if allowed.look().is_continue() {
        watchdog().arm(&allowed);
    }
    f(&allowed)
}

/// Those whose time runs, each held weakly: a call that finished in time drops
/// its own and the watchdog forgets it.
struct Watchdog {
    armed: Mutex<Vec<Weak<Allowed>>>,
    wake: Condvar,
}

impl Watchdog {
    fn arm(&self, allowed: &Arc<Allowed>) {
        if let Ok(mut armed) = self.armed.lock() {
            armed.push(Arc::downgrade(allowed));
            self.wake.notify_one();
        }
    }

    fn look_again(&self) {
        // Under the lock, or it could come between its look and its sleep.
        if let Ok(_armed) = self.armed.lock() {
            self.wake.notify_one();
        }
    }

    fn run(&self) {
        let Ok(mut armed) = self.armed.lock() else { return };
        loop {
            let mut next: Option<Instant> = None;
            armed.retain(|allowed| match allowed.upgrade().map(|allowed| allowed.look()) {
                Some(ControlFlow::Continue(at)) => {
                    next = next.into_iter().chain(at).min();
                    true
                }
                Some(ControlFlow::Break(())) | None => false,
            });
            armed = match next {
                Some(at) => {
                    match self.wake.wait_timeout(armed, at.saturating_duration_since(Instant::now())) {
                        Ok((armed, _)) => armed,
                        Err(_) => return,
                    }
                }
                None => match self.wake.wait(armed) {
                    Ok(armed) => armed,
                    Err(_) => return,
                },
            };
        }
    }
}

fn watchdog() -> &'static Watchdog {
    static DOG: Watchdog = Watchdog { armed: Mutex::new(Vec::new()), wake: Condvar::new() };
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        crate::work::spawn("parse-budget", || DOG.run());
    });
    &DOG
}

/// Give `parser` the wasm store it needs to read pack grammars. Every parser needs its own;
/// the languages themselves are shared. The one place a parser is set up, for the code
/// index's parser below and the diff highlighter's.
pub fn attach_store(parser: &mut Parser) {
    let attached = WasmStore::new(engine())
        .map_err(|e| e.message)
        .and_then(|store| parser.set_wasm_store(store).map_err(|e| e.to_string()));
    if let Err(e) = attached {
        tracing::error!(target: "murdock::intel", "wasm store: {e}");
    }
}

/// Run `f` with a parser set to `lang`, taken from the pool and put back. Kept, because a wasm
/// store costs more to make than a small file costs to parse; pooled rather than one per thread,
/// because a store keeps every grammar it was ever set to for as long as it lives, and a
/// background pool has fifty threads.
pub fn with_parser<R>(language: &Language, f: impl FnOnce(&mut Parser) -> R) -> Option<R> {
    let kept = KEPT.with(|k| k.borrow_mut().as_mut().and_then(Option::take));
    let mut parser = kept.or_else(|| PARSERS.take()).unwrap_or_else(|| {
        let mut parser = Parser::new();
        attach_store(&mut parser);
        parser
    });
    if let Err(e) = parser.set_language(language) {
        tracing::error!(target: "murdock::intel", "grammar: {e}");
        return None;
    }
    let out = f(&mut parser);
    let spare = KEPT.with(|k| match k.borrow_mut().as_mut() {
        Some(kept) => kept.replace(parser),
        None => Some(parser),
    });
    if let Some(parser) = spare {
        PARSERS.put(parser);
    }
    Some(out)
}

thread_local! {
    /// The parser of a thread that reads many files (`one_parser`), and nothing on any other.
    static KEPT: std::cell::RefCell<Option<Option<Parser>>> = const { std::cell::RefCell::new(None) };
}

/// Run `f`, which reads many files, with one parser kept by this thread throughout. The pool holds `POOLED`: of
/// more threads than that, each made a parser for nearly every file, whose store compiles a module of its own.
pub fn one_parser<R>(f: impl FnOnce() -> R) -> R {
    KEPT.with(|k| _ = k.borrow_mut().get_or_insert_default());
    let out = f();
    if let Some(parser) = KEPT.with(|k| k.borrow_mut().take()).flatten() {
        PARSERS.put(parser);
    }
    out
}

/// Parsers kept between uses, each with the generation of grammars it was made under.
pub struct Pool<T>(Mutex<Vec<(u64, T)>>);

impl<T> Pool<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// One made under the grammars loaded now, if the pool has one.
    pub fn take(&self) -> Option<T> {
        let now = GENERATION.load(Ordering::Relaxed) as u64;
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|(at, _)| *at == now);
        all.pop().map(|(_, t)| t)
    }

    pub fn put(&self, t: T) {
        let now = GENERATION.load(Ordering::Relaxed) as u64;
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if all.len() < POOLED {
            all.push((now, t));
        }
    }
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// How many parsers a pool keeps: what reads side by side, not the whole thread pool.
const POOLED: usize = 8;

/// Bumped when grammars are let go of: a parser made before holds them in its store.
static GENERATION: AtomicUsize = AtomicUsize::new(0);

static PARSERS: Pool<Parser> = Pool::new();

/// Let go of every grammar idle for `idle` and of the parsers that hold them. How many went.
pub fn sweep(packs: &[&'static Pack], idle: Duration) -> usize {
    let gone = packs.iter().filter(|p| p.sweep(idle)).count();
    if gone > 0 {
        GENERATION.fetch_add(1, Ordering::Relaxed);
        PARSERS.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    gone
}

/// Packs that were found and not loaded, with why: an installed pack whose files changed
/// since it was trusted, a manifest this Murdock cannot read.
pub fn refused() -> Vec<(String, String)> {
    refusals().lock().map(|r| r.clone()).unwrap_or_default()
}

fn refusals() -> &'static Mutex<Vec<(String, String)>> {
    static REFUSED: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();
    REFUSED.get_or_init(|| Mutex::new(Vec::new()))
}

fn refuse(what: String, why: String) {
    tracing::warn!(target: "murdock::intel", "language pack {what} not loaded: {why}");
    if let Ok(mut r) = refusals().lock() {
        r.push((what, why));
    }
}

/// What a load found: every pack it read, bundled first and installed after in the order they
/// were trusted, and which version of a language the user picked (`trusted.toml`'s `[use]`).
pub(super) struct Loaded {
    pub packs: Vec<Pack>,
    pub uses: BTreeMap<String, String>,
    /// The languages of the app that are kept out: a person removed one.
    pub away: Vec<&'static str>,
}

/// Every pack this run reads, with what was found and refused said once.
pub(super) fn load_all() -> Loaded {
    if let Ok(mut r) = refusals().lock() {
        r.clear();
    }
    let (loaded, refused) = load(installed_dir().as_deref());
    for (what, why) in refused {
        refuse(what, why);
    }
    loaded
}

/// The bundled packs and the ones trusted under `installed`, with what was found and not
/// loaded. Several versions of one language load side by side; which one reads a file is the
/// registry's choice (`Lang`), from `uses` and a project's own pins.
fn load(installed: Option<&Path>) -> (Loaded, Vec<(String, String)>) {
    let (mut packs, mut refused, mut away) = (Vec::new(), Vec::new(), Vec::new());
    let hung = installed.map(Hung::read).unwrap_or_default();
    let trusted = installed.map(Trusted::read).transpose();
    for carried in carried().iter().filter(|c| c.parser.is_some()) {
        if trusted.as_ref().is_ok_and(|t| t.as_ref().is_some_and(|t| t.removed(carried.name))) {
            away.push(carried.name);
            continue;
        }
        match from_carried(carried) {
            Ok(pack) => packs.push(pack),
            Err(e) => refused.push((format!("{} (bundled)", carried.name), format!("{e:#}"))),
        }
    }
    let (dir, trusted): (&Path, Trusted) = match (installed, trusted) {
        (Some(dir), Ok(Some(trusted))) => (dir, trusted),
        (_, trusted) => {
            if let Err(e) = trusted {
                refused.push(("trusted.toml".into(), format!("{e:#}; no installed pack is loaded")));
            }
            return (Loaded { packs, uses: BTreeMap::new(), away }, refused);
        }
    };
    let uses = trusted.uses();
    for (key, digest) in trusted.packs() {
        let read = split_key(&key).and_then(|(name, version)| {
            let version = version.context("it names no version")?;
            let at = dir.join(&key);
            let pack = read_dir(&at, Origin::Installed(at.clone()))?;
            if pack.manifest.name != name {
                bail!("trusted as {name} but its pack.toml names {}", pack.manifest.name);
            }
            if pack.manifest.version != version {
                bail!("trusted as {name} {version} but its pack.toml says {}", pack.manifest.version);
            }
            Ok(pack)
        });
        match read {
            Ok(pack) if pack.digest != digest => {
                refused.push((key, "its files changed since it was trusted".into()))
            }
            Ok(pack) => {
                let pack = with_carried_queries(pack, &dir.join(&key));
                match hung.why(&pack) {
                    Some(why) => refused.push((key, why)),
                    None => packs.push(pack),
                }
            }
            Err(e) => refused.push((key, format!("{e:#}"))),
        }
    }
    (Loaded { packs, uses, away }, refused)
}

/// An installed copy of one of Murdock's own catalog packs reads its queries from this binary,
/// not from what was copied when it was installed: the queries are Murdock's and only the
/// parser was downloaded, so a fix to them (a new `@base`) reaches every machine with the
/// build, not only those that install again. Only while the parser is the one this build
/// pins; another parser keeps the queries written for it.
fn with_carried_queries(pack: Pack, at: &Path) -> Pack {
    let name = &pack.manifest.name;
    let is_ours = |e: &super::pack_source::Entry| e.name == *name && e.pack.is_some();
    let ours = super::pack_source::catalog().iter().any(is_ours).then(|| catalog_pack(name)).flatten();
    let Some(mut files) = ours else { return pack };
    let carried: Option<Manifest> =
        files.get("pack.toml").and_then(|b| toml::from_str(&String::from_utf8_lossy(b)).ok());
    if carried
        .is_none_or(|m| m.parser_sha256 != pack.manifest.parser_sha256 || m.version != pack.manifest.version)
    {
        return pack;
    }
    let Ok(wasm) = std::fs::read(at.join("parser.wasm")) else { return pack };
    files.insert("parser.wasm".into(), wasm);
    match from_files(files, pack.origin.clone()) {
        Ok(fresh) => fresh,
        Err(e) => {
            tracing::warn!(target: "murdock::intel", "{}: carried queries refused ({e:#}); kept the installed ones", pack.key());
            pack
        }
    }
}

/// `ruby@0.23.1` → (`ruby`, `Some("0.23.1")`); a bare `ruby` is a pack installed before versions
/// were kept apart, in a directory named for the language alone.
pub fn split_key(key: &str) -> Result<(&str, Option<&str>)> {
    let (name, version) = match key.split_once('@') {
        Some((n, v)) => (n, Some(v)),
        None => (key, None),
    };
    check_name(name)?;
    if let Some(v) = version {
        check_version(v)?;
    }
    Ok((name, version))
}

fn check_version(version: &str) -> Result<()> {
    if version.is_empty()
        || version.starts_with('.')
        || !version.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
    {
        bail!("pack version {version:?} must be letters, digits, ., _, + and -");
    }
    Ok(())
}

/// The rule every pack name meets wherever one is read — install, remove, `trusted.toml` —
/// because it becomes a directory under the config directory.
pub(super) fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("pack name {name:?} must be letters, digits, - and _");
    }
    Ok(())
}

/// Where installed packs and `trusted.toml` live.
pub fn installed_dir() -> Option<PathBuf> {
    crate::brand::config_dir().map(|d| d.join("packs"))
}

/// A pack read from a directory, not yet trusted or loaded.
/// The directory and every file in it must be what they say: a symlink or anything other than
/// a regular file is refused before it is read, so what is hashed is what sits there.
pub fn read_dir(dir: &Path, origin: Origin) -> Result<Pack> {
    let meta = std::fs::symlink_metadata(dir).with_context(|| dir.display().to_string())?;
    if !meta.is_dir() {
        bail!("{} is not a directory", dir.display());
    }
    let mut files = BTreeMap::new();
    for name in FILES {
        let path = dir.join(name);
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| path.display().to_string()),
        };
        if !meta.file_type().is_file() {
            bail!("{} is not a regular file", path.display());
        }
        files.insert(name.to_string(), std::fs::read(&path).with_context(|| path.display().to_string())?);
    }
    from_files(files, origin)
}

pub(super) fn digest_of<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> String {
    let mut hash = Sha256::new();
    for (name, bytes) in files {
        hash.update(name.as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    crate::text::hex(&hash.finalize())
}

pub(super) fn from_files(mut files: BTreeMap<String, Vec<u8>>, origin: Origin) -> Result<Pack> {
    files.retain(|name, _| FILES.contains(&name.as_str()));
    let digest = digest_of(files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())));
    let mut texts = Texts::new();
    for (name, bytes) in files.iter().filter(|(name, _)| name.ends_with(".toml") || name.ends_with(".scm")) {
        let text = String::from_utf8(bytes.clone()).with_context(|| format!("{name} is not UTF-8"))?;
        texts.insert(name.clone(), text.into());
    }
    let manifest = manifest(texts.get("pack.toml"))?;
    let words = match texts.get(WORDS) {
        Some(rules) => {
            if let Some(other) = files.keys().find(|n| !["pack.toml", WORDS].contains(&n.as_str())) {
                bail!("{WORDS} and {other}: a language is read by a parser or by its words");
            }
            Some(Words::new(toml::from_str(rules).context(WORDS)?))
        }
        None => None,
    };
    match files.get("parser.wasm") {
        Some(wasm) => is_the_one(wasm, &manifest.parser_sha256)?,
        None if words.is_none() => bail!("no parser.wasm"),
        None if !manifest.parser_sha256.is_empty() => {
            bail!("it names a parser_sha256, and is read by its words")
        }
        None => {}
    }
    let mut pack = made(manifest, words, texts, digest, origin)?;
    pack.files = files;
    Ok(pack)
}

/// One the binary carries. Its parser is checked when it is unpacked.
fn from_carried(carried: &'static Carried) -> Result<Pack> {
    // Every `reload` asks again, and what is in the binary stays as it is.
    static READ: Mutex<BTreeMap<&str, (Manifest, String)>> = Mutex::new(BTreeMap::new());
    let texts: Texts =
        carried.files.iter().map(|(name, text)| (name.to_string(), Text::Borrowed(text))).collect();
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    let (manifest, digest) = match read.get(carried.name) {
        Some(known) => known.clone(),
        None => {
            // `pack.toml` has the parser's own hash.
            let digest = digest_of(carried.files.iter().map(|(name, text)| (*name, text.as_bytes())));
            let known = (manifest(texts.get("pack.toml"))?, digest);
            read.entry(carried.name).or_insert(known).clone()
        }
    };
    let mut pack = made(manifest, None, texts, digest, Origin::Bundled)?;
    pack.carried = carried.parser;
    Ok(pack)
}

fn manifest(text: Option<&Text>) -> Result<Manifest> {
    let manifest: Manifest = toml::from_str(text.context("no pack.toml")?).context("pack.toml")?;
    if manifest.format != FORMAT {
        bail!("pack format {}; this Murdock reads format {FORMAT}", manifest.format);
    }
    Ok(manifest)
}

fn made(
    manifest: Manifest,
    words: Option<Words>,
    mut texts: Texts,
    digest: String,
    origin: Origin,
) -> Result<Pack> {
    let highlights = match &words {
        Some(_) => Cow::Borrowed(""),
        None => texts.remove("highlights.scm").context("no highlights.scm")?,
    };
    Ok(Pack {
        manifest,
        highlights,
        tags: texts.remove("tags.scm"),
        injections: texts.remove("injections.scm"),
        refs: texts.remove("refs.scm"),
        locals: texts.remove("locals.scm"),
        words,
        origin,
        digest,
        files: BTreeMap::new(),
        carried: None,
        loaded: Mutex::new(None),
        failed: OnceLock::new(),
        hung: AtomicBool::new(false),
        stays_away: AtomicBool::new(false),
    })
}

/// `trusted.toml`: the installed packs Murdock loads, each with the digest the user agreed to.
/// Edited through `toml_edit`, so a comment the user wrote there survives an install.
struct Trusted {
    doc: toml_edit::DocumentMut,
}

impl Trusted {
    /// A missing file is no installed pack; one that cannot be read or parsed is an error, so
    /// install and remove refuse rather than writing it back empty.
    fn read(dir: &Path) -> Result<Trusted> {
        let path = dir.join("trusted.toml");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                format!(
                    "# Language packs {} loads, and the sha256 each was trusted at.\n\
                     # Written by `{} packs install`; a pack whose files no longer match is not loaded.\n\n\
                     [packs]\n",
                    crate::brand::NAME,
                    crate::brand::CLI
                )
            }
            Err(e) => return Err(e).with_context(|| path.display().to_string()),
        };
        let doc: toml_edit::DocumentMut = text.parse().with_context(|| path.display().to_string())?;
        let trusted = Trusted { doc };
        if let Some(packs) = trusted.doc.get("packs") {
            let table = packs
                .as_table_like()
                .with_context(|| format!("{}: [packs] is not a table", path.display()))?;
            for (name, digest) in table.iter() {
                if digest.as_str().is_none() {
                    bail!("{}: packs.{name} is not a digest", path.display());
                }
            }
        }
        Ok(trusted)
    }

    fn packs(&self) -> Vec<(String, String)> {
        self.texts("packs")
    }

    /// `[use]`: the version of each language the user picked, where they picked one.
    fn uses(&self) -> BTreeMap<String, String> {
        self.texts("use")
    }

    fn texts<T: FromIterator<(String, String)>>(&self, table: &str) -> T {
        let table = self.doc.get(table).and_then(|t| t.as_table_like());
        let all = table.into_iter().flat_map(|t| t.iter());
        all.filter_map(|(k, v)| Some((k.to_string(), v.as_str()?.to_string()))).collect()
    }

    fn set_use(&mut self, name: &str, version: Option<&str>) {
        let item = self.doc.entry("use").or_insert_with(toml_edit::table);
        let Some(table) = item.as_table_like_mut() else { return };
        match version {
            Some(v) => {
                table.insert(name, toml_edit::value(v));
            }
            None => {
                table.remove(name);
            }
        }
    }

    /// `[removed]`: what a person took away and automatic fetching leaves so.
    fn removed(&self, name: &str) -> bool {
        self.doc.get("removed").and_then(|r| r.get(name)).is_some()
    }

    fn set_removed(&mut self, name: &str, removed: bool) {
        if !removed && !self.removed(name) {
            return;
        }
        let item = self.doc.entry("removed").or_insert_with(toml_edit::table);
        let Some(table) = item.as_table_like_mut() else { return };
        match removed {
            true => drop(table.insert(name, toml_edit::value(true))),
            false => drop(table.remove(name)),
        }
    }

    fn table(&mut self) -> &mut dyn toml_edit::TableLike {
        let item = self.doc.entry("packs").or_insert_with(toml_edit::table);
        item.as_table_like_mut().expect("checked on read")
    }

    fn write(&self, dir: &Path) -> Result<()> {
        crate::remote::write_private(&dir.join("trusted.toml"), &self.doc.to_string())
    }
}

/// Held from reading `trusted.toml` or `hung.toml` to writing it: packs land side by side, and in other processes.
fn writing(dir: &Path) -> Result<std::fs::File> {
    std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    let path = dir.join("trusted.lock");
    let lock = std::fs::File::create(&path).with_context(|| path.display().to_string())?;
    lock.lock().with_context(|| path.display().to_string())?;
    Ok(lock)
}

/// The digest that the pack `name@version` was trusted at, where it is installed under `dir`.
pub(super) fn trusted_digest(key: &str, dir: &Path) -> Option<String> {
    Trusted::read(dir).ok()?.packs().into_iter().find(|(k, _)| k == key).map(|(_, digest)| digest)
}

/// Whether a person took the language away.
pub(super) fn is_removed(name: &str, dir: &Path) -> bool {
    Trusted::read(dir).is_ok_and(|t| t.removed(name))
}

/// Why `name` at `version` is not to be fetched without asking: it hung, or a person took the language away.
pub fn kept_out(name: &str, version: &str, dir: &Path) -> Option<String> {
    let hung = Hung::read(dir).0.into_values().find(|e| e.name == name && e.version == version);
    let removed = || {
        is_removed(name, dir)
            .then(|| format!("it was removed here; `{} packs add {name}` brings it back", crate::brand::CLI))
    };
    hung.map(|e| e.why).or_else(removed)
}

/// Copy a validated pack's files under `into/<name>@<version>` and trust its digest there,
/// beside any other version of the language, and make it the version read. Installing is the
/// trust: nothing else adds a pack (`packs add` downloads, then calls this). What is written is
/// `pack`'s own bytes — the ones its digest was taken over and the caller showed — never a
/// re-read.
pub fn install(pack: &Pack, into: &Path) -> Result<()> {
    let name = &pack.manifest.name;
    let key = pack.key();
    split_key(&key)?;
    pack.validate().with_context(|| format!("{name} does not load"))?;
    let dest = into.join(&key);
    if let Origin::Installed(from) = &pack.origin
        && let (Ok(from), Ok(dest)) = (from.canonicalize(), dest.canonicalize())
        && from.starts_with(&dest)
    {
        bail!("{} is where {key} is installed already; install from a copy of it", from.display());
    }
    let _writing = writing(into)?;
    let mut trusted = Trusted::read(into)?;
    std::fs::create_dir_all(&dest).with_context(|| dest.display().to_string())?;
    for file in FILES {
        let path = dest.join(file);
        match pack.files.get(*file) {
            Some(bytes) => {
                let tmp = dest.join(format!(".{file}.tmp"));
                std::fs::write(&tmp, bytes).with_context(|| tmp.display().to_string())?;
                std::fs::rename(&tmp, &path).with_context(|| path.display().to_string())?;
            }
            None if path.exists() => {
                std::fs::remove_file(&path).with_context(|| path.display().to_string())?
            }
            None => {}
        }
    }
    // Added again it is the last added: the one read where a later one goes.
    trusted.table().remove(&key);
    trusted.table().insert(&key, toml_edit::value(pack.digest.as_str()));
    trusted.set_use(name, Some(&pack.manifest.version));
    trusted.set_removed(name, false);
    trusted.write(into)
}

/// Stop trusting installed packs and delete their files: `ruby@0.23.1` is that version, `ruby` the language, with the
/// app's own pack of it. That one stays in the binary, reads nothing, and `bring_back` takes it up again. It reads the
/// language where the last other version of it was removed. Returns the keys removed.
pub fn remove(spec: &str, into: &Path) -> Result<Vec<String>> {
    let (name, version) = split_key(spec)?;
    let _writing = writing(into)?;
    let mut trusted = Trusted::read(into)?;
    let keys: Vec<String> = trusted
        .packs()
        .into_iter()
        .map(|(k, _)| k)
        .filter(|k| match split_key(k) {
            Ok((n, v)) => n == name && (version.is_none() || v == version),
            Err(_) => false,
        })
        .collect();
    let own = inside(name).filter(|_| !trusted.removed(name));
    let is_own = own.as_ref().is_some_and(|m| version.is_none_or(|v| v == m.version));
    let left =
        trusted.packs().iter().any(|(k, _)| !keys.contains(k) && split_key(k).is_ok_and(|(n, _)| n == name));
    if keys.is_empty() && (!is_own || left) {
        bail!("no installed pack {spec}");
    }
    for key in &keys {
        trusted.table().remove(key);
    }
    if version.is_none() || trusted.uses().get(name).map(String::as_str) == version {
        trusted.set_use(name, None);
    }
    // Where a copy the person added goes, the app's own reads again.
    let is_the_language = own.is_none() || version.is_none() || keys.is_empty();
    trusted.set_removed(name, !left && is_the_language);
    trusted.write(into)?;
    for key in &keys {
        let dir = into.join(key);
        if dir.is_dir() {
            std::fs::remove_dir_all(&dir).with_context(|| dir.display().to_string())?;
        }
    }
    let own = own.filter(|_| keys.is_empty()).map(|m| format!("{name}@{}", m.version));
    Ok(keys.into_iter().chain(own).collect())
}

/// Reads `name` by the app's own pack of it, whether it was removed or another version was picked. The version.
pub fn bring_back(name: &str, into: &Path) -> Result<String> {
    let version = inside(name).with_context(|| format!("{name} is not in the app"))?.version;
    let _writing = writing(into)?;
    let mut trusted = Trusted::read(into)?;
    trusted.set_removed(name, false);
    let has_another = trusted.packs().iter().any(|(k, _)| split_key(k).is_ok_and(|(n, _)| n == name));
    trusted.set_use(name, has_another.then_some(&*version));
    trusted.write(into)?;
    forget_hung(name, into)?;
    Ok(version)
}

/// Read `name` with `version` from now on, wherever no project pins another; `None` goes back to
/// the newest installed (or the bundled) one. The version must be one this machine has.
pub fn set_use(name: &str, version: Option<&str>, into: &Path) -> Result<()> {
    check_name(name)?;
    if let Some(v) = version {
        check_version(v)?;
    }
    let _writing = writing(into)?;
    let mut trusted = Trusted::read(into)?;
    trusted.set_use(name, version);
    trusted.write(into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intel::Lang;

    fn bundled(name: &str) -> BTreeMap<String, Vec<u8>> {
        let carried = CARRIED.iter().find(|c| c.name == name).expect("a pack of that name");
        let wasm = match carried.parser.expect("its parser") {
            Wasm::Whole(bytes) => bytes.to_vec(),
            Wasm::Packed(bytes) => unpacked(bytes, &inside(name).unwrap().parser_sha256).unwrap(),
        };
        let mut files = catalog_pack(name).unwrap();
        files.insert("parser.wasm".into(), wasm);
        files
    }

    /// Every language of the app loads, with all its queries. What the ones made by hand colour and declare is the
    /// goldens' business (`parity`). In four parts, since each compiles its parser.
    fn load_a_quarter(part: usize) {
        for carried in CARRIED.iter().skip(part).step_by(4) {
            let name = carried.name;
            let pack = from_carried(carried).unwrap_or_else(|e| panic!("{name}: {e:#}"));
            assert_eq!(pack.manifest.name, name, "a pack is named for its directory");
            pack.validate().unwrap_or_else(|e| panic!("{name}: {e:#}"));
            assert!(Lang::named(name).is_some(), "{name} is no language");
        }
    }

    #[test]
    fn every_language_of_the_app_loads_1() {
        load_a_quarter(0);
    }

    #[test]
    fn every_language_of_the_app_loads_2() {
        load_a_quarter(1);
    }

    #[test]
    fn every_language_of_the_app_loads_3() {
        load_a_quarter(2);
    }

    #[test]
    fn every_language_of_the_app_loads_4() {
        load_a_quarter(3);
    }

    /// Settings says beside it that a click on a name works.
    #[test]
    fn a_language_whose_names_are_looked_up_is_not_said_to_have_colours_only() {
        for lang in Lang::all() {
            let says = lang.note().to_lowercase();
            assert!(!lang.indexed() || !says.contains("colours only"), "{}: {says}", lang.name());
        }
    }

    /// What `packs/lists/made.toml` and `packs/catalog.toml` name is in the app, by the parser they name.
    #[test]
    fn every_language_that_is_listed_is_in_the_app_with_the_parser_it_names() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
        let made = std::fs::read_to_string(root.join("lists/made.toml")).unwrap();
        let made: toml::Table = made.parse().unwrap();
        let mut named = 0;
        for (name, of) in made["languages"].as_table().unwrap() {
            if of.get("left_out").is_none() {
                named += 1;
                let has = inside(&name.replace('.', "-")).map(|m| m.parser_sha256);
                assert_eq!(has.as_deref(), of["parser_sha256"].as_str(), "{name}");
            }
        }
        for name in made["ours"].as_table().unwrap().keys() {
            assert!(is_inside(name), "{name}");
        }
        for entry in crate::intel::pack_source::catalog() {
            let has = inside(&entry.name).unwrap_or_else(|| panic!("{} is not there", entry.name));
            assert!(entry.pack.is_some() || entry.wasm_sha256.as_ref() == Some(&has.parser_sha256));
            assert_eq!((has.version, has.extensions.as_slice()), (entry.version(), entry.claims()));
        }
        assert!(named > 200, "{named}");
    }

    #[test]
    fn a_parse_past_its_budget_is_abandoned() {
        let rust = crate::intel::Lang::named("rust").unwrap().language().unwrap();
        let text = "fn f() { let x = 1; }\n".repeat(20_000);
        let mut parser = Parser::new();
        attach_store(&mut parser);
        parser.set_language(&rust).unwrap();
        assert!(with_budget(Duration::ZERO, || parse_within(&mut parser, &text, "test")).is_none());
        assert!(parse_within(&mut parser, &text, "test").is_some());
        let cancelled = within_budget(|allowed| allowed.flag.load(Ordering::Relaxed));
        assert_eq!(cancelled, 0, "a quick call is never cancelled");
        assert_eq!(with_budget(Duration::ZERO, || within_budget(|a| a.flag.load(Ordering::Relaxed))), 1);
    }

    /// Works until the flag is raised, or for as long as is given.
    fn works(allowed: &Allowed, most: Duration) -> bool {
        let ran = crate::work::thread_ran();
        while allowed.flag.load(Ordering::Relaxed) == 0 && crate::work::thread_ran() - ran < most {
            std::hint::spin_loop();
        }
        allowed.flag.load(Ordering::Relaxed) != 0
    }

    /// The colours of an HTML page were given up while the languages in it loaded, or while others had the cores.
    #[test]
    fn only_work_on_the_text_counts_towards_its_time() {
        let (budget, hour) = (Duration::from_millis(40), Duration::from_secs(3600));
        with_times(Times { budget, hung: hour }, || {
            within_budget(|allowed| {
                std::thread::sleep(budget * 3);
                assert!(!works(allowed, Duration::ZERO), "it had not run at all");
                assert!(!allowed.loads(|| works(allowed, budget * 3)), "a language loaded");
                assert!(!allowed.is_spent());
                assert!(works(allowed, hour) && allowed.is_spent(), "the watchdog raised the flag");
            })
        });
        with_times(Times { budget, hung: budget * 4 }, || {
            within_budget(|allowed| {
                allowed.loads(|| std::thread::sleep(budget * 3));
                let began = Instant::now();
                while allowed.flag.load(Ordering::Relaxed) == 0 {
                    assert!(began.elapsed() < Duration::from_secs(60), "it waits for ever");
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(!allowed.is_spent(), "it was not its own work");
            })
        });
    }

    #[test]
    fn a_pack_from_a_later_format_or_with_a_broken_parser_is_refused() {
        let mut files = bundled("angular");
        let manifest = String::from_utf8(files["pack.toml"].clone()).unwrap();
        files.insert("pack.toml".into(), manifest.replace("format = 1", "format = 9").into_bytes());
        let err = from_files(files, Origin::Bundled).unwrap_err();
        assert!(format!("{err:#}").contains("format 9"), "{err:#}");

        // A parser that is not the one pack.toml names is refused before it is loaded...
        let mut files = bundled("angular");
        files.insert("parser.wasm".into(), b"\0asm not really".to_vec());
        let err = from_files(files.clone(), Origin::Bundled).unwrap_err();
        assert!(format!("{err:#}").contains("parser_sha256"), "{err:#}");
        // ...and one that is named but broken is no language, not a crash.
        let sha = crate::text::sha256(&files["parser.wasm"]);
        let named = manifest.lines().map(|l| {
            if l.starts_with("parser_sha256") { format!("parser_sha256 = \"{sha}\"") } else { l.to_string() }
        });
        files.insert("pack.toml".into(), named.collect::<Vec<_>>().join("\n").into_bytes());
        let pack = from_files(files, Origin::Bundled).unwrap();
        assert!(pack.language().is_none());
        assert!(pack.known_problem().is_some());
    }

    #[test]
    fn a_file_that_was_too_slow_is_not_read_again_until_there_is_more_time() {
        let lang = crate::intel::Lang::named("rust").unwrap();
        let text = "fn f(a: usize) -> usize { let x = a; x }\n".repeat(40_000);
        // However long it waits for a core, it ends by its own work.
        let budget = Duration::from_millis(60);
        let times = Times { budget, hung: Duration::from_secs(3600) };
        let took = |text: &str| {
            let ran = crate::work::thread_ran();
            let parsed = with_times(times, || crate::intel::symbols::parse(lang, text));
            assert!(parsed.abandoned);
            crate::work::thread_ran() - ran
        };
        assert!(took(&text) >= budget);
        let again = took(&text);
        assert!(again < budget / 2, "{again:?}");
        assert!(took(&format!("{text} ")) >= budget, "it changed");
        // What is quick in a file is still done where another work on it was slow.
        let text = "fn g(b: usize) {}\n";
        with_budget(budget, || {
            crate::intel::slow::remember(&format!("{} declarations", lang.pack().fingerprint()), text)
        });
        with_budget(budget, || {
            assert!(crate::intel::symbols::parse(lang, text).abandoned);
            assert!(crate::intel::facts::parse(lang, text).is_some());
        });
    }

    #[test]
    fn a_parse_that_waits_for_a_core_does_not_run_out() {
        with_budget(Duration::from_millis(40), || {
            let mut deadline = Deadline::start();
            std::thread::sleep(Duration::from_millis(60));
            assert!(deadline.check().is_continue(), "it had not run at all");
            let started = Instant::now();
            while deadline.check().is_continue() {
                assert!(started.elapsed() < Duration::from_secs(5), "it never runs out");
            }
            let mut stuck = Deadline::start();
            std::thread::sleep(Duration::from_millis(40) * HANG_FACTOR / 2);
            assert!(stuck.check().is_break(), "nor does it wait for ever");
        });
    }

    /// A temporary directory with the angular pack's files in `src/` and an empty `packs/`.
    fn scratch(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let tmp = std::env::temp_dir().join(crate::brand::temp_name(tag));
        let (src, into) = (tmp.join("src"), tmp.join("packs"));
        std::fs::create_dir_all(&src).unwrap();
        for (name, bytes) in bundled("angular") {
            std::fs::write(src.join(name), bytes).unwrap();
        }
        (tmp, src, into)
    }

    fn read(src: &Path) -> Pack {
        read_dir(src, Origin::Installed(src.to_path_buf())).expect("reads")
    }

    #[test]
    fn installing_trusts_one_digest_and_a_changed_pack_is_not_loaded() {
        let (tmp, src, into) = scratch("packs-test");
        std::fs::write(src.join("evil.so"), b"never copied").unwrap();
        let pack = read(&src);
        install(&pack, &into).expect("install");
        let key = pack.key();
        assert!(!into.join(&key).join("evil.so").exists(), "only the pack's own files are copied");
        assert_eq!(Trusted::read(&into).unwrap().packs(), vec![(key.clone(), pack.digest.clone())]);
        assert_eq!(Trusted::read(&into).unwrap().uses().get("angular"), Some(&pack.manifest.version));

        // Loaded beside the bundled one, after it: the installed copy is the one read.
        let (Loaded { packs, .. }, refused) = load(Some(&into));
        assert!(refused.is_empty(), "{refused:?}");
        let angular: Vec<&Pack> = packs.iter().filter(|p| p.manifest.name == "angular").collect();
        assert_eq!(angular.len(), 2);
        assert_eq!(angular[1].origin, Origin::Installed(into.join(&key)));

        // A file edited after install no longer hashes to what was trusted: not loaded, and
        // the bundled pack reads the language again.
        std::fs::write(into.join(&key).join("highlights.scm"), "(identifier) @variable").unwrap();
        let (Loaded { packs, .. }, refused) = load(Some(&into));
        assert_eq!(refused, vec![(key.clone(), "its files changed since it was trusted".into())]);
        let angular: Vec<&Pack> = packs.iter().filter(|p| p.manifest.name == "angular").collect();
        assert_eq!(angular.len(), 1);
        assert_eq!(angular[0].origin, Origin::Bundled);

        assert_eq!(remove("angular", &into).unwrap(), vec![key.clone()]);
        assert!(!into.join(&key).exists());
        assert!(!Trusted::read(&into).unwrap().uses().contains_key("angular"), "its pick goes with it");
        assert!(remove("angular", &into).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A second version of a language installs beside the first; `[use]` follows the latest
    /// install, can be set back, and removing one version leaves the other.
    #[test]
    fn versions_live_side_by_side_and_use_picks_one() {
        let (tmp, src, into) = scratch("packs-versions");
        let first = read(&src);
        install(&first, &into).unwrap();
        let manifest = std::fs::read_to_string(src.join("pack.toml")).unwrap();
        let bumped = manifest.lines().map(|l| {
            if l.starts_with("version") { "version = \"9.9.9\"".to_string() } else { l.to_string() }
        });
        std::fs::write(src.join("pack.toml"), bumped.collect::<Vec<_>>().join("\n")).unwrap();
        let second = read(&src);
        install(&second, &into).unwrap();
        let trusted = Trusted::read(&into).unwrap();
        assert_eq!(trusted.packs().len(), 2);
        assert_eq!(trusted.uses().get("angular").map(String::as_str), Some("9.9.9"));

        set_use("angular", Some(&first.manifest.version), &into).unwrap();
        let (loaded, refused) = load(Some(&into));
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(loaded.uses.get("angular"), Some(&first.manifest.version));
        assert_eq!(
            loaded.packs.iter().filter(|p| p.manifest.name == "angular").count(),
            3,
            "bundled and two installed"
        );

        assert_eq!(remove(&second.key(), &into).unwrap(), vec![second.key()]);
        assert!(into.join(first.key()).is_dir() && !into.join(second.key()).exists());
        assert_eq!(
            Trusted::read(&into).unwrap().uses().get("angular"),
            Some(&first.manifest.version),
            "the pick was the other one"
        );
        assert!(split_key("angular@../x").is_err() && split_key("a b").is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A parse that never comes back puts its pack away: nothing more is handed to it.
    #[test]
    fn a_hung_parse_puts_its_pack_away() {
        let pack: &'static Pack =
            Box::leak(Box::new(from_files(bundled("angular"), Origin::Bundled).unwrap()));
        assert!(pack.language().is_some());
        let busy = with_budget(Duration::from_millis(5), || pack.busy("stuck.html", Timed::Grammar));
        let until = Instant::now() + Duration::from_secs(5);
        while !pack.is_hung() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(pack.is_hung(), "the watch put it away");
        assert!(pack.language().is_none() && pack.highlight_config(&[]).is_none());
        let said = refused().into_iter().find(|(k, why)| k == &pack.key() && why.contains("never came back"));
        assert!(said.is_some_and(|(_, why)| why.ends_with(&pack.again()) && !why.contains("packs retry")));
        drop(busy);

        // A parse that comes back in time leaves its pack alone.
        let quick: &'static Pack =
            Box::leak(Box::new(from_files(bundled("angular"), Origin::Bundled).unwrap()));
        with_budget(Duration::from_millis(5), || drop(quick.busy("quick.html", Timed::Grammar)));
        // So does one that waits for another language to load.
        let busy = with_budget(Duration::from_millis(5), || quick.busy("page.html", Timed::WithHost));
        busy.loads(|| std::thread::sleep(HANG_FLOOR + Duration::from_millis(200)));
        drop(busy);
        assert!(!quick.is_hung());
    }

    #[test]
    fn hung_toml_refuses_a_pack_until_retry() {
        let (tmp, src, into) = scratch("packs-hung");
        let pack = read(&src);
        install(&pack, &into).unwrap();
        let mut hung = Hung::default();
        hung.0.insert(
            pack.digest.clone(),
            HungEntry {
                name: "angular".into(),
                version: pack.manifest.version.clone(),
                why: "a parse of x never came back".into(),
            },
        );
        hung.write(&into).unwrap();
        let (_, refused) = load(Some(&into));
        assert!(
            refused.iter().any(|(k, why)| k == &pack.key() && why.contains("never came back")),
            "{refused:?}"
        );
        assert!(kept_out("angular", &pack.manifest.version, &into).is_some());
        assert_eq!(kept_out("angular", "99.0.0", &into), None, "another version did not hang");
        assert_eq!(retry("angular", &into).unwrap(), 1);
        let (_, refused) = load(Some(&into));
        assert!(refused.is_empty(), "{refused:?}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_hang_waits_for_whoever_writes_hung_toml() {
        let (tmp, src, into) = scratch("packs-hung-beside");
        let pack = read(&src);
        std::thread::scope(|all| {
            let other = writing(&into).unwrap();
            let hang = crate::work::spawn_scoped(all, "hang", || keep_away(&pack, "stuck", &into));
            std::thread::sleep(Duration::from_millis(200));
            assert!(Hung::read(&into).0.is_empty(), "it wrote beside the other");
            drop(other);
            hang.join().unwrap().unwrap();
        });
        assert_eq!(Hung::read(&into).why(&pack).as_deref(), Some("stuck"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_language_of_the_app_is_removed_by_its_name_and_adding_it_forgets_that() {
        let (tmp, src, into) = scratch("packs-removed");
        let pack = read(&src);
        install(&pack, &into).unwrap();
        let away = || kept_out("angular", "99.0.0", &into).is_some();
        assert!(!away());
        remove(&pack.key(), &into).unwrap();
        assert!(!away(), "the app's own reads again");
        install(&pack, &into).unwrap();
        remove("angular", &into).unwrap();
        assert!(away());
        install(&pack, &into).unwrap();
        assert!(!away());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn installed_files_are_the_bytes_that_were_read_not_a_second_read() {
        let (tmp, src, into) = scratch("packs-bytes");
        let pack = read(&src);
        // The source changes between showing the pack and installing it.
        std::fs::write(src.join("highlights.scm"), "(identifier) @variable").unwrap();
        install(&pack, &into).unwrap();
        assert_eq!(read_dir(&into.join(pack.key()), Origin::Bundled).unwrap().digest, pack.digest);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_pack_cannot_be_installed_over_itself() {
        let (tmp, src, into) = scratch("packs-self");
        install(&read(&src), &into).unwrap();
        let installed = into.join(read(&src).key());
        let err = install(&read(&installed), &into).unwrap_err();
        assert!(format!("{err:#}").contains("installed already"), "{err:#}");
        assert!(read(&installed).validate().is_ok(), "its files are untouched");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_in_a_pack_is_refused_before_it_is_read() {
        let (tmp, src, _) = scratch("packs-link");
        std::fs::rename(src.join("highlights.scm"), tmp.join("elsewhere.scm")).unwrap();
        std::os::unix::fs::symlink(tmp.join("elsewhere.scm"), src.join("highlights.scm")).unwrap();
        let err = read_dir(&src, Origin::Bundled).unwrap_err();
        assert!(format!("{err:#}").contains("not a regular file"), "{err:#}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_name_that_is_a_path_is_refused_by_remove_and_by_loading() {
        let (tmp, src, into) = scratch("packs-names");
        std::fs::create_dir_all(&into).unwrap();
        for name in ["", "..", "../src", "a/b"] {
            assert!(remove(name, &into).is_err(), "{name:?}");
        }
        std::fs::write(into.join("trusted.toml"), "[packs]\n\"../src\" = \"0\"\n").unwrap();
        let (_, refused) = load(Some(&into));
        assert!(
            refused.iter().any(|(n, why)| n == "../src" && why.contains("must be letters")),
            "{refused:?}"
        );
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = src;
    }

    #[test]
    fn trusted_toml_keeps_its_comments_and_a_broken_one_is_never_rewritten() {
        let (tmp, src, into) = scratch("packs-trusted");
        std::fs::create_dir_all(&into).unwrap();
        let path = into.join("trusted.toml");
        std::fs::write(&path, "# mine, keep me\n[packs]\n").unwrap();
        install(&read(&src), &into).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# mine, keep me") && text.contains("\"angular@"), "{text}");

        std::fs::write(&path, "[packs\nangular = ").unwrap();
        assert!(install(&read(&src), &into).is_err());
        assert!(remove("angular", &into).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[packs\nangular = ", "left as it was");
        let (Loaded { packs, .. }, refused) = load(Some(&into));
        assert!(refused.iter().any(|(n, _)| n == "trusted.toml"), "{refused:?}");
        assert!(packs.iter().all(|p| p.origin == Origin::Bundled));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
