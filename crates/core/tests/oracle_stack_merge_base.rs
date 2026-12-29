//! Law: after a merge into a base that is not trunk, that base is here where origin has it, or one line says why it
//! is not and it stands where it stood; trunk here never moves and is not spoken of, and none of it is a failure.
//!
//! Source: `docs/stacking-model.md` decision 5.
//! Domain: a branch that merges into `test`, which is not here, here, checked out here or in a linked worktree;
//! with a commit of its own since the plan or not; with a file in the way that is in no commit or not;
//! main behind origin with files in its own way or not.
//! Held apart: a tracked base, which is a level of a stack (`oracle_stack_sync.rs`); one with uncommitted edits
//! (`oracle_stack_dirty.rs`); and one that the host does not answer for.
//! Reference: `follows`, read off the case.
//! Production path: `merge::{plan, run, sync_after}` and `effect::after_plan`, the host moving the refs of a real remote.
//! Prove it rejects: every arm of `follows` is seen by the generator, and each needs another end.

mod oracle;
mod support;

use murdock_core::config::Commits;
use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, MergeStrategy, ProviderKind};
use murdock_core::stack::effect::after_plan;
use murdock_core::stack::{merge, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Base {
    OnOrigin,
    Here,
    CheckedOut,
    InWorktree,
}

#[derive(Debug, Clone, Copy)]
struct Case {
    base: Base,
    ahead: bool,
    in_the_way: bool,
    main_held: bool,
}

/// Whether the base ends where origin has it. None where there is no base here.
fn follows(c: Case) -> Option<bool> {
    let open = matches!(c.base, Base::CheckedOut | Base::InWorktree);
    (c.base != Base::OnOrigin).then_some(!c.ahead && !(open && c.in_the_way))
}

fn check(c: Case) -> Result<(), TestCaseError> {
    own_home();
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    let at = |rev: &str| sh(&work, &["rev-parse", rev]);
    sh(&work, &["push", "-q", "origin", "main:refs/heads/test"]);
    sh(&work, &["fetch", "-q", "origin"]);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.set_strategies(&[MergeStrategy::Squash]);
    sh(&work, &["checkout", "-q", "-b", "feat", "origin/test"]);
    adds(&work, "feat");
    sh(&work, &["push", "-qu", "origin", "feat"]);
    if c.base != Base::OnOrigin {
        sh(&work, &["branch", "-q", "test", "origin/test"]);
    }
    track(&git, "feat", "test").unwrap();
    let pr = forge.create_pr(&opens("feat", "test")).unwrap();
    forge.set_head(pr.id, &at("feat"));
    forge.moves_refs(&origin);
    sh(&work, &["checkout", "-q", "main"]);
    let linked = t.path().join("wt");
    let there = match c.base {
        Base::CheckedOut => {
            sh(&work, &["checkout", "-q", "test"]);
            Some(work.clone())
        }
        Base::InWorktree => {
            sh(&work, &["worktree", "add", "-q", linked.to_str().unwrap(), "test"]);
            Some(linked)
        }
        _ => None,
    };
    if let Some(there) = there.as_ref().filter(|_| c.in_the_way) {
        std::fs::write(there.join("feat"), "mine\n").unwrap();
    }
    mate_pushes(&origin, "main", ("AGENTS.md", "theirs\n"), "notes");
    if c.main_held {
        std::fs::write(work.join("AGENTS.md"), "mine\n").unwrap();
    }

    let rows = infos(&git, &forge);
    let plan = merge::plan_as(&git, &forge, &rows, "feat", Commits::One).unwrap();
    prop_assert!(plan.stop.is_none(), "{:?}", plan.stop);
    let after = after_plan(&git, &forge, &rows, &plan).unwrap();
    if c.ahead && c.base != Base::OnOrigin {
        match &there {
            Some(there) => adds(there, "own"),
            None => {
                sh(&work, &["checkout", "-q", "test"]);
                adds(&work, "own");
                sh(&work, &["checkout", "-q", "main"]);
            }
        }
    }
    let was = (at("main"), follows(c).map(|_| at("test")));
    let ran = merge::run(&git, &forge, &plan).unwrap();
    let synced = merge::sync_after(&git, &forge, &ran, &after.agreed).unwrap();

    let told = synced.lines();
    prop_assert!(!ran.is_partial() && !synced.is_partial(), "{told:?}");
    prop_assert_eq!(&at("main"), &was.0, "trunk moved: {:?}", told);
    prop_assert!(!told.iter().any(|l| l.starts_with("main ")), "{told:?}");
    let says = synced.left.iter().filter(|l| l.branch == "test").count();
    match follows(c) {
        None => prop_assert!(!git.branch_exists("test") && says == 0, "{told:?}"),
        Some(true) => {
            prop_assert_eq!(at("test"), sh(&origin, &["rev-parse", "test"]), "{:?}", told);
            prop_assert_eq!(says, 0, "{:?}", told);
        }
        Some(false) => {
            prop_assert_eq!(Some(at("test")), was.1, "{:?}", told);
            prop_assert_eq!(says, 1, "{:?}", told);
        }
    }
    Ok(())
}

fn cases() -> impl Strategy<Value = Case> {
    let base =
        prop_oneof![Just(Base::OnOrigin), Just(Base::Here), Just(Base::CheckedOut), Just(Base::InWorktree)];
    (base, any::<[bool; 3]>()).prop_map(|(base, [ahead, in_the_way, main_held])| Case {
        base,
        ahead,
        in_the_way,
        main_held,
    })
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]
    #[test]
    fn a_base_follows_what_merged_into_it_and_trunk_stays(c in cases()) {
        check(c)?;
    }
}
