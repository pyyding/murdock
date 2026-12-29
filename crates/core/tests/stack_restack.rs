//! Restack: moving a branch onto its parent's new tip, and the conflict it can stop on.

use murdock_core::flow::Next;
use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::Git;
use murdock_core::git::scan;
use murdock_core::stack::{BranchState, update};
use murdock_core::stack::{Restacked, Store, plan, restack, stack_of, stale_below, submit_all, track};

mod support;
use support::*;

#[test]
fn restack_follows_a_moved_parent_down_the_stack() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "c.txt", "sea\n", "main: add sea");
    sh(&work, &["checkout", "-q", "feat-b"]);

    let store = Store::load(&git).unwrap();
    let entries = stack_of(&git, &store, "feat-b").unwrap();
    assert!(entries[0].needs_restack);
    assert!(!entries[1].needs_restack);

    assert_eq!(restack(&git, "feat-a").unwrap(), Restacked::Done(vec!["feat-a".into(), "feat-b".into()]));
    assert_eq!(git.current_branch().unwrap(), "feat-b");
    assert!(git.is_ancestor("main", "feat-a"));
    assert!(git.is_ancestor("feat-a", "feat-b"));
    assert_eq!(sh(&work, &["rev-list", "--count", "main..feat-b"]), "2");
    let store = Store::load(&git).unwrap();
    assert_eq!(store.get("feat-a").unwrap().base, sh(&work, &["rev-parse", "main"]));
    assert_eq!(store.get("feat-b").unwrap().base, sh(&work, &["rev-parse", "feat-a"]));
    assert_eq!(restack(&git, "feat-a").unwrap(), Restacked::Done(vec![]));
}

/// A restack goes up from its branch. One needed further down is named, whoever asks: the command
/// line after it, and the plan the app and the phone show.
#[test]
fn a_restack_of_the_top_names_the_branch_below_that_needs_one() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    assert_eq!(stale_below(&git, "feat-b").unwrap(), None);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "c.txt", "sea\n", "main: add sea");

    assert_eq!(restack(&git, "feat-b").unwrap(), Restacked::Done(vec![]));
    assert_eq!(stale_below(&git, "feat-b").unwrap().as_deref(), Some("feat-a"));
    assert_eq!(stale_below(&git, "feat-a").unwrap(), None, "its own is not below it");
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let planned = plan::restack(&git, &forge, "feat-b").unwrap();
    assert!(planned.notes.iter().any(|n| n.starts_with("feat-a, under feat-b")), "{:?}", planned.notes);

    restack(&git, "feat-a").unwrap();
    assert_eq!(stale_below(&git, "feat-b").unwrap(), None);
}

/// The list, the plan and the restack measure a branch on trunk against the same commit: the
/// newer of trunk here and origin's.
#[test]
fn what_is_said_to_need_a_restack_is_what_a_restack_moves() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "c.txt", "sea\n", "main: add sea");
    sh(&work, &["update-ref", "refs/remotes/origin/main", "main"]);
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);

    let said = || stack_of(&git, &Store::load(&git).unwrap(), "feat-a").unwrap()[0].needs_restack;
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    assert!(said());
    assert_eq!(plan::restack(&git, &forge, "feat-a").unwrap().steps.len(), 2);
    assert_eq!(restack(&git, "feat-a").unwrap(), Restacked::Done(vec!["feat-a".into(), "feat-b".into()]));
    assert!(!said(), "the trunk here is still the older one");
    assert!(plan::restack(&git, &forge, "feat-a").unwrap().steps.is_empty());
}

#[test]
fn restack_cuts_off_commits_the_parent_already_has_as_a_squash() {
    let (_t, work, git) = repo();
    // feat-b branched off feat-a but was tracked straight onto main, so its history
    // carries feat-a's two commits; then feat-a is squash-merged.
    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\n", "a: add two");
    commit(&work, "a.txt", "one\ntwo\nthree\n", "a: add three");
    sh(&work, &["checkout", "-q", "-b", "feat-b"]);
    commit(&work, "b.txt", "bee\n", "b: add bee");
    track(&git, "feat-b", "main").unwrap();
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "--squash", "-q", "feat-a"]);
    sh(&work, &["commit", "-q", "-m", "Merged in feat-a (pull request #1)"]);
    sh(&work, &["branch", "-q", "-D", "feat-a"]);
    sh(&work, &["checkout", "-q", "feat-b"]);

    assert_eq!(restack(&git, "feat-b").unwrap(), Restacked::Done(vec!["feat-b".into()]));
    assert_eq!(sh(&work, &["rev-list", "--count", "main..feat-b"]), "1");
    assert_eq!(sh(&work, &["log", "-1", "--format=%s", "feat-b"]), "b: add bee");
    assert_eq!(Store::load(&git).unwrap().get("feat-b").unwrap().base, sh(&work, &["rev-parse", "main"]));
    assert!(
        sh(&work, &["log", "--format=%s", "refs/murdock/data"])
            .contains("skipping 2 commits already in main")
    );
}

/// A conflict changes nothing: no rebase left, no branch moved. Fixed by hand with the brief's
/// own command, the next Restack records it and carries on with what sits on it.
#[test]
fn a_conflict_changes_nothing_and_restack_after_a_fix_by_hand_finishes() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "a.txt", "one\nTWO\n", "main: conflicting two");
    sh(&work, &["checkout", "-q", "feat-b"]);
    let (a, b) = (sh(&work, &["rev-parse", "feat-a"]), sh(&work, &["rev-parse", "feat-b"]));

    let Restacked::Conflict(c) = restack(&git, "feat-a").unwrap() else { panic!("expected a conflict") };
    assert_eq!((c.branch.as_str(), c.parent.as_str()), ("feat-a", "main"));
    assert_eq!(c.clash.files, vec!["a.txt"]);
    assert!(c.brief.contains("It changed nothing"), "{}", c.brief);
    assert!(c.brief.contains("<<<<<<<"), "the clash travels with the brief: {}", c.brief);
    assert!(!git.rebase_in_progress());
    assert_eq!((sh(&work, &["rev-parse", "feat-a"]), sh(&work, &["rev-parse", "feat-b"])), (a, b.clone()));
    assert_eq!(git.current_branch().unwrap(), "feat-b");

    begin(&work, &["rebase", "--onto", &c.onto, &c.base, "feat-a"]);
    std::fs::write(work.join("a.txt"), "one\ntwo\n").unwrap();
    sh(&work, &["add", "a.txt"]);
    sh(&work, &["rebase", "--continue"]);
    sh(&work, &["checkout", "-q", "feat-b"]);

    assert_eq!(restack(&git, "feat-a").unwrap(), Restacked::Done(vec!["feat-a".into(), "feat-b".into()]));
    let store = Store::load(&git).unwrap();
    assert_eq!(store.get("feat-a").unwrap().base, sh(&work, &["rev-parse", "main"]));
    assert_eq!(sh(&work, &["rev-list", "--count", "main..feat-b"]), "2");
    assert!(git.is_clean().unwrap());
}

/// Where the conflict is higher up, what is under it has not moved either: the same Restack again moves that under
/// the branch fixed by hand, and the words say so.
#[test]
fn a_conflict_higher_up_is_fixed_by_hand_and_restacked_again() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    amends(&work, "feat-b", "b, better");
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "b.txt", "sea\n", "main: another b");
    let Restacked::Conflict(c) = restack(&git, "feat-a").unwrap() else { panic!("expected a conflict") };
    assert_eq!((c.branch.as_str(), c.parent.as_str(), c.parent_moves), ("feat-b", "feat-a", true));
    let brief = c.brief.clone();
    assert!(brief.contains("press Restack on `feat-a` again"), "{brief}");
    let (onto, base) = (c.onto.clone(), c.base.clone());
    let said = Restacked::Conflict(c).split("Restack").1.unwrap().reason;
    assert!(said.ends_with("Fix it by hand, then Restack again"), "{said}");

    begin(&work, &["rebase", "--onto", &onto, &base, "feat-b"]);
    std::fs::write(work.join("b.txt"), "bee\n").unwrap();
    sh(&work, &["add", "b.txt"]);
    sh(&work, &["-c", "core.editor=true", "rebase", "--continue"]);
    sh(&work, &["checkout", "-q", "main"]);
    let fixed = sh(&work, &["rev-parse", "feat-b"]);
    assert_eq!(restack(&git, "feat-a").unwrap(), Restacked::Done(vec!["feat-a".into(), "feat-b".into()]));
    assert_eq!(sh(&work, &["rev-parse", "feat-b"]), fixed, "what was fixed is kept");
    assert!(git.is_ancestor("feat-a", "feat-b"));
}

/// The words of a stop send a person to what the page of that branch then has: it sits on its parent, whatever the
/// store still says, so what it waits for is its push and not a new place.
#[test]
fn a_branch_put_on_its_parent_by_hand_waits_for_its_push() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    // feat-a is written anew, so the old base of feat-b is in neither.
    amends(&work, "feat-a", "a: add two, better");
    sh(
        &work,
        &[
            "rebase",
            "-q",
            "--onto",
            "feat-a",
            &Store::load(&git).unwrap().get("feat-b").unwrap().base,
            "feat-b",
        ],
    );
    let now = states(&git, &forge);
    let of = |b: &str| now.iter().find(|s| s.0 == b).unwrap().2.clone();
    assert_eq!(of("feat-b"), BranchState::Unpushed { ahead: 2 });
}

#[test]
fn update_stops_on_a_conflict_with_the_brief_and_pushes_nothing() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "a.txt", "one\nTWO\n", "main: conflicting two");
    sh(&work, &["checkout", "-q", "feat-b"]);

    let log = update(&git, &forge, "feat-a").unwrap();
    let stopped = log.stopped.as_ref().expect("the conflict stops the report");
    assert_eq!(stopped.at.as_deref(), Some("feat-a"));
    assert!(stopped.reason.contains("Nothing changed."), "{stopped:?}");
    let Next::Resolve { brief, by_hand } = &stopped.next else { panic!("{stopped:?}") };
    let told = [&by_hand.begin, &by_hand.go_on, &by_hand.clash, &by_hand.files[0]];
    assert!(told.iter().all(|t| brief.contains(*t)), "one source for both: {by_hand:?}");
    assert!(brief.contains("Do not push"), "{brief}");
    assert!(stopped.reason.contains("Conflict in a.txt, from “a: add two”"), "{stopped:?}");
    assert!(log.done.is_empty(), "{log:?}");
    assert!(!git.rebase_in_progress());
    let infos = infos(&git, &forge);
    assert_ne!(infos.iter().find(|i| i.branch == "feat-a").unwrap().state, BranchState::Conflict);
}

/// A branch a linked worktree holds cannot be checked out in the clone, so it is rebased in
/// its worktree — and what is stacked on it follows, in the clone, as before.
#[test]
fn a_branch_held_by_a_worktree_is_rebased_there() {
    let (t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "c.txt", "sea\n", "main: add sea");
    let held = t.path().join("held");
    sh(&work, &["worktree", "add", "-q", held.to_str().unwrap(), "feat-a"]);

    assert_eq!(restack(&git, "feat-a").unwrap(), Restacked::Done(vec!["feat-a".into(), "feat-b".into()]));
    assert!(git.is_ancestor("main", "feat-a"));
    assert!(git.is_ancestor("feat-a", "feat-b"));
    assert_eq!(sh(&held, &["rev-parse", "--abbrev-ref", "HEAD"]), "feat-a", "the worktree keeps its branch");
    assert!(held.join("c.txt").exists(), "and its files are the rebased ones");
    assert_eq!(git.current_branch().unwrap(), "main");
}

/// A conflict on a branch another worktree holds is the same answer: nothing moved there or
/// here, and the brief says to fix it in that worktree.
#[test]
fn a_conflict_in_a_worktree_names_it_and_changes_nothing() {
    let (t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "a.txt", "one\nTWO\n", "main: conflicting two");
    let held = t.path().join("held");
    sh(&work, &["worktree", "add", "-q", held.to_str().unwrap(), "feat-a"]);
    let before = sh(&work, &["rev-parse", "feat-a"]);

    let Restacked::Conflict(c) = restack(&git, "feat-a").unwrap() else { panic!("expected a conflict") };
    assert_eq!(c.by_hand.path.canonicalize().unwrap(), held.canonicalize().unwrap());
    assert!(c.brief.contains(&c.by_hand.path.display().to_string()));
    assert!(!Git::open(&held).unwrap().rebase_in_progress(), "the worktree is as it was");
    assert_eq!(sh(&work, &["rev-parse", "feat-a"]), before);
}

/// Uncommitted work in a worktree whose branch moves comes along when the move changes none of
/// its files.
#[test]
fn a_worktree_with_uncommitted_work_follows_its_branch_with_it() {
    let (t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "c.txt", "sea\n", "main: add sea");
    let held = t.path().join("held");
    sh(&work, &["worktree", "add", "-q", held.to_str().unwrap(), "feat-a"]);
    std::fs::write(held.join("a.txt"), "one\ntwo\nwip\n").unwrap();

    assert_eq!(restack(&git, "feat-a").unwrap(), Restacked::Done(vec!["feat-a".into(), "feat-b".into()]));
    assert_eq!(std::fs::read_to_string(held.join("a.txt")).unwrap(), "one\ntwo\nwip\n");
    assert_eq!(std::fs::read_to_string(held.join("c.txt")).unwrap(), "sea\n", "the files followed");
    assert_eq!(sh(&held, &["status", "--porcelain"]), "M a.txt");
}

/// Uncommitted work on a file the move changes: that branch and what stacks on it stay where they
/// are, and the work with them.
#[test]
fn a_worktree_with_uncommitted_work_on_a_moving_file_keeps_its_branch() {
    let (t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "c.txt", "sea\n", "main: add sea");
    let held = t.path().join("held");
    sh(&work, &["worktree", "add", "-q", held.to_str().unwrap(), "feat-a"]);
    std::fs::write(held.join("c.txt"), "mine\n").unwrap();
    let (a, b) = (sh(&work, &["rev-parse", "feat-a"]), sh(&work, &["rev-parse", "feat-b"]));

    let Restacked::Left { done, left } = restack(&git, "feat-a").unwrap() else {
        panic!("expected it to leave feat-a")
    };
    assert!(done.is_empty(), "{done:?}");
    let [murdock_core::stack::Leaving { branch, why, with }] = &left[..] else { panic!("{left:?}") };
    let (branch, with) = (branch.clone(), with.clone());
    assert_eq!((branch.as_str(), with), ("feat-a", vec!["feat-b".to_string()]));
    let murdock_core::stack::Stays::Held { why, .. } = why else { panic!("{why:?}") };
    let why = why.to_string();
    assert!(why.contains("c.txt is not in git"), "{why}");
    assert_eq!(std::fs::read_to_string(held.join("c.txt")).unwrap(), "mine\n");
    assert_eq!((sh(&work, &["rev-parse", "feat-a"]), sh(&work, &["rev-parse", "feat-b"])), (a, b));
}

const REBASE: &str = "a rebase is in progress; finish it (`git rebase --continue` or `--abort`) first";

/// Main and `feat-a` clash, and nothing is unfinished yet.
fn clashing() -> (tempfile::TempDir, std::path::PathBuf, murdock_core::git::journal::Recording, FakeForge) {
    let (t, work, git) = repo();
    two_level(&work, &git);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "a.txt", "one\nTWO\n", "main: conflicting two");
    (t, work, git, FakeForge::new(ProviderKind::Bitbucket))
}

/// Everything that asks says it in one sentence, and nobody is told to check out something else: that would
/// throw the rebase away.
#[test]
fn beside_an_unfinished_rebase_everything_says_so_in_one_sentence() {
    let (_t, work, git, forge) = clashing();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let state = |b: &str| row(&git, &forge, b).unwrap();
    let before = state("feat-a").state;
    begin(&work, &["rebase", "main", "feat-a"]);

    assert_eq!(git.current_branch().unwrap_err().to_string(), REBASE);
    let status = murdock_core::stack::branch_status(&git, &forge).unwrap();
    assert_eq!(status.branch, "feat-a");
    assert_eq!(status.unfinished.unwrap().says(), REBASE);
    let a = state("feat-a");
    assert_eq!((a.state.clone(), a.current), (BranchState::Conflict, true));
    assert_eq!(a.says(), "rebase in progress");

    let was = sh(&work, &["for-each-ref"]);
    assert_eq!(restack(&git, "feat-a").unwrap_err().to_string(), REBASE);
    assert_eq!(update(&git, &forge, "feat-a").unwrap_err().to_string(), REBASE);
    assert_eq!(murdock_core::stack::sync(&git, &forge).unwrap_err().to_string(), REBASE);
    for how in [murdock_core::config::SyncHow::Rebase, murdock_core::config::SyncHow::Merge] {
        let plan = plan::sync_pr(&git, &forge, "feat-a", how).unwrap();
        assert_eq!(plan.blocked.as_deref(), Some(REBASE));
    }
    assert_eq!(plan::restack(&git, &forge, "feat-b").unwrap().blocked.as_deref(), Some(REBASE));
    assert!(murdock_core::stack::tidy(&git, &forge).unwrap().is_nothing(), "nobody asked for it");
    assert_eq!(was, sh(&work, &["for-each-ref"]));

    sh(&work, &["rebase", "--abort"]);
    assert_eq!(murdock_core::stack::branch_status(&git, &forge).unwrap().unfinished, None);
    assert_eq!(state("feat-a").state, before);
}

/// A rebase here is in the way of what moves here, and of nothing in another checkout.
#[test]
fn a_branch_in_a_checkout_of_its_own_can_be_restacked_beside_a_rebase_here() {
    let (t, work, git, forge) = clashing();
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    begin(&work, &["rebase", "main", "feat-a"]);
    let here = |b: &str| row(&git, &forge, b).unwrap().facts.rebase_here;
    assert!(here("feat-b"));
    let at = |dir: &std::path::Path| (scan::head_of(dir), scan::branch_at(dir));
    assert_eq!(at(&work), (None, Some("feat-a".into())), "a link to the folder still finds it");
    let held = t.path().join("held");
    sh(&work, &["worktree", "add", "-q", held.to_str().unwrap(), "feat-b"]);
    assert!(here("feat-a") && !here("feat-b"));
}

/// What would leave the branch checked out here waits for a merge and a cherry-pick as well.
#[test]
fn nothing_leaves_a_branch_with_a_merge_or_a_cherry_pick_unfinished() {
    for (args, says) in [
        (["merge", "main"], "a merge is in progress; finish it (`git merge --continue` or `--abort`) first"),
        (
            ["cherry-pick", "main"],
            "a cherry-pick is in progress; finish it (`git cherry-pick --continue` or `--abort`) first",
        ),
    ] {
        let (_t, work, git, forge) = clashing();
        sh(&work, &["checkout", "-q", "feat-a"]);
        begin(&work, &args);
        let status = murdock_core::stack::branch_status(&git, &forge).unwrap();
        assert_eq!(status.unfinished.unwrap().says(), says);
        for refused in [
            murdock_core::stack::hop(&git, "main"),
            murdock_core::stack::pull_remote(&git, "feat-a"),
            murdock_core::stack::delete_branch(&git, &forge, "feat-a"),
        ] {
            assert_eq!(refused.unwrap_err().to_string(), says);
        }
    }
}

/// Git writes the branch when the rebase there is finished, and refuses where somebody moved it meanwhile.
#[test]
fn a_restack_leaves_a_branch_that_a_rebase_in_another_checkout_holds() {
    let (t, work, git, forge) = clashing();
    let held = t.path().join("held");
    sh(&work, &["worktree", "add", "-q", held.to_str().unwrap(), "feat-a"]);
    begin(&held, &["rebase", "main", "feat-a"]);
    std::fs::write(held.join("a.txt"), "one\ntwo\n").unwrap();
    let all = infos(&git, &forge);
    assert_eq!(all.iter().find(|i| i.branch == "feat-a").unwrap().state, BranchState::Conflict);
    // One that applies, so that only the rebase there is in its way.
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "a.txt", "one\n", "main: as it was");

    let was = git.rev_parse("feat-a").unwrap();
    let Restacked::Left { left, .. } = restack(&git, "feat-a").unwrap() else { panic!("it moved") };
    assert_eq!(left[0].branch, "feat-a");
    let why = murdock_core::stack::left_reason(&left, "Restack");
    assert!(why.contains("a rebase is in progress there"), "{why}");
    assert_eq!(git.rev_parse("feat-a").unwrap(), was);
    sh(&held, &["add", "a.txt"]);
    sh(&held, &["-c", "core.editor=true", "rebase", "--continue"]);
}
