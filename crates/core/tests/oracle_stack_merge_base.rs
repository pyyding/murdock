//! Law: after a merge into a base that is not trunk, that base is here where origin has it, or one line says why it
//! is not and it stands where it stood; trunk here never moves and is not spoken of, and none of it is a failure.
//!
//! Source: `docs/stacking-model.md` decision 5.
//! Domain: a branch that merges into `test`, which is not here, here, checked out here or in a linked worktree;
//! with a commit of its own since the plan or not; with a file in the way that is in no commit or not;
//! main behind origin with files in its own way or not.
//! Around it: the cast of `world/cast.rs`, who push, delete, retarget and commit before and in the middle of it, and
//! what lies in the clone from before; `world/judge.rs` holds what came of it and what is said.
//! Held apart: a tracked base, which is a level of a stack (`oracle_stack_sync.rs`); one with uncommitted edits
//! (`oracle_stack_dirty.rs`); and one that the host does not answer for.
//! Reference: `follows`, read off the case.
//! Production path: `merge::{plan, run, sync_after}` and `effect::after_plan`, the host moving the refs of a real remote.
//! Prove it rejects: every arm of `follows` is seen by the generator, and each needs another end.

mod oracle;
mod support;
mod world;

use murdock_core::config::Commits;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{Forge, MergeStrategy, ProviderKind};
use murdock_core::stack::deed::Deed;
use murdock_core::stack::effect::after_plan;
use murdock_core::stack::{merge, sync_agreed, track};
use proptest::prelude::*;
use support::*;
use world::campaign::{Judged, campaign, holds};
use world::cast::When;
use world::{Cast, World, cast};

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

fn check(c: Case, others: &Cast) -> Judged {
    own_home();
    let w = World::new(ProviderKind::Bitbucket);
    let World { work, origin, git, .. } = &w;
    let forge = &*w.forge;
    let at = |rev: &str| sh(work, &["rev-parse", rev]);
    sh(work, &["push", "-q", "origin", "main:refs/heads/test"]);
    sh(work, &["fetch", "-q", "origin"]);
    forge.set_strategies(&[MergeStrategy::Squash]);
    sh(work, &["checkout", "-q", "-b", "feat", "origin/test"]);
    adds(work, "feat");
    sh(work, &["push", "-qu", "origin", "feat"]);
    if c.base != Base::OnOrigin {
        sh(work, &["branch", "-q", "test", "origin/test"]);
    }
    track(git, "feat", "test").unwrap();
    let pr = forge.create_pr(&opens("feat", "test")).unwrap();
    forge.set_head(pr.id, &at("feat"));
    sh(work, &["checkout", "-q", "main"]);
    let linked = w.dir.path().join("wt");
    let there = match c.base {
        Base::CheckedOut => {
            sh(work, &["checkout", "-q", "test"]);
            Some(work.clone())
        }
        Base::InWorktree => {
            sh(work, &["worktree", "add", "-q", linked.to_str().unwrap(), "test"]);
            Some(linked)
        }
        _ => None,
    };
    if let Some(there) = there.as_ref().filter(|_| c.in_the_way) {
        std::fs::write(there.join("feat"), "mine\n").unwrap();
    }
    mate_pushes(origin, "main", ("AGENTS.md", "theirs\n"), "notes");
    if c.main_held {
        std::fs::write(work.join("AGENTS.md"), "mine\n").unwrap();
    }

    let scene = others.on(&w, &["feat".to_string(), "test".to_string()]);
    let again = |agreed: &[Deed]| sync_agreed(git, forge, agreed);
    scene.half_done(|| again(&[]))?;
    scene.now(When::BeforePlan);

    let rows = infos(git, forge);
    let plan = merge::plan_as(git, forge, &rows, "feat", Commits::One);
    // What they did can be in the way of the merge itself, which is not this law's.
    if !scene.is_calm() && !plan.as_ref().is_ok_and(|p| p.stop.is_none()) {
        return Ok(Vec::new());
    }
    let plan = plan.unwrap();
    prop_assert!(plan.stop.is_none(), "{:?}", plan.stop);
    let after = after_plan(git, forge, &rows, &plan).unwrap();
    if c.ahead && c.base != Base::OnOrigin {
        match there.or(git.worktree_of("test").unwrap()) {
            Some(there) => adds(&there, "own"),
            None => {
                sh(work, &["checkout", "-q", "test"]);
                adds(work, "own");
                sh(work, &["checkout", "-q", "-"]);
            }
        }
    }
    let was = (at("main"), follows(c).map(|_| at("test")));
    scene.now(When::BeforePress);
    let (ran, before, synced) = scene.during(|| {
        let ran = merge::run(git, forge, &plan).unwrap();
        scene.now(When::BeforeClean);
        let before = scene.before();
        let synced = merge::sync_after(git, forge, &ran, &after.agreed).unwrap();
        (ran, before, synced)
    });
    if !scene.is_calm() {
        return Ok(scene.judge(&before, (&synced, false), &again));
    }

    let told = synced.lines();
    prop_assert!(!ran.is_partial() && !synced.is_partial(), "{told:?}");
    prop_assert_eq!(&at("main"), &was.0, "trunk moved: {:?}", told);
    prop_assert!(!told.iter().any(|l| l.starts_with("main ")), "{told:?}");
    let says = synced.left.iter().filter(|l| l.branch == "test").count();
    match follows(c) {
        None => prop_assert!(!git.branch_exists("test") && says == 0, "{told:?}"),
        Some(true) => {
            prop_assert_eq!(at("test"), sh(origin, &["rev-parse", "test"]), "{:?}", told);
            prop_assert_eq!(says, 0, "{:?}", told);
        }
        Some(false) => {
            prop_assert_eq!(Some(at("test")), was.1, "{:?}", told);
            prop_assert_eq!(says, 1, "{:?}", told);
        }
    }
    Ok(scene.judge(&before, (&synced, false), &again))
}

fn case() -> impl Strategy<Value = Case> {
    let base =
        prop_oneof![Just(Base::OnOrigin), Just(Base::Here), Just(Base::CheckedOut), Just(Base::InWorktree)];
    (base, any::<[bool; 3]>()).prop_map(|(base, [ahead, in_the_way, main_held])| Case {
        base,
        ahead,
        in_the_way,
        main_held,
    })
}

fn cases() -> BoxedStrategy<(Case, Cast)> {
    (case(), cast()).boxed()
}

/// `just others`.
#[test]
fn others_around_a_merge_into_a_base() {
    campaign(cases, |(c, others)| check(c, &others));
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]
    #[test]
    fn a_base_follows_what_merged_into_it_and_trunk_stays((c, others) in cases()) {
        holds(check(c, &others))?;
    }
}
