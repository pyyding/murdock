//! Law: after a refresh or a sync, what was seen on origin is what is there now and what a branch here still has the
//! name of; every commit held before is held after, and no branch here moved. Where origin cannot be asked, or what
//! it answers is not to be trusted, nothing is forgotten (`Git::forget_gone`). What was kept is let go of after 90
//! days and never before (`Git::let_go_of_old`).
//!
//! Source: `docs/stacking-model.md`, "What origin no longer has".
//! Domain: up to five branches on origin, each merged into trunk there or not; deleted there or not; with a branch of
//! its name here or not; pushed further by somebody else before or not. Origin there, away, empty, or fetched under
//! names of its own.
//! Reference: the sets a person would write down from the same facts.
//! Production path: `stack::tidy` and `stack::sync` over a real origin.
//! Prove it rejects: `a_plain_prune_is_told_apart`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;

use murdock_core::brand::GONE_REFS;
use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::Git;
use murdock_core::git::journal::Recording;
use murdock_core::stack::{sync, tidy, tidy_heard};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy)]
struct Theirs {
    merged: bool,
    deleted: bool,
    here: bool,
    moved: bool,
}

/// Deleted on origin, with nothing of it here.
const GONE: Theirs = Theirs { merged: false, deleted: true, here: false, moved: false };

#[derive(Debug, Clone, Copy, PartialEq)]
enum Origin {
    There,
    Away,
    Empty,
    OwnNames,
}

fn seen(git: &Git) -> BTreeSet<String> {
    git.seen_on("origin").unwrap().into_keys().collect()
}

/// Every commit some ref still has.
fn held(work: &Path) -> BTreeSet<String> {
    sh(work, &["rev-list", "--all"]).lines().map(str::to_string).collect()
}

fn made(all: &[Theirs]) -> (tempfile::TempDir, std::path::PathBuf, Recording) {
    let (t, work, git) = repo();
    for (j, b) in all.iter().enumerate() {
        let name = format!("team/b{j}");
        sh(&work, &["checkout", "-q", "-b", &name, "main"]);
        commit(&work, &format!("b{j}.txt"), "x\n", &format!("b{j}"));
        sh(&work, &["push", "-q", "origin", &name]);
        sh(&work, &["checkout", "-q", "main"]);
        if b.merged {
            sh(&work, &["merge", "-q", "--no-ff", "-m", "merge", &name]);
            sh(&work, &["push", "-q", "origin", "main"]);
        }
        if !b.here {
            sh(&work, &["branch", "-q", "-D", &name]);
        }
    }
    (t, work, git)
}

fn elsewhere(origin: &Path, all: &[Theirs]) {
    for (j, b) in all.iter().enumerate() {
        let name = format!("refs/heads/team/b{j}");
        if b.moved {
            sh(origin, &["update-ref", &name, "main"]);
        }
        if b.deleted {
            sh(origin, &["update-ref", "-d", &name]);
        }
    }
}

fn what_origin_lost_goes(all: &[Theirs], origin: Origin, whole: bool) -> Result<(), TestCaseError> {
    let (t, work, git) = made(all);
    let at = t.path().join("origin.git");
    elsewhere(&at, all);
    match origin {
        Origin::There => {}
        Origin::Away => std::fs::rename(&at, t.path().join("away.git")).unwrap(),
        Origin::Empty => {
            std::fs::rename(&at, t.path().join("away.git")).unwrap();
            sh(t.path(), &["init", "-q", "--bare", "-b", "main", "origin.git"]);
        }
        Origin::OwnNames => {
            let pulls = "+refs/pull/*/head:refs/remotes/origin/team/*";
            sh(&work, &["config", "--add", "remote.origin.fetch", pulls]);
        }
    }
    let (seen_before, held_before) = (seen(&git), held(&work));
    let here = |at: &Path| sh(at, &["for-each-ref", "refs/heads", "--format=%(refname) %(objectname)"]);
    let here_before = here(&work);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    // It may say no, as where origin is away: what it leaves is what counts.
    drop(if whole { sync(&git, &forge) } else { tidy(&git, &forge) });
    let mut stays = seen_before;
    if origin == Origin::There {
        for (j, _) in all.iter().enumerate().filter(|(_, b)| b.deleted && !b.here) {
            stays.remove(&format!("team/b{j}"));
        }
    }
    prop_assert_eq!(seen(&git), stays);
    prop_assert_eq!(here(&work), here_before);
    let lost: Vec<_> = held_before.difference(&held(&work)).cloned().collect();
    prop_assert!(lost.is_empty(), "nothing holds {:?} any more", lost);
    let kept = sh(&work, &["for-each-ref", GONE_REFS, "--format=%(refname)"]).lines().count();
    let alone = all.iter().filter(|b| b.deleted && !b.here && !b.merged).count();
    prop_assert_eq!(kept, if origin == Origin::There { alone } else { 0 });
    Ok(())
}

fn theirs() -> impl Strategy<Value = Theirs> {
    (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>())
        .prop_map(|(merged, deleted, here, moved)| Theirs { merged, deleted, here, moved })
}

fn origins() -> impl Strategy<Value = Origin> {
    prop_oneof![
        4 => Just(Origin::There),
        1 => Just(Origin::Away),
        1 => Just(Origin::Empty),
        1 => Just(Origin::OwnNames),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 16, ..oracle::config() })]

    #[test]
    fn what_origin_no_longer_has_is_forgotten_and_nothing_else(
        all in proptest::collection::vec(theirs(), 1..=5),
        origin in origins(),
        whole in any::<bool>(),
    ) {
        what_origin_lost_goes(&all, origin, whole)?;
    }
}

/// Pushed again by somebody between the question and the write: what is seen there now is not what was.
#[test]
fn one_that_moved_since_it_was_read_stays() {
    let (t, work, git) = made(&[GONE]);
    let seen_then = git.seen_on("origin").unwrap();
    elsewhere(&t.path().join("origin.git"), &[GONE]);
    let there = git.there_now("origin").unwrap();
    sh(&work, &["update-ref", "refs/remotes/origin/team/b0", "main"]);
    assert!(git.forget_gone("origin", &seen_then, &there, "main").unwrap().is_empty());
    assert!(seen(&git).contains("team/b0"));
}

#[test]
fn what_was_kept_goes_after_90_days_and_no_sooner() {
    let (t, work, git) = made(&[GONE]);
    elsewhere(&t.path().join("origin.git"), &[GONE]);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    tidy(&git, &forge).unwrap();
    let kept = || sh(&work, &["for-each-ref", GONE_REFS, "--format=%(refname)"]);
    let new = kept();
    assert_eq!(new.lines().count(), 1, "{new}");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let day = 24 * 60 * 60;
    let at = |days: u64, of: &str| format!("{GONE_REFS}{}/{of}", now - days * day);
    let (young, old, unread) = (at(89, "young"), at(91, "old"), format!("{GONE_REFS}undated"));
    for name in [&young, &old, &unread] {
        sh(&work, &["update-ref", name, "main"]);
    }
    tidy(&git, &forge).unwrap();
    let left: BTreeSet<String> = kept().lines().map(str::to_string).collect();
    assert_eq!(left, [new.trim().to_string(), young, unread].into());
}

/// Git takes one write to a ref at a time.
#[test]
fn two_at_one_commit_both_go() {
    let (t, work, git) = made(&[GONE]);
    let origin = t.path().join("origin.git");
    sh(&origin, &["update-ref", "refs/heads/team/b1", "refs/heads/team/b0"]);
    sh(&work, &["fetch", "-q", "origin"]);
    elsewhere(&origin, &[GONE, GONE]);
    tidy(&git, &FakeForge::new(ProviderKind::Bitbucket)).unwrap();
    assert!(!seen(&git).iter().any(|b| b.starts_with("team/")), "{:?}", seen(&git));
    assert_eq!(sh(&work, &["for-each-ref", GONE_REFS]).lines().count(), 1);
}

#[test]
fn a_plain_prune_is_told_apart() {
    let (t, work, _git) = made(&[GONE]);
    elsewhere(&t.path().join("origin.git"), &[GONE]);
    let before = held(&work);
    sh(&work, &["fetch", "-q", "--prune", "origin"]);
    assert_ne!(before, held(&work), "it lets go of a commit that nothing else holds");
}

/// A branch that is gone holds the name of a folder a new one needs. The fetch of that one fails, and what is gone is
/// forgotten all the same, so the next refresh has it.
#[test]
fn a_name_in_the_way_of_another_goes_and_the_next_refresh_has_that() {
    let (t, work, git) = made(&[]);
    let origin = t.path().join("origin.git");
    sh(&work, &["push", "-q", "origin", "main:refs/heads/pay"]);
    sh(&work, &["fetch", "-q", "origin"]);
    sh(&origin, &["update-ref", "-d", "refs/heads/pay"]);
    sh(&origin, &["update-ref", "refs/heads/pay/retry", "main"]);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let wanted = ["main", "pay/retry"].map(str::to_string).into();
    let refresh = || {
        let heard = git.hear("origin", &wanted).unwrap();
        tidy_heard(&git, &forge, Ok(&heard)).unwrap();
        heard.unfetched.is_none()
    };
    assert_eq!((refresh(), refresh()), (false, true));
    assert!(seen(&git).contains("pay/retry") && !seen(&git).contains("pay"));
}
