//! A name a library declares: what ⌘-click finds when the declaration is not in the checkout.
//!
//! No index of the dependencies is built. The file the name was clicked in already says where
//! the name comes from — `import com.google.gson.GsonBuilder;`, `use serde::Deserialize;`,
//! `import { z } from "zod"` — so the import is read, the library it names is found where the
//! build tool keeps it on this machine, and the one file the import points at is parsed. A
//! click costs a few file reads and one parse, not an index of every dependency.
//!
//! Every ecosystem is data: a spec (`deps/<name>.toml`, `spec.rs`) says how its imports read,
//! where its libraries sit, how a version is chosen and where the docs are. When the source is
//! not on the machine the answer says so, with what was looked through, a link to the docs and
//! the command that would fetch it — never an empty card.

pub mod archive;
pub mod library;
mod link;
pub mod locate;
pub mod lock;
mod outside;
pub mod plain;
pub mod registry;
pub mod spec;
pub mod xmldoc;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::lang::Lang;
use super::peek::{Declaration, MAX, Why};
use super::shortcuts::{Lead, Shortcuts};
use super::symbols::{Kind, Symbol, import_statements};
use crate::text::fnv;
pub use library::{Fetched, InLock, Want};
pub use locate::{Ctx, Root};
pub use outside::{Head, is_a_library_s};
pub use spec::Spec;

/// Where a library declaration came from: what the card prints over its code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    /// `gson`, `serde`, `@stripe/stripe-js`.
    pub package: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The ecosystem's label: `Maven / Gradle`.
    pub ecosystem: String,
    /// The file on disk the excerpt was read from. A file out of an archive is written under
    /// the cache first, so an editor can open it like any other.
    pub file: PathBuf,
    /// Where the library is: its folder, or the archive.
    pub home: PathBuf,
    /// The import line that led here.
    pub import: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs: Option<String>,
    /// How it came, where it is not installed and was fetched for a click.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched: Option<Fetched>,
}

impl Library {
    /// `gson 2.10.1`.
    pub fn label(&self) -> String {
        label(&self.package, self.version.as_deref())
    }
}

/// Why a library name has no declaration to show, and what would give it one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unresolved {
    /// The import line the name came in by, when there is one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub import: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub ecosystem: String,
    pub reason: String,
    /// The places looked through, as the spec writes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looked: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch: Option<String>,
    /// What the project's lock file says of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<InLock>,
    /// What was found is only the line on which another library hands the name on from this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_handed_on: bool,
}

impl Unresolved {
    /// All of it in one line: what is not here, whether anybody was asked for it, and what would get it.
    pub fn says(&self) -> String {
        let line = self.says_of_it();
        match &self.fetch {
            Some(fetch) => {
                let (run, more) = fetch.split_at(fetch.find(',').unwrap_or(fetch.len()));
                format!("{line}. To get it: `{run}`{more}.")
            }
            None => format!("{line}."),
        }
    }

    /// The same without the command that would get it, and without a full stop.
    fn says_of_it(&self) -> String {
        let line = &self.reason;
        let lock = self.lock.as_ref().map(|lock| (&lock.not_asked, &lock.failed));
        match lock {
            Some((Some(why), _)) => format!("{line}. {why}, so its code was not fetched"),
            Some((None, Some(why))) => format!("{line}, and its code did not come: {why}"),
            _ => line.clone(),
        }
    }

    /// The library whose code may be fetched for it with no more than the click.
    pub fn want(&self) -> Option<&Want> {
        let lock = self.lock.as_ref().filter(|lock| lock.asks.is_none() && !self.is_handed_on)?;
        lock.want.as_deref()
    }

    /// The library that a press on that offer fetches, once the yes to it was kept.
    pub fn pressed(&self) -> Option<&Want> {
        self.lock.as_ref().filter(|lock| lock.asks.is_none())?.want.as_deref()
    }

    /// The library whose code is fetched after one more press, where that is asked for: in a line, and which it is.
    pub fn offer(&self) -> Option<(String, &Want)> {
        let lock = self.lock.as_ref().filter(|lock| lock.asks.is_some() || self.is_handed_on)?;
        let from = self.is_handed_on.then(|| format!("{}.", self.reason));
        let says: Vec<String> = from.into_iter().chain(lock.question()).collect();
        Some((says.join(" "), lock.want.as_deref()?))
    }
}

/// What one lookup found.
#[derive(Debug, Clone, Default)]
pub struct Resolved {
    pub found: Vec<Declaration>,
    /// Also beside `found`, where that is only the line that hands the name on (`Unresolved::is_handed_on`).
    pub miss: Option<Unresolved>,
}

/// One thing an import puts in scope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brought {
    pub spec: usize,
    pub import: String,
    /// The import path as written, package and module in one.
    pub written: String,
    pub package: Option<String>,
    /// The path inside the package, in segments.
    pub module: Vec<String>,
    /// The declaration's own name; `None` where the import brings the module itself.
    pub name: Option<String>,
    /// The name it is known by in the file, where that differs.
    pub alias: Option<String>,
    /// Brings everything the module declares (`import a.*`, `import Alamofire`).
    pub wildcard: bool,
    /// Brings what the module is as a whole, under a name the file chose: `import dayjs from "dayjs"`.
    pub is_whole: bool,
    /// The name a module import binds (`serde_json`, `np`, `gin`).
    pub binds: Option<String>,
    pub implicit: bool,
}

impl Brought {
    /// The name the file uses for it.
    pub fn bound(&self) -> Option<&str> {
        self.alias.as_deref().or(self.name.as_deref()).or(self.binds.as_deref())
    }
}

/// What is said of a name in what comes with a language, `of`, where its source is not here.
pub(super) fn without_its_source(of: &str) -> String {
    format!("comes with {of}, whose source is not installed here")
}

/// Whitespace folded to single spaces, so a multi-line import reads as one.
fn folded(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What one import statement brings, read with every rule of `spec` until one matches.
pub fn read_import(spec_ix: usize, spec: &Spec, statement: &str, implicit: bool) -> Vec<Brought> {
    let whole = read_one(spec_ix, spec, &folded(statement), implicit);
    if !whole.is_empty() || !statement.contains('\n') {
        return whole;
    }
    // A grammar that hands back a run of imports as one node (Kotlin's `import_list`): each
    // line on its own.
    statement.lines().flat_map(|l| read_one(spec_ix, spec, &folded(l), implicit)).collect()
}

fn read_one(spec_ix: usize, spec: &Spec, line: &str, implicit: bool) -> Vec<Brought> {
    let line = line.to_string();
    let mut out = Vec::new();
    for (re, rule) in &spec.imports {
        let mut matched = false;
        for m in re.captures_iter(&line) {
            matched = true;
            let get = |n: &str| m.name(n).map(|v| v.as_str().trim().to_string()).filter(|v| !v.is_empty());
            let package = get("package");
            if package.as_deref().is_some_and(|p| spec.is_local(p)) {
                continue;
            }
            let written: Vec<String> = [package.clone(), get("module")].into_iter().flatten().collect();
            let module: Vec<String> = get("module")
                .map(|m| {
                    m.split(rule.separator.as_str()).filter(|s| !s.is_empty()).map(str::to_string).collect()
                })
                .unwrap_or_default();
            let base = Brought {
                spec: spec_ix,
                import: line.clone(),
                written: written.join(&rule.separator),
                package: package.clone(),
                module: module.clone(),
                implicit,
                ..Brought::default()
            };
            let before = out.len();
            if let Some(d) = get("default") {
                out.push(Brought { name: Some(d), is_whole: true, ..base.clone() });
            }
            if let Some(ns) = get("namespace") {
                out.push(Brought { alias: Some(ns), wildcard: true, ..base.clone() });
            }
            if let Some(names) = get("names") {
                list(&names, &rule.separator, &module, &base, &mut out);
            }
            if let Some(name) = get("name") {
                let wildcard = name == "*";
                out.push(Brought {
                    name: (!wildcard).then_some(name),
                    alias: get("alias"),
                    wildcard,
                    ..base.clone()
                });
            }
            if out.len() == before {
                // A module import: `use serde_json;`, `import numpy as np`, `import Alamofire`.
                let path: Vec<String> = package
                    .iter()
                    .flat_map(|p| p.split(rule.separator.as_str()).map(str::to_string))
                    .chain(module.iter().cloned())
                    .filter(|s| !s.is_empty())
                    .collect();
                let binds = match rule.binds {
                    spec::Binds::Package => package.clone().or_else(|| module.last().cloned()),
                    spec::Binds::First => path.first().cloned(),
                    // `go.yaml.in/yaml/v3` is `yaml`: a version on the end is not the name.
                    spec::Binds::Last => {
                        let drop = rule.binds_drop.as_deref().and_then(|d| regex::Regex::new(d).ok());
                        path.iter()
                            .rev()
                            .map(|seg| match &drop {
                                Some(d) => d.replace_all(seg, "").into_owned(),
                                None => seg.clone(),
                            })
                            .find(|seg| !seg.is_empty())
                    }
                };
                out.push(Brought { alias: get("alias"), binds, wildcard: rule.whole, ..base.clone() });
            } else if rule.whole {
                for b in &mut out[before..] {
                    b.wildcard |= b.name.is_none();
                }
            }
        }
        if matched {
            break;
        }
    }
    out
}

/// `a, b as c, d::{e, f}, self, type T`: each item of a braced import list, nested lists in place,
/// walked with a stack so a deep one cannot overflow it.
fn list(names: &str, sep: &str, module: &[String], base: &Brought, out: &mut Vec<Brought>) {
    let mut todo: Vec<(&str, Vec<String>)> = Vec::new();
    todo.extend(items(names).into_iter().rev().map(|i| (i, module.to_vec())));
    while let Some((item, module)) = todo.pop() {
        let item = item.trim().trim_start_matches("type ").trim();
        if item.is_empty() {
            continue;
        }
        if let Some(open) = item.find('{') {
            let prefix = item[..open].trim_end_matches(sep).trim();
            let inner = item[open + 1..].trim_end_matches('}');
            let mut deeper = module.clone();
            deeper.extend(prefix.split(sep).filter(|s| !s.is_empty()).map(str::to_string));
            todo.extend(items(inner).into_iter().rev().map(|i| (i, deeper.clone())));
            continue;
        }
        // `{ a: b }` of a `require` renames as `{ a as b }` does.
        let (path, alias) = match item.split_once(" as ").or_else(|| item.split_once(": ")) {
            Some((p, a)) => (p.trim(), Some(a.trim().to_string())),
            None => (item, None),
        };
        let mut segs: Vec<String> = path.split(sep).filter(|s| !s.is_empty()).map(str::to_string).collect();
        let Some(last) = segs.pop() else { continue };
        let mut at = module;
        at.extend(segs);
        match last.as_str() {
            "*" => out.push(Brought { module: at, wildcard: true, ..base.clone() }),
            "self" => {
                let binds = alias.clone().or_else(|| at.last().cloned()).or_else(|| base.package.clone());
                out.push(Brought { module: at, binds, alias, ..base.clone() })
            }
            _ => out.push(Brought { module: at, name: Some(last), alias, ..base.clone() }),
        }
    }
}

/// The top-level items of a comma-separated list, brackets kept whole.
fn items(names: &str) -> Vec<&str> {
    let mut depth = 0;
    let mut start = 0;
    let mut items = Vec::new();
    for (i, c) in names.char_indices() {
        match c {
            '{' | '(' => depth += 1,
            '}' | ')' => depth -= 1,
            ',' if depth == 0 => {
                items.push(&names[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    items.push(&names[start..]);
    items
}

/// Every import statement of a file, with those of a language whose grammar has no word for them.
fn all_statements(specs: &[Spec], lang: Lang, text: &str) -> Vec<String> {
    let mut all = import_statements(lang, text);
    for re in specs.iter().filter_map(|s| s.statement.as_ref()) {
        all.extend(re.find_iter(text).map(|m| m.as_str().trim().to_string()));
    }
    all
}

/// Names the package that `b` is of, where only the lock file says it, and where in it the module is: in each folder that
/// the package has for it, the closest first. Empty: it says nothing, so it is the project's own or nobody's.
fn placed(ctx: &Ctx, spec: &Spec, b: Brought) -> Vec<Brought> {
    let separator = if b.module.is_empty() { "" } else { spec.separator() };
    let path =
        format!("{}{separator}{}", b.module.join(spec.separator()), b.name.as_deref().unwrap_or_default());
    let Some(locked) = library::whose(ctx, spec, &path) else { return Vec::new() };
    let held = locked.holds.iter().filter(|(space, _)| path.starts_with(space.as_str()));
    let mut held: Vec<_> = held.collect();
    held.sort_by_key(|(space, _)| std::cmp::Reverse(space.len()));
    let b = Brought { package: Some(locked.package.clone()), ..b };
    if held.is_empty() {
        return vec![b];
    }
    let in_folder = |(space, folder): &(String, String)| {
        let taken = space.split(spec.separator()).filter(|s| !s.is_empty()).count();
        let folder = folder.split('/').filter(|s| !s.is_empty()).map(str::to_string);
        Brought { module: folder.chain(b.module.iter().skip(taken).cloned()).collect(), ..b.clone() }
    };
    held.into_iter().map(in_folder).collect()
}

/// The library that a path written out in the code is of, where its first word is a constant: `ActiveRecord::Base`,
/// `Ecto.Changeset.t()`.
fn written_out(ctx: &Ctx, specs: &[Spec], path: &[&str], name: &str) -> Vec<Lookup> {
    let is_constant = |word: &str| word.starts_with(char::is_uppercase);
    let mut out = Vec::new();
    for (ix, spec) in specs.iter().enumerate().filter(|(_, s)| s.file.by_lock && s.file.bare_package) {
        let mut words: Vec<String> = path.iter().map(|word| word.to_string()).collect();
        if is_constant(name) {
            words.push(name.to_string());
        }
        let Some(last) = words.pop().filter(|last| is_constant(last) && words.iter().all(|w| is_constant(w)))
        else {
            continue;
        };
        let brought = Brought {
            spec: ix,
            written: path.join(spec.separator()),
            module: words,
            name: Some(last.clone()),
            ..Brought::default()
        };
        for brought in placed(ctx, spec, brought) {
            let container = (last != name).then(|| last.clone());
            out.push(Lookup::of(brought, &last, name, container));
        }
    }
    out
}

/// What an import statement of `from` brings, and where each path leads. One that is the project's name for a library
/// brings what that library does.
fn libraries(
    shortcuts: &Shortcuts,
    from: &str,
    ix: usize,
    spec: &Spec,
    statement: &str,
) -> Vec<(Brought, Lead)> {
    let brought = read_import(ix, spec, statement, false);
    if spec.file.shortcuts.is_empty() {
        return brought.into_iter().map(|b| (b, Lead::Elsewhere)).collect();
    }
    let lead = |b: Brought| match shortcuts.lead(from, &b.written) {
        Lead::Library(name) => {
            let said = statement.replacen(&b.written, &name, 1);
            let same = |r: &Brought| (r.bound(), r.wildcard) == (b.bound(), b.wildcard);
            let real = read_import(ix, spec, &said, false).into_iter().find(same);
            (Brought { import: b.import.clone(), ..real.unwrap_or(b) }, Lead::Library(name))
        }
        lead => (b, lead),
    };
    brought.into_iter().map(lead).collect()
}

/// `l` with its package shortened to the longest prefix that is on this machine, the rest
/// put in front of its module: Go's import of a package inside a module.
fn nest(ctx: &Ctx, spec: &Spec, l: &Lookup) -> Lookup {
    let mut out = l.clone();
    let Some(full) = l.brought.package.clone() else { return out };
    let declared = declared(spec, ctx);
    let mut parts: Vec<&str> = full.split('/').collect();
    let mut tail: Vec<String> = Vec::new();
    while parts.len() > 1 {
        let candidate = parts.join("/");
        if !roots(spec, ctx, Some(&candidate), &declared).is_empty() {
            out.brought.package = Some(candidate);
            out.brought.module = tail.into_iter().chain(l.brought.module.iter().cloned()).collect();
            return out;
        }
        tail.insert(0, parts.pop().unwrap_or_default().to_string());
    }
    out
}

/// The packages that are the project's own, from its build files (`module github.com/spf13/cobra` in `go.mod`), those
/// above the reading file and all that git tracks: an import of one, or of anything under it, is never a library's.
/// Folded.
fn own_packages(spec: &Spec, ctx: &Ctx) -> Vec<String> {
    let mut folders = ctx.ups();
    let mut out = Vec::new();
    if spec.own.is_empty() {
        return out;
    }
    let is_one = |f: &str| spec.own.iter().any(|(names, _)| names.iter().any(|n| n == f));
    for file in super::lang::repo_files(&ctx.root).iter() {
        let folder = super::shortcuts::folder_of(file);
        if is_one(file.rsplit('/').next().unwrap_or(file)) {
            folders.push(ctx.root.join(folder));
        }
    }
    folders.sort();
    folders.dedup();
    for (files, re) in &spec.own {
        for file in folders.iter().flat_map(|d| files.iter().map(|f| d.join(f))) {
            let Some(text) = plain::read(&ctx.root, &file, plain::MOST_OF_A_MANIFEST).is() else { continue };
            out.extend(
                re.captures_iter(&text).filter_map(|m| Some(locate::fold(m.name("package")?.as_str()))),
            );
        }
    }
    out
}

/// Whether `package` is one of the project's `own`, or under it.
fn is_one_of(own: &[String], package: &str) -> bool {
    let package = locate::fold(package);
    own.iter().any(|own| is_under(&package, own))
}

fn is_under(package: &str, own: &str) -> bool {
    package == own || package.strip_prefix(own).is_some_and(|rest| rest.starts_with(['/', '.', ':']))
}

/// A module that is another one under its name (`collections.abc` is `_collections_abc`):
/// the spec's `module_aliases`, applied to what an import brings.
fn aliased(spec: &Spec, b: &mut Brought) {
    let Some(package) = &b.package else { return };
    let dotted: Vec<String> = std::iter::once(package.clone()).chain(b.module.iter().cloned()).collect();
    for (from, to) in &spec.file.module_aliases {
        let from: Vec<&str> = from.split('.').collect();
        if dotted.len() >= from.len() && dotted.iter().zip(&from).all(|(a, b)| a == b) {
            let mut to = to.split('.').map(str::to_string);
            b.package = to.next();
            b.module = to.chain(dotted[from.len()..].iter().cloned()).collect();
            return;
        }
    }
}

/// One way to look for the name: in which package, under which module, probing which file.
#[derive(Debug, Clone)]
struct Lookup {
    brought: Brought,
    /// The name the probe paths are filled with: the class a static member sits in.
    probe: String,
    /// The declaration wanted.
    want: String,
    /// The container it should sit in, when the click came through one.
    container: Option<String>,
    why: Why,
    /// The click came through a value (`image.Mutate`), whose type is not written.
    on_value: bool,
    /// The click was on the module's own name: nothing is looked for in it.
    itself: bool,
}

impl Lookup {
    fn of(brought: Brought, probe: &str, want: &str, container: Option<String>) -> Lookup {
        let (probe, want) = (probe.to_string(), want.to_string());
        Lookup { brought, probe, want, container, why: Why::Library, on_value: false, itself: false }
    }
}

/// What a click on `name` (reached through `on`) can mean, given what the file imports. The
/// strongest come first: an import that binds the name or its receiver, then a package the
/// code names outright, then a wildcard import, then what every file imports implicitly.
/// `own` says whether the file declares `on` itself.
fn lookups(
    specs: &[Spec],
    brought: &[Brought],
    name: &str,
    on: Option<&str>,
    own: impl Fn() -> bool,
) -> Vec<Lookup> {
    let mut out = Vec::new();
    let explicit = |b: &&Brought| !b.implicit;
    if let Some(on) = on {
        for b in brought.iter().filter(explicit).filter(|b| b.bound() == Some(on)) {
            let (probe, container) = match &b.name {
                // `Customer.create` with `import com.stripe.model.Customer`.
                Some(n) => (n.as_str(), Some(n.clone())),
                // `serde_json::to_string`, `np.array`, `gin.Default()`.
                None => (name, None),
            };
            out.push(Lookup::of(b.clone(), probe, name, container));
        }
    }
    // `fmt` of `import "fmt"` is that module, and nothing one declares.
    let itself = |b: &&Brought| {
        on.is_none() && b.name.is_none() && b.bound() == Some(name) && specs[b.spec].file.outside.is_some()
    };
    let by_name = |b: &&Brought| b.name.is_some() && b.bound() == Some(name);
    // `use anyhow::{self, anyhow};` brings both.
    let named = brought.iter().filter(explicit).any(|b| by_name(&b));
    if let Some(b) = brought.iter().filter(explicit).find(itself).filter(|_| !named) {
        return vec![Lookup { itself: true, ..Lookup::of(b.clone(), name, name, None) }];
    }
    for b in brought.iter().filter(explicit).filter(by_name) {
        let orig = b.name.as_deref().unwrap_or_default();
        // `use nu_ansi_term::Color::Green;`
        let container = b.module.last().filter(|m| m.starts_with(char::is_uppercase)).cloned();
        out.push(Lookup::of(b.clone(), orig, orig, container));
    }
    if out.is_empty()
        && let Some(on) = on
    {
        // A package the code writes out with no import line: `serde_json::to_string`.
        let bare = |s: &Spec| s.file.bare_package && !s.file.by_lock && !s.is_local(on) && !own();
        for (ix, _) in specs.iter().enumerate().filter(|(_, s)| bare(s)) {
            let brought = Brought {
                spec: ix,
                written: on.to_string(),
                package: Some(on.to_string()),
                wildcard: true,
                binds: Some(on.to_string()),
                ..Brought::default()
            };
            out.push(Lookup::of(brought, name, name, None));
        }
    }
    // A wildcard says nothing about which name it brings, so a value's member (`list.add`) is
    // not looked for through one: the value's type is what would say, and it is not written.
    // C#'s extension methods are the exception the spec names (`values`): `image.Mutate` is
    // looked for as any `Mutate` the file's namespaces declare, a candidate among others.
    let typed = on.is_none_or(|o| o.starts_with(|c: char| c.is_uppercase()));
    {
        for implicit in [false, true] {
            for b in brought.iter().filter(|b| b.wildcard && b.implicit == implicit) {
                let Spec { file, .. } = &specs[b.spec];
                let values = file.values;
                // Where the lock file names the library, a path starts from no module that is taken in whole.
                if !typed && !values || on.is_some() && file.by_lock {
                    continue;
                }
                let (probe, container) = match on.filter(|_| typed) {
                    Some(o) => (o, Some(o.to_string())),
                    None => (name, None),
                };
                out.push(Lookup {
                    why: Why::LibraryWildcard,
                    on_value: !typed,
                    ..Lookup::of(b.clone(), probe, name, container)
                });
            }
        }
    }
    out
}

/// `ActiveRecord` as its file is called: `active_record`.
fn snake(name: &str) -> String {
    let all: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (at, c) in all.iter().enumerate() {
        let before = at.checked_sub(1).map(|b| all[b]);
        let starts = c.is_uppercase()
            && before.is_some_and(|b| {
                b.is_lowercase()
                    || b.is_ascii_digit()
                    || b.is_uppercase() && all.get(at + 1).is_some_and(|n| n.is_lowercase())
            });
        if starts {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// The paths a spec's `files` give for one lookup, inside a library.
fn probes(spec: &Spec, module: &[String], probe: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in &spec.file.files {
        if (t.contains("{module/}") || t.contains("{module.}") || t.contains("{module_/}"))
            && module.is_empty()
        {
            continue;
        }
        let p = t
            .replace("{module_/}", &module.iter().map(|m| snake(m)).collect::<Vec<_>>().join("/"))
            .replace("{name_}", &snake(probe))
            .replace("{module/}", &module.join("/"))
            .replace("{module.}", &module.join("."))
            .replace("{name}", probe);
        let p = p.trim_start_matches('/').to_string();
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// A spec's docs link, the first whose every `{…}` is known: a platform package's own
/// (`system_docs`) first.
fn docs(spec: &Spec, vars: &[(&str, Option<&str>)]) -> Option<String> {
    let package = vars.iter().find(|(k, _)| *k == "package").and_then(|(_, v)| *v);
    let module = vars.iter().find(|(k, _)| *k == "module.").and_then(|(_, v)| *v);
    let known = |module| spec.file.registry.as_ref().is_some_and(|r| r.is_known(module));
    let system = package.is_some_and(|p| spec.is_system(p)) || module.is_some_and(known);
    let templates = spec.file.system_docs.iter().filter(|_| system).chain(&spec.file.docs);
    'next: for t in templates {
        let mut s = t.clone();
        for (k, v) in vars {
            let key = format!("{{{k}}}");
            if s.contains(&key) {
                match v.filter(|v| !v.is_empty()) {
                    Some(v) => s = s.replace(&key, v),
                    None => continue 'next,
                }
            }
        }
        if !s.contains('{') {
            return Some(s);
        }
    }
    None
}

/// What the project's own build files say it depends on: package (folded) to version.
fn declared(spec: &Spec, ctx: &Ctx) -> HashMap<String, String> {
    written_down(&spec.declared, ctx)
}

/// What `rules` read in the build files above the reading file: package (folded) to version, empty where none is read.
fn written_down(rules: &[(Vec<String>, regex::Regex)], ctx: &Ctx) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let dirs = ctx.ups();
    for (files, re) in rules {
        for dir in &dirs {
            for f in files {
                // `*.csproj`: a project file is named for its project.
                let paths = match f.contains('*') {
                    true => locate::glob_all(&dir.join(f)),
                    false => vec![dir.join(f)],
                };
                let read = |p: &PathBuf| plain::read(&ctx.root, p, plain::MOST_OF_A_MANIFEST).is();
                for text in paths.iter().filter_map(read) {
                    for m in re.captures_iter(&text) {
                        if let Some(p) = m.name("package") {
                            let version = m.name("version").map_or("", |v| v.as_str());
                            out.entry(locate::fold(p.as_str())).or_insert_with(|| version.to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

fn timed_roots(
    spec: &Spec,
    ctx: &Ctx,
    package: Option<&str>,
    declared: &HashMap<String, String>,
) -> Vec<Root> {
    let t = std::time::Instant::now();
    let r = roots(spec, ctx, package, declared);
    tracing::debug!(target: "murdock::intel", "deps roots {} {:?}: {} in {} ms", spec.file.name, package, r.len(), t.elapsed().as_millis());
    r
}

/// The libraries a lookup could be in, best first: the version the project declares, then
/// the newest.
fn roots(spec: &Spec, ctx: &Ctx, package: Option<&str>, declared: &HashMap<String, String>) -> Vec<Root> {
    roots_by(spec, ctx, package, declared, None)
}

/// The same for the library `by`, which may need another version than the project.
fn roots_by(
    spec: &Spec,
    ctx: &Ctx,
    package: Option<&str>,
    declared: &HashMap<String, String>,
    by: Option<&str>,
) -> Vec<Root> {
    let mut all: Vec<Root> = Vec::new();
    for (ix, rule) in spec.file.sources.iter().enumerate() {
        for mut root in locate::locate(ctx, rule, package) {
            if root.version.is_none() {
                root.version = version_of(spec, ix, &root.path, &root.package, root.group.as_deref());
            }
            if !all.iter().any(|r| r.path == root.path) {
                all.push(root);
            }
        }
    }
    let kept = package.and_then(|package| library::kept(ctx, spec, package, by));
    let locked = kept.as_ref().and_then(|kept| kept.version.clone());
    all.extend(kept);
    // A lock file may have it in several versions, and `declared` is the first of them.
    let is_one_of_several = all.iter().any(|r| r.version != all[0].version)
        && all.iter().any(|r| declared.contains_key(&locate::fold(&r.package)));
    let meant = package.filter(|_| is_one_of_several).and_then(|p| library::meant(ctx, spec, p, by));
    // Stable: a source listed earlier (the nearer node_modules) wins a tie.
    let rank = |r: &Root| {
        let want = meant.as_ref().or_else(|| declared.get(&locate::fold(&r.package)));
        let exact = want.is_some() && want == r.version.as_ref();
        // One that was fetched is at the lock file's own version. It stands back once that is installed, which the person
        // may have changed, and before another version.
        let is_locked =
            locked.as_ref().is_some_and(|l| r.version.as_ref().is_none_or(|v| is_same_version(l, v)));
        (
            !exact && !is_locked,
            r.fetched.is_some(),
            want.is_none(),
            std::cmp::Reverse(r.version.as_deref().map(locate::version_key)),
        )
    };
    let mut ranked: Vec<(usize, Root)> = all.into_iter().enumerate().collect();
    ranked.sort_by(|(ia, a), (ib, b)| rank(a).cmp(&rank(b)).then(ia.cmp(ib)));
    ranked.into_iter().map(|(_, r)| r).collect()
}

/// The version that the library at `home` says itself, by the version file of the spec's source `ix`.
fn version_of(spec: &Spec, ix: usize, home: &Path, package: &str, group: Option<&str>) -> Option<String> {
    let (file, pattern) = spec.versions[ix].as_ref()?;
    let text = plain::source(&locate::glob_first(&home.join(file.replace("{package}", package)))?)?;
    let group = regex::escape(group.unwrap_or_default());
    let re = regex::Regex::new(&pattern.replace("{group}", &group)).ok()?;
    Some(re.captures(&text)?.name("version")?.as_str().to_string())
}

/// `v12.1.0` and `12.1.0` are the same.
fn is_same_version(a: &str, b: &str) -> bool {
    a.trim_start_matches('v') == b.trim_start_matches('v')
}

/// An archive's file and folder names as hashes: enough to answer "does this jar hold
/// `com/google/gson/GsonBuilder.java`" for a thousand jars without keeping their names.
type Held = Arc<HashSet<u64>>;

/// An entry's name inside the library, with the archive's `inner` folder taken off.
fn inside(name: &str, inner: &str) -> Option<String> {
    match inner {
        "" => Some(name.to_string()),
        "*" => name.split_once('/').map(|(_, rest)| rest.to_string()),
        prefix => name.strip_prefix(&format!("{}/", prefix.trim_end_matches('/'))).map(str::to_string),
    }
}

#[derive(Default, Serialize, Deserialize)]
struct HeldCache {
    /// archive path and inner → (mtime secs, size, hashes)
    jars: BTreeMap<String, (u64, u64, Vec<u64>)>,
}

/// Every archive's held set by key, with what the cache on disk had.
#[derive(Default)]
struct HeldMemo {
    jars: HashMap<String, (u64, u64, Held)>,
    /// It has more than the disk.
    is_new: bool,
}

/// By the cache's folder, each read once an archive is asked.
fn held_memory() -> MutexGuard<'static, HashMap<PathBuf, HeldMemo>> {
    static HELD: OnceLock<Mutex<HashMap<PathBuf, HeldMemo>>> = OnceLock::new();
    HELD.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn stamp(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let secs = meta.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    Some((secs, meta.len()))
}

/// What an archive holds, from memory, then the cache on disk, then the archive itself.
fn held(ctx: &Ctx, root: &Root) -> Held {
    let key = format!("{}#{}", root.path.display(), root.inner);
    let Some((mtime, size)) = stamp(&root.path) else { return Arc::default() };
    let of_the_disk = || {
        let disk = std::fs::read(ctx.cache.join("archives.bin")).ok();
        let disk = disk.and_then(|bytes| postcard::from_bytes::<HeldCache>(&bytes).ok()).unwrap_or_default();
        let jars = disk.jars.into_iter().map(|(k, (m, s, h))| (k, (m, s, Arc::new(h.into_iter().collect()))));
        HeldMemo { jars: jars.collect(), is_new: false }
    };
    if let Some((m, s, h)) = held_memory().entry(ctx.cache.clone()).or_insert_with(of_the_disk).jars.get(&key)
        && (*m, *s) == (mtime, size)
    {
        return h.clone();
    }
    let mut set = HashSet::new();
    for e in archive::entries(&root.path).unwrap_or_default() {
        let Some(name) = inside(&e.name, &root.inner) else { continue };
        set.insert(fnv(&name));
        let mut dir = name.as_str();
        while let Some((up, _)) = dir.rsplit_once('/') {
            if !set.insert(fnv(&format!("{up}/"))) {
                break;
            }
            dir = up;
        }
    }
    let set = Arc::new(set);
    let mut memory = held_memory();
    let memo = memory.entry(ctx.cache.clone()).or_default();
    memo.jars.insert(key, (mtime, size, set.clone()));
    memo.is_new = true;
    set
}

/// The held sets written to the cache where one is new, so the next process does not open every jar again.
fn save_held(ctx: &Ctx) {
    let mut memory = held_memory();
    let Some(memo) = memory.get_mut(&ctx.cache).filter(|memo| memo.is_new) else { return };
    memo.is_new = false;
    let disk = HeldCache {
        jars: memo
            .jars
            .iter()
            .map(|(k, (m, s, h))| (k.clone(), (*m, *s, h.iter().copied().collect())))
            .collect(),
    };
    drop(memory);
    if let Ok(bytes) = postcard::to_allocvec(&disk) {
        let _ = std::fs::create_dir_all(&ctx.cache);
        let tmp = ctx.cache.join("archives.bin.tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(tmp, ctx.cache.join("archives.bin"));
        }
    }
}

/// Which libraries to scan for a module when the import does not name its package (Java's,
/// Kotlin's): the ones holding the module's folder, and where none does — a Kotlin
/// multiplatform jar keeps `commonMain/Builders.common.kt` with no package folders — the ones
/// whose group and name share the most words with the module (`kotlinx.coroutines` and
/// `org.jetbrains.kotlinx:kotlinx-coroutines-core-jvm`). At most three: this is a click.
fn by_file_scans(ctx: &Ctx, roots: &[Root], module: &[String]) -> HashSet<PathBuf> {
    if module.is_empty() {
        return HashSet::new();
    }
    let dir = format!("{}/", module.join("/"));
    let holders: Vec<&Root> = roots
        .iter()
        .filter(|r| match r.archive {
            true => held(ctx, r).contains(&fnv(&dir)),
            false => base(r).join(&dir).is_dir(),
        })
        .take(3)
        .collect();
    if !holders.is_empty() {
        return holders.into_iter().map(|r| r.path.clone()).collect();
    }
    let words = |s: &str| -> HashSet<String> {
        s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2).map(str::to_lowercase).collect()
    };
    let want: HashSet<String> = module.iter().flat_map(|m| words(m)).collect();
    let mut scored: Vec<(usize, &Root)> = roots
        .iter()
        .map(|r| {
            let have = words(&format!("{} {}", r.group.clone().unwrap_or_default(), r.package));
            (want.intersection(&have).count(), r)
        })
        .filter(|(n, _)| *n > 0)
        .collect();
    scored.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    scored.into_iter().take(3).map(|(_, r)| r.path.clone()).collect()
}

/// A file of a library: its text and the path an editor can open.
struct Read {
    rel: String,
    file: PathBuf,
    text: String,
}

/// The folder that the paths of a library's files start from, where it is no archive.
fn base(root: &Root) -> PathBuf {
    match root.inner.as_str() {
        "" | "*" => root.path.clone(),
        inner => root.path.join(inner),
    }
}

/// Read one file of a library. A file inside an archive is written under the cache so it has
/// a path; the copy is kept, as the archive it came from is.
fn read(ctx: &Ctx, root: &Root, rel: &str, entries: Option<&[archive::Entry]>) -> Option<Read> {
    if !root.archive {
        let file = base(root).join(rel);
        let text = plain::source(&file)?;
        return Some(Read { rel: rel.to_string(), file, text });
    }
    let owned;
    let entries = match entries {
        Some(e) => e,
        None => {
            owned = archive::entries(&root.path).ok()?;
            &owned
        }
    };
    let entry = entries.iter().find(|e| inside(&e.name, &root.inner).as_deref() == Some(rel))?;
    let stem = root.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let file =
        ctx.cache.join(format!("{:016x}-{stem}", fnv(&root.path.display().to_string()))).join(&entry.name);
    if let Some(text) = plain::source(&file)
        && text.len() as u64 == entry.size
    {
        return Some(Read { rel: rel.to_string(), file, text });
    }
    let bytes = archive::read(&root.path, entry).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    if let Some(dir) = file.parent()
        && std::fs::create_dir_all(dir).is_ok()
    {
        let _ = std::fs::write(&file, &text);
    }
    Some(Read { rel: rel.to_string(), file, text })
}

/// The declarations of `want` in one file of a library, cut the way peek cuts the repository's.
fn declarations(
    r: &Read,
    want: &str,
    container: Option<&str>,
    why: Why,
    lines: usize,
    fallback: Option<&regex::Regex>,
) -> Vec<Declaration> {
    let Some(lang) = Lang::of_path(&r.rel).filter(|l| l.indexed()) else { return Vec::new() };
    if r.text.len() > super::lang::MAX_BYTES {
        return Vec::new();
    }
    let parsed = super::symbols::parse(lang, &r.text);
    let all: Vec<&str> = r.text.split('\n').collect();
    let mut out: Vec<(Symbol, Declaration)> = parsed
        .symbols
        .iter()
        .enumerate()
        .filter(|(_, s)| s.name == want)
        .filter_map(|(ix, s)| {
            let qualified = super::symbols::qualified(&parsed.symbols, ix);
            let d = super::peek::cut(&r.rel, lang, &all, s, qualified, why, lines)?;
            Some((s.clone(), d))
        })
        .collect();
    // A name the grammar does not call a declaration (`TracebackType = type(tb)` at the top of
    // a module): the spec's `fallback` line, one line long.
    if out.is_empty()
        && let Some(re) = fallback
        && let Some(m) = re.find(&r.text)
    {
        let line = r.text[..m.start()].matches('\n').count() as u32 + 1;
        out.extend(line_as_one(r, line, want, why, lines));
    }
    if let Some(c) = container {
        // `Customer.create`: the one in Customer, where the file has others of the name.
        let inside: Vec<_> =
            out.iter().filter(|(_, d)| d.qualified.split('.').any(|p| p == c)).cloned().collect();
        if !inside.is_empty() {
            out = inside;
        }
    }
    // `impl Regex` blocks are not what anyone looks up, and a library has dozens: where the
    // file declares the thing itself, they would crowd out the declarations in other files.
    // Nor is a file that only extends the thing (`extension Date`) where it is declared:
    // the search goes on to the module that does.
    out.retain(|(s, _)| s.kind != Kind::Impl);
    // Reached with no container (`click.command`, `serde_json::to_string`), the module's own
    // declaration comes before a method of the same name inside it.
    // Where a type or a field has the name of a function (Elixir, PHP), it is the function that is called.
    let has_function = out.iter().any(|(s, _)| matches!(s.kind, Kind::Function | Kind::Method));
    let is_other = |s: &Symbol| has_function && matches!(s.kind, Kind::Type | Kind::Field);
    out.sort_by_key(|(s, d)| (container.is_none() && d.qualified.contains('.'), is_other(s), s.line));
    out.into_iter().map(|(_, d)| d).collect()
}

/// Files of a library the scan reads, best first: under the module's folder, then the rest.
fn scan_list(spec: &Spec, root: &Root, module: &[String]) -> (Vec<String>, Option<Vec<archive::Entry>>) {
    const MAX_FILES: usize = 4000;
    let ext_ok = |p: &str| spec.file.extensions.iter().any(|e| p.ends_with(&format!(".{e}")));
    let skip = |p: &str| {
        p.split('/').any(|s| {
            matches!(
                s,
                "node_modules"
                    | "target"
                    | ".git"
                    | "test"
                    | "tests"
                    | "__tests__"
                    | "examples"
                    | "benches"
                    | "testdata"
            )
        })
    };
    let (mut files, entries) = if root.archive {
        let entries = archive::entries(&root.path).unwrap_or_default();
        let files = entries.iter().filter_map(|e| inside(&e.name, &root.inner)).collect();
        (files, Some(entries))
    } else {
        let mut files = Vec::new();
        let mut stack = vec![PathBuf::new()];
        while let Some(rel) = stack.pop() {
            if files.len() >= MAX_FILES * 4 {
                break;
            }
            let Ok(read) = std::fs::read_dir(base(root).join(&rel)) else { continue };
            for e in read.filter_map(|e| e.ok()) {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let path = rel.join(&name);
                match e.file_type() {
                    Ok(t) if t.is_dir() => stack.push(path),
                    Ok(t) if t.is_file() => files.push(path.to_string_lossy().replace('\\', "/")),
                    _ => {}
                }
            }
        }
        (files, None)
    };
    // `Phoenix.LiveViewTest` is in `lib/phoenix_live_view/test/live_view_test.ex`.
    let file = module.last().filter(|_| spec.file.whole_names).map(|m| format!("/{}.", snake(m)));
    let is_its = |f: &str| file.as_ref().is_some_and(|file| f.contains(file.as_str()));
    files.retain(|f| ext_ok(f) && (!skip(f) || is_its(f)));
    let dir = module.join("/");
    let rank = |f: &String| {
        let under = !dir.is_empty() && f.contains(&format!("{dir}/")) || is_its(f);
        let ext =
            spec.file.extensions.iter().position(|e| f.ends_with(&format!(".{e}"))).unwrap_or(usize::MAX);
        (!under, ext, f.matches('/').count(), f.clone())
    };
    files.sort_by_key(rank);
    files.truncate(MAX_FILES);
    (files, entries)
}

/// Look `want` up in one library: the spec's probe paths first, then — where `scan` — every
/// file of the library that may declare it.
fn search(
    ctx: &Ctx,
    spec: &Spec,
    root: &Root,
    l: &Lookup,
    scan: bool,
    lines: usize,
) -> Vec<(Read, Vec<Declaration>)> {
    if !spec.file.xmldoc.is_empty() {
        // Nothing to probe by path: a library is read only where the scan picked it.
        return match scan {
            true => documented(root, &spec.file.xmldoc, l, lines),
            false => Vec::new(),
        };
    }
    let fallback = spec.fallback(&l.want);
    let of = |r: &Read| declarations(r, &l.want, l.container.as_deref(), l.why, lines, fallback.as_ref());
    // A module that is one file (`/usr/lib/python3.13/datetime.py`): that file is the library.
    if !root.archive && root.path.is_file() {
        let rel = root.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(text) = plain::source(&root.path) else { return Vec::new() };
        let r = Read { rel, file: root.path.clone(), text };
        let found = of(&r);
        return if found.is_empty() { Vec::new() } else { vec![(r, found)] };
    }
    let paths = probes(spec, &l.brought.module, &l.probe);
    let held = root.archive.then(|| held(ctx, root));
    let mut out = Vec::new();
    let mut entries: Option<Vec<archive::Entry>> = None;
    // Probe files that exist and do not declare the name: the package's entry, whose
    // re-exports say which of the scan's finds is the one the import reaches.
    let mut entry_files: Vec<Read> = Vec::new();
    for p in &paths {
        let present = match &held {
            Some(h) => h.contains(&fnv(p)),
            None => true,
        };
        if !present {
            continue;
        }
        if root.archive && entries.is_none() {
            entries = archive::entries(&root.path).ok();
        }
        let Some(r) = read(ctx, root, p, entries.as_deref()) else { continue };
        let found = of(&r);
        if !found.is_empty() {
            out.push((r, found));
            return out;
        }
        entry_files.push(r);
    }
    if !scan {
        return out;
    }
    let hint = spec.hint(&l.want);
    let module_line = spec.module_line(&l.brought.module);
    let (mut files, entries) = scan_list(spec, root, &l.brought.module);
    // What the package's entry re-exports is read first: a name declared in many of its files
    // (`click.command`, and `Group.command` in core.py) is the one the import reaches.
    let handed_on = HandedOn::by(&entry_files, &l.want);
    files.sort_by_cached_key(|f| !handed_on.names(f));
    let mut total = 0;
    for f in files {
        let Some(r) = read_quiet(root, &f, entries.as_deref()) else { continue };
        let hinted =
            hint.as_ref().is_none_or(|h| h.is_match(&r)) || fallback.as_ref().is_some_and(|f| f.is_match(&r));
        if !r.contains(&l.want) || !hinted {
            continue;
        }
        // A file whose path does not say its module says it in its first lines.
        if let Some(m) = &module_line
            && !f.contains(&l.brought.module.join("/"))
            && !m.is_match(&r)
        {
            continue;
        }
        let Some(r) = read(ctx, root, &f, entries.as_deref()) else { continue };
        let found = of(&r);
        if !found.is_empty() {
            total += found.len();
            out.push((r, found));
            if total >= MAX {
                break;
            }
        }
    }
    // Stable: the scan's own order inside each half.
    out.sort_by_cached_key(|(r, _)| !handed_on.names(&r.rel));
    out
}

/// What a library is as a whole, from its entry files: the declaration of what one of them hands out so, or with `named`
/// off, the line that does.
fn as_a_whole(
    ctx: &Ctx,
    spec: &Spec,
    root: &Root,
    l: &Lookup,
    lines: usize,
    named: bool,
) -> Vec<(Read, Vec<Declaration>)> {
    if spec.itself.is_empty() || !root.archive && root.path.is_file() {
        return Vec::new();
    }
    for p in probes(spec, &l.brought.module, &l.probe) {
        let Some(r) = read(ctx, root, &p, None) else { continue };
        for re in &spec.itself {
            let Some(m) = re.captures(&r.text) else { continue };
            let found = match (named, m.name("name")) {
                (true, Some(name)) => declarations(&r, name.as_str(), None, l.why, lines, None),
                (true, None) => Vec::new(),
                (false, _) => declarations(&r, &l.want, None, l.why, lines, Some(re)),
            };
            if !found.is_empty() {
                return vec![(r, found)];
            }
        }
    }
    Vec::new()
}

/// A doc file's text, kept while it is unchanged: one click asks it once per `using`, and the
/// next click in the same file asks again. The few largest a machine has are megabytes, so only
/// the last `KEPT` are held.
fn doc_text(path: &Path) -> Option<Arc<str>> {
    const KEPT: usize = 16;
    type Docs = Vec<(PathBuf, (u64, u64), Arc<str>)>;
    static DOCS: OnceLock<Mutex<Docs>> = OnceLock::new();
    let stamp = stamp(path)?;
    let docs = DOCS.get_or_init(Default::default);
    if let Ok(held) = docs.lock()
        && let Some((_, _, text)) = held.iter().find(|(p, s, _)| p == path && *s == stamp)
    {
        return Some(text.clone());
    }
    let text: Arc<str> = plain::source(path)?.into();
    if let Ok(mut held) = docs.lock() {
        held.retain(|(p, _, _)| p != path);
        if held.len() >= KEPT {
            held.remove(0);
        }
        held.push((path.to_path_buf(), stamp, text.clone()));
    }
    Some(text)
}

/// The order a build picks a package's target framework in, which is the order its docs are
/// read: the newest .NET (`net8.0`), .NET Core, .NET Standard, the old .NET Framework
/// (`net45`), then the platform-specific rest (`xamarinios10`, `monoandroid`).
fn framework_rank(file: &Path) -> (u8, std::cmp::Reverse<locate::VersionKey>) {
    let tfm = file
        .parent()
        .and_then(|d| d.file_name())
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let digits = |rest: &str| rest.chars().next().is_some_and(|c| c.is_ascii_digit());
    let (class, rest) = if let Some(r) = tfm.strip_prefix("netcoreapp") {
        (1, r)
    } else if let Some(r) = tfm.strip_prefix("netstandard") {
        (2, r)
    } else if let Some(r) = tfm.strip_prefix("net").filter(|r| digits(r)) {
        // `net6.0-ios16.1` is one platform's build: the plain `net6.0` is everyone's.
        (
            if r.contains('-') {
                4
            } else if r.contains('.') {
                0
            } else {
                3
            },
            r,
        )
    } else {
        (4, tfm.as_str())
    };
    (class, std::cmp::Reverse(locate::version_key(rest)))
}

/// A library of compiled assemblies, read through the doc files beside them: the newest
/// target framework's first, as its docs are the latest the package wrote.
fn documented(root: &Root, globs: &[String], l: &Lookup, lines: usize) -> Vec<(Read, Vec<Declaration>)> {
    let mut files = Vec::new();
    for g in globs {
        let mut some = locate::glob_all(&root.path.join(g));
        some.sort_by_cached_key(|f| framework_rank(f));
        files.extend(some);
    }
    let namespaces: Vec<String> = match l.brought.module.is_empty() {
        true => Vec::new(),
        false => vec![l.brought.module.join(".")],
    };
    let mut seen = HashSet::new();
    for file in files {
        // Every framework's copy of one assembly's docs is the same file over again.
        let name = file.file_name().map(|n| n.to_os_string());
        if !seen.insert(name) {
            continue;
        }
        let Some(text) = doc_text(&file) else { continue };
        let members = xmldoc::find(&text, &namespaces, &l.want, l.container.as_deref(), l.on_value);
        if members.is_empty() {
            continue;
        }
        let rel = file.strip_prefix(&root.path).unwrap_or(&file).to_string_lossy().into_owned();
        let Some(lang) = Lang::of_path(&rel) else { return Vec::new() };
        let all: Vec<&str> = text.split('\n').collect();
        let found: Vec<Declaration> = members
            .into_iter()
            .take(MAX)
            .filter_map(|m| super::peek::cut(&rel, lang, &all, &m.symbol, m.qualified, l.why, lines))
            .collect();
        return vec![(Read { rel, file, text: text.to_string() }, found)];
    }
    Vec::new()
}

/// What a package's entry files (`src/lib.rs`, `dist/index.d.ts`) hand on under one name, read once for all the
/// files asked about: `pub use crate::regex::string::*` names `src/regex/string.rs`, `export * from './stripe'`
/// names `dist/stripe.d.ts`. A text test, for ranking only.
struct HandedOn {
    /// Each entry's folder, and its statements that can bring the name, as paths.
    entries: Vec<(String, Vec<String>)>,
}

impl HandedOn {
    fn by(entries: &[Read], want: &str) -> Self {
        let of = |entry: &Read| {
            let dir = entry.rel.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
            // Its import statements only, as the grammar reads them (a crate's docs mention
            // `regex::bytes::Regex` too), and TypeScript's `export … from` lines. One statement has to
            // name both the file and the name, or re-export the file whole: click's `__init__.py`
            // imports from `core` too, but `command` from `decorators`.
            let mut code: Vec<String> = Lang::of_path(&entry.rel)
                .map(|lang| import_statements(lang, &entry.text))
                .unwrap_or_default();
            code.extend(
                entry.text.lines().filter(|l| l.trim_start().starts_with("export")).map(str::to_string),
            );
            code.retain(|statement| has_word(statement, want) || statement.contains('*'));
            (dir, code.into_iter().map(|c| c.replace("::", "/").replace('.', "/")).collect())
        };
        HandedOn { entries: entries.iter().map(of).collect() }
    }

    fn names(&self, rel: &str) -> bool {
        self.entries.iter().any(|(dir, code)| {
            let rel = rel.strip_prefix(dir.as_str()).unwrap_or(rel);
            let (folder, file) =
                rel.rsplit_once('/').map(|(d, f)| (format!("{d}/"), f)).unwrap_or((String::new(), rel));
            let stem = file.split('.').next().unwrap_or(file);
            let path = match stem {
                "mod" | "index" | "__init__" => folder.trim_end_matches('/').to_string(),
                _ => format!("{folder}{stem}"),
            };
            !path.is_empty() && code.iter().any(|text| has_word(text, &path))
        })
    }
}

/// Whether `text` holds `word`, and not as part of a longer one.
fn has_word(text: &str, word: &str) -> bool {
    word_in(text, word).is_some()
}

fn word_in(text: &str, word: &str) -> Option<usize> {
    super::word::whole_words(text, word).first().map(|(at, _)| *at)
}

/// The line, from 1, on which `statement` of a file has `word`, or else begins.
fn line_of(text: &str, statement: &str, word: &str) -> u32 {
    let start = text.find(statement).unwrap_or_default();
    let at = start + word_in(statement, word).unwrap_or_default();
    text[..at].matches('\n').count() as u32 + 1
}

/// One line of a file as if it declared `name`.
fn line_as_one(r: &Read, line: u32, name: &str, why: Why, lines: usize) -> Option<(Symbol, Declaration)> {
    let lang = Lang::of_path(&r.rel)?;
    let sym = Symbol {
        name: name.to_string(),
        kind: Kind::Constant,
        start: line,
        end: line,
        line,
        parent: None,
        bases: None,
        body: None,
    };
    let all: Vec<&str> = r.text.split('\n').collect();
    let line = super::peek::cut(&r.rel, lang, &all, &sym, name.to_string(), why, lines)?;
    Some((sym, line))
}

/// A library and what was found in it: each file read with its declarations of the name.
type Hit = (Root, Vec<(Read, Vec<Declaration>)>);

/// A library that has the name from another one, `of`: which, by what its code calls it, and the line that says so.
struct HandsOn {
    of: Root,
    from: String,
    file: PathBuf,
    line: Option<Declaration>,
}

/// What a library takes the name from, where its source is not here.
#[derive(Default)]
struct Reached {
    platform: Option<String>,
    library: Option<HandsOn>,
    /// The name is said with it, and it is not only taken in whole.
    is_named: bool,
    /// Several are taken in whole, and nothing says which one has the name.
    is_unsure: bool,
}

impl Reached {
    fn note(&mut self, from: String, names_it: bool, on: impl FnOnce(String) -> HandsOn) {
        match &self.library {
            Some(_) if self.is_named => {}
            Some(was) if !names_it => self.is_unsure |= was.from != from,
            _ => (self.library, self.is_named, self.is_unsure) = (Some(on(from)), names_it, false),
        }
    }

    fn library(self) -> Option<HandsOn> {
        self.library.filter(|_| !self.is_unsure)
    }
}

/// A library's declarations found by following what `root`'s entry files re-export from
/// another package (`pub use futures_util::stream::StreamExt;`,
/// `export { z } from "zod/v4"`), `depth` packages deep.
// recursion: depth counts down from the 2 its one caller passes; cycle: intel::deps::follow; deep test: a_name_a_crate_only_re_exports_is_followed_into_the_crate_that_declares_it
fn follow(
    ctx: &Ctx,
    spec: &Spec,
    l: &Lookup,
    root: &Root,
    lines: usize,
    depth: usize,
    reached: &mut Reached,
) -> Option<Hit> {
    if depth == 0 {
        return None;
    }
    let mut entries = probes(spec, &l.brought.module, &l.probe);
    for p in probes(spec, &[], &l.probe) {
        if !entries.contains(&p) {
            entries.push(p);
        }
    }
    // A library that is one file (`os.py`) is its own entry.
    let single = !root.archive && root.path.is_file();
    if single {
        entries = vec![root.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()];
    }
    let declared = declared(spec, ctx);
    let here = locate::fold(&root.package);
    for p in entries {
        let r = match single {
            true => match plain::source(&root.path) {
                Some(text) => Read { rel: p.clone(), file: root.path.clone(), text },
                None => continue,
            },
            false => match read(ctx, root, &p, None) {
                Some(r) => r,
                None => continue,
            },
        };
        let Some(lang) = Lang::of_path(&r.rel) else { continue };
        let mut texts = import_statements(lang, &r.text);
        texts.extend(r.text.lines().filter(|t| t.trim_start().starts_with("export")).map(str::to_string));
        for t in texts {
            for b in read_import(l.brought.spec, spec, &t, false) {
                let Some(pkg) = b.package.clone().filter(|p| locate::fold(p) != here) else { continue };
                let names_it =
                    b.bound() == Some(l.want.as_str()) || b.name.as_deref() == Some(l.want.as_str());
                if spec.is_system(&pkg) {
                    // `from _collections import defaultdict`: built in, with no source to open.
                    if names_it || b.wildcard {
                        reached.platform.get_or_insert(pkg);
                    }
                    continue;
                }
                // `pub use x::Foo as Bar` reaches `Foo` when `Bar` is wanted; a wildcard
                // reaches anything.
                // A module re-exported whole (`pub use futures_util::stream;` for
                // `futures::stream::BoxStream`) carries the rest of the path with it.
                let mut module = b.module.clone();
                let want = match (&b.alias, &b.name) {
                    (Some(a), Some(n)) if *a == l.want => n.clone(),
                    (_, Some(n)) if *n == l.want => n.clone(),
                    (a, Some(n)) if l.brought.module.first() == Some(a.as_ref().unwrap_or(n)) => {
                        module.push(n.clone());
                        module.extend(l.brought.module.iter().skip(1).cloned());
                        l.want.clone()
                    }
                    // `import posixpath as path` in `os.py`, for `os.path.join`: the module the
                    // path goes through is another package.
                    (Some(a), None) if l.brought.module.first() == Some(a) => {
                        module.extend(l.brought.module.iter().skip(1).cloned());
                        l.want.clone()
                    }
                    // `import * as React from "react"` brings `React` and hands nothing on.
                    _ if b.wildcard && b.alias.is_none() => l.want.clone(),
                    _ => continue,
                };
                let next = Lookup {
                    brought: Brought { import: l.brought.import.clone(), module, ..b.clone() },
                    probe: want.clone(),
                    want,
                    container: l.container.clone(),
                    why: l.why,
                    on_value: l.on_value,
                    itself: false,
                };
                let beside = library::beside(spec, root, &pkg);
                let Some(there) = beside.or_else(|| {
                    let all = roots_by(spec, ctx, Some(&pkg), &declared, Some(&root.package));
                    all.into_iter().next()
                }) else {
                    if !spec.is_local(&pkg) {
                        reached.note(pkg, names_it, |from| {
                            let line = line_of(&r.text, &t, &l.want);
                            let line = line_as_one(&r, line, &l.want, l.why, lines).map(|(_, line)| line);
                            HandsOn { of: root.clone(), from, file: r.file.clone(), line }
                        });
                    }
                    continue;
                };
                let found = search(ctx, spec, &there, &next, true, lines);
                if !found.is_empty() {
                    return Some((there, found));
                }
                if let Some(hit) = follow(ctx, spec, &next, &there, lines, depth - 1, reached) {
                    return Some(hit);
                }
            }
        }
    }
    None
}

/// A library file's text for the scan's test, without writing an archive's entry out.
fn read_quiet(root: &Root, rel: &str, entries: Option<&[archive::Entry]>) -> Option<String> {
    if !root.archive {
        return plain::source(&base(root).join(rel));
    }
    let e = entries?.iter().find(|e| inside(&e.name, &root.inner).as_deref() == Some(rel))?;
    String::from_utf8(archive::read(&root.path, e).ok()?).ok()
}

/// Whether the file declares `name` itself, in a function or outside: no built-in then, whatever it is called.
fn binds(lang: Lang, text: &str, name: &str) -> bool {
    let tree = super::facts::parse(lang, text);
    super::facts::of(lang, text, tree.as_ref()).locals.iter().any(|l| l.name == name)
        || super::symbols::parse(lang, text).symbols.iter().any(|sym| sym.name == name)
}

/// What every spec of the file's language finds for `name` clicked in `from` (reached
/// through `on`): the library declarations, best first, or why there are none. `None` where
/// nothing the file imports could bring the name — it is not a library's, as far as can be
/// told, and the card has nothing to say about libraries.
pub fn resolve(root: &Path, from: &str, name: &str, on: Option<&str>, lines: usize) -> Option<Resolved> {
    let ctx = Ctx::new(root, from);
    resolve_in(&ctx, from, name, on, lines)
}

pub fn resolve_in(ctx: &Ctx, from: &str, name: &str, on: Option<&str>, lines: usize) -> Option<Resolved> {
    // `os.path.join`: the import binds `os`, and `path` is a module inside what it brings.
    let path: Vec<&str> =
        on.map(|o| o.split(['.', ':']).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
    let on = path.first().copied();
    let inner: Vec<String> = path.iter().skip(1).map(|s| s.to_string()).collect();
    let lang = Lang::of_path_in(&ctx.root, from)?;
    let specs = specs_of(&ctx.root, lang);
    if specs.is_empty() {
        return None;
    }
    let text = plain::source(&ctx.root.join(from))?;
    if text.len() > super::lang::MAX_BYTES {
        return None;
    }
    let mut brought = Vec::new();
    let shortcuts = Shortcuts::new(&ctx.root);
    for statement in all_statements(&specs, lang, &text) {
        for (ix, spec) in specs.iter().enumerate() {
            let all = libraries(&shortcuts, from, ix, spec, &statement);
            brought.extend(all.into_iter().filter_map(|(b, lead)| match lead {
                Lead::Elsewhere | Lead::Library(_) => Some(b),
                Lead::File { .. } | Lead::Unknown => None,
                // A library may have the name of a shortcut that leads nowhere.
                Lead::Gone(_) => {
                    let there = !roots(spec, ctx, b.package.as_deref(), &HashMap::new()).is_empty();
                    there.then_some(b)
                }
            }));
        }
    }
    for (ix, spec) in specs.iter().enumerate() {
        for line in &spec.file.implicit {
            brought.extend(read_import(ix, spec, line, true));
        }
    }
    for b in &mut brought {
        aliased(&specs[b.spec], b);
    }
    // One that the lock file has no library for is the project's own, which its index answers.
    let bound_here = brought.iter().any(|b| b.bound() == Some(on.unwrap_or(name)));
    let mut brought: Vec<Brought> = brought
        .into_iter()
        .flat_map(|b| match specs[b.spec].file.by_lock {
            true => placed(ctx, &specs[b.spec], b),
            false => vec![b],
        })
        .collect();
    // `quote!` is imported as `quote`.
    let plain = name.trim_end_matches('!');
    let is_bound = |name: &str| brought.iter().any(|b| b.bound() == Some(name));
    let name = if on.is_none() && !is_bound(name) && is_bound(plain) { plain } else { name };
    let own: Vec<Vec<String>> = specs.iter().map(|s| own_packages(s, ctx)).collect();
    // One that the build tool put in the checkout as a library is read there: it may be made, and git not have it.
    let is_put_here = |b: &Brought| {
        let all = roots(&specs[b.spec], ctx, b.package.as_deref(), &HashMap::new());
        all.iter().any(|r| r.path.starts_with(&ctx.root))
    };
    let is_own =
        |b: &Brought| b.package.as_deref().is_some_and(|p| is_one_of(&own[b.spec], p)) && !is_put_here(b);
    // Reached through the project's own package (`cobra.Command` in cobra's `doc`): the
    // repository's index answers that, and there is nothing to say about libraries.
    if let Some(head) = on
        && brought.iter().any(|b| is_own(b) && b.bound() == Some(head))
    {
        return None;
    }
    brought.retain(|b| !is_own(b));
    let head = on.unwrap_or(name);
    let own = std::cell::LazyCell::new(|| binds(lang, &text, head));
    let mut lookups = lookups(&specs, &brought, name, on, || *own);
    if !bound_here && specs.iter().any(|s| s.file.by_lock) && !*own {
        lookups.splice(0..0, written_out(ctx, &specs, &path, name));
    }
    if let Some(last) = inner.last() {
        let is_open = |l: &&mut Lookup| l.brought.name.is_none() || l.container.is_some();
        for l in lookups
            .iter_mut()
            .filter(is_open)
            .filter(|l| !l.brought.import.is_empty() || !specs[l.brought.spec].file.by_lock)
        {
            // Reached through a module the import brings (`os` → `os/path`): its path goes on the
            // module's, and the last word is the container to prefer.
            if l.brought.name.is_none() {
                // `import importlib.util` binds `importlib`, the package itself: the path in the
                // code starts from there, not from `util`.
                if l.brought.alias.is_none()
                    && l.brought.binds.is_some()
                    && l.brought.binds == l.brought.package
                {
                    l.brought.module.clear();
                }
                l.brought.module.extend(inner.iter().cloned());
            }
            l.container = Some(last.clone());
        }
    }
    for l in lookups.iter_mut().filter(|l| specs[l.brought.spec].file.whole_names) {
        // `defmodule Ecto.Changeset` is declared so, and not as `Changeset`.
        if l.brought.name.as_ref() == Some(&l.want) && !l.brought.module.is_empty() {
            l.want = format!("{}.{}", l.brought.module.join("."), l.want);
        }
    }
    // What the file imports under a name hides the built-in of that name.
    let imported = brought.iter().any(|b| !b.implicit && b.bound() == Some(head));
    let built_in = specs.iter().find(|s| !imported && s.is_builtin(head)).filter(|_| !*own);
    let timer = std::time::Instant::now();
    let mut first_miss: Option<Unresolved> = None;
    let mut handed_on: Option<Resolved> = None;
    // A name a file may have from any module it imports whole (Swift's `import Logging`) is
    // missed by each of them in turn: those misses are said once, together, and the platform
    // module every file has is the likeliest home left.
    let mut wild: Vec<String> = Vec::new();
    let mut wild_miss: Option<Unresolved> = None;
    let mut platform: Option<Unresolved> = None;
    let mut found: HashMap<(usize, Option<String>), Vec<Root>> = HashMap::new();
    let taken_in = lookups.iter().filter(|l| l.brought.wildcard && !l.brought.implicit);
    let libraries_taken_in: HashSet<_> = taken_in.filter_map(|l| l.brought.package.clone()).collect();
    for l in &lookups {
        let spec = &specs[l.brought.spec];
        // A Go import names a folder inside a module (`…/go-md2man/v2/md2man`): the longest
        // prefix that is a module on disk is the package, the rest a folder in it.
        let nested;
        let l = match spec.file.nested && l.brought.package.as_deref().is_some_and(|p| p.contains('/')) {
            true => {
                nested = nest(ctx, spec, l);
                &nested
            }
            false => l,
        };
        let package = l.brought.package.as_deref();
        let standard = spec.standard(&l.brought.written);
        let vars_docs = |root: Option<&Root>| {
            let module = l.brought.module.join(".");
            let probe = l.probe.clone();
            let pkg = root.map(|r| r.package.clone()).or_else(|| package.map(str::to_string));
            let version = root.and_then(|r| r.version.clone());
            let group = root.and_then(|r| r.group.clone());
            let module_slash = l.brought.module.join("/");
            let link = docs(
                spec,
                &[
                    ("package", pkg.as_deref()),
                    ("version", version.as_deref()),
                    ("group", group.as_deref()),
                    ("module.", Some(module.as_str())),
                    ("module/", Some(module_slash.as_str())),
                    ("name", Some(probe.as_str())),
                ],
            )?;
            // A link tells a public site the name, as a fetch does.
            let pkg = pkg.unwrap_or_default();
            let of = link::Library {
                package: &pkg,
                group: group.as_deref(),
                module: &l.brought.module,
                text: &text,
            };
            let may_be_told = |by: Option<&str>| library::may_be_told(ctx, spec, &of, by);
            let is_public = standard.is_some() || spec.is_system(&pkg) || may_be_told(None);
            (is_public || package != Some(&pkg) && may_be_told(package)).then_some(link)
        };
        let miss = |reason: String, root: Option<&Root>, looked: Vec<String>| Unresolved {
            import: l.brought.import.clone(),
            package: root.map(|r| r.package.clone()).or_else(|| package.map(str::to_string)),
            version: root.and_then(|r| r.version.clone()),
            ecosystem: spec.file.label.clone(),
            reason,
            looked,
            docs: vars_docs(root),
            // A platform package is not fetched: its docs are the answer. Nor is one that is here.
            fetch: match package {
                _ if root.is_some() => None,
                Some(p) if spec.is_system(p) => None,
                _ => standard.map_or(&spec.file.fetch, |s| &s.fetch).clone(),
            },
            lock: None,
            is_handed_on: false,
        };
        // What the lock file has of it, for one that is not here at that version.
        let in_lock = |package: &str, by: Option<&str>| {
            let mut lock = library::in_lock(ctx, spec, package, by)?;
            // Of several that a file takes in whole, nothing says which one has the name.
            if l.brought.wildcard && libraries_taken_in.len() > 1 {
                (lock.want, lock.asks) = (None, None);
            }
            Some(lock)
        };
        let comes_with = |standard: &spec::Standard| {
            let what = package.unwrap_or(&l.brought.written);
            format!("`{what}` {}", without_its_source(&standard.of))
        };
        if package.is_some_and(|p| spec.is_system(p)) {
            let slot = if l.brought.wildcard { &mut platform } else { &mut first_miss };
            slot.get_or_insert_with(|| {
                miss(
                    format!(
                        "`{}` is part of the platform, and its source is not on this computer",
                        package.unwrap_or_default()
                    ),
                    None,
                    Vec::new(),
                )
            });
            continue;
        }
        // Every wildcard of a file asks for the same libraries: they are found once.
        let key = (l.brought.spec, package.map(str::to_string));
        let found_roots = match found.get(&key) {
            Some(r) => r.clone(),
            None => {
                let declared = declared(spec, ctx);
                let r = timed_roots(spec, ctx, package, &declared);
                found.insert(key, r.clone());
                r
            }
        };
        let looked = looked_in(ctx, spec, package);
        if found_roots.is_empty() {
            if !l.brought.implicit && first_miss.is_none() {
                let lock = package.filter(|_| standard.is_none()).and_then(|p| in_lock(p, None));
                let reason = match (standard, package) {
                    (Some(standard), _) => comes_with(standard),
                    (None, Some(p)) => match &lock {
                        Some(lock) if l.itself => {
                            format!("`{name}` is the library {} itself", in_words(lock))
                        }
                        Some(lock) => format!("The library {} is not installed here", in_words(lock)),
                        None => format!("The library `{p}` is not installed here"),
                    },
                    (None, None) => format!("No {} library is on this computer", spec.file.label),
                };
                let mut miss = miss(reason, None, looked.clone());
                miss.version = lock.as_ref().and_then(|lock| lock.version.clone());
                miss.lock = lock.filter(|_| !l.itself);
                if l.itself && miss.version.is_some() {
                    miss.fetch = None;
                }
                first_miss = Some(miss);
            }
            continue;
        }
        if l.itself {
            let reason = format!("`{name}` is the library {} itself", with_lock(&found_roots[0]));
            first_miss.get_or_insert_with(|| miss(reason, found_roots.first(), looked));
            continue;
        }
        // A package the import names: its best copy is the library, and it is scanned when the
        // probe misses. A package the import does not name (Java's): every library is probed for
        // the file, and the ones holding the module's folder are scanned.
        let mut hits = Vec::new();
        let scanned = match package {
            Some(_) => found_roots.iter().take(1).map(|r| r.path.clone()).collect(),
            None => by_file_scans(ctx, &found_roots, &l.brought.module),
        };
        // More folders of the same library may have it: each is probed before all of it is read.
        let elsewhere = |other: &Lookup| {
            other.brought.import == l.brought.import && other.brought.package == l.brought.package
        };
        let in_a_folder = match spec.file.by_lock && !l.brought.wildcard {
            true => lookups.iter().filter(|other| elsewhere(other)).collect(),
            false => Vec::new(),
        };
        for root in &found_roots {
            let mut found =
                if l.brought.is_whole { as_a_whole(ctx, spec, root, l, lines, true) } else { Vec::new() };
            for other in &in_a_folder {
                if !found.is_empty() {
                    break;
                }
                found = search(ctx, spec, root, other, false, lines);
            }
            if found.is_empty() {
                found = search(ctx, spec, root, l, scanned.contains(&root.path), lines);
            }
            if !found.is_empty() {
                hits.push((root.clone(), found));
                break;
            }
        }
        // The crate the import names may only re-export it (`futures::StreamExt` is
        // `futures_util`'s): its entry's own imports say from where.
        let mut reached = Reached::default();
        if hits.is_empty()
            && package.is_some()
            && let Some(hit) = follow(ctx, spec, l, &found_roots[0], lines, 2, &mut reached)
        {
            hits.push(hit);
        }
        if hits.is_empty() && l.brought.is_whole {
            let line = as_a_whole(ctx, spec, &found_roots[0], l, lines, false);
            hits.extend((!line.is_empty()).then(|| (found_roots[0].clone(), line)));
        }
        let platforms = reached.platform.take();
        let away = reached.library();
        save_held(ctx);
        tracing::debug!(target: "murdock::intel", "deps {} {name}: {} libraries, {} ms", spec.file.name, found_roots.len(), timer.elapsed().as_millis());
        let of_it = |root: &Root| Library {
            package: root.package.clone(),
            version: root.version.clone(),
            group: root.group.clone(),
            ecosystem: spec.file.label.clone(),
            file: root.path.clone(),
            home: root.path.clone(),
            import: l.brought.import.clone(),
            docs: vars_docs(Some(root)),
            fetched: root.fetched.clone(),
        };
        if let Some((root, found)) = hits.pop() {
            let library = of_it(&root);
            let mut out = Vec::new();
            for (r, ds) in found {
                for mut d in ds {
                    d.library = Some(Box::new(Library { file: r.file.clone(), ..library.clone() }));
                    out.push(d);
                }
            }
            // `assert.Equal` is the package's own, before a method of one of its types in an earlier file.
            if l.container.is_none() && !l.on_value {
                out.sort_by_key(|d| d.kind == Kind::Method);
            }
            out.truncate(MAX);
            return Some(Resolved { found: out, miss: None });
        }
        if let Some(p) = platforms.filter(|_| !l.brought.implicit) {
            let reason = format!(
                "{} takes `{}` from `{p}`, which is part of the platform, and its source is not on this computer",
                package.unwrap_or_default(),
                l.want
            );
            let mut m = miss(reason, found_roots.first(), Vec::new());
            m.fetch = None;
            // The public module's page (`collections`), not the built-in's.
            let public = package.unwrap_or(p.as_str());
            m.docs = spec
                .file
                .system_docs
                .iter()
                .find(|t| !t.contains("{version}"))
                .map(|t| t.replace("{package}", public).replace("{name}", &l.want))
                .filter(|t| !t.contains('{'))
                .or(m.docs);
            first_miss.get_or_insert(m);
            continue;
        }
        if let Some(HandsOn { of, from, file, line }) =
            away.filter(|_| !l.brought.implicit && first_miss.is_none())
            && let Some(lock) = in_lock(&from, Some(&of.package))
        {
            let reason = format!(
                "{} takes `{}` from the library {}, which is not installed here",
                label(&of.package, of.version.as_deref()),
                l.want,
                in_words(&lock)
            );
            let mut m = miss(reason, Some(&of), looked);
            (m.package, m.version) = (Some(lock.package.clone()), lock.version.clone());
            m.fetch = spec.file.fetch.clone();
            m.docs = m.docs.filter(|_| lock.may_be_told);
            m.lock = Some(lock);
            // One click fetches one library: what this one says of it is shown, and the next is fetched from there.
            let Some(mut line) = line else {
                first_miss = Some(m);
                continue;
            };
            m.is_handed_on = true;
            line.library = Some(Box::new(Library { file, ..of_it(&of) }));
            let line = Resolved { found: vec![line], miss: Some(m) };
            // Of a library that is only taken in whole nothing says that the name is its: the next one may declare it.
            if !l.brought.wildcard {
                return Some(line);
            }
            handed_on.get_or_insert(line);
            continue;
        }
        if !l.brought.implicit {
            let best = package.and(found_roots.first());
            let itself = found_roots.first().filter(|_| l.brought.is_whole);
            let its_source = |r: &Root| standard.is_some_and(|s| s.package.as_ref() == Some(&r.package));
            let reason = match best {
                None if let Some(standard) = standard
                    && !found_roots.iter().any(its_source) =>
                {
                    comes_with(standard)
                }
                _ if let Some(r) = itself => format!("`{name}` is the library {} itself", with_lock(r)),
                Some(r) if r.fetched.is_some() => {
                    format!("`{}` was not found in the code of {}", l.want, with_lock(r))
                }
                Some(r) => format!(
                    "{} is installed, and `{}` was not found in it",
                    label(&r.package, r.version.as_deref()),
                    l.want
                ),
                None => format!(
                    "No {} source on this computer holds `{}`",
                    spec.file.label,
                    probes(spec, &l.brought.module, &l.probe)
                        .first()
                        .cloned()
                        .unwrap_or_else(|| l.want.clone())
                ),
            };
            if l.brought.wildcard {
                let of = package.map(str::to_string).unwrap_or_else(|| l.brought.module.join("."));
                if !wild.contains(&of) {
                    wild.push(of);
                }
                wild_miss.get_or_insert_with(|| miss(reason, best, looked));
            } else {
                first_miss.get_or_insert_with(|| {
                    // Another version is here than the project has, and that one may declare it.
                    let other = best.filter(|r| r.fetched.is_none()).zip(package).and_then(|(r, p)| {
                        // One that does not say its version is taken for the one the lock file has.
                        let is_other =
                            |v: &String| !r.version.as_ref().is_none_or(|is| is_same_version(is, v));
                        in_lock(p, None)
                            .filter(|lock| lock.want.is_some() && lock.version.as_ref().is_some_and(is_other))
                    });
                    Unresolved { lock: other, ..miss(reason, best, looked) }
                });
            }
        }
    }
    if let Some(spec) = built_in {
        let miss = Unresolved {
            import: String::new(),
            package: None,
            version: None,
            ecosystem: spec.file.label.clone(),
            reason: format!(
                "`{head}` is built into {}, so no file here declares {}",
                super::nothing::language(lang),
                if on.is_some() { format!("its `{name}`") } else { "it".to_string() }
            ),
            looked: Vec::new(),
            docs: platform.and_then(|p| p.docs),
            fetch: None,
            lock: None,
            is_handed_on: false,
        };
        return Some(Resolved { found: Vec::new(), miss: Some(miss) });
    }
    if handed_on.is_some() {
        return handed_on;
    }
    if first_miss.is_none() {
        first_miss = match (wild_miss, platform) {
            (Some(mut m), platform) => {
                if wild.len() > 1 {
                    let shown = match wild.len() {
                        n if n > 4 => format!("{} and {} more", wild[..3].join(", "), n - 3),
                        _ => wild.join(", "),
                    };
                    m.reason =
                        format!("None of the modules this file imports whole ({shown}) declares `{name}`");
                    m.import = String::new();
                    m.package = None;
                    m.version = None;
                    // A link made for one of them is not the answer.
                    m.docs = None;
                }
                if let Some(p) = platform {
                    m.reason = format!(
                        "{}. It is likely {}'s, whose source is not on this computer",
                        m.reason,
                        p.package.as_deref().unwrap_or("the platform")
                    );
                    m.docs = p.docs.or(m.docs);
                    m.fetch = None;
                }
                Some(m)
            }
            (None, platform) => platform,
        };
    }
    first_miss.map(|m| Resolved { found: Vec::new(), miss: Some(m) })
}

/// The spec's source paths as they are on this machine, with the package written in and the
/// home folder as `~`: what the card says it looked through.
fn looked_in(ctx: &Ctx, spec: &Spec, package: Option<&str>) -> Vec<String> {
    let home = ctx.home.as_ref().map(|h| h.display().to_string());
    let mut out: Vec<String> = Vec::new();
    for rule in &spec.file.sources {
        // `{up}` is every folder up to the checkout: the checkout's own stands for them.
        if let Some(path) = ctx.fixed(&rule.path).into_iter().last() {
            let mut path = match package {
                Some(p) => locate::fill(&path, Some(p)),
                None => path.replace("{package}", "*"),
            };
            for (k, v) in [("{version}", "*"), ("{group}", "*"), ("{group/}", "**")] {
                path = path.replace(k, v);
            }
            if let Some(h) = &home
                && let Some(rest) = path.strip_prefix(h.as_str())
            {
                path = format!("~{rest}");
            }
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

/// `axios` 0.34.0 (package-lock.json)
fn in_words(lock: &InLock) -> String {
    let version = lock.version.as_ref().map(|v| format!(" {v}")).unwrap_or_default();
    format!("`{}`{version} ({})", lock.package, lock.file)
}

/// The same of one that is here, and by which lock file where it was fetched: `axios` 0.34.0 (package-lock.json)
fn with_lock(r: &Root) -> String {
    match &r.fetched {
        Some(from) => {
            format!("`{}` {} ({})", r.package, r.version.as_deref().unwrap_or_default(), from.lock)
        }
        None => label(&r.package, r.version.as_deref()),
    }
}

fn label(package: &str, version: Option<&str>) -> String {
    version.map_or(package.to_string(), |v| format!("{package} {v}"))
}

/// One spec as `murdock intel deps` prints it: where its libraries would be, and how many are.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub name: String,
    pub label: String,
    pub origin: String,
    pub languages: Vec<String>,
    pub sources: Vec<(String, usize)>,
    pub declared: usize,
}

/// What every spec finds on this machine for the checkout at `root`.
pub fn report(root: &Path, from: Option<&str>) -> (Vec<Report>, Vec<String>) {
    let ctx = Ctx::new(root, from.unwrap_or("."));
    let (specs, problems) = spec::load(Some(root));
    let out = specs
        .iter()
        .map(|s| Report {
            name: s.file.name.clone(),
            label: s.file.label.clone(),
            origin: s.origin.clone(),
            languages: s.file.languages.clone(),
            sources: s
                .file
                .sources
                .iter()
                .filter(|r| !r.path.contains("{package|"))
                .map(|r| (r.path.clone(), locate::locate(&ctx, r, None).len()))
                .collect(),
            declared: declared(s, &ctx).len(),
        })
        .collect();
    (out, problems)
}

/// The specs that read the files of `lang` in the checkout at `root`.
fn specs_of(root: &Path, lang: Lang) -> Vec<Spec> {
    spec::load(Some(root)).0.into_iter().filter(|s| s.serves(lang.name())).collect()
}

/// The library that `file`, read by `from` of the project in `lang`, is in, and its path in there: told from the folders
/// the specs keep libraries in below a project. The innermost one it is, as a library may bring its own. One that is
/// neither in the project nor where those folders lead from `from` is none: a checkout may name any file of the disk.
pub fn library_of(root: &Path, from: &str, lang: Lang, file: &Path) -> Option<(Library, String)> {
    let path = file.to_str()?;
    let at = root.join(from);
    let is_ours = |home: &Path, all: &str, package: &str| {
        let real = |path: &Path| path.canonicalize().ok();
        if home.starts_with(root) || real(root).is_some_and(|root| home.starts_with(root)) {
            return true;
        }
        let Some(home) = real(home) else { return false };
        let folder = all.split_once("{package}").map_or(all, |(folder, _)| folder);
        let is_there = |up: &Path| {
            let reals =
                |path: &str| locate::glob_all(&up.join(path)).into_iter().filter_map(|one| real(&one));
            // The whole folder may be a link, with libraries of libraries in it.
            reals(&all.replace("{package}", package)).any(|one| one == home)
                || reals(folder).any(|all| home.starts_with(all))
        };
        at.ancestors().skip(1).any(is_there)
    };
    let mut all = Vec::new();
    for spec in specs_of(root, lang) {
        for (ix, rule) in spec.file.sources.iter().enumerate() {
            let Some(below) = rule.path.strip_prefix("{up}/").filter(|p| !p.contains("{package|")) else {
                continue;
            };
            let pattern = regex::escape(below)
                .replace(r"\{package\}", "(?P<package>@[^/]+/[^/]+|[^/@][^/]*?)")
                .replace(r"\{version\}", r"(?P<version>v?\d[^/]*?)")
                .replace(r"\{group\}", "(?P<group>[^/]+)")
                .replace(r"\*", "[^/]*");
            // `{package}.py` is one file, and all of the library.
            let rel = if below.ends_with('}') { "/(?P<rel>.+)" } else { "" };
            let Ok(re) = regex::Regex::new(&format!("^(?P<home>.*/{pattern}){rel}$")) else {
                continue;
            };
            let Some(found) = re.captures(path) else { continue };
            let get = |name: &str| found.name(name).map(|m| m.as_str().to_string());
            let (Some(home), Some(package)) = (get("home"), get("package")) else { continue };
            let Some(rel) = get("rel").or_else(|| Some(file.file_name()?.to_str()?.to_string())) else {
                continue;
            };
            let (version, group) = (get("version"), get("group"));
            let said = |name: &str, value: &Option<String>, all: String| match value {
                Some(value) => all.replace(name, value),
                None => all,
            };
            let place = said("{group}", &group, said("{version}", &version, below.to_string()));
            if !is_ours(Path::new(&home), &place, &package) {
                continue;
            }
            let version =
                version.or_else(|| version_of(&spec, ix, Path::new(&home), &package, group.as_deref()));
            let vars = [("package", Some(package.as_str())), ("version", version.as_deref())];
            let may_be_told = || {
                let text = plain::source(&at).unwrap_or_default();
                let of =
                    link::Library { package: &package, group: group.as_deref(), module: &[], text: &text };
                library::may_be_told(&Ctx::new(root, from), &spec, &of, None)
            };
            let library = Library {
                docs: docs(&spec, &vars).filter(|_| may_be_told()),
                ecosystem: spec.file.label.clone(),
                file: file.to_path_buf(),
                home: PathBuf::from(home),
                import: String::new(),
                group,
                package,
                version,
                fetched: None,
            };
            all.push((library, rel));
        }
    }
    all.into_iter().max_by_key(|(l, _)| l.home.as_os_str().len())
}

/// The import `lines` of a file in `lang` that bind `on` to a module, as Go's `import "time"` does, and not to
/// something a module declares.
pub fn lines_binding<'a>(
    root: &Path,
    lang: Lang,
    lines: impl Iterator<Item = &'a str>,
    on: &str,
) -> Vec<&'a str> {
    let specs = specs_of(root, lang);
    // Python's `import app.models` binds `app`, and `app.models` is that module.
    let is_it = |b: &Brought| b.name.is_none() && (b.bound() == Some(on) || b.written == on);
    let mut binding: Vec<(&str, usize)> = Vec::new();
    for line in lines {
        let brought: Vec<Brought> =
            specs.iter().enumerate().flat_map(|(ix, s)| read_import(ix, s, line, false)).collect();
        if brought.iter().any(is_it) {
            binding.push((line, brought.len()));
        }
    }
    // Go's `import ( … )` is kept whole as well, and says nothing of which of its paths it is.
    let alone = binding.iter().any(|(_, brought)| *brought == 1);
    binding.into_iter().filter(|(_, brought)| !alone || *brought == 1).map(|(line, _)| line).collect()
}

/// Whether a class's own members are named in `lang` with nothing before them.
pub fn has_bare_members(root: &Path, lang: Lang) -> bool {
    specs_of(root, lang).iter().any(|s| s.file.bare_members)
}

/// Whether every file of `lang` has `name` without importing it.
pub fn is_built_in(root: &Path, lang: Lang, name: &str) -> bool {
    specs_of(root, lang).iter().any(|s| s.is_builtin(name))
}

/// What a file's imports bring and where each leads, as `murdock intel deps PATH` prints it.
pub fn imports_of(root: &Path, from: &str) -> Vec<(String, Brought, Lead)> {
    let Some(lang) = Lang::of_path_in(root, from) else { return Vec::new() };
    let Some(text) = plain::source(&root.join(from)) else { return Vec::new() };
    let specs = specs_of(root, lang);
    let shortcuts = Shortcuts::new(root);
    let mut out = Vec::new();
    for statement in all_statements(&specs, lang, &text) {
        for (ix, spec) in specs.iter().enumerate() {
            for (b, lead) in libraries(&shortcuts, from, ix, spec, &statement) {
                out.push((spec.file.name.clone(), b, lead));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
