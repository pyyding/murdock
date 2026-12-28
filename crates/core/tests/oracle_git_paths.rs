//! Law: what git holds is given back as it was written: a path, a subject, an author, a branch.
//!
//! Source: `docs/oracle.md`, "what a person sees is what a fresh read says"; review of
//! 2026-12-18.
//! Domain: names of one to five pieces, of letters of any script, quotes, backslashes, tabs, newlines,
//! control characters, what git reads as a pattern or an option, and what git itself writes round a name
//! (` b/`, ` -> `); a subject, an author and a branch of the same with what git refuses in each left
//! out. A file changed, added, renamed, in conflict, in a folder, in another worktree. Held apart: a name
//! that is not UTF-8, and whitespace git cuts from the ends of a subject and an author.
//! Reference: the names the test wrote.
//! Production path: every reader of `git::Git` that lists paths, its commits and refs, its patches, its
//! searches and `replay`, and the code index over them.
//! Prove it rejects: `a_list_read_by_the_line_is_told_apart`, and by hand: any one reader without `-z`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;

use murdock_core::git::grep::{Grep, Stop};
use murdock_core::git::{Rebase, Replay};
use murdock_core::intel::index::Index;
use murdock_core::review::{Diff, FileStatus};
use proptest::prelude::*;
use support::sh;

const ANY: &[&str] = &[
    "a", "Z", "ü", "日本", "🎉", " ", "\t", "\"", "\\", "'", ":", "*", "[x]", "?", "-", "#", "%s", "|", "!",
    "\u{1}", "\u{7f}", "\r", "\u{1e}", "\u{1f}", " b", " -> ",
];
/// What git takes in a branch's name besides letters.
const IN_A_BRANCH: &[&str] = &["ü", "日本", "\"", "'", "%s", "|", "!", "-", "@", "#", "$", "(", ";", "/x"];

fn path() -> impl Strategy<Value = String> {
    let piece = prop_oneof![9 => prop::sample::select(ANY), 1 => Just("\n")];
    prop::collection::vec(piece, 1..6).prop_map(|p| p.concat())
}

fn of(pieces: &'static [&'static str]) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(pieces), 0..6).prop_map(|p| format!("a{}z", p.concat()))
}

fn same<T: Ord + std::fmt::Debug>(who: &str, got: Vec<T>, want: Vec<T>) -> Result<(), TestCaseError> {
    let sorted = |v: Vec<T>| v.into_iter().collect::<BTreeSet<_>>();
    prop_assert_eq!(sorted(got), sorted(want), "{}", who);
    Ok(())
}

fn paths(d: &Diff) -> Vec<String> {
    d.files.iter().map(|f| f.path.clone()).collect()
}

fn write(work: &Path, path: &str, text: &str) {
    std::fs::write(work.join(path), text).unwrap();
}

#[derive(Debug, Clone)]
struct Names {
    file: String,
    folder: String,
    inner: String,
    new: String,
    renamed: String,
    author: String,
    subject: String,
    branch: String,
}

prop_compose! {
    fn names()(
        all in prop::collection::btree_set(path(), 5).prop_map(Vec::from_iter).prop_shuffle(),
        author in of(ANY).prop_map(|a| a.replace('>', "")), subject in of(ANY), branch in of(IN_A_BRANCH),
    ) -> Names {
        let [file, folder, inner, new, renamed] = <[String; 5]>::try_from(all).unwrap();
        Names { file, folder, inner, new, renamed, author, subject, branch }
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn what_git_holds_is_read_back_as_it_was_written(n in names()) {
        check(&n)?;
    }
}

fn check(n: &Names) -> Result<(), TestCaseError> {
    let (t, work, git) = support::repo();
    let inside = format!("{}/{}", n.folder, n.inner);
    std::fs::create_dir(work.join(&n.folder)).unwrap();
    write(&work, &n.file, "a needle here\nmore\nand more\n");
    write(&work, &inside, "other\n");
    sh(&work, &["add", "-A"]);
    let who = format!("{} <w@example.com>", n.author);
    sh(&work, &["commit", "-q", "--cleanup=verbatim", "--author", &who, "-m", &n.subject]);
    let base = git.rev_parse("HEAD").unwrap();
    let held = || vec!["a.txt".to_string(), n.file.clone(), inside.clone()];

    same("list_files", git.list_files(None).unwrap(), held())?;
    same("list_files at", git.list_files(Some("HEAD")).unwrap(), held())?;
    same("tracked_files", git.tracked_files().unwrap(), held())?;
    same("tracked_paths", git.tracked_paths().unwrap().into_iter().collect(), held())?;
    prop_assert_eq!(git.show_file(Some("HEAD"), &inside).unwrap(), "other\n");
    let added = git.diff_commit("HEAD").unwrap();
    same("a commit's patch", paths(&added), vec![n.file.clone(), inside.clone()])?;
    prop_assert!(added.files.iter().all(|f| f.status == FileStatus::Added), "{:?}", added.files);

    let one = git.commit_of("HEAD").unwrap();
    prop_assert_eq!((&one.author, &one.message.subject), (&n.author, &n.subject));
    let all: Vec<_> = git.commits("HEAD~1", "HEAD").unwrap().into_iter().map(|c| c.message.subject).collect();
    prop_assert_eq!(&all, std::slice::from_ref(&n.subject));
    prop_assert_eq!(&git.refs().unwrap().heads["main"].subject, &n.subject);

    let found = git.grep_words_in(&["needle"], &[], &[]).unwrap();
    prop_assert_eq!(found, vec![(n.file.clone(), 1, "a needle here".to_string())]);
    let hits = git.grep_text("needle", Grep::default(), None, 9, &Stop::default()).unwrap();
    same("grep_text", hits.into_iter().map(|h| h.path).collect(), vec![n.file.clone()])?;

    // In the checkout: one changed, one new.
    write(&work, &n.file, "a needle here\nmore\nand more, changed\n");
    write(&work, &n.new, "new\n");
    same("changed_since", git.changed_since("HEAD", &[&n.file, &inside]).unwrap(), vec![n.file.clone()])?;
    same("changed_paths", git.changed_paths().unwrap(), vec![n.file.clone(), n.new.clone()])?;
    prop_assert_eq!(git.dirty_files().unwrap(), 1);
    same("unstaged", paths(&git.diff_unstaged().unwrap()), vec![n.file.clone()])?;
    std::fs::remove_file(work.join(&n.new)).unwrap();

    // Renamed: one change, under its name now, which knows the one before.
    sh(&work, &["commit", "-q", "-am", "changed"]);
    let ours = git.rev_parse("HEAD").unwrap();
    sh(&work, &["mv", "--", &n.file, &n.renamed]);
    same("renamed", git.changed_paths().unwrap(), vec![n.renamed.clone()])?;
    prop_assert_eq!((git.dirty_files().unwrap(), git.staged_files().unwrap()), (1, 1));
    let staged = git.diff_staged().unwrap();
    let as_shown = (&staged.files[0].path, staged.files[0].old_path.as_ref());
    prop_assert_eq!(as_shown, (&n.renamed, Some(&n.file)));
    sh(&work, &["reset", "-q", "--hard"]);

    // Both sides change the same line.
    sh(&work, &["checkout", "-q", "-b", &n.branch, &base]);
    write(&work, &n.file, "a needle here\nmore\nand something else\n");
    sh(&work, &["commit", "-q", "-am", "theirs"]);
    match git.replay("main", &base, &n.branch).unwrap() {
        Replay::Conflict(c) => prop_assert_eq!(c.files, vec![n.file.clone()]),
        other => prop_assert!(false, "{:?}", other),
    }
    let stops = git.rebase_onto("main", &base, &n.branch).unwrap();
    prop_assert!(matches!(stops, Rebase::Conflict(_)));
    sh(&work, &["rebase", "--abort"]);
    prop_assert!(git.holds(&ours).is_ok());

    // In another worktree.
    let branches = git.local_branches().unwrap();
    prop_assert!(branches.contains(&n.branch), "{:?}", branches);
    sh(&work, &["checkout", "-q", "main"]);
    let beside = t.path().canonicalize().unwrap().join(format!("w{}w", n.folder));
    sh(&work, &["worktree", "add", "-q", beside.to_str().unwrap(), &n.branch]);
    prop_assert_eq!(git.linked_worktrees().unwrap().remove(&n.branch), Some(beside.clone()));
    prop_assert_eq!(git.holder_of(&n.branch).unwrap(), Some(beside.clone()));
    prop_assert_eq!(git.checkouts().unwrap().remove(&n.branch), Some(beside.clone()));
    Ok(())
}

/// A file whose name is not plain ASCII is one the code search reads.
#[test]
fn a_file_with_a_letter_like_u_umlaut_is_in_the_index() {
    let (_t, work, git) = support::repo();
    support::commit(&work, "über größe.rs", "pub fn measured() {}\n", "a file");
    let index = Index::build(&git).unwrap();
    assert_eq!(index.candidates("measured"), ["über größe.rs"]);
}

#[test]
fn a_list_read_by_the_line_is_told_apart() {
    let (_t, work, git) = support::repo();
    for name in ["ü.txt", "a\nb.txt"] {
        support::commit(&work, name, "text\n", "a file");
        let by_the_line: Vec<String> = sh(&work, &["ls-files"]).lines().map(str::to_string).collect();
        assert!(same("ls-files", by_the_line, git.tracked_files().unwrap()).is_err());
    }
}
