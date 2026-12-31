//! A flow's plan against what the flow then reports doing: the card shows the plan first and
//! the progress after, so the two have to be the same steps under the same titles.

use std::sync::Arc;

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::progress::{CHECKING, Progress, State};
use murdock_core::stack::{plan, submit_local, update_seen};

mod support;
use support::*;

/// The steps a run reported, without the checking it did before its first write.
fn ran(p: &Progress) -> Vec<(String, State)> {
    p.snapshot().1.into_iter().filter(|s| s.title != CHECKING).map(|s| (s.title, s.state)).collect()
}

/// Does `it`, which has to run the steps that were planned and no other.
fn runs_as_planned<T>(planned: &[String], it: impl FnOnce() -> T) -> (T, Arc<Progress>) {
    let progress = Progress::planned(planned.to_vec());
    let answer = {
        let _on = progress.attach();
        it()
    };
    progress.finish(None);
    let done: Vec<(String, State)> = planned.iter().map(|s| (s.clone(), State::Done)).collect();
    assert_eq!(ran(&progress), done, "every planned line ran, and nothing ran that was not planned");
    (answer, progress)
}

#[test]
fn a_restack_runs_the_steps_its_plan_named() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "c.txt", "sea\n", "main: add sea");
    sh(&work, &["checkout", "-q", "feat-b"]);

    let planned = plan::restack(&git, &forge, "feat-a").unwrap();
    assert_eq!(planned.blocked, None);
    assert_eq!(
        planned.steps,
        [
            "Replay the commits from feat-a on top of main",
            "Rebase feat-b onto feat-a",
            "Force push feat-a and feat-b to origin",
        ]
    );

    let (_, progress) = runs_as_planned(&planned.steps, || {
        update_seen(&git, &forge, "feat-a", planned.shown().unwrap()).unwrap()
    });
    let steps = progress.snapshot().1;
    let rebase = steps.iter().find(|s| s.title == "Replay the commits from feat-a on top of main").unwrap();
    assert!(
        rebase.commands.iter().any(|c| c.line.starts_with("git merge-tree") && c.ok),
        "{:?}",
        rebase.commands
    );
}

/// Where origin's copy of the parent is ahead the branch goes onto that: the title says so, and whose
/// commits come under it.
#[test]
fn a_restack_onto_origins_copy_of_the_parent_names_it_and_what_it_brings() {
    let (t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let other = t.path().join("other");
    sh(t.path(), &["clone", "-q", "-b", "feat-a", "origin.git", "other"]);
    for n in 1..=4 {
        commit(&other, "theirs.txt", &format!("{n}\n"), &format!("Theirs {n}"));
    }
    sh(&other, &["push", "-q", "origin", "feat-a"]);
    sh(&work, &["fetch", "-q"]);

    let planned = plan::restack(&git, &forge, "feat-b").unwrap();
    assert_eq!(planned.steps, ["Rebase feat-b onto origin/feat-a", "Force push feat-b to origin"]);
    let brings = "feat-b gets 4 commits from origin/feat-a: Theirs 4 · Theirs 3 · Theirs 2 · and 1 more";
    assert!(planned.notes.iter().any(|n| n == brings), "{:?}", planned.notes);
    runs_as_planned(&planned.steps, || {
        update_seen(&git, &forge, "feat-b", planned.shown().unwrap()).unwrap()
    });

    // What an earlier restack put under it is no news, with the parent here or only on origin.
    commit(&other, "theirs.txt", "5\n", "Theirs 5");
    sh(&other, &["push", "-q", "origin", "feat-a"]);
    sh(&work, &["fetch", "-q"]);
    for here in [true, false] {
        if !here {
            sh(&work, &["branch", "-q", "-D", "feat-a"]);
        }
        let planned = plan::restack(&git, &forge, "feat-b").unwrap();
        assert_eq!(planned.steps[0], "Rebase feat-b onto origin/feat-a");
        assert_eq!(planned.notes[0], "feat-b gets 1 commit from origin/feat-a: Theirs 5", "{here}");
    }

    // A conflict is with what origin has, so its brief names that.
    commit(&other, "b.txt", "theirs\n", "Theirs 6");
    sh(&other, &["push", "-q", "origin", "feat-a"]);
    sh(&work, &["fetch", "-q"]);
    let stopped = murdock_core::stack::restack_explain(&git, None, "feat-b").unwrap();
    let murdock_core::stack::Restacked::Conflict(c) = stopped else { panic!("{stopped:?}") };
    assert!(c.brief.contains("does not apply onto origin/feat-a ("), "{}", c.brief);
}

#[test]
fn a_push_plans_its_upload_and_pull_request_and_names_what_would_stop_it() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);

    let below = plan::push(&git, &forge, "feat-b", Some("feat-a")).unwrap();
    assert!(
        below.blocked.as_deref().is_some_and(|b| b.contains("feat-a has no pull request yet")),
        "{below:?}"
    );

    let planned = plan::push(&git, &forge, "feat-a", Some("main")).unwrap();
    assert_eq!(planned.steps, ["Push feat-a to origin", "Open the pull request from feat-a onto main"]);
    runs_as_planned(&planned.steps, || {
        submit_local(&git, &forge, "feat-a", "main", false, &asks_nobody(&git)).unwrap()
    });
}

#[test]
fn a_dirty_tree_is_planned_around_and_never_blocks_the_restack() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "c.txt", "sea\n", "main: add sea");
    sh(&work, &["checkout", "-q", "feat-b"]);
    // An edit the move does not touch comes along.
    std::fs::write(work.join("b.txt"), "changed\n").unwrap();
    let planned = plan::restack(&git, &forge, "feat-a").unwrap();
    assert_eq!(planned.blocked, None);
    assert_eq!(planned.steps, ["Replay the commits from feat-a on top of main", "Rebase feat-b onto feat-a"]);
    // One on a file it brings in keeps the checked-out branch where it is, and says so.
    std::fs::write(work.join("c.txt"), "mine\n").unwrap();
    let planned = plan::restack(&git, &forge, "feat-a").unwrap();
    assert_eq!(planned.blocked, None);
    assert_eq!(planned.steps, ["Replay the commits from feat-a on top of main"]);
    assert!(planned.notes.iter().any(|n| n.contains("feat-b is not restacked")), "{planned:?}");
}

/// The card of a push up to `feat-a` names what of the stack it leaves here, and why.
#[test]
fn a_push_of_the_stack_says_who_stays_behind() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let says = || plan::push_stack(&git, &forge, "feat-a").unwrap().notes.join("\n");
    assert!(!says().contains("stays behind"), "nothing of feat-b is in the way: {}", says());
    amends(&work, "feat-a", "a: add two, better");
    assert!(says().contains("feat-b stays behind: it needs a restack first"), "{}", says());
}

/// Push the stack (2026-12-08): the one push that opens every local pull request in a stack,
/// each onto its parent. Its plan is where they are read before they exist — every one named
/// with the title it goes up under — and what runs is exactly what it planned.
#[test]
fn pushing_the_stack_opens_every_local_pull_request_it_named_bottom_first() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);

    let planned = plan::push_stack(&git, &forge, "feat-b").unwrap();
    assert_eq!(planned.blocked, None, "{planned:?}");
    assert_eq!(
        planned.steps,
        [
            "Push feat-a, feat-b to origin",
            "Open the pull request from feat-a onto main",
            "Open the pull request from feat-b onto feat-a"
        ]
    );
    assert!(planned.notes.iter().any(|n| n.starts_with("feat-a opens as “")), "{:?}", planned.notes);
    assert!(planned.notes.iter().any(|n| n.starts_with("feat-b opens as “")), "{:?}", planned.notes);

    let (out, _) = runs_as_planned(&planned.steps, || {
        murdock_core::stack::submit_stack(&git, &forge, "feat-b", false, &asks_nobody(&git)).unwrap()
    });
    assert!(!out.is_partial(), "{out:?}");
    let opened: Vec<(String, String)> = out
        .iter()
        .map(|s| (s.pr().unwrap().source_branch.clone(), s.pr().unwrap().destination_branch.clone()))
        .collect();
    assert_eq!(opened, [("feat-a".into(), "main".into()), ("feat-b".into(), "feat-a".into())]);
}
