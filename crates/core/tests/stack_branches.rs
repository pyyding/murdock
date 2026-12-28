//! `local_branches` and `branches`: the Branches view's read. Every local branch but trunk, newest first,
//! from git and the store alone, at a cost that does not grow with the number of branches.

use murdock_core::stack::{
    Action, BranchState, Store, branches, dismiss_offer, local_branches, track, undismiss,
};
use murdock_core::trace::{Flow, Outcome};

mod support;
use support::*;

/// `git init --object-format=sha256`: its IDs have 64 digits.
#[test]
fn a_repository_with_long_ids_is_pushed_restacked_and_undone() {
    use murdock_core::git::journal::{self, By};
    use murdock_core::stack::{push_branch, restack};
    let t = tempfile::tempdir().unwrap();
    let (origin, work) = (t.path().join("origin.git"), t.path().join("work"));
    for (at, bare) in [(&origin, "--bare"), (&work, "--quiet")] {
        let at = at.to_str().unwrap();
        sh(t.path(), &["init", "-q", "-b", "main", "--object-format=sha256", bare, at]);
    }
    sh(&work, &["config", "user.email", "test@example.com"]);
    sh(&work, &["config", "user.name", "Test"]);
    commit(&work, "a.txt", "one\n", "init");
    sh(&work, &["remote", "add", "origin", origin.to_str().unwrap()]);
    sh(&work, &["push", "-q", "-u", "origin", "main"]);
    let git = unkept(&work);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "b.txt", "two\n", "feat");
    track(&git, "feat", "main").unwrap();
    push_branch(&git, "feat").unwrap();
    assert_eq!(sh(&origin, &["rev-parse", "feat"]), sh(&work, &["rev-parse", "feat"]));
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "c.txt", "three\n", "main moved");
    sh(&work, &["checkout", "-q", "feat"]);
    let was = sh(&work, &["rev-parse", "feat"]);
    let (_, done) = journal::recorded(&git, By::Command, "restack", |git| restack(git, "feat")).unwrap();
    assert_eq!(sh(&work, &["merge-base", "main", "feat"]), sh(&work, &["rev-parse", "main"]));
    journal::undo(&git, &done.entry.unwrap()).unwrap();
    assert_eq!(sh(&work, &["rev-parse", "feat"]), was);
}

#[test]
fn every_branch_is_listed_newest_first_with_what_its_row_needs() {
    let (_t, work, git) = repo();
    // Old, quiet work: In flight leaves a branch this old out; the Branches view does not.
    sh(&work, &["checkout", "-q", "-b", "old-work"]);
    commit_dated(&work, "o.txt", "o\n", "old", "2025-01-01T00:00:00Z");
    commit_dated(&work, "o.txt", "o\no\n", "old 2", "2025-01-02T00:00:00Z");
    // Waved away.
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["checkout", "-q", "-b", "waved"]);
    commit_dated(&work, "w.txt", "w\n", "waved", "2026-01-01T00:00:00Z");
    dismiss_offer(&git, "waved").unwrap();
    // A local pull request.
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["checkout", "-q", "-b", "local-pr"]);
    commit_dated(&work, "l.txt", "l\n", "local", "2026-02-01T00:00:00Z");
    track(&git, "local-pr", "main").unwrap();
    // Nothing of its own: trunk holds it.
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["branch", "empty"]);

    let infos = local_branches(&git, &Store::load(&git).unwrap()).unwrap();
    let names: Vec<&str> = infos.iter().map(|i| i.branch.as_str()).collect();
    // `empty` sits on trunk's tip, committed today.
    assert_eq!(names, ["empty", "local-pr", "waved", "old-work"], "newest commit first, trunk left out");

    let get = |b: &str| infos.iter().find(|i| i.branch == b).unwrap();
    assert_eq!(get("old-work").state, BranchState::Branch { commits: 2 });
    assert_eq!(get("old-work").action(), Some(Action::NewPr));
    assert!(!get("old-work").facts.dismissed);
    assert!(get("waved").facts.dismissed, "a dismissed branch is listed, and says so");
    assert_eq!(get("waved").action(), Some(Action::NewPr));
    assert_eq!(get("local-pr").state, BranchState::Local { commits: 1 });
    assert_eq!(get("local-pr").parent.as_deref(), Some("main"));
    assert_eq!(get("empty").state, BranchState::Merged);
    assert_eq!(get("empty").action(), Some(Action::Delete), "0 ahead is merged, and offered for deleting");
    assert!(get("empty").can_delete());
}

#[test]
fn a_branch_origin_deleted_reads_as_merged() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "squashed"]);
    commit(&work, "s.txt", "s\n", "squash me");
    sh(&work, &["push", "-q", "-u", "origin", "squashed"]);
    sh(&work, &["push", "-q", "origin", "--delete", "squashed"]);
    sh(&work, &["fetch", "-q", "--prune"]);
    let infos = local_branches(&git, &Store::load(&git).unwrap()).unwrap();
    let s = infos.iter().find(|i| i.branch == "squashed").unwrap();
    assert!(s.facts.gone);
    assert_eq!(s.state, BranchState::Merged);
    assert!(s.can_delete());
}

#[test]
fn undo_offers_a_dismissed_branch_again() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "waved"]);
    commit(&work, "w.txt", "w\n", "waved");
    dismiss_offer(&git, "waved").unwrap();
    assert!(Store::load(&git).unwrap().dismissed.contains_key("waved"));
    undismiss(&git, "waved").unwrap();
    assert!(!Store::load(&git).unwrap().dismissed.contains_key("waved"));
    undismiss(&git, "waved").unwrap();
}

#[test]
fn hundreds_of_branches_cost_the_same_few_git_processes() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "seed"]);
    commit(&work, "s.txt", "s\n", "seed");
    let tip = sh(&work, &["rev-parse", "HEAD"]);
    let mut script = String::new();
    for i in 0..300 {
        script.push_str(&format!("create refs/heads/b{i} {}\n", tip.trim()));
    }
    let mut child = std::process::Command::new("git")
        .args(["update-ref", "--stdin"])
        .current_dir(&work)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());

    let store = Store::load(&git).unwrap();
    let flow = Flow::start("test", "local_branches");
    let infos = local_branches(&git, &store).unwrap();
    let spent = flow.cost().git();
    flow.end(Outcome::Ok);
    assert_eq!(infos.len(), 301);
    assert!(infos.iter().all(|i| i.facts.commits == 1));
    assert!(spent <= 6, "{spent} git processes for 301 branches");
}

#[test]
fn the_per_branch_count_an_older_git_falls_back_to_agrees_with_the_one_shot_read() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "two"]);
    commit_dated(&work, "a.txt", "a\n", "a", "2026-01-01T00:00:00Z");
    commit_dated(&work, "a.txt", "a\nb\n", "b", "2026-01-02T00:00:00Z");
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["branch", "none"]);
    let fast = git.ahead_of_all("main").unwrap();
    let slow = git.ahead_of_each("main").unwrap();
    assert_eq!(fast, slow);
    assert_eq!(slow.get("two"), Some(&2));
    assert_eq!(slow.get("none"), Some(&0));
}

#[test]
fn origin_s_branches_are_listed_after_the_local_ones_and_say_they_are_not_here() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "teammate"]);
    commit(&work, "t.txt", "t\n", "theirs");
    sh(&work, &["push", "-q", "-u", "origin", "teammate"]);
    sh(&work, &["checkout", "-q", "-b", "mine"]);
    commit(&work, "m.txt", "m\n", "mine");
    sh(&work, &["push", "-q", "-u", "origin", "mine"]);
    sh(&work, &["checkout", "-q", "main"]);
    // Only on origin from here: this clone never had it, or let it go.
    sh(&work, &["branch", "-q", "-D", "teammate"]);

    let infos = branches(&git, &Store::load(&git).unwrap()).unwrap();
    let names: Vec<&str> = infos.iter().map(|i| i.branch.as_str()).collect();
    assert_eq!(
        names,
        ["mine", "teammate"],
        "origin's copy of a local branch is that branch; trunk is left out"
    );
    let theirs = &infos[1];
    assert!(!theirs.facts.local && theirs.facts.on_origin);
    assert_eq!(theirs.state, BranchState::Branch { commits: 1 });
    assert!(!theirs.can_delete(), "nothing here to delete");
    assert!(infos[0].facts.local);
}
