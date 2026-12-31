//! Law: no worktree folder goes, and nothing in it changes, but where a person ticked or named it: not by a merge, nor
//! by whatever runs after it. The branch that it has open stays with it. A ticked one goes with a merge where it is
//! clean, and its branch too, unless that is kept.
//!
//! Source: the owner, 2026-12-30, "im having t3 code manage worktrees"; `docs/stack-merge.md`.
//! Domain: a line of one to three with one on top, on the three hosts, each branch maybe in a worktree, clean, with a
//! file git ignores, or with work nobody committed; merged as a stack or by its bottom alone, the worktrees ticked or
//! not, the branches kept or not; up to five runs after it, of every operation, on any of the branches.
//! Held apart: a merge that stops or is not answered, as `oracle_stack_kept.rs`; others about (`world/judge.rs`).
//! Reference: the folders, their files and git's own list of worktrees.
//! Production path: `merge::{plan_as, run, one, sync_after}`, `after_merge` and each operation the window has.
//! Prove it rejects: `the_delete_that_names_it_takes_the_folder`.

mod oracle;
mod support;
mod world;

use std::collections::BTreeMap;
use std::path::PathBuf;

use murdock_core::config::Commits;
use murdock_core::forge::{Forge, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::stack::effect::{Effect, There, after_merge, after_plan};
use murdock_core::stack::{
    self, branch_status, clean_up, clean_up_shown, cleanup, merge, residue, sync, tidy,
};
use proptest::prelude::*;
use support::*;
use world::World;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tree {
    Clean,
    Ignored,
    Work,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Then {
    Sync,
    Tidy,
    CleanUp,
    /// What a stale window asks for, with no worktree named.
    CleanUpNamed,
    /// What the window has ticked as it opens.
    CleanUpShown,
    Restack(usize),
    Push(usize),
    Fold(usize),
    Decline(usize),
    Untrack(usize),
    SyncPr(usize),
    Switch(usize),
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    n: usize,
    stack: bool,
    keep: bool,
    ticked: bool,
    trees: Vec<Option<Tree>>,
    then: Vec<Then>,
}

fn then() -> impl Strategy<Value = Then> {
    let i = || 0..4usize;
    prop_oneof![
        2 => Just(Then::Sync),
        2 => Just(Then::Tidy),
        2 => Just(Then::CleanUp),
        1 => Just(Then::CleanUpNamed),
        2 => Just(Then::CleanUpShown),
        1 => i().prop_map(Then::Restack),
        1 => i().prop_map(Then::Push),
        1 => i().prop_map(Then::Fold),
        1 => i().prop_map(Then::Decline),
        1 => i().prop_map(Then::Untrack),
        1 => i().prop_map(Then::SyncPr),
        1 => i().prop_map(Then::Switch),
    ]
}

fn case() -> impl Strategy<Value = Case> {
    let tree = prop::sample::select(vec![Tree::Clean, Tree::Clean, Tree::Ignored, Tree::Work]);
    let trees = prop::collection::vec(prop::option::weighted(0.6, tree), 4);
    let host = prop::sample::select(ProviderKind::ALL.to_vec());
    let then = prop::collection::vec(then(), 0..=5);
    (host, 1..=3usize, any::<bool>(), any::<bool>(), any::<bool>(), trees, then).prop_map(
        |(host, n, stack, keep, ticked, trees, then)| Case { host, n, stack, keep, ticked, trees, then },
    )
}

/// The files of a folder by name, without git's own.
type Files = BTreeMap<String, String>;

struct Run {
    w: World,
    names: Vec<String>,
    landed: Vec<String>,
    /// By branch: its folder, how it was, and what was in it.
    trees: BTreeMap<String, (PathBuf, Tree, Files)>,
    notes: Vec<String>,
    effects: Vec<Effect>,
    said: Vec<String>,
}

fn files(at: &PathBuf) -> Files {
    let all = std::fs::read_dir(at).into_iter().flatten().flatten();
    let all = all.filter(|e| e.file_name() != ".git");
    all.map(|e| {
        (e.file_name().to_string_lossy().into(), std::fs::read_to_string(e.path()).unwrap_or_default())
    })
    .collect()
}

fn merged(c: &Case) -> Run {
    own_home_that_waits_for_no_build();
    let w = World::new(c.host);
    w.forge.set_strategies(&[MergeStrategy::Squash]);
    let names = w.line(&["b0", "b1", "b2", "over"][3 - c.n..], &[]);
    let (git, forge) = (&w.git, &*w.forge);
    std::fs::write(git.git_common_dir().join("info/exclude"), "built.txt\n").unwrap();
    let mut trees = BTreeMap::new();
    for (b, tree) in names.iter().zip(&c.trees) {
        let Some(tree) = tree else { continue };
        let at = w.work.with_file_name(format!("tree-{b}"));
        sh(&w.work, &["worktree", "add", "-q", at.to_str().unwrap(), b]);
        match tree {
            Tree::Clean => {}
            Tree::Ignored => std::fs::write(at.join("built.txt"), "built\n").unwrap(),
            Tree::Work => std::fs::write(at.join("mine.txt"), "mine\n").unwrap(),
        }
        trees.insert(b.clone(), (at.clone(), *tree, files(&at)));
    }
    let lands = if c.stack { c.n } else { 1 };
    let held: Vec<PathBuf> = names[..lands].iter().filter_map(|b| Some(trees.get(b)?.0.clone())).collect();
    let goes = if c.ticked { held } else { Vec::new() };
    let rows = infos(git, forge);
    let (after, ran) = if c.stack {
        let plan = merge::plan_as(git, forge, &rows, &names[lands - 1], Commits::One).unwrap();
        let plan = merge::Plan { keep: c.keep, trees: goes, ..plan };
        let after = after_plan(git, forge, &rows, &plan).unwrap();
        (after, merge::run_as(git, forge, &plan, false).unwrap())
    } else {
        let open = forge.list_open_prs().unwrap();
        let there = if c.keep { There::Kept } else { There::Goes };
        let landed = [names[0].as_str()];
        let after =
            after_merge((git, forge, there), &open, &rows, &landed, MergeStrategy::Squash, &goes).unwrap();
        let pr = forge.pr(&names[0]);
        let req = MergeRequest {
            strategy: MergeStrategy::Squash,
            head: pr.source_commit.clone(),
            close_source_branch: !c.keep,
            kept: c.keep,
            ..Default::default()
        };
        merge::one(Some(git), forge, (pr.id, "main"), &req, None, false).one().unwrap();
        (after, murdock_core::flow::Report::ok(Vec::new()))
    };
    let synced = merge::sync_after(git, forge, &ran, &after.agreed).unwrap();
    let said = synced.left.iter().map(|l| l.says.clone()).collect();
    let landed: Vec<String> =
        names.iter().filter(|b| forge.pr(b).state == PrState::Merged).cloned().collect();
    assert_eq!(landed.len(), lands, "{ran:?}");
    Run { w, names, landed, trees, notes: after.notes, effects: after.effects, said }
}

fn runs(r: &Run, then: Then) -> anyhow::Result<()> {
    let (git, forge) = (&r.w.git, &*r.w.forge);
    let name = |i: usize| r.names[i % r.names.len()].as_str();
    let finished = || {
        let rows = infos(git, forge);
        residue(&rows, branch_status(git, forge).ok().as_ref()).goes
    };
    match then {
        Then::Sync => sync(git, forge).map(drop),
        Then::Tidy => tidy(git, forge).map(drop),
        Then::CleanUp => clean_up(git, forge, &finished()).map(drop),
        Then::CleanUpNamed => clean_up(git, forge, &r.landed).map(drop),
        Then::CleanUpShown => {
            let all = cleanup::survey(git, forge, &finished(), Vec::new())?;
            clean_up_shown(git, forge, &all.shown(&|g| g.why.picked())).map(drop)
        }
        Then::Restack(i) => restack(git, name(i)).map(drop),
        Then::Push(i) => push_branch(git, name(i)).map(drop),
        Then::Fold(i) => {
            let plan = stack::fold::plan(git, forge, name(i))?;
            stack::fold::run(git, forge, &plan, None).map(drop)
        }
        Then::Decline(i) => forge.decline(forge.pr(name(i)).id, None).map(drop),
        Then::Untrack(i) => stack::untrack(git, name(i)),
        Then::SyncPr(i) => {
            stack::sync_pr(git, forge, name(i), murdock_core::config::SyncHow::Rebase, &pin_of(git, name(i)))
                .map(drop)
        }
        Then::Switch(i) => stack::hop::go(git, name(i)),
    }
}

/// Those whose folder is as it was, and that git still knows of as open on their branch.
fn stands(r: &Run, b: &str) -> Result<(), TestCaseError> {
    let (at, _, was) = &r.trees[b];
    let now = files(at);
    prop_assert!(was.keys().all(|f| now.contains_key(f)), "{}: {:?} is now {:?}", b, was.keys(), now.keys());
    let mine = |all: &Files| (all.get("mine.txt").cloned(), all.get("built.txt").cloned());
    prop_assert_eq!(mine(was), mine(&now), "{}", b);
    prop_assert_eq!(sh(at, &["symbolic-ref", "--short", "HEAD"]), b, "what it has open");
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 32, ..oracle::config() })]

    #[test]
    fn no_worktree_goes_unless_it_was_ticked(c in case()) {
        let r = merged(&c);
        let ticked = |b: &String| c.ticked && r.landed.contains(b) && r.trees[b].1 != Tree::Work;
        let here = tips(&r.w.work);
        for (b, (at, tree, _)) in &r.trees {
            let will = r.effects.iter().any(|e| matches!(e, Effect::RemoveWorktree { branch, .. } if branch == b));
            prop_assert_eq!(will, ticked(b), "the plan names each folder that goes: {:?}", r.effects);
            if ticked(b) {
                prop_assert!(!at.exists(), "{b} was ticked: {:?}", r.said);
                prop_assert_eq!(here.contains_key(b), c.keep, "its branch");
                let told = r.notes.iter().any(|n| n.contains("built.txt"));
                prop_assert!(told || *tree != Tree::Ignored, "what git ignores in it is named: {:?}", r.notes);
                continue;
            }
            stands(&r, b)?;
            if r.landed.contains(b) && !c.keep {
                let says = format!("{b} stays here: it is open in a worktree");
                prop_assert!(r.notes.contains(&says), "before: {:?}", r.notes);
                prop_assert_eq!(r.said.iter().filter(|l| **l == says).count(), 1, "and after: {:?}", r.said);
            }
        }
        for b in &r.landed {
            let there = tips(&r.w.origin).contains_key(b);
            prop_assert_eq!(there, c.keep, "{} on origin goes by its own tick", b);
        }
        for (i, then) in c.then.iter().enumerate() {
            // What one of them refuses it refuses.
            let ran = runs(&r, *then);
            for b in r.trees.keys().filter(|b| !ticked(b)) {
                stands(&r, b).map_err(|e| TestCaseError::fail(format!("{e}, after {:?}: {ran:?}", &c.then[..=i])))?;
            }
        }
    }

    /// A sync says no more of it, and once the folder is gone, by whatever tool, a clean-up has it ticked.
    #[test]
    fn what_a_worktree_held_is_cleaned_up_once_that_is_gone(host in prop::sample::select(ProviderKind::ALL.to_vec())) {
        let trees = vec![Some(Tree::Clean), None, None, None];
        let r = merged(&Case { host, n: 1, stack: true, keep: false, ticked: false, trees, then: Vec::new() });
        let (git, forge, b) = (&r.w.git, &*r.w.forge, &r.names[0]);
        for ran in [sync(git, forge).unwrap(), tidy(git, forge).unwrap()] {
            prop_assert!(ran.left.is_empty(), "nothing nags: {:?}", ran.left);
        }
        let offered = || {
            let goes = residue(&infos(git, forge), branch_status(git, forge).ok().as_ref()).goes;
            cleanup::survey(git, forge, &goes, Vec::new()).unwrap()
        };
        let all = offered();
        prop_assert_eq!(all.goes.iter().map(|g| (&g.branch, g.why)).collect::<Vec<_>>(), [(b, cleanup::Why::InWorktree)]);
        prop_assert!(!all.goes[0].why.picked());
        prop_assert!(all.beside(&all.goes[0])[0].starts_with("Its worktree at"), "it says that the folder goes too");
        sh(&r.w.work, &["worktree", "remove", r.trees[b].0.to_str().unwrap()]);
        sync(git, forge).unwrap();
        prop_assert!(git.branch_exists(b), "no sync takes it");
        let all = offered();
        prop_assert!(all.goes[0].why == cleanup::Why::Merged && all.goes[0].why.picked());
        clean_up_shown(git, forge, &all.shown(&|g| g.why.picked())).unwrap();
        prop_assert!(!git.branch_exists(b));
    }
}

fn one(tree: Tree) -> Run {
    let trees = vec![Some(tree), None, None, None];
    let host = ProviderKind::Bitbucket;
    merged(&Case { host, n: 1, stack: true, keep: false, ticked: false, trees, then: Vec::new() })
}

#[test]
fn the_delete_that_names_it_takes_the_folder() {
    let r = one(Tree::Clean);
    let (git, forge, b) = (&r.w.git, &*r.w.forge, &r.names[0]);
    let plan = stack::plan::delete(git, forge, b).unwrap();
    assert!(plan.steps[0].contains("tree-b2"), "{:?}", plan.steps);
    deletes_here(git, forge, b).unwrap();
    assert!(stands(&r, b).is_err());
}

/// Of two clean-ups, the one shown before a worktree took the branch leaves both.
#[test]
fn a_worktree_that_came_since_was_not_named() {
    let r = one(Tree::Clean);
    let (git, forge, b, at) = (&r.w.git, &*r.w.forge, &r.names[0], &r.trees[&r.names[0]].0);
    sh(&r.w.work, &["worktree", "remove", at.to_str().unwrap()]);
    let all = cleanup::survey(git, forge, std::slice::from_ref(b), Vec::new()).unwrap();
    let shown = all.shown(&|_| true);
    sh(&r.w.work, &["worktree", "add", "-q", at.to_str().unwrap(), b]);
    let ran = clean_up_shown(git, forge, &shown).unwrap();
    assert!(ran.left[0].says.contains("since you looked"), "{ran:?}");
    stands(&r, b).unwrap();
}
