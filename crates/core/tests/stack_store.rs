//! The stack store: what `refs/murdock/data` holds, and how tracking writes to it.

use murdock_core::git::repo_stamp;
use murdock_core::stack::{Store, stack_of, swallowed, track, untrack, untrack_with};

mod support;
use support::*;

#[test]
fn store_round_trips_through_the_ref() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let store = Store::load(&git).unwrap();
    assert_eq!(store.get("feat-a").unwrap().parent, "main");
    assert_eq!(store.get("feat-a").unwrap().base, sh(&work, &["rev-parse", "main"]));
    assert_eq!(store.get("feat-b").unwrap().parent, "feat-a");
    assert_eq!(store.get("feat-b").unwrap().base, sh(&work, &["rev-parse", "feat-a"]));
    assert_eq!(store.ancestors("feat-b"), vec!["feat-a"]);
    assert_eq!(store.descendants("feat-a"), vec!["feat-b"]);
    assert_eq!(store.topological(), vec!["feat-a", "feat-b"]);
    assert!(sh(&work, &["cat-file", "blob", "refs/murdock/data:data.json"]).contains("\"feat-b\""));
    let history = Store::history(&git, 10).unwrap();
    let messages: Vec<&str> = history.iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(messages, vec!["track feat-b on feat-a", "track feat-a on main"]);

    let entries = stack_of(&git, &store, "feat-b").unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.branch.as_str()).collect();
    assert_eq!(names, vec!["feat-a", "feat-b"]);
    assert!(entries.iter().all(|e| !e.needs_restack));
    assert!(entries[1].current);
}

#[test]
fn a_copy_held_while_others_write_saves_only_its_own_changes() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let mut held = Store::load(&git).unwrap();
    held.branches.get_mut("feat-b").unwrap().description = Some("x".into());
    held.save(&git, "edit feat-b").unwrap();

    // Meanwhile: a title typed on the same branch, a new branch, and one let go of.
    let mut other = Store::load(&git).unwrap();
    other.branches.get_mut("feat-b").unwrap().title = Some("Typed".into());
    other.branches.remove("feat-a");
    let mut new = other.branches["feat-b"].clone();
    new.description = None;
    new.title = None;
    other.branches.insert("feat-c".into(), new.clone());
    let mut both = new.clone();
    both.title = Some("Theirs".into());
    other.branches.insert("feat-d".into(), both);
    other.save(&git, "elsewhere").unwrap();

    // A change taken back reaches the ref too, though it is what the copy was first read with.
    held.branches.get_mut("feat-b").unwrap().description = None;
    held.branches.get_mut("feat-a").unwrap().base = "y".into();
    held.branches.insert("feat-d".into(), new);
    held.save(&git, "take it back").unwrap();

    let now = Store::load(&git).unwrap();
    assert_eq!(now, held);
    assert_eq!(now.get("feat-b").unwrap().title.as_deref(), Some("Typed"));
    assert_eq!(now.get("feat-b").unwrap().description, None);
    assert_eq!(now.get("feat-d").unwrap().title.as_deref(), Some("Theirs"));
    assert!(now.is_tracked("feat-c") && !now.is_tracked("feat-a"));
}

#[test]
fn saves_at_once_all_land() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    std::thread::scope(|s| {
        for n in 0..6 {
            let git = &git;
            murdock_core::work::spawn_scoped(s, "stack_store", move || {
                let mut store = Store::load(git).unwrap();
                store.dismissed.insert(format!("b{n}"), "tip".into());
                store.save(git, "dismiss").unwrap();
            });
        }
    });
    assert_eq!(Store::load(&git).unwrap().dismissed.len(), 6);
}

#[test]
fn track_rejects_cycles_and_untrack_needs_leaf() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    assert!(track(&git, "feat-a", "feat-b").unwrap_err().to_string().contains("cycle"));
    assert!(track(&git, "feat-a", "feat-a").is_err());
    assert!(untrack(&git, "feat-a").unwrap_err().to_string().contains("feat-b"));
    untrack(&git, "feat-b").unwrap();
    untrack(&git, "feat-a").unwrap();
    assert!(Store::load(&git).unwrap().branches.is_empty());
}

#[test]
fn untracking_a_stack_takes_the_named_branches_above_in_one_write_or_none() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "-b", "feat-c", "feat-b"]);
    track(&git, "feat-c", "feat-b").unwrap();
    let above = |names: &[&str]| names.iter().map(|b| b.to_string()).collect::<Vec<_>>();

    let err = untrack_with(&git, "feat-a", &above(&["feat-b"])).unwrap_err().to_string();
    assert!(err.contains("feat-c still stacked on feat-b"), "{err}");
    assert_eq!(Store::load(&git).unwrap().branches.len(), 3, "the refusal wrote nothing");

    let writes = Store::history(&git, 20).unwrap().len();
    untrack_with(&git, "feat-a", &above(&["feat-b", "feat-c"])).unwrap();
    let store = Store::load(&git).unwrap();
    assert!(store.branches.is_empty());
    assert_eq!(Store::history(&git, 20).unwrap().len(), writes + 1);
    for b in ["feat-a", "feat-b", "feat-c"] {
        assert!(store.is_dismissed(b, &sh(&work, &["rev-parse", b])), "{b} would come back as an offer");
    }
}

#[test]
fn a_commit_in_a_worktree_on_a_slashed_branch_moves_the_stamp() {
    let (tmp, work, git) = repo();
    let stamp = || repo_stamp(git.git_dir(), git.git_common_dir());
    sh(&work, &["branch", "fix/thing", "main"]);
    let beside = tmp.path().join("beside");
    sh(&work, &["worktree", "add", "-q", beside.to_str().unwrap(), "fix/thing"]);
    let before = stamp();
    std::thread::sleep(std::time::Duration::from_millis(20));
    commit(&beside, "b.txt", "two\n", "b: add");
    assert_ne!(before, stamp(), "a commit made beside the clone is work like any other");
    assert_eq!(stamp(), stamp());
}

#[test]
fn repo_stamp_moves_on_commit_checkout_and_store_writes() {
    let (_t, work, git) = repo();
    let stamp = || repo_stamp(git.git_dir(), git.git_common_dir());
    let s0 = stamp();
    std::thread::sleep(std::time::Duration::from_millis(20));
    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    let s1 = stamp();
    assert_ne!(s0, s1);
    std::thread::sleep(std::time::Duration::from_millis(20));
    commit(&work, "a.txt", "one\ntwo\n", "a: add two");
    let s2 = stamp();
    assert_ne!(s1, s2);
    std::thread::sleep(std::time::Duration::from_millis(20));
    track(&git, "feat-a", "main").unwrap();
    let s3 = stamp();
    assert_ne!(s2, s3);
    assert_eq!(s3, stamp());
}

#[test]
fn track_refuses_a_parent_that_would_swallow_another_pull_requests_commits() {
    let (_t, work, git) = repo();
    two_level(&work, &git);

    // feat-b was cut from feat-a; on main its pull request would carry feat-a's commit as its own.
    let err = track(&git, "feat-b", "main").unwrap_err().to_string();
    assert!(err.contains("feat-b holds feat-a's commits"), "{err}");
    assert!(err.contains("stack it on feat-a"), "{err}");
    let store = Store::load(&git).unwrap();
    assert_eq!(store.get("feat-b").unwrap().parent, "feat-a", "the refusal wrote nothing");

    // A branch cut from the top with no commit of its own shares feat-b's tip: stacking it on
    // feat-b is right, and on main it is feat-b's (the nearest) commits it would swallow.
    sh(&work, &["checkout", "-q", "-b", "feat-c", "feat-b"]);
    track(&git, "feat-c", "feat-b").unwrap();
    let err = track(&git, "feat-c", "main").unwrap_err().to_string();
    assert!(err.contains("feat-c holds feat-b's commits"), "{err}");
    // And feat-b stacking on feat-a is not asked about feat-c, which sits above it.
    let store = Store::load(&git).unwrap();
    assert_eq!(swallowed(&git, &store, "feat-b", "feat-a").unwrap(), None);

    // Once feat-a has landed, main holds its commits and the same move is fine.
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "-q", "--ff-only", "feat-a"]);
    untrack(&git, "feat-c").unwrap();
    assert_eq!(track(&git, "feat-b", "main").unwrap().parent, "main");
}
