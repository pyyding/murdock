//! Which of a program's front doors a change reaches: the routes, jobs and listeners whose code
//! path runs through a changed declaration.
//!
//! `impact` answers one hop — who writes this name. A reviewer of a backend change asks a
//! different question: *which APIs does this affect, and did the author mean to affect them?*
//! That is the same walk taken upward until it reaches a declaration nothing in the program
//! calls because something outside does — a `@PostMapping` method, a `@Scheduled` job.
//!
//! Each front door comes back **intended** (the change edits its handler, or a type its signature
//! carries) or **collateral** (reached only through shared code), with the chain of calls that
//! reached it, and its **state**: new, removed, edited (the change edits its own lines) or
//! reached. Nothing of a door's contract is compared, so no state says it is the same. The second list is the one a review exists for: the v1 endpoint that changed
//! behaviour because a v3 feature was written into a shared service.
//!
//! What a front door *is* comes from the framework packs (`framework.rs`): a query per
//! language that captures `@door.route` / `@door.job` / `@door.listener` with the `@name` of
//! the declaration. With no pack applying, nothing is a front door and the answer says so.
//!
//! Still a name walk, not a compiler's. Two things keep it from flooding:
//! - a call through an interface is followed only to the class that implements it, by reading
//!   `implements` / `extends` off the class declaration, so `orderService.total()` reaches
//!   `OrderServiceImpl.total` and not every `total` in the repository;
//! - every hop says how it was known: **typed** when the receiver is a field declared as the
//!   class (or a supertype of it) the callee lives in, or a bare call inside that same class;
//!   **name** when only the spelling matched, and such a one is not followed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use serde::Serialize;

use tree_sitter::{Query, QueryCursor, StreamingIterator};

use super::deps::plain;
use super::facts::{
    Called, Facts, Given, Local, Part, Place, Receiver, Role, Slot, by_module, last_word, receiver,
};
use super::framework::{ClientRule, Frameworks};
use super::impact::Touched;
use super::imports::is_script;
use super::index::{Index, Mention, Shown};
use super::lang::Lang;
use super::pack::Conventions;
use super::scope::{Meant, Wanted};
use super::symbols::{self, Kind, Shape, Symbol};
use crate::review::Diff;

pub mod sight;

/// Calls followed up from a changed declaration before the walk gives up on that path. Seven, from
/// `evals/reach/`: five missed screens that render a changed view through a toolbar, a stack and
/// a container (recall 71% → 88%, precision 100% at both, 15–20% more time).
const MAX_HOPS: usize = 7;
/// More implementations than this make a type a plug-in point: which one runs is picked as the
/// program runs (a command handler by its `@CommandType`, a provider by its key), and a call
/// through the type says nothing of any one of them.
const PLUGGED: usize = 20;
/// Declarations visited in all, past which the walk takes in one more level and stops: a wide
/// change still ends. Seven calls deep bounds every walk measured (2026-12-16, the eval's 34
/// commits and the gauntlet's 44): the largest took 3033 declarations, the next 2431 and 1841,
/// the rest under 800. This lies above them all, so it decides no measured result.
const MAX_NODES: usize = 5000;

/// A front door a framework query found: `@door.<kind>` with its `@name` on `name_line`.
#[derive(Debug, Clone)]
struct DoorMatch {
    kind: String,
    /// Empty for a door registered by a call (`router.get('/x', …)`): such a door is its span.
    name: String,
    name_line: u32,
    /// Lines of the node `@door.<kind>` captured.
    start: u32,
    end: u32,
    /// Its first line with the decorators written over it, outside its own node (TypeScript's).
    head: u32,
    /// Its path is written out (a string), not a name that holds one: only then is a page's
    /// route read.
    route_read: bool,
    /// The lines of the header of the declaration it is in (a class), with what is written over
    /// that: from its first decorator to where its body starts.
    within: Option<(u32, u32)>,
    verb: Option<String>,
    path: Option<String>,
    framework: String,
    /// The pack's `[labels]` template for this kind, when it has one.
    template: Option<String>,
}

/// `@prefix` / `@prefix.path`: a path in front of every route inside lines `start..=end`.
///
/// With a `target` it is a **mount** instead (`@mount`, `@mount.path`, `@mount.target`): the
/// declaration at those lines hands every request under its path to another class — a JAX-RS
/// sub-resource locator, `@Path("/catalog") Class<CatalogApi> catalog()`. A mount is no prefix
/// of its own file; it is the front part of every route of `target`, wherever that is
/// written (`Files::mounts_of`).
#[derive(Debug, Clone)]
struct Prefix {
    path: String,
    start: u32,
    end: u32,
    target: Option<String>,
}

/// `@client.<kind>` with its `@path`: a call that reaches a door of that kind by the path both
/// write, which may be in another language (a phone app's `useRead('/v1/home')`).
#[derive(Debug, Clone)]
struct Asking {
    kind: String,
    path: String,
    /// The HTTP method, where the pack says it.
    method: Option<&'static str>,
    line: u32,
}

/// A type by its name, and the file that declares it where the name was read beside a declaration.
#[derive(Clone, PartialEq)]
struct Known {
    name: String,
    /// [`OUTSIDE`] for a library's.
    home: Option<String>,
}

/// The home of a type that no file of the repository declares, where that is certain.
const OUTSIDE: &str = "(outside)";

impl Known {
    /// The type written `name` behind `module` in `site`: what the file declares or imports by it, under
    /// the name it has where it is declared (`Plan as FoldPlan`).
    fn written(index: &Index, site: &str, module: Option<&str>, name: &str) -> Known {
        let written = module.map_or(name.to_string(), |m| format!("{m}::{name}"));
        let found = match index.meant(site, &written, Wanted::Types) {
            Meant::At { path, name } if !is_alias(index, &path, &name) => Some((name, path)),
            Meant::Outside => Some((name.to_string(), OUTSIDE.to_string())),
            _ => None,
        };
        match found {
            Some((name, home)) => Known { name, home: Some(home) },
            None => Known { name: name.to_string(), home: home_behind(index, site, module, name) },
        }
    }

    /// With the home a name match gives, where nothing written says one.
    fn or_by_name(mut self, index: &Index, site: &str, module: Option<&str>) -> Known {
        self.home = self.home.or_else(|| meant_by(index, &types_of(index, &self.name), site, module));
        self
    }

    /// The type `ty` that a declaration of `path` writes, whose `Self` is `on`.
    fn on(index: &Index, path: &str, ty: &str, on: Option<&Known>) -> Option<Known> {
        match on.filter(|_| ty == "Self") {
            Some(on) => Some(on.clone()),
            None if ty.starts_with("Self") => None,
            None => {
                let (module, name) = by_module(ty);
                Some(Known::written(index, path, module, name).or_by_name(index, path, module))
            }
        }
    }

    fn outside(&self) -> bool {
        self.home.as_deref() == Some(OUTSIDE)
    }
}

/// Whether the type `name` of the file `path` is another name for some type (`type Plan = fold::Plan`).
fn is_alias(index: &Index, path: &str, name: &str) -> bool {
    index.files.get(path).is_some_and(|f| f.symbols.iter().any(|s| s.name == name && s.kind == Kind::Type))
}

/// The file declaring the type `name` that code of `site` is written on (`impl Plan`).
fn home_of_class(index: &Index, site: &str, name: &str) -> Option<String> {
    let known = Known::written(index, site, None, name);
    known.home.or_else(|| meant_of(index, &types_of(index, name), site))
}

/// The route a declaration asks for by its path, as the door it is listed as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Route {
    /// `GET /v1/change`; for one the change takes away it ends in [`REMOVED`].
    pub label: String,
    pub path: String,
    pub line: u32,
    /// The steps from the door to the call that asks: none where the door asks itself.
    pub through: usize,
}

/// Which route each call of a chain asks for: the file, line and declaration of the call, and the
/// declaration the route leads to, which the chain names next.
type Asked = BTreeMap<(String, u32, String, Option<(String, String)>), Route>;

/// What a door answers: the kind, the method where it has one, and its whole path.
struct Answers {
    kind: String,
    method: Option<&'static str>,
    route: String,
}

impl Answers {
    fn of(m: &DoorMatch, prefixes: &[Prefix]) -> Option<Answers> {
        let line = if m.name.is_empty() { m.start } else { m.name_line };
        let around = around(prefixes, line).into_iter().map(|p| p.path.as_str());
        let route = join_route(around.chain([m.path.as_deref()?]));
        Some(Answers { kind: m.kind.clone(), method: m.verb.as_deref().and_then(method_in), route })
    }

    fn to(&self, a: &Asking) -> bool {
        let other = a.method.is_some() && self.method.is_some() && a.method != self.method;
        a.kind == self.kind && !other && asks_for(&a.path, &self.route)
    }
}

/// How deep mounts are followed: a root mounting a resource mounting a resource is three.
const MAX_MOUNTS: usize = 6;

/// Prefixes around `line`, outermost first (a mount's front part ahead of the class's own
/// `@Path`: both start on the class's first line, and the mount was put first).
fn around(prefixes: &[Prefix], line: u32) -> Vec<&Prefix> {
    let mut around: Vec<&Prefix> =
        prefixes.iter().filter(|p| p.target.is_none() && p.start <= line && line <= p.end).collect();
    around.sort_by_key(|p| p.start);
    around
}

/// How one hop of a chain was known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Evidence {
    /// The callee was reached from what it implements: `OrderService.total` ← `OrderServiceImpl.total`.
    Implements,
    /// The receiver is declared as the callee's class or a supertype of it, or the call is bare
    /// inside that class.
    Typed,
    /// Only the name matched.
    Name,
}

/// One step of the way from a front door down to the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hop {
    /// `OrdersV1Controller.create`.
    pub at: String,
    pub path: String,
    /// The line of the call that leads to the next step, or of the declaration for the last.
    pub line: u32,
    pub evidence: Evidence,
}

/// A type in a front door's signature that the change edits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Contract {
    /// `CreateOrderRequest`, or the handler itself when its own signature changed.
    pub ty: String,
    /// `edited`, `added`, `removed`, or `signature` for the handler's own.
    pub how: String,
    /// The signature type it is reached through, when it is a field's type and not named there.
    pub via: Option<String>,
    /// `via` extends `ty` rather than holding a field of it: the response's base class.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub extends: bool,
    pub hunks: Vec<String>,
}

/// A client operation that reaches a front door: `query GetWorkspaceFromInviteHash` selecting
/// `findWorkspaceFromInviteHash`, and the code that uses what codegen made of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Client {
    /// `query GetWorkspaceFromInviteHash`.
    pub operation: String,
    pub path: String,
    pub line: u32,
    /// Where its generated names are used: the declaration each use sits in.
    pub users: Vec<Hop>,
    /// One step further: where each user is itself used — the component or page behind a hook.
    pub used_by: Vec<Hop>,
}

/// A changed migration, with the statements it adds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Migration {
    pub path: String,
    /// Added lines that start a schema statement (`ALTER TABLE …`, `CREATE INDEX …`, or a
    /// changelog's `addColumn` / `createTable`), trimmed.
    pub statements: Vec<String>,
}

/// A front door the change reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Door {
    /// `POST /v1/orders`, `job nightlyInvoice`, `listener onPaid`.
    pub label: String,
    /// The declaration it is: `OrdersV1Controller.create`.
    pub at: String,
    pub path: String,
    pub line: u32,
    /// The framework pack whose query found it.
    pub framework: String,
    /// The kind the pack's query captured it as: `@door.route` is `route`, `@door.graphql`
    /// `graphql` — what a pack's `[[clients]]` rule names to follow it to its callers.
    pub kind: String,
    /// The change edits its handler, or a type that the handler's signature carries.
    pub intended: bool,
    /// Types the change edits that the handler's signature names — its request and response —
    /// directly or one field down.
    pub contract: Vec<Contract>,
    /// The client operations that select this door, and where their generated names are used.
    pub clients: Vec<Client>,
    /// From the front door down to the changed declaration.
    pub chain: Vec<Hop>,
    /// What the change does to the door itself. Never a word about its contract: nothing of it
    /// is compared.
    pub state: State,
    /// What was not read of the door, and why: a page whose route is written as a name. A door
    /// that says nothing here was read as its state says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_read: Option<String>,
    /// The route its chain goes through, asked for by its path: every screen that reads one answer
    /// says the same one here. The nearest the change, where it goes through two.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asks: Option<Route>,
}

/// What a change does to a door, read off the doors each side of a changed file declares and the
/// code lines it edits. A label only: it never orders, hides or ends anything.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// It did not exist before: a new route, job or page.
    New,
    /// It is gone; its label then ends in [`REMOVED`].
    Removed,
    /// The change edits its own lines: the declaration with what is written over it, the header
    /// of the class it is in, or the call that registers it.
    Edited,
    /// The change edits code the door reaches, and none of the door's own lines.
    #[default]
    Reached,
}

/// What a removed door's label ends in.
pub const REMOVED: &str = "  (removed)";

impl Door {
    /// The calls between the door and what the change edits: the steps its chain shows.
    pub fn calls(&self) -> usize {
        self.chain.len().saturating_sub(1)
    }

    /// Whether the change leaves it asking for a door that is gone.
    pub fn left_behind(&self) -> bool {
        self.chain.last().is_some_and(|h| h.at.ends_with(REMOVED))
    }

    /// The door as a caller would name it, without [`REMOVED`].
    pub fn name(&self) -> &str {
        if self.state == State::Removed {
            self.label.strip_suffix(REMOVED).unwrap_or(&self.label)
        } else {
            &self.label
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Entrypoints {
    /// Every changed file that could be code, where none is followed: an empty list of doors then says
    /// nothing of what the change reaches. Empty where any is.
    pub not_followed: Vec<NotFollowed>,
    pub doors: Vec<Door>,
    /// Declarations the walk visited, and whether it stopped early.
    pub visited: usize,
    pub truncated: bool,
    /// Which limits stopped the walk where it stopped early, in words.
    pub limits: Vec<String>,
    /// Changed files under a migrations folder: the schema half of the contract.
    pub migrations: Vec<Migration>,
    /// The framework packs that applied, each with why.
    pub frameworks: Vec<(String, String)>,
    /// The packages the change edits code in that no applied pack reads front doors in: why a
    /// change can reach nothing (a web app's router nobody wrote a pack for), said by folder.
    pub unread: Vec<String>,
}

/// A declaration waiting to be walked: how deep, and the type it was reached for when that type
/// is only written as a type there.
struct Step {
    node: Node,
    depth: usize,
    carried: Option<String>,
    /// The carried type is the container of the changed one, lifted once already: a handler's
    /// contract reaches one field down, and so does the walk (`RoleDTO` for a changed
    /// `PredicateDTO`, not every type that holds a `RoleDTO` in turn).
    lifted: bool,
}

/// Steps waiting, the shallowest taken first and each level by file and declaration: a level is
/// walked whole before the next, in an order that does not hang on the order the changes or the
/// callers were met in. A declaration waiting twice keeps both, in the order they came.
#[derive(Default)]
struct Levels {
    waiting: BTreeMap<usize, BTreeMap<(String, usize, u64), Step>>,
    came: u64,
}

impl Levels {
    fn push_back(&mut self, step: Step) {
        self.came += 1;
        let key = (step.node.path.clone(), step.node.ix, self.came);
        self.waiting.entry(step.depth).or_default().insert(key, step);
    }

    fn pop_front(&mut self) -> Option<Step> {
        let mut level = self.waiting.first_entry()?;
        let step = level.get_mut().pop_first().map(|(_, step)| step);
        if level.get().is_empty() {
            level.remove();
        }
        step
    }
}

/// A declaration by file and symbol index, and the one it was first reached from with the hop.
type CameFrom = BTreeMap<(String, usize), Option<((String, usize), Hop)>>;

/// One declaration the walk stands on.
#[derive(Debug, Clone)]
struct Node {
    path: String,
    /// Index into that file's symbols.
    ix: usize,
}

/// A file read once: its text and its declarations.
struct File<'a> {
    lines: Lines,
    /// The index's own: a walk reads thousands of files and copied every one's declarations.
    symbols: &'a [Symbol],
    doors: Vec<DoorMatch>,
    prefixes: Vec<Prefix>,
    askings: Vec<Asking>,
    /// How its language writes member access, `this` and annotations (`pack.toml`).
    conventions: Conventions,
    /// What each reference in it does, from its pack's `refs.scm` and `locals.scm`; `None` for a
    /// language without them.
    facts: Facts,
}

/// A file's text with where each line starts: one string, where a string per line cost a
/// walk of a large repository tens of megabytes in headers alone.
#[derive(Default)]
struct Lines {
    text: String,
    starts: Vec<u32>,
}

impl Lines {
    fn of(text: String) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i as u32 + 1));
        // `str::lines`: a last line ending in a newline is not followed by an empty one.
        if text.ends_with('\n') || text.is_empty() {
            starts.pop();
        }
        Self { text, starts }
    }

    /// Line `ix`, 0-based, without its `\n` or `\r\n`.
    fn get(&self, ix: usize) -> Option<&str> {
        let start = *self.starts.get(ix)? as usize;
        let end = self.starts.get(ix + 1).map_or(self.text.len(), |e| *e as usize - 1);
        let line = &self.text[start..end];
        let line = line.strip_suffix('\n').unwrap_or(line);
        Some(line.strip_suffix('\r').unwrap_or(line))
    }
}

struct Files<'a> {
    /// The files with an `Asking`, looked for when the walk first meets a door with a path.
    asking: Option<Vec<String>>,
    /// Where each class is mounted (`Prefix::target`), the whole path in front of its routes.
    mounts: BTreeMap<String, Vec<String>>,
    /// The files with a mount naming each class (`mounted_in`).
    mounted_in: BTreeMap<String, Vec<String>>,
    /// Files whose classes' mounts are in front of their routes, or being put there.
    mounted: BTreeSet<String>,
    /// Any applied pack captures `@mount`: without one there is nothing to look for.
    mounting: bool,
    root: &'a Path,
    index: &'a Index,
    read: BTreeMap<String, Option<File<'a>>>,
    /// Files read ahead (`prefetch`), taken by `read_file` as the walk asks for them.
    ready: HashMap<String, Option<File<'a>>>,
    /// Each language's framework queries, compiled once: `(pack, query)`.
    queries: BTreeMap<String, Vec<(String, Query)>>,
    frameworks: &'a Frameworks,
    /// What each path is (`review/kinds.rs`): code is walked, tests, stories and generated
    /// files are not — a helper in a test calls everything and reaches nothing a user can.
    kinds: crate::review::kinds::Rules,
    /// Whether each file is a module of a test build alone (`only_for_tests`).
    test_files: BTreeMap<String, bool>,
    /// How many types of each name the index declares, counted once per name asked.
    types_named: BTreeMap<String, usize>,
    /// Every place each name is written, read once per name: a walk meets `get`, `findOne`,
    /// `create` on many declarations, and their places are the same whichever one asks.
    mentions: BTreeMap<String, std::rc::Rc<Vec<super::index::Mention>>>,
    /// The operations the applied packs' spec documents declare, by `operationId`.
    operations: BTreeMap<String, Vec<super::framework::Operation>>,
    /// Each changed file's two sides as the door queries read them, once for every reader.
    sided: BTreeMap<String, std::rc::Rc<Sided>>,
}

/// A changed file's two sides: their text and what the door queries find in each.
struct Sided {
    lang: Lang,
    old_text: String,
    new_text: String,
    old: (Vec<DoorMatch>, Vec<Prefix>),
    new: (Vec<DoorMatch>, Vec<Prefix>),
}

impl File<'_> {
    /// The innermost door that a call around `line` registers.
    fn registered_at(&self, line: u32) -> Option<&DoorMatch> {
        let around = self.doors.iter().filter(|d| d.name.is_empty() && d.start <= line && line <= d.end);
        around.min_by_key(|d| d.end - d.start)
    }
}

impl Files<'_> {
    /// Whether the repository declares more than one type called `name`.
    fn ambiguous(&mut self, name: &str) -> bool {
        let index = self.index;
        *self.types_named.entry(name.to_string()).or_insert_with(|| types_named(index, name)) > 1
    }

    fn is_code(&self, path: &str) -> bool {
        self.kinds.kind_of(path) == crate::review::kinds::Kind::Code
            && !path.contains(".stories.")
            && !path.contains("__stories__")
    }

    /// Whether a chain may go through `path`: code, and not of a test build alone.
    fn is_walked(&mut self, path: &str) -> bool {
        self.is_code(path) && !self.only_for_tests(path)
    }

    /// Whether `path` is a module that a test build alone has: the file above it, or one above that,
    /// says `#[cfg(test)] mod name;`.
    fn only_for_tests(&mut self, path: &str) -> bool {
        if let Some(known) = self.test_files.get(path) {
            return *known;
        }
        let mut at = path.to_string();
        let found = loop {
            let Some((above, name)) = super::imports::parent_modules(&at) else { break false };
            let up = above.into_iter().find_map(|p| {
                let file = self.get(&p)?;
                let says = |ix| file.lines.get(ix).is_some_and(|l| super::imports::declares_module(l, name));
                let line = (0..file.lines.starts.len()).find(|&ix| says(ix))?;
                Some((file.facts.in_tests(line as u32 + 1), p))
            });
            match up {
                Some((false, p)) => at = p,
                Some((true, _)) => break true,
                None => break false,
            }
        };
        self.test_files.insert(path.to_string(), found);
        found
    }

    /// Whether a step up to `node` by `hop` is in test code: the declaration, or the call in it.
    fn step_in_tests(&mut self, node: &Node, hop: &Hop) -> bool {
        self.get(&node.path).is_some_and(|f| {
            f.facts.in_tests(f.symbols[node.ix].line) || hop.path == node.path && f.facts.in_tests(hop.line)
        })
    }

    /// Whether what the change touched is there for tests alone, where it stands now: a line the change
    /// takes away counts from the old top.
    fn is_test(&mut self, t: &Touched) -> bool {
        self.get(&t.path).is_some_and(|f| {
            let of_its_name =
                (0..f.symbols.len()).filter(|&ix| symbols::qualified(f.symbols, ix) == t.qualified);
            let now = of_its_name.min_by_key(|&ix| f.symbols[ix].line.abs_diff(t.line));
            now.is_some_and(|ix| f.facts.in_tests(f.symbols[ix].line))
        })
    }
}

impl<'a> Files<'a> {
    fn over(root: &'a Path, index: &'a Index, frameworks: &'a Frameworks) -> Files<'a> {
        Files {
            root,
            index: {
                index.read_crates(root);
                index
            },
            read: BTreeMap::new(),
            ready: HashMap::new(),
            queries: BTreeMap::new(),
            frameworks,
            kinds: crate::review::kinds::Rules::load_or_default(root),
            mounts: BTreeMap::new(),
            mounted_in: BTreeMap::new(),
            mounted: BTreeSet::new(),
            asking: None,
            test_files: BTreeMap::new(),
            types_named: BTreeMap::new(),
            mentions: BTreeMap::new(),
            operations: frameworks.operations(root),
            sided: BTreeMap::new(),
            mounting: frameworks
                .applied
                .iter()
                .any(|a| a.framework.queries.values().any(|q| q.contains("@mount"))),
        }
    }

    fn get(&mut self, path: &str) -> Option<&File<'a>> {
        self.read_only(path);
        if self.mounting && !self.mounted.contains(path) {
            self.mount(path);
        }
        self.read.get(path).and_then(Option::as_ref)
    }

    /// Read `path` once, putting nothing in front of its routes.
    fn read_only(&mut self, path: &str) {
        if !self.read.contains_key(path) {
            let file = self.read_file(path);
            self.read.insert(path.to_string(), file);
        }
    }

    /// Put where each top-level class of `path` is mounted in front of its routes, the files
    /// mounting it done first, and the files mounting those, `MAX_MOUNTS` classes up. The chain
    /// keeps a stack of its own, so resources mounting resources hundreds deep cannot run out
    /// the thread's; a file already on it ends a cycle.
    fn mount(&mut self, path: &str) {
        self.mounted.insert(path.to_string());
        let first = self.mounters(path);
        let mut stack: Vec<(String, Vec<String>)> = vec![(path.to_string(), first)];
        while let Some((_, waiting)) = stack.last_mut() {
            if let Some(next) = waiting.pop() {
                if stack.len() + 1 < MAX_MOUNTS && self.mounted.insert(next.clone()) {
                    let theirs = self.mounters(&next);
                    stack.push((next, theirs));
                }
            } else if let Some((done, _)) = stack.pop() {
                self.put_mounts(&done);
            }
        }
    }

    /// The top-level classes of `path`, with their lines.
    fn classes(&self, path: &str) -> Vec<(String, u32, u32)> {
        let Some(Some(file)) = self.read.get(path) else { return Vec::new() };
        file.symbols
            .iter()
            .filter(|s| s.kind == Kind::Class && s.parent.is_none())
            .map(|s| (s.name.clone(), s.start, s.end))
            .collect()
    }

    /// The files mounting the classes of `path` whose mounts are not known yet.
    fn mounters(&mut self, path: &str) -> Vec<String> {
        let mut out = Vec::new();
        for (class, ..) in self.classes(path) {
            if self.mounts.contains_key(&class) {
                continue;
            }
            for p in self.mounted_in(&class) {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out
    }

    /// The code files with a mount naming `class`, read, in the order the index names them.
    fn mounted_in(&mut self, class: &str) -> Vec<String> {
        if let Some(known) = self.mounted_in.get(class) {
            return known.clone();
        }
        let found = self.index.mentions_of(self.root, &[class.to_string()], &Shown::new());
        let mut paths: Vec<String> =
            found.found.get(class).into_iter().flatten().map(|m| m.path.clone()).collect();
        paths.dedup();
        paths.retain(|p| self.is_code(p));
        self.prefetch(paths.clone());
        let mut out = Vec::new();
        for path in paths {
            self.read_only(&path);
            if let Some(Some(file)) = self.read.get(&path)
                && file.prefixes.iter().any(|p| p.target.as_deref() == Some(class))
            {
                out.push(path);
            }
        }
        self.mounted_in.insert(class.to_string(), out.clone());
        out
    }

    /// Put where each top-level class of `path` is mounted in front of its routes. A class
    /// mounted in more than one place takes the first: one label per handler.
    fn put_mounts(&mut self, path: &str) {
        let mut outer = Vec::new();
        for (name, start, end) in self.classes(path) {
            if let Some(first) = self.mounts_of(&name).into_iter().next() {
                outer.push(Prefix { path: first, start, end, target: None });
            }
        }
        if let Some(Some(file)) = self.read.get_mut(path)
            && !outer.is_empty()
        {
            outer.append(&mut file.prefixes);
            file.prefixes = outer;
        }
    }

    /// The whole paths `class` is mounted at: every mount naming it, under the prefixes (and
    /// mounts) around that mount in its own file, as the files mounting it stand. Reads nothing.
    fn mounts_of(&mut self, class: &str) -> Vec<String> {
        if let Some(known) = self.mounts.get(class) {
            return known.clone();
        }
        let mut out = Vec::new();
        for path in self.mounted_in.get(class).into_iter().flatten() {
            let Some(Some(file)) = self.read.get(path) else { continue };
            for m in file.prefixes.iter().filter(|p| p.target.as_deref() == Some(class)) {
                let parts = around(&file.prefixes, m.start)
                    .into_iter()
                    .map(|p| p.path.as_str())
                    .chain([m.path.as_str()]);
                let joined = join_route(parts);
                if !out.contains(&joined) {
                    out.push(joined);
                }
            }
        }
        self.mounts.insert(class.to_string(), out.clone());
        out
    }

    /// The files with an `Asking`.
    fn asking(&mut self) -> Vec<String> {
        if self.asking.is_none() {
            let mut some = self.reading("@client.");
            self.prefetch(some.clone());
            some.retain(|p| self.get(p).is_some_and(|f| !f.askings.is_empty()));
            self.asking = Some(some);
        }
        self.asking.clone().unwrap_or_default()
    }

    /// The files read by a framework query that says `marked`.
    fn reading(&self, marked: &str) -> Vec<String> {
        let reads = |lang: &str, path: &str| {
            self.frameworks
                .applied
                .iter()
                .any(|a| a.framework.queries.get(lang).is_some_and(|q| q.contains(marked)) && a.covers(path))
        };
        let files = self.index.files.iter().filter(|(p, e)| reads(e.lang.name(), p) && self.is_code(p));
        files.map(|(p, _)| p.clone()).collect()
    }

    /// The declarations that ask for the door `m` of `file` by its path: the walk's way from one app
    /// to another. Both write the path, so this is no guess from a name.
    /// Each is noted in `asked`, as asking for the route that leads to `next`.
    fn askers(
        &mut self,
        file: &str,
        m: &DoorMatch,
        next: Option<&(String, usize)>,
        asked: &mut Asked,
    ) -> Vec<(Node, Hop)> {
        let prefixes = self.get(file).map(|f| f.prefixes.as_slice()).unwrap_or_default();
        let Some(answers) = Answers::of(m, prefixes) else { return Vec::new() };
        let (line, name) = if m.name.is_empty() { (m.start, None) } else { (m.name_line, Some(&*m.name)) };
        let label = page_in(file, label_of(m, prefixes, line, name));
        let route = Route { label, path: file.to_string(), line, through: 0 };
        let next = next.and_then(|(path, ix)| {
            let at = symbols::qualified(self.get(path)?.symbols, *ix);
            Some((path.clone(), at))
        });
        let found: Vec<(Node, Hop)> =
            self.asking_for(|a| answers.to(a)).into_iter().map(|(_, node, hop)| (node, hop)).collect();
        for (_, hop) in &found {
            let key = (hop.path.clone(), hop.line, hop.at.clone(), next.clone());
            asked.entry(key).or_insert_with(|| route.clone());
        }
        found
    }

    /// The declarations with a call that `wanted` says yes to, each with that call.
    fn asking_for(&mut self, wanted: impl Fn(&Asking) -> bool) -> Vec<(Asking, Node, Hop)> {
        let mut out = Vec::new();
        for path in self.asking() {
            if self.only_for_tests(&path) {
                continue;
            }
            let Some(file) = self.get(&path) else { continue };
            for a in file.askings.iter().filter(|a| wanted(a)) {
                let Some(ix) = enclosing_callable(file.symbols, a.line) else { continue };
                let at = symbols::qualified(file.symbols, ix);
                let hop = Hop { at, path: path.clone(), line: a.line, evidence: Evidence::Typed };
                out.push((a.clone(), Node { path: path.clone(), ix }, hop));
            }
        }
        out
    }

    /// Give what a call of `name` on `line` of `path` is made on the type that declarations say it
    /// has: a local a pattern took out of something, or one that holds what a call returns, or that
    /// call itself (`shop.plan()?.told()`).
    fn settle(&mut self, path: &str, line: u32, name: &str) {
        let index = self.index;
        let Some(file) = self.get(path) else { return };
        let (mut locals, mut calls, mut fields) = (BTreeMap::new(), Vec::new(), Vec::new());
        for r in file.facts.at(line, name) {
            let place = (r.line, r.column);
            match (&r.receiver, &r.on) {
                (Some(Receiver::Name(on)), _) => {
                    let local = file.facts.local(on, place);
                    if local.is_some_and(|l| l.ty.is_none() && l.looked_up()) {
                        locals.insert(place, on.clone());
                    }
                }
                (Some(Receiver::Result(_) | Receiver::Made(_)), Some(call)) => {
                    calls.push((place, call.clone()));
                }
                (Some(on @ (Receiver::Field { .. } | Receiver::OwnField(_))), _) => {
                    fields.push((place, on.clone()));
                }
                _ => {}
            }
        }
        for (place, on) in locals {
            let known = self.local_type(path, place, &on, 0);
            let Some(Some(file)) = self.read.get_mut(path) else { continue };
            let own = file.conventions.self_words.contains(&on);
            // `|this, cx|` where nothing says what it is given: the object the code runs on, most often.
            let same_type = |k: &Known| {
                let class = class_at(file, line).filter(|c| c.name == k.name);
                class.is_some_and(|c| k.home.is_none() || k.home == home_of_class(index, path, &c.name))
            };
            if own && known.as_ref().is_none_or(same_type) {
                let same = |r: &&mut super::facts::Ref| (r.line, r.column) == place && r.name == name;
                file.facts.refs.iter_mut().filter(same).for_each(|r| r.receiver = Some(Receiver::Own));
                continue;
            }
            let Some(known) = known else { continue };
            let Some(at) = file.facts.local(&on, place).map(|l| (l.line, l.column)) else { continue };
            if let Some(l) = file.facts.locals.iter_mut().find(|l| l.name == on && (l.line, l.column) == at) {
                (l.ty, l.home) = (Some(known.name), known.home);
            }
        }
        let made: Vec<(Place, Option<Known>)> =
            fields.into_iter().map(|(place, on)| (place, self.receiver_known(path, place, &on, 0))).collect();
        let called = calls.into_iter().map(|(place, call)| (place, self.call_type(path, place, &call, 0)));
        let made: Vec<_> = called.collect::<Vec<_>>().into_iter().chain(made).collect();
        for (place, known) in made {
            let Some(known) = known else { continue };
            let Some(Some(file)) = self.read.get_mut(path) else { continue };
            // A call is a member read too.
            for r in file.facts.refs.iter_mut().filter(|r| (r.line, r.column) == place && r.name == name) {
                (r.receiver, r.home) = (Some(Receiver::Made(known.name.clone())), known.home.clone());
            }
        }
    }

    /// The type of the local `name` means at `place`: written on it, or as the declaration says of
    /// what it was taken out of, or of the call whose result it is. Either may lead to another such
    /// local, a few times over.
    // recursion: a local, what it is made on and that one's own local, 5 of them deep (`depth`); cycle:
    // Files::local_type, Files::receiver_known, Files::call_type, Files::given_type, Files::declares; deep
    // test: a_chain_of_locals_is_followed_only_so_far
    fn local_type(&mut self, path: &str, place: Place, name: &str, depth: usize) -> Option<Known> {
        let index = self.index;
        let file = self.get(path)?;
        let local = file.facts.local(name, place)?;
        if let Some(ty) = &local.ty {
            return Some(match &local.home {
                Some(home) => Known { name: ty.clone(), home: Some(home.clone()) },
                None => Known::written(index, path, local.module.as_deref(), ty),
            });
        }
        // What it starts as sees no more than what is before it.
        let at = (local.line, local.column);
        if let Some(call) = local.call.clone() {
            return self.call_type(path, at, &call, depth + 1);
        }
        if let Some(other) = local.other().cloned() {
            return self.receiver_known(path, at, &other, depth + 1);
        }
        if let Some(given) = local.given.clone() {
            return self.given_type(path, &given, depth + 1);
        }
        if !local.branches.is_empty() {
            let mut found: Option<Known> = None;
            for b in local.branches.clone() {
                let made = b.call.and_then(|call| self.call_type(path, b.place, &call, depth + 2));
                let known = made.or_else(|| self.receiver_known(path, b.place, &b.value, depth + 2))?;
                if found.as_ref().is_some_and(|f| *f != known) {
                    return None;
                }
                found = Some(known);
            }
            return found;
        }
        let Part { of, from, slot } = local.part.clone()?;
        let slot = slot?;
        let from = match from {
            None => None,
            Some(from) => Some(self.receiver_known(path, at, &from, depth + 1)?),
        };
        let class = self.get(path).and_then(|f| Some(class_at(f, at.0)?.name.clone())).unwrap_or_default();
        self.held_type(path, &class, of.as_deref(), from, &slot)
    }

    /// The type of what `receiver` is at `place` of `path`.
    fn receiver_known(
        &mut self,
        path: &str,
        place: Place,
        receiver: &Receiver,
        depth: usize,
    ) -> Option<Known> {
        let index = self.index;
        let file = self.get(path)?;
        let line = place.0;
        let class = class_at(file, line);
        let bare = |name: String| Some(Known { name, home: None });
        match receiver {
            Receiver::Own => bare(class?.name.clone()),
            Receiver::Made(ty) => Some(Known::written(index, path, None, ty)),
            Receiver::OwnField(f) => {
                let class = class?;
                if let Some(known) = field_known(index, path, file, class, f) {
                    return Some(known);
                }
                // An `impl` in another file than its `struct`.
                let own = Known::written(index, path, None, &class.name);
                self.held_type(path, "", None, Some(own), &Slot::Named(f.clone()))
            }
            Receiver::Field { on, names } => {
                let (first, rest) = match on {
                    Some(on) => (Receiver::Name(on.clone()), names.as_slice()),
                    None => (Receiver::OwnField(names.first()?.clone()), names.get(1..)?),
                };
                let mut known = self.receiver_known(path, place, &first, depth + 1)?;
                for name in rest {
                    known = Some(known).filter(|k| !k.outside())?;
                    known = self.held_type(path, "", None, Some(known), &Slot::Named(name.clone()))?;
                }
                Some(known)
            }
            // A variant is of its type: `Strategy::Squash`.
            Receiver::Name(n) | Receiver::Path(n) if n.contains("::") => {
                let (ty, variant) = n.rsplit_once("::")?;
                let (module, ty) = by_module(ty);
                let known = Known::written(index, path, module, ty).or_by_name(index, path, module);
                let home = index.files.get(known.home.as_ref()?)?;
                let is = |s: &Symbol| {
                    s.kind == Kind::Variant
                        && s.name == variant
                        && s.parent.is_some_and(|p| home.symbols[p].name == known.name)
                };
                home.symbols.iter().any(is).then_some(known)
            }
            Receiver::Name(n) => {
                let local = file.facts.local(n, place).filter(|l| l.looked_up());
                let (looked_up, guessed) = (local.is_some(), local.is_some_and(Local::guessed));
                if looked_up {
                    let known = if depth < 5 { self.local_type(path, place, n, depth) } else { None };
                    if known.is_some() || !guessed {
                        return known;
                    }
                }
                let file = self.get(path)?;
                let class = class_at(file, line);
                if guessed && file.conventions.self_words.contains(n) {
                    return bare(class?.name.clone());
                }
                let start = enclosing_callable(file.symbols, line)
                    .map_or(line, |c| file.symbols[outer_function(file.symbols, c)].start);
                name_known(index, path, file, start, class, place, n)
            }
            _ => None,
        }
    }

    /// The type of what `call`, made at `place` of `site`, returns, as the declarations it can mean
    /// say: one of a type by the type it is made on, a free function by what the file declares or
    /// imports. `None` where nothing says which, or two say differently.
    fn call_type(&mut self, site: &str, place: Place, call: &Called, depth: usize) -> Option<Known> {
        let index = self.index;
        let (on, declared) = self.declares(site, place, call, depth)?;
        let mut found: Option<Known> = None;
        for (path, line) in declared {
            let given =
                self.get(&path)?.facts.gives.iter().find(|g| g.line == line && g.function == call.name)?;
            // `app().context()` is what a method of that name returns, unless there is a value to leave in.
            if call.kept && given.inside.is_none() {
                return None;
            }
            let ty = if call.opened { given.inside.clone()? } else { given.ty.clone()? };
            let known = Known::on(index, &path, &ty, on.as_ref())?;
            if found.as_ref().is_some_and(|f| *f != known) {
                return None;
            }
            found = Some(known);
        }
        found
    }

    /// The type a call hands to the function it is given (`given`): as the declaration of what is
    /// called writes it. A library's `Context<Main>`, `Entity<Main>` or `Option<Plan>` is declared
    /// nowhere here, and hands on the one thing it holds.
    fn given_type(&mut self, site: &str, given: &Given, depth: usize) -> Option<Known> {
        let index = self.index;
        let file = self.get(site)?;
        if file.conventions.hands_on.contains(&given.call.name)
            && let Some(Receiver::Name(on)) = &given.call.on
            && let Some(local) = file.facts.local(on, given.place)
            && let (Some(ty), Some(of), 0) = (&local.ty, &local.of, given.slot)
            && let known = Known::written(index, site, local.module.as_deref(), ty)
            && (known.outside() || known.home.is_none() && types_of(index, ty).is_empty())
        {
            let class = class_at(file, given.place.0);
            let (module, name) = by_module(of);
            let name = if name == "Self" { &class?.name } else { name };
            return Some(Known::written(index, site, module, name).or_by_name(index, site, module));
        }
        let (on, declared) = self.declares(site, given.place, &given.call, depth)?;
        let by_path = on.is_some() && matches!(given.call.on, Some(Receiver::Path(_)));
        let mut found: Option<Known> = None;
        for (path, line) in declared {
            let takes = self.get(&path)?.facts.takes.iter().find(|t| {
                (t.line, t.at, t.slot) == (line, given.at, given.slot) && t.function == given.call.name
            })?;
            // `Lists::of(&lists, …)`: the object is an argument there.
            if takes.method && by_path {
                return None;
            }
            let known = Known::on(index, &path, takes.ty.as_ref()?, on.as_ref())?;
            if found.as_ref().is_some_and(|f| *f != known) {
                return None;
            }
            found = Some(known);
        }
        found
    }

    /// The functions `call`, made at `place` of `site`, can mean: each by its file and line, and the
    /// type it is made on. `None` where nothing says which.
    #[allow(clippy::type_complexity)]
    fn declares(
        &mut self,
        site: &str,
        place: Place,
        call: &Called,
        depth: usize,
    ) -> Option<(Option<Known>, Vec<(String, u32)>)> {
        let index = self.index;
        let file = self.get(site)?;
        let implicit = matches!(file.conventions.family.as_str(), "jvm" | "native");
        let class = class_at(file, place.0).map(|c| c.name.clone());
        let named = |module: Option<&str>, name: &str| {
            Known::written(index, site, module, name).or_by_name(index, site, None)
        };
        let on_type = match &call.on {
            None if file.facts.local(&call.name, place).is_some() => return None,
            None => class.clone().filter(|c| implicit && !declared_in(index, c, &call.name).is_empty()),
            Some(Receiver::Path(p) | Receiver::Name(p)) if p == "Self" => class.clone(),
            Some(_) => None,
        };
        let on_type = on_type.map(|name| named(None, &name)).or_else(|| {
            let (Receiver::Path(p) | Receiver::Name(p)) = call.on.as_ref()? else { return None };
            let (module, last) = by_module(p);
            let known = named(module, last);
            let is_local = file.facts.local(last, place).is_some();
            (!is_local && !types_of(index, &known.name).is_empty()).then_some(known)
        });
        let on = match (&call.on, on_type) {
            (_, Some(known)) => Some(known),
            (None, None) => None,
            (Some(Receiver::Path(_)), None) => None,
            (Some(on), None) => {
                let known = self.receiver_known(site, place, on, depth + 1);
                // A module by its name (`shop.planned()`), never a value nothing types.
                let module =
                    matches!(on, Receiver::Name(n) if self.get(site)?.facts.local(n, place).is_none());
                if known.is_none() && !module {
                    return None;
                }
                known
            }
        };
        let mut declared: Vec<(String, u32)> = match &on {
            Some(ty) if ty.outside() => return None,
            Some(ty) => {
                let types = types_of(index, &ty.name);
                let home = ty.home.clone().or_else(|| named_by(index, &types, site, &ty.name));
                let its = |path: &str| {
                    types.len() < 2 || home.is_some() && home_of_class(index, path, &ty.name) == home
                };
                let all = declared_in(index, &ty.name, &call.name).into_iter().filter(|(path, _)| its(path));
                all.map(|(path, ix)| (path.clone(), index.files[&path].symbols[ix].line)).collect()
            }
            None => {
                let module = match &call.on {
                    Some(Receiver::Path(m) | Receiver::Name(m)) => Some(m.as_str()),
                    _ => None,
                };
                super::impact::declarations(index, &call.name)
                    .into_iter()
                    .filter(|(path, d, _)| {
                        d.parent.is_none()
                            && matches!(d.kind, Kind::Function | Kind::Constant)
                            && means(index, site, path, &call.name, module, implicit)
                    })
                    .map(|(path, d, _)| (path.to_string(), d.line))
                    .collect()
            }
        };
        declared.dedup();
        Some((on, declared))
    }

    /// The type of what `slot` of a type or variant holds, as its declaration says: of the variant
    /// `of` of the type `from`, of `from` itself, or of what `of` names from `site`, code of `class`.
    /// `None` where more than one declaration could be meant.
    fn held_type(
        &mut self,
        site: &str,
        class: &str,
        of: Option<&str>,
        from: Option<Known>,
        slot: &Slot,
    ) -> Option<Known> {
        let index = self.index;
        let mut path: Vec<&str> =
            of.unwrap_or_default().split([':', '.']).map(str::trim).filter(|s| !s.is_empty()).collect();
        if let Some(first) = path.first_mut().filter(|s| **s == "Self") {
            *first = class;
        }
        let mut home = from.as_ref().and_then(|k| k.home.clone());
        // What the file calls the type itself, or the one the variant is of.
        let mut real = None;
        for n in [path.len(), path.len().saturating_sub(1)].into_iter().filter(|n| from.is_none() && *n > 0) {
            let known = Known::written(
                index,
                site,
                (n > 1).then(|| path[..n - 1].join("::")).as_deref(),
                path[n - 1],
            );
            if known.home.is_some() && !known.outside() {
                real = Some((n - 1, known));
                break;
            }
        }
        if let Some((at, known)) = &real {
            path[*at] = &known.name;
            home = known.home.clone();
        }
        if let Some(ty) = &from {
            path = [Some(ty.name.as_str()), path.last().copied()].into_iter().flatten().collect();
        }
        if home.as_deref() == Some(OUTSIDE) {
            return None;
        }
        let holder = *path.last()?;
        let within = path.len().checked_sub(2).map(|i| path[i]);
        // A variant of a type named beside it, else a type of the name, else a variant that is.
        let variant_of = within.filter(|ty| !types_of(index, ty).is_empty());
        let mut declared = types_of(index, variant_of.unwrap_or(holder));
        if declared.is_empty() {
            // One written alone (`Err(e)`) is a variant only where the file brings it in.
            let imports = index.files.get(site).map(|e| e.imports.as_slice()).unwrap_or_default();
            let brought = |ty: &str| {
                let all = format!("{ty}::");
                let brings = |l: &str| {
                    l.split(&all).skip(1).any(|r| r.starts_with('*') || find_word(r, holder).is_some())
                };
                imports.iter().any(|l| brings(l))
            };
            declared = super::impact::declarations(index, holder)
                .into_iter()
                .filter(|(path, d, _)| {
                    let ty = d.parent.map(|p| index.files[*path].symbols[p].name.as_str());
                    d.kind == Kind::Variant && (within.is_some() || ty.is_some_and(brought))
                })
                .map(|(path, ..)| path.to_string())
                .collect();
            declared.dedup();
        }
        let module = within.filter(|_| variant_of.is_none());
        let at = home.or_else(|| meant_by(index, &declared, site, module))?;
        let file = self.get(&at)?;
        let inside = |line: u32, ty: &str| {
            let mut ix = symbols::at_line(file.symbols, line);
            while let Some(i) = ix {
                if file.symbols[i].name == ty && file.symbols[i].kind.is_type() {
                    return true;
                }
                ix = file.symbols[i].parent;
            }
            false
        };
        let holds: Vec<_> = file
            .facts
            .held
            .iter()
            .filter(|h| h.holder == holder && variant_of.is_none_or(|ty| inside(h.line, ty)))
            .collect();
        // Two enums of one file each with a `Fold`, and nothing says which.
        if holds.iter().any(|h| h.line != holds[0].line) {
            return None;
        }
        let ty = &holds
            .iter()
            .find(|h| match slot {
                Slot::Place(n) => h.place == *n,
                Slot::Named(name) => h.name.as_ref() == Some(name),
            })?
            .ty;
        let (module, name) = by_module(ty);
        if name.is_empty() {
            return None;
        }
        Some(Known::written(index, &at, module, name).or_by_name(index, &at, module))
    }

    fn read_file(&mut self, path: &str) -> Option<File<'a>> {
        if let Some(file) = self.ready.remove(path) {
            return file;
        }
        let lang = self.index.files.get(path)?.lang;
        self.compiled(lang);
        read_one(self.index, self.root, self.frameworks, &self.queries, path)
    }

    /// Compile `lang`'s framework queries, once.
    fn compiled(&mut self, lang: Lang) {
        if !self.queries.contains_key(lang.name()) {
            let compiled = self.compile(lang);
            self.queries.insert(lang.name().to_string(), compiled);
        }
    }

    /// Read `paths` side by side, ahead of the walk asking for them one at a time: parsing a
    /// caller for its doors is most of a walk, and one file's parse waits on no other's.
    fn prefetch(&mut self, mut paths: Vec<String>) {
        paths.sort();
        paths.dedup();
        paths.retain(|p| !self.read.contains_key(p) && !self.ready.contains_key(p) && self.is_code(p));
        if paths.len() < PREFETCH_FROM {
            return;
        }
        for p in &paths {
            if let Some(e) = self.index.files.get(p) {
                self.compiled(e.lang);
            }
        }
        let (index, root, frameworks, queries) = (self.index, self.root, self.frameworks, &self.queries);
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, PREFETCH_THREADS);
        let chunk = paths.len().div_ceil(threads);
        let cost = crate::trace::current();
        let read: Vec<(String, Option<File<'a>>)> = std::thread::scope(|scope| {
            let running: Vec<_> = paths
                .chunks(chunk)
                .map(|some| {
                    let cost = cost.clone();
                    crate::work::spawn_scoped(scope, "entrypoints", move || {
                        let _billed = cost.map(crate::trace::attach);
                        some.iter()
                            .map(|p| (p.clone(), read_one(index, root, frameworks, queries, p)))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            running.into_iter().flat_map(|r| r.join().unwrap_or_default()).collect()
        });
        self.ready.extend(read);
    }

    /// The applied packs' queries for `lang`, compiled against its grammar. One that does not
    /// compile — written for another version of the grammar — is skipped; `reach_setup` says it.
    fn compile(&mut self, lang: Lang) -> Vec<(String, Query)> {
        let Some(language) = lang.language() else { return Vec::new() };
        let mut out = Vec::new();
        for (pack, text) in self.frameworks.queries_for(lang.name()) {
            if let Ok(q) = Query::new(&language, text) {
                out.push((pack.to_string(), q));
            }
        }
        out
    }
}

/// Files read ahead below this many are read as the walk asks: a thread costs more than a few.
const PREFETCH_FROM: usize = 8;
/// Threads a prefetch reads on, at most.
const PREFETCH_THREADS: usize = 8;

/// One file as the walk reads it: its lines, its declarations, and the doors and prefixes the
/// framework queries for its language (`queries`, compiled already) find in it.
fn read_one<'a>(
    index: &'a Index,
    root: &Path,
    frameworks: &Frameworks,
    queries: &BTreeMap<String, Vec<(String, Query)>>,
    path: &str,
) -> Option<File<'a>> {
    let entry = index.files.get(path)?;
    let text = plain::source(&root.join(path))?;
    let lang = entry.lang;
    // Only the packs that cover this path are asked, and a file none covers is not parsed
    // for doors at all: in a monorepo most files the walk reads are another package's.
    let asked: Vec<&(String, Query)> = queries
        .get(lang.name())
        .into_iter()
        .flatten()
        .filter(|(framework, _)| frameworks.covers(framework, path))
        .collect();
    let facts_query = lang.pack().facts_query();
    let conventions = lang.pack().manifest.conventions.clone();
    // One parse, for the doors and the facts both.
    let tree =
        if asked.is_empty() && facts_query.is_none() { None } else { super::facts::parse(lang, &text) };
    let facts = super::facts::of(lang, &text, tree.as_ref());
    let (mut doors, prefixes) = match &tree {
        Some(tree) => doors_in(tree, &text, &asked),
        None => (Vec::new(), Vec::new()),
    };
    templated(&mut doors, frameworks, path);
    let mut askings = tree.as_ref().map(|t| askings_in(t, &text, &asked)).unwrap_or_default();
    doors.retain(|d| !facts.in_tests(d.start));
    askings.retain(|a| !facts.in_tests(a.line));
    let lines = Lines::of(text);
    Some(File { lines, symbols: &entry.symbols, doors, prefixes, askings, conventions, facts })
}

/// A changed file that no walk starts in, and what it counts as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotFollowed {
    pub path: String,
    /// `tests`, `generated code` or `stories`.
    pub counts_as: String,
}

/// The changed files that count as tests or generated code, where no changed file is code.
fn not_followed(files: &mut Files, diff: &Diff) -> Vec<NotFollowed> {
    use crate::review::kinds::Kind as Is;
    let mut out = Vec::new();
    for f in &diff.files {
        let counts_as = match files.kinds.kind_of(&f.path) {
            Is::Tests => "tests",
            Is::Generated => "generated code",
            Is::Code if !files.is_code(&f.path) => "stories",
            Is::Code if files.only_for_tests(&f.path) => "tests",
            Is::Code => return Vec::new(),
            _ => continue,
        };
        out.push(NotFollowed { path: f.path.clone(), counts_as: counts_as.into() });
    }
    out
}

/// Walk up from every changed method to the front doors that reach it, on a thread of its own
/// with `WALK_STACK`: the caller's may be small (a macOS background queue's is 512 KB), and a
/// grammar's parse of deeply nested code can take much of one.
pub fn entrypoints(
    index: &Index,
    git: &crate::git::Git,
    rev: Option<&str>,
    diff: &Diff,
    touched: &[Touched],
    frameworks: &Frameworks,
) -> Entrypoints {
    entrypoints_within(index, git, rev, diff, touched, frameworks, MAX_NODES)
}

/// `entrypoints`, taking in no more declarations once it holds `most`: how a test reaches the
/// limit with a few.
#[doc(hidden)]
pub fn entrypoints_within(
    index: &Index,
    git: &crate::git::Git,
    rev: Option<&str>,
    diff: &Diff,
    touched: &[Touched],
    frameworks: &Frameworks,
    most: usize,
) -> Entrypoints {
    let cost = crate::trace::current();
    let budget = super::pack::budget();
    crate::work::on_stack(WALK_STACK, "reach", move || {
        let _billed = cost.map(crate::trace::attach);
        super::pack::with_budget(budget, || walk(index, git, rev, diff, touched, frameworks, most))
    })
}

/// The stack a walk runs on. Reserved, not used: pages are taken as the stack grows.
const WALK_STACK: usize = 64 * 1024 * 1024;

fn walk(
    index: &Index,
    git: &crate::git::Git,
    rev: Option<&str>,
    diff: &Diff,
    touched: &[Touched],
    frameworks: &Frameworks,
    most: usize,
) -> Entrypoints {
    let root = git.root();
    let mut files = Files::over(root, index, frameworks);
    // A chain through test code is no way in, so what the change does there starts none.
    let touched: Vec<Touched> = touched.iter().filter(|t| !files.is_test(t)).cloned().collect();
    let touched = touched.as_slice();
    let owners = owners_of_fields(&mut files, touched);
    let touched = &[touched, owners.as_slice()].concat()[..];
    let migrations = diff
        .files
        .iter()
        .filter(|f| frameworks.is_migration(&f.path))
        .map(|f| Migration { path: f.path.clone(), statements: statements(f) })
        .collect();

    // Where each declaration was first reached from, so a chain can be read back.
    let mut came_from: CameFrom = BTreeMap::new();
    let mut queue = Levels::default();
    // Declarations walked only for a type they carry, with each type and whether it was lifted
    // already: reached again by a way where their code runs, they are walked again without that
    // limit, and reached carrying another, on a level no deeper, for that one too.
    let mut only_carried: BTreeMap<(String, usize), BTreeSet<(String, bool)>> = BTreeMap::new();
    for t in touched {
        if !(matches!(t.kind, Kind::Method | Kind::Function | Kind::Constant | Kind::Field)
            || t.kind.is_type())
            || !files.is_walked(&t.path)
        {
            continue;
        }
        let Some(file) = files.get(&t.path) else { continue };
        // Of overloads (`baseQuery()` and `baseQuery(boolean)`), the one the change is in.
        let Some(ix) = (0..file.symbols.len())
            .filter(|&ix| symbols::qualified(file.symbols, ix) == t.qualified)
            .min_by_key(|&ix| file.symbols[ix].line.abs_diff(t.line))
        else {
            continue;
        };
        let key = (t.path.clone(), ix);
        // A type changed only inside methods walked on their own (`recalculateLoan` added to a
        // builder) runs no new code where it is named: it is followed for what it carries.
        let carried = (t.kind.is_type() && in_its_methods(t, touched)).then(|| t.name.clone());
        if let Some(ty) = &carried {
            only_carried.entry(key.clone()).or_default().insert((ty.clone(), false));
        }
        if came_from.insert(key, None).is_none() {
            queue.push_back(Step {
                node: Node { path: t.path.clone(), ix },
                depth: 0,
                carried,
                lifted: false,
            });
        }
        // A method's change is also in what it stores: `this.stripe = new Stripe({ apiVersion })`
        // reaches whatever reads `stripe`, wherever the instance is made (injected, often).
        let file = files.get(&t.path).expect("read above");
        let changed: Vec<(u32, &str)> = diff
            .files
            .iter()
            .filter(|f| f.path == t.path)
            .flat_map(|f| &f.hunks)
            .filter(|h| t.hunks.contains(&h.id))
            .flat_map(|h| &h.lines)
            .filter(|l| l.kind == crate::review::LineKind::Added)
            .filter_map(|l| Some((l.new_no?, l.text.as_str())))
            .collect();
        for field in written_by(file, ix, &changed) {
            let key = (t.path.clone(), field);
            if came_from.insert(key, None).is_none() {
                queue.push_back(Step {
                    node: Node { path: t.path.clone(), ix: field },
                    depth: 0,
                    carried: None,
                    lifted: false,
                });
            }
        }
    }

    let mut doors: Vec<Door> = Vec::new();
    for file in &diff.files {
        if !files.is_walked(&file.path) {
            continue;
        }
        doors.extend(changed_registrations(&mut files, git, rev, file));
    }
    // Who still asks for a door the change takes away: broken, though nothing they call is edited.
    // They are where the walk starts, and what they ask for is what their chains end at.
    let sides = Sides::of(&mut files, git, rev, diff);
    let mut left: BTreeMap<(String, String), Hop> = BTreeMap::new();
    for (gone, node, hop) in left_behind(&mut files, &sides, diff, &doors) {
        left.entry((node.path.clone(), hop.at.clone())).or_insert(gone);
        if came_from.insert((node.path.clone(), node.ix), None).is_none() {
            queue.push_back(Step { node, depth: 0, carried: None, lifted: false });
        }
    }
    // Who asks for a route the change edits where it is registered: no call leads on from there.
    let mut asked_for: BTreeSet<(String, u32)> = BTreeSet::new();
    let mut routes = Asked::new();
    for d in doors.iter().filter(|d| d.state != State::Removed) {
        let Some(file) = files.get(&d.path) else { continue };
        let here = |m: &&DoorMatch| m.name.is_empty() && m.start == d.line && m.kind == d.kind;
        let Some(m) = file.doors.iter().find(here).cloned() else { continue };
        let within = enclosing_callable(file.symbols, m.start).map(|ix| (d.path.clone(), ix));
        let within = within.filter(|w| came_from.contains_key(w));
        asked_for.insert((d.path.clone(), m.start));
        for (node, hop) in files.askers(&d.path, &m, within.as_ref(), &mut routes) {
            let key = (node.path.clone(), node.ix);
            if let std::collections::btree_map::Entry::Vacant(new) = came_from.entry(key) {
                new.insert(within.clone().map(|w| (w, hop)));
                queue.push_back(Step { node, depth: 1, carried: None, lifted: false });
            }
        }
    }
    let mut truncated = false;
    let mut limits: BTreeSet<String> = BTreeSet::new();
    // The fewest calls each declaration is reached by; a step left behind by a longer way is
    // passed over.
    let mut depth_of: BTreeMap<(String, usize), usize> = BTreeMap::new();
    // The types a call through was not followed for, each with how many implement it.
    let mut plug_ins: BTreeMap<String, usize> = BTreeMap::new();
    while let Some(Step { node, depth, carried, lifted }) = queue.pop_front() {
        if depth_of.get(&(node.path.clone(), node.ix)).is_some_and(|d| depth > *d) {
            continue;
        }
        let mut asked: Vec<(Node, Hop)> = Vec::new();
        if let Some(found) = door_of(&mut files, &node) {
            if carried.is_none() {
                let here = (node.path.clone(), node.ix);
                asked.extend(files.askers(&node.path, &found, Some(&here), &mut routes));
            }
            let mut d = door(&mut files, &node, found, &came_from);
            d.contract = contract(&mut files, index, &node, touched);
            // Intended: the change edits this handler, or what its signature carries. A file
            // holds many handlers, and the change editing one of them says nothing of the rest.
            d.intended =
                touched.iter().any(|t| t.path == d.path && t.qualified == d.at) || !d.contract.is_empty();
            add(&mut doors, d);
            // A door is one way in, not the only one: code that other doors also call (a
            // notification provider's `send`, entered by a lookup by string and by the push route)
            // is walked on to them.
        }
        if depth >= MAX_HOPS {
            truncated = true;
            limits.insert(format!("some paths reached the {MAX_HOPS}-call limit"));
            continue;
        }
        let mut annotated = BTreeMap::new();
        let walked = files.get(&node.path).map(|f| f.symbols[node.ix].clone());
        // From a local to where its function uses it is no call: it costs no hop. Nor is the step
        // from a view's `body` to the view: one SwiftUI screen is many views deep.
        let local = files.get(&node.path).is_some_and(|f| {
            scope_of(f.symbols, node.ix).is_some() || is_computed_member(&f.symbols[node.ix])
        });
        let next_depth = if local { depth } else { depth + 1 };
        let (mut next_nodes, registered) =
            callers(&mut files, index, root, &node, &mut annotated, &mut plug_ins);
        // A member carrying the changed type lifts it into the type it sits in, whether or not the
        // member is code of its own (a one-line field is not).
        if carried.is_some()
            && !lifted
            && let Some(w) = &walked
            && matches!(w.kind, Kind::Field | Kind::Constant)
            && let Some(p) = w.parent
            && files.get(&node.path).is_some_and(|f| f.symbols[p].kind.has_bases())
            && !next_nodes.iter().any(|(n, _)| n.path == node.path && n.ix == p)
        {
            let at = files.get(&node.path).map(|f| f.symbols[p].name.clone()).unwrap_or_default();
            let hop = Hop { at, path: node.path.clone(), line: w.line, evidence: Evidence::Typed };
            next_nodes.push((Node { path: node.path.clone(), ix: p }, hop));
        }
        // From a type written only as a type, the walk goes on through callers whose own header
        // carries it on (`getOrder(): OrderResponse`); a caller that merely calls the declaration
        // that names it (every endpoint reading `config.get(key: keyof Environment)`) is not
        // reached by a new key. One that constructs or calls the type runs its code: walked on.
        let carries = |files: &mut Files, next: &Node, ty: &str| {
            files.get(&next.path).is_some_and(|f| signature_words(f, &f.symbols[next.ix]).contains(ty))
        };
        // A call that only matches by name is not followed. Over the labelled corpus such links
        // reached one commit's right doors by luck and every wrong door besides (evals/reach,
        // 2026-11-28: precision 85% → 100%, recall 88% → 80%); a door Reach lists is one it can
        // show the way to.
        for (path, m, hop) in registered {
            if hop.evidence == Evidence::Name || carried.is_some() {
                continue;
            }
            if asked_for.insert((path.clone(), m.start)) {
                let here = (node.path.clone(), node.ix);
                asked.extend(files.askers(&path, &m, Some(&here), &mut routes));
            }
            if doors.iter().any(|d| d.path == path && d.line == m.start) {
                continue;
            }
            let mut chain =
                vec![Hop { at: String::new(), path: path.clone(), line: hop.line, evidence: hop.evidence }];
            chain.extend(read_back(&mut files, &came_from, (node.path.clone(), node.ix)));
            let d = registered_door(&mut files, &path, &m, chain);
            add(&mut doors, d);
        }
        for (next, hop) in next_nodes.into_iter().chain(asked) {
            if hop.evidence == Evidence::Name || files.step_in_tests(&next, &hop) {
                continue;
            }
            let key = (next.path.clone(), next.ix);
            // A member that carries a type makes the type it sits in one that carries a changed
            // shape: `RoleDTO.predicates: PredicateDTO[]` makes `RoleDTO` the type to carry on,
            // which the resolvers returning it name.
            let into_owner = carried.is_some()
                && !lifted
                && next.path == node.path
                && walked.as_ref().is_some_and(|w| {
                    matches!(w.kind, Kind::Field | Kind::Constant) && w.parent == Some(next.ix)
                })
                && files.get(&next.path).is_some_and(|f| f.symbols[next.ix].kind.has_bases());
            if let Some(ty) = &carried
                && !into_owner
                && !carries(&mut files, &next, ty)
            {
                continue;
            }
            // Leaving a type through a place that only annotates it: what follows carries it.
            let next_carried = match (&carried, &walked) {
                (Some(_), _) if into_owner => files.get(&next.path).map(|f| f.symbols[next.ix].name.clone()),
                (Some(ty), _) => Some(ty.clone()),
                (None, Some(sym)) if sym.kind.is_type() && annotated.get(&key) == Some(&true) => {
                    Some(sym.name.clone())
                }
                _ => None,
            };
            let lifted = next_carried.is_some() && (lifted || into_owner);
            // A declaration reached again by fewer calls (a local's function costs none) takes
            // that way, and is walked again from there.
            if let Some(from) = came_from.get(&key) {
                let start = from.is_none();
                let shorter =
                    !start && next_carried.is_none() && depth_of.get(&key).is_some_and(|d| next_depth < *d);
                if next_carried.is_none() && only_carried.remove(&key).is_some() || shorter {
                    // A starting point keeps its own depth: the change is in it.
                    let depth = if start { 0 } else { next_depth };
                    if shorter {
                        came_from.insert(key.clone(), Some(((node.path.clone(), node.ix), hop)));
                    }
                    depth_of.insert(key, depth);
                    queue.push_back(Step { node: next, depth, carried: None, lifted });
                } else if let Some(ty) = &next_carried
                    && let Some(&depth) = depth_of.get(&key).filter(|d| next_depth <= **d)
                    && only_carried.get_mut(&key).is_some_and(|seen| seen.insert((ty.clone(), lifted)))
                {
                    queue.push_back(Step { node: next, depth, carried: next_carried, lifted });
                }
                continue;
            }
            if let Some(ty) = &next_carried {
                only_carried.entry(key.clone()).or_default().insert((ty.clone(), lifted));
            }
            // Holding `most`, it takes in no more: as levels are walked in a fixed order, which
            // ones it holds does not hang on the order the changes were met in.
            if came_from.len() >= most {
                truncated = true;
                limits.insert(format!("the {most} declarations it follows"));
                continue;
            }
            came_from.insert(key.clone(), Some(((node.path.clone(), node.ix), hop)));
            depth_of.insert(key, next_depth);
            queue.push_back(Step { node: next, depth: next_depth, carried: next_carried, lifted });
        }
    }
    if !plug_ins.is_empty() {
        let mut most: Vec<(&String, &usize)> = plug_ins.iter().collect();
        most.sort_by_key(|(name, n)| (std::cmp::Reverse(**n), *name));
        let named: Vec<String> = most.iter().take(3).map(|(name, n)| format!("`{name}` ({n})")).collect();
        let more = if most.len() > 3 { format!(" and {} more", most.len() - 3) } else { String::new() };
        limits.insert(format!(
            "a call through a type with more than {PLUGGED} implementations is not followed to one of them: {}{more}",
            named.join(", ")
        ));
    }
    let mut doors = one_per_door(doors);
    for d in &mut doors {
        if let Some(gone) = d.chain.last().and_then(|h| left.get(&(h.path.clone(), h.at.clone()))) {
            d.chain.push(gone.clone());
        }
        d.asks = asked_by(d, &routes);
    }
    edges(&mut files, &sides, diff, &mut doors);
    // The label is the pack's template, `query findWorkspace`: what a client selects is the
    // part after the operation word. Every door's field is looked for in one `git grep`: one
    // each was a quarter of a second a door, and a change to a resolver reaches a hundred.
    let field_of = |d: &Door| d.name().split_once(' ').map(|(_, f)| f.to_string()).unwrap_or_default();
    let asked: BTreeSet<String> = doors
        .iter()
        .filter(|d| !frameworks.clients_for(&d.kind).is_empty())
        .map(field_of)
        .filter(|f| !f.is_empty())
        .collect();
    let mut hits: BTreeMap<String, Vec<(String, u32, String)>> = BTreeMap::new();
    if let Ok(found) = {
        // Only where a rule reads documents, and none of what every rule skips.
        let rules: Vec<&super::framework::ClientRule> =
            doors.iter().flat_map(|d| frameworks.clients_for(&d.kind)).collect();
        let mut only: Vec<String> = rules.iter().flat_map(|r| r.documents.iter().cloned()).collect();
        only.sort();
        only.dedup();
        let skip: Vec<String> = rules
            .first()
            .map(|r| {
                r.exclude.iter().filter(|g| rules.iter().all(|o| o.exclude.contains(g))).cloned().collect()
            })
            .unwrap_or_default();
        git.grep_words_in(&asked.iter().map(String::as_str).collect::<Vec<_>>(), &only, &skip)
    } {
        for (path, line, text) in found {
            for f in asked.iter().filter(|f| find_word(&text, f).is_some()) {
                hits.entry(f.clone()).or_default().push((path.clone(), line, text.clone()));
            }
        }
    }
    for d in &mut doors {
        let field = field_of(d);
        for rule in frameworks.clients_for(&d.kind) {
            let found = hits.get(&field).map(Vec::as_slice).unwrap_or_default();
            d.clients.extend(clients(index, root, &field, found, rule));
        }
    }
    // Collateral first: it is the list a review is for. Then the weakest evidence last.
    // Nearest first within each, and what the change leaves asking for a door that is gone first of those.
    doors.sort_by(|a, b| {
        let key = |d: &Door| (d.intended, d.calls(), !d.left_behind());
        key(a).cmp(&key(b)).then_with(|| a.label.cmp(&b.label))
    });
    let unread = unread(root, frameworks, diff, &files, &doors);
    let not_followed = not_followed(&mut files, diff);
    Entrypoints {
        not_followed,
        visited: came_from.len(),
        doors,
        truncated,
        limits: limits.into_iter().collect(),
        migrations,
        frameworks: frameworks
            .applied
            .iter()
            .map(|a| (a.framework.manifest.name.clone(), a.because.clone()))
            .collect(),
        unread,
    }
}

/// The route `door`'s chain asks for, the nearest the change where it asks for two.
fn asked_by(door: &Door, routes: &Asked) -> Option<Route> {
    if let Some(gone) = door.chain.last().filter(|_| door.left_behind()) {
        let through = door.chain.len().saturating_sub(2);
        return Some(Route { label: gone.at.clone(), path: gone.path.clone(), line: gone.line, through });
    }
    (0..door.chain.len()).rev().find_map(|i| {
        let next = door.chain.get(i + 1).map(|n| (n.path.clone(), n.at.clone()));
        let h = &door.chain[i];
        let route = routes.get(&(h.path.clone(), h.line, h.at.clone(), next))?;
        Some(Route { through: i, ..route.clone() })
    })
}

/// The doors each side of the changed files declares by name, by the label `door` gives them, and
/// how the two pair up.
struct Sides {
    was: BTreeMap<String, Vec<(String, DoorMatch)>>,
    is: BTreeMap<String, Vec<(String, DoorMatch)>>,
    /// The file a door was carried from, by the file it arrived in and its key.
    moved_from: BTreeMap<(String, String), String>,
    /// Doors that left their file and arrived in no other, by file and key.
    gone: Vec<(String, String)>,
}

impl Sides {
    fn of(files: &mut Files, git: &crate::git::Git, rev: Option<&str>, diff: &Diff) -> Sides {
        let (mut was, mut is) = (BTreeMap::new(), BTreeMap::new());
        for f in &diff.files {
            let Some(lang) = Lang::of_path_in(files.root, &f.path) else { continue };
            if f.binary || !lang.declares() || !files.is_walked(&f.path) {
                continue;
            }
            let Some(sided) = sided(files, git, rev, f) else { continue };
            let old_path = f.old_path.as_deref().unwrap_or(&f.path);
            let (old, new) = (labelled(files, &sided.old, old_path), labelled(files, &sided.new, &f.path));
            if !old.is_empty() || !new.is_empty() {
                was.insert(f.path.clone(), old);
                is.insert(f.path.clone(), new);
            }
        }
        let mut sides = Sides { was, is, moved_from: BTreeMap::new(), gone: Vec::new() };
        sides.pair();
        sides
    }

    /// A door is known by its label, and by its name too where its file gives several doors one
    /// label (a pack that reads no path), so one renamed on the same route keeps its place.
    fn key(&self, path: &str, label: &str, name: &str) -> String {
        let shared = |side: &BTreeMap<String, Vec<(String, DoorMatch)>>| {
            side.get(path).is_some_and(|v| v.iter().filter(|(l, _)| l == label).nth(1).is_some())
        };
        if shared(&self.was) || shared(&self.is) { format!("{label}\u{0}{name}") } else { label.to_string() }
    }

    /// Where each door left a file and arrived in another, paired one to one: a door carried over.
    /// A label two files share, each keeping its own, is no move.
    fn pair(&mut self) {
        let keyed = |side: &BTreeMap<String, Vec<(String, DoorMatch)>>| -> BTreeMap<String, Vec<String>> {
            side.iter()
                .map(|(p, v)| (p.clone(), v.iter().map(|(l, d)| self.key(p, l, &d.name)).collect()))
                .collect()
        };
        let (was, is) = (keyed(&self.was), keyed(&self.is));
        let all: BTreeSet<&String> = was.values().chain(is.values()).flatten().collect();
        let paths: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
        for k in all {
            let (mut left, mut arrived) = (Vec::new(), Vec::new());
            for p in &paths {
                let n = |m: &BTreeMap<String, Vec<String>>| {
                    m.get(*p).map_or(0, |v| v.iter().filter(|x| *x == k).count())
                };
                let (o, n) = (n(&was), n(&is));
                left.extend((n..o).map(|_| p.to_string()));
                arrived.extend((o..n).map(|_| p.to_string()));
            }
            for (i, p) in left.into_iter().enumerate() {
                match arrived.get(i) {
                    Some(to) => {
                        self.moved_from.insert((to.clone(), k.clone()), p);
                    }
                    None => self.gone.push((p, k.clone())),
                }
            }
        }
    }

    /// The doors the old side declares that left their file and arrived in no other, with their
    /// labels. One renamed on the same route keeps its label in its file; one moved is paired.
    fn taken_away(&self) -> Vec<(&String, &String, &DoorMatch)> {
        let mut taken: BTreeSet<(&String, u32)> = BTreeSet::new();
        let mut out = Vec::new();
        for (path, k) in &self.gone {
            let Some((path, old)) = self.was.get_key_value(path) else { continue };
            let kept: Vec<&String> = self
                .is
                .get(path)
                .into_iter()
                .flatten()
                .filter(|(l, m)| self.key(path, l, &m.name) == *k)
                .map(|(_, m)| &m.name)
                .collect();
            let found = old
                .iter()
                .filter(|(l, m)| self.key(path, l, &m.name) == *k && !taken.contains(&(path, m.name_line)))
                .min_by_key(|(_, m)| kept.contains(&&m.name));
            if let Some((label, m)) = found {
                taken.insert((path, m.name_line));
                out.push((path, label, m));
            }
        }
        out
    }
}

/// Each declaration that still asks for a door the change takes away, with that door as the step
/// after it and the call that asks. A path another door answers now (its value renamed, carried to
/// another file, there before in a file the change does not touch) leaves nobody behind.
fn left_behind(files: &mut Files, sides: &Sides, diff: &Diff, doors: &[Door]) -> Vec<(Hop, Node, Hop)> {
    let of_side = |files: &Files, path: &str, side: &(Vec<DoorMatch>, Vec<Prefix>)| {
        let mut found = side.0.clone();
        found.retain(|d| files.frameworks.covers(&d.framework, path));
        templated(&mut found, files.frameworks, path);
        found
    };
    let mut answered: Vec<Answers> = Vec::new();
    let mut gone: Vec<(Hop, Answers)> = Vec::new();
    let mut taken_away: BTreeMap<&String, Vec<(&String, &DoorMatch)>> = BTreeMap::new();
    for (path, label, m) in sides.taken_away() {
        taken_away.entry(path).or_default().push((label, m));
    }
    for f in &diff.files {
        let Some(sided) = files.sided.get(&f.path).cloned() else { continue };
        answered
            .extend(of_side(files, &f.path, &sided.new).iter().filter_map(|m| Answers::of(m, &sided.new.1)));
        let hop = |at: String, line: u32| Hop { at, path: f.path.clone(), line, evidence: Evidence::Typed };
        let old = of_side(files, f.old_path.as_deref().unwrap_or(&f.path), &sided.old);
        for d in doors.iter().filter(|d| d.state == State::Removed && d.path == f.path) {
            let m = old.iter().find(|m| m.name.is_empty() && m.start == d.line && m.kind == d.kind);
            gone.extend(m.and_then(|m| Some((hop(d.label.clone(), m.start), Answers::of(m, &sided.old.1)?))));
        }
        for (label, m) in taken_away.remove(&f.path).unwrap_or_default() {
            let of = Answers::of(m, &sided.old.1);
            gone.extend(of.map(|of| (hop(format!("{label}{REMOVED}"), m.name_line), of)));
        }
    }
    let mut out = Vec::new();
    for (hop, of) in gone {
        for (asked, node, call) in files.asking_for(|a| of.to(a) && !answered.iter().any(|now| now.to(a))) {
            if !answered_beside(files, diff, &asked) {
                out.push((hop.clone(), node, call));
            }
        }
    }
    out
}

/// Whether a door in a file `diff` does not touch answers `asked`. Only the files that write the
/// last word of its path are parsed, as the one that answers it must.
fn answered_beside(files: &mut Files, diff: &Diff, asked: &Asking) -> bool {
    let path = spliced(&asked.path);
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let word = path.split(|c: char| !(c.is_alphanumeric() || c == '_')).rfind(|w| !w.is_empty());
    let Some(word) = word else { return false };
    let marked = format!("@door.{}", asked.kind);
    let touched = |p: &str| diff.files.iter().any(|f| f.path == p);
    let could = files.reading(&marked).into_iter().filter(|p| !touched(p));
    let root = files.root;
    let writes: Vec<String> = could
        .filter(|p| plain::source(&root.join(p)).is_some_and(|t| find_word(&t, word).is_some()))
        .collect();
    files.prefetch(writes.clone());
    writes.iter().any(|p| {
        let Some(file) = files.get(p) else { return false };
        file.doors.iter().filter_map(|m| Answers::of(m, &file.prefixes)).any(|door| door.to(asked))
    })
}

/// Each door's state: new, removed, edited, or reached. Read off the doors each side of a changed
/// file declares by name, paired by label (a handler renamed on the same route, or carried to
/// another file, stays the door it was), and the code lines the change edits. A door the change
/// adds, removes or edits is listed whether or not the walk reached it. A state is a label: no
/// door is dropped, moved or ended by it.
fn edges(files: &mut Files, sides: &Sides, diff: &Diff, doors: &mut Vec<Door>) {
    // The code lines the change edits, by file and side (new or old), comments and blank lines
    // left out.
    let mut lines: BTreeMap<&str, BTreeSet<(bool, u32)>> = BTreeMap::new();
    for f in &diff.files {
        for line in f.hunks.iter().flat_map(|h| &h.lines) {
            let at = match line.kind {
                crate::review::LineKind::Added => line.new_no.map(|n| (true, n)),
                crate::review::LineKind::Removed => line.old_no.map(|n| (false, n)),
                crate::review::LineKind::Context => None,
            };
            if let Some(at) = at.filter(|_| !super::impact::blank_or_comment(&line.text)) {
                lines.entry(f.path.as_str()).or_default().insert(at);
            }
        }
    }
    let Sides { was, is, moved_from, .. } = sides;
    let texts = &files.sided;
    // Whether the change edits a door's own lines on one side: the declaration with what is
    // written over it, and the header of the class it is in.
    let own = |path: &str, new: bool, m: &DoorMatch| -> bool {
        let Some(edited) = lines.get(path) else { return false };
        let spans = std::iter::once((m.head.min(m.start), m.end)).chain(m.within);
        spans.into_iter().any(|(a, b)| edited.range((new, a)..=(new, b)).next().is_some())
    };
    // A door's declaration by its whole name, read only for a door the walk did not list.
    // Each side's declarations, by file and side, parsed once when a door needs its name.
    type Parsed = BTreeMap<(String, bool), std::rc::Rc<Vec<Symbol>>>;
    let parsed: std::cell::RefCell<Parsed> = Default::default();
    let qualified = |path: &str, new: bool, m: &DoorMatch| -> String {
        let Some(s) = texts.get(path) else { return m.name.clone() };
        let syms = parsed
            .borrow_mut()
            .entry((path.to_string(), new))
            .or_insert_with(|| {
                std::rc::Rc::new(symbols::parse(s.lang, if new { &s.new_text } else { &s.old_text }).symbols)
            })
            .clone();
        (0..syms.len())
            .find(|&ix| syms[ix].name == m.name && syms[ix].line == m.name_line)
            .map_or_else(|| m.name.clone(), |ix| symbols::qualified(&syms[..], ix))
    };
    // The door on the old side a new side's door was: under its label in its own file first,
    // then in the one it was carried from. A label several doors of a file share says nothing of
    // which is which: those are told apart by name.
    let before = |path: &str, label: &str, name: &str| -> Option<(String, DoorMatch)> {
        let at = |p: &String| {
            let found: Vec<&DoorMatch> =
                was.get(p)?.iter().filter(|(l, _)| l == label).map(|(_, m)| m).collect();
            let shared = found.len() > 1
                || is.get(p).is_some_and(|v| v.iter().filter(|(l, _)| l == label).count() > 1);
            let m =
                if shared { found.into_iter().find(|m| m.name == name)? } else { found.first().copied()? };
            Some((p.clone(), m.clone()))
        };
        at(&path.to_string())
            .or_else(|| moved_from.get(&(path.to_string(), sides.key(path, label, name))).and_then(at))
    };
    let state_of = |path: &str, label: &str, m: &DoorMatch| match before(path, label, &m.name) {
        None => State::New,
        Some((old_path, old)) if own(path, true, m) || own(&old_path, false, &old) => State::Edited,
        Some(_) => State::Reached,
    };
    for d in doors.iter_mut().filter(|d| d.state == State::Reached) {
        let name = d.at.rsplit('.').next().unwrap_or(&d.at);
        let Some((label, m)) =
            is.get(&d.path).and_then(|v| v.iter().find(|(_, m)| m.name == name && m.name_line == d.line))
        else {
            continue;
        };
        d.state = state_of(&d.path, label, m);
        d.not_read = d.not_read.take().or_else(|| route_unread(m));
    }
    // Doors the change adds or edits that the walk did not reach (a decorator over a handler is
    // no line of its code), each as its own chain.
    let listed = |doors: &[Door], path: &str, m: &DoorMatch| {
        doors
            .iter()
            .any(|d| d.path == path && d.line == m.name_line && d.at.rsplit('.').next() == Some(&m.name))
    };
    for (path, found) in is {
        for (label, m) in found {
            let state = state_of(path, label, m);
            if state == State::Reached || listed(doors, path, m) {
                continue;
            }
            let at = qualified(path, true, m);
            let chain = vec![Hop { at, path: path.clone(), line: m.name_line, evidence: Evidence::Typed }];
            doors.push(Door { intended: true, state, ..made(m, label.clone(), m.name_line, chain) });
        }
    }
    for (path, label, m) in sides.taken_away() {
        let at = qualified(path, false, m);
        let shown = format!("{label}{REMOVED}");
        let is_it = |d: &Door| (&d.path, d.line, &d.at) == (path, m.name_line, &at);
        if doors.iter().any(|d| d.state == State::Removed && is_it(d)) {
            continue;
        }
        let chain = vec![Hop { at, path: path.clone(), line: m.name_line, evidence: Evidence::Typed }];
        doors.push(Door { intended: true, state: State::Removed, ..made(m, shown, m.name_line, chain) });
    }
}

/// The doors declared by name on one side, each with the label `door` gives it before it names a
/// job by its class: one door's label on both sides of a change.
fn labelled(files: &Files, side: &(Vec<DoorMatch>, Vec<Prefix>), path: &str) -> Vec<(String, DoorMatch)> {
    let (found, prefixes) = side;
    let mut found = found.clone();
    found.retain(|d| {
        !d.name.is_empty() && d.kind != "component" && files.frameworks.covers(&d.framework, path)
    });
    templated(&mut found, files.frameworks, path);
    found.into_iter().map(|d| (label_of(&d, prefixes, d.name_line, Some(&d.name)), d)).collect()
}

/// The packages the change edits code in that no applied pack reads front doors in and no door
/// was reached from, each by its nearest folder with a manifest. Nothing when no pack applies: that is said on its own.
fn unread(root: &Path, frameworks: &Frameworks, diff: &Diff, files: &Files, doors: &[Door]) -> Vec<String> {
    const MANIFESTS: [&str; 8] = [
        "package.json",
        "build.gradle",
        "build.gradle.kts",
        "pom.xml",
        "Cargo.toml",
        "Package.swift",
        "pyproject.toml",
        "go.mod",
    ];
    if !frameworks.applied.iter().any(super::framework::Applied::finds_doors) {
        return Vec::new();
    }
    let read = |path: &str| frameworks.applied.iter().any(|a| a.reads_doors(path));
    let mut out = BTreeSet::new();
    for f in diff.files.iter().filter(|f| files.is_code(&f.path) && !read(&f.path)) {
        let mut dir = Path::new(&f.path).parent();
        let mut package = None;
        while let Some(d) = dir.filter(|d| !d.as_os_str().is_empty()) {
            if MANIFESTS.iter().any(|m| root.join(d).join(m).is_file()) {
                package = Some(d.to_string_lossy().into_owned());
                break;
            }
            dir = d.parent();
        }
        // The repository's own package, at its root: `.`.
        if package.is_none() && MANIFESTS.iter().any(|m| root.join(m).is_file()) {
            package = Some(".".to_string());
        }
        out.extend(package);
    }
    // The root package holds every other: any door reached says it is read.
    if out.contains(".") && !doors.is_empty() {
        out.remove(".");
    }
    out.retain(|d| {
        !doors.iter().any(|door| door.chain.last().is_some_and(|h| h.path.starts_with(&format!("{d}/"))))
    });
    out.into_iter().collect()
}

/// The type a touched field sits in, as edited itself: a response that gains `kind` is a changed
/// response, which is what reaches the handlers returning it and puts it in their contract. A
/// plain field is never walked, and on its own would reach nothing.
fn owners_of_fields(files: &mut Files, touched: &[Touched]) -> Vec<Touched> {
    let mut out: Vec<Touched> = Vec::new();
    // A Kotlin `val`, a TS `readonly` are constants to their packs; inside a type they are its
    // members as much as a field is.
    for t in touched.iter().filter(|t| matches!(t.kind, Kind::Field | Kind::Constant | Kind::Variant)) {
        let Some((owner, _)) = t.qualified.rsplit_once('.') else { continue };
        if touched.iter().any(|o| o.path == t.path && o.qualified == owner) {
            continue;
        }
        if let Some(o) = out.iter_mut().find(|o| o.path == t.path && o.qualified == owner) {
            for h in &t.hunks {
                if !o.hunks.contains(h) {
                    o.hunks.push(h.clone());
                }
            }
            o.lines.extend(&t.lines);
            continue;
        }
        let Some(file) = files.get(&t.path) else { continue };
        let Some(ix) = (0..file.symbols.len())
            .find(|&ix| file.symbols[ix].kind.is_type() && symbols::qualified(file.symbols, ix) == owner)
        else {
            continue;
        };
        let sym = &file.symbols[ix];
        out.push(Touched {
            path: t.path.clone(),
            qualified: owner.to_string(),
            name: sym.name.clone(),
            kind: sym.kind,
            how: super::impact::Change::Edited,
            line: sym.line,
            signature: false,
            hunks: t.hunks.clone(),
            lines: t.lines.clone(),
        });
    }
    out
}

/// The fields of its class that method `ix` stores an object in on a line among `changed`: one
/// it makes (`this.client = new Client({ version })`, `self.cache = Cache()`, Java's bare
/// `instance = new Db()`), on any line of the statement, or what a call returns
/// (`this.client = createClient()`) on the statement's own first line. Every use of the field
/// then runs what changed, an injected service's above all, which nothing calls. A value read by
/// key (`cleanEnv(env, { … })`) gaining a key, below its first line, no other read sees.
fn written_by(file: &File, ix: usize, changed: &[(u32, &str)]) -> Vec<usize> {
    let method = &file.symbols[ix];
    let (Some(class), facts) = (method.parent, &file.facts) else { return Vec::new() };
    if !matches!(method.kind, Kind::Method | Kind::Function) {
        return Vec::new();
    }
    let text = |no: u32| file.lines.get(no as usize - 1).unwrap_or("").trim();
    // A changed line is the one at its place; where the checkout has moved on, one written once
    // in the method, and with a word in it (not a `});` many statements close with).
    let is_changed = |no: u32| {
        changed.iter().any(|&(at, c)| {
            let c = c.trim();
            c == text(no)
                && (at == no
                    || c.contains(|ch: char| ch.is_alphanumeric())
                        && (method.line..=method.end).filter(|&n| text(n) == c).count() == 1)
        })
    };
    let mut out = Vec::new();
    for r in facts.refs.iter().filter(|r| r.role == Role::Write && method.contains(r.line)) {
        let own = match &r.receiver {
            Some(Receiver::Own) => true,
            None => facts.local(&r.name, (r.line, r.column)).is_none(),
            _ => false,
        };
        let stored = match &r.value {
            Some(Receiver::Made(_)) => (r.span.0..=r.span.1).any(is_changed),
            Some(Receiver::Result(_)) => is_changed(r.span.0),
            _ => false,
        };
        if own
            && stored
            && let Some(f) = file.symbols.iter().position(|s| {
                s.parent == Some(class) && s.name == r.name && matches!(s.kind, Kind::Field | Kind::Constant)
            })
            && !out.contains(&f)
        {
            out.push(f);
        }
    }
    out
}

/// Whether type `t` changes only inside its methods, which are walked themselves: every hunk that
/// changes it changes one of them, and no line of code it changes is its own (`extends A` made
/// `extends B` beside an edited method).
fn in_its_methods(t: &Touched, touched: &[Touched]) -> bool {
    let member = |o: &&Touched| {
        o.path == t.path
            && matches!(o.kind, Kind::Method | Kind::Function)
            && o.qualified.strip_prefix(t.qualified.as_str()).is_some_and(|rest| rest.starts_with('.'))
    };
    let methods: Vec<&Touched> = touched.iter().filter(member).collect();
    !t.hunks.is_empty()
        && t.hunks.iter().all(|h| methods.iter().any(|m| m.hunks.contains(h)))
        && t.lines.iter().all(|l| methods.iter().any(|m| m.lines.contains(l)))
}

/// Whether so many implement `sup` that a call through it says nothing of the walked one; kept in
/// `plug_ins` with how many when so.
fn is_plugged(index: &Index, sup: &str, from: &str, plug_ins: &mut BTreeMap<String, usize>) -> bool {
    let n = implementations(index, sup, from);
    if n <= PLUGGED {
        return false;
    }
    plug_ins.insert(sup.to_string(), n);
    true
}

/// How many declarations implement the type `name` that the file `from` means, through the types
/// that extend it (`H1 implements Special`, `Special extends Handler`). Where two packages each
/// declare a type of the name, one that means the other is not counted. Counting stops past
/// `PLUGGED`.
fn implementations(index: &Index, name: &str, from: &str) -> usize {
    let mut seen: BTreeSet<(String, u32)> = BTreeSet::new();
    let mut at = vec![(name.to_string(), from.to_string())];
    for _ in 0..4 {
        let mut next = Vec::new();
        for (name, from) in &at {
            let mut types: Vec<String> = super::impact::declarations(index, name)
                .into_iter()
                .filter(|(_, d, _)| d.kind.is_type())
                .map(|(p, _, _)| p.to_string())
                .collect();
            types.dedup();
            let meant = meant_of(index, &types, from);
            for (path, ix) in index.based_on(name) {
                if let Some(meant) = &meant
                    && meant_of(index, &types, path).is_some_and(|m| m != *meant)
                {
                    continue;
                }
                if !seen.insert((path.to_string(), *ix)) {
                    continue;
                }
                let sym = &index.files[&**path].symbols[*ix as usize];
                next.push((sym.name.clone(), path.to_string()));
            }
        }
        if seen.len() > PLUGGED || next.is_empty() {
            break;
        }
        at = next;
    }
    seen.len()
}

/// Which of `types`, the files declaring a type of one name, the file `site` means by the name:
/// its own, one it imports, or one in its folder (a Java package's). `None` when it cannot be told.
fn meant_of(index: &Index, types: &[String], site: &str) -> Option<String> {
    if types.len() < 2 {
        return types.first().cloned();
    }
    let imports = index.files.get(site).map(|e| e.imports.as_slice()).unwrap_or_default();
    let folder = |p: &str| p.rsplit_once('/').map(|(d, _)| d.to_string());
    types
        .iter()
        .find(|t| *t == site)
        .or_else(|| types.iter().find(|t| index.imports_file(imports, site, t)))
        .or_else(|| types.iter().find(|t| !needs_import(site) && folder(t) == folder(site)))
        .cloned()
}

/// The files declaring a type called `name`, an `impl` of it aside.
fn types_of(index: &Index, name: &str) -> Vec<String> {
    let mut out: Vec<String> = super::impact::declarations(index, name)
        .into_iter()
        .filter(|(_, d, _)| d.kind.is_type() && d.kind != Kind::Impl)
        .map(|(p, _, _)| p.to_string())
        .collect();
    out.dedup();
    out
}

/// How many types the repository declares by `name`.
fn types_named(index: &Index, name: &str) -> usize {
    super::impact::declarations(index, name).iter().filter(|(_, d, _)| d.kind.is_type()).count()
}

/// Whether the path `module` names the file `decl` to `site`.
fn names_file(index: &Index, site: &str, module: &str, decl: &str) -> bool {
    super::imports::child_module(site, module).any(|path| path == decl)
        || module.contains("::") && index.imports_file(&[format!("use {module};").into()], site, decl)
}

/// Whether a call of `name` in `site`, bare or on what `module` names, is of the function of that
/// name at the top of `decl`: declared there, or brought in by an import that says so. `implicit`
/// where a folder's files need no import of each other.
fn means(index: &Index, site: &str, decl: &str, name: &str, module: Option<&str>, implicit: bool) -> bool {
    let folder = |p: &str| p.rsplit_once('/').map_or("", |(d, _)| d).to_string();
    let Some(module) = module else {
        return site == decl
            || implicit && folder(site) == folder(decl)
            || importing(index, site, decl).any(|b| b.local == name && b.name == name);
    };
    if names_file(index, site, module, decl) {
        return true;
    }
    let whole = |b: &super::imports::Binding| b.name == "*" || !is_script(site) && is_module(decl, &b.name);
    importing(index, site, decl).any(|b| b.local == module && whole(&b))
}

/// Which of `types`, the files declaring a type `name`, an import of `site` names by it.
fn named_by(index: &Index, types: &[String], site: &str, name: &str) -> Option<String> {
    let mut named = types.iter().filter(|t| importing(index, site, t).any(|b| b.local == name));
    named.next().filter(|_| named.next().is_none()).cloned()
}

/// What `site`'s imports of the file `decl` bind, as far as they say.
fn importing<'a>(
    index: &'a Index,
    site: &'a str,
    decl: &str,
) -> impl Iterator<Item = super::imports::Binding> {
    let imports = index.files.get(site).map(|e| e.imports.as_slice()).unwrap_or_default();
    let lines: Vec<&str> = index.lines_importing(imports, site, decl).collect();
    lines.into_iter().filter_map(move |l| super::imports::bindings(site, l)).flatten()
}

/// Whether the file sees nothing of the next one without an import (`intel::scope`).
fn needs_import(path: &str) -> bool {
    path.ends_with(".rs")
}

/// Whether the file at `path` is the module `name`: `fold.rs`, `fold/mod.rs`, `fold/__init__.py`.
fn is_module(path: &str, name: &str) -> bool {
    let stem = path.rsplit_once('.').map_or(path, |(p, _)| p);
    let mut parts = stem.rsplit('/');
    let last = parts.next();
    last == Some(name) || matches!(last, Some("mod" | "index" | "__init__")) && parts.next() == Some(name)
}

/// `meant_of`, for a name `site` may write behind its module: `fold::Plan`, `mod.Plan`.
fn meant_by(index: &Index, types: &[String], site: &str, module: Option<&str>) -> Option<String> {
    let Some(module) = module.filter(|_| types.len() > 1) else { return meant_of(index, types, site) };
    let last = module.rsplit([':', '.']).next().unwrap_or(module);
    let mut named = types.iter().filter(|path| is_module(path, last));
    named.next().filter(|_| named.next().is_none()).cloned()
}

/// A front door registered by a call, reached from a mention inside its span.
type Registered = (String, DoorMatch, Hop);

/// The declaration a walk step looks for callers of, as a call site is judged against it.
struct Walked<'a> {
    /// The file it is declared in.
    path: &'a str,
    name: &'a str,
    /// Its class and every base up through the index, and the type itself for a type.
    owners: &'a BTreeSet<String>,
    /// The owners so many implement that a call on one is not followed to the walked one
    /// (`PLUGGED`): only a call from inside the type's own code still is (`BaseJob.run` calling
    /// `step()` on a `J1`).
    plugged: &'a BTreeSet<String>,
    /// Its class, when it is a member of one.
    class: Option<&'a str>,
    /// A method or field of a class: a bare call reaches it only from inside that class's family.
    member: bool,
    /// A field that holds a value and no function.
    stored: bool,
}

impl Walked<'_> {
    /// Whether a call on a receiver of type `ty` lands on the walked declaration's type.
    fn typed_as(&self, ty: &str) -> bool {
        self.owners.contains(ty) && !self.plugged.contains(ty)
    }
}

/// Every declaration that leads to `node`: what it implements, and what calls it.
/// `annotated` is filled with each caller of a type that only writes it as a type (`ch:
/// HandleChannels`), and no caller that also constructs or calls it.
fn callers(
    files: &mut Files,
    index: &Index,
    root: &Path,
    node: &Node,
    annotated: &mut BTreeMap<(String, usize), bool>,
    plug_ins: &mut BTreeMap<String, usize>,
) -> (Vec<(Node, Hop)>, Vec<Registered>) {
    let mut registered: Vec<Registered> = Vec::new();
    let Some(file) = files.get(&node.path) else { return (Vec::new(), registered) };
    let sym = file.symbols[node.ix].clone();
    let class = sym.parent.map(|p| file.symbols[p].clone());
    let overloaded = file
        .symbols
        .iter()
        .filter(|o| o.parent == sym.parent && o.name == sym.name && is_callable(o))
        .nth(1)
        .is_some();
    let arity = if overloaded && is_callable(&sym) { parameters(file, &sym) } else { None };
    let typed_overloads = if overloaded { typed_overloads(file, &sym) } else { Vec::new() };
    if let Some(scope) = scope_of(file.symbols, node.ix) {
        return lexical_callers(file, node, scope);
    }
    let mut out = Vec::new();
    // A field of a class is reached where it is read or written, on a receiver typed as the class.
    let field_of_class = matches!(sym.kind, Kind::Field | Kind::Constant)
        && !is_computed_member(&sym)
        && class.as_ref().is_some_and(|c| c.kind.has_bases());
    if sym.kind == Kind::Field && !field_of_class {
        // Only a computed member is walked, and only to its type.
        if let (true, Some(p)) = (is_computed_member(&sym), sym.parent) {
            out.push((
                Node { path: node.path.clone(), ix: p },
                Hop {
                    at: file.symbols[p].name.clone(),
                    path: node.path.clone(),
                    line: sym.line,
                    evidence: Evidence::Typed,
                },
            ));
        }
        return (out, registered);
    }

    // Up through the interface: `OrderServiceImpl.total` is also `OrderService.total`, and the
    // callers write the second.
    let mut owners: BTreeSet<String> = BTreeSet::new();
    let mut plugged: BTreeSet<String> = BTreeSet::new();
    // A base type's overloads of the name, told apart once `file` is let go.
    let mut base_overloads: Vec<Vec<(String, usize)>> = Vec::new();
    let mine = parameter_types(file, &sym);
    if let Some(class) = &class {
        owners.insert(class.name.clone());
        for sup in supertypes(file, class) {
            if is_plugged(index, &sup, &node.path, plug_ins) {
                owners.insert(sup.clone());
                plugged.insert(sup);
                continue;
            }
            let declared = declared_in(index, &sup, &sym.name);
            // A stored field is the class's own: another `View` writing `isLoading` means its own,
            // unless the protocol it shares declares the field.
            if declared.is_empty() && matches!(sym.kind, Kind::Field | Kind::Constant) && !is_callable(&sym) {
                continue;
            }
            owners.insert(sup.clone());
            if declared.len() > 1 {
                base_overloads.push(declared.clone());
            }
            for (path, ix) in declared {
                out.push((
                    Node { path: path.clone(), ix },
                    Hop { at: format!("{sup}.{}", sym.name), path, line: 0, evidence: Evidence::Implements },
                ));
            }
        }
    }
    // And on up: `Loans extends Base` makes a receiver typed `Base` one of them too. The bases
    // past the class's own are read off their declarations in the index, a few levels deep.
    let mut up: Vec<String> = owners
        .iter()
        .filter(|o| class.as_ref().is_none_or(|c| c.name != **o) && !plugged.contains(*o))
        .cloned()
        .collect();
    for _ in 0..4 {
        let mut next = Vec::new();
        for sup in &up {
            for (_, decl, _) in super::impact::declarations(index, sup) {
                for b in decl.bases.iter().flatten() {
                    if owners.insert(b.clone()) {
                        if is_plugged(index, b, &node.path, plug_ins) {
                            plugged.insert(b.clone());
                        } else {
                            next.push(b.clone());
                        }
                    }
                }
            }
        }
        if next.is_empty() || owners.len() > 64 {
            break;
        }
        up = next;
    }
    // `impl From<Id> for String`: `String::from` anywhere is the library's, far more often than this.
    if let Some(class) = &class {
        let bases = supertypes(file, class);
        if !declares_type(index, &class.name)
            && !bases.is_empty()
            && !bases.iter().any(|b| {
                let declared = super::impact::declarations(index, b);
                // An enum of the library trait's name is not what is implemented.
                declared.iter().any(|(_, d, _)| d.kind.is_type() && d.kind != Kind::Enum)
            })
        {
            owners.remove(&class.name);
        }
    }
    if sym.kind.is_type() {
        owners.insert(sym.name.clone());
    }
    let is_component = |f: &File, name: &str| f.doors.iter().any(|d| d.kind == "component" && d.name == name);
    // A component's method is called by its template: the component is what is reached.
    if let (Some(class), Some(p)) = (&class, sym.parent)
        && is_component(file, &class.name)
    {
        out.push((
            Node { path: node.path.clone(), ix: p },
            Hop {
                at: format!("{} (rendered)", class.name),
                path: node.path.clone(),
                line: sym.line,
                evidence: Evidence::Typed,
            },
        ));
    }
    let component = sym.kind == Kind::Class && is_component(file, &sym.name);
    // A method or field of a class: a bare call reaches it only from inside that class's family.
    let member = class.as_ref().is_some_and(|c| c.kind.has_bases());
    // A constructor is called where its class is made: `new Svc(…)`, or `Svc(…)` in a language
    // that makes an object by calling its type.
    let conventions = file.conventions.clone();
    let constructor = class
        .as_ref()
        .filter(|c| is_callable(&sym) && (sym.name == c.name || conventions.constructors.contains(&sym.name)))
        .map(|c| c.name.clone());
    let looked_for = constructor.clone().unwrap_or_else(|| sym.name.clone());
    let walked = Walked {
        path: &node.path,
        name: &looked_for,
        owners: &owners,
        plugged: &plugged,
        class: class.as_ref().map(|c| c.name.as_str()),
        member,
        stored: field_of_class && !is_callable(&sym),
    };

    // Every caller is one, wherever it sits: impact's leads skip what the diff already shows, but
    // a handler a few lines from an edit sits inside that hunk's context and is still a caller.
    // One the change edits is a starting point of its own and is not walked twice.
    let sites = match files.mentions.get(&looked_for) {
        Some(sites) => sites.clone(),
        None => {
            let mut found = index.mentions_of(root, std::slice::from_ref(&looked_for), &Shown::new());
            let sites = std::rc::Rc::new(found.found.remove(&looked_for).unwrap_or_default());
            files.mentions.insert(looked_for.clone(), sites.clone());
            sites
        }
    };
    // A file that imports the walked declaration under another name (`{Screen as Settings}`)
    // writes it by that name there: its uses of the alias are uses of this declaration, and
    // nothing else in it written `Screen` is (`imports::bindings`).
    let mut aliases: Vec<(String, String)> = Vec::new();
    // Each name it is written by, with the files that write it: its own, then those it is handed on by
    // (`pub use land::plan as land`), which any file may write and rename in its turn.
    let importers: BTreeSet<String> = sites.iter().map(|s| s.path.clone()).collect();
    let mut names = vec![(sym.name.clone(), importers)];
    let mut at = 0;
    while sym.parent.is_none() && at < names.len() {
        let (name, importers) = names[at].clone();
        at += 1;
        for path in &importers {
            let imports = index.files.get(path).map(|e| e.imports.as_slice()).unwrap_or_default();
            if needs_import(path) {
                if name != sym.name {
                    aliases.push((path.clone(), name.clone()));
                }
                let leaves = imports.iter().flat_map(|l| super::imports::leaves(l).unwrap_or_default());
                let renamed =
                    leaves.filter_map(|(whole, alias)| alias.filter(|a| *a != "_" && whole.ends_with(&name)));
                let ours =
                    renamed.filter(|alias| meant_here(index, path, alias, &node.path, &sym) == Some(true));
                for alias in ours {
                    aliases.push((path.clone(), alias.to_string()));
                    let public = |l: &str| l.trim_start().starts_with("pub") && find_word(l, alias).is_some();
                    if imports.iter().any(|l| public(l)) && names.iter().all(|(n, _)| n != alias) {
                        let uses = index.uses_of(root, alias);
                        names.push((alias.to_string(), uses.into_iter().map(|s| s.path).collect()));
                    }
                }
                continue;
            }
            for line in index.lines_importing(imports, path, &node.path) {
                for b in super::imports::bindings(path, line).into_iter().flatten() {
                    if b.name == sym.name && b.local != sym.name {
                        aliases.push((path.clone(), b.local));
                    }
                }
            }
        }
    }
    aliases.sort();
    aliases.dedup();
    let as_alias: Vec<Walked> = aliases.iter().map(|(_, alias)| Walked { name: alias, ..walked }).collect();
    let alias_sites: Vec<(Mention, usize)> = aliases
        .iter()
        .enumerate()
        .flat_map(|(i, (path, alias))| {
            index.mentions_in(root, path, alias, &Shown::new()).into_iter().map(move |m| (m, i))
        })
        .collect();
    files.prefetch(sites.iter().map(|s| s.path.clone()).collect());
    let all = sites.iter().map(|s| (s, &walked)).chain(alias_sites.iter().map(|(s, i)| (s, &as_alias[*i])));
    let family = family_of(files, &node.path);
    let named = class.as_ref().map_or(&sym.name, |c| &c.name);
    let namesakes = namesakes(index, named, &node.path, conventions.types_span_files);
    let mut elsewhere: HashMap<&str, bool> = HashMap::new();
    for (site, w) in all {
        // `Array.from` in a `.ts` file calls no Rust `Row::from`, whatever the names say.
        if !files.is_walked(&site.path) || family_of(files, &site.path) != family {
            continue;
        }
        // A call of an overloaded method is the overload whose parameters its arguments fill.
        if let Some(n) = arity
            && matches!(site.shape, Shape::Call | Shape::Comparison | Shape::Construction)
            && files
                .get(&site.path)
                .and_then(|f| f.facts.args(site.line, w.name))
                .is_some_and(|a| !n.takes(a))
        {
            continue;
        }
        if !typed_overloads.is_empty()
            && matches!(site.shape, Shape::Call | Shape::Construction)
            && let Some(passed) =
                files.get(&site.path).and_then(|f| f.facts.argument_types(site.line, w.name))
            && typed_overloads.iter().any(|(mine, theirs)| another_fits(&passed, mine, theirs))
        {
            continue;
        }
        // A name at the top of a file is what the site's file declares or imports by it.
        let ours = if sym.parent.is_none() && needs_import(&site.path) {
            let written = written_ways(&site.text, w.name);
            any_is(written.iter().map(|way| meant_here(index, &site.path, way, &node.path, &sym)))
        } else {
            None
        };
        let renamed = w.name != looked_for;
        // By another name it is this one only where the file says so.
        if ours == Some(false) || renamed && needs_import(&site.path) && ours != Some(true) {
            continue;
        }
        let imports = || index.files.get(&site.path).map(|e| e.imports.as_slice()).unwrap_or_default();
        // Where a name needs an import, each use says by itself which it is.
        if !(needs_import(&site.path) && (ours.is_some() || class.is_some()))
            && !namesakes.is_empty()
            && *elsewhere.entry(&site.path).or_insert_with(|| {
                // One Rust `use` names many files: only what it says of this type counts.
                let own: Vec<super::index::Shared> = match conventions.types_span_files {
                    true => imports().iter().flat_map(|l| super::imports::uses_of(l, named)).collect(),
                    false => imports().to_vec(),
                };
                means_another(index, &own, &site.path, &node.path, &namesakes)
            })
        {
            continue;
        }
        if conventions.methods_need_receiver
            && !sym.kind.is_type()
            && let Some(caller_file) = files.get(&site.path)
            && never_this(caller_file, site.line, w.name, class.is_some())
        {
            continue;
        }
        // A type written only as the receiver of a static (`UptimeCalculator.getUptimeCalculator()`)
        // is a call of that static, walked on its own when the change edits it.
        if sym.kind.is_type()
            && !component
            && files.get(&site.path).is_some_and(|f| only_as_receiver(f, site.line, w.name))
        {
            continue;
        }
        files.settle(&site.path, site.line, w.name);
        // Inside a call that registers a front door — the handler written inline, or named as
        // an argument: that door, whatever declaration (if any) the call sits in.
        if !matches!(site.shape, Shape::Declaration | Shape::Import)
            && let Some(caller_file) = files.get(&site.path)
            && let Some(m) = caller_file.registered_at(site.line)
        {
            let evidence = match (
                shadowed(caller_file, site.line, w.name, site.path == node.path),
                enclosing_callable(caller_file.symbols, site.line),
            ) {
                (Some(decided), _) => decided,
                (None, Some(ix)) => typed(index, &site.path, caller_file, ix, site.line, w),
                (None, None) => bare_or_static(
                    index,
                    &site.path,
                    caller_file,
                    m.start,
                    site.line,
                    w,
                    site.path == node.path,
                ),
            };
            // A bare call to a function this file declares itself is that function, not this one.
            let Some(evidence) = evidence else { continue };
            let otherwise = declared_otherwise(
                caller_file,
                enclosing_callable(caller_file.symbols, site.line),
                site.line,
                w.name,
            );
            let evidence = if renamed && ours.is_some() {
                Evidence::Typed
            } else if otherwise {
                evidence
            } else {
                imported(index, caller_file, &site.path, site.line, w, evidence)
            };
            registered.push((
                site.path.clone(),
                m.clone(),
                Hop { at: String::new(), path: site.path.clone(), line: site.line, evidence },
            ));
            continue;
        }
        // A component is used by naming it: `imports: [X]`, `dialog.open(X)`, a route's
        // `component: X`. Outside any function, it is the class whose decorator names it.
        if component
            && site.shape == Shape::Other
            && let Some(caller_file) = files.get(&site.path)
            && enclosing_callable(caller_file.symbols, site.line).is_none()
            && let Some(ix) = decorated_class_at(caller_file, site.line)
            && is_component(caller_file, &caller_file.symbols[ix].name)
            && !(site.path == node.path && ix == node.ix)
        {
            out.push((
                Node { path: site.path.clone(), ix },
                Hop {
                    at: caller_file.symbols[ix].name.clone(),
                    path: site.path.clone(),
                    line: site.line,
                    evidence: Evidence::Typed,
                },
            ));
            continue;
        }
        // A component written as a capitalised function is used as `<Profile />` as often as
        // called, and passed as a value (`withAuth(Profile)`) in a file of elements: a `.tsx` /
        // `.jsx` one, or any file where the element itself is on the line (React in `.js`).
        let react = is_callable(&sym)
            && w.name.chars().next().is_some_and(char::is_uppercase)
            && (site.path.ends_with(".tsx") || site.path.ends_with(".jsx") || element_in(&site.text, w.name));
        let wanted = if constructor.is_some() {
            site.shape == Shape::Construction || conventions.constructs_by_call && site.shape == Shape::Call
        } else if component || react {
            matches!(site.shape, Shape::Type | Shape::Construction | Shape::Call | Shape::Other)
        } else if matches!(sym.kind, Kind::Interface | Kind::Type | Kind::Trait) {
            // Nothing calls or constructs an interface, an alias or a trait: a call of that name
            // is something else's (NestJS's `@Query()` against a generated `Query` type).
            site.shape == Shape::Type
        } else if sym.kind.is_type() {
            matches!(site.shape, Shape::Type | Shape::Construction | Shape::Call)
        } else if field_of_class {
            matches!(site.shape, Shape::Field | Shape::Call)
        } else {
            matches!(site.shape, Shape::Call | Shape::Comparison)
        };
        // A grammar whose calls the mention pass does not recognise (Kotlin's) hands them back
        // as references: `name(` or a trailing lambda `name {` on the line is a call anyway.
        let wanted = wanted
            || site.shape == Shape::Other
                && files
                    .get(&site.path)
                    .is_some_and(|f| f.facts.at(site.line, w.name).any(|r| r.role == Role::Call));
        // A function handed to a call as an argument (`arr.map(render)`, `setTimeout(tick, 10)`)
        // runs where it is passed.
        let wanted = wanted
            || (is_callable(&sym)
                && (site.shape == Shape::Other || by_path(files, site, w.name))
                && files.get(&site.path).is_some_and(|f| passed_in(f, site.line, w.name, member)));
        if !wanted {
            continue;
        }
        let Some(caller_file) = files.get(&site.path) else { continue };
        // A type written in a field of another type (`predicates: PredicateDTO[];`) is that
        // field's: the walk carries it from there into the type the field is in.
        let member_of_type = || {
            symbols::at_line(caller_file.symbols, site.line).filter(|&f| {
                let s = &caller_file.symbols[f];
                matches!(s.kind, Kind::Field | Kind::Constant)
                    && s.parent.is_some_and(|p| caller_file.symbols[p].kind.has_bases())
            })
        };
        let Some(ix) = enclosing_callable(caller_file.symbols, site.line).or_else(|| {
            if sym.kind.is_type() && site.shape == Shape::Type { member_of_type() } else { None }
        }) else {
            continue;
        };
        if site.path == node.path && ix == node.ix {
            continue;
        }
        // A class that keeps its own instance (`EmbeddedMariaDB.instance = new EmbeddedMariaDB()`,
        // a registry's `UptimeCalculator.list[id] = new UptimeCalculator()`) hands every caller of
        // its accessor that one instance, made once, used through the members it calls, each
        // walked on its own. Its constructor is no call of whoever asks for it either. A factory
        // returning a new one (`LoanChargeData.template()`) hands on what it made.
        if (sym.kind.is_type() || constructor.is_some())
            && site.shape == Shape::Construction
            && keeps_instance(caller_file, site.line, w.name)
        {
            continue;
        }
        let evidence = match shadowed(caller_file, site.line, w.name, site.path == node.path) {
            Some(Some(e)) => e,
            Some(None) => continue,
            None => match typed(index, &site.path, caller_file, ix, site.line, w) {
                Some(e) => e,
                None => continue,
            },
        };
        let evidence = if renamed && ours.is_some() {
            Evidence::Typed
        } else if declared_otherwise(
            caller_file,
            Some(outer_function(caller_file.symbols, ix)),
            site.line,
            w.name,
        ) {
            evidence
        } else {
            imported(index, caller_file, &site.path, site.line, w, evidence)
        };
        if sym.kind.is_type() {
            let only = annotated.entry((site.path.clone(), ix)).or_insert(true);
            *only &= site.shape == Shape::Type;
        }
        out.push((
            Node { path: site.path.clone(), ix },
            Hop {
                at: symbols::qualified(caller_file.symbols, ix),
                path: site.path.clone(),
                line: site.line,
                evidence,
            },
        ));
    }
    for declared in base_overloads {
        let kept = same_signature(files, mine.as_deref(), &declared);
        out.retain(|(n, hop)| {
            hop.evidence != Evidence::Implements
                || !declared.iter().any(|(p, ix)| *p == n.path && *ix == n.ix)
                || kept.iter().any(|(p, ix)| *p == n.path && *ix == n.ix)
        });
    }
    (out, registered)
}

/// Whether what `site` writes as `written` is the declaration `sym` at the top of the file `decl`:
/// `None` where its file and those it imports do not say.
fn meant_here(index: &Index, site: &str, written: &str, decl: &str, sym: &Symbol) -> Option<bool> {
    let wanted = if sym.kind.is_type() { Wanted::Types } else { Wanted::Values };
    is_at(index, site, written, wanted, decl, &sym.name)
}

/// Whether what `site` writes as `written` is what the file `decl` declares as `name`.
fn is_at(index: &Index, site: &str, written: &str, wanted: Wanted, decl: &str, name: &str) -> Option<bool> {
    match index.meant(site, written, wanted) {
        Meant::At { path, name: real } if path == decl && real == name => Some(true),
        // What it is another name for, nothing here says.
        Meant::At { path, name: real } if is_alias(index, &path, &real) => None,
        Meant::At { .. } => Some(false),
        Meant::Outside | Meant::Unbound => Some(false),
        Meant::Unknown => None,
    }
}

/// Whether one of several uses is the declaration asked for: `Some(false)` where all are something else,
/// `None` where that is not known of each.
fn any_is(uses: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    uses.reduce(|a, b| match (a, b) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    })
    .flatten()
}

/// Every way `name` is written in `text`, with the path in front of it: `Plan` and `fold::Plan`. A
/// member (`x.name`), or what stands behind something that is no path, is written `.name`: no name of a
/// module, so nothing is said of it.
fn written_ways(text: &str, name: &str) -> Vec<String> {
    let (mut out, mut from) = (Vec::new(), 0);
    while let Some(i) = text.get(from..).and_then(|rest| find_word(rest, name)) {
        let at = from + i;
        let start = text[..at]
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
            .map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
        let front = &text[start..at];
        let front = if front.is_empty() || front.ends_with("::") { front } else { "" };
        let member = text[..start].ends_with('.') && !text[..start].ends_with("..");
        let behind = front.starts_with("::") && text[..start].ends_with(['>', ')', ']']);
        out.push(if member || behind { format!(".{name}") } else { format!("{front}{name}") });
        from = at + name.len();
    }
    out
}

/// Who reaches a local: every bare use of its name inside the function that declares it, the only
/// place it can be seen, whether called (`await beat()`) or handed on (`setTimeout(safeBeat, …)`).
/// A use inside a call that registers a front door is that door. A local never used again (a
/// value the function goes on with, Swift's `let result = try await …`) is the function's code.
fn lexical_callers(file: &File, node: &Node, scope: usize) -> (Vec<(Node, Hop)>, Vec<Registered>) {
    let symbols = file.symbols;
    let sym = &symbols[node.ix];
    let mut out: Vec<(Node, Hop)> = Vec::new();
    let mut registered: Vec<Registered> = Vec::new();
    let hop = |line: u32, at: String| Hop { at, path: node.path.clone(), line, evidence: Evidence::Typed };
    for line in symbols[scope].start..=symbols[scope].end {
        if line == sym.line || !bare_on(file, line, &sym.name) {
            continue;
        }
        // Another local of the name, declared nearer the use, hides this one there.
        let nearest = (0..symbols.len())
            .filter(|&ix| symbols[ix].name == sym.name)
            .filter_map(|ix| scope_of(symbols, ix).map(|s| (ix, s)))
            .filter(|&(_, s)| symbols[s].contains(line))
            .max_by_key(|&(_, s)| symbols[s].start)
            .map(|(ix, _)| ix);
        if nearest != Some(node.ix) {
            continue;
        }
        if let Some(m) = file.registered_at(line) {
            registered.push((node.path.clone(), m.clone(), hop(line, String::new())));
            continue;
        }
        let Some(caller) = enclosing_callable(symbols, line).filter(|&c| c != node.ix) else { continue };
        if !out.iter().any(|(n, _)| n.ix == caller) {
            out.push((
                Node { path: node.path.clone(), ix: caller },
                hop(line, symbols::qualified(symbols, caller)),
            ));
        }
    }
    if out.is_empty() && registered.is_empty() {
        out.push((
            Node { path: node.path.clone(), ix: scope },
            hop(sym.line, symbols::qualified(symbols, scope)),
        ));
    }
    (out, registered)
}

/// Whether the receiver of the call to `name` on `line` is written down as something that is not
/// a class (`o: any`, `x: object`, `s: string`): an import of the walked file elsewhere in the
/// file says nothing of it. Read from the caller's first line to the call.
fn declared_otherwise(file: &File, caller: Option<usize>, line: u32, name: &str) -> bool {
    let Some(text) = file.lines.get(line as usize - 1) else { return false };
    let Some(at) = find_word(text, name) else { return false };
    let Some(receiver) = receiver_on(file, line, at).filter(|r| !r.is_empty()) else { return false };
    let from = caller.map_or(line, |c| file.symbols[c].start);
    (from..=line).filter_map(|no| file.lines.get(no as usize - 1)).any(|l| {
        let mut rest = l;
        while let Some(i) = find_word(rest, &receiver) {
            let after = rest[i + receiver.len()..].trim_start();
            // `o: any`, `x: string[]` — a lowercase type standing alone. `typeof Flat`,
            // `keyof T`, `some View`, `readonly T[]` are a word on a type: that type says more.
            if let Some(ty) = after.strip_prefix(':').map(str::trim_start)
                && ty.starts_with(|c: char| c.is_ascii_lowercase())
            {
                let word = ty.split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("");
                if !ty[word.len()..].trim_start().starts_with(|c: char| c.is_alphanumeric() || c == '_') {
                    return true;
                }
            }
            rest = &rest[i + receiver.len()..];
        }
        false
    })
}

/// A call that only matches by name is typed when one of the site's imports names the file
/// the walked declaration is in (`from './app/app.component'`, `import ….OrderService;`) and
/// can bring it into the call:
///
/// - A member (`Client.send`) is reached through an instance whose type the walk does not read
///   (`createClient().send()`): any import of its file counts, as a name its class or a factory
///   of it is.
/// - A declaration at the top of its file is written bare, under the name the import binds
///   (`{Screen as Settings}` binds `Settings`, never `Screen`), or on what the import binds as
///   a whole (`import * as api` then `api.start()`). `Stack.Screen` is no call of an imported
///   `Screen`, aliased or not.
///
/// An import whose bindings cannot be read (a wildcard, `import Foundation`) still counts
/// (`imports::bindings`).
fn imported(
    index: &Index,
    file: &File,
    site: &str,
    line: u32,
    walked: &Walked,
    evidence: Evidence,
) -> Evidence {
    if evidence != Evidence::Name || site == walked.path {
        return evidence;
    }
    if walked.class.is_none()
        && let Some(Some(Receiver::Path(module))) = file.facts.receiver(line, walked.name)
        && names_file(index, site, module, walked.path)
    {
        return Evidence::Typed;
    }
    let imports = index.files.get(site).map(|e| e.imports.as_slice()).unwrap_or_default();
    let mut lines = index.lines_importing(imports, site, walked.path).peekable();
    if lines.peek().is_none() {
        return evidence;
    }
    let at = file.lines.get(line as usize - 1).and_then(|text| find_word(text, walked.name));
    let receiver = at.and_then(|at| receiver_on(file, line, at)).filter(|r| !r.is_empty());
    // A member is the import's only through the container the import binds (`api.start()` for
    // `export const api = { start() }`), or on an instance of a class the file makes itself
    // (`new SIGNL4()` in a registry, then `providerList[type].send()`). Any other receiver is one
    // `typed` could not read: `response.send()` is not `Notification.send` because server.js
    // imports notification.js.
    if let Some(class) = walked.class {
        let binds = |b: &super::imports::Binding| receiver.as_deref() == Some(class) && b.local == class;
        // Nor is a variable taken out of something, or a loop's: its type is known or not, no guess.
        let place = (line, at.unwrap_or_default() as u32);
        let taken =
            |on: &String| file.facts.local(on, place).is_some_and(|l| l.part.is_some() && l.ty.is_none());
        // Nor is a name read off anything a made one's: `notification.name` is no `Discord.name`.
        let on_instance = walked.member
            && !walked.stored
            && receiver_of_call(file, line, walked.name)
            // `Vec::new()` is on no object.
            && !matches!(file.facts.receiver(line, walked.name), Some(Some(Receiver::Path(_))))
            && constructs(file, class)
            && !declares_own(file, class)
            && !receiver.as_ref().is_some_and(taken);
        return if on_instance
            || lines.any(|l| super::imports::bindings(site, l).is_some_and(|bound| bound.iter().any(binds)))
        {
            Evidence::Typed
        } else {
            evidence
        };
    }
    let script = is_script(site);
    let brings = |b: &super::imports::Binding| match &receiver {
        None => b.local == walked.name,
        // The import binds the receiver as a module: a namespace in a script (`import * as
        // api`), any binding where a module is a name too (Python's `import mod`, Rust's
        // `use crate::m`). Not a value it exports, such as `{Stack}`, nor a local.
        Some(r) => b.local == *r && (b.name == "*" || !script),
    };
    let binds = lines.any(|l| super::imports::bindings(site, l).is_none_or(|bound| bound.iter().any(brings)));
    if binds { Evidence::Typed } else { evidence }
}

/// Whether `name` on `line` is called on a receiver, a name or an expression, that is not the
/// language's own `this`.
fn receiver_of_call(file: &File, line: u32, name: &str) -> bool {
    let Some(at) = file.lines.get(line as usize - 1).and_then(|text| find_word(text, name)) else {
        return false;
    };
    receiver_on(file, line, at).is_some_and(|r| !file.conventions.self_words.contains(&r))
}

/// Whether the file makes an instance of `class` anywhere: `new Class(`, or `Class(` where its
/// language makes an object by calling its type.
fn constructs(file: &File, class: &str) -> bool {
    let facts = &file.facts;
    facts.refs.iter().any(|r| {
        r.name == class
            && (r.role == Role::Construct
                || file.conventions.constructs_by_call && r.role == Role::Call && r.receiver.is_none())
    })
}

/// Whether the file declares a type `class` itself, so that the one it makes is its own.
fn declares_own(file: &File, class: &str) -> bool {
    file.symbols.iter().any(|s| s.name == class && s.kind.is_type() && s.kind != Kind::Impl)
}

/// How many arguments a callable takes: at least `min`, and at most `max` where it has a bound.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Arity {
    min: usize,
    max: Option<usize>,
}

impl Arity {
    fn takes(self, n: usize) -> bool {
        n >= self.min && self.max.is_none_or(|m| n <= m)
    }
}

/// How many arguments `sym` takes, read off its header: a parameter with a default value
/// (`deep = false`) or marked optional (`deep?: boolean`) may be left out, and varargs take any
/// number. `None` where the header cannot be read.
fn parameters(file: &File, sym: &Symbol) -> Option<Arity> {
    let last = sym.body.map_or(sym.end, |(line, _)| line);
    let header = (sym.line..=last)
        .filter_map(|no| file.lines.get(no as usize - 1).map(|l| l.to_string()))
        .collect::<Vec<_>>()
        .join(" ");
    let at = find_word(&header, &sym.name)?;
    let open = at + sym.name.len() + header[at + sym.name.len()..].find('(')?;
    let mut arity = Arity { min: 0, max: Some(0) };
    for p in listed(enclosed(&header[open..])?, true) {
        if p.contains("...") || p.starts_with('*') || p.starts_with("vararg ") {
            arity.max = None;
            continue;
        }
        arity.max = arity.max.map(|m| m + 1);
        let defaulted =
            top_level(p).any(|(i, c)| c == '=' && !matches!(p[i + 1..].chars().next(), Some('>' | '=')));
        let marked = p.split(':').next().is_some_and(|name| name.trim_end().ends_with('?'));
        if !defaulted && !marked {
            arity.min += 1;
        }
    }
    Some(arity)
}

/// The written parameter types of `sym` beside those of each other overload of it, as
/// `locals.scm` reads them: all the locals of one with no body (an interface's), those of its
/// header for one with a body. Two signatures with one body between them (TypeScript's
/// overloads) are one function, so a declaration with a body is set beside others with one.
fn typed_overloads(file: &File, sym: &Symbol) -> Vec<(Signature, Signature)> {
    let Some(mine) = parameter_types(file, sym) else { return Vec::new() };
    file.symbols
        .iter()
        .filter(|o| o.parent == sym.parent && o.name == sym.name && is_callable(o) && *o != sym)
        .filter(|o| o.body.is_some() == sym.body.is_some())
        .filter_map(|o| Some((mine.clone(), parameter_types(file, o)?)))
        .collect()
}

/// The written types of a callable's parameters or a call's arguments, in order: `None` for one
/// whose type is not written.
type Signature = Vec<Option<String>>;

/// The written types of `sym`'s parameters, in order: the locals of its header, or of all of it
/// where it has no body (an interface's method).
fn parameter_types(file: &File, sym: &Symbol) -> Option<Signature> {
    let body = sym.body.unwrap_or((u32::MAX, 0));
    let facts = &file.facts;
    Some(facts.parameters((sym.start, sym.end), body).into_iter().map(|l| l.ty.clone()).collect())
}

/// Of the overloads a base type declares under `sym`'s name, the one `sym` implements where one
/// takes exactly its parameter types; all of them where none can be told so.
fn same_signature(
    files: &mut Files,
    mine: Option<&[Option<String>]>,
    declared: &[(String, usize)],
) -> Vec<(String, usize)> {
    let Some(mine) = mine.filter(|m| m.iter().all(Option::is_some)) else { return declared.to_vec() };
    let exact: Vec<(String, usize)> = declared
        .iter()
        .filter(|(p, ix)| {
            files.get(p).and_then(|f| parameter_types(f, &f.symbols[*ix])).as_deref() == Some(mine)
        })
        .cloned()
        .collect();
    if exact.len() == 1 { exact } else { declared.to_vec() }
}

/// Whether a call passing arguments of the `passed` types is surely to the overload taking
/// `theirs`, not to the one taking `mine`: the same count, the type known of every argument
/// where the two take different types, and at some place an argument whose type is written
/// where it is declared is exactly what `theirs` takes and not what `mine` does, and at none
/// the other way round. The overload that takes an argument's own type is the one a call picks,
/// over one that takes a wider type; an argument of no known type may be what `mine` takes.
fn another_fits(passed: &[Option<String>], mine: &[Option<String>], theirs: &[Option<String>]) -> bool {
    let exact = |p: &Option<String>, a: &Option<String>, b: &Option<String>| {
        p.is_some() && p == a && b.is_some() && a != b
    };
    let places = || passed.iter().zip(mine).zip(theirs);
    passed.len() == mine.len()
        && passed.len() == theirs.len()
        && places().all(|((p, m), t)| m == t || p.is_some())
        && places().any(|((p, m), t)| exact(p, t, m))
        && !places().any(|((p, m), t)| exact(p, m, t))
}

/// What sits between the `(` that `s` opens with and the `)` that closes it.
fn enclosed(s: &str) -> Option<&str> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&s[1..i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// The characters of `s` outside quotes and brackets, with where they sit.
fn top_level(s: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    s.char_indices().filter(move |&(_, c)| {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth -= 1,
            _ => return depth == 0,
        }
        false
    })
}

/// The items of a list, split at its top-level commas, an empty last one left out; `angles`
/// counts `<…>` as a bracket (`Map<String, Long> m` is one parameter), and an arrow's `>` as none.
fn listed(inner: &str, angles: bool) -> Vec<&str> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut out = Vec::new();
    let mut from = 0;
    let mut last = ' ';
    for (i, c) in inner.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth -= 1,
            (None, '<') if angles => depth += 1,
            (None, '>') if angles && !matches!(last, '=' | '-') => depth -= 1,
            (None, ',') if depth == 0 => {
                out.push(inner[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
        last = c;
    }
    out.push(inner[from..].trim());
    if out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

/// The languages whose code calls each other's by name, under one name.
fn family_of(files: &Files, path: &str) -> String {
    files.index.files.get(path).map(|f| f.lang.family().to_string()).unwrap_or_default()
}

/// The other files that declare something called `name` at their top: the client's `UserService`
/// beside the server's. A type whose methods are `spread` over files that each name it (Rust's
/// `impl`) is one type, and only a file that says what it is tells it from another.
fn namesakes(index: &Index, name: &str, path: &str, spread: bool) -> Vec<String> {
    let mut out: Vec<String> = index
        .declared(name)
        .iter()
        .filter_map(|(p, ix)| Some((&**p, index.files[&**p].symbols.get(*ix as usize)?)))
        .filter(|(_, s)| s.parent.is_none() && (!spread || s.kind.is_type() && s.kind != Kind::Impl))
        .map(|(p, _)| p.to_string())
        .collect();
    out.dedup();
    if spread && !out.iter().any(|p| p == path) {
        return Vec::new();
    }
    out.retain(|p| p != path);
    out
}

/// Whether what `site` imports is one of `namesakes` and not `decl`: each import goes to the file
/// whose path spells the most of it, so `@app/api/user/user.service` is the server's.
fn means_another(
    index: &Index,
    imports: &[super::index::Shared],
    site: &str,
    decl: &str,
    namesakes: &[String],
) -> bool {
    if site == decl || namesakes.iter().any(|n| n == site) {
        return false;
    }
    let spelled = |path: &str, import: &super::index::Shared| {
        if !index.imports_file(std::slice::from_ref(import), site, path) {
            return 0;
        }
        let segments: Vec<&str> = path.split('/').collect();
        import
            .split(|c: char| !(c.is_alphanumeric() || "_./:@-$#~".contains(c)))
            .map(|word| {
                let mut from = 0;
                word.split(['/', ':'])
                    .filter(|s| {
                        let fits = |p: &&str| p == s || p.rsplit_once('.').is_some_and(|(p, _)| p == *s);
                        let at = segments[from..].iter().position(fits);
                        from += at.map_or(0, |at| at + 1);
                        at.is_some()
                    })
                    .count()
            })
            .max()
            .unwrap_or(0)
            + 1
    };
    let mut another = false;
    for import in imports {
        let ours = spelled(decl, import);
        let theirs = namesakes.iter().map(|n| spelled(n, import)).max().unwrap_or(0);
        if ours > 0 && ours >= theirs {
            return false;
        }
        another |= theirs > ours;
    }
    another
}

/// Whether no use of `name` on `line` can be the declaration walked, in a language whose methods
/// need a receiver (`[conventions] methods_need_receiver`): a method is never called bare
/// (`settle(load)` names a local), nor a free function after a `.`, and neither is the module of a path.
fn never_this(file: &File, line: u32, name: &str, method: bool) -> bool {
    let facts = &file.facts;
    if file.lines.get(line as usize - 1).is_some_and(|text| only_a_module(text, name)) {
        return true;
    }
    // A name used as a type, or some way a line does not say, is no call.
    let uses: Vec<Option<&Receiver>> = facts
        .at(line, name)
        .filter(|r| !matches!(r.role, Role::Type | Role::Other))
        .map(|r| r.receiver.as_ref())
        .collect();
    let local = facts.locals.iter().any(|l| l.line == line && l.name == name);
    if method {
        (local || !uses.is_empty()) && uses.iter().all(Option::is_none)
    } else {
        !uses.is_empty() && uses.iter().all(|r| r.is_some_and(|r| !matches!(r, Receiver::Path(_))))
    }
}

/// Whether every `name` in `text` is a module on the way to something in it: `read` in
/// `read::home(s)`, which is no use of a method or a field called `read`.
fn only_a_module(text: &str, name: &str) -> bool {
    let mut rest = text;
    let mut found = false;
    while let Some(at) = find_word(rest, name) {
        rest = &rest[at + name.len()..];
        if !rest.starts_with("::") || rest.starts_with("::<") {
            return false;
        }
        found = true;
    }
    found
}

/// Whether one of `site`'s imports names the file `decl` (`index::imports_file`).
fn imports_file(index: &Index, site: &str, decl: &str) -> bool {
    index.imports_file(index.files.get(site).map(|e| e.imports.as_slice()).unwrap_or_default(), site, decl)
}

/// Whether `site` can name what `decl` declares without a name match standing in for it: the same
/// file, the same folder (a Java or Kotlin package needs no import), or a file `site` imports.
fn visible(index: &Index, site: &str, decl: &str) -> bool {
    let folder = |p: &str| p.rsplit_once('/').map_or("", |(d, _)| d).to_string();
    site == decl || !needs_import(site) && folder(site) == folder(decl) || imports_file(index, site, decl)
}

/// A bare call (`continueMerge(options)`, no receiver) to a name this file declares at its top
/// level is that declaration: typed when it is the one being walked, and not this one at all
/// when the walk is elsewhere — the file's own `continueMerge` shadows `GitVCS.continueMerge`.
/// `None` when the call has a receiver or the file declares no such name.
fn shadowed(file: &File, line: u32, name: &str, same_file: bool) -> Option<Option<Evidence>> {
    // `act::act()` beside `mod act;` is a function in the module, which nothing calls by itself.
    let own = |s: &Symbol| s.name == name && s.parent.is_none() && s.kind != Kind::Module;
    // Every bare use on the line: `typeof continueMerge` and `continueMerge(` alike.
    (bare_on(file, line, name) && file.symbols.iter().any(own)).then(|| same_file.then_some(Evidence::Typed))
}

/// A call outside any declaration — module code, an inline handler starting on `from`: typed
/// when it is on one of the owners by name (`Monitor.sendStats`) or on a local or constant made
/// as one, or bare with the callee declared in this file.
fn bare_or_static(
    index: &Index,
    path: &str,
    file: &File,
    from: u32,
    line: u32,
    walked: &Walked,
    same_file: bool,
) -> Option<Evidence> {
    let name = walked.name;
    let text = file.lines.get(line as usize - 1).unwrap_or("");
    let Some(at) = find_word(text, name) else { return Some(Evidence::Name) };
    if let Some(known) = on_a_type(index, path, file, line, name) {
        return judge(index, path, walked, Some(known));
    }
    match through(file, line, name, at) {
        Through::Word(receiver) if walked.typed_as(&receiver) => Some(Evidence::Typed),
        Through::Word(receiver) if on_a_module(file, line, name, &receiver) => Some(Evidence::Name),
        Through::Word(receiver) => {
            let known = name_known(index, path, file, from, None, (line, at as u32), &receiver);
            judge(index, path, walked, known)
        }
        Through::Made(ty) => judge(index, path, walked, Some(made_known(index, path, file, line, name, ty))),
        Through::Own | Through::OwnField(_) => Some(Evidence::Name),
        // Bare, and this file declares the name at its top: it is that declaration — the one
        // walked if the walk is in this file, and another function otherwise.
        Through::Bare if file.symbols.iter().any(|s| s.name == name && s.parent.is_none()) => {
            same_file.then_some(Evidence::Typed)
        }
        Through::Bare => Some(Evidence::Name),
    }
}

/// The class `line` belongs to when it sits in that class's decorator, which the grammar puts
/// before the class (on its `export`): the first top-level class starting within a screen below.
fn decorated_class_at(file: &File, line: u32) -> Option<usize> {
    if let Some(ix) = symbols::at_line(file.symbols, line) {
        let mut at = Some(ix);
        while let Some(i) = at {
            if file.symbols[i].kind == Kind::Class {
                return Some(i);
            }
            at = file.symbols[i].parent;
        }
    }
    file.symbols
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            s.kind == Kind::Class && s.parent.is_none() && s.start > line && s.start - line <= 60
        })
        .min_by_key(|(_, s)| s.start)
        .map(|(ix, _)| ix)
}

/// A method, a function, or a constant spanning lines — `const Inner = memo(function …)`,
/// `const handler = async () => {…}` — which is a function written as a value.
fn is_callable(sym: &Symbol) -> bool {
    matches!(sym.kind, Kind::Method | Kind::Function)
        || (matches!(sym.kind, Kind::Constant | Kind::Field) && sym.end > sym.start)
}

/// A property spanning lines inside a type — SwiftUI's `var body: some View { … }`, a Kotlin
/// getter — is code its type runs, reached by reaching the type: its own name (`body`) is
/// written by every other view and says nothing.
fn is_computed_member(sym: &Symbol) -> bool {
    sym.kind == Kind::Field && sym.end > sym.start && sym.parent.is_some()
}

/// The innermost method or function around `line`, a closure a function declares as a local
/// (`const safeBeat = async () => …`) included; a call in a field initialiser has none.
fn enclosing_callable(symbols: &[Symbol], line: u32) -> Option<usize> {
    let mut at = symbols::at_line(symbols, line);
    while let Some(ix) = at {
        if is_callable(&symbols[ix]) {
            return Some(ix);
        }
        at = symbols[ix].parent;
    }
    None
}

/// The function a local is declared in: its parent, when that is code (a method, a function, a
/// closure). A local is seen only there, so a bare use of its name there is a use of it.
fn scope_of(symbols: &[Symbol], ix: usize) -> Option<usize> {
    symbols[ix].parent.filter(|&p| is_callable(&symbols[p]) && !matches!(symbols[ix].kind, Kind::Class))
}

/// Whether `name` on `line` is only ever what a static is called on: never the type made, named
/// as a type, handed on or used itself.
fn only_as_receiver(file: &File, line: u32, name: &str) -> bool {
    let facts = &file.facts;
    let on_it = |r: &&super::facts::Ref| matches!(&r.receiver, Some(Receiver::Name(n)) if n == name);
    let from = facts.refs.partition_point(|r| r.line < line);
    let here: Vec<&super::facts::Ref> = facts.refs[from..].iter().take_while(|r| r.line == line).collect();
    here.iter().any(on_it) && !here.iter().any(|r| r.name == name)
}

/// Whether `line` stores a new `class` on the class itself: `Class.instance = new Class()`,
/// `Class.list[id] = new Class()`, `Class.instance ??= new Class()`, in a static field of its own
/// written bare (`instance = new Db()` in Java's `getInstance`), or on `this` inside a static
/// method, where `this` is the class (JavaScript). A field each object has is not kept once:
/// `next = new Node(v)` makes a new one each time.
fn keeps_instance(file: &File, line: u32, class: &str) -> bool {
    let facts = &file.facts;
    let static_field = |name: &str| {
        file.symbols.iter().enumerate().any(|(ix, c)| {
            c.name == class
                && c.kind.is_type()
                && file.symbols.iter().any(|f| {
                    f.parent == Some(ix)
                        && f.name == name
                        && matches!(f.kind, Kind::Field | Kind::Constant)
                        && facts.is_static(&f.name, f.line)
                })
        })
    };
    let in_static = || {
        enclosing_callable(file.symbols, line).is_some_and(|m| {
            let m = &file.symbols[m];
            facts.is_static(&m.name, m.line)
        })
    };
    let from = facts.refs.partition_point(|r| r.line < line);
    facts.refs[from..].iter().take_while(|r| r.line == line).any(|r| {
        r.role == Role::Write
            && matches!(&r.value, Some(Receiver::Made(t)) if t == class)
            && match &r.receiver {
                Some(Receiver::Name(n)) => n == class,
                None => facts.local(&r.name, (r.line, r.column)).is_none() && static_field(&r.name),
                Some(Receiver::Own) => in_static(),
                _ => false,
            }
    })
}

/// The function a local sits in, through every closure between: `start` for `start.safeBeat`.
fn outer_function(symbols: &[Symbol], mut ix: usize) -> usize {
    for _ in 0..32 {
        let Some(scope) = scope_of(symbols, ix) else { break };
        ix = scope;
    }
    ix
}

/// Whether `name` is written on `line` bare, or first in a chain (`beat()`, `setTimeout(safeBeat)`,
/// `data.map(…)`): not after a member access, which would be another thing's.
fn bare_on(file: &File, line: u32, name: &str) -> bool {
    let Some(text) = file.lines.get(line as usize - 1) else { return false };
    let mut from = 0;
    while let Some(i) = find_word(&text[from..], name) {
        let at = from + i;
        if receiver(&file.conventions, text, at).is_none() {
            return true;
        }
        from = at + name.len();
    }
    false
}

/// Whether `name` at `site` is reached by a path (`worker::run`), and so never a member of anything.
fn by_path(files: &mut Files, site: &Mention, name: &str) -> bool {
    files
        .get(&site.path)
        .is_some_and(|f| matches!(f.facts.receiver(site.line, name), Some(Some(Receiver::Path(_)))))
}

/// Whether `name` on `line` is handed to a call as an argument (`setTimeout(fn, 10)`,
/// `list.map(this.render)`): the function runs where it is passed. A member handed on bare is not
/// counted: `isAfter(start)` hands on a local far more often than a method of the class.
fn passed_in(file: &File, line: u32, name: &str, member: bool) -> bool {
    let facts = &file.facts;
    facts.at(line, name).any(|r| r.role == Role::Pass && !(member && r.receiver.is_none()))
}

/// `receiver` for the name at byte `at` of `line`, where a line that opens with the accessor
/// (`    .userId()` under `svc`) continues the one above it: the receiver is that line's last word.
fn receiver_on(file: &File, line: u32, at: usize) -> Option<String> {
    let text = file.lines.get(line as usize - 1).unwrap_or("");
    let found = receiver(&file.conventions, text, at)?;
    // `?.` and `!!.` are `.` with a mark on the receiver.
    let lead = text[..at].trim().trim_start_matches(['?', '!']);
    let continued = file.conventions.member_access.iter().any(|op| lead == op);
    if !found.is_empty() || !continued {
        return Some(found);
    }
    let above =
        (1..line).rev().filter_map(|no| file.lines.get(no as usize - 1)).find(|l| !l.trim().is_empty())?;
    Some(last_word(above.trim_end()).to_string())
}

/// Whether the call on `line` is known to land on one of `owners`: a bare call inside one of
/// them, or a call on a field of the caller's class declared as one of them.
///
/// `None` when the call is known to land elsewhere: a bare `getUserId()` in a class that is not
/// one of `owners`, neither extends one nor sits inside one, is that class's own or its base's.
fn typed(
    index: &Index,
    path: &str,
    file: &File,
    caller: usize,
    line: u32,
    walked: &Walked,
) -> Option<Evidence> {
    let (name, owners) = (walked.name, walked.owners);
    let text = file.lines.get(line as usize - 1).unwrap_or("");
    // A closure's calls are its function's, in that function's class.
    let caller = outer_function(file.symbols, caller);
    let class = file.symbols[caller].parent.map(|p| &file.symbols[p]);
    let Some(at) = find_word(text, name) else { return Some(Evidence::Name) };
    if let Some(known) = on_a_type(index, path, file, line, name) {
        return judge(index, path, walked, Some(known));
    }
    let receiver = match through(file, line, name, at) {
        // `total(lines)`, `new Foo()` or `Foo x`: bare, so it is the enclosing class's own.
        Through::Bare if owners.iter().any(|o| o == name) => return Some(Evidence::Typed),
        Through::Bare | Through::Own => return bare_member(index, path, file, caller, walked),
        // `new J1().run()`: the object made is the receiver's type.
        Through::Made(ty) => {
            return judge(index, path, walked, Some(made_known(index, path, file, line, name, ty)));
        }
        Through::OwnField(field) => {
            let known = class.and_then(|c| field_known(index, path, file, c, &field));
            return judge(index, path, walked, known.filter(|k| a_type(file, &k.name)));
        }
        Through::Word(word) => word,
    };
    let receiver = receiver.as_str();
    let is_local = file.facts.local(receiver, (line, at as u32)).is_some_and(|l| l.ty.is_some());
    if !is_local && file.conventions.self_words.iter().any(|w| w == receiver) {
        return bare_member(index, path, file, caller, walked);
    }
    // A static call: `OrderService.total(...)`.
    if walked.typed_as(receiver) {
        return Some(if another_of_name(index, path, walked, receiver) {
            Evidence::Name
        } else {
            Evidence::Typed
        });
    }
    if on_a_module(file, line, name, receiver) {
        return Some(Evidence::Name);
    }
    let start = file.symbols[caller].start;
    judge(index, path, walked, name_known(index, path, file, start, class, (line, at as u32), receiver))
}

/// Whether the `on` in front of `name` is a module, never the local or the field of that name: a
/// path's word (`branch::plan(…)`), or what a type is written behind (`held: held::Held`).
fn on_a_module(file: &File, line: u32, name: &str, on: &str) -> bool {
    let facts = &file.facts;
    let mut uses = facts.at(line, name).peekable();
    let of_a_type = uses.peek().is_some() && uses.all(|r| r.role == Role::Type);
    (of_a_type || matches!(facts.receiver(line, name), Some(Some(Receiver::Path(_))))) && !a_type(file, on)
}

/// The class whose code `line` is in.
fn class_at<'f>(file: &'f File, line: u32) -> Option<&'f Symbol> {
    let ix = outer_function(file.symbols, enclosing_callable(file.symbols, line)?);
    file.symbols[ix].parent.map(|p| &file.symbols[p])
}

/// The type that the use of `name` on `line` is written behind (`fold::Plan::of`), where the file says which.
fn on_a_type(index: &Index, path: &str, file: &File, line: u32, name: &str) -> Option<Known> {
    let Some(Some(Receiver::Path(on))) = file.facts.receiver(line, name) else { return None };
    let (module, ty) = by_module(on);
    let known = Known::written(index, path, module, ty);
    (needs_import(path) && a_type(file, ty) && known.home.is_some()).then_some(known)
}

/// The type `ty` of the object that `name` on `line` is called on: made there, or what a call returns.
fn made_known(index: &Index, path: &str, file: &File, line: u32, name: &str, ty: String) -> Known {
    match file.facts.at(line, name).find_map(|r| r.home.clone()) {
        Some(home) => Known { name: ty, home: Some(home) },
        None => Known::written(index, path, None, &ty),
    }
}

/// The type of what `receiver` names at `place` (`receiver_type`).
fn name_known(
    index: &Index,
    path: &str,
    file: &File,
    from: u32,
    class: Option<&Symbol>,
    place: Place,
    receiver: &str,
) -> Option<Known> {
    let name = receiver_type(file, from, class, place, receiver)?;
    let local = file.facts.local(receiver, place).filter(|l| l.ty.as_ref() == Some(&name));
    if let Some(home) = local.and_then(|l| l.home.clone()) {
        return Some(Known { name, home: Some(home) });
    }
    Some(Known::written(index, path, local.and_then(|l| l.module.as_deref()), &name))
}

/// The type of the field `name` of `class`.
fn field_known(index: &Index, path: &str, file: &File, class: &Symbol, name: &str) -> Option<Known> {
    let ty = field_type(file, class, name)?;
    let module = file.facts.holds(&class.name, name).and_then(|h| by_module(&h.ty).0);
    Some(Known::written(index, path, module, &ty))
}

/// The file declaring the type `name` that `site` writes behind `module`.
fn home_behind(index: &Index, site: &str, module: Option<&str>, name: &str) -> Option<String> {
    meant_by(index, &types_of(index, name), site, Some(module?))
}

/// The type `receiver` is given where the code before `place` makes it: a local read up from its
/// line to `from` (`new T(…)`, `T.make(…)`, `x: T = …`), a field of `class`, or a constant at the
/// top of the file (`const server = UptimeKumaServer.getInstance()`).
fn receiver_type(
    file: &File,
    from: u32,
    class: Option<&Symbol>,
    place: Place,
    receiver: &str,
) -> Option<String> {
    // Taken out of something, it is what that holds (`Files::settle`), and no other line says so.
    if file.facts.local(receiver, place).is_some_and(|l| l.part.is_some() && l.ty.is_none()) {
        return None;
    }
    // A local the file's facts type (`Svc x`, `x: Svc`, `x = new Svc()`), else as read up the lines.
    let local = file.facts.local(receiver, place).and_then(|l| {
        l.ty.clone().or_else(|| match &l.value {
            Some(Receiver::Made(t)) => Some(t.clone()),
            _ => None,
        })
    });
    local
        .or_else(|| local_type(file, from, place.0, receiver))
        .or_else(|| class.and_then(|c| field_type(file, c, receiver)))
        .or_else(|| {
            let top = file.symbols.iter().find(|s| {
                s.parent.is_none() && s.name == receiver && matches!(s.kind, Kind::Constant | Kind::Field)
            })?;
            local_type(file, top.line, top.line + 1, receiver)
        })
        .filter(|ty| a_type(file, ty))
}

/// Whether `ty` reads as a type: a capitalised name. A modifier read in its place (`private
/// readonly svc = inject(Svc)`) or a generic's `T` says nothing of what the receiver is.
fn a_type(file: &File, ty: &str) -> bool {
    ty.chars().count() > 1
        && (!file.conventions.types_capitalised || ty.chars().next().is_some_and(char::is_uppercase))
}

/// What a use of a name is reached through.
enum Through {
    Bare,
    /// The object the code runs on (`this.total()`).
    Own,
    /// An object made there (`new J1().run()`): its type.
    Made(String),
    /// A field of the object the code runs on (`this.svc.total()`).
    OwnField(String),
    /// The word before the member access (`svc.total()`, `Svc.make()`), empty for an expression.
    Word(String),
}

/// What the use of `name` on `line` (at byte `at` of it) is reached through: as the file's facts
/// say, else as the line reads, for a language without `refs.scm`.
fn through(file: &File, line: u32, name: &str, at: usize) -> Through {
    if let Some(found) = file.facts.receiver(line, name) {
        return match found {
            None => Through::Bare,
            Some(Receiver::Own) => Through::Own,
            Some(Receiver::Made(ty)) => Through::Made(ty.clone()),
            Some(Receiver::OwnField(f)) => Through::OwnField(f.clone()),
            Some(Receiver::Name(w) | Receiver::Path(w)) => Through::Word(w.clone()),
            Some(Receiver::Result(_) | Receiver::Field { .. } | Receiver::Expr) => {
                Through::Word(String::new())
            }
        };
    }
    match receiver_on(file, line, at) {
        None => Through::Bare,
        Some(w) if file.conventions.self_words.contains(&w) => Through::Own,
        Some(w) => Through::Word(w),
    }
}

/// A call on a receiver of type `known`, judged against the walked declaration: `None` when it
/// is known to land on another type's.
fn judge(index: &Index, path: &str, walked: &Walked, known: Option<Known>) -> Option<Evidence> {
    let (name, owners) = (walked.name, walked.owners);
    let (known, home) = known.map_or((None, None), |k| (Some(k.name), k.home));
    match known {
        // The one type of the name that is meant, or another.
        Some(ty) if home.is_some() && walked.class == Some(&ty) && walked.typed_as(&ty) => {
            match home_of_class(index, walked.path, &ty) {
                Some(mine) if home.as_ref() == Some(&mine) => Some(Evidence::Typed),
                Some(_) => None,
                None => Some(Evidence::Name),
            }
        }
        // A library's type, though the repository has one of the name.
        Some(ty) if home.as_deref() == Some(OUTSIDE) && !owners.contains(&ty) => None,
        Some(ty) if walked.typed_as(&ty) => {
            Some(if another_of_name(index, path, walked, &ty) { Evidence::Name } else { Evidence::Typed })
        }
        // Typed as another type that declares the name itself: it is that type's method
        // (`loanReadPlatformService.getResolvedLoanId` is not a new resolver's of the same name).
        Some(ty) if declares_seen(index, path, &ty, name) => None,
        // A type the repository extends one of the owners from, and does not override in.
        Some(ty) if extends_any(index, &ty, owners, walked.plugged) => Some(Evidence::Typed),
        // A type the repository does not declare is a library's (`builder.create()` on a
        // `GsonBuilder`), and a library's type is not one of the repository's own.
        Some(ty) if !declares_type(index, &ty) => None,
        _ => Some(Evidence::Name),
    }
}

/// Whether the repository declares a type called `ty`.
fn declares_type(index: &Index, ty: &str) -> bool {
    super::impact::declarations(index, ty).iter().any(|(_, d, _)| d.kind.is_type())
}

/// Whether a type called `ty` extends one of `owners` not `plugged`, through its bases in the
/// index, a few levels up.
fn extends_any(index: &Index, ty: &str, owners: &BTreeSet<String>, plugged: &BTreeSet<String>) -> bool {
    let mut at = vec![ty.to_string()];
    let mut seen = BTreeSet::new();
    for _ in 0..5 {
        let mut next = Vec::new();
        for t in &at {
            for (_, d, _) in super::impact::declarations(index, t) {
                for b in d.bases.iter().flatten() {
                    if owners.contains(b) && !plugged.contains(b) {
                        return true;
                    }
                    if seen.insert(b.clone()) {
                        next.push(b.clone());
                    }
                }
            }
        }
        if next.is_empty() {
            return false;
        }
        at = next;
    }
    false
}

/// A call with no receiver (or `this.` / `super.`) from inside `caller`: typed when it is inside
/// one of `owners` or a class that names one as a base; `None` only on positive evidence that it
/// is another declaration — the caller's class declares the name itself, or a base the index
/// holds does (a walked member only). Anything else stays a name match: no language's scoping
/// (Kotlin's `with`, Ruby's `instance_eval`, a base written in a syntax `supertypes` does not
/// read) is assumed here.
///
/// A class is one of `owners` by its name, and two packages can each declare one of a name: a
/// class of the walked one's name in another file that declares the name itself is that other
/// class, with its own method (social-app's two `MetricsClient`s, each with a `start`).
fn bare_member(index: &Index, path: &str, file: &File, caller: usize, walked: &Walked) -> Option<Evidence> {
    let (name, owners, member) = (walked.name, walked.owners, walked.member);
    let mut at = file.symbols[caller].parent;
    while let Some(c) = at {
        let cls = &file.symbols[c];
        at = cls.parent;
        if !cls.kind.has_bases() {
            continue;
        }
        // Its own `getUserId` shadows whatever it extends.
        let own =
            member && file.symbols.iter().any(|s| s.parent == Some(c) && s.name == name && is_callable(s));
        if owners.contains(&cls.name) {
            if own && path != walked.path && walked.class == Some(cls.name.as_str()) {
                return None;
            }
            return Some(Evidence::Typed);
        }
        if own {
            return None;
        }
        let bases = supertypes(file, cls);
        if bases.iter().any(|b| walked.typed_as(b)) {
            return Some(Evidence::Typed);
        }
        if member && bases.iter().any(|b| declares_seen(index, path, b, name)) {
            return None;
        }
    }
    Some(Evidence::Name)
}

/// Whether `ty`, the walked member's class by name, may be another class of that name where
/// `site` writes it: the repository declares more than one type so called, and `site` cannot see
/// the walked one's file (`visible`). Then the name is all that matches.
fn another_of_name(index: &Index, site: &str, walked: &Walked, ty: &str) -> bool {
    walked.class == Some(ty) && !visible(index, site, walked.path) && types_named(index, ty) > 1
}

/// The type a local `name` is given where the caller makes it, reading up from `line` to
/// `from`, the caller's first: a type written on it (`let c: UptimeCalculator`, `UptimeCalculator c =`),
/// a construction (`new UptimeCalculator(…)`), or a static factory on a class
/// (`await UptimeCalculator.getUptimeCalculator(id)`) — the factory's class, which a factory
/// on it returns far more often than not, and which a name match would have had no better
/// word for.
fn local_type(file: &File, from: u32, line: u32, name: &str) -> Option<String> {
    let ident = |s: &str| -> String { s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect() };
    let upper = |s: &str| s.chars().next().is_some_and(char::is_uppercase);
    for no in (from..line).rev() {
        let text = file.lines.get(no as usize - 1)?;
        let Some(at) = find_word(text, name) else { continue };
        let after = text[at + name.len()..].trim_start();
        // `name: Type` (TS, Kotlin, Swift) — the annotation is the answer.
        if let Some(rest) = after.strip_prefix(':') {
            let ty = ident(rest.trim_start());
            if upper(&ty) {
                return Some(ty);
            }
        }
        // `Type name = …` (Java, C#): the word before the name.
        let word = last_word(text[..at].trim_end());
        if upper(word) && !matches!(word, "Var" | "Let" | "Const") {
            return Some(word.to_string());
        }
        // `name = new Type(…)`, `name = await Type.make(…)`, `name = Type.make(…)`.
        let Some(rhs) = after.strip_prefix('=').filter(|r| !r.starts_with('=')) else { continue };
        let rhs = rhs.trim_start();
        let rhs = rhs.strip_prefix("await ").unwrap_or(rhs).trim_start();
        let rhs = rhs.strip_prefix("try ").unwrap_or(rhs).trim_start();
        let rhs = rhs.strip_prefix("new ").unwrap_or(rhs);
        let ty = ident(rhs);
        if upper(&ty) && matches!(rhs[ty.len()..].chars().next(), Some('(' | '.' | '<' | ':')) {
            return Some(ty);
        }
        // Declared from something else (`const x = make()`): what it is cannot be read here. Only
        // assigned again (`loan = loan.withClient(c)`), it is what its declaration above says.
        if !word.is_empty() {
            return None;
        }
    }
    None
}

/// The declared type of field `name` in `class`, read off its declaration line: the word
/// before the name, generics dropped (`private final OrderService orderService;`). The field
/// may sit in another part of the same type in this file — Rust's `struct Api` for a method of
/// `impl Api`, a Swift `extension` — so every declaration of that name is looked in.
fn field_type(file: &File, class: &Symbol, name: &str) -> Option<String> {
    let held = file.facts.holds(&class.name, name).map(|h| by_module(&h.ty).1);
    if let Some(ty) = held.filter(|ty| !ty.is_empty()) {
        return Some(ty.to_string());
    }
    let parts: Vec<&Symbol> =
        file.symbols.iter().filter(|s| s.name == class.name && s.kind.has_bases()).collect();
    let field = file.symbols.iter().find(|s| {
        s.kind == Kind::Field && s.name == name && parts.iter().any(|c| c.start <= s.line && s.line <= c.end)
    });
    let Some(field) = field else { return parameter_field_type(file, &parts, name) };
    let text = file.lines.get(field.line as usize - 1)?;
    let at = find_word(text, name)?;
    // `name: Type` — Swift, Kotlin, TypeScript — names the type after it.
    if let Some(after) = text[at + name.len()..].trim_start().strip_prefix(':') {
        let ty: String = after
            .trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.')
            .collect();
        let ty = ty.rsplit('.').next().unwrap_or(&ty).to_string();
        if !ty.is_empty() {
            return Some(ty);
        }
    }
    // `var client = InstanceSocialClient()`, `x = new Client(…)`: the type it starts as.
    if let Some(value) =
        text[at + name.len()..].trim_start().strip_prefix('=').filter(|v| !v.starts_with('='))
    {
        let value = value.trim_start();
        let value = value.strip_prefix("new ").unwrap_or(value);
        let ty: String = value.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if ty.starts_with(char::is_uppercase) && value[ty.len()..].starts_with(['(', '<']) {
            return Some(ty);
        }
    }
    let before = text[..at].trim_end();
    let ty = last_word(strip_generics(before));
    (!ty.is_empty()).then(|| ty.to_string())
}

/// A field declared in a constructor's parameters (`constructor(private readonly svc: Svc)`):
/// the type written after its name in the header of the class's `constructor`.
fn parameter_field_type(file: &File, parts: &[&Symbol], name: &str) -> Option<String> {
    let ctor = file.symbols.iter().find(|s| {
        s.name == "constructor"
            && matches!(s.kind, Kind::Method | Kind::Function)
            && parts.iter().any(|c| c.start <= s.line && s.line <= c.end)
    })?;
    let (body, col) = ctor.body?;
    (ctor.line..=body).find_map(|no| {
        let text = file.lines.get(no as usize - 1)?;
        let text = if no == body { text.get(..col as usize).unwrap_or(text) } else { text };
        let at = find_word(text, name)?;
        let ty: String = text[at + name.len()..]
            .trim_start()
            .strip_prefix(':')?
            .trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        (!ty.is_empty()).then_some(ty)
    })
}

fn strip_generics(s: &str) -> &str {
    if !s.ends_with('>') {
        return s;
    }
    let mut depth = 0;
    for (i, c) in s.char_indices().rev() {
        match c {
            '>' => depth += 1,
            '<' => {
                depth -= 1;
                if depth == 0 {
                    return s[..i].trim_end();
                }
            }
            _ => {}
        }
    }
    s
}

/// What `class` declares it implements or extends: the language pack's `@base` captures. A pack
/// that names no bases falls back to reading `extends` / `implements` off the header up to `{`.
fn supertypes(file: &File, class: &Symbol) -> Vec<String> {
    if let Some(bases) = &class.bases {
        return bases.clone();
    }
    if let Some(bases) = header_bases(file, class) {
        return bases;
    }
    let mut header = String::new();
    for no in class.line..=class.end {
        let Some(line) = file.lines.get(no as usize - 1) else { break };
        match line.find('{') {
            Some(at) => {
                header.push_str(&line[..at]);
                break;
            }
            None => {
                header.push_str(line);
                header.push(' ');
            }
        }
    }
    let mut out = Vec::new();
    let mut words =
        header.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '<' || c == '>' || c == '.'));
    let mut taking = false;
    for w in words.by_ref() {
        match w {
            "implements" | "extends" => taking = true,
            "" => {}
            _ if taking => {
                let bare = w.split('<').next().unwrap_or(w);
                let bare = bare.rsplit('.').next().unwrap_or(bare);
                if !bare.is_empty() && bare.chars().next().is_some_and(char::is_uppercase) {
                    out.push(bare.to_string());
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether a type called `ty` that `site` can see declares `method`: ruling a call out on a
/// declaration takes the one the caller means, not another module's type of the same name. A
/// name the repository declares once is that one.
fn declares_seen(index: &Index, site: &str, ty: &str, method: &str) -> bool {
    let found = declared_in(index, ty, method);
    if found.is_empty() {
        return false;
    }
    types_named(index, ty) <= 1 || found.iter().any(|(path, _)| visible(index, site, path))
}

/// A pack that names no bases, read from the header the tree bounds: what is written between
/// the type's name and its body — Python's `(Base, Mixin)`, Ruby's `< Base`, C++'s `: public
/// Base` — is its bases, a capitalised name at a time (`metaclass=ABCMeta`, a keyword argument,
/// is not one). `None` when the tree gave no body, or the header says `extends` / `implements`
/// and the reader after this one knows it better.
fn header_bases(file: &File, class: &Symbol) -> Option<Vec<String>> {
    let (line, col) = class.body?;
    let mut header = String::new();
    for no in class.line..=line {
        let text = file.lines.get(no as usize - 1)?;
        let text = if no == line { text.get(..col as usize).unwrap_or(text) } else { text };
        header.push_str(text);
        header.push(' ');
    }
    let at = find_word(&header, &class.name)?;
    let rest = &header[at + class.name.len()..];
    if find_word(rest, "extends").is_some() || find_word(rest, "implements").is_some() {
        return None;
    }
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut prev = ' ';
    let mut word = String::new();
    for c in rest.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        // A generic's bracket touches its name (`Base<T>`); Ruby's `< Base` is spaced.
        let opens = !word.is_empty();
        if !word.is_empty() {
            // Not a generic's argument (`Base<T>`'s `T`), not a keyword argument's value.
            let base = depth == 0 && prev != '=' && word.chars().next().is_some_and(char::is_uppercase);
            if base && !out.contains(&word) {
                out.push(word.clone());
            }
            word.clear();
        }
        match c {
            '<' | '[' if opens => depth += 1,
            '>' | ']' if depth > 0 => depth -= 1,
            _ => {}
        }
        if !c.is_whitespace() {
            prev = c;
        }
    }
    Some(out)
}

/// `method` declared directly inside a class or interface called `owner`, anywhere indexed.
fn declared_in(index: &Index, owner: &str, method: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    for (path, ix) in index.declared(method) {
        let Some(entry) = index.files.get(&**path) else { continue };
        let sym = &entry.symbols[*ix as usize];
        if sym.parent.is_some_and(|p| entry.symbols[p].name == owner)
            && matches!(sym.kind, Kind::Method | Kind::Function)
        {
            out.push((path.to_string(), *ix as usize));
        }
    }
    out
}

/// The front door `node` is, by the framework packs' queries: a match whose `@name` is this
/// declaration's name, written on the line its name is.
fn door_of(files: &mut Files, node: &Node) -> Option<DoorMatch> {
    let index = files.index;
    let file = files.get(&node.path)?;
    let sym = &file.symbols[node.ix];
    if !matches!(sym.kind, Kind::Method | Kind::Function) {
        return None;
    }
    let found = file.doors.iter().find(|d| {
        d.kind != "component" && !d.name.is_empty() && d.name == sym.name && d.name_line == sym.line
    });
    if let Some(found) = found {
        return Some(found.clone());
    }
    // A route a spec declares (`operationId: listOwners`), handled by the method of that name
    // in a class that implements what the spec's generator writes: a base the repository does
    // not declare, since it is generated at build time.
    let (name, parent) = (sym.name.clone(), sym.parent?);
    let op = files.operations.get(&name)?.first()?.clone();
    let file = files.get(&node.path)?;
    let sym = &file.symbols[node.ix];
    let generated = supertypes(file, &file.symbols[parent]).iter().any(|b| !declares_type(index, b));
    if !generated {
        return None;
    }
    Some(DoorMatch {
        kind: op.kind.clone(),
        name: sym.name.clone(),
        name_line: sym.line,
        start: sym.start,
        end: sym.end,
        head: sym.start,
        verb: Some(op.verb.clone()),
        path: Some(op.path.clone()),
        route_read: true,
        within: None,
        framework: op.framework.clone(),
        template: None,
    })
}

fn door(files: &mut Files, node: &Node, found: DoorMatch, came_from: &CameFrom) -> Door {
    let file = files.get(&node.path).expect("read to find the door");
    let sym = file.symbols[node.ix].clone();
    let mut label = label_of(&found, &file.prefixes, sym.line, Some(&sym.name));
    // A job or listener its pack names by its method alone is named by its class where the class
    // holds no other door of that kind: twenty's `@Process` jobs were 27 rows of `job handle`.
    let by_method = found.path.is_none()
        && found.template.is_none()
        && !matches!(
            found.kind.as_str(),
            "route" | "graphql" | "page" | "app" | "screen" | "ipc" | "component"
        );
    if by_method
        && let Some(cls) = sym.parent.map(|p| &file.symbols[p]).filter(|c| c.kind.has_bases())
        && file
            .doors
            .iter()
            .filter(|d| {
                d.kind == found.kind
                    && !d.name.is_empty()
                    && cls.start <= d.name_line
                    && d.name_line <= cls.end
            })
            .count()
            == 1
    {
        label = format!("{} {}", found.kind, cls.name);
    }

    let chain = read_back(files, came_from, (node.path.clone(), node.ix));
    made(&found, label, sym.line, chain)
}

/// Each door's label template from its pack, and — for a pack whose routes are files — the
/// path its file's name says, where the query captured none.
fn templated(doors: &mut [DoorMatch], frameworks: &Frameworks, path: &str) {
    for d in doors {
        d.template = frameworks.label_for(&d.framework, &d.kind).map(str::to_string);
        if d.path.is_none()
            && let Some(rule) = frameworks
                .applied
                .iter()
                .find(|a| a.framework.manifest.name == d.framework)
                .and_then(|a| a.framework.manifest.file_routes.as_ref())
        {
            d.path = super::framework::route_from_file(path, rule);
        }
    }
}

/// The client operations selecting `field`, found by text in the rule's documents, and every
/// place outside generated files that uses a name codegen made of each.
/// `hits` are the lines that hold `field` as a word, from the one `git grep` every door shares.
fn clients(
    index: &Index,
    root: &Path,
    field: &str,
    hits: &[(String, u32, String)],
    rule: &ClientRule,
) -> Vec<Client> {
    let matcher = |globs: &[String]| {
        let mut b = globset::GlobSetBuilder::new();
        for g in globs {
            if let Ok(g) = globset::Glob::new(g) {
                b.add(g);
            }
        }
        b.build().ok()
    };
    let (Some(docs), Some(skip)) = (matcher(&rule.documents), matcher(&rule.exclude)) else {
        return Vec::new();
    };
    let mut ops: BTreeMap<String, (String, u32)> = BTreeMap::new();
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (path, line, text) in hits {
        let (path, line) = (path.clone(), *line);
        if !docs.is_match(&path) || skip.is_match(&path) {
            continue;
        }
        // A selection opens its line: `inviteHash`, `inviteHash {`, `alias: inviteHash(…)`.
        // `$inviteHash` and `inviteHash: $x` are a variable and an argument, not the field.
        let t = text.trim_start();
        let t = match t.split_once(':') {
            Some((alias, rest))
                if !alias.contains(['(', ' ', '$']) && rest.trim_start().starts_with(field) =>
            {
                rest.trim_start()
            }
            _ => t,
        };
        let opens = t.starts_with(field)
            && !t[field.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == ':');
        if !opens {
            continue;
        }
        let lines = lines_of(&mut texts, root, &path);
        if let Some((kw, name, no)) = op_above(lines, line, &rule.operations) {
            ops.entry(format!("{kw} {name}")).or_insert((path.clone(), no));
        }
    }
    // A fragment is selected by the operations its variable is spread into (`${USER_FRAGMENT}`),
    // and fragments nest: follow each to the operations, a few levels at most.
    let mut queue: Vec<(String, String, u32, usize)> = ops
        .iter()
        .filter(|(op, _)| op.starts_with("fragment "))
        .map(|(op, (path, line))| (op.clone(), path.clone(), *line, 0))
        .collect();
    let mut seen: BTreeSet<String> = queue.iter().map(|q| q.0.clone()).collect();
    while let Some((_, path, line, depth)) = queue.pop() {
        if depth >= 3 {
            continue;
        }
        let Some(entry) = index.files.get(&path) else { continue };
        let Some(ix) = symbols::at_line(&entry.symbols, line) else { continue };
        let holder = symbols::qualified(&entry.symbols, ix);
        let holder = holder.rsplit('.').next().unwrap_or(&holder).to_string();
        let found = index.mentions_of(root, std::slice::from_ref(&holder), &Shown::new());
        for m in found.found.values().flatten() {
            if matches!(m.shape, Shape::Declaration | Shape::Import)
                || skip.is_match(&m.path)
                || !docs.is_match(&m.path)
            {
                continue;
            }
            let lines = lines_of(&mut texts, root, &m.path);
            if let Some((kw, name, no)) = op_above(lines, m.line, &rule.operations) {
                let key = format!("{kw} {name}");
                if seen.insert(key.clone()) {
                    ops.entry(key.clone()).or_insert((m.path.clone(), no));
                    if kw == "fragment" {
                        queue.push((key, m.path.clone(), no, depth + 1));
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    for (operation, (path, line)) in ops {
        let op = operation.split_once(' ').map(|(_, n)| n).unwrap_or(&operation);
        let names: Vec<String> = rule.names.iter().map(|n| n.replace("{op}", op)).collect();
        let found = index.mentions_of(root, &names, &Shown::new());
        let mut users: Vec<Hop> = found
            .found
            .values()
            .flatten()
            .filter(|m| !skip.is_match(&m.path) && m.shape != Shape::Declaration && m.shape != Shape::Import)
            .map(|m| Hop {
                at: m.symbol.clone().unwrap_or_else(|| "(top level)".into()),
                path: m.path.clone(),
                line: m.line,
                evidence: Evidence::Name,
            })
            .collect();
        users.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        users.dedup_by(|a, b| a.path == b.path && a.at == b.at);
        // The next step up: a hook is used by a component, which is what a reviewer opens.
        let next: Vec<String> = users
            .iter()
            .filter_map(|u| u.at.split('.').next())
            .filter(|n| *n != "(top level)" && n.len() > 2)
            .map(str::to_string)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let found = index.mentions_of(root, &next, &Shown::new());
        let mut used_by: Vec<Hop> = found
            .found
            .values()
            .flatten()
            .filter(|m| {
                !skip.is_match(&m.path)
                    && matches!(m.shape, Shape::Call | Shape::Comparison | Shape::Other | Shape::Type)
                    && m.symbol.as_deref().is_some_and(|s| !next.iter().any(|n| s == n))
            })
            .map(|m| Hop {
                at: m.symbol.clone().unwrap_or_default(),
                path: m.path.clone(),
                line: m.line,
                evidence: Evidence::Name,
            })
            .collect();
        used_by.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        used_by.dedup_by(|a, b| a.path == b.path && a.at == b.at);
        out.push(Client { operation, path, line, users, used_by });
    }
    out
}

fn lines_of<'a>(texts: &'a mut BTreeMap<String, Vec<String>>, root: &Path, path: &str) -> &'a Vec<String> {
    texts.entry(path.to_string()).or_insert_with(|| {
        plain::source(&root.join(path)).unwrap_or_default().lines().map(str::to_string).collect()
    })
}

/// The operation a document line sits in: the nearest `query Name` / `fragment Name on T`
/// above it, not past the backtick that opens the template it is in.
fn op_above(lines: &[String], line: u32, operations: &[String]) -> Option<(String, String, u32)> {
    for no in (line.saturating_sub(400).max(1)..=line).rev() {
        let text = lines.get(no as usize - 1)?;
        let mut words = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty());
        if let (Some(kw), Some(name)) = (words.next(), words.next())
            && operations.iter().any(|o| o == kw)
            && name.chars().next().is_some_and(char::is_uppercase)
        {
            return Some((kw.to_string(), name.to_string(), no));
        }
        if no != line && text.contains('`') && !text.contains("${") {
            return None;
        }
    }
    None
}

/// One door per path, label and handler, where it was first found: a door registered twice, or
/// reached both as intended and through shared code, is one door, the intended one. Two handlers of one label in a file stay two. Every reader of the answer counts
/// the same doors — the card said "Show all 95" where the list had 90.
pub fn one_per_door(doors: Vec<Door>) -> Vec<Door> {
    let mut at: HashMap<(String, String, String), usize> = HashMap::new();
    let mut out: Vec<Door> = Vec::with_capacity(doors.len());
    for d in doors {
        let key = (d.path.clone(), d.label.clone(), d.at.clone());
        match at.get(&key) {
            Some(&i) if d.intended && !out[i].intended => out[i] = d,
            Some(_) => {}
            None => {
                at.insert(key, out.len());
                out.push(d);
            }
        }
    }
    out
}

/// Adds a door that is not there yet: the walk is breadth-first, so a door's first chain is its shortest.
fn add(doors: &mut Vec<Door>, d: Door) {
    if !doors.iter().any(|e| e.path == d.path && e.line == d.line) {
        doors.push(d);
    }
}

/// The chain from `key` back to the change, one hop per declaration the walk came through.
fn read_back(files: &mut Files, came_from: &CameFrom, mut key: (String, usize)) -> Vec<Hop> {
    let mut out = Vec::new();
    let line_of = |files: &mut Files, k: &(String, usize)| -> (String, u32) {
        files.get(&k.0).map(|f| (symbols::qualified(f.symbols, k.1), f.symbols[k.1].line)).unwrap_or_default()
    };
    let (at, line) = line_of(files, &key);
    out.push(Hop { at, path: key.0.clone(), line, evidence: Evidence::Typed });
    while let Some(Some((prev, hop))) = came_from.get(&key) {
        if let Some(last) = out.last_mut() {
            if hop.line > 0 {
                last.line = hop.line;
            }
            last.evidence = hop.evidence;
        }
        let (at, line) = line_of(files, prev);
        out.push(Hop { at, path: prev.0.clone(), line, evidence: Evidence::Typed });
        key = prev.clone();
        if out.len() > MAX_HOPS * 2 + 2 {
            break;
        }
    }
    out
}

/// A door registered by a call, as a reader sees it.
fn registered_door(files: &mut Files, path: &str, m: &DoorMatch, mut chain: Vec<Hop>) -> Door {
    let prefixes: Vec<Prefix> = files.get(path).map(|f| f.prefixes.clone()).unwrap_or_default();
    let label = page_in(path, label_of(m, &prefixes, m.start, None));
    if let Some(first) = chain.first_mut() {
        first.at = label.clone();
    }
    // A file registers many doors; one reached by the walk is collateral even when the
    // change edits the same file elsewhere. One whose span the change edits is listed by
    // `changed_registrations`, as intended.
    made(m, label, m.start, chain)
}

/// The door that `m` is, on `line` of the file its `chain` starts in and named for what the chain starts at, with
/// nothing known yet of what the change does to it.
fn made(m: &DoorMatch, label: String, line: u32, chain: Vec<Hop>) -> Door {
    let (at, path) = chain.first().map(|h| (h.at.clone(), h.path.clone())).unwrap_or_default();
    Door {
        label,
        at,
        path,
        line,
        framework: m.framework.clone(),
        kind: m.kind.clone(),
        intended: false,
        contract: Vec::new(),
        clients: Vec::new(),
        chain,
        state: State::Reached,
        not_read: route_unread(m),
        asks: None,
    }
}

/// Why a page's route is not read: its path is a name that holds one (`internalRoutes.accounts`),
/// so where it leads, and what it takes, is not compared across the change.
fn route_unread(m: &DoorMatch) -> Option<String> {
    (matches!(m.kind.as_str(), "page" | "screen") && !m.route_read)
        .then(|| "route not read: its path is a name, not written out".to_string())
}

/// A page in a lazily loaded routes file is under the route that loads it, which by convention
/// is the folder under `pages/`: `pages/accounts/accounts-page.routes.ts`'s `create` is
/// `/accounts/create`. A file outside `pages/` keeps its own path.
fn page_in(file: &str, label: String) -> String {
    let Some(rest) = label.strip_prefix("page ") else { return label };
    let Some((_, under)) = file.split_once("/pages/") else { return label };
    let Some((folder, _)) = under.rsplit_once('/') else { return label };
    let path = rest.trim_start_matches('/');
    if path.is_empty() { format!("page /{folder}") } else { format!("page /{folder}/{path}") }
}

/// `POST /v1/orders`, `query signUp`, `job nightly`: what a door is called, from its match and
/// the prefixes around it.
fn label_of(found: &DoorMatch, prefixes: &[Prefix], line: u32, name: Option<&str>) -> String {
    let name = name.unwrap_or(&found.name);
    if let Some(template) = &found.template {
        return fill(template, found, prefixes, line, name);
    }
    match found.kind.as_str() {
        "route" => {
            let verb = found.verb.as_deref().and_then(method_in).unwrap_or("ANY");
            let parts =
                around(prefixes, line).into_iter().map(|p| p.path.as_str()).chain(found.path.as_deref());
            format!("{verb} {}", join_route(parts))
        }
        "graphql" => {
            let op = found
                .verb
                .as_deref()
                .map(|v| v.trim_start_matches('@').to_lowercase())
                .unwrap_or_else(|| "field".into());
            let op = if op == "resolvefield" { "field".to_string() } else { op };
            format!("{op} {}", found.path.as_deref().unwrap_or(name))
        }
        // A page by its path: `page accounts`, `page internalRoutes.accounts` for a constant.
        "page" => {
            let path = found.path.as_deref().unwrap_or("");
            let path = path.strip_suffix(".path").unwrap_or(path);
            format!("page /{}", path.trim_start_matches('/'))
        }
        "app" => format!("app root {}", found.path.as_deref().unwrap_or(name)),
        "screen" => format!("screen {}", found.path.as_deref().unwrap_or(name)),
        // An IPC channel by its name: `ipc git.loadGitRepository`.
        "ipc" => format!("ipc {}", found.path.as_deref().unwrap_or(name)),
        kind => format!("{kind} {}", found.path.as_deref().filter(|_| name.is_empty()).unwrap_or(name)),
    }
}

/// The HTTP method a verb names: `GetMapping`, `post`, `RequestMethod.DELETE`.
fn method_in(verb: &str) -> Option<&'static str> {
    let up = verb.to_uppercase();
    ["GET", "POST", "PUT", "DELETE", "PATCH"].into_iter().find(|m| up.contains(m))
}

/// `/v3/catalog/search` out of its parts, each with or without its slashes; `/` for none.
fn join_route<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut joined = String::new();
    for part in parts {
        let part = part.trim_matches('/');
        if !part.is_empty() {
            joined.push('/');
            joined.push_str(part);
        }
    }
    if joined.is_empty() { "/".into() } else { joined }
}

/// A pack's label template filled in: `{method}` the HTTP method the verb names (or `ANY`),
/// `{verb}` and `{path}` as captured, `{route}` the path under every prefix around it (no
/// leading slash), `{name}` the declaration's name, `{kind}` the door's kind.
fn fill(template: &str, found: &DoorMatch, prefixes: &[Prefix], line: u32, name: &str) -> String {
    let verb = found.verb.as_deref().unwrap_or("");
    let parts = around(prefixes, line).into_iter().map(|p| p.path.as_str()).chain(found.path.as_deref());
    template
        .replace("{method}", method_in(verb).unwrap_or("ANY"))
        .replace("{verb}", verb)
        .replace("{path}", found.path.as_deref().unwrap_or(""))
        .replace("{route}", &join_route(parts)[1..])
        .replace("{name}", name)
        .replace("{kind}", &found.kind)
}

/// `file`'s two sides read once: the text of each and the doors and prefixes its queries find.
fn sided(
    files: &mut Files,
    git: &crate::git::Git,
    rev: Option<&str>,
    file: &crate::review::FileDiff,
) -> Option<std::rc::Rc<Sided>> {
    if let Some(s) = files.sided.get(&file.path) {
        return Some(s.clone());
    }
    let lang = Lang::of_path_in(files.root, &file.path)?;
    files.compiled(lang);
    let new_text = match file.status {
        crate::review::FileStatus::Deleted => String::new(),
        _ => git.show_file(rev, &file.path).unwrap_or_default(),
    };
    let new_lines: Vec<&str> = new_text.lines().collect();
    let old_text = file.old_side(&new_lines).join("\n");
    let queries = &files.queries[lang.name()];
    let new = doors_of(lang, &new_text, &queries.iter().collect::<Vec<_>>());
    let old = doors_of(lang, &old_text, &queries.iter().collect::<Vec<_>>());
    let s = std::rc::Rc::new(Sided { lang, old_text, new_text, old, new });
    files.sided.insert(file.path.clone(), s.clone());
    Some(s)
}

/// Doors registered by a call whose span a changed line falls in: on the new side the door
/// the change edits, on the old side one it removes when the new side no longer has it.
fn changed_registrations(
    files: &mut Files,
    git: &crate::git::Git,
    rev: Option<&str>,
    file: &crate::review::FileDiff,
) -> Vec<Door> {
    let Some(sided) = sided(files, git, rev, file) else { return Vec::new() };
    let ((mut new_doors, new_prefixes), (mut old_doors, old_prefixes)) =
        (sided.new.clone(), sided.old.clone());
    new_doors.retain(|d| files.frameworks.covers(&d.framework, &file.path));
    old_doors.retain(|d| files.frameworks.covers(&d.framework, &file.path));
    templated(&mut new_doors, files.frameworks, &file.path);
    templated(&mut old_doors, files.frameworks, file.old_path.as_deref().unwrap_or(&file.path));
    let mut out = Vec::new();
    let mut labels = BTreeSet::new();
    let registrations =
        |doors: &[DoorMatch]| doors.iter().filter(|d| d.name.is_empty()).cloned().collect::<Vec<_>>();
    let new_reg = registrations(&new_doors);
    let old_labels: BTreeSet<String> = registrations(&old_doors)
        .iter()
        .map(|d| page_in(&file.path, label_of(d, &old_prefixes, d.start, None)))
        .collect();
    for hunk in &file.hunks {
        for line in &hunk.lines {
            let (no, doors, prefixes, removed) = match line.kind {
                crate::review::LineKind::Added => (line.new_no, &new_reg, &new_prefixes, false),
                crate::review::LineKind::Removed => {
                    (line.old_no, &registrations(&old_doors), &old_prefixes, true)
                }
                crate::review::LineKind::Context => continue,
            };
            let Some(no) = no else { continue };
            // The innermost: a grammar may end one `case` where the next begins.
            let Some(m) = doors.iter().filter(|d| d.start <= no && no <= d.end).max_by_key(|d| d.start)
            else {
                continue;
            };
            let label = page_in(&file.path, label_of(m, prefixes, m.start, None));
            let still = new_reg
                .iter()
                .any(|d| page_in(&file.path, label_of(d, &new_prefixes, d.start, None)) == label);
            let gone = removed && !still;
            if !labels.insert(label.clone()) {
                continue;
            }
            let shown = if gone { format!("{label}{REMOVED}") } else { label.clone() };
            let state = if gone {
                State::Removed
            } else if old_labels.contains(&label) {
                State::Edited
            } else {
                State::New
            };
            let now = new_reg
                .iter()
                .find(|d| page_in(&file.path, label_of(d, &new_prefixes, d.start, None)) == label)
                .map_or(m.start, |d| d.start);
            // The line taken away is of the old side.
            let line = if removed && !gone { now } else { no };
            let chain = vec![Hop { at: label, path: file.path.clone(), line, evidence: Evidence::Typed }];
            let at = shown.clone();
            let line = if gone { m.start } else { now };
            out.push(Door { at, intended: true, state, ..made(m, shown, line, chain) });
        }
    }
    out
}

/// The types the change edits that `node`'s signature names, directly or as a field of a type it
/// names. The signature is read as text from the name to the body's `{` — the parameters and
/// the return type in every language this reads, and nothing of the body.
fn contract(files: &mut Files, index: &Index, node: &Node, touched: &[Touched]) -> Vec<Contract> {
    let changed: Vec<&Touched> = touched.iter().filter(|t| t.kind.is_type()).collect();
    let Some(file) = files.get(&node.path) else { return Vec::new() };
    let sym = file.symbols[node.ix].clone();
    let qualified = symbols::qualified(file.symbols, node.ix);
    let mut out = Vec::new();
    if let Some(own) = touched.iter().find(|t| t.qualified == qualified && t.path == node.path && t.signature)
    {
        out.push(Contract {
            ty: qualified.clone(),
            how: "signature".into(),
            via: None,
            extends: false,
            hunks: own.hunks.clone(),
        });
    }
    let words = signature_words(file, &sym);
    let mut seen = BTreeSet::new();
    // A type of that name the handler's file can see: another module's `Response` is not its.
    // Only a name the repository declares more than once needs telling apart: a Swift or C#
    // module sees all of its types without an import.
    let sees = |files: &mut Files, site: &str, lines: (u32, u32), ty: &str, at: &str| {
        let said = needs_import(site).then(|| files.get(site)).flatten().and_then(|file| {
            let texts = (lines.0..=lines.1).filter_map(|no| file.lines.get(no as usize - 1));
            any_is(
                texts
                    .flat_map(|l| written_ways(l, ty))
                    .map(|w| is_at(index, site, &w, Wanted::Types, at, ty)),
            )
        });
        said.unwrap_or_else(|| !files.ambiguous(ty) || visible(index, site, at))
    };
    let header = (sym.line, sym.body.map_or(sym.end.min(sym.line + 12), |(line, _)| line));
    for t in &changed {
        if words.contains(&t.name)
            && sees(files, &node.path, header, &t.name, &t.path)
            && seen.insert(t.name.clone())
        {
            out.push(Contract {
                ty: t.name.clone(),
                how: t.how.label().into(),
                via: None,
                extends: false,
                hunks: t.hunks.clone(),
            });
        }
    }
    // One field down: `CreateOrderRequest` names `Address`, and `Address` changed.
    for word in words.iter().filter(|w| w.chars().next().is_some_and(char::is_uppercase)) {
        for (path, decl, _) in super::impact::declarations(index, word) {
            if !decl.kind.is_type() || !sees(files, &node.path, header, word, path) {
                continue;
            }
            let path = path.to_string();
            let Some(f) = files.get(&path) else { continue };
            let Some((fields, bases)) = members_of(f, decl) else { continue };
            for t in &changed {
                let extends = bases.contains(&t.name);
                if t.name != *word
                    && (extends || fields.contains(&t.name))
                    && sees(files, &path, (decl.start, decl.end), &t.name, &t.path)
                    && seen.insert(t.name.clone())
                {
                    out.push(Contract {
                        ty: t.name.clone(),
                        how: t.how.label().into(),
                        via: Some(word.clone()),
                        extends,
                        hunks: t.hunks.clone(),
                    });
                }
            }
        }
    }
    out
}

/// What a type is made of, one level down: the identifiers its fields are declared with (the
/// declaration line, up to an initialiser's `=`), with those of its header that are not its
/// supertypes (a record's or a data class's parameters), and apart from that its supertypes.
/// Never a method's body: a local a method makes is not part of what the type carries.
fn members_of(file: &File, decl: &Symbol) -> Option<(BTreeSet<String>, BTreeSet<String>)> {
    let ix = file.symbols.iter().position(|s| s.name == decl.name && s.start == decl.start)?;
    let class = &file.symbols[ix];
    let bases: BTreeSet<String> = supertypes(file, class).into_iter().collect();
    let mut fields: BTreeSet<String> =
        signature_words(file, class).into_iter().filter(|w| !bases.contains(w)).collect();
    for s in file.symbols.iter().filter(|s| s.parent == Some(ix) && s.kind == Kind::Field) {
        let Some(line) = file.lines.get(s.line as usize - 1) else { continue };
        let cut = line.find(['=', '{', ';']).unwrap_or(line.len());
        fields.extend(idents(&line[..cut]));
    }
    Some((fields, bases))
}

/// The identifiers of a declaration's header: from its name's line to where the tree says its
/// body starts; with no body, to a `{` or `;`, at most a dozen lines.
fn signature_words(file: &File, sym: &Symbol) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    // The tree says where the body starts: everything from the name to there is the header.
    if let Some((line, col)) = sym.body {
        for no in sym.line..=line {
            let Some(text) = file.lines.get(no as usize - 1) else { break };
            let cut = if no == line { (col as usize).min(text.len()) } else { text.len() };
            out.extend(header_idents(&file.conventions, text.get(..cut).unwrap_or(text)));
        }
        return out;
    }
    for no in sym.line..=(sym.line + 12).min(sym.end) {
        let Some(line) = file.lines.get(no as usize - 1) else { break };
        let cut = line.find(['{', ';']);
        out.extend(header_idents(&file.conventions, &line[..cut.unwrap_or(line.len())]));
        if cut.is_some() {
            break;
        }
    }
    out
}

/// The identifiers of `text` that are types or names, not annotations: a word written right
/// after `@` (`@Query() q: Filter`, `@Valid`) is a decorator or annotation in every language
/// that writes them so, and says nothing of what the signature carries.
fn header_idents(conv: &Conventions, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut annotated = false;
    let mut seen = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' {
            if word.is_empty() {
                annotated = !conv.annotation.is_empty() && seen.ends_with(conv.annotation.as_str());
            }
            word.push(c);
        } else if !word.is_empty() {
            if !annotated {
                out.push(std::mem::take(&mut word));
            }
            word.clear();
        }
        seen.push(c);
    }
    out
}

fn idents(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The schema statements a changed migration adds.
fn statements(file: &crate::review::FileDiff) -> Vec<String> {
    const STARTS: &[&str] = &[
        "create ",
        "alter ",
        "drop ",
        "rename ",
        "truncate ",
        "comment on ",
        "update ",
        "delete from ",
        "insert into ",
        "- addcolumn",
        "- createtable",
        "- dropcolumn",
        "- droptable",
        "- renamecolumn",
        "- modifydatatype",
        "- addnotnullconstraint",
        "- createindex",
        "- addforeignkeyconstraint",
        "<addcolumn",
        "<createtable",
        "<dropcolumn",
        "<droptable",
        "<renamecolumn",
        "<modifydatatype",
        "<createindex",
    ];
    let mut out = Vec::new();
    for hunk in &file.hunks {
        for line in &hunk.lines {
            if line.kind != crate::review::LineKind::Added {
                continue;
            }
            let t = line.text.trim();
            let lower = t.to_lowercase();
            if STARTS.iter().any(|s| lower.starts_with(s)) {
                out.push(t.to_string());
            }
        }
    }
    out
}

/// What the applied framework packs find in one file, printed one per line: the headless check
/// a pack author runs against a file, as `intel symbols` is for declarations. Queries that do
/// not compile come back as errors in the list.
pub fn doors_in_file(root: &Path, path: &str, frameworks: &Frameworks) -> anyhow::Result<Vec<String>> {
    let lang = Lang::of_path_in(root, path).ok_or_else(|| anyhow::anyhow!("no grammar reads {path}"))?;
    let text = plain::source(&root.join(path))
        .ok_or_else(|| anyhow::anyhow!("{path} is not there, or is no plain text"))?;
    // As the walk reads it: a door outside its pack's `[scope]` is not one.
    let scoped = Frameworks {
        applied: frameworks.applied.iter().filter(|a| a.covers(path)).cloned().collect(),
        ..frameworks.clone()
    };
    Ok(doors_in_text(lang, path, &text, &scoped))
}

/// `doors_in_file` over text in hand: a pack test's sample.
pub fn doors_in_text(lang: Lang, path: &str, text: &str, frameworks: &Frameworks) -> Vec<String> {
    let Some(language) = lang.language() else {
        return vec![format!("error  {} does not load", lang.name())];
    };
    let mut out = Vec::new();
    let mut queries = Vec::new();
    for (pack, q) in frameworks.queries_for(lang.name()) {
        match Query::new(&language, q) {
            Ok(q) => queries.push((pack.to_string(), q)),
            Err(e) => out.push(format!("error  {pack} {}.scm: {e}", lang.name())),
        }
    }
    let queries: Vec<&(String, Query)> = queries.iter().collect();
    let (mut doors, prefixes) = doors_of(lang, text, &queries);
    templated(&mut doors, frameworks, path);
    for a in super::facts::parse(lang, text).iter().flat_map(|t| askings_in(t, text, &queries)) {
        out.push(format!("client {:<5} {} {}", a.line, a.kind, a.path));
    }
    for p in &prefixes {
        match &p.target {
            None => out.push(format!("prefix {:<5} {}  [{}–{}]", "", p.path, p.start, p.end)),
            Some(t) => out.push(format!("mount  {:<5} {} → {t}  [{}–{}]", "", p.path, p.start, p.end)),
        }
    }
    for d in &doors {
        let shown = page_in(
            path,
            label_of(d, &prefixes, if d.name.is_empty() { d.start } else { d.name_line }, None),
        );
        out.push(format!(
            "{:<6} {:<5} {:<32} {}  verb={} path={}  ({})",
            d.kind,
            if d.name.is_empty() { d.start } else { d.name_line },
            shown,
            d.name,
            d.verb.as_deref().unwrap_or("-"),
            d.path.as_deref().unwrap_or("-"),
            d.framework
        ));
    }
    out
}

/// The doors `queries` find in `text`, parsed as `lang` for them. One there for tests alone is none.
fn doors_of(lang: Lang, text: &str, queries: &[&(String, Query)]) -> (Vec<DoorMatch>, Vec<Prefix>) {
    if queries.is_empty() {
        return (Vec::new(), Vec::new());
    }
    match super::facts::parse(lang, text) {
        Some(tree) => {
            let (mut doors, prefixes) = doors_in(&tree, text, queries);
            if !doors.is_empty() {
                let facts = super::facts::of(lang, text, Some(&tree));
                doors.retain(|d| !facts.in_tests(d.start));
            }
            (doors, prefixes)
        }
        None => (Vec::new(), Vec::new()),
    }
}

/// The calls `queries` mark as asking for a door by its path.
fn askings_in(tree: &tree_sitter::Tree, text: &str, queries: &[&(String, Query)]) -> Vec<Asking> {
    let mut out = Vec::new();
    for (_, query) in queries {
        let names = query.capture_names();
        if !names.iter().any(|n| n.starts_with("client.")) {
            continue;
        }
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
        while let Some(m) = matches.next() {
            let mut found = (None, None);
            let sets = query.property_settings(m.pattern_index);
            let mut verb = sets.iter().find(|s| &*s.key == "verb").and_then(|s| s.value.as_deref());
            for c in m.captures() {
                match names[c.index as usize] {
                    "path" => found.1 = c.node.utf8_text(text.as_bytes()).ok(),
                    "verb" => verb = c.node.utf8_text(text.as_bytes()).ok(),
                    name => found.0 = name.strip_prefix("client.").map(|k| (k, c.node)).or(found.0),
                }
            }
            if let (Some((kind, call)), Some(path)) = found {
                out.push(Asking {
                    kind: kind.to_string(),
                    path: path.trim_matches(['"', '\'', '`']).to_string(),
                    method: verb.and_then(method_in),
                    line: call.start_position().row as u32 + 1,
                });
            }
        }
    }
    out
}

/// Whether a call written with `asked` is one to the door at `route`: the same segments, where one
/// spliced in (`/orders/${id}`) is one the route takes (`/orders/{id}`). One with no slash in front
/// (`build/log`, under a base its client keeps) is the route's end.
fn asks_for(asked: &str, route: &str) -> bool {
    let asked = spliced(asked);
    let asked = asked.split(['?', '#']).next().unwrap_or_default();
    let mine: Vec<&str> = asked.trim_matches('/').split('/').collect();
    let theirs: Vec<&str> = route.trim_matches('/').split('/').collect();
    let any = |s: &str| s.starts_with(['{', ':', '<', '*']);
    theirs.len().checked_sub(mine.len()).is_some_and(|over| {
        (over == 0 || !asked.starts_with('/'))
            && mine.iter().any(|s| !s.is_empty() && !any(s))
            && mine.iter().zip(&theirs[over..]).all(|(a, b)| a == b || any(a) && any(b))
    })
}

/// A template's path with each `${…}` that is a segment as `{}`. One in front is the base, and one
/// glued to a segment ends the path: `/v1/plan${query({ op })}`.
fn spliced(asked: &str) -> String {
    let mut out = String::new();
    let mut rest = asked;
    while let Some(at) = rest.find("${") {
        out.push_str(&rest[..at]);
        if !out.is_empty() && !out.ends_with('/') {
            return out;
        }
        let mut depth = 0;
        let end = rest[at..].char_indices().find(|(_, c)| {
            depth += i32::from(*c == '{') - i32::from(*c == '}');
            *c == '}' && depth == 0
        });
        out.push_str(if out.is_empty() { "" } else { "{}" });
        rest = end.map_or("", |(to, _)| &rest[at + to + 1..]);
    }
    out + rest
}

/// Run every applicable framework query over one file: its front doors and route prefixes.
fn doors_in(
    tree: &tree_sitter::Tree,
    text: &str,
    queries: &[&(String, Query)],
) -> (Vec<DoorMatch>, Vec<Prefix>) {
    let (mut doors, mut prefixes) = (Vec::new(), Vec::new());
    if queries.is_empty() {
        return (doors, prefixes);
    }
    let bytes = text.as_bytes();
    let unquote = |n: tree_sitter::Node| -> Option<String> {
        let t = n.utf8_text(bytes).ok()?;
        Some(t.trim_matches(|c| c == '"' || c == '\'' || c == '`').to_string())
    };
    for (framework, query) in queries {
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), bytes);
        while let Some(m) = matches.next() {
            let (mut kind, mut name, mut verb, mut path, mut prefix, mut prefix_path) =
                (None, None, None, None, None, None);
            let (mut mount, mut mount_path, mut mount_target) = (None, None, None);
            let mut door_node = None;
            let mut route_read = false;
            for cap in m.captures() {
                let capture = &query.capture_names()[cap.index as usize];
                match *capture {
                    "name" => name = Some(cap.node),
                    "verb" => verb = cap.node.utf8_text(bytes).ok().map(str::to_string),
                    "path" => {
                        path = unquote(cap.node);
                        route_read = written_out(cap.node);
                    }
                    "prefix" => prefix = Some(cap.node),
                    // Not a door: a class a template renders, climbed through (`callers`).
                    "component" => {
                        kind = Some("component".to_string());
                        door_node = Some(cap.node);
                    }
                    "prefix.path" => prefix_path = unquote(cap.node),
                    "mount" => mount = Some(cap.node),
                    "mount.path" => mount_path = unquote(cap.node),
                    "mount.target" => mount_target = cap.node.utf8_text(bytes).ok().map(str::to_string),
                    c => {
                        if let Some(k) = c.strip_prefix("door.") {
                            kind = Some(k.to_string());
                            door_node = Some(cap.node);
                        }
                    }
                }
            }
            // `(#set! path "/v1/comment")`: what the code does not write out, as a match's last arm.
            for set in query.property_settings(m.pattern_index) {
                match &*set.key {
                    "verb" => verb = set.value.as_deref().map(str::to_string),
                    "path" => (path, route_read) = (set.value.as_deref().map(str::to_string), true),
                    _ => {}
                }
            }
            if let (Some(node), Some(p)) = (prefix, prefix_path) {
                prefixes.push(Prefix {
                    path: p,
                    start: node.start_position().row as u32 + 1,
                    end: node.end_position().row as u32 + 1,
                    target: None,
                });
            }
            if let (Some(node), Some(p), Some(target)) = (mount, mount_path.clone(), mount_target.clone()) {
                let start = node.start_position().row as u32 + 1;
                if !prefixes.iter().any(|q| q.target.is_some() && q.start == start) {
                    prefixes.push(Prefix {
                        path: p,
                        start,
                        end: node.end_position().row as u32 + 1,
                        target: Some(target),
                    });
                }
            }
            let (Some(kind), Some(node)) = (kind, door_node) else { continue };
            let (start, end) = (node.start_position().row as u32 + 1, node.end_position().row as u32 + 1);
            // Decorators a grammar sets beside the declaration, not in it, are written over it.
            let mut over = node;
            while let Some(prev) = over.prev_named_sibling().filter(|p| p.kind() == "decorator") {
                over = prev;
            }
            let head = over.start_position().row as u32 + 1;
            let within = header_around(node);
            // Registered by a call, it has no name: the door is the call's span.
            let (text, line) = match name {
                Some(name) => {
                    let Ok(text) = name.utf8_text(bytes) else { continue };
                    (text, name.start_position().row as u32 + 1)
                }
                None if doors.iter().any(|d: &DoorMatch| d.name.is_empty() && d.start == start) => continue,
                None => ("", 0),
            };
            // Two patterns over one method (a marker and a valued annotation): the one that
            // says more wins.
            let seen = doors.iter_mut().find(|d| !text.is_empty() && d.name == text && d.name_line == line);
            if let Some(seen) = seen {
                if seen.path.is_none() && path.is_some() {
                    seen.path = path;
                    seen.route_read = route_read;
                }
                continue;
            }
            doors.push(DoorMatch {
                kind,
                name: text.to_string(),
                name_line: line,
                start,
                end,
                head,
                verb,
                path,
                route_read,
                within,
                framework: framework.clone(),
                template: None,
            });
        }
    }
    // A declaration that is a route itself (`@GET @Path("/x") Response x()`) answers its
    // requests: it mounts nothing, whatever type it returns.
    prefixes.retain(|p| p.target.is_none() || !doors.iter().any(|d| d.kind == "route" && d.start == p.start));
    (doors, prefixes)
}

/// The header of the declaration whose body holds `node`, as lines: from what is written over it
/// (decorators the grammar sets in a node around it, as `export` and Python's are) to where its
/// body starts.
fn header_around(node: tree_sitter::Node) -> Option<(u32, u32)> {
    let row = |n: tree_sitter::Node| n.start_position().row as u32 + 1;
    let mut at = node;
    while let Some(up) = at.parent() {
        if let Some(body) = up.child_by_field_name("body").filter(|b| b.id() == at.id()) {
            let mut outer = up;
            while let Some(wrap) = outer.parent().filter(|p| {
                p.parent().is_some()
                    && (0..p.named_child_count())
                        .filter_map(|i| p.named_child(i as u32))
                        .all(|c| c.id() == outer.id() || c.kind() == "decorator")
            }) {
                outer = wrap;
            }
            return Some((row(outer), row(body)));
        }
        at = up;
    }
    None
}

/// Whether a captured path is written out: a string with nothing put into it, not a name or an
/// expression that holds one.
fn written_out(node: tree_sitter::Node) -> bool {
    let spliced = (0..node.named_child_count()).filter_map(|i| node.named_child(i as u32)).any(|c| {
        let k = c.kind();
        k.contains("substitution") || k.contains("interpolation")
    });
    node.kind().contains("string") && !spliced
}

/// `<Name` on the line, as an element is opened (`<Profile />`, `<Profile.Header>`).
fn element_in(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        text[..at].ends_with('<')
            && !text[at + name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
    })
}

/// The byte offset of `word` in `text` as a whole identifier.
fn find_word(text: &str, word: &str) -> Option<usize> {
    // An empty word is everywhere and nowhere: a receiver that is an expression, not a name.
    if word.is_empty() {
        return None;
    }
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        if !before.is_some_and(is_ident) && !after.is_some_and(is_ident) {
            return Some(at);
        }
        from = at + word.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    proptest::proptest! {
        /// However a call writes it, with a base, values spliced in and a query, it asks for the
        /// route with its segments, and for none with another, one more or one fewer.
        #[test]
        fn a_call_asks_for_the_route_it_writes_and_no_other(
            parts in proptest::collection::vec(("[a-z]{1,4}", proptest::bool::ANY), 1..5),
            base in proptest::sample::select(vec!["", "${base}", "${base(a, { b: '/' })}"]),
            value in proptest::sample::select(vec!["${id}", "${o.id ?? '/'}", "${f({ a: `b` })}"]),
            end in proptest::sample::select(vec!["", "?a=b", "#c", "${query({ a: b ? '/' : c })}"]),
            at in 0usize..5,
        ) {
            proptest::prop_assume!(parts.iter().any(|(_, splice)| !splice));
            // A splice glued to a splice is no segment's end.
            proptest::prop_assume!(!(end.starts_with('$') && parts.last().is_some_and(|(_, s)| *s)));
            let route: Vec<String> =
                parts.iter().map(|(w, s)| if *s { format!("{{{w}}}") } else { w.clone() }).collect();
            let of = |parts: &[String]| format!("/{}", parts.join("/"));
            let written: Vec<String> =
                parts.iter().map(|(w, s)| if *s { value.to_string() } else { w.clone() }).collect();
            let asked = format!("{base}{}{end}", of(&written));
            proptest::prop_assert!(asks_for(&asked, &of(&route)), "{} {}", asked, of(&route));
            let mut other = route.clone();
            other[at % route.len()] = "Another".into();
            proptest::prop_assert!(!asks_for(&asked, &of(&other)), "{} {}", asked, of(&other));
            let longer = format!("{}/more", of(&route));
            proptest::prop_assert!(!asks_for(&asked, &longer), "{} {}", asked, longer);
            proptest::prop_assert!(!asks_for(&asked, &of(&route[1..])), "{} {}", asked, of(&route[1..]));
        }
    }

    #[test]
    fn a_call_asks_for_the_route_with_its_segments() {
        for (asked, route, yes) in [
            ("/v1/home", "/v1/home", true),
            ("/v1/home", "/v1/homes", false),
            ("/v1/home", "/api/v1/home", false),
            ("/v1/plan${query({ op: a ? b : '/' })}", "/v1/plan", true),
            ("/v1/plan${query({ op })}", "/v1/plan/new", false),
            ("${base}/v1/plan", "/v1/plan", true),
            ("/orders/${o.id ?? '/'}/lines?all", "/orders/{id}/lines", true),
            ("/orders/${id}", "/orders/{id}/lines", false),
            ("/orders/${id}", "/orders/:id", true),
            ("/orders/new", "/orders/:id", false),
            ("/orders/${id}", "/orders/new", false),
            ("build/log", "/v1/build/log", true),
            ("build", "/v1/build/log", false),
            ("${path}", "/v1/build", false),
            ("", "/", false),
        ] {
            assert_eq!(asks_for(asked, route), yes, "{asked} {route}");
        }
    }

    #[test]
    fn a_line_reads_as_str_lines_reads_it() {
        for text in ["", "a", "a\n", "a\r\n", "a\n\n", "\n", "a\nb", "a\nb\n", "a\r\nb\r\n", "\n\nx"] {
            let lines = Lines::of(text.to_string());
            let want: Vec<&str> = text.lines().collect();
            let got: Vec<&str> = (0..).map_while(|i| lines.get(i)).collect();
            assert_eq!(got, want, "{text:?}");
        }
    }

    fn file(src: &str) -> File<'static> {
        File {
            lines: Lines::of(src.to_string()),
            symbols: &[],
            doors: Vec::new(),
            prefixes: Vec::new(),
            askings: Vec::new(),
            conventions: Conventions::default(),
            facts: Facts::default(),
        }
    }

    /// `src` read as `lang` would be, its facts included.
    fn file_in(lang: &str, src: &str) -> File<'static> {
        let lang = Lang::named(lang).unwrap();
        File {
            conventions: lang.pack().manifest.conventions.clone(),
            facts: super::super::facts::of(lang, src, super::super::facts::parse(lang, src).as_ref()),
            ..file(src)
        }
    }

    /// `src` read as `lang` would be by a pack without `refs.scm`: its facts off its lines.
    fn text_only(lang: &str, src: &str) -> File<'static> {
        let lang = Lang::named(lang).unwrap();
        let conventions = lang.pack().manifest.conventions.clone();
        File {
            symbols: Box::leak(super::super::symbols::parse(lang, src).symbols.into_boxed_slice()),
            facts: super::super::facts::from_text(src, &conventions),
            conventions,
            ..file(src)
        }
    }

    /// Every reader the walk asks of a file's references answers for one whose pack has no
    /// `refs.scm`, from its lines: a function handed on, an object made, a singleton kept, a
    /// type beside its static, a field a method stores an object in, an argument count.
    #[test]
    fn a_pack_without_refs_answers_from_its_lines() {
        let py = text_only(
            "python",
            "class Db:\n    instance = None\n    cache = None\n\n    def __init__(self):\n        self.cache = Cache()\n\n    \
             @staticmethod\n    def get():\n        Db.instance = Db()\n        return Db.instance\n\n\n\
             def handle_a():\n    return run(load, 1)\n",
        );
        assert!(passed_in(&py, 15, "load", false), "{:#?}", py.facts.refs);
        assert_eq!(py.facts.args(15, "run"), Some(2));
        assert!(constructs(&py, "Cache"));
        assert!(keeps_instance(&py, 10, "Db"));
        assert!(only_as_receiver(&py, 11, "Db"));
        let java = text_only(
            "java",
            "class Api {\n    Calc handleB() { return Calc.one(); }\n    int handleA() {\n        \
             List<Calc> xs = Calc.all();\n        return use(load);\n    }\n\n    private Cache cache;\n\n    \
             void start() {\n        this.cache = new Cache(\n            opts);\n    }\n}\n",
        );
        let start = java.symbols.iter().position(|s| s.name == "start").unwrap();
        let cache = java.symbols.iter().position(|s| s.name == "cache").unwrap();
        assert_eq!(written_by(&java, start, &[(13, "            opts);")]), vec![cache]);
        assert!(!only_as_receiver(&java, 2, "Calc"), "a return type");
        assert!(!only_as_receiver(&java, 4, "Calc"), "a type's argument");
    }

    #[test]
    fn supertypes_read_off_the_header() {
        let f = file("public class OrderServiceImpl extends Base<X> implements OrderService, Audited {\n}");
        let class = Symbol {
            name: "OrderServiceImpl".into(),
            kind: Kind::Class,
            start: 1,
            end: 2,
            line: 1,
            parent: None,
            bases: None,
            body: None,
        };
        assert_eq!(supertypes(&f, &class), ["Base", "OrderService", "Audited"]);
    }

    #[test]
    fn a_local_is_typed_by_what_made_it() {
        let src = "async function beat() {\n    let calc = await UptimeCalculator.getUptimeCalculator(id);\n    const other = new Pricing(1);\n    let named: Ledger = make();\n    OrderService svc = locate();\n    let plain = compute();\n    calc.update(1);\n}";
        let f = file(src);
        let caller = Symbol {
            name: "beat".into(),
            kind: Kind::Function,
            start: 1,
            end: 8,
            line: 1,
            parent: None,
            bases: None,
            body: None,
        };
        assert_eq!(local_type(&f, caller.start, 7, "calc").as_deref(), Some("UptimeCalculator"));
        assert_eq!(local_type(&f, caller.start, 7, "other").as_deref(), Some("Pricing"));
        assert_eq!(local_type(&f, caller.start, 7, "named").as_deref(), Some("Ledger"));
        assert_eq!(local_type(&f, caller.start, 7, "svc").as_deref(), Some("OrderService"));
        assert_eq!(local_type(&f, caller.start, 7, "plain"), None);
        assert_eq!(local_type(&f, caller.start, 7, ""), None, "an expression receiver has no name to find");
    }

    #[test]
    fn arguments_and_parameters_are_counted_at_the_top_level() {
        let calls = file_in(
            "java",
            "class C {\n  void m() {\n    return baseQuery().where(a.eq(1), b);\n    q = baseQuery(f(a, b), \"x,y\", c);\n    \
             x = baseQuery(a) + baseQuery(a, b);\n    q(new HashMap<String, Long>());\n    q(a < b, c > d);\n    \
             y = baseQuery(a,\n      b);\n  }\n}\n",
        );
        let args = |line, name| calls.facts.args(line, name);
        assert_eq!(args(3, "baseQuery"), Some(0));
        assert_eq!(args(4, "baseQuery"), Some(3));
        assert_eq!(args(5, "baseQuery"), None, "two calls that disagree");
        assert_eq!(args(6, "q"), Some(1), "a type's arguments are no arguments of the call");
        assert_eq!(args(7, "q"), Some(2), "nor is a comparison");
        assert_eq!(args(8, "baseQuery"), Some(2), "a call that goes on past the line");
        let more = |lang, src| file_in(lang, src).facts.args(3, "load");
        assert_eq!(
            more("kotlin", "class C {\n  fun m() {\n    load(id) { it }\n  }\n}\n"),
            None,
            "a trailing closure"
        );
        assert_eq!(more("typescript", "class C {\n  m() {\n    load(...ids);\n  }\n}\n"), None, "a spread");
        assert_eq!(
            more("typescript", "class C {\n  m() {\n    load(a, b,);\n  }\n}\n"),
            Some(2),
            "a trailing comma"
        );
        let f = file(
            "class A {\n  List<X> query(final Map<String, Long> m,\n      @Param(\"a,b\") int n) {\n  }\n  void all(String... s) {}\n}",
        );
        let sym = |name: &str, line, end| Symbol {
            name: name.into(),
            kind: Kind::Method,
            start: line,
            end,
            line,
            parent: None,
            bases: None,
            body: Some((end - 1, 0)),
        };
        assert_eq!(parameters(&f, &sym("query", 2, 4)), Some(Arity { min: 2, max: Some(2) }));
        assert_eq!(
            parameters(&f, &sym("all", 5, 6)),
            Some(Arity { min: 0, max: None }),
            "varargs take any number"
        );
        let ts = file(
            "class A {\n  load(id: string, deep?: boolean, cb: (x: number) => void = noop) {\n  }\n  all(...ids: string[]) {}\n}",
        );
        assert_eq!(parameters(&ts, &sym("load", 2, 3)), Some(Arity { min: 1, max: Some(3) }));
        assert_eq!(parameters(&ts, &sym("all", 4, 5)), Some(Arity { min: 0, max: None }));
    }

    #[test]
    fn a_rust_name_is_a_method_only_after_a_dot_or_a_path() {
        let f = file_in(
            "rust",
            "fn f() {\nlet load = read;\nself.settle(load);\nlet load = self.load(x);\nrow.trailing(Icon::Add);\ntrailing(t);\nMain::load(x);\nui::trailing(t);\n}\n",
        );
        assert!(never_this(&f, 2, "load", true), "a local");
        assert!(never_this(&f, 3, "load", true), "an argument");
        assert!(!never_this(&f, 4, "load", true), "a call beside a local of its name");
        assert!(never_this(&f, 5, "trailing", false), "a builder's method is no free function");
        assert!(!never_this(&f, 6, "trailing", false));
        assert!(!never_this(&f, 7, "load", true));
        assert!(!never_this(&f, 8, "trailing", false));
    }

    #[test]
    fn an_import_goes_to_the_file_whose_path_it_spells_the_most_of() {
        let (client, api) = (
            "apps/client/src/app/services/user/user.service.ts",
            "apps/api/src/services/user/user.service.ts",
        );
        let other = "apps/api/src/app/info.service.ts";
        let says = |path: &str| [format!("import {{ UserService }} from '{path}';").as_str().into()];
        let api_s = says("@app/api/services/user/user.service");
        assert!(means_another(&Index::default(), &api_s, other, client, &[api.into()]));
        assert!(!means_another(&Index::default(), &api_s, other, api, &[client.into()]));
        let either = says("@app/services/user/user.service");
        assert!(
            !means_another(&Index::default(), &either, other, client, &[api.into()]),
            "a path that fits both rules out neither"
        );
        assert!(!means_another(&Index::default(), &[], other, client, &[api.into()]));
    }

    #[test]
    fn a_receiver_is_read_through_every_accessor_and_never_an_arrow() {
        let r = |text: &str| receiver(&Conventions::default(), text, text.find("total").unwrap());
        assert_eq!(r("orders.total(1)").as_deref(), Some("orders"));
        assert_eq!(r("orders?.total(1)").as_deref(), Some("orders"));
        assert_eq!(r("orders!!.total(1)").as_deref(), Some("orders"));
        assert_eq!(r("Orders::total(1)").as_deref(), Some("Orders"));
        assert_eq!(r("$orders->total(1)").as_deref(), Some("orders"));
        assert_eq!(r("get().total(1)").as_deref(), Some(""), "an expression");
        assert_eq!(r("total(1)"), None);
        assert_eq!(r("Loading -> total(modifier)"), None, "Kotlin's when arrow");
        assert_eq!(r("list.map(x -> total(x))"), None, "a Java lambda");
    }

    #[test]
    fn a_language_pack_says_how_its_language_reads() {
        let conv: Conventions = toml::from_str(
            "member_access = [\".\"]\nself_words = [\"me\"]\nannotation = \"#[\"\ntypes_capitalised = false",
        )
        .unwrap();
        let at = |t: &str| t.find("total").unwrap();
        assert_eq!(
            receiver(&conv, "Orders::total(1)", at("Orders::total(1)")),
            None,
            "`::` is not its accessor"
        );
        assert_eq!(receiver(&conv, "me.total(1)", at("me.total(1)")).as_deref(), Some("me"));
        assert_eq!(header_idents(&conv, "fn f(#[serde] o: Order)"), ["fn", "f", "o", "Order"]);
        assert_eq!(header_idents(&conv, "f(@Query q)"), ["f", "Query", "q"], "`@` is not its annotation");
        let partial: Conventions = toml::from_str("self_words = [\"me\"]").unwrap();
        assert_eq!(
            partial.member_access,
            Conventions::default().member_access,
            "the rest keep their defaults"
        );
    }

    #[test]
    fn an_import_names_a_file_by_its_path_not_its_stem() {
        let index = |site: &str, imports: &[&str]| {
            Index::of([(site.to_string(), crate::intel::index::Entry::importing(imports))].into())
        };
        let ts = index("src/api.ts", &["import { Response } from './b/response';"]);
        assert!(imports_file(&ts, "src/api.ts", "src/b/response.ts"));
        assert!(!imports_file(&ts, "src/api.ts", "src/a/response.ts"), "another folder's file of that name");
        let up = index("src/a/x.ts", &["import { P } from '../pricing';"]);
        assert!(imports_file(&up, "src/a/x.ts", "src/pricing.ts"));
        let java = index("src/Api.java", &["import com.acme.orders.OrderService;"]);
        assert!(imports_file(&java, "src/Api.java", "svc/src/main/java/com/acme/orders/OrderService.java"));
        assert!(!imports_file(&java, "src/Api.java", "svc/src/main/java/com/acme/billing/OrderService.java"));
        let rust = index("src/api.rs", &["use crate::models::order::Order;"]);
        assert!(imports_file(&rust, "src/api.rs", "src/models/order.rs"));
        let folder = index("src/App.tsx", &["import { PostThread } from '#/screens/PostThread';"]);
        assert!(imports_file(&folder, "src/App.tsx", "src/screens/PostThread/index.tsx"));
        let rn = index("src/view/screens/Feeds.tsx", &["import {List} from '#/view/com/util/List'"]);
        assert!(
            imports_file(&rn, "src/view/screens/Feeds.tsx", "src/view/com/util/List.web.tsx"),
            "a platform file"
        );
        let ng = index("src/app/app.module.ts", &["import { AppComponent } from './app.component';"]);
        assert!(imports_file(&ng, "src/app/app.module.ts", "src/app/app.component.ts"));
        let kw =
            index("src/core/auth.guard.ts", &["import { UserService } from '@app/services/user.service';"]);
        assert!(
            !imports_file(&kw, "src/core/auth.guard.ts", "src/import/import.service.spec.ts"),
            "the keyword is no path"
        );
        let joined = index("src/app/x.ts", &["import { list } from '../lib/payment-intents';"]);
        assert!(
            !imports_file(&joined, "src/app/x.ts", "src/lib/payment.ts"),
            "`payment` is not `payment-intents`"
        );
        let bound =
            index("src/forms/SearchInput.tsx", &["import {type TextInput, View} from 'react-native'"]);
        assert!(
            !imports_file(&bound, "src/forms/SearchInput.tsx", "src/composer/TextInput.tsx"),
            "a name the import binds is not a file"
        );
        let bare = index("src/a.ts", &["import lodash from 'lodash'"]);
        assert!(imports_file(&bare, "src/a.ts", "vendor/lodash.ts"), "the quoted path itself");
        let py = index("app/api.py", &["from app.models import Order"]);
        assert!(imports_file(&py, "app/api.py", "app/models/__init__.py"));
        assert!(imports_file(&py, "app/api.py", "app/models.py"));
    }

    #[test]
    fn a_receiver_written_as_no_class_is_told_from_a_type_operator() {
        let caller = Symbol {
            name: "f".into(),
            kind: Kind::Function,
            start: 1,
            end: 3,
            line: 1,
            parent: None,
            bases: None,
            body: None,
        };
        let callers = [caller.clone()];
        let f = |src: &str| {
            let mut f = file(src);
            f.symbols = &callers;
            declared_otherwise(&f, Some(0), 2, "total")
        };
        assert!(f("function f(o: any) {\n  o.total();\n}"));
        assert!(f("function f(o: string[]) {\n  o.total();\n}"));
        assert!(!f("function f(Stack: typeof Flat) {\n  Stack.total();\n}"), "typeof names a type");
        assert!(!f("function f(v: some View) {\n  v.total();\n}"));
        assert!(!f("function f(o: Orders) {\n  o.total();\n}"), "a class");
    }

    #[test]
    fn an_element_is_read_off_the_line_whatever_the_file_is_called() {
        assert!(element_in("  return <Profile id={id} />;", "Profile"));
        assert!(element_in("<Profile.Header>", "Profile"));
        assert!(!element_in("<ProfileCard />", "Profile"));
        assert!(!element_in("Profile(props)", "Profile"));
    }

    #[test]
    fn an_annotation_is_not_a_type_of_the_header() {
        assert_eq!(
            header_idents(&Conventions::default(), "list(@Query() q: Filter, @Valid Body b)"),
            ["list", "q", "Filter", "Body", "b"]
        );
    }

    #[test]
    fn a_header_the_tree_bounds_names_its_bases_in_any_language() {
        let class = |src: &str, body: (u32, u32)| {
            let f = file(src);
            let sym = Symbol {
                name: "A".into(),
                kind: Kind::Class,
                start: 1,
                end: 3,
                line: 1,
                parent: None,
                bases: None,
                body: Some(body),
            };
            supertypes(&f, &sym)
        };
        assert_eq!(class("class A(Base, Mixin, metaclass=ABCMeta):\n    pass\n", (2, 4)), ["Base", "Mixin"]);
        assert_eq!(class("class A < Base\n  def x; end\nend\n", (2, 2)), ["Base"]);
        assert_eq!(class("class A : public Base<T>, private Other {\n};\n", (1, 41)), ["Base", "Other"]);
        assert_eq!(class("class A {\n}\n", (1, 8)), Vec::<String>::new());
        assert_eq!(class("class A extends B implements C {\n}\n", (1, 32)), ["B", "C"], "the keyword reader");
    }

    #[test]
    fn generics_drop_off_a_field_type() {
        assert_eq!(strip_generics("private final Map<String, List<Foo>>"), "private final Map");
    }

    #[test]
    fn a_chain_of_locals_is_followed_only_so_far() {
        let mut text = String::from(
            "pub struct Plan;\nimpl Plan {\n    pub fn next(&self) -> Plan {\n        Plan\n    }\n}\npub fn go(p0: Plan) {\n",
        );
        for i in 1..200 {
            text.push_str(&format!("    let p{i} = p{}.next();\n", i - 1));
        }
        text.push_str("    done();\n}\n");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), text).unwrap();
        for args in [&["init", "-q"][..], &["add", "-A"]] {
            let mut run = std::process::Command::new("git");
            assert!(run.arg("-C").arg(dir.path()).args(args).status().unwrap().success());
        }
        let git = crate::git::Git::open(dir.path()).unwrap();
        let index = Index::build(&git).unwrap();
        let frameworks = Frameworks::default();
        let known = |i: u32| {
            crate::work::on_smallest_stack(|| {
                let mut files = Files::over(git.root(), &index, &frameworks);
                files.local_type("a.rs", (207, 4), &format!("p{i}"), 0).map(|k| k.name)
            })
        };
        assert_eq!(known(3).as_deref(), Some("Plan"));
        assert_eq!(known(199), None);
    }
}
