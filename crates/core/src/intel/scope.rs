//! What a name means in a Rust file: the declaration the file itself makes, or the one its `use` lines
//! lead to, through other names (`as`), modules that hand it on (`pub use`) and wildcards. In Rust
//! nothing else brings a name in, so a type of the same name in the next file is another type.
//!
//! Law: `oracle_intel_names`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::deps::plain;
use super::imports::{KEPT, child_module, leaves, parent_modules};
use super::index::{Entry, Index};
use super::symbols::{Kind, Symbol};

/// What a name written in a file is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meant {
    /// What this file of the repository declares, by the name it has there.
    At { path: String, name: String },
    /// A library's, as its path starts at a crate that is not the repository's, or of another kind than was
    /// asked for. A name that a file of the repository does not show is `Unknown`: a macro may declare it.
    Outside,
    /// The file neither declares nor brings in such a name.
    Unbound,
    /// The files read do not say which: not Rust, a module whose file is not known, two of one name.
    Unknown,
}

/// The repository's crates by the name a path writes.
#[derive(Debug, Default, Clone)]
pub struct Crates {
    /// Name to the file a path into it starts in.
    named: BTreeMap<String, String>,
    /// Folders with a `src` whose name no manifest gives: a package is mostly called after its folder,
    /// with the project's name in front.
    unnamed: BTreeSet<String>,
}

impl Crates {
    /// The crates of the Rust `files` of the checkout at `root`, by the manifests in the folders above
    /// them, and by the names that a manifest gives a dependency (`base = { package = "app-base" }`).
    pub fn read<'a>(root: &Path, files: impl Iterator<Item = &'a str>) -> Crates {
        let mut out = Crates::default();
        let mut renamed: Vec<(String, String)> = Vec::new();
        let mut folders: BTreeSet<String> = BTreeSet::new();
        for file in files.filter(|f| f.ends_with(".rs")) {
            let mut at = file;
            while !at.is_empty() {
                at = at.rsplit_once('/').map_or("", |(above, _)| above);
                if !folders.insert(at.to_string()) {
                    break;
                }
            }
        }
        let sources: BTreeSet<String> =
            folders.iter().filter_map(|f| Some(f.strip_suffix("/src")?.to_string())).collect();
        for folder in folders {
            let text = plain::source(&root.join(&folder).join("Cargo.toml")).unwrap_or_default();
            let manifest: toml::Table = text.parse().unwrap_or_default();
            let of = |table: &str, key: &str| manifest.get(table)?.get(key)?.as_str();
            match of("lib", "name").or_else(|| of("package", "name")) {
                Some(name) => {
                    let start = of("lib", "path").unwrap_or("src/lib.rs").trim_start_matches("./");
                    let within = if folder.is_empty() { String::new() } else { format!("{folder}/") };
                    out.named.insert(as_written(name), format!("{within}{start}"));
                }
                None if sources.contains(&folder) => drop(out.unnamed.insert(folder)),
                None => {}
            }
            let workspace = manifest.get("workspace").and_then(|w| w.as_table());
            let dependencies = ["dependencies", "dev-dependencies", "build-dependencies"]
                .iter()
                .filter_map(|t| manifest.get(*t)?.as_table())
                .chain(workspace.and_then(|w| w.get("dependencies")?.as_table()));
            for (name, dependency) in dependencies.flatten() {
                if let Some(package) = dependency.get("package").and_then(|p| p.as_str()) {
                    renamed.push((as_written(name), as_written(package)));
                }
            }
        }
        for (name, package) in renamed {
            if let Some(start) = out.named.get(&package).cloned() {
                out.named.entry(name).or_insert(start);
            }
        }
        out
    }

    /// The file a path into the crate `name` starts in; `Err` where a crate without a manifest might be it.
    fn start(&self, name: &str) -> Result<Option<String>, ()> {
        if let Some(start) = self.named.get(name) {
            return Ok(Some(start.clone()));
        }
        let called = |f: &&String| {
            let last = as_written(f.rsplit('/').next().unwrap_or(f));
            name.strip_suffix(last.as_str()).is_some_and(|rest| rest.is_empty() || rest.ends_with('_'))
        };
        match self.unnamed.iter().filter(called).max_by_key(|f| f.len()) {
            Some(folder) => Ok(Some(format!("{folder}/src/lib.rs"))),
            None if self.unnamed.is_empty() => Ok(None),
            None => Err(()),
        }
    }
}

/// A package's name as a path writes it.
fn as_written(name: &str) -> String {
    name.replace('-', "_")
}

/// One leaf of a file's imports: its path, a wildcard without its `*`, and the name it binds, `*` for a
/// wildcard.
#[derive(Debug)]
struct Way {
    path: Vec<String>,
    binds: String,
}

/// What a question asks: the file, what it writes, and whether a type or a value.
type Question = (String, String, bool);

/// What was read and answered for one index. A walk asks the same of the same file thousands of times.
#[derive(Debug, Default)]
pub struct Answered {
    ways: Mutex<HashMap<String, Arc<Vec<Way>>>>,
    meant: Mutex<HashMap<Question, Meant>>,
}

impl Clone for Answered {
    fn clone(&self) -> Self {
        Answered::default()
    }
}

/// The names of the declarations asked for: of types, or of values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Types,
    Values,
}

impl Wanted {
    fn is(self, kind: Kind) -> bool {
        match self {
            Wanted::Types => kind.is_type() && kind != Kind::Impl,
            Wanted::Values => {
                let other =
                    matches!(kind, Kind::Impl | Kind::Module | Kind::Variant | Kind::Field | Kind::Macro);
                !kind.is_type() && !other
            }
        }
    }
}

/// Whether `s` is one word of a path, with nothing beside it.
fn is_plain(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// The import `line` without what is said beside its names.
fn without_comments(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("//").into_iter().chain(rest.find("/*")).min() {
        out.push_str(&rest[..at]);
        let end = if rest[at..].starts_with("//") { "\n" } else { "*/" };
        rest = rest[at..].split_once(end).map_or("", |(_, after)| after);
        out.push(' ');
    }
    out + rest
}

/// What the imports of `file` bring in, or `None` where one cannot be read.
fn ways(answered: &Answered, path: &str, file: &Entry) -> Option<Arc<Vec<Way>>> {
    if let Some(known) = answered.ways.lock().unwrap_or_else(|e| e.into_inner()).get(path) {
        return Some(known.clone());
    }
    if file.imports.iter().any(|l| l.chars().count() >= KEPT) {
        return None;
    }
    let mut out = Vec::new();
    for line in file.imports.iter().filter(|l| !l.contains("extern crate")) {
        let line = without_comments(line);
        for (whole, alias) in leaves(&line)? {
            let mut path: Vec<String> = whole.split("::").map(|s| s.trim().to_string()).collect();
            let last = path.last().cloned().unwrap_or_default();
            if last == "*" {
                path.pop();
            }
            if path.is_empty() || !path.iter().all(|s| is_plain(s)) {
                return None;
            }
            // `as _` brings a trait's methods in and binds no name.
            if alias != Some("_") {
                out.push(Way { path, binds: alias.map_or(last, str::to_string) });
            }
        }
    }
    let out = Arc::new(out);
    answered.ways.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_string(), out.clone());
    Some(out)
}

/// `look_up`, answered once for each question.
pub fn meant(
    index: &Index,
    crates: &Crates,
    answered: &Answered,
    site: &str,
    written: &str,
    wanted: Wanted,
) -> Meant {
    if !site.ends_with(".rs") {
        return Meant::Unknown;
    }
    let question = (site.to_string(), written.to_string(), wanted == Wanted::Types);
    if let Some(known) = answered.meant.lock().unwrap_or_else(|e| e.into_inner()).get(&question) {
        return known.clone();
    }
    let found = look_up(index, crates, answered, site, written, wanted);
    answered.meant.lock().unwrap_or_else(|e| e.into_inner()).insert(question, found.clone());
    found
}

/// How many names one question looks up before it is given up as unknown.
const LOOKED_UP: usize = 200;

/// A name still to look up: `segs` in the module that is the file `path`.
struct Todo {
    path: String,
    segs: Vec<String>,
    /// It starts a path there, so it may also be a crate, `crate`, `self` or `super`.
    first: bool,
    /// It is one of several ways that need not all lead somewhere: a wildcard, or a crate with two roots.
    maybe: bool,
    /// A wildcard of this very file made it.
    wild: bool,
    /// The `use`s gone through, each by its file and place: none leads to itself (`use super::land::plan as
    /// land` is not where its own `land` comes from).
    through: Vec<(String, usize)>,
}

/// What `written` (`Plan`, `fold::Plan`) means in the file `site`, of the declarations at the top of a
/// file or a module that are `wanted`.
fn look_up(
    index: &Index,
    crates: &Crates,
    answered: &Answered,
    site: &str,
    written: &str,
    wanted: Wanted,
) -> Meant {
    let segs: Vec<String> =
        written.split("::").map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
    if segs.is_empty() || !segs.iter().all(|s| is_plain(s)) || segs[0] == "Self" {
        return Meant::Unknown;
    }
    let alone = segs.len() == 1;
    let mut found: BTreeSet<(String, String)> = BTreeSet::new();
    // Whether a way led to a library: for certain, unless a wildcard brings the name in, or by a wildcard.
    let (mut led_out, mut else_out, mut maybe_out) = (false, false, false);
    // And whether one led to a file of the repository that does not show the name.
    let (mut lost, mut maybe_lost) = (false, false);
    let mut seen: BTreeSet<(String, Vec<String>, bool)> = BTreeSet::new();
    let mut todo = vec![Todo {
        path: site.to_string(),
        segs,
        first: true,
        maybe: false,
        wild: false,
        through: Vec::new(),
    }];
    while let Some(Todo { path, segs, first, maybe, wild, through }) = todo.pop() {
        if !seen.insert((path.clone(), segs.clone(), first)) {
            continue;
        }
        let Some(file) = index.files.get(&path).filter(|f| !f.skipped) else { return Meant::Unknown };
        let Some(ways) = ways(answered, &path, file).filter(|_| seen.len() <= LOOKED_UP) else {
            return Meant::Unknown;
        };
        let (head, rest) = (segs[0].as_str(), &segs[1..]);
        let inline = inline_modules(index, file, &path);
        if first && !rest.is_empty() && matches!(head, "crate" | "self" | "super") {
            let mut from: Vec<String> = match head {
                "self" => vec![path.clone()],
                "crate" => roots(index, &path),
                _ => parents(index, &path),
            };
            // In a module written inside the file, `super` is the file.
            if head == "super" && !inline.is_empty() {
                from.push(path.clone());
            }
            if from.is_empty() {
                return Meant::Unknown;
            }
            let maybe = maybe || from.len() > 1;
            let first = rest[0] == "super";
            let on = |path| Todo {
                path,
                segs: rest.to_vec(),
                first,
                maybe,
                wild: false,
                through: through.clone(),
            };
            todo.extend(from.into_iter().map(on));
            continue;
        }
        let (mut hit, mut outside) = (false, false);
        if rest.is_empty() {
            // One inside a function or a module of the file counts too: beside another of the name,
            // nothing is certain.
            if declares(file, head, |k| wanted.is(k)) {
                hit = true;
                found.insert((path.clone(), head.to_string()));
            } else if !(alone && seen.len() == 1) && declares(file, head, |k| k != Kind::Macro) {
                // The module `plan` where the function is asked for: known, and not it.
                hit = true;
                if maybe {
                    maybe_out = true;
                } else {
                    else_out = true;
                }
            }
        } else if declares(file, head, |k| k == Kind::Module) {
            hit = true;
            let children = child_module(&path, head).filter(|c| index.files.contains_key(c));
            let children: Vec<String> = children.collect();
            if children.is_empty() {
                // Written inside this file, or in one that `#[path]` or a build script names.
                let within = |s: &&Symbol| s.parent.is_some_and(|p| file.symbols[p].name == head);
                let of_name = |s: &&Symbol| rest.len() == 1 && s.name == rest[0] && wanted.is(s.kind);
                if !file.symbols.iter().filter(of_name).any(|s| within(&s)) {
                    return Meant::Unknown;
                }
                found.insert((path.clone(), rest[0].clone()));
            }
            let on = |path| Todo {
                path,
                segs: rest.to_vec(),
                first: false,
                maybe,
                wild: false,
                through: through.clone(),
            };
            todo.extend(children.into_iter().map(on));
        } else if declares(file, head, |k| k.is_type()) {
            // What a type holds (`use Shape::*`) is not at the top of a module.
            hit = true;
        }
        let mut wildcards: Vec<Vec<String>> = Vec::new();
        for (at, brought) in ways.iter().enumerate() {
            let mut way = brought.path.clone();
            if brought.binds == "*" {
                wildcards.push(way);
            } else if brought.binds == head && !through.contains(&(path.clone(), at)) {
                way.extend_from_slice(rest);
                // `use base;` names the crate, which is looked up below.
                if way != segs {
                    hit = true;
                    let through = [through.as_slice(), &[(path.clone(), at)]].concat();
                    todo.push(Todo {
                        path: path.clone(),
                        segs: way,
                        first: true,
                        maybe,
                        wild: false,
                        through,
                    });
                }
            }
        }
        if !hit && first && !rest.is_empty() {
            match crates.start(head) {
                Err(()) => return Meant::Unknown,
                Ok(Some(path)) => {
                    hit = true;
                    todo.push(Todo {
                        path,
                        segs: rest.to_vec(),
                        first: false,
                        maybe,
                        wild: false,
                        through: through.clone(),
                    });
                }
                // Another crate's, unless a wildcard here brings in a module of the name.
                Ok(None) => outside = true,
            }
        }
        if hit {
            continue;
        }
        // Through one wildcard to a name that another brings in: only those that say where they start.
        let rooted = |way: &Vec<String>| matches!(way[0].as_str(), "crate" | "self" | "super");
        wildcards.retain(|way| !wild || rooted(way));
        let nowhere = wildcards.is_empty();
        for mut way in wildcards {
            way.extend_from_slice(&segs);
            todo.push(Todo {
                path: path.clone(),
                segs: way,
                first: true,
                maybe: true,
                wild: true,
                through: through.clone(),
            });
        }
        if alone && seen.len() == 1 {
            continue;
        }
        match (outside, nowhere, maybe) {
            (true, true, false) => led_out = true,
            (true, false, false) => else_out = true,
            (true, _, true) => maybe_out = true,
            (false, true, false) => lost = true,
            (false, true, true) => maybe_lost = true,
            (false, false, _) => {}
        }
    }
    let mut found = found.into_iter();
    match (found.next(), found.next()) {
        (Some((path, name)), None) if !led_out => Meant::At { path, name },
        (Some(_), _) => Meant::Unknown,
        (None, _) if lost => Meant::Unknown,
        (None, _) if led_out || else_out => Meant::Outside,
        (None, _) if maybe_lost => Meant::Unknown,
        (None, _) if maybe_out => Meant::Outside,
        (None, _) => Meant::Unbound,
    }
}

/// Whether the file declares something called `name` that is `wanted`, not inside a type.
fn declares(file: &Entry, name: &str, wanted: impl Fn(Kind) -> bool) -> bool {
    file.symbols.iter().any(|s| s.name == name && wanted(s.kind) && !in_a_type(file, s))
}

/// Whether `symbol` belongs to a type, a trait or a variant, where only `Type::name` reaches it.
fn in_a_type(file: &Entry, symbol: &Symbol) -> bool {
    let kind = symbol.parent.map(|p| file.symbols[p].kind);
    kind.is_some_and(|k| k.is_type() || matches!(k, Kind::Impl | Kind::Variant))
}

/// The modules whose code is in the file itself (`mod tests { … }`).
fn inline_modules<'a>(index: &Index, file: &'a Entry, path: &str) -> Vec<&'a str> {
    let modules = file.symbols.iter().filter(|s| s.kind == Kind::Module).map(|s| s.name.as_str());
    modules.filter(|m| !child_module(path, m).any(|c| index.files.contains_key(&c))).collect()
}

/// The files a path starting at `crate` starts in, for the file `path`.
fn roots(index: &Index, path: &str) -> Vec<String> {
    let folder = match path.rfind("/src/") {
        Some(at) => &path[..at + "/src/".len()],
        None if path.starts_with("src/") => "src/",
        None => return Vec::new(),
    };
    if path[folder.len()..].starts_with("bin/") {
        return Vec::new();
    }
    let roots = ["lib.rs", "main.rs"].map(|f| format!("{folder}{f}"));
    roots.into_iter().filter(|r| index.files.contains_key(r)).collect()
}

/// The files that declare the file `path` as a module of theirs.
fn parents(index: &Index, path: &str) -> Vec<String> {
    let Some((above, name)) = parent_modules(path) else { return Vec::new() };
    let says = |p: &String| index.files.get(p).is_some_and(|f| declares(f, name, |k| k == Kind::Module));
    above.into_iter().filter(says).collect()
}
