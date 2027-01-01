//! `stack::pull_remote`, `stack::plan::pull` and what the row says beside them, case by case. The law is in
//! `oracle_stack_pull`.

mod support;

use std::path::{Path, PathBuf};

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::journal::Recording;
use murdock_core::progress::{Progress, State};
use murdock_core::stack::{
    BranchState, Store, Take, Unpicked, plan, pull_as, pull_remote, tidy, track, untrack,
};
use support::*;

/// feat-b, pushed with a pull request of mine, and a teammate's clone of it.
fn pushed() -> (tempfile::TempDir, PathBuf, murdock_core::git::journal::Recording, FakeForge, PathBuf) {
    let (t, work, git, forge) = support::pushed(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "feat-b"]);
    let mate = t.path().join("mate");
    sh(t.path(), &["clone", "-q", "-b", "feat-b", "origin.git", "mate"]);
    sh(&work, &["config", "user.email", "t@example.com"]);
    (t, work, git, forge, mate)
}

fn mate_adds(mate: &Path, file: &str, content: &str, subject: &str) {
    stage(mate, file, content);
    let mate_is = ["-c", "user.name=Mate", "-c", "user.email=mate@example.com"];
    sh(mate, &[&mate_is[..], &["commit", "-q", "-m", subject]].concat());
    sh(mate, &["push", "-q", "origin", "feat-b"]);
}

const OWN: &str = "Nothing to pull into feat-b: what origin has more is from before you rewrote feat-b here";

/// #9 was pushed, then reworded, then pulled: the reworded commit was gone.
#[test]
fn a_reworded_commit_is_not_pulled_away() {
    let (_t, work, git, forge, _) = pushed();
    sh(&work, &["commit", "-q", "--amend", "-m", "b: better words"]);
    let tip = git.rev_parse("feat-b").unwrap();
    let info = row(&git, &forge, "feat-b").unwrap();
    assert_eq!((info.state, info.facts.rewrites), (BranchState::Unpushed { ahead: 1 }, true));
    assert_eq!(plan::pull(&git, &forge, "feat-b").unwrap().blocked.as_deref(), Some(OWN));
    assert_eq!(pull_remote(&git, "feat-b").unwrap(), OWN);
    assert_eq!(git.rev_parse("feat-b").unwrap(), tip);
}

/// The same after a restack whose conflict was fixed by hand: another change, on another base.
#[test]
fn what_a_conflict_fixed_by_hand_left_on_origin_is_not_pulled() {
    let (_t, work, git, _, _) = pushed();
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "b.txt", "a's bee\n", "a: bee too");
    sh(&work, &["checkout", "-q", "feat-b"]);
    begin(&work, &["rebase", "feat-a"]);
    stage(&work, "b.txt", "a's bee\nbee\n");
    sh(&work, &["-c", "core.editor=true", "rebase", "--continue"]);
    let tip = git.rev_parse("feat-b").unwrap();
    assert_eq!(pull_remote(&git, "feat-b").unwrap(), OWN);
    assert_eq!(git.rev_parse("feat-b").unwrap(), tip);
}

/// Theirs goes on top of what was rewritten here, which stays as it is to the commit.
#[test]
fn a_teammates_commit_over_one_reworded_here_is_brought_in_alone() {
    let (_t, work, git, forge, mate) = pushed();
    mate_adds(&mate, "theirs.txt", "theirs\n", "mate: theirs");
    sh(&work, &["commit", "-q", "--amend", "-m", "b: better words"]);
    commit(&work, "more.txt", "more\n", "b: more");
    let mine = git.rev_parse("feat-b").unwrap();
    sh(&work, &["fetch", "-q"]);
    let info = row(&git, &forge, "feat-b").unwrap();
    assert_eq!(info.state, BranchState::RemoteChanged);
    let named: Vec<_> = info.origin_only.iter().map(|c| c.message.subject.as_str()).collect();
    assert_eq!(named, ["mate: theirs"], "my own old commit is no news");
    let refused = push_branch(&git, "feat-b").unwrap_err().to_string();
    assert!(refused.contains("1 commit feat-b here does not: mate: theirs"), "{refused}");

    let shown = plan::pull(&git, &forge, "feat-b").unwrap();
    assert_eq!(
        shown.steps[1..],
        ["Get Mate’s commit into feat-b", "Keep my 2 commits under theirs, as feat-b was rewritten here"]
    );
    let told = pull_remote(&git, "feat-b").unwrap();
    assert_eq!(told, "Pulled feat-b: got Mate’s commit. Push when ready");
    assert_eq!(git.subjects("feat-a", "feat-b").unwrap(), ["mate: theirs", "b: more", "b: better words"]);
    assert_eq!(git.rev_parse("feat-b~1").unwrap(), mine);
    assert_eq!(sh(&work, &["log", "-1", "--format=%ae"]), "mate@example.com");
    let info = row(&git, &forge, "feat-b").unwrap();
    assert_eq!((info.state, info.facts.rewrites), (BranchState::Unpushed { ahead: 3 }, true));
    push_branch(&git, "feat-b").unwrap();
    assert_eq!(git.rev_parse("origin/feat-b").unwrap(), git.rev_parse("feat-b").unwrap());
}

/// Changed on both sides at the same line: nothing moves, and what it says to run is right.
#[test]
fn a_pull_that_conflicts_changes_nothing_and_says_what_brings_theirs_in() {
    for rewritten in [false, true] {
        let (_t, work, git, forge, mate) = pushed();
        mate_adds(&mate, "b.txt", "bee\nby mate\n", "mate: more bee");
        if rewritten {
            stage(&work, "b.txt", "bee\nby me\n");
            sh(&work, &["commit", "-q", "--amend", "-m", "b: my bee"]);
        } else {
            commit(&work, "b.txt", "bee\nby me\n", "b: my bee");
        }
        sh(&work, &["checkout", "-q", "main"]);
        let was = heads(&work);
        let why = pull_remote(&git, "feat-b").unwrap_err().to_string();
        assert_eq!((heads(&work), git.current_branch().unwrap().as_str()), (was, "main"));
        assert!(!git.rebase_in_progress());
        assert!(why.starts_with("nothing was pulled into feat-b: "), "{why}");
        let by_hand = if rewritten { "git cherry-pick " } else { "git rebase --onto origin/feat-b " };
        assert!(why.contains(by_hand), "{why}");
        assert!(rewritten != why.contains("git rebase"), "{why}");
        let both = plan::pull_as(&git, &forge, "feat-b", Some(Take::Both)).unwrap();
        assert_eq!(both.blocked, Some(why));
        // It opens with what goes, and names what leaves.
        let opens = plan::pull(&git, &forge, "feat-b").unwrap();
        assert_eq!((opens.blocked, opens.keeps.unwrap().take), (None, Some(Take::Theirs)));
        assert!(
            opens.notes.iter().any(|n| n.contains("“b: my bee”") && n.contains("Undo")),
            "{:?}",
            opens.notes
        );
    }
}

/// Theirs has the change of mine under other words: one of the two messages would go.
#[test]
fn a_commit_whose_change_a_teammate_pushed_too_keeps_its_words() {
    let (_t, work, git, _, mate) = pushed();
    mate_adds(&mate, "same.txt", "same\n", "mate: the same");
    commit(&work, "same.txt", "same\n", "b: the same");
    let was = heads(&work);
    let why = pull_remote(&git, "feat-b").unwrap_err().to_string();
    assert!(why.contains("“b: the same”"), "{why}");
    assert_eq!(heads(&work), was);
    // Taken back there, mine is not there twice, and goes on top.
    sh(&mate, &["-c", "user.email=mate@example.com", "revert", "--no-edit", "HEAD"]);
    sh(&mate, &["push", "-q", "origin", "feat-b"]);
    pull_remote(&git, "feat-b").unwrap();
    assert_eq!(git.subjects("feat-a", "feat-b").unwrap()[0], "b: the same");
    assert!(work.join("same.txt").exists());
}

/// Put on a newer trunk here and amended there with the same words: neither trunk's commits come along as mine, nor
/// is mine said to be lost.
#[test]
fn a_pull_takes_nothing_of_trunk_for_mine() {
    let (t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "one.txt", "one\n", "me: one");
    murdock_core::stack::track(&git, "feat", "main").unwrap();
    push_branch(&git, "feat").unwrap();
    let mate = t.path().join("mate");
    sh(t.path(), &["clone", "-q", "-b", "feat", "origin.git", "mate"]);
    stage(&mate, "typo.txt", "fixed\n");
    sh(&mate, &["-c", "user.email=mate@example.com", "commit", "-q", "--amend", "--no-edit"]);
    sh(&mate, &["push", "-q", "-f", "origin", "feat"]);

    sh(&work, &["checkout", "-q", "-b", "side", "main"]);
    commit(&work, "side.txt", "side\n", "side: one");
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "-q", "--no-ff", "-m", "takes side in", "side"]);
    restack(&git, "feat").unwrap();
    assert_eq!(git.subjects("main", "feat").unwrap(), ["me: one"]);
    pull_remote(&git, "feat").unwrap();
    assert_eq!(git.rev_parse("feat").unwrap(), git.rev_parse("origin/feat").unwrap());
}

/// It cannot be told apart from somebody else's, so it is not taken for an old one of mine.
#[test]
fn a_reworded_commit_stays_where_nothing_says_whose_origins_is() {
    let (_t, work, git, _, _) = pushed();
    sh(&work, &["commit", "-q", "--amend", "-m", "b: better words"]);
    sh(&work, &["reflog", "expire", "--expire=now", "--all"]);
    let mut store = Store::load(&git).unwrap();
    let t = store.branches.get_mut("feat-b").unwrap();
    (t.upstream, t.pushed) = (None, Vec::new());
    store.save(&git, "as adoption leaves it").unwrap();
    let was = heads(&work);
    let why = pull_remote(&git, "feat-b").unwrap_err().to_string();
    assert!(why.contains("“b: better words”"), "{why}");
    assert_eq!(heads(&work), was);
}

/// A merge cannot be put on another commit as it is.
#[test]
fn a_pull_moves_no_merge() {
    for theirs in [false, true] {
        let (_t, work, git, _, mate) = pushed();
        let merges = if theirs { &mate } else { &work };
        sh(merges, &["checkout", "-q", "-b", "side", "HEAD~1"]);
        commit(merges, "side.txt", "side\n", "side: one");
        sh(merges, &["checkout", "-q", "feat-b"]);
        sh(merges, &["merge", "-q", "--no-ff", "-m", "takes side in", "side"]);
        match theirs {
            true => {
                sh(&mate, &["push", "-q", "origin", "feat-b"]);
                sh(&work, &["commit", "-q", "--amend", "-m", "b: better words"]);
            }
            false => mate_adds(&mate, "theirs.txt", "theirs\n", "mate: theirs"),
        }
        let was = heads(&work);
        let why = pull_remote(&git, "feat-b").unwrap_err().to_string();
        assert!(why.contains("“takes side in” is a merge"), "{why}");
        assert_eq!(heads(&work), was);
    }
}

/// In no stack nothing keeps what was pulled, so the next push would ask for the same pull again.
#[test]
fn a_branch_in_no_stack_that_was_rewritten_is_tracked_before_it_is_pulled() {
    let (_t, work, git, _, mate) = pushed();
    mate_adds(&mate, "theirs.txt", "theirs\n", "mate: theirs");
    sh(&work, &["commit", "-q", "--amend", "-m", "b: better words"]);
    untrack(&git, "feat-b").unwrap();
    let was = heads(&work);
    let why = pull_remote(&git, "feat-b").unwrap_err().to_string();
    assert!(why.contains("Track it first"), "{why}");
    assert_eq!(heads(&work), was);
}

/// It is pulled in the checkout that has it, whichever asks.
#[test]
fn a_branch_checked_out_elsewhere_is_pulled_with_its_files() {
    let (t, work, git, _, mate) = pushed();
    mate_adds(&mate, "theirs.txt", "theirs\n", "mate: theirs");
    sh(&work, &["checkout", "-q", "main"]);
    let held = t.path().join("held");
    sh(&work, &["worktree", "add", "-q", held.to_str().unwrap(), "feat-b"]);
    pull_remote(&git, "feat-b").unwrap();
    assert_eq!(sh(&held, &["status", "--porcelain"]), "");
    assert!(held.join("theirs.txt").exists());
}

/// Only theirs, though mine would go on top: undo brings mine back. A commit made since it was asked was not named,
/// so nothing moves.
#[test]
fn only_theirs_takes_what_was_named_and_undo_brings_it_back() {
    use murdock_core::git::journal::{self, By};
    let (_t, work, git, forge, mate) = pushed();
    mate_adds(&mate, "theirs.txt", "theirs\n", "mate: theirs");
    commit(&work, "mine.txt", "mine\n", "b: mine");
    sh(&work, &["fetch", "-q"]);
    let only = || plan::pull_as(&git, &forge, "feat-b", Some(Take::Theirs)).unwrap();
    let asked = only();
    commit(&work, "later.txt", "later\n", "b: later");
    let mine = git.rev_parse("feat-b").unwrap();
    let late = pull_as(&git, "feat-b", Some(Take::Theirs), asked.shown().unwrap()).unwrap_err();
    assert!(late.is::<plan::Moved>(), "{late:#}");
    assert_eq!(git.rev_parse("feat-b").unwrap(), mine);

    let asked = only();
    let named = |c: &str| asked.notes.iter().any(|n| n.contains(c));
    assert!(named("“b: mine”") && named("“b: later”"), "{:?}", asked.notes);
    let pull = |git: &_| pull_as(git, "feat-b", Some(Take::Theirs), asked.shown().unwrap());
    let (told, record) = journal::recorded(&git, By::Command, "pull", pull).unwrap();
    assert!(!told.unwrap().contains("Push when ready"));
    assert_eq!(git.rev_parse("feat-b").unwrap(), git.rev_parse("origin/feat-b").unwrap());
    journal::undo(&git, &record.entry.unwrap()).unwrap();
    assert_eq!(git.rev_parse("feat-b").unwrap(), mine);
}

fn mate_replaces(mate: &Path, args: &[&str], file: &str, subject: &str) {
    sh(mate, args);
    stage(mate, file, "theirs\n");
    let mate_is = ["-c", "user.name=Mate", "-c", "user.email=mate@example.com"];
    sh(mate, &[&mate_is[..], &["commit", "-q", "-m", subject]].concat());
    sh(mate, &["push", "-q", "-f", "origin", "feat-b"]);
}

/// Dropping one of mine here is a rewrite too: theirs goes on top of it, or the plan names what comes back.
#[test]
fn what_was_dropped_here_does_not_come_back_unnamed() {
    let (_t, work, git, forge, mate) = pushed();
    let one = git.rev_parse("feat-b").unwrap();
    commit(&work, "two.txt", "two\n", "b: two");
    push_branch(&git, "feat-b").unwrap();
    sh(&mate, &["pull", "-q", "--ff-only"]);
    sh(&work, &["rebase", "-q", "--onto", &format!("{one}^"), &one]);
    mate_adds(&mate, "theirs.txt", "theirs\n", "mate: theirs");
    sh(&work, &["fetch", "-q"]);
    let only = plan::pull_as(&git, &forge, "feat-b", Some(Take::Theirs)).unwrap();
    assert!(only.notes.iter().any(|n| n.contains("“b: add bee”") && n.contains("back")), "{:?}", only.notes);
    let told = pull_remote(&git, "feat-b").unwrap();
    assert_eq!(git.subjects("feat-a", "feat-b").unwrap(), ["mate: theirs", "b: two"], "{told}");
}

/// Mine changes nothing once theirs is without what it took back, and would go with its words.
#[test]
fn a_revert_of_what_they_took_off_is_not_lost_unsaid() {
    let (_t, work, git, _, mate) = pushed();
    commit(&work, "two.txt", "two\n", "b: two");
    push_branch(&git, "feat-b").unwrap();
    // The first is rewritten here, and what was sent on it is still on it.
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    sh(&work, &["commit", "-q", "--amend", "-m", "b: better words"]);
    sh(&work, &["cherry-pick", "origin/feat-b"]);
    sh(&work, &["revert", "--no-edit", "HEAD"]);
    mate_adds_over(&mate);
    sh(&work, &["fetch", "-q"]);
    let mine = git.rev_parse("feat-b").unwrap();
    match pull_remote(&git, "feat-b") {
        Err(why) => {
            assert!(why.to_string().contains("Revert"), "{why:#}");
            assert_eq!(git.rev_parse("feat-b").unwrap(), mine);
        }
        Ok(told) => {
            let has = git.subjects("feat-a", "feat-b").unwrap();
            assert!(has.iter().any(|s| s.starts_with("Revert")), "{told}: {has:?}");
        }
    }
}

/// They start from the first commit, without the second.
fn mate_adds_over(mate: &Path) {
    mate_replaces(mate, &["status", "-s"], "theirs.txt", "mate: theirs");
}

/// One of mine that was never sent sits under one that they took off: what sits on the branch brings neither back.
#[test]
fn a_branch_on_top_brings_nothing_back_that_sat_over_mine() {
    let (_t, work, git, forge, mate) = pushed();
    commit(&work, "two.txt", "two\n", "b: two");
    push_branch(&git, "feat-b").unwrap();
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    sh(&work, &["commit", "-q", "--amend", "-m", "b: better words"]);
    sh(&work, &["cherry-pick", "origin/feat-b"]);
    sh(&work, &["checkout", "-q", "-b", "top"]);
    commit(&work, "top.txt", "top\n", "top: mine");
    track(&git, "top", "feat-b").unwrap();
    sh(&work, &["checkout", "-q", "feat-b"]);
    mate_adds_over(&mate);
    sh(&work, &["fetch", "-q"]);
    let shown = plan::pull_as(&git, &forge, "feat-b", Some(Take::Theirs)).unwrap();
    pull_as(&git, "feat-b", Some(Take::Theirs), shown.shown().unwrap()).unwrap();
    restack(&git, "top").unwrap();
    assert_eq!(git.subjects("feat-b", "top").unwrap(), ["top: mine"]);
}

/// What it says after has what went, and each step of the plan is one that was done.
#[test]
fn a_pull_says_what_went_and_does_each_step_it_planned() {
    let (_t, work, git, forge, mate) = pushed();
    commit(&work, "mine.txt", "mine\n", "b: mine");
    mate_replaces(&mate, &["reset", "-q", "--hard", "HEAD~1"], "theirs.txt", "mate: theirs");
    sh(&work, &["fetch", "-q"]);
    let shown = plan::pull(&git, &forge, "feat-b").unwrap();
    let progress = Progress::planned(shown.steps);
    let told = {
        let _on = progress.attach();
        pull_remote(&git, "feat-b").unwrap()
    };
    assert!(told.contains("got Mate’s commit") && told.contains("took off 1 commit"), "{told}");
    let left: Vec<_> = progress.snapshot().1.into_iter().filter(|s| s.state != State::Done).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Undone, it is news again: no push goes over it as over an old version of mine, and Pull brings it back.
#[test]
fn a_pull_that_was_undone_is_there_to_pull_again() {
    use murdock_core::git::journal::{self, By};
    let (_t, work, git, forge, mate) = pushed();
    mate_adds(&mate, "theirs.txt", "theirs\n", "mate: theirs");
    let (_, record) = journal::recorded(&git, By::Command, "pull", |git| pull_remote(git, "feat-b")).unwrap();
    journal::undo(&git, &record.entry.unwrap()).unwrap();
    commit(&work, "more.txt", "more\n", "b: more");
    assert_eq!(row(&git, &forge, "feat-b").unwrap().state, BranchState::RemoteChanged);
    assert!(push_branch(&git, "feat-b").unwrap_err().to_string().contains("mate: theirs"));
    mate_adds(&mate, "again.txt", "again\n", "mate: again");
    pull_remote(&git, "feat-b").unwrap();
    let has = git.subjects("feat-a", "feat-b").unwrap();
    assert_eq!(has, ["b: more", "mate: again", "mate: theirs", "b: add bee"]);
}

/// My other machine made it, under the same address.
#[test]
fn a_pull_that_was_undone_is_not_replaced_though_it_has_my_name_on_it() {
    use murdock_core::git::journal::{self, By};
    let (_t, work, git, _, other) = pushed();
    commit(&other, "other", "other\n", "other machine");
    sh(&other, &["push", "-q", "origin", "feat-b"]);
    let (_, record) = journal::recorded(&git, By::Command, "pull", |git| pull_remote(git, "feat-b")).unwrap();
    journal::undo(&git, &record.entry.unwrap()).unwrap();
    commit(&work, "here", "here\n", "here");
    let sent = push_branch(&git, "feat-b");
    sh(&other, &["fetch", "-q"]);
    assert!(sh(&other, &["log", "--format=%s", "origin/feat-b"]).contains("other machine"), "{sent:?}");
}

/// That the branch was at a commit does not say who made it.
#[test]
fn what_was_checked_out_under_this_name_once_is_still_theirs() {
    let (_t, work, git, forge, mate) = pushed();
    mate_adds(&mate, "first", "first\n", "mate: first");
    sh(&work, &["fetch", "-q"]);
    sh(&work, &["switch", "-q", "main"]);
    sh(&work, &["branch", "-m", "feat-b", "saved"]);
    sh(&work, &["switch", "-q", "-c", "inspect", "origin/feat-b"]);
    sh(&work, &["branch", "-m", "feat-b"]);
    sh(&work, &["reset", "-q", "--hard", "saved"]);
    commit(&work, "here", "here\n", "here");
    mate_adds(&mate, "second", "second\n", "mate: second");
    sh(&work, &["fetch", "-q"]);
    let info = row(&git, &forge, "feat-b").unwrap();
    let list: Vec<_> = info.origin_only.iter().map(|c| c.message.subject.as_str()).collect();
    let took = pull_remote(&git, "feat-b").unwrap();
    let sent = push_branch(&git, "feat-b");
    sh(&mate, &["fetch", "-q"]);
    let now = sh(&mate, &["log", "--format=%s", "origin/feat-b"]);
    assert!(now.contains("mate: first") && now.contains("mate: second"), "{list:?}, {took}, {sent:?}, {now}");
}

/// The other way round.
#[test]
fn a_teammates_words_for_a_change_that_is_here_are_not_lost() {
    let (_t, work, git, _, mate) = pushed();
    mate_adds(&mate, "same", "same\n", "mate: important explanation");
    sh(&work, &["commit", "-q", "--amend", "-m", "better"]);
    commit(&work, "same", "same\n", "here");
    let was = heads(&work);
    let why = pull_remote(&git, "feat-b").unwrap_err().to_string();
    assert!(why.contains("its message would be lost"), "{why}");
    assert_eq!(heads(&work), was);
    assert!(push_branch(&git, "feat-b").is_err());
}

/// A message is there only on the change it is about.
#[test]
fn words_that_are_on_another_change_there_do_not_stand_for_mine() {
    let (_t, work, git, _, mate) = pushed();
    commit(&work, "same", "same\n", "fix");
    mate_adds(&mate, "same", "same\n", "their change");
    mate_adds(&mate, "other", "other\n", "fix");
    let took = pull_remote(&git, "feat-b");
    let change = sh(&work, &["log", "-1", "--format=%s", "feat-b", "--", "same"]);
    assert_eq!(change, "fix", "{took:?}");
}

/// The branch and what is noted of it go in one step.
#[test]
fn a_pull_that_cannot_be_noted_moves_nothing() {
    let (_t, work, git, _, mate) = pushed();
    sh(&work, &["commit", "-q", "--amend", "-m", "better"]);
    mate_adds(&mate, "theirs", "theirs\n", "mate: theirs");
    let lock = work.join(".git").join(format!("{}.lock", murdock_core::brand::DATA_REF));
    std::fs::write(&lock, "").unwrap();
    let was = heads(&work);
    let took = pull_remote(&git, "feat-b");
    std::fs::remove_file(lock).unwrap();
    assert!(took.is_ok() || was == heads(&work), "{took:?} left {:?}", git.subjects("feat-a", "feat-b"));
}

/// What was noted of the old one does not say that it is here.
#[test]
fn a_branch_made_again_under_its_old_name_has_none_of_what_was_pulled() {
    let (_t, work, git, _, mate) = pushed();
    let old = git.rev_parse("feat-b").unwrap();
    mate_adds(&mate, "first", "first\n", "mate: first");
    pull_remote(&git, "feat-b").unwrap();
    sh(&work, &["switch", "-q", "main"]);
    sh(&work, &["branch", "-D", "feat-b"]);
    sh(&work, &["switch", "-q", "-c", "feat-b", &old]);
    commit(&work, "here", "here\n", "here");
    let took = pull_remote(&git, "feat-b");
    let sent = push_branch(&git, "feat-b");
    sh(&mate, &["fetch", "-q"]);
    let now = sh(&mate, &["log", "--format=%s", "origin/feat-b"]);
    assert!(now.contains("mate: first"), "{took:?}, {sent:?}, {now}");
}

/// What one pull took does not cover the next.
#[test]
fn what_comes_after_a_pull_over_a_rewrite_is_pulled_too() {
    let (_t, work, git, _, mate) = pushed();
    sh(&work, &["commit", "-q", "--amend", "-m", "better"]);
    mate_adds(&mate, "first", "first\n", "mate: first");
    pull_remote(&git, "feat-b").unwrap();
    mate_adds(&mate, "second", "second\n", "mate: second");
    let refused = push_branch(&git, "feat-b").unwrap_err().to_string();
    assert!(refused.contains("mate: second"), "{refused}");
    pull_remote(&git, "feat-b").unwrap();
    push_branch(&git, "feat-b").unwrap();
    assert_eq!(git.subjects("feat-a", "origin/feat-b").unwrap(), ["mate: second", "mate: first", "better"]);
}

/// The edits stay, and so does the branch.
#[test]
fn a_checkout_with_edits_in_the_way_stops_a_pull() {
    let (t, work, git, _, mate) = pushed();
    mate_adds(&mate, "b.txt", "theirs\n", "mate: theirs");
    sh(&work, &["switch", "-q", "main"]);
    let path = t.path().join("held");
    sh(&work, &["worktree", "add", "-q", path.to_str().unwrap(), "feat-b"]);
    std::fs::write(path.join("b.txt"), "mine\n").unwrap();
    let was = heads(&work);
    assert!(pull_remote(&git, "feat-b").is_err());
    assert_eq!(was, heads(&work));
    assert_eq!(std::fs::read_to_string(path.join("b.txt")).unwrap(), "mine\n");
}

fn lines(first: &str, last: &str) -> String {
    format!("{first}\ntwo\nthree\n{last}\n")
}

/// The first of four lines is rewritten here, and the last one, which the teammate changed, was pulled.
fn pulled_beside_mine() -> (tempfile::TempDir, PathBuf, murdock_core::git::journal::Recording) {
    let (t, work, git, _, mate) = pushed();
    stage(&work, "lines", &lines("one", "four"));
    sh(&work, &["commit", "-q", "--amend", "--no-edit"]);
    push_branch(&git, "feat-b").unwrap();
    sh(&mate, &["fetch", "-q"]);
    sh(&mate, &["reset", "-q", "--hard", "origin/feat-b"]);
    mate_adds(&mate, "lines", &lines("one", "four, by mate"), "mate: four");
    stage(&work, "lines", &lines("one, by me", "four"));
    sh(&work, &["commit", "-q", "--amend", "--no-edit"]);
    pull_remote(&git, "feat-b").unwrap();
    (t, work, git)
}

/// What is around their change is another here, so it is another patch by then, and still theirs.
#[test]
fn what_was_pulled_beside_a_line_changed_here_can_be_pushed() {
    let (_t, work, git) = pulled_beside_mine();
    assert_eq!(std::fs::read_to_string(work.join("lines")).unwrap(), lines("one, by me", "four, by mate"));
    push_branch(&git, "feat-b").unwrap();
    assert_eq!(git.subjects("feat-a", "origin/feat-b").unwrap(), ["mate: four", "b: add bee"]);
}

/// The same, and then I change the line they changed.
#[test]
fn what_was_pulled_and_changed_further_here_can_be_pushed() {
    let (_t, work, git) = pulled_beside_mine();
    commit(&work, "lines", &lines("one, by me", "four, by both"), "b: four too");
    push_branch(&git, "feat-b").unwrap();
    let there = git.subjects("feat-a", "origin/feat-b").unwrap();
    assert_eq!(there, ["b: four too", "mate: four", "b: add bee"]);
}

/// The host's button to update a branch merges its base in. A restack leaves such a merge out, and nothing with it.
#[test]
fn a_pulled_merge_of_the_base_does_not_stop_the_push_after_a_restack() {
    let as_git_says = "Merge branch 'feat-a' into feat-b";
    let each =
        [(as_git_says, false, true), (as_git_says, true, false), ("Takes a in, for its bee", false, false)];
    for (says, with_more, goes) in each {
        let (_t, work, git, _, mate) = pushed();
        sh(&work, &["checkout", "-q", "feat-a"]);
        commit(&work, "more.txt", "more\n", "a: more");
        push_branch(&git, "feat-a").unwrap();
        sh(&mate, &["fetch", "-q"]);
        sh(&mate, &["merge", "-q", "--no-ff", "-m", says, "origin/feat-a"]);
        if with_more {
            stage(&mate, "more.txt", "more, and by hand\n");
            sh(&mate, &["commit", "-q", "--amend", "--no-edit"]);
        }
        sh(&mate, &["push", "-q", "origin", "feat-b"]);
        sh(&work, &["checkout", "-q", "feat-b"]);
        pull_remote(&git, "feat-b").unwrap();
        sh(&work, &["checkout", "-q", "feat-a"]);
        commit(&work, "last.txt", "last\n", "a: last");
        restack(&git, "feat-b").unwrap();
        assert_eq!(git.subjects("feat-a", "feat-b").unwrap(), ["b: add bee"]);
        let sent = push_branch(&git, "feat-b");
        assert_eq!(sent.is_ok(), goes, "{says}, {with_more}: {sent:?}");
    }
}

/// Mine is what may have gone up too, the first time as well, and until it is known which of them did.
#[test]
fn a_push_that_got_no_answer_is_mine_whichever_landed() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "one", "one\n", "me: one");
    murdock_core::stack::track(&git, "feat", "main").unwrap();
    let lost = || {
        let why = format!("{:#}", push_branch(&git, "feat").unwrap_err());
        assert!(why.contains("may have taken this push"), "{why}");
        Ok(())
    };
    unheard(&work, true, lost);
    for (n, takes) in [(1, true), (2, false), (3, false)] {
        sh(&work, &["commit", "-q", "--amend", "-m", &format!("me: words {n}")]);
        unheard(&work, takes, lost);
    }
    sh(&work, &["commit", "-q", "--amend", "-m", "me: last words"]);
    push_branch(&git, "feat").unwrap();
    assert_eq!(git.subjects("main", "origin/feat").unwrap(), ["me: last words"]);
}

/// My push put mine there, on top of theirs, and not theirs.
#[test]
fn a_teammates_commit_under_one_i_pushed_is_still_theirs() {
    let (_t, work, git, forge, mate) = pushed();
    mate_adds(&mate, "first", "first\n", "mate: first");
    pull_remote(&git, "feat-b").unwrap();
    commit(&work, "here", "here\n", "here");
    push_branch(&git, "feat-b").unwrap();
    sh(&work, &["reset", "-q", "--hard", "HEAD~2"]);
    commit(&work, "again", "again\n", "again");
    assert_eq!(row(&git, &forge, "feat-b").unwrap().state, BranchState::RemoteChanged);
    let why = push_branch(&git, "feat-b").unwrap_err().to_string();
    assert!(why.contains("mate: first") && !why.contains("\"here\""), "{why}");
}

/// A teammate took the newest off, and what is left is as I pushed it.
#[test]
fn what_is_left_of_mine_on_origin_is_not_news() {
    let (_t, work, git, forge, mate) = pushed();
    commit(&work, "newest", "newest\n", "b: newest");
    adds_under(&work, &git);
    push_branch(&git, "feat-b").unwrap();
    sh(&mate, &["fetch", "-q"]);
    sh(&mate, &["push", "-q", "-f", "origin", "origin/feat-b~1:feat-b"]);
    sh(&work, &["commit", "-q", "--amend", "-m", "b: newest, reworded"]);
    sh(&work, &["rebase", "-q", "--exec", "git commit -q --amend --no-edit --date=now", "feat-a"]);
    sh(&work, &["fetch", "-q"]);
    let info = row(&git, &forge, "feat-b").unwrap();
    assert!(info.origin_only.is_empty(), "{:?}", info.origin_only);
    // The one they took off is, as a push says too.
    assert!(push_branch(&git, "feat-b").unwrap_err().to_string().contains("took 1 commit off origin/feat-b"));
    let opens = plan::pull(&git, &forge, "feat-b").unwrap();
    assert_eq!(opens.steps[1], "Take 1 commit that origin has no more off feat-b");
    pull_as(&git, "feat-b", Some(Take::Theirs), opens.shown().unwrap()).unwrap();
    assert_eq!(git.rev_parse("feat-b").unwrap(), git.rev_parse("origin/feat-b").unwrap());
    assert!(opens.notes.iter().any(|n| n.contains("“b: newest, reworded”")), "{:?}", opens.notes);
}

/// feat-a moves and feat-b is restacked on it, in one step.
fn adds_under(work: &Path, git: &murdock_core::git::journal::Recording) {
    sh(work, &["checkout", "-q", "feat-a"]);
    commit(work, "under", "under\n", "a: under");
    push_branch(git, "feat-a").unwrap();
    restack(git, "feat-b").unwrap();
    sh(work, &["checkout", "-q", "feat-b"]);
}

/// The undo puts it there with a push, and does not make it mine.
#[test]
fn a_teammates_commit_that_an_undo_put_back_is_still_theirs() {
    use murdock_core::git::journal::{self, By};
    let (_t, work, git, _, mate) = pushed();
    mate_adds(&mate, "first", "first\n", "mate: first");
    sh(&work, &["fetch", "-q"]);
    commit(&work, "here", "here\n", "here");
    let over = |git: &journal::Recording| push_over(git, "feat-b");
    let (_, record) = journal::recorded(&git, By::Command, "push over", over).unwrap();
    assert!(!git.subjects("feat-a", "origin/feat-b").unwrap().contains(&"mate: first".to_string()));
    journal::undo(&git, &record.entry.unwrap()).unwrap();
    assert!(git.subjects("feat-a", "origin/feat-b").unwrap().contains(&"mate: first".to_string()));
    let why = push_branch(&git, "feat-b").unwrap_err().to_string();
    assert!(why.contains("mate: first"), "{why}");
}

/// A clone notes nothing of what it found. My first push from it is on top of that.
#[test]
fn what_a_fresh_clone_found_on_origin_is_not_mine_for_a_push_on_it() {
    let (t, _work, _, _, mate) = pushed();
    mate_adds(&mate, "first", "first\n", "mate: first");
    sh(t.path(), &["clone", "-q", "-b", "feat-b", "origin.git", "fresh"]);
    let fresh = t.path().join("fresh");
    sh(&fresh, &["config", "user.email", "t@example.com"]);
    sh(&fresh, &["config", "user.name", "t"]);
    commit(&fresh, "here", "here\n", "here");
    sh(&fresh, &["push", "-q", "origin", "feat-b"]);
    sh(&fresh, &["reset", "-q", "--hard", "HEAD~2"]);
    commit(&fresh, "again", "again\n", "again");
    let git = murdock_core::git::journal::Recording::unkept(murdock_core::git::Git::open(&fresh).unwrap());
    let why = push_branch(&git, "feat-b").unwrap_err().to_string();
    assert!(why.contains("mate: first") && !why.contains("\"here\""), "{why}");
}

/// Two commits of mine went up by plain git, and a teammate started over on it.
fn started_over(lost: &str) -> (tempfile::TempDir, PathBuf, Recording) {
    let (t, work, git) = repo();
    if lost == "never kept" {
        sh(&work, &["config", "core.logAllRefUpdates", "false"]);
    }
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    for n in [1, 2] {
        commit(&work, &format!("mine-{n}"), "mine\n", &format!("me: {n}"));
    }
    track(&git, "feat", "main").unwrap();
    sh(&work, &["push", "-q", "-u", "origin", "feat"]);
    if lost == "refreshed" {
        tidy(&git, &FakeForge::new(ProviderKind::GitHub)).unwrap();
    }
    let mate = t.path().join("mate");
    sh(t.path(), &["clone", "-q", "-b", "feat", "origin.git", "mate"]);
    if lost == "made again" {
        sh(&mate, &["push", "-q", "origin", ":feat"]);
        sh(&work, &["fetch", "-q", "--prune"]);
    }
    sh(&mate, &["reset", "-q", "--hard", "origin/main"]);
    commit(&mate, "hers", "hers\n", "mate: her way");
    sh(&mate, &["push", "-q", "-f", "origin", "feat"]);
    sh(&work, &["fetch", "-q"]);
    if ["expired", "refreshed"].contains(&lost) {
        sh(&work, &["reflog", "expire", "--expire=now", "--expire-unreachable=now", "--all"]);
    }
    (t, work, git)
}

/// With no record of what was on origin nobody but a person can say whether mine were taken off there.
#[test]
fn where_nothing_says_what_was_on_origin_a_person_picks() {
    for lost in ["expired", "made again", "never kept"] {
        let (_t, work, git) = started_over(lost);
        let was = heads(&work);
        let opens = plan::pull(&git, &FakeForge::new(ProviderKind::Bitbucket), "feat").unwrap();
        assert!(opens.steps.is_empty() && opens.keeps.unwrap().take.is_none(), "{lost}: {opens:?}");
        let says = "My 2 commits may have been on origin and taken off: “me: 1”, “me: 2”";
        assert_eq!(opens.blocked.as_deref(), Some(says), "{lost}");
        assert!(pull_remote(&git, "feat").unwrap_err().is::<Unpicked>(), "{lost}");
        assert_eq!(heads(&work), was, "{lost}");

        pull_as(&git, "feat", Some(Take::Both), &pin_of(&git, "feat")).unwrap();
        assert_eq!(git.subjects("main", "feat").unwrap(), ["me: 2", "me: 1", "mate: her way"], "{lost}");
        commit(&work, "since", "since\n", "me: since");
        let why = push_branch(&git, "feat").unwrap_err().to_string();
        assert!(why.contains("may have taken 2 commits off origin/feat"), "{lost}: {why}");
        support::puts_back(&git, "feat").unwrap();
        assert_eq!(git.rev_parse("origin/feat").unwrap(), git.rev_parse("feat").unwrap());
        // That push says they are mine there.
        commit(&work, "after", "after\n", "me: after");
        push_branch(&git, "feat").unwrap();
    }
}

#[test]
fn only_theirs_is_exactly_theirs_where_nothing_says_what_was_on_origin() {
    for lost in ["expired", "made again", "never kept"] {
        let (_t, work, git) = started_over(lost);
        let told = pull_as(&git, "feat", Some(Take::Theirs), &pin_of(&git, "feat")).unwrap();
        assert!(told.contains("My 2 commits leave feat") && !told.contains("never pushed"), "{told}");
        assert_eq!(git.subjects("main", "feat").unwrap(), ["mate: her way"], "{lost}");
        assert_eq!(sh(&work, &["status", "--porcelain"]), "", "{lost}");
    }
}

/// What a refresh saw on origin is noted with the stack, so nobody is asked once git has let go of it.
#[test]
fn what_a_refresh_saw_on_origin_is_known_without_gits_record() {
    let (_t, _work, git) = started_over("refreshed");
    let opens = plan::pull(&git, &FakeForge::new(ProviderKind::Bitbucket), "feat").unwrap();
    assert_eq!((opens.blocked, opens.keeps), (None, None));
    pull_remote(&git, "feat").unwrap();
    assert_eq!(git.subjects("main", "feat").unwrap(), ["mate: her way"]);
}

/// A push says it was lost there, so Pull takes it off here too.
#[test]
fn a_reworded_commit_that_a_teammate_took_off_is_there_to_pull() {
    let (_t, work, git, forge, mate) = pushed();
    let kept = git.rev_parse("feat-b").unwrap();
    commit(&work, "newest", "newest\n", "b: newest");
    push_branch(&git, "feat-b").unwrap();
    sh(&mate, &["push", "-q", "-f", "origin", &format!("{kept}:feat-b")]);
    sh(&work, &["commit", "-q", "--amend", "-m", "b: other words"]);
    sh(&work, &["fetch", "-q"]);
    let info = row(&git, &forge, "feat-b").unwrap();
    assert_eq!(info.state, BranchState::RemoteChanged);
    assert!(push_branch(&git, "feat-b").unwrap_err().to_string().contains("took 1 commit off origin/feat-b"));
    let opens = plan::pull(&git, &forge, "feat-b").unwrap();
    assert_eq!(opens.steps[1], "Take 1 commit that origin has no more off feat-b");
    assert!(opens.blocked.is_none() && opens.keeps.unwrap().ways().is_empty(), "{:?}", opens.blocked);
    let left = opens.notes.join("\n");
    assert!(left.contains("“b: newest”") && left.contains("“b: other words”"), "{left}");
    let told = pull_remote(&git, "feat-b").unwrap();
    assert!(told.contains("origin has nothing new") && told.contains("pull feat-b --theirs"), "{told}");
    pull_as(&git, "feat-b", Some(Take::Theirs), opens.shown().unwrap()).unwrap();
    assert_eq!(git.rev_parse("feat-b").unwrap(), kept);
}

/// Commits that never went up are not taken along by one that a teammate took off, and a plain pull moves nothing.
#[test]
fn what_was_never_sent_stays_where_a_reworded_one_goes() {
    let (_t, work, git, forge, mate) = pushed();
    let kept = git.rev_parse("feat-b").unwrap();
    commit(&work, "newest", "newest\n", "b: newest");
    push_branch(&git, "feat-b").unwrap();
    sh(&mate, &["push", "-q", "-f", "origin", &format!("{kept}:feat-b")]);
    sh(&work, &["commit", "-q", "--amend", "-m", "b: other words"]);
    commit(&work, "more", "more\n", "b: more");
    sh(&work, &["fetch", "-q"]);
    assert_eq!(row(&git, &forge, "feat-b").unwrap().facts.unsent, 1);
    let was = heads(&work);
    assert!(pull_remote(&git, "feat-b").unwrap().contains("--theirs"));
    assert_eq!(heads(&work), was);
    let opens = plan::pull(&git, &forge, "feat-b").unwrap();
    assert_eq!((opens.keeps.unwrap().take, opens.keeps.unwrap().ways().len()), (Some(Take::Both), 2));
    assert!(opens.notes.iter().any(|n| n.contains("leaves feat-b: “b: other words”")), "{:?}", opens.notes);
    pull_as(&git, "feat-b", Some(Take::Both), opens.shown().unwrap()).unwrap();
    assert_eq!(git.subjects(&kept, "feat-b").unwrap(), ["b: more"]);
    push_branch(&git, "feat-b").unwrap();
}

/// A second pull does not take the question away, and one of only theirs settles it.
#[test]
fn what_may_have_been_taken_off_is_asked_about_until_it_is_settled() {
    let (t, work, git) = started_over("expired");
    pull_as(&git, "feat", Some(Take::Both), &pin_of(&git, "feat")).unwrap();
    let again = pull_remote(&git, "feat").unwrap();
    assert!(again.contains("that feat still has: `"), "{again}");
    let mate = t.path().join("mate");
    commit(&mate, "again", "again\n", "mate: again");
    sh(&mate, &["push", "-q", "origin", "feat"]);
    sh(&work, &["fetch", "-q"]);
    assert!(pull_remote(&git, "feat").unwrap_err().is::<Unpicked>());
    pull_as(&git, "feat", Some(Take::Both), &pin_of(&git, "feat")).unwrap();
    assert!(push_branch(&git, "feat").unwrap_err().to_string().contains("may have taken 2 commits off"));
    pull_as(&git, "feat", Some(Take::Theirs), &pin_of(&git, "feat")).unwrap();
    assert_eq!(git.rev_parse("feat").unwrap(), git.rev_parse("origin/feat").unwrap());
    assert_eq!(Store::load(&git).unwrap().get("feat").unwrap().kept, None);
}

/// Each one they took off is remembered, and not the last alone, so a branch on top brings none back.
#[test]
fn two_that_were_taken_off_one_by_one_stay_off_a_branch_on_top() {
    let (t, work, git) = repo();
    sh(&work, &["config", "core.logAllRefUpdates", "false"]);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    for n in [1, 2, 3] {
        commit(&work, &format!("mine-{n}"), "mine\n", &format!("me: {n}"));
    }
    track(&git, "feat", "main").unwrap();
    push_branch(&git, "feat").unwrap();
    sh(&work, &["checkout", "-q", "-b", "top"]);
    commit(&work, "top", "top\n", "me: on top");
    track(&git, "top", "feat").unwrap();
    for _ in 0..2 {
        support::takes_off(&t.path().join("origin.git"), "feat");
        pull_remote(&git, "feat").unwrap();
        tidy(&git, &FakeForge::new(ProviderKind::GitHub)).unwrap();
    }
    restack(&git, "top").unwrap();
    assert_eq!(git.subjects("main", "top").unwrap(), ["me: on top", "me: 1"]);
}

/// With no record nobody can say whose push took it off, so a commit I dropped, pushed over by plain git and brought
/// back does not leave without a word.
#[test]
fn what_i_took_off_myself_is_not_read_as_taken_off_by_a_teammate() {
    let (t, work, git) = repo();
    sh(&work, &["config", "core.logAllRefUpdates", "false"]);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "mine", "mine\n", "me: 1");
    commit(&work, "dropped", "dropped\n", "me: dropped");
    let dropped = git.rev_parse("feat").unwrap();
    track(&git, "feat", "main").unwrap();
    let refresh = || tidy(&git, &FakeForge::new(ProviderKind::GitHub)).unwrap();
    sh(&work, &["push", "-q", "-u", "origin", "feat"]);
    refresh();
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    commit(&work, "instead", "instead\n", "me: instead");
    sh(&work, &["push", "-q", "-f", "origin", "feat"]);
    refresh();
    sh(&work, &["cherry-pick", &dropped]);
    support::mate_pushes(&t.path().join("origin.git"), "feat", ("hers", "hers\n"), "mate: hers");
    let was = git.rev_parse("feat").unwrap();
    assert!(pull_remote(&git, "feat").unwrap_err().is::<Unpicked>());
    assert_eq!(git.rev_parse("feat").unwrap(), was);
}

/// Where origin has a branch is nobody's act, so the newest undo stays the person's last one.
#[test]
fn a_refresh_that_only_notes_where_origin_is_leaves_nothing_to_undo() {
    use murdock_core::git::journal::{By, recorded};
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "mine", "mine\n", "me: 1");
    track(&git, "feat", "main").unwrap();
    let forge = FakeForge::new(ProviderKind::GitHub);
    for sync in [false, true] {
        sh(&work, &["push", "-q", "-u", "origin", "feat"]);
        let (ran, record) = recorded(&git, By::Command, "refresh", |git| match sync {
            true => murdock_core::stack::sync(git, &forge),
            false => tidy(git, &forge),
        })
        .unwrap();
        ran.unwrap();
        assert!(record.entry.is_none(), "{:?}", record.entry.map(|e| e.says(&git)));
        let at = git.rev_parse("feat").unwrap();
        assert!(Store::load(&git).unwrap().get("feat").unwrap().seen.contains(&at), "it was not noted");
        commit(&work, &format!("more-{sync}"), "more\n", "me: 2");
    }
}

/// What was noted of the branch on origin was of the old name there.
#[test]
fn a_rename_forgets_all_that_was_noted_of_origin_together() {
    use murdock_core::stack::rename;
    let (_t, work, git) = started_over("expired");
    pull_as(&git, "feat", Some(Take::Both), &pin_of(&git, "feat")).unwrap();
    sh(&work, &["push", "-q", "origin", ":feat"]);
    let plan = rename::plan(&git, None, "feat", "other").unwrap();
    rename::run(&git, None, &plan, false).unwrap();
    let store = Store::load(&git).unwrap();
    let t = store.get("other").unwrap();
    assert_eq!((&t.upstream, &t.seen, &t.kept), (&None, &Vec::new(), &None));
}

/// Deleted on origin after the plan was read.
#[test]
fn a_pull_of_a_branch_that_is_gone_on_origin_says_so_and_moves_nothing() {
    let (t, work, git, _, _) = pushed();
    let was = heads(&work);
    sh(&t.path().join("origin.git"), &["update-ref", "-d", "refs/heads/feat-b"]);
    assert_eq!(pull_remote(&git, "feat-b").unwrap_err().to_string(), "origin/feat-b is gone");
    assert_eq!(heads(&work), was);
}

/// Taken off on origin after the plan was read, which did not name it.
#[test]
fn a_pull_takes_off_only_what_its_plan_said() {
    let (t, work, git, forge, mate) = pushed();
    commit(&work, "newest", "newest\n", "b: newest");
    push_branch(&git, "feat-b").unwrap();
    sh(&mate, &["pull", "-q"]);
    mate_adds(&mate, "hers", "hers\n", "mate: hers");
    sh(&work, &["fetch", "-q"]);
    let read = plan::pull(&git, &forge, "feat-b").unwrap();
    let origin = t.path().join("origin.git");
    sh(&origin, &["update-ref", "refs/heads/feat-b", "feat-b~2"]);
    support::puts_on(&origin, "feat-b", "instead");
    let was = heads(&work);
    // Also where there was nothing to pick.
    for take in [Some(Take::Both), None] {
        let ran = pull_as(&git, "feat-b", take, read.shown().unwrap());
        assert!(ran.unwrap_err().is::<plan::Moved>());
        assert_eq!(heads(&work), was);
    }
    let again = plan::pull(&git, &forge, "feat-b").unwrap();
    assert!(again.notes.iter().any(|n| n.contains("b: newest")), "{:?}", again.notes);
    pull_as(&git, "feat-b", Some(Take::Both), again.shown().unwrap()).unwrap();
}
