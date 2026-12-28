//! Whether what an import binds is a library's, and so nothing the project declares.

use std::path::Path;

use super::super::imports;
use super::super::lang::{self, Lang};
use super::super::shortcuts::{Lead, Shortcuts, folder_of};
use super::super::symbols::imports_within;
use super::spec::{Fixed, Outside, Spec};
use super::{
    Brought, Ctx, declared, is_one_of, is_under, libraries, own_packages, plain, specs_of, written_down,
};

/// A name in a file, and what may be asked of what it stands for.
pub struct Head<'a> {
    pub root: &'a Path,
    pub from: &'a str,
    /// What the file says.
    pub text: &'a str,
    pub name: &'a str,
    /// The line it is written on, where that is known.
    pub line: Option<u32>,
    /// What is asked for is a member of it, which a project may be able to add (`fixed_members`).
    pub on_it: bool,
}

/// Whether the imports that count where `head` is written bind it to a library, and to nothing of the project.
/// `theirs` are the project's files that declare what is asked for.
pub fn is_a_library_s<'a>(head: &Head, theirs: impl Fn() -> Vec<&'a str>) -> bool {
    let Head { root, from, name, .. } = *head;
    let Some(lang) = Lang::of_path_in(root, from) else { return false };
    let specs = specs_of(root, lang);
    let shortcuts = Shortcuts::new(root);
    let files = lang::repo_files(root);
    let mut binding: Vec<(Brought, Lead)> = Vec::new();
    // The other words the file's imports bind: `use crate::shape; use shape::Side;`.
    let mut others: Vec<String> = Vec::new();
    // A module of the project's is taken in whole: `use super::*;`.
    let mut whole = false;
    for (statement, within) in imports_within(lang, head.text) {
        let bound = imports::binds(from, &statement).unwrap_or_default();
        let read =
            specs.iter().enumerate().flat_map(|(ix, s)| libraries(&shortcuts, from, ix, s, &statement));
        let mine: Vec<_> = read.filter(|(b, _)| b.bound() == Some(name)).collect();
        let binds = !mine.is_empty() || bound.iter().any(|b| b == name);
        match (within, head.line) {
            (Some((first, last)), Some(line)) if !(first..=last).contains(&line) => continue,
            (Some(_), None) if binds => return false,
            _ => {}
        }
        if mine.is_empty() {
            // No library is written so: `from .models import Page`.
            if binds {
                return false;
            }
            whole |= statement.contains('*')
                && imports::first_word(&statement).is_some_and(|w| {
                    specs.iter().any(|s| s.is_local(w)) || is_a_module_here(head, w, &files)
                });
            others.extend(bound);
        }
        binding.extend(mine);
    }
    let ctx = Ctx::new(root, from);
    !binding.is_empty()
        && binding.iter().all(|(b, lead)| {
            let spec = &specs[b.spec];
            let a_type = name.starts_with(char::is_uppercase);
            let its_own = match spec.file.fixed_members.get(lang.name()) {
                _ if b.name.is_none() => true,
                Some(Fixed::All) => true,
                Some(Fixed::Types) => a_type,
                // `use std::fmt;` binds a module by its name.
                None => spec.file.bare_package && !a_type,
            };
            let known = || {
                spec.standard(&b.written).is_some()
                    || b.package
                        .as_deref()
                        .is_some_and(|p| declared(spec, &ctx).contains_key(&super::locate::fold(p)))
            };
            (!head.on_it || its_own)
                && matches!(lead, Lead::Elsewhere | Lead::Library(_))
                && !others.iter().any(|o| Some(o) == b.package.as_ref())
                && is_outside(spec, &ctx, head, b, &files, &theirs)
                && (!whole || known())
        })
}

/// Whether the path `b` was imported by leads out of the project, by what its spec says shows it.
fn is_outside<'a>(
    spec: &Spec,
    ctx: &Ctx,
    head: &Head,
    b: &Brought,
    files: &[String],
    theirs: impl Fn() -> Vec<&'a str>,
) -> bool {
    let Some(shows) = spec.file.outside else { return false };
    let own = own_packages(spec, ctx);
    if b.package.as_deref().is_some_and(|p| is_one_of(&own, p)) {
        return false;
    }
    // A build file that should give the project's own name and is not there leaves it unknown.
    let nameless = own.is_empty() && !spec.own.is_empty();
    let parts: &[char] = if b.written.contains('/') { &['/'] } else { &['.', ':'] };
    let path: Vec<&str> = b.written.split(parts).filter(|s| !s.is_empty()).collect();
    let Some(first) = path.first() else { return false };
    let standard = spec.standard(&b.written).is_some();
    match shows {
        Outside::Needed => {
            let needed = written_down(&spec.needed, ctx);
            standard || b.package.as_deref().is_some_and(|p| needed.contains_key(&super::locate::fold(p)))
        }
        Outside::NoFolder => {
            let by_line = || {
                let mut left_out = theirs().into_iter().filter_map(|file| left_out(head.root, file));
                left_out.any(|package| is_under(&b.written, &package))
            };
            !nameless && (standard || !leads_to_a_folder(&path, files) && !by_line())
        }
        Outside::NoFile => {
            // The folder of the script that runs is one that imports start from, and so may the checkout's be.
            let starts = ["", folder_of(head.from)];
            !starts.iter().any(|folder| !standard && is_in(spec, folder, first, files))
                && !is_at_the_top(spec, first, files)
        }
        Outside::NoModule => !nameless && !is_a_module_here(head, first, files),
    }
}

/// Whether files of the project lie where a beginning of the import path leads: `com/acme/orders` for
/// `com.acme.orders.Order`.
fn leads_to_a_folder(path: &[&str], files: &[String]) -> bool {
    let shortest = path.len().min(2);
    let written: Vec<String> = (shortest..=path.len()).map(|n| path[..n].join("/")).collect();
    files.iter().map(|f| folder_of(f)).any(|folder| {
        let ends =
            |w: &String| folder.strip_suffix(w.as_str()).is_some_and(|r| r.is_empty() || r.ends_with('/'));
        written.iter().any(ends)
    })
}

/// What the folders of `file` leave out of its package: `com.acme` where `app/src/orders/Order.kt` is in
/// `com.acme.orders`.
fn left_out(root: &Path, file: &str) -> Option<String> {
    let text = plain::source(&root.join(file))?;
    let package = text.lines().find_map(|line| line.trim().strip_prefix("package "))?;
    let mut path: Vec<&str> = package.trim().trim_end_matches(';').split('.').collect();
    let mut folders = folder_of(file).rsplit('/');
    while path.last().is_some_and(|last| folders.next() == Some(last)) {
        path.pop();
    }
    (!path.is_empty()).then(|| path.join("."))
}

fn is_code(spec: &Spec, file: &str) -> bool {
    file.rsplit_once('.').is_some_and(|(_, e)| spec.file.extensions.iter().any(|x| x == e))
}

/// Whether the folder has code called `first`: `utils.py`, or a file in `utils/`.
fn is_in(spec: &Spec, folder: &str, first: &str, files: &[String]) -> bool {
    let at = if folder.is_empty() { first.to_string() } else { format!("{folder}/{first}") };
    let is_it = |rest: &str| rest.starts_with('/') || rest.starts_with('.') && !rest.contains('/');
    files.iter().any(|f| f.strip_prefix(&at).is_some_and(is_it) && is_code(spec, f))
}

/// Whether a file or a folder that is in no package itself is called `first`: `app` for `app.models`.
fn is_at_the_top(spec: &Spec, first: &str, files: &[String]) -> bool {
    let package_file = spec.file.package_file.as_deref().unwrap_or_default();
    let mut above: Vec<&str> = Vec::new();
    for file in files.iter().filter(|f| is_code(spec, f)) {
        let mut start = 0;
        for part in file.split('/') {
            let last = start + part.len() == file.len();
            let called = if last { part.rsplit_once('.').map_or(part, |(stem, _)| stem) } else { part };
            if called == first {
                above.push(&file[..start]);
            }
            start += part.len() + 1;
        }
    }
    above.sort_unstable();
    above.dedup();
    above.iter().any(|folder| !files.contains(&format!("{folder}{package_file}")))
}

/// Whether `first` is a module or a type of the project where a Rust file writes it.
fn is_a_module_here(head: &Head, first: &str, files: &[String]) -> bool {
    first.starts_with(char::is_uppercase)
        || imports::child_module(head.from, first).any(|f| files.contains(&f))
        || head.text.lines().any(|line| imports::has_module(line, first))
}
