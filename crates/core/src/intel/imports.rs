//! What an import line binds in the file that writes it.
//!
//! An import of a file is evidence that a name written in the importing file is that file's
//! declaration — but only for the names the import binds, and under the name it binds them by.
//! `import {Screen as Settings} from './VerificationSettings'` makes `Settings` that file's
//! `Screen`; it says nothing of the `Stack.Screen` tags written a hundred lines below it.
//!
//! The line is the import statement's text as the index keeps it (`symbols::mentions`): one
//! statement, possibly over several lines, cut at `KEPT` characters.

/// How much of an import statement the index keeps: every real one whole. A statement cut short
/// loses its quoted path, and its bound names then read as modules.
pub const KEPT: usize = 2000;

/// The statement as the index keeps it.
pub fn kept(statement: &str) -> String {
    statement.trim().chars().take(KEPT).collect()
}

/// One name an import brings into the file that writes it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Binding {
    /// The name the imported file declares it by: `Screen`. `default` for a default import, `*`
    /// for a namespace.
    pub name: String,
    /// The name this file writes it by: `Settings` in `{Screen as Settings}`, else `name`.
    pub local: String,
}

/// Whether the file is of the languages where an import binds values, and a module only by `* as`.
pub(super) fn is_script(path: &str) -> bool {
    matches!(
        path.rsplit_once('.').map_or("", |(_, e)| e),
        "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" | "vue" | "svelte"
    )
}

/// What `line` binds in the file at `path`. `None` where the line does not say — a wildcard, a
/// module that brings in all it declares (`import Foundation`, `using A.B;`), a package line, a
/// language not read here, or a line the index cut short.
pub fn bindings(path: &str, line: &str) -> Option<Vec<Binding>> {
    if line.chars().count() >= KEPT {
        return None;
    }
    let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
    let line = line.trim().trim_end_matches(';').trim();
    match ext {
        _ if is_script(path) => script(line),
        "py" | "pyi" => python(line),
        "rs" => rust(line),
        "java" | "kt" | "kts" => dotted(line),
        "php" => php(line),
        _ => None,
    }
}

/// The names `line` binds, as the file at `path` writes them: an alias, never the name it hides.
pub fn binds(path: &str, line: &str) -> Option<Vec<String>> {
    bindings(path, line).map(|b| b.into_iter().map(|b| b.local).collect())
}

/// Whether what `line` binds whole may be a class or an object as well as a module: `require` gives whatever the file
/// exports.
pub fn may_bring_a_value(line: &str) -> bool {
    line.split("require").skip(1).any(|after| after.trim_start().starts_with('('))
}

/// A word a file can write a name as.
fn ident(s: &str) -> Option<String> {
    let s = s.trim();
    let ok = !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$');
    ok.then(|| s.to_string())
}

fn bound(name: &str, local: &str) -> Option<Binding> {
    Some(Binding {
        name: ident(name).or_else(|| (name == "*").then(|| name.to_string()))?,
        local: ident(local)?,
    })
}

/// `a as b` binds `a` as `b`; `a` binds `a`.
fn aliased(item: &str, arrow: &str) -> Option<Binding> {
    match item.split_once(arrow) {
        Some((name, alias)) => bound(name, alias),
        None => bound(item, item),
    }
}

/// `import D, {a, type b as c} from 'x'`, `import * as NS from 'x'`, `import x = require('x')`,
/// `import 'x'`, and CommonJS's (`commonjs`).
fn script(line: &str) -> Option<Vec<Binding>> {
    let Some(rest) = line.strip_prefix("import") else { return commonjs(line) };
    if !rest.starts_with(char::is_whitespace) && !rest.starts_with(['{', '*', '\'', '"']) {
        return None;
    }
    let rest = rest.trim_start();
    // Only for its effect: it binds nothing.
    if rest.starts_with(['\'', '"']) {
        return Some(Vec::new());
    }
    let rest = rest.strip_prefix("type ").map_or(rest, str::trim_start);
    if let Some((name, required)) = rest.split_once('=')
        && required.trim_start().starts_with("require")
    {
        return Some(vec![bound("*", name)?]);
    }
    // The bindings end at the `from` before the quoted path.
    let quote = rest.find(['\'', '"'])?;
    let head = rest[..quote].trim_end().strip_suffix("from")?;
    let (outside, inside) = match (head.find('{'), head.rfind('}')) {
        (Some(open), Some(close)) if open < close => {
            (format!("{} {}", &head[..open], &head[close + 1..]), Some(&head[open + 1..close]))
        }
        (None, None) => (head.to_string(), None),
        _ => return None,
    };
    let mut out = Vec::new();
    for item in inside.into_iter().flat_map(|i| i.split(',')).map(str::trim).filter(|i| !i.is_empty()) {
        let item = item.strip_prefix("type ").map_or(item, str::trim_start);
        out.push(aliased(item, " as ")?);
    }
    for item in outside.split(',').map(str::trim).filter(|i| !i.is_empty()) {
        // `* as NS`: the namespace is the word written.
        match item.strip_prefix('*') {
            Some(ns) => out.push(bound("*", ns.trim_start().strip_prefix("as ")?)?),
            None => out.push(bound("default", item)?),
        }
    }
    Some(out)
}

/// `const {a, b: c} = require('x')`, `const NS = require('x')`, `require('x')`: a property
/// renamed with `:`, the whole module a namespace.
fn commonjs(line: &str) -> Option<Vec<Binding>> {
    let called = |call: &str| {
        let args = call.strip_prefix("require")?.trim_start().strip_prefix('(')?;
        let (path, after) = args.split_once(')')?;
        let path = path.trim();
        let quoted =
            path.len() >= 2 && path.starts_with(['\'', '"', '`']) && path.ends_with(['\'', '"', '`']);
        (quoted && after.trim().is_empty()).then_some(())
    };
    if called(line).is_some() {
        return Some(Vec::new());
    }
    let rest = ["const ", "let ", "var "].iter().find_map(|k| line.strip_prefix(k))?;
    let (pattern, value) = rest.split_once('=')?;
    called(value.trim())?;
    let pattern = pattern.trim();
    match pattern.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
        Some(inside) => {
            inside.split(',').map(str::trim).filter(|i| !i.is_empty()).map(|i| aliased(i, ":")).collect()
        }
        None => Some(vec![bound("*", pattern)?]),
    }
}

/// `from a.b import c, d as e`, `from . import (c, d)`, `import a.b`, `import a.b as c`.
fn python(line: &str) -> Option<Vec<Binding>> {
    if let Some(rest) = line.strip_prefix("from ") {
        let (_, names) = rest.split_once(" import ")?;
        let names = names.trim().trim_start_matches('(').trim_end_matches(')');
        if names.contains('*') {
            return None;
        }
        return names
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(|n| aliased(n, " as "))
            .collect();
    }
    let rest = line.strip_prefix("import ")?;
    rest.split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| {
            let (module, alias) = n.split_once(" as ").map_or((n, None), |(m, a)| (m.trim(), Some(a)));
            // `import os.path` binds `os`.
            let first = module.split('.').next().unwrap_or(module);
            match alias {
                Some(a) => bound(module.rsplit('.').next().unwrap_or(module), a),
                None => bound(first, first),
            }
        })
        .collect()
}

/// The files `name` may be as a module declared in the file at `site`, which Rust's `mod name;`
/// brings in with no `use`: beside a `mod.rs`, else in the folder the file is called after.
pub fn child_module<'a>(site: &str, name: &'a str) -> impl Iterator<Item = String> + use<'a> {
    let (dir, file) = site.rsplit_once('/').map_or((String::new(), site), |(d, f)| (format!("{d}/"), f));
    let within = match file.strip_suffix(".rs") {
        Some("mod" | "lib" | "main") => Some(dir),
        Some(stem) => Some(format!("{dir}{stem}/")),
        None => None,
    };
    within.into_iter().flat_map(move |d| [format!("{d}{name}.rs"), format!("{d}{name}/mod.rs")])
}

/// The files that may declare the file `path` as a module of theirs (`mod name;`), and that name: the
/// other way round from `child_module`. None for a crate's own root.
pub fn parent_modules(path: &str) -> Option<(Vec<String>, &str)> {
    let stem = path.strip_suffix(".rs")?;
    let stem = stem.strip_suffix("/mod").unwrap_or(stem);
    let (dir, name) = stem.rsplit_once('/')?;
    let mut above: Vec<String> = ["mod", "lib", "main"].iter().map(|f| format!("{dir}/{f}.rs")).collect();
    above.push(format!("{dir}.rs"));
    above.retain(|p| p != path);
    (!matches!(name, "lib" | "main" | "mod")).then_some((above, name))
}

/// Whether the Rust `line` is `mod name;`, public or not.
pub fn declares_module(line: &str, name: &str) -> bool {
    module_of(line) == Some((name, ';'))
}

/// Whether the Rust `line` is `mod name;` or opens `mod name {`.
pub fn has_module(line: &str, name: &str) -> bool {
    module_of(line).is_some_and(|(n, _)| n == name)
}

fn module_of(line: &str) -> Option<(&str, char)> {
    let rest = public(line.trim()).strip_prefix("mod ")?;
    let end = rest.find([';', '{'])?;
    Some((rest[..end].trim(), rest[end..].chars().next()?))
}

/// The first word of the path a Rust `use` writes: `base` of `use base::{session, stack};`.
pub fn first_word(line: &str) -> Option<&str> {
    let path = public(line.trim()).strip_prefix("use ")?.trim_start().trim_start_matches("::");
    let end = path.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(path.len());
    Some(&path[..end]).filter(|w| !w.is_empty())
}

/// `use a::b::C;`, `use a::{b, c::D as E, self};`, `pub use …`, `extern crate x;`.
fn rust(line: &str) -> Option<Vec<Binding>> {
    if let Some(name) = public(line).strip_prefix("extern crate ") {
        return Some(vec![aliased(name, " as ")?]);
    }
    let mut out = Vec::new();
    for (path, alias) in use_leaves(line)? {
        let name = path.rsplit("::").next().unwrap_or(&path);
        match alias {
            // `use x as _;` brings a trait's methods in and binds no name.
            Some("_") => {}
            alias => out.push(bound(name, alias.unwrap_or(name))?),
        }
    }
    Some(out)
}

/// What a Rust `line` says of `name`, as a `use` of it alone: `use a::b::C;` of
/// `use a::{b::C, d};`.
pub fn uses_of(line: &str, name: &str) -> Vec<super::index::Shared> {
    let line = line.trim().trim_end_matches(';');
    let leaves = use_leaves(line).unwrap_or_default().into_iter();
    leaves
        .filter(|(path, _)| path.rsplit("::").next() == Some(name))
        .map(|(path, _)| format!("use {path};").into())
        .collect()
}

/// `line` with no `pub` or `pub(crate)` in front.
fn public(line: &str) -> &str {
    line.strip_prefix("pub").map_or(line, |r| {
        let r = r.trim_start();
        if r.starts_with('(') { r.split_once(')').map_or(r, |(_, rest)| rest.trim_start()) } else { r }
    })
}

/// `leaves`, or `None` where one of them is a wildcard.
fn use_leaves(line: &str) -> Option<Vec<(String, Option<&str>)>> {
    leaves(line).filter(|all| !all.iter().any(|(path, _)| path.ends_with('*')))
}

/// The leaves of a Rust `use`, each its whole path and its alias; `self` is the group's own path, and a
/// wildcard ends in `*`. Walked with a stack, in order, so a deep tree cannot overflow it.
pub fn leaves(line: &str) -> Option<Vec<(String, Option<&str>)>> {
    let tree =
        public(line.trim()).strip_prefix("use ")?.trim().trim_end_matches(';').trim_start_matches("::");
    let mut out = Vec::new();
    let mut todo = vec![(tree, String::new())];
    while let Some((tree, parent)) = todo.pop() {
        let tree = tree.trim();
        if tree.is_empty() {
            continue;
        }
        let under = |path: &str| match (parent.as_str(), path) {
            (parent, "") | (parent, "self") if !parent.is_empty() => parent.to_string(),
            ("", path) => path.to_string(),
            (parent, path) => format!("{parent}::{path}"),
        };
        if let Some(open) = tree.find('{') {
            if !tree.ends_with('}') {
                return None;
            }
            let group = under(tree[..open].trim_end_matches("::"));
            let items = split_top(&tree[open + 1..tree.len() - 1]);
            todo.extend(items.into_iter().rev().map(|i| (i, group.clone())));
            continue;
        }
        out.push(match tree.split_once(" as ") {
            Some((path, alias)) => (under(path.trim()), Some(alias.trim())),
            None => (under(tree), None),
        });
    }
    Some(out)
}

/// `a, b::{c, d}, e` split at the commas outside braces.
fn split_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut from) = (0usize, 0usize);
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

/// Java's and Kotlin's `import a.b.C`, `import static a.b.C.m`, `import a.b.C as D`. The
/// `package` line binds nothing the package does not have already: not read here.
fn dotted(line: &str) -> Option<Vec<Binding>> {
    let rest = line.strip_prefix("import ")?.trim();
    let rest = rest.strip_prefix("static ").map_or(rest, str::trim_start);
    if rest.contains('*') {
        return None;
    }
    let (path, alias) = match rest.split_once(" as ") {
        Some((p, a)) => (p.trim(), Some(a)),
        None => (rest, None),
    };
    let last = path.rsplit('.').next()?;
    Some(vec![bound(last, alias.unwrap_or(last))?])
}

/// PHP's `use A\B\C;`, `use A\B\C as D;`, `use A\{B, C as D};`, `use function A\f;`.
fn php(line: &str) -> Option<Vec<Binding>> {
    let rest = line.strip_prefix("use ")?.trim();
    let rest = ["function ", "const "].iter().find_map(|k| rest.strip_prefix(k)).unwrap_or(rest);
    let one = |item: &str| -> Option<Binding> {
        let item = item.trim();
        let (path, alias) = item.split_once(" as ").map_or((item, None), |(p, a)| (p.trim(), Some(a)));
        let last = path.rsplit('\\').next()?;
        bound(last, alias.unwrap_or(last))
    };
    if let (Some(open), true) = (rest.find('{'), rest.ends_with('}')) {
        return rest[open + 1..rest.len() - 1].split(',').filter(|i| !i.trim().is_empty()).map(one).collect();
    }
    rest.split(',').map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::{bindings, binds};

    fn b(path: &str, line: &str) -> Option<Vec<String>> {
        binds(path, line).map(|mut v| {
            v.sort();
            v
        })
    }

    fn some(names: &[&str]) -> Option<Vec<String>> {
        let mut v: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        v.sort();
        Some(v)
    }

    #[test]
    fn a_use_says_of_a_type_only_where_that_type_is() {
        let of = |line, name| super::uses_of(line, name).iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let line = "pub(crate) use crate::{plan::Plan, stack::{fold, undo::{self, Plan as Back}}};";
        assert_eq!(of(line, "Plan"), ["use crate::plan::Plan;", "use crate::stack::undo::Plan;"]);
        assert_eq!(of(line, "undo"), ["use crate::stack::undo;"]);
        assert!(of(line, "stack").is_empty() && of("use a::*;", "a").is_empty());
    }

    #[test]
    fn a_child_module_is_beside_mod_rs_or_in_the_folder_of_its_parents_name() {
        let files = |site, name| super::child_module(site, name).collect::<Vec<_>>();
        assert_eq!(files("src/phone/mod.rs", "act"), ["src/phone/act.rs", "src/phone/act/mod.rs"]);
        assert_eq!(files("src/phone.rs", "act"), ["src/phone/act.rs", "src/phone/act/mod.rs"]);
        assert_eq!(files("lib.rs", "act"), ["act.rs", "act/mod.rs"]);
        assert!(files("src/mod.ts", "act").is_empty());
    }

    #[test]
    fn an_alias_binds_its_new_name_and_not_the_one_it_hides() {
        let line = "import {Screen as ModerationVerificationSettings} from '#/screens/Moderation/VerificationSettings'";
        assert_eq!(b("src/Navigation.tsx", line), some(&["ModerationVerificationSettings"]));
        let pair = &bindings("src/Navigation.tsx", line).unwrap()[0];
        assert_eq!((pair.name.as_str(), pair.local.as_str()), ("Screen", "ModerationVerificationSettings"));
        assert_eq!(b("a.ts", "import D, {type a, b as c} from './x';"), some(&["D", "a", "c"]));
        assert_eq!(b("a.ts", "import * as env from '#/env'"), some(&["env"]));
        assert_eq!(b("a.ts", "import './polyfill'"), some(&[]));
        assert_eq!(b("a.ts", "import fs = require('fs')"), some(&["fs"]));
        assert_eq!(b("a.py", "from a.b import c, d as e"), some(&["c", "e"]));
        assert_eq!(b("a.py", "import os.path"), some(&["os"]));
        assert_eq!(b("a.py", "from x import *"), None);
        assert_eq!(b("a.rs", "use crate::a::{b, c::D as E, self};"), some(&["E", "a", "b"]));
        assert_eq!(b("a.rs", "pub(crate) use super::x::Y;"), some(&["Y"]));
        assert_eq!(b("a.rs", "use std::io::Write as _;"), some(&[]));
        assert_eq!(b("a.rs", "use a::*;"), None);
        assert_eq!(b("A.java", "import static com.acme.Util.format;"), some(&["format"]));
        assert_eq!(b("A.kt", "import com.acme.Order as O"), some(&["O"]));
        assert_eq!(b("A.java", "import com.acme.*;"), None);
        assert_eq!(b("A.java", "package com.acme;"), None);
        assert_eq!(b("A.swift", "import Foundation"), None);
        assert_eq!(b("a.php", "use App\\Models\\{User, Post as P};"), some(&["P", "User"]));
    }

    #[test]
    fn a_commonjs_require_binds_what_it_destructures_or_the_module() {
        assert_eq!(b("a.js", "const { total, tax: vat } = require('./total')"), some(&["total", "vat"]));
        let named = bindings("a.cjs", "const api = require(\"./total\");").unwrap();
        assert_eq!((named[0].name.as_str(), named[0].local.as_str()), ("*", "api"));
        assert_eq!(b("a.js", "require('./setup')"), Some(Vec::new()));
        assert_eq!(b("a.js", "const x = require('./x').total"), None, "not the module itself");
        assert_eq!(b("a.js", "const x = load('./x')"), None);
    }

    #[test]
    fn a_line_the_index_cut_short_says_nothing() {
        let long = format!("import {{{}}} from './x'", vec!["a"; 1200].join(", "));
        let cut = super::kept(&long);
        assert_eq!(binds("a.ts", &cut), None);
    }
}
