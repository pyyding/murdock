//! Law: what is said of a name before the whole repository is read is what the whole index says of it:
//! the same declarations in the same order for the same reasons, the same uses, the same count of files. So it
//! is where an index from before is held, whatever became of the files since.
//!
//! Source: docs/code-intelligence.md, "What an answer may claim": the first answer is the last.
//! Domain: up to eight files in two folders, TypeScript, Rust, Java and HTML, each declaring, calling and importing
//! some of four names, two of which are parts of others; with no cache, or a cache or a held index of files as they were
//! before any were edited, added or deleted; every name, asked from every file, from one that is not there
//! and from none.
//! Reference: `Index::build` of a copy of the same files with no cache.
//! Production path: `Index::for_name` and `Unread::finish`, what the window's card and the phone's
//! ask.
//! Prove it rejects: `the_check_sees_a_file_left_out`.

mod oracle;
mod support;

use std::path::Path;

use murdock_core::git::Git;
use murdock_core::intel::index::{Index, Mention, Progress};
use murdock_core::intel::peek::{LINES, Peeked, peek};
use proptest::prelude::*;
use support::{repo, sh};

const NAMES: [&str; 4] = ["load", "loadAll", "Plan", "PlanStore"];
const FILES: [&str; 8] = [
    "a/one.ts",
    "a/two.ts",
    "a/three.rs",
    "a/four.java",
    "b/one.ts",
    "b/five.html",
    "b/six.rs",
    "b/seven.java",
];

/// What a file says of each name: that it declares it, calls it, imports it.
type Says = [(bool, bool, bool); 4];
/// The files there are, by their place in `FILES`.
type Tree = Vec<Option<Says>>;

fn tree() -> impl Strategy<Value = Tree> {
    let says = any::<u16>().prop_map(|bits| {
        std::array::from_fn(|n| {
            let bit = |b: usize| bits >> (3 * n + b) & 1 == 1;
            (bit(0), bit(1), bit(2))
        })
    });
    proptest::collection::vec(proptest::option::weighted(0.75, says), FILES.len())
}

fn text(path: &str, says: &Says) -> String {
    let mut out = String::new();
    let said = || NAMES.into_iter().zip(says);
    for (n, _) in said().filter(|(_, s)| s.2) {
        out += &match path.rsplit_once('.').unwrap().1 {
            "ts" => format!("import {{ {n} }} from './two';\n"),
            "rs" => format!("use crate::a::three::{n};\n"),
            "java" => format!("import a.four.{n};\n"),
            _ => format!("<!-- {n} -->\n"),
        };
    }
    for (n, (declares, calls, _)) in said() {
        let (decl, call) = match path.rsplit_once('.').unwrap().1 {
            "ts" => (format!("export function {n}() {{\n  return 1;\n}}\n"), format!("{n}();\n")),
            "rs" => (format!("pub fn {n}() {{}}\n"), format!("fn c_{n}() {{\n    x.{n}();\n}}\n")),
            "java" => (format!("class {n} {{\n}}\n"), format!("class C{n} {{ {n} at = new {n}(); }}\n")),
            _ => (format!("<b id=\"{n}\"></b>\n"), format!("<button (click)=\"{n}()\"></button>\n")),
        };
        out += if *declares { &decl } else { "" };
        out += if *calls { &call } else { "" };
    }
    out
}

/// Makes the checkout hold exactly `tree`. A file that says the same is not written again.
fn write(work: &Path, tree: &Tree) {
    for (path, says) in FILES.iter().zip(tree) {
        let at = work.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        match says.as_ref().map(|s| text(path, s)) {
            Some(text) if std::fs::read_to_string(&at).is_ok_and(|was| was == text) => {}
            Some(text) => std::fs::write(at, text).unwrap(),
            None => drop(std::fs::remove_file(at)),
        }
    }
    sh(work, &["add", "-A"]);
}

type Said = (Peeked, Vec<Mention>);

fn said(git: &Git, index: &Index, name: &str, from: Option<&str>) -> Said {
    (peek(git, index, name, from, None, None, LINES), index.uses_of(git.root(), name))
}

fn check(first: &Said, whole: &Said) -> Result<(), TestCaseError> {
    prop_assert_eq!(first, whole);
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn the_first_answer_is_the_last(
        was in proptest::option::of((tree(), any::<bool>())),
        now in tree(),
        name in 0..NAMES.len(),
        from in proptest::option::of(0..=FILES.len()),
    ) {
        let (_tmp, work, git) = repo();
        let from = from.map(|f| *FILES.get(f).unwrap_or(&"a/gone.ts"));
        let held = was.and_then(|(was, keeps)| {
            write(&work, &was);
            let index = Index::build(&git).unwrap();
            // Asked before, so that what it keeps from an answer is there to go stale.
            let _ = (index.declared("load"), index.candidates("load"), index.based_on("load"));
            keeps.then_some(index)
        });
        write(&work, &now);
        let (_bare, copy, fresh) = repo();
        write(&copy, &now);
        let whole = Index::build(&fresh).unwrap();
        let expected = said(&fresh, &whole, NAMES[name], from);

        let (index, unread) = Index::for_name(&git, held, NAMES[name], from, &Progress::default()).unwrap();
        check(&said(&git, &index, NAMES[name], from), &expected)?;
        let index = unread.finish(index).unwrap().expect("nobody else reads it");
        prop_assert_eq!(index.waiting, 0);
        prop_assert!(index.files.keys().eq(whole.files.keys()));
        for other in NAMES {
            check(&said(&git, &index, other, from), &said(&fresh, &whole, other, from))?;
            prop_assert_eq!(index.declared(other), whole.declared(other));
            prop_assert_eq!(index.candidates(other), whole.candidates(other));
        }
    }
}

#[test]
fn the_check_sees_a_file_left_out() {
    let (_tmp, work, git) = repo();
    let mut tree: Tree = vec![None; FILES.len()];
    tree[0] = Some([(true, false, false); 4]);
    tree[4] = tree[0];
    write(&work, &tree);
    let mut index = Index::build(&git).unwrap();
    let whole = said(&git, &index, "load", Some(FILES[0]));
    check(&whole, &whole).unwrap();
    index.files.remove(FILES[4]);
    check(&said(&git, &index, "load", Some(FILES[0])), &whole).unwrap_err();
}

#[test]
fn what_no_grammar_can_read_is_counted_once_and_read_once() {
    let (_tmp, work, git) = repo();
    std::fs::write(work.join("latin.java"), b"class load { /* \xe9 */ }\n").unwrap();
    std::fs::write(work.join("fits.ts"), "export function load() {}\n").unwrap();
    // Two sides of a conflict, as a merge leaves them.
    std::fs::write(work.join("torn.ts"), "<<<<<<< ours\nlet load = 1;\n>>>>>>> theirs\n").unwrap();
    sh(&work, &["add", "-A"]);
    let blob = sh(&work, &["rev-parse", ":fits.ts"]);
    sh(&work, &["rm", "-q", "--cached", "torn.ts"]);
    for stage in [2, 3] {
        let other = work.join("sides");
        std::fs::write(&other, format!("100644 {blob} {stage}\ttorn.ts\n")).unwrap();
        let sides = std::fs::File::open(&other).unwrap();
        let ran = std::process::Command::new("git")
            .args(["update-index", "--index-info"])
            .current_dir(&work)
            .stdin(sides)
            .status()
            .unwrap();
        assert!(ran.success());
    }
    assert_eq!(git.tracked_files().unwrap().iter().filter(|p| *p == "torn.ts").count(), 2);

    let (index, unread) = Index::for_name(&git, None, "load", None, &Progress::default()).unwrap();
    let first = said(&git, &index, "load", None);
    let index = unread.finish(index).unwrap().unwrap();
    check(&first, &said(&git, &index, "load", None)).unwrap();
    assert_eq!(index.files.len(), 3);

    let (_, unread) = Index::for_name(&git, Some(index), "load", None, &Progress::default()).unwrap();
    assert!(unread.is_empty(), "nothing changed, and something is read again");
}
