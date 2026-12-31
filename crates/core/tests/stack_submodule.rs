//! A submodule that is at another commit than the branch says: whose work that is, and what a push says of it.

mod support;

use std::path::{Path, PathBuf};

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::journal::Recording;
use murdock_core::stack::{hop, plan, pull_remote, said};
use support::*;

/// feat-b, pushed with `lib` at "one" of its two commits, and a teammate who moved it to "two" there.
fn moved_by_a_teammate() -> (tempfile::TempDir, PathBuf, Recording, FakeForge, PathBuf) {
    let (t, work, git, forge) = support::pushed(ProviderKind::Bitbucket);
    let lib = t.path().join("lib");
    let ids = format!("--object-format={}", sh(&work, &["rev-parse", "--show-object-format"]));
    sh(t.path(), &["init", "-q", "-b", "main", &ids, "lib"]);
    sh(&lib, &["config", "user.name", "Mate"]);
    sh(&lib, &["config", "user.email", "mate@example.com"]);
    commit(&lib, "v", "1\n", "one");
    commit(&lib, "v", "2\n", "two");
    let from = lib.to_str().unwrap();
    sh(&work, &["checkout", "-q", "feat-b"]);
    sh(&work, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", from, "lib"]);
    sh(&work.join("lib"), &["checkout", "-q", "HEAD~1"]);
    sh(&work, &["add", "lib"]);
    sh(&work, &["commit", "-q", "-m", "lib at one"]);
    push_branch(&git, "feat-b").unwrap();
    let mate = t.path().join("mate");
    sh(t.path(), &["clone", "-q", "-b", "feat-b", "origin.git", "mate"]);
    let two = sh(&lib, &["rev-parse", "main"]);
    sh(&mate, &["update-index", "--cacheinfo", &format!("160000,{two},lib")]);
    mate_commits(&mate, "lib at two");
    (t, work, git, forge, mate)
}

fn mate_commits(mate: &Path, subject: &str) {
    sh(mate, &["-c", "user.name=Mate", "-c", "user.email=mate@example.com", "commit", "-q", "-m", subject]);
    sh(mate, &["push", "-q", "origin", "feat-b"]);
}

fn lib_on(work: &Path, rev: &str) -> String {
    sh(work, &["rev-parse", &format!("{rev}:lib")])
}

/// The advice was to commit or stash first: a stash has nothing to take, and a commit put the old one back.
#[test]
fn one_that_a_pull_left_behind_stops_nothing_and_is_said() {
    let (_t, work, git, _, mate) = moved_by_a_teammate();
    let was = sh(&work.join("lib"), &["rev-parse", "HEAD"]);
    pull_remote(&git, "feat-b").unwrap();
    assert_eq!(sh(&work, &["status", "--porcelain"]), "M lib");
    let line =
        "lib is a submodule at another commit than the branch says: `git submodule update` brings it there";
    assert_eq!(said::submodules(&git).as_deref(), Some(line));
    assert!(git.is_clean().unwrap());

    stage(&mate, "t", "t\n");
    mate_commits(&mate, "more");
    assert_eq!(pull_remote(&git, "feat-b").unwrap(), "Pulled feat-b: got Mate’s commit");
    commit(&work, "mine", "mine\n", "mine");
    push_branch(&git, "feat-b").unwrap();
    assert_eq!(lib_on(&work, "origin/feat-b"), lib_on(&mate, "HEAD"), "what the teammate moved stays moved");
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "under", "under\n", "under");
    restack(&git, "feat-a").unwrap();
    hop::go(&git, "feat-b").unwrap();
    assert_eq!(sh(&work.join("lib"), &["rev-parse", "HEAD"]), was, "no submodule is moved by any of it");
}

/// Fetched by its id alone, as a shallow one is.
#[test]
fn one_at_a_commit_that_only_the_branch_on_origin_names_is_no_work_of_mine() {
    let (_t, work, git, _, _) = moved_by_a_teammate();
    let lib = work.join("lib");
    let refs = sh(&lib, &["for-each-ref", "--format=%(refname)"]);
    refs.lines().for_each(|r| drop(sh(&lib, &["update-ref", "--no-deref", "-d", r])));
    pull_remote(&git, "feat-b").unwrap();
    assert!(git.is_clean().unwrap());
}

#[test]
fn work_of_mine_in_one_is_named_as_what_it_is() {
    let (_t, work, git, _, mate) = moved_by_a_teammate();
    pull_remote(&git, "feat-b").unwrap();
    stage(&mate, "t", "t\n");
    mate_commits(&mate, "more");
    let (lib, tip) = (work.join("lib"), git.rev_parse("feat-b").unwrap());
    let refused = |why: &str| {
        for said in [pull_remote(&git, "feat-b").map(drop), hop::go(&git, "main")] {
            assert_eq!(said.unwrap_err().to_string(), why);
        }
        assert!(!git.is_clean().unwrap());
        assert_eq!((git.rev_parse("feat-b").unwrap(), said::submodules(&git)), (tip.clone(), None));
    };
    std::fs::write(lib.join("v"), "mine\n").unwrap();
    refused("the submodule lib has changed files; commit or stash them in it first");
    sh(&lib, &["-c", "user.name=T", "-c", "user.email=t@example.com", "commit", "-qam", "three"]);
    let nowhere = "the submodule lib is at “three”, a commit that is on no branch of its origin; push it from there first";
    refused(nowhere);
    // Staged, it is a change like any other.
    sh(&work, &["add", "lib"]);
    let work = git.work_here().unwrap();
    assert_eq!((work.files, work.submodules.len()), (1, 0));
}

#[test]
fn a_push_that_puts_one_back_names_whose_move_goes() {
    for fetched in [true, false] {
        let (_t, work, git, forge, _) = moved_by_a_teammate();
        // Without the newer one in it: only this repository says which was first.
        sh(&work, &["config", "fetch.recurseSubmodules", if fetched { "yes" } else { "no" }]);
        sh(&work, &["config", "protocol.file.allow", "always"]);
        pull_remote(&git, "feat-b").unwrap();
        let shown = || plan::push(&git, &forge, "feat-b", None).unwrap();
        let said = "feat-b puts the submodule lib back to an older commit than “lib at two” by Mate gave it";
        commit(&work, "mine", "mine\n", "mine");
        assert!(!shown().notes.iter().any(|n| n.contains("submodule")), "{:?}", shown().notes);
        sh(&work, &["commit", "-qam", "my changes"]);
        assert!(shown().notes.contains(&said.to_string()), "{:?}", shown().notes);
        if fetched {
            // The newer one again, which was there before the older one: what is in it says which is which.
            push_branch(&git, "feat-b").unwrap();
            sh(&work, &["-C", "lib", "checkout", "-q", "origin/main"]);
            sh(&work, &["commit", "-qam", "two again"]);
            assert!(!shown().notes.iter().any(|n| n.contains("submodule")), "{:?}", shown().notes);
        }
    }
}
