//! Law: a name in a Rust file is what that file declares or its `use` lines bring in, whatever else in the
//! repository has the name. A method called on a value of the type, on its clone or on the type itself is
//! followed to the one type meant, and to no other. A free function is never taken for another of its name.
//!
//! Source: docs/code-intelligence.md §12, "What a call is not"; the Rust reference, "Names". Written after
//! a `Place` handed on by `pub use` was taken for a new one in the next file.
//! Domain: Rust. Two crates, one whose folder does not say its name, three modules that each declare a
//! `Plan` and a `make`, one of them in the user's own folder, and a library's. Files of up to three uses:
//! imported plain, renamed, by the module or the renamed module, by the whole path, handed on under
//! another name (brought in or written as a path) or by a wildcard, by a wildcard, or declared in the file itself.
//! Reference: `expected`, the module each use was written with.
//! Production path: `intel::impact` then `intel::entrypoints`, what `murdock intel entrypoints` calls.
//! Prove it rejects: `the_check_sees_a_use_too_many_and_one_too_few`.

mod oracle;
mod support;

use std::collections::BTreeSet;

use murdock_core::intel::framework;
use proptest::prelude::*;
use support::reach::{commits_all, doors_are, reached};
use support::repo;
use support::tool::write;

/// The modules that declare a `Plan`, as another file writes them. The change is to the first.
const MODULES: [&str; 4] = ["engine::fold", "engine::merge", "crate::fold", "gpui::fold"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Plain,
    Renamed,
    Module,
    ModuleRenamed,
    WholePath,
    HandedOn,
    HandedOnByWildcard,
    /// Under the name it is handed on by, behind the module that does, as a path.
    HandedOnByPath,
    Wildcard,
    Own,
}

const WAYS: [Way; 10] = [
    Way::Plain,
    Way::Renamed,
    Way::Module,
    Way::ModuleRenamed,
    Way::WholePath,
    Way::HandedOn,
    Way::HandedOnByWildcard,
    Way::HandedOnByPath,
    Way::Wildcard,
    Way::Own,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Method,
    OnClone,
    Static,
    Function,
}

const DOES: [Does; 4] = [Does::Method, Does::OnClone, Does::Static, Does::Function];

#[derive(Debug, Clone, Copy)]
struct Use {
    way: Way,
    module: usize,
    does: Does,
}

fn a_use() -> impl Strategy<Value = Use> {
    let way = proptest::sample::select(WAYS.to_vec());
    let does = proptest::sample::select(DOES.to_vec());
    (way, 0..MODULES.len(), does).prop_map(|(way, module, does)| Use { way, module, does })
}

/// What the use `n` of a file adds at its top, and how the file writes the type and the function.
fn written(u: Use, n: usize) -> (String, String, String) {
    let path = MODULES[u.module];
    let (krate, module) = path.split_once("::").unwrap();
    let plain = |top: String| (top, "Plan".to_string(), "make".to_string());
    let renamed = |top: String| (top, format!("It{n}"), format!("it{n}"));
    match u.way {
        Way::Plain => plain(format!("use {path}::{{make, Plan}};\n")),
        Way::Renamed => renamed(format!("use {path}::{{Plan as It{n}, make as it{n}}};\n")),
        Way::Module => (format!("use {path};\n"), format!("{module}::Plan"), format!("{module}::make")),
        Way::ModuleRenamed => {
            (format!("use {path} as m{n};\n"), format!("m{n}::Plan"), format!("m{n}::make"))
        }
        Way::WholePath => (String::new(), format!("{path}::Plan"), format!("{path}::make")),
        Way::HandedOn => {
            renamed(format!("use {krate}::hub::{{{module}_plan as It{n}, {module}_make as it{n}}};\n"))
        }
        Way::HandedOnByPath => {
            let hub = format!("{krate}::hub");
            (String::new(), format!("{hub}::Plan_{module}"), format!("{hub}::{module}_make"))
        }
        Way::HandedOnByWildcard => plain(format!("use {krate}::all_{module}::{{Plan, make}};\n")),
        Way::Wildcard => plain(format!("use {path}::*;\n")),
        Way::Own => plain(declared("own")),
    }
}

/// A file binds `Plan` once, and `fold` once: a later use that would again is written renamed.
fn told_apart(file: &[Use]) -> Vec<Use> {
    let (mut plan, mut module) = (false, false);
    let mut out = file.to_vec();
    for u in &mut out {
        match u.way {
            Way::Plain | Way::HandedOnByWildcard | Way::Wildcard | Way::Own if plan => u.way = Way::Renamed,
            Way::Plain | Way::HandedOnByWildcard | Way::Wildcard | Way::Own => plan = true,
            Way::Module if module => u.way = Way::ModuleRenamed,
            Way::Module => module = true,
            _ => {}
        }
    }
    out
}

fn declared(says: &str) -> String {
    format!(
        "#[derive(Clone)]\npub struct Plan;\n\nimpl Plan {{\n    pub fn told(&self) -> String {{\n        \"{says}\".into()\n    }}\n\n    \
         pub fn of() -> u8 {{\n        \"{says}\".len()\n    }}\n}}\n\npub fn make() -> u8 {{\n    \"{says}\".len()\n}}\n\n"
    )
}

fn source(f: usize, file: &[Use]) -> String {
    let (mut top, mut code) = (String::new(), String::new());
    for (n, u) in file.iter().enumerate() {
        let (brings, ty, function) = written(*u, n);
        top.push_str(&brings);
        let (takes, does) = match u.does {
            Does::Method => (format!("x: &{ty}"), "x.told();".to_string()),
            Does::OnClone => (format!("x: &{ty}"), "let y = x.clone();\n    y.told();".to_string()),
            Does::Static => (String::new(), format!("{ty}::of();")),
            Does::Function => (String::new(), format!("{function}();")),
        };
        code.push_str(&format!("pub fn handle_{f}_{n}({takes}) {{\n    {does}\n}}\n\n"));
    }
    format!("{top}\n{code}")
}

/// The uses that mean the changed module, and those of a free function among them, which the walk need
/// not follow.
fn expected(files: &[Vec<Use>]) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut all, mut free) = (BTreeSet::new(), BTreeSet::new());
    for (f, file) in files.iter().enumerate() {
        for (n, u) in file.iter().enumerate().filter(|(_, u)| u.module == 0 && u.way != Way::Own) {
            let of = if u.does == Does::Function { &mut free } else { &mut all };
            of.insert(format!("handle_{f}_{n}"));
        }
    }
    (all, free)
}

/// The uses that an edit of `engine::fold` reaches.
fn walk(files: &[Vec<Use>]) -> BTreeSet<String> {
    let (_tmp, work, git) = repo();
    let doors = "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n";
    doors_are(&work, "rust", doors);
    write(&work, "crates/base/Cargo.toml", "[package]\nname = \"engine\"\n");
    write(&work, "crates/app/Cargo.toml", "[package]\nname = \"app\"\n");
    let modules = "pub mod fold;\npub mod merge;\npub mod hub;\npub mod all_fold;\npub mod all_merge;\n";
    let names: String = (0..files.len()).map(|f| format!("mod user{f};\n")).collect();
    for (krate, more) in [("base", ""), ("app", names.as_str())] {
        write(&work, &format!("crates/{krate}/src/lib.rs"), format!("{modules}{more}"));
        let mut hub = String::new();
        for m in ["fold", "merge"] {
            write(&work, &format!("crates/{krate}/src/{m}.rs"), declared(&format!("{krate}{m}")));
            write(&work, &format!("crates/{krate}/src/all_{m}.rs"), format!("pub use super::{m}::*;\n"));
            hub.push_str(&format!(
                "pub use crate::{m}::{{Plan as Plan_{m}, Plan as {m}_plan, make as {m}_make}};\n"
            ));
        }
        write(&work, &format!("crates/{krate}/src/hub.rs"), &hub);
    }
    for (f, file) in files.iter().enumerate() {
        write(&work, &format!("crates/app/src/user{f}.rs"), source(f, file));
    }
    commits_all(&work);
    write(&work, "crates/base/src/fold.rs", declared("changed"));
    let walk = reached(&work, &git, &framework::load(&work));
    walk.doors.into_iter().map(|d| d.at).collect()
}

fn check(got: &BTreeSet<String>, files: &[Vec<Use>]) -> Result<(), TestCaseError> {
    let (all, free) = expected(files);
    let sources: String = files.iter().enumerate().map(|(f, file)| source(f, file)).collect();
    let must: BTreeSet<String> = got.difference(&free).cloned().collect();
    prop_assert_eq!(must, all, "\n{}", sources);
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn a_name_is_what_its_file_brings_in(
        files in proptest::collection::vec(proptest::collection::vec(a_use(), 1..4), 12)
    ) {
        let files: Vec<Vec<Use>> = files.iter().map(|f| told_apart(f)).collect();
        check(&walk(&files), &files)?;
    }
}

#[test]
fn the_check_sees_a_use_too_many_and_one_too_few() {
    let files = [vec![Use { way: Way::Plain, module: 0, does: Does::Method }]];
    let right = BTreeSet::from(["handle_0_0".to_string()]);
    assert!(check(&right, &files).is_ok());
    assert!(check(&BTreeSet::new(), &files).is_err());
    let other = [vec![Use { way: Way::Plain, module: 1, does: Does::Method }]];
    assert!(check(&right, &other).is_err());
}
