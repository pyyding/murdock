//! A repository may keep its refs in tables (`git init --ref-format=reftable`), where no ref, reflog
//! or HEAD is a file to read. The store's and the stack's own tests run here in such repositories
//! (`support::repo` makes one for this program), and below them is each thing read from a file.

#![allow(clippy::duplicate_mod)] // Each file brings `support`.

#[path = "stack_delete.rs"]
mod stack_delete;
#[path = "stack_restack.rs"]
mod stack_restack;
#[path = "stack_store.rs"]
mod stack_store;
mod support;

use murdock_core::git::{Git, Send, look_at_work, repo_stamp, scan, worked_at};
use murdock_core::stack::{PrField, Store, set_pr_text};
use murdock_core::t3::{Row, Threads};
use murdock_core::trace::{Flow, Outcome};
use support::*;

#[test]
fn a_title_on_an_untracked_branch_tracks_it() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "b.txt", "two\n", "b: add");
    assert!(!Store::load(&git).unwrap().is_tracked("feat"));
    set_pr_text(&git, "feat", "main", PrField::Title, "A title").unwrap();
    assert_eq!(Store::load(&git).unwrap().get("feat").unwrap().title.as_deref(), Some("A title"));
}

#[test]
fn a_checkout_names_its_branch() {
    let (tmp, work, _git) = repo();
    let beside = tmp.path().join("beside");
    sh(&work, &["worktree", "add", "-q", "-b", "fix/thing", beside.to_str().unwrap()]);
    assert_eq!(scan::head_of(&work).as_deref(), Some("main"));
    assert_eq!(scan::head_of(&beside).as_deref(), Some("fix/thing"));
    sh(&beside, &["checkout", "-q", "--detach"]);
    assert_eq!(scan::head_of(&beside), None);
}

#[test]
fn a_thread_made_the_branch_it_committed_on() {
    let (tmp, work, git) = repo();
    let beside = tmp.path().join("beside");
    sh(&work, &["worktree", "add", "-q", "-b", "first", beside.to_str().unwrap()]);
    commit(&beside, "b.txt", "two\n", "b: add");
    sh(&beside, &["checkout", "-q", "-b", "second"]);
    let row = Row { id: "t".into(), worktree: beside, ..Row::default() };
    let threads = Threads::from_parts("env", [row], []);
    for branch in ["first", "second"] {
        assert!(threads.newest(git.git_common_dir(), branch).is_some(), "{branch}");
    }
}

#[test]
fn a_push_is_seen_with_what_was_there_before_it() {
    let (_t, work, git) = repo();
    let was = sh(&work, &["rev-parse", "main"]);
    commit(&work, "b.txt", "two\n", "b: add");
    sh(&work, &["branch", "new"]);
    let before = git.tips();
    let send = |branch, over| Send { branch, commit: git.rev_parse(branch).unwrap(), over };
    let refused = git.upload("origin", &[send("main", Some(was.clone())), send("new", None)]).unwrap();
    assert!(refused.is_empty(), "{refused:?}");
    let pushed = git.written_since(&before, &[]).unwrap().pushed;
    let pushed: Vec<_> = pushed.iter().map(|p| (p.branch.as_str(), p.before.clone())).collect();
    assert_eq!(pushed, [("main", Some(was)), ("new", None)]);
}

#[test]
fn a_copy_keeps_the_reflogs() {
    let (_t, work, git) = repo();
    let was = sh(&work, &["rev-parse", "main"]);
    commit(&work, "b.txt", "two\n", "b: add");
    let copy = git.copy(&["main"]).unwrap();
    assert!(copy.git.was_at("main", &was));
    assert!(copy.git.pushed_from_here("main", &was));
}

/// What `ask` says, and how many git processes it took.
fn counted<T>(ask: impl FnOnce() -> T) -> (T, usize) {
    let flow = Flow::start("test", "count");
    let said = ask();
    let cost = flow.cost().git();
    flow.end(Outcome::Ok);
    (said, cost)
}

#[test]
fn a_window_that_looks_again_starts_no_git_until_a_ref_moves() {
    let (tmp, work, git) = repo();
    let beside = tmp.path().join("beside");
    sh(&work, &["worktree", "add", "-q", "-b", "fix", beside.to_str().unwrap()]);
    let there = Git::open(&beside).unwrap();
    let common = git.git_common_dir();
    let look = || {
        look_at_work(common);
        (
            scan::scan(tmp.path(), 2).into_iter().map(|c| c.branch).collect::<Vec<_>>(),
            git.current_branch().ok(),
            there.current_branch().ok(),
            git.trunk().unwrap(),
            repo_stamp(git.git_dir(), common),
        )
    };
    let first = look();
    assert_eq!((first.1.as_deref(), first.2.as_deref()), (Some("main"), Some("fix")));
    assert_eq!(counted(look), (first, 0));

    sh(&beside, &["checkout", "-q", "-b", "other"]);
    assert_eq!(there.current_branch().unwrap(), "other", "seen at once");
    sh(&work, &["checkout", "-q", "--detach"]);
    assert!(git.current_branch().is_err(), "seen at once");
    let moved = look();
    assert_eq!(counted(look), (moved, 0));
}

#[test]
fn an_unfinished_cherry_pick_is_seen_as_it_begins_and_as_it_ends() {
    let (tmp, work, git) = repo();
    let beside = tmp.path().join("beside");
    sh(&work, &["worktree", "add", "-q", "-b", "fix", beside.to_str().unwrap()]);
    commit(&work, "both.txt", "here\n", "here");
    commit(&beside, "both.txt", "there\n", "there");
    let there = Git::open(&beside).unwrap();
    let begun = || [&git, &there].map(|g| g.unfinished());
    assert_eq!(begun(), [None, None]);
    let pick =
        std::process::Command::new("git").arg("-C").arg(&beside).args(["cherry-pick", "main"]).output();
    assert!(!pick.unwrap().status.success(), "it clashes");
    assert_eq!(begun(), [None, Some(murdock_core::git::Unfinished::CherryPick)]);
    sh(&beside, &["cherry-pick", "--abort"]);
    assert_eq!(begun(), [None, None]);
}

#[test]
fn work_is_a_commit_in_any_checkout_and_not_a_fetch_or_a_store_write() {
    let (tmp, work, git) = repo();
    let common = git.git_common_dir();
    let at = || {
        look_at_work(common);
        let (said, cost) = counted(|| worked_at(git.git_dir(), common));
        assert_eq!(cost, 0, "the window's own thread asks this");
        said.unwrap()
    };
    let since = |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    commit_dated(&work, "b.txt", "two\n", "b: add", "2099-01-01T00:00:00Z");
    let committed = at();
    assert_eq!(since(committed), 4_070_908_800);
    sh(&work, &["branch", "more"]);
    set_pr_text(&git, "more", "main", PrField::Title, "A title").unwrap();
    sh(&work, &["fetch", "-q", "origin"]);
    assert_eq!(at(), committed);

    commit_dated(&work, "b.txt", "three\n", "b: more", "2020-01-01T00:00:00Z");
    let before = at();
    assert_eq!(since(before), 1_577_836_800);
    let beside = tmp.path().join("beside");
    sh(&work, &["worktree", "add", "-q", "-b", "fix", beside.to_str().unwrap()]);
    assert!(at() > before, "a worktree's commit is work like any other");
}

#[test]
fn a_cherry_pick_in_progress_is_seen() {
    let (_t, work, _git) = repo();
    sh(&work, &["checkout", "-q", "-b", "side"]);
    commit(&work, "a.txt", "side\n", "a: side");
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "a.txt", "main\n", "a: main");
    let head = sh(&work, &["rev-parse", "main"]);
    let follows = || Git::cannot_follow(&work, &head, &head).unwrap();
    assert_eq!(follows(), None);
    let out = std::process::Command::new("git").arg("-C").arg(&work).args(["cherry-pick", "side"]).output();
    assert!(!out.unwrap().status.success());
    assert!(follows().is_some_and(|why| why.contains("cherry-pick")));
}
