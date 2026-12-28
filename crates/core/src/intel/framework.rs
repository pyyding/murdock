//! Framework packs: what a framework's front doors look like, as tree-sitter queries.
//!
//! A language pack says what a file *declares*; a framework pack says which of those
//! declarations the program is entered through — a `@PostMapping` method, a `@Scheduled` job.
//! They are separate because they move separately: a grammar barely changes, a framework
//! rewrites its routing between majors, and one framework spans languages (Spring is Java and
//! Kotlin). A pack covers a range of framework versions; patterns for old and new syntax sit
//! side by side, since a query that never matches costs nothing.
//!
//! ```text
//! <pack>/framework.toml   name, version, covers, [detect], [paths]
//! <pack>/<language>.scm   front-door queries, compiled against that language's grammar
//! ```
//!
//! Murdock's own (`frameworks/`) are inside the program, so a released build has them. A fix that
//! should not wait for a release comes over them, from:
//! - **the catalog**, fetched into `~/.config/<ID>/frameworks/` with `catalog.toml` and its
//!   ed25519 signature `catalog.toml.sig`. The binary holds the public key; the catalog lists
//!   each pack's sha256. Nothing the key did not sign is loaded, wherever it was fetched from.
//!   A pack is queries and globs — data, not code — so a signed one needs no trust prompt;
//! - **the repository**, `.murdock/frameworks/<pack>/`, committed with it: in-house
//!   annotations, or a pack being written before it goes into the catalog. A repository's own
//!   files are as trusted as its code, and one of the same name replaces the catalog's;
//! - **the clone, uncommitted**, `.git/murdock/frameworks/<pack>/`: shared by every worktree,
//!   under the committed ones.
//!
//! `MURDOCK_FRAMEWORKS=DIR` loads every pack under DIR unsigned, for writing one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use ed25519_dalek::{Signature, Signer as _, SigningKey, Verifier as _, VerifyingKey};
use serde::{Deserialize, Serialize};

use super::deps::plain;

const FORMAT: u32 = 1;

/// What was found and not loaded, each with why.
type Refused = Vec<(String, String)>;

/// The key the catalog is signed with. `None` until a real key is made and its private half
/// kept off every machine an agent runs on; until then the catalog is refused, and packs come
/// from the repository or `MURDOCK_FRAMEWORKS`.
const CATALOG_KEY: Option<[u8; 32]> = None;

/// `framework.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub name: String,
    pub version: String,
    /// The framework versions the queries are written for: `spring-web >=4, <7`.
    #[serde(default)]
    pub covers: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub detect: Detect,
    #[serde(default)]
    pub paths: Paths,
    /// How a client reaches a kind of front door: where its documents are and what codegen
    /// names them.
    #[serde(default)]
    pub clients: Vec<ClientRule>,
    /// How a kind of door reads, by kind: `action = "{method} /{route}"`. Placeholders:
    /// `{method}` `{verb}` `{path}` `{route}` `{name}` `{kind}`. A kind with none reads the
    /// built-in way (`route` as `POST /v1/orders`, `screen` as `screen Profile`).
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// Doors a document of the repository declares rather than the code: an OpenAPI spec whose
    /// generator writes the interface a controller implements, so the route is in the spec and
    /// the handler is the method named for its `operationId`.
    #[serde(default)]
    pub specs: Vec<SpecRule>,
    /// The files the pack's doors may be in, by glob (`**/src/routes/**`): a query that matches
    /// a shape any file can have (a default export) finds doors only where the framework puts
    /// them. Empty is every file the detect rule covers.
    #[serde(default)]
    pub scope: Scope,
    /// For a router whose routes are files: a door's path is read off its file's name when
    /// its query captured none.
    #[serde(default)]
    pub file_routes: Option<FileRoutes>,
}

/// `[scope]` of a framework pack.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default)]
    pub files: Vec<String>,
}

/// `[file_routes]` of a framework pack: where the route files are and how their names read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRoutes {
    /// The folder of route files, by its last segments (`src/routes`): the route is the path
    /// under it.
    pub root: String,
    /// `flat`: React Router's and Remix's flat routes — `.` is `/`, `$id` is `:id`, a lone `$`
    /// is `*`, `_index` is the parent's index, a segment opening with `_` is a pathless layout,
    /// one ending in `_` opts out of its parent's layout, `(seg)` is optional, `[.]` escapes,
    /// and a folder's `route.tsx` is the folder's route.
    pub convention: String,
}

/// The route a file is, by `rule`, or `None` when it is not under the rule's root.
pub fn route_from_file(path: &str, rule: &FileRoutes) -> Option<String> {
    let root = rule.root.trim_matches('/');
    // `root.tsx` beside the routes folder is the root route.
    if let Some((dir, file)) = path.rsplit_once('/')
        && file.split('.').next() == Some("root")
        && root
            .rsplit_once('/')
            .is_none_or(|(parent, _)| dir == parent || dir.ends_with(&format!("/{parent}")))
    {
        return Some("/".into());
    }
    let at = path.find(&format!("{root}/")).filter(|&i| i == 0 || path[..i].ends_with('/'))?;
    let rest = &path[at + root.len() + 1..];
    if rule.convention != "flat" {
        return None;
    }
    // `a.b/route.tsx` is the folder's route; otherwise the file name without its extension.
    let name = match rest.rsplit_once('/') {
        Some((folder, file)) if file.starts_with("route.") => folder.rsplit('/').next().unwrap_or(folder),
        Some((_, file)) => file.rsplit_once('.').map_or(file, |(n, _)| n),
        None => rest.rsplit_once('.').map_or(rest, |(n, _)| n),
    };
    // `[.]` keeps a dot inside a segment; every other `.` is a `/`.
    let mut segments: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '[' => {
                for e in chars.by_ref() {
                    if e == ']' {
                        break;
                    }
                    cur.push(e);
                }
            }
            '.' => segments.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    segments.push(cur);
    let mut out: Vec<String> = Vec::new();
    for seg in segments {
        let seg = seg.strip_suffix('_').unwrap_or(&seg).to_string();
        if seg == "_index" || seg.is_empty() || seg.starts_with('_') {
            continue;
        }
        let (optional, seg) = match seg.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
            Some(inner) => (true, inner.to_string()),
            None => (false, seg),
        };
        let seg = if seg == "$" {
            "*".to_string()
        } else if let Some(param) = seg.strip_prefix('$') {
            format!(":{param}")
        } else {
            seg
        };
        out.push(if optional { format!("{seg}?") } else { seg });
    }
    Some(format!("/{}", out.join("/")))
}

/// Where a pack's spec documents are and how they read.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecRule {
    /// `openapi` (2 and 3, YAML or JSON): every operation under `paths` with an `operationId`.
    pub format: String,
    /// Globs of the documents.
    pub files: Vec<String>,
    /// The kind of door an operation is: `route`.
    #[serde(default = "route_kind")]
    pub kind: String,
}

fn route_kind() -> String {
    "route".into()
}

/// One operation a spec declares: `GET /owners/{ownerId}` as `getOwner`, and the pack and file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub id: String,
    pub verb: String,
    pub path: String,
    pub kind: String,
    pub framework: String,
    pub file: String,
}

impl Frameworks {
    /// Every operation the applied packs' spec documents declare, by `operationId`.
    pub fn operations(&self, root: &Path) -> BTreeMap<String, Vec<Operation>> {
        self.operations_in(Checkout::now(root))
    }

    pub(super) fn operations_in(&self, checkout: Checkout) -> BTreeMap<String, Vec<Operation>> {
        let mut out: BTreeMap<String, Vec<Operation>> = BTreeMap::new();
        for a in &self.applied {
            for rule in &a.framework.manifest.specs {
                if rule.format != "openapi" {
                    continue;
                }
                for file in rule.files.iter().flat_map(|g| checkout.expand(g)) {
                    let Some(text) = checkout.read(&file) else { continue };
                    for (verb, path, id) in openapi_operations(&text) {
                        out.entry(id.clone()).or_default().push(Operation {
                            id,
                            verb,
                            path,
                            kind: rule.kind.clone(),
                            framework: a.framework.manifest.name.clone(),
                            file: file.clone(),
                        });
                    }
                }
            }
        }
        out
    }
}

const OPENAPI_VERBS: [&str; 8] = ["get", "put", "post", "delete", "patch", "head", "options", "trace"];

/// `(VERB, path, operationId)` for each operation of an OpenAPI document. JSON is read as JSON;
/// YAML by its indentation — `paths:` at the top, a path under it, a verb under that, and the
/// verb's `operationId:` — which is how every generator and every hand-written spec lays it out.
pub fn openapi_operations(text: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    if text.trim_start().starts_with('{') {
        let Ok(doc) = serde_json::from_str::<serde_json::Value>(text) else { return out };
        let Some(paths) = doc.get("paths").and_then(|p| p.as_object()) else { return out };
        for (path, item) in paths {
            for verb in OPENAPI_VERBS {
                if let Some(id) = item.get(verb).and_then(|o| o.get("operationId")).and_then(|v| v.as_str()) {
                    out.push((verb.to_uppercase(), path.clone(), id.to_string()));
                }
            }
        }
        return out;
    }
    let unquote = |s: &str| s.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
    let (mut in_paths, mut path, mut verb) = (false, None::<(usize, String)>, None::<(usize, String)>);
    for line in text.lines() {
        let content = line.split(" #").next().unwrap_or(line);
        if content.trim().is_empty() || content.trim_start().starts_with('#') {
            continue;
        }
        let indent = content.len() - content.trim_start().len();
        let item = content.trim();
        if indent == 0 {
            in_paths = item == "paths:";
            path = None;
            verb = None;
            continue;
        }
        if !in_paths {
            continue;
        }
        let Some((key, value)) = item.split_once(':') else { continue };
        let key = unquote(key);
        if path.as_ref().is_none_or(|(i, _)| indent <= *i) {
            verb = None;
            path = key.starts_with('/').then_some((indent, key));
            continue;
        }
        if verb.as_ref().is_none_or(|(i, _)| indent <= *i) {
            verb = OPENAPI_VERBS.contains(&key.as_str()).then(|| (indent, key.to_uppercase()));
            continue;
        }
        if key == "operationId"
            && let (Some((_, p)), Some((_, v))) = (&path, &verb)
        {
            out.push((v.clone(), p.clone(), unquote(value)));
        }
    }
    out
}

/// The client half of a front door: for a GraphQL field, the operations in the client's
/// documents that select it, and the names codegen generates for each.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientRule {
    /// The door kind it applies to: `graphql`.
    pub door: String,
    /// Globs of files that hold documents.
    pub documents: Vec<String>,
    /// Globs never read as a client: generated files, which name everything.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Keywords that open an operation: `query`, `mutation`, `subscription`.
    pub operations: Vec<String>,
    /// What codegen calls an operation `{op}`: `{op}Document`, `use{op}Query`.
    pub names: Vec<String>,
}

/// Which repositories a pack applies to: any of `files` at the root holding a line with any of
/// `matches`. Empty `files` applies everywhere — what a repository's own pack usually wants.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detect {
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub matches: Vec<String>,
    /// `package`: the pack covers the folder of each manifest that matched, and not the rest
    /// of the repository — an npm workspace whose smoke-test server depends on Express. Left
    /// out, a match anywhere covers everything, which is right where dependencies are declared
    /// centrally (Gradle's version catalog, a convention plugin).
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paths {
    /// Globs of changed paths that are migrations: the tool's default layout.
    #[serde(default)]
    pub migrations: Vec<String>,
    /// Where the repository says its migrations are instead, when it does: a key in one of its
    /// settings files (`spring.flyway.locations`).
    #[serde(default)]
    pub settings: Vec<Setting>,
}

/// A migration location read from the repository's own settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// Dotted: `spring.flyway.locations`. Read from `.properties` lines and from YAML, nested or
    /// written dotted.
    pub key: String,
    /// Settings files, relative to the repository root, read in order.
    pub files: Vec<String>,
    /// What `classpath:` means in a value: `src/main/resources`.
    #[serde(default)]
    pub classpath: Option<String>,
    /// The value names a file (Liquibase's master changelog): its folder is the location.
    #[serde(default)]
    pub file: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "at")]
pub enum Source {
    /// Fetched, and signed by the catalog key.
    Catalog(PathBuf),
    /// The repository's own `.murdock/frameworks/`, committed for the team.
    Repository(PathBuf),
    /// This clone's own `.git/murdock/frameworks/`: what a person's agent wrote for them, which
    /// git never sees. Under the repository's of the same name.
    Clone(PathBuf),
    /// `MURDOCK_FRAMEWORKS`, unsigned.
    Dev(PathBuf),
    /// `frameworks/` of the Murdock checkout this binary was built from, read live.
    Checkout(PathBuf),
    /// Murdock's own, inside the program.
    Shipped,
}

/// Whose a pack is, by where it was found: the repository's (committed, this clone's, or the
/// person's `MURDOCK_FRAMEWORKS`, which they wrote for it) or Murdock's own (its checkout's, the
/// catalog's), the same in every repository. One answer, read by every check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    Repository,
    Murdock,
}

impl Source {
    pub fn whose(&self) -> Whose {
        match self {
            Source::Repository(_) | Source::Clone(_) | Source::Dev(_) => Whose::Repository,
            Source::Catalog(_) | Source::Checkout(_) | Source::Shipped => Whose::Murdock,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Source::Catalog(_) => "catalog (signed)".into(),
            Source::Repository(p) => format!("repository ({})", p.display()),
            Source::Clone(p) => format!("yours, this clone only ({})", p.display()),
            Source::Dev(p) => format!("MURDOCK_FRAMEWORKS ({}, unsigned)", p.display()),
            Source::Checkout(p) => format!("{}'s own ({})", crate::brand::NAME, p.display()),
            Source::Shipped => format!("{}'s own", crate::brand::NAME),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Framework {
    pub manifest: Manifest,
    /// Language name → its front-door query text.
    pub queries: BTreeMap<String, String>,
    pub source: Source,
    pub digest: String,
    /// The pack's own folder, where its `tests/` are.
    pub dir: Option<PathBuf>,
}

/// A pack that applies to the repository, with why.
#[derive(Debug, Clone)]
pub struct Applied {
    pub framework: Framework,
    /// `pom.xml: spring-boot-starter-web`, or `no detect rule` for a pack that applies anywhere.
    pub because: String,
    /// The migration globs that hold in this repository: its settings' locations where it names
    /// them, the pack's defaults otherwise.
    pub migrations: Vec<String>,
    /// Where those came from: `src/main/resources/application.yml: spring.flyway.locations`.
    pub migrations_from: Option<String>,
    /// The folders it applies in; empty for the whole repository.
    pub scopes: Vec<String>,
}

impl Applied {
    /// Whether the pack finds front doors in the package `path` is in: it has a query or a spec,
    /// and was detected for a folder holding `path`. `scope.files` is left out: it says which
    /// files of the package hold doors, not which packages the pack reads.
    pub fn reads_doors(&self, path: &str) -> bool {
        self.finds_doors() && self.in_scope(path)
    }

    fn in_scope(&self, path: &str) -> bool {
        self.scopes.is_empty() || self.scopes.iter().any(|s| path.starts_with(&format!("{s}/")))
    }

    /// Whether the pack finds front doors at all: a query or a spec, not only migrations.
    pub fn finds_doors(&self) -> bool {
        !self.framework.queries.is_empty() || !self.framework.manifest.specs.is_empty()
    }

    pub fn covers(&self, path: &str) -> bool {
        let files = &self.framework.manifest.scope.files;
        self.in_scope(path) && (files.is_empty() || files.iter().any(|g| matches(g, path)))
    }
}

fn matches(glob: &str, path: &str) -> bool {
    globset::Glob::new(glob).is_ok_and(|g| g.compile_matcher().is_match(path))
}

/// Every pack this repository can see, and every one that applies to it, with what was found
/// and not loaded.
#[derive(Debug, Clone, Default)]
pub struct Frameworks {
    pub applied: Vec<Applied>,
    /// Loaded, but no detect rule matched.
    pub idle: Vec<Framework>,
    pub refused: Vec<Refusal>,
}

/// A pack, or the catalog, found and not loaded: where, why, and which source it came from, so a
/// repository's own trouble is told apart from Murdock's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The pack's folder, or `catalog`.
    pub what: String,
    /// Why, on one line.
    pub why: String,
    pub source: Source,
}

impl Frameworks {
    /// The names of the packs that loaded, applying here or not.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.applied.iter().map(|a| &a.framework).chain(&self.idle).map(|f| f.manifest.name.as_str())
    }

    /// The query texts for `lang`, each with the pack it came from.
    pub fn queries_for(&self, lang: &str) -> Vec<(&str, &str)> {
        self.applied
            .iter()
            .filter_map(|a| {
                a.framework.queries.get(lang).map(|q| (a.framework.manifest.name.as_str(), q.as_str()))
            })
            .collect()
    }

    /// Pack `name`'s label template for door `kind`.
    pub fn label_for(&self, name: &str, kind: &str) -> Option<&str> {
        self.applied
            .iter()
            .find(|a| a.framework.manifest.name == name)
            .and_then(|a| a.framework.manifest.labels.get(kind))
            .map(String::as_str)
    }

    /// Whether pack `name` applies to the file at `path`: detected for a folder holding it.
    pub fn covers(&self, name: &str, path: &str) -> bool {
        self.applied.iter().any(|a| a.framework.manifest.name == name && a.covers(path))
    }

    /// The client rules for a kind of door, from every applied pack.
    pub fn clients_for(&self, door: &str) -> Vec<&ClientRule> {
        self.applied.iter().flat_map(|a| &a.framework.manifest.clients).filter(|c| c.door == door).collect()
    }

    /// Whether `path` is a migration by any applied pack's globs.
    pub fn is_migration(&self, path: &str) -> bool {
        self.applied.iter().flat_map(|a| &a.migrations).any(|g| matches(g, path))
    }
}

/// The files a change edits as they were before it: the text of each, `None` for one that was not there.
pub type Before = BTreeMap<String, Option<String>>;

static UNCHANGED: Before = Before::new();

/// A checkout as it is, or as it was before a change.
#[derive(Clone, Copy)]
pub(super) struct Checkout<'a> {
    pub root: &'a Path,
    pub before: &'a Before,
}

impl<'a> Checkout<'a> {
    pub fn now(root: &'a Path) -> Self {
        Checkout { root, before: &UNCHANGED }
    }

    pub fn read(&self, path: &str) -> Option<String> {
        match self.before.get(path) {
            Some(text) => text.clone(),
            None => plain::source(&self.root.join(path)),
        }
    }

    /// The files `pattern` names (`expand`).
    fn expand(&self, pattern: &str) -> Vec<String> {
        let mut files = expand(self.root, pattern);
        if pattern.contains('*')
            && !self.before.is_empty()
            && let Ok(glob) = globset::Glob::new(pattern)
        {
            let glob = glob.compile_matcher();
            let seen = |path: &str| {
                let folders = path.rsplit_once('/').map_or("", |(folders, _)| folders);
                let mut folders = folders.split('/').filter(|f| !f.is_empty());
                path.matches('/').count() <= DEPTH
                    && folders.all(|f| !SKIP.contains(&f) && !f.starts_with('.'))
            };
            files.retain(|f| !self.before.contains_key(f));
            let had = self.before.iter().filter(|(path, text)| text.is_some() && seen(path));
            files.extend(had.map(|(path, _)| path.clone()).filter(|path| glob.is_match(path)));
            files.sort();
        }
        files
    }

    /// The repository's committed packs.
    fn packs(&self, dir: &Path, source: &Source) -> Vec<(PathBuf, Result<Framework>)> {
        let inside = format!("{}/", dir.strip_prefix(self.root).unwrap_or(dir).display());
        let mut edited: BTreeMap<&str, Vec<(&str, &Option<String>)>> = BTreeMap::new();
        for (path, text) in self.before {
            let Some((pack, file)) = path.strip_prefix(&inside).and_then(|p| p.split_once('/')) else {
                continue;
            };
            if file == "framework.toml" || file.ends_with(".scm") && !file.contains('/') {
                edited.entry(pack).or_default().push((file, text));
            }
        }
        let mut packs = read_packs(dir, source);
        packs.retain(|(at, _)| !edited.keys().any(|pack| at.ends_with(pack)));
        for (pack, was) in edited {
            let at = dir.join(pack);
            let mut files = pack_files(&at).unwrap_or_default();
            for (file, text) in was {
                match text {
                    Some(text) => _ = files.insert(file.to_string(), text.clone().into_bytes()),
                    None => _ = files.remove(file),
                }
            }
            if files.contains_key("framework.toml") {
                packs.push((at, from_files(files, source.clone())));
            }
        }
        packs
    }
}

/// The packs for the repository at `root`, from every place the module's head names, each kept where its detect rule
/// matches.
pub fn load(root: &Path) -> Frameworks {
    load_in(Checkout::now(root))
}

pub(super) fn load_in(checkout: Checkout) -> Frameworks {
    let root = checkout.root;
    let mut refused = Vec::new();
    let mut by_name: BTreeMap<String, Framework> = BTreeMap::new();
    if let Some(dir) = crate::brand::config_dir().map(|d| d.join("frameworks"))
        && dir.join("catalog.toml").is_file()
    {
        match CATALOG_KEY.ok_or_else(|| anyhow!("this build carries no catalog key")) {
            Ok(key) => match read_catalog(&dir, &key) {
                Ok((packs, bad)) => {
                    refused.extend(bad.into_iter().map(|(w, y)| (w, y, Source::Catalog(dir.clone()))));
                    for f in packs {
                        by_name.insert(f.manifest.name.clone(), f);
                    }
                }
                Err(e) => refused.push(("catalog".into(), format!("{e:#}"), Source::Catalog(dir.clone()))),
            },
            Err(e) => refused.push(("catalog".into(), format!("{e:#}"), Source::Catalog(dir.clone()))),
        }
    }
    for (what, read, source) in ours() {
        match read {
            Ok(f) => {
                by_name.entry(f.manifest.name.clone()).or_insert(f);
            }
            Err(e) => refused.push((what, format!("{e:#}"), source)),
        }
    }
    let own = crate::brand::shared(root, "frameworks");
    // Packs kept out of the repository's history live in the shared git folder
    // (`.git/murdock/frameworks/`), which every worktree of the clone sees; the committed ones
    // go over them.
    let shared = clone_dir(root);
    for (dir, source) in [
        (shared.clone(), Source::Clone(shared.clone().unwrap_or_default())),
        (Some(own.clone()), Source::Repository(own)),
        (std::env::var_os("MURDOCK_FRAMEWORKS").map(PathBuf::from), Source::Dev(PathBuf::new())),
    ] {
        let Some(dir) = dir else { continue };
        let source = match source {
            Source::Dev(_) => Source::Dev(dir.clone()),
            s => s,
        };
        let packs = match source {
            Source::Repository(_) => checkout.packs(&dir, &source),
            _ => read_packs(&dir, &source),
        };
        for (path, read) in packs {
            match read {
                Ok(f) => {
                    by_name.insert(f.manifest.name.clone(), f);
                }
                Err(e) => refused.push((path.display().to_string(), format!("{e:#}"), source.clone())),
            }
        }
    }
    let refused = refused
        .into_iter()
        .map(|(what, why, source)| Refusal { what, why: one_line(&why), source })
        .collect();
    let mut out = Frameworks { refused, ..Frameworks::default() };
    for f in by_name.into_values() {
        match detection(checkout, &f.manifest.detect) {
            Some((because, scopes)) => {
                let (migrations, migrations_from) = migrations_of(root, &f.manifest.paths);
                out.applied.push(Applied { framework: f, because, migrations, migrations_from, scopes })
            }
            None => out.idle.push(f),
        }
    }
    out
}

type Shipped = &'static [(&'static str, &'static [(&'static str, &'static [u8])])];

/// `frameworks/`, put into the program by `build.rs`.
const SHIPPED: Shipped = include!(concat!(env!("OUT_DIR"), "/shipped_frameworks.rs"));

/// Murdock's own packs. A development build reads them live from its checkout, so an edit applies at
/// once; any other build, or one whose checkout is gone, has the ones inside it.
fn ours() -> Vec<(String, Result<Framework>, Source)> {
    #[cfg(debug_assertions)]
    {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frameworks");
        if checkout.join("spring-web").is_dir() {
            let dir = checkout.canonicalize().unwrap_or(checkout);
            let source = Source::Checkout(dir.clone());
            return read_packs(&dir, &source)
                .into_iter()
                .map(|(path, read)| (path.display().to_string(), read, source.clone()))
                .collect();
        }
    }
    shipped()
}

fn shipped() -> Vec<(String, Result<Framework>, Source)> {
    let files = |files: &[(&str, &[u8])]| files.iter().map(|(n, b)| (n.to_string(), b.to_vec())).collect();
    SHIPPED
        .iter()
        .map(|(name, all)| (name.to_string(), from_files(files(all), Source::Shipped), Source::Shipped))
        .collect()
}

/// A parse error as one line, for a list a person reads: TOML's picture of the line and its
/// caret dropped, `framework.toml: TOML parse error at line 4, column 1; unknown field `routes`, …`.
pub(crate) fn one_line(why: &str) -> String {
    let picture = |l: &str| {
        let l = l.trim();
        l.is_empty()
            || l.starts_with('|')
            || l.chars().all(|c| c == '^' || c == ' ')
            || l.split_once(" |").is_some_and(|(n, _)| n.chars().all(|c| c.is_ascii_digit()))
    };
    why.lines().filter(|l| !picture(l)).map(str::trim).collect::<Vec<_>>().join("; ")
}

/// Where a person's own packs for the repository at `root` go: `.git/murdock/frameworks/` of
/// its clone, which every worktree of it reads and git never sees.
pub fn clone_dir(root: &Path) -> Option<PathBuf> {
    crate::brand::clone_own(root, "frameworks")
}

/// Why a pack applies, and the folders it applies in: the folder of every manifest that
/// matched — in a monorepo, the packages that depend on the framework and not their
/// neighbours. An empty list is the whole repository.
fn detection(checkout: Checkout, detect: &Detect) -> Option<(String, Vec<String>)> {
    if detect.files.is_empty() {
        return Some(("no detect rule: applies to every repository".into(), Vec::new()));
    }
    let mut why = None;
    let mut scopes = Vec::new();
    for file in detect.files.iter().flat_map(|f| checkout.expand(f)) {
        let Some(text) = checkout.read(&file) else { continue };
        let hit = if detect.matches.is_empty() {
            Some(format!("{file} exists"))
        } else {
            detect.matches.iter().find(|m| text.contains(m.as_str())).map(|m| format!("{file}: {m}"))
        };
        let Some(hit) = hit else { continue };
        let dir = file.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
        if dir.is_empty() || detect.scope.as_deref() != Some("package") {
            // The root manifest says so: the whole repository.
            return Some((hit, Vec::new()));
        }
        if !scopes.contains(&dir) {
            scopes.push(dir);
        }
        why.get_or_insert(hit);
    }
    let why = why?;
    let more = scopes.len().saturating_sub(1);
    Some((if more > 0 { format!("{why} (+{more} more)") } else { why }, scopes))
}

/// Folders a detect glob never looks in: what they hold is installed, built or vendored.
const SKIP: &[&str] =
    &["node_modules", ".git", "target", "build", "dist", "Pods", ".gradle", "vendor", ".next"];
/// How deep a detect glob looks: a monorepo's `packages/server/package.json` is three down.
const DEPTH: usize = 4;

/// A detect path as the files it names: itself when it has no `*`, else every file under the
/// root it matches, a few folders deep and outside what is installed or built — so
/// `**/package.json` finds the server's manifest inside a monorepo.
fn expand(root: &Path, pattern: &str) -> Vec<String> {
    if !pattern.contains('*') {
        return vec![pattern.to_string()];
    }
    let Ok(glob) = globset::Glob::new(pattern) else { return Vec::new() };
    let matcher = glob.compile_matcher();
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if depth < DEPTH && !SKIP.contains(&name.as_str()) && !name.starts_with('.') {
                    stack.push((path, depth + 1));
                }
            } else if let Ok(rel) = path.strip_prefix(root) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if matcher.is_match(&rel) {
                    out.push(rel);
                }
            }
        }
    }
    out.sort();
    out
}

/// The migration globs for a repository: the first location its settings name, else the
/// pack's defaults.
fn migrations_of(root: &Path, paths: &Paths) -> (Vec<String>, Option<String>) {
    for setting in &paths.settings {
        for file in &setting.files {
            let Some(text) = plain::source(&root.join(file)) else { continue };
            let Some(value) = setting_value(&text, &setting.key, file.ends_with(".properties")) else {
                continue;
            };
            let globs: Vec<String> = value
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| {
                    let v = match (v.strip_prefix("classpath:"), &setting.classpath) {
                        (Some(rest), Some(cp)) => {
                            format!("{}/{}", cp.trim_end_matches('/'), rest.trim_start_matches('/'))
                        }
                        (Some(rest), None) => format!("**/{}", rest.trim_start_matches('/')),
                        (None, _) => v.strip_prefix("filesystem:").unwrap_or(v).to_string(),
                    };
                    let v = if setting.file {
                        v.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_string())
                    } else {
                        v
                    };
                    if v.is_empty() { "**".to_string() } else { format!("{}/**", v.trim_end_matches('/')) }
                })
                .collect();
            if !globs.is_empty() {
                return (globs, Some(format!("{file}: {}", setting.key)));
            }
        }
    }
    (paths.migrations.clone(), None)
}

/// The value of dotted `key` in a settings file: `a.b.c=v` in `.properties`; in YAML either
/// nested by indentation or written dotted. Not a YAML parser — a scalar on its own line is
/// what a location setting is, and anything else is left unread.
fn setting_value(text: &str, key: &str, properties: bool) -> Option<String> {
    let clean = |v: &str| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
    if properties {
        return text.lines().find_map(|l| {
            let (k, v) = l.split_once(['=', ':'])?;
            (k.trim() == key).then(|| clean(v))
        });
    }
    let parts: Vec<&str> = key.split('.').collect();
    // Each open mapping: (its indent, the dotted path to it).
    let mut stack: Vec<(usize, String)> = Vec::new();
    for line in text.lines() {
        let body = line.split(" #").next().unwrap_or(line);
        if body.trim().is_empty() || body.trim_start().starts_with('#') || body.trim() == "---" {
            continue;
        }
        let indent = body.len() - body.trim_start().len();
        while stack.last().is_some_and(|(i, _)| *i >= indent) {
            stack.pop();
        }
        let Some((k, v)) = body.trim().split_once(':') else { continue };
        let path = match stack.last() {
            Some((_, p)) => format!("{p}.{}", k.trim()),
            None => k.trim().to_string(),
        };
        let v = v.trim();
        if v.is_empty() {
            if key.starts_with(&format!("{path}.")) {
                stack.push((indent, path));
            }
            continue;
        }
        if path == key || path.split('.').eq(parts.iter().copied()) {
            return Some(clean(v));
        }
    }
    None
}

/// The packs in `dir`, each read as one of the repository's would be, or why not: for a folder
/// packs are not loaded from, to say what loading them would come to.
pub fn read_folder(dir: &Path) -> Vec<(PathBuf, Result<Framework>)> {
    read_packs(dir, &Source::Repository(dir.to_path_buf()))
}

/// The name a pack goes by, read the one way every check reads it: the `name` of its
/// `framework.toml` where that is TOML with a string `name` and an integer `format`, whatever else
/// it holds or lacks, so a pack of an earlier format or with a key since taken out is still
/// known by its name. `None`: not a pack, as another tool's file would not be.
pub fn pack_name(dir: &Path) -> Option<String> {
    let text = plain::source(&dir.join("framework.toml"))?;
    let table: toml::Table = toml::from_str(&text).ok()?;
    table.get("format")?.as_integer()?;
    Some(table.get("name")?.as_str()?.to_string())
}

/// Every folder under `dir` holding a `framework.toml`, read as a pack from `source`, or why not.
fn read_packs(dir: &Path, source: &Source) -> Vec<(PathBuf, Result<Framework>)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.join("framework.toml").is_file())
        .collect();
    dirs.sort();
    dirs.into_iter().map(|d| (d.clone(), read_pack(&d, source.clone()))).collect()
}

/// The files of a pack: `framework.toml` and one `.scm` per language.
fn pack_files(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for entry in std::fs::read_dir(dir).with_context(|| dir.display().to_string())? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
        if name == "framework.toml" || name.ends_with(".scm") {
            let text = plain::source(&path)
                .with_context(|| format!("{}: no file of text that can be read", path.display()))?;
            files.insert(name, text.into_bytes());
        }
    }
    Ok(files)
}

fn read_pack(dir: &Path, source: Source) -> Result<Framework> {
    let mut f = from_files(pack_files(dir)?, source)?;
    f.dir = Some(dir.to_path_buf());
    Ok(f)
}

/// Every pack the repository at `root` sees, applying or not: what `frameworks test` runs.
pub fn every(root: &Path) -> Vec<Framework> {
    let found = load(root);
    found.applied.into_iter().map(|a| a.framework).chain(found.idle).collect()
}

/// `frameworks` holding `f` alone, applying everywhere: a pack's tests run its own queries
/// whatever the repository around them depends on.
pub fn only(f: Framework) -> Frameworks {
    Frameworks {
        applied: vec![Applied {
            framework: f,
            because: "under test".into(),
            migrations: Vec::new(),
            migrations_from: None,
            scopes: Vec::new(),
        }],
        ..Frameworks::default()
    }
}

/// One sample of a pack's `tests/` and what it should find.
#[derive(Debug, Clone)]
pub struct Sample {
    pub file: PathBuf,
    /// `<file>.doors`, `None` until blessed.
    pub expected: Option<String>,
}

/// The samples in a pack's `tests/`: every file that is not itself an expectation.
pub fn samples(f: &Framework) -> Vec<Sample> {
    let Some(dir) = f.dir.as_ref().map(|d| d.join("tests")) else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<Sample> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_none_or(|e| e != "doors"))
        .map(|file| {
            let expected = plain::source(Path::new(&format!("{}.doors", file.display())));
            Sample { file, expected }
        })
        .collect();
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

fn from_files(files: BTreeMap<String, Vec<u8>>, source: Source) -> Result<Framework> {
    let digest = super::pack::digest_of(files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())));
    let text = |b: &Vec<u8>| String::from_utf8(b.clone()).context("not UTF-8");
    let manifest: Manifest =
        toml::from_str(&text(files.get("framework.toml").context("no framework.toml")?)?)
            .context("framework.toml")?;
    if manifest.format != FORMAT {
        bail!("framework pack format {}; this Murdock reads format {FORMAT}", manifest.format);
    }
    let mut queries = BTreeMap::new();
    for (name, bytes) in &files {
        if let Some(lang) = name.strip_suffix(".scm") {
            queries.insert(lang.to_string(), text(bytes).with_context(|| name.clone())?);
        }
    }
    let paths = &manifest.paths;
    if queries.is_empty()
        && paths.migrations.is_empty()
        && paths.settings.is_empty()
        && manifest.clients.is_empty()
        && manifest.specs.is_empty()
    {
        bail!("{} has no <language>.scm, no [paths] and no [[specs]]: it would find nothing", manifest.name);
    }
    Ok(Framework { manifest, queries, source, digest, dir: None })
}

/// `catalog.toml`: every pack the key vouches for, by digest.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Catalog {
    #[serde(default)]
    pack: Vec<CatalogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CatalogEntry {
    name: String,
    version: String,
    sha256: String,
}

/// The packs a signed catalog in `dir` vouches for: the signature over `catalog.toml` checked
/// first, then each pack's files against the digest the catalog gives it. A pack that does not
/// match is refused alone; a catalog whose signature does not verify loads nothing.
fn read_catalog(dir: &Path, key: &[u8; 32]) -> Result<(Vec<Framework>, Refused)> {
    let body = std::fs::read(dir.join("catalog.toml")).context("catalog.toml")?;
    let sig = std::fs::read_to_string(dir.join("catalog.toml.sig")).context("catalog.toml.sig")?;
    verify_with(key, &body, sig.trim()).context("catalog.toml")?;
    let catalog: Catalog = toml::from_str(std::str::from_utf8(&body)?).context("catalog.toml")?;
    let (mut packs, mut refused) = (Vec::new(), Vec::new());
    for entry in catalog.pack {
        let at = dir.join(&entry.name);
        let read = read_pack(&at, Source::Catalog(at.clone())).and_then(|f| {
            if f.digest != entry.sha256 {
                bail!(
                    "its files hash to {}, not the {} the catalog signed",
                    &f.digest[..12],
                    &entry.sha256[..12.min(entry.sha256.len())]
                );
            }
            if f.manifest.version != entry.version {
                bail!(
                    "the catalog signed {} {}, the pack says {}",
                    entry.name,
                    entry.version,
                    f.manifest.version
                );
            }
            Ok(f)
        });
        match read {
            Ok(f) => packs.push(f),
            Err(e) => refused.push((format!("{} (catalog)", entry.name), format!("{e:#}"))),
        }
    }
    Ok((packs, refused))
}

/// Whether `key`'s other half signed `body`.
pub(super) fn verify_with(key: &[u8; 32], body: &[u8], sig_hex: &str) -> Result<()> {
    let key = VerifyingKey::from_bytes(key).context("the key it is checked with")?;
    let bytes: [u8; 64] = crate::text::unhex(sig_hex)
        .and_then(|b| b.try_into().ok())
        .context("its signature is not 64 bytes of hex")?;
    key.verify(body, &Signature::from_bytes(&bytes)).map_err(|_| anyhow!("its signature does not verify"))
}

/// The signature of `body`, in hex, by the 32-byte hex `seed`.
pub(super) fn sign_with(seed: &str, body: &[u8]) -> Result<String> {
    let seed: [u8; 32] = crate::text::unhex(seed.trim())
        .and_then(|b| b.try_into().ok())
        .context("the key is not 32 bytes of hex")?;
    Ok(crate::text::hex(&SigningKey::from_bytes(&seed).sign(body).to_bytes()))
}

/// Write `catalog.toml` and its signature for every pack under `dir`, signed with the 32-byte
/// hex seed in `seed`. What `scripts/sign-frameworks.sh` runs where the private key lives.
pub fn sign(dir: &Path, seed: &str) -> Result<Vec<String>> {
    let mut catalog = Catalog::default();
    for (path, read) in read_packs(dir, &Source::Dev(dir.to_path_buf())) {
        let f = read.with_context(|| path.display().to_string())?;
        catalog.pack.push(CatalogEntry {
            name: f.manifest.name,
            version: f.manifest.version,
            sha256: f.digest,
        });
    }
    let body = format!(
        "# Framework packs, signed: `{} frameworks sign`. Edited by hand, it no longer verifies.\n\n{}",
        crate::brand::CLI,
        toml::to_string(&catalog)?
    );
    let signature = sign_with(seed, body.as_bytes())?;
    std::fs::write(dir.join("catalog.toml"), &body)?;
    std::fs::write(dir.join("catalog.toml.sig"), signature + "\n")?;
    Ok(catalog.pack.into_iter().map(|e| format!("{} {}", e.name, e.version)).collect())
}

/// A new key: the private seed and the public half, both hex.
pub fn keygen() -> (String, String) {
    let mut seed = [0u8; 32];
    getrandom(&mut seed);
    let key = SigningKey::from_bytes(&seed);
    (crate::text::hex(&seed), crate::text::hex(key.verifying_key().as_bytes()))
}

fn getrandom(buf: &mut [u8]) {
    use std::io::Read as _;
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(buf)).expect("reading /dev/urandom");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_reads_as_one_line_without_the_picture_of_the_file() {
        let toml = "framework.toml: TOML parse error at line 4, column 1\n  |\n4 | routes = []\n  | ^^^^^^\nunknown field `routes`, expected one of `format`\n";
        assert_eq!(
            one_line(toml),
            "framework.toml: TOML parse error at line 4, column 1; unknown field `routes`, expected one of `format`"
        );
        assert_eq!(
            one_line("framework pack format 9; this reads format 1"),
            "framework pack format 9; this reads format 1"
        );
    }

    /// A released build has no checkout to read: what is inside it is what is in `frameworks/`.
    #[test]
    fn the_packs_inside_the_program_are_those_in_the_checkout() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frameworks");
        let told = |all: Vec<Result<Framework>>| -> Vec<_> {
            all.into_iter()
                .map(|f| f.unwrap())
                .map(|f| (f.manifest.name.clone(), f.manifest.version.clone(), f.digest.clone(), f.queries))
                .collect()
        };
        let inside = told(shipped().into_iter().map(|(_, f, _)| f).collect());
        let mut on_disk =
            told(read_packs(&dir, &Source::Checkout(dir.clone())).into_iter().map(|(_, f)| f).collect());
        on_disk.sort();
        assert!(inside.len() >= 15, "{inside:?}");
        assert_eq!(inside, on_disk);
    }

    /// RFC 8032's first Ed25519 vector. A signature is a function of the seed and the message
    /// alone, so this holding is what lets a catalog signed by one version of the signing crate
    /// verify under the next, and a seed kept from before still sign as the same key.
    #[test]
    fn a_seed_signs_as_rfc_8032_says() {
        let seed: [u8; 32] =
            crate::text::unhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
                .unwrap()
                .try_into()
                .unwrap();
        let key = SigningKey::from_bytes(&seed);
        assert_eq!(
            crate::text::hex(key.verifying_key().as_bytes()),
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
        );
        let sig = key.sign(b"").to_bytes();
        assert_eq!(
            crate::text::hex(&sig),
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        );
        verify_with(key.verifying_key().as_bytes(), b"", &crate::text::hex(&sig)).unwrap();
    }

    #[test]
    fn a_flat_route_file_names_its_route() {
        let rule = FileRoutes { root: "src/routes".into(), convention: "flat".into() };
        let r = |p: &str| route_from_file(p, &rule);
        assert_eq!(
            r("packages/app/src/routes/organization.$organizationId.project.$projectId.workspace.new.tsx")
                .as_deref(),
            Some("/organization/:organizationId/project/:projectId/workspace/new")
        );
        assert_eq!(r("src/routes/git-migration.$.tsx").as_deref(), Some("/git-migration/*"));
        assert_eq!(r("src/routes/_index.tsx").as_deref(), Some("/"));
        assert_eq!(r("src/routes/_auth.login.tsx").as_deref(), Some("/login"), "a pathless layout");
        assert_eq!(r("src/routes/concerts_.mine.tsx").as_deref(), Some("/concerts/mine"));
        assert_eq!(r("src/routes/($lang).about.tsx").as_deref(), Some("/:lang?/about"));
        assert_eq!(r("src/routes/sitemap[.]xml.tsx").as_deref(), Some("/sitemap.xml"));
        assert_eq!(r("src/routes/admin.users/route.tsx").as_deref(), Some("/admin/users"));
        assert_eq!(r("src/ui/modals.tsx"), None, "outside the routes folder");
        assert_eq!(r("packages/app/src/root.tsx").as_deref(), Some("/"), "the root route beside the folder");
    }

    #[test]
    fn an_openapi_document_lists_its_operations_in_yaml_and_json() {
        let yaml = "openapi: 3.0.1\ninfo:\n  title: x\npaths:\n  /owners:\n    get:\n      tags: [owner]\n      \
                    operationId: listOwners\n    post:\n      operationId: 'addOwner'  # a comment\n    \
                    parameters:\n      - name: q\n  \"/owners/{ownerId}\":\n    get:\n      operationId: getOwner\n\
                    components:\n  schemas:\n    Owner:\n      operationId: notOne\n";
        assert_eq!(
            openapi_operations(yaml),
            vec![
                ("GET".into(), "/owners".into(), "listOwners".into()),
                ("POST".into(), "/owners".into(), "addOwner".into()),
                ("GET".into(), "/owners/{ownerId}".into(), "getOwner".into()),
            ]
        );
        let json = r#"{"swagger": "2.0", "paths": {"/pets": {"delete": {"operationId": "deletePet"}, "summary": "x"}}}"#;
        assert_eq!(openapi_operations(json), vec![("DELETE".into(), "/pets".into(), "deletePet".into())]);
    }

    fn pack(dir: &Path, name: &str, version: &str) {
        let p = dir.join(name);
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(
            p.join("framework.toml"),
            format!("format = 1\nname = \"{name}\"\nversion = \"{version}\"\n[detect]\nfiles = [\"pom.xml\"]\nmatches = [\"spring-web\"]\n"),
        )
        .unwrap();
        std::fs::write(p.join("java.scm"), "(method_declaration name: (identifier) @name) @door.route\n")
            .unwrap();
    }

    #[test]
    fn a_signed_catalog_loads_and_a_changed_pack_does_not() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        pack(dir, "spring-web", "1.0.0");
        pack(dir, "other", "1.0.0");
        let (seed, public) = keygen();
        sign(dir, &seed).unwrap();
        let key: [u8; 32] = crate::text::unhex(&public).unwrap().try_into().unwrap();
        let (packs, refused) = read_catalog(dir, &key).unwrap();
        assert_eq!(packs.len(), 2);
        assert!(refused.is_empty());

        // One pack's query edited after signing: that pack alone is refused.
        std::fs::write(dir.join("other/java.scm"), "(identifier) @name @door.job\n").unwrap();
        let (packs, refused) = read_catalog(dir, &key).unwrap();
        assert_eq!(packs.len(), 1);
        assert!(refused[0].1.contains("not the"), "{refused:?}");

        // The catalog itself edited: nothing loads.
        let body = std::fs::read_to_string(dir.join("catalog.toml")).unwrap();
        std::fs::write(dir.join("catalog.toml"), body.replace("1.0.0", "9.0.0")).unwrap();
        assert!(read_catalog(dir, &key).is_err());

        // Another key: nothing loads.
        let (_, other) = keygen();
        let other: [u8; 32] = crate::text::unhex(&other).unwrap().try_into().unwrap();
        std::fs::write(dir.join("catalog.toml"), body).unwrap();
        assert!(read_catalog(dir, &other).is_err());
    }

    #[test]
    fn a_pack_found_in_one_package_covers_that_package() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("packages/server")).unwrap();
        std::fs::create_dir_all(root.join("packages/smoke")).unwrap();
        std::fs::write(root.join("packages/server/package.json"), r#"{"dependencies":{"express":"4"}}"#)
            .unwrap();
        let d = Detect {
            files: vec!["**/package.json".into()],
            matches: vec!["\"express\"".into()],
            scope: Some("package".into()),
        };
        let (_, scopes) = detection(Checkout::now(root), &d).unwrap();
        assert_eq!(scopes, ["packages/server"]);
        std::fs::write(root.join("package.json"), r#"{"devDependencies":{"express":"4"}}"#).unwrap();
        let d = Detect {
            files: vec!["package.json".into(), "**/package.json".into()],
            matches: d.matches,
            scope: d.scope,
        };
        assert_eq!(
            detection(Checkout::now(root), &d).unwrap().1,
            Vec::<String>::new(),
            "the root's manifest is the whole repository"
        );
    }

    #[test]
    fn a_pack_applies_where_its_detect_rule_matches() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let d = Detect { files: vec!["pom.xml".into()], matches: vec!["spring-web".into()], scope: None };
        assert_eq!(detection(Checkout::now(root), &d).map(|(w, _)| w), None);
        std::fs::write(root.join("pom.xml"), "<artifactId>spring-boot-starter-web</artifactId>").unwrap();
        assert_eq!(detection(Checkout::now(root), &d).map(|(w, _)| w), None, "a different artifact");
        std::fs::write(root.join("pom.xml"), "<artifactId>spring-web</artifactId>").unwrap();
        assert_eq!(
            detection(Checkout::now(root), &d).map(|(w, _)| w).as_deref(),
            Some("pom.xml: spring-web")
        );
    }

    #[test]
    fn a_setting_is_read_from_properties_and_yaml_nested_or_dotted() {
        assert_eq!(
            setting_value("a=1\nspring.flyway.locations = classpath:db/x\n", "spring.flyway.locations", true)
                .as_deref(),
            Some("classpath:db/x")
        );
        let nested = "server:\n  port: 8080\nspring:\n  datasource:\n    url: x\n  flyway:\n    locations: classpath:db/custom,classpath:db/more # two\n";
        assert_eq!(
            setting_value(nested, "spring.flyway.locations", false).as_deref(),
            Some("classpath:db/custom,classpath:db/more")
        );
        assert_eq!(
            setting_value("spring.flyway.locations: \"db/x\"\n", "spring.flyway.locations", false).as_deref(),
            Some("db/x")
        );
        assert_eq!(
            setting_value("spring:\n  liquibase:\n    enabled: true\n", "spring.flyway.locations", false),
            None
        );
    }

    #[test]
    fn a_repositorys_location_replaces_the_default() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("src/main/resources")).unwrap();
        let paths = Paths {
            migrations: vec!["**/db/migration/**".into()],
            settings: vec![Setting {
                key: "spring.flyway.locations".into(),
                files: vec!["src/main/resources/application.yml".into()],
                classpath: Some("src/main/resources".into()),
                file: false,
            }],
        };
        assert_eq!(migrations_of(root, &paths), (vec!["**/db/migration/**".to_string()], None));
        std::fs::write(
            root.join("src/main/resources/application.yml"),
            "spring:\n  flyway:\n    locations: classpath:sql/schema\n",
        )
        .unwrap();
        let (globs, from) = migrations_of(root, &paths);
        assert_eq!(globs, ["src/main/resources/sql/schema/**"]);
        assert!(from.unwrap().contains("spring.flyway.locations"));
    }

    /// The packs a build ships (`frameworks/`) and the ones this repository has for itself.
    fn packs_here() -> Vec<(PathBuf, Result<Framework>)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let all = [root.join("frameworks"), crate::brand::shared(&root, "frameworks")].map(|dir| {
            let found = read_packs(&dir, &Source::Dev(dir.clone()));
            assert!(!found.is_empty(), "{}", dir.display());
            found
        });
        all.into_iter().flatten().collect()
    }

    /// Every pack here finds in its `tests/` what its `.doors` files say.
    #[test]
    fn the_repositorys_framework_packs_pass_their_tests() {
        for (_, read) in packs_here() {
            let f = read.unwrap();
            for sample in samples(&f) {
                let name = sample.file.file_name().unwrap().to_string_lossy().into_owned();
                let Some(lang) = crate::intel::Lang::of_path(&name) else { continue };
                if lang.language().is_none() {
                    continue;
                }
                let text = std::fs::read_to_string(&sample.file).unwrap();
                let got =
                    crate::intel::entrypoints::doors_in_text(lang, &name, &text, &only(f.clone())).join("\n");
                let expected = sample.expected.unwrap_or_else(|| {
                    panic!("{}: {name} has no .doors; run `frameworks test --bless`", f.manifest.name)
                });
                assert_eq!(got.trim_end(), expected.trim_end(), "{} tests/{name}", f.manifest.name);
            }
        }
    }

    /// Every pack here reads, and every query compiles against its grammar.
    #[test]
    fn the_repositorys_framework_packs_read_and_compile() {
        for (path, read) in packs_here() {
            let f = read.unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
            for (lang, query) in &f.queries {
                let Some(l) = crate::intel::Lang::named(lang) else { continue };
                let Some(language) = l.language() else { continue };
                tree_sitter::Query::new(&language, query)
                    .unwrap_or_else(|e| panic!("{} {lang}.scm: {e}", f.manifest.name));
            }
        }
    }
}
