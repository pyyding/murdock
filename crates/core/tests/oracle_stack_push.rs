//! Law: a push never throws away a commit somebody else put on the host
//! (`stack::push_branch`, the upload every push, sync and restack takes).
//!
//! Source: `docs/stacking-model.md` decision 7 — on every push store `upstream`; before any
//! force-push, a remote that moved past it is someone else's work, and the push stops rather
//! than overwrite it. One that somebody deleted there comes back only where the person was told.
//! Domain: a branch pushed once from here; then here nothing, a new commit, an amend or a
//! rebase onto a moved trunk; on a teammate's clone nothing, a commit on top, an amend
//! force-pushed, or the branch deleted; here a fetch or not; then the push.
//! Reference: the teammate's commits, named `mate:`, read off origin before the push.
//! Production path: `murdock_core::stack::push_branch` → `upload`, the same guard Push, Sync,
//! restack and fold use.
//! Prove it rejects: `the_check_sees_a_lost_commit`.

mod oracle;
mod support;

use std::path::Path;

use murdock_core::stack::{PutsBack, push_branch, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy)]
enum Here {
    Nothing,
    Commit,
    Amend,
    RebaseOnMovedTrunk,
}

#[derive(Debug, Clone, Copy)]
enum Mate {
    Nothing,
    CommitOnTop,
    AmendAndForce,
    Delete,
}

/// `mate:` commits origin's branch holds, by sha.
fn mates_on(dir: &Path, rev: &str) -> Vec<String> {
    sh(dir, &["log", "--format=%H %s", rev, "--"])
        .lines()
        .filter(|l| l.contains(" mate:"))
        .filter_map(|l| Some(l.split_once(' ')?.0.to_string()))
        .collect()
}

fn origin_tip(origin: &Path, branch: &str) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(origin)
        .args(["rev-parse", "--verify", "-q", &format!("refs/heads/{branch}")])
        .output()
        .unwrap();
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn a_push_never_throws_away_a_commit_somebody_else_put_on_the_host(
        here in prop_oneof![Just(Here::Nothing), Just(Here::Commit), Just(Here::Amend), Just(Here::RebaseOnMovedTrunk)],
        mate in prop_oneof![Just(Mate::Nothing), Just(Mate::CommitOnTop), Just(Mate::AmendAndForce), Just(Mate::Delete)],
        fetch in any::<bool>(),
    ) {
        let (t, work, git) = repo();
        let origin = t.path().join("origin.git");
        sh(&work, &["checkout", "-q", "-b", "feat"]);
        commit(&work, "f.txt", "one\n", "feat: one");
        track(&git, "feat", "main").unwrap();
        push_branch(&git, "feat").unwrap();

        let mate_dir = clone_at(&origin, "mate", "feat");
        match mate {
            Mate::Nothing => {}
            Mate::CommitOnTop => {
                commit(&mate_dir, "mate.txt", "theirs\n", "mate: on top");
                sh(&mate_dir, &["push", "-q", "origin", "feat"]);
            }
            Mate::AmendAndForce => {
                std::fs::write(mate_dir.join("f.txt"), "one, fixed by mate\n").unwrap();
                sh(&mate_dir, &["commit", "-q", "-a", "--amend", "-m", "mate: one, fixed"]);
                sh(&mate_dir, &["push", "-q", "-f", "origin", "feat"]);
            }
            Mate::Delete => {
                sh(&mate_dir, &["push", "-q", "origin", "--delete", "feat"]);
            }
        }

        match here {
            Here::Nothing => {}
            Here::Commit => commit(&work, "f.txt", "one\ntwo\n", "feat: two"),
            Here::Amend => {
                std::fs::write(work.join("f.txt"), "one, amended\n").unwrap();
                sh(&work, &["commit", "-q", "-a", "--amend", "--no-edit"]);
            }
            Here::RebaseOnMovedTrunk => {
                sh(&work, &["checkout", "-q", "main"]);
                commit(&work, "trunk.txt", "moved\n", "main: moved");
                sh(&work, &["checkout", "-q", "feat"]);
                sh(&work, &["rebase", "-q", "main"]);
            }
        }
        if fetch {
            sh(&work, &["fetch", "-q", "--prune", "origin"]);
        }

        let before = origin_tip(&origin, "feat");
        let theirs = before.as_deref().map(|tip| mates_on(&origin, tip)).unwrap_or_default();
        let pushed = push_branch(&git, "feat");
        let after = origin_tip(&origin, "feat");

        match &pushed {
            Ok(_) => {
                let tip = after.clone().expect("a push that succeeded left the branch on origin");
                for sha in &theirs {
                    let kept = git_ok(&origin, &["merge-base", "--is-ancestor", sha, &tip]);
                    prop_assert!(kept, "the push threw away {sha} (here {here:?}, mate {mate:?}, fetch {fetch})");
                }
            }
            Err(_) => prop_assert_eq!(&before, &after, "a refused push moved origin"),
        }
        if matches!(mate, Mate::Nothing) {
            prop_assert!(pushed.is_ok(), "refused with nobody else there: {pushed:?} (here {here:?})");
        }
        if matches!(mate, Mate::Delete) {
            prop_assert!(pushed.unwrap_err().is::<PutsBack>(), "nobody was told it comes back");
            puts_back(&git, "feat").unwrap();
            prop_assert_eq!(origin_tip(&origin, "feat"), Some(sh(&work, &["rev-parse", "feat"])));
        }
    }
}

#[test]
fn the_check_sees_a_lost_commit() {
    let (_t, work, _git) = repo();
    commit(&work, "m.txt", "x\n", "mate: something");
    let theirs = mates_on(&work, "HEAD");
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    let tip = sh(&work, &["rev-parse", "HEAD"]);
    let kept = git_ok(&work, &["merge-base", "--is-ancestor", &theirs[0], &tip]);
    assert!(!kept, "a commit reset away is not in the branch");
}
