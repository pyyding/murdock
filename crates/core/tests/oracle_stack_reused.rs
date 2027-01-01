//! Law: where mine merged and its name on origin was given to somebody's new branch, that is said on every door before
//! anything of mine meets it: nothing I press puts a commit of mine on theirs, takes one of theirs off origin, or puts
//! theirs under mine here, before a person picked, and my row says it. A new name for mine leaves theirs as it is and
//! keeps every commit of mine that was never sent. A branch that is not another is never called one.
//!
//! Source: `docs/stacking-model.md` decision 39, 2026-12-31.
//! Domain: low of one or two commits on main, pushed with a pull request of mine, and none to two commits never sent.
//! It lands squashed, commit by commit, by a merge or as it is, is deleted there, and a teammate pushes low again,
//! cut from before or after that, with one or two commits; fetched here or not, with a sync before that, after it, or
//! both. Beside it what looks alike: more on top of mine, mine rewritten there, or mine landed and pushed on from
//! where it ended.
//! Held apart: mine landed with a commit of somebody's that was never here, which git alone cannot tell from work that
//! did not land; mine on trunk as it is, and pushed on from where it ended.
//! Reference: the case was made so; each commit is a file of its own, so the trees say whose is where.
//! Production path: `stack::{pull_remote, push_branch_with, restack_seen, sync, rename::{plan, run}, reused::known}`
//! and `plan::{pull, push_stack}`.
//! Prove it rejects: `the_doors_take_theirs_in_where_nothing_says_that_it_is_another`.

mod oracle;
mod support;

use std::path::PathBuf;

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::{Store, Unpicked, Word, plan, pull_remote, rename, reused, sync, track, word_in};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Lands {
    Squashed,
    EachCommit,
    ByMerge,
    /// Trunk goes on from it.
    AsItIs,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum There {
    /// Deleted, and somebody's new work since: `after` the merge or cut from before it.
    Another { after: bool },
    /// Not merged: somebody puts more on it.
    More,
    /// Not merged: somebody puts other commits in place of mine.
    Rewritten,
    /// Merged, and somebody goes on from where it ended, with trunk merged into it first or not.
    GoesOn { with_trunk: bool },
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    own: usize,
    unsent: usize,
    theirs: usize,
    lands: Lands,
    there: There,
    fetched: bool,
    /// Whether I sync between the merge and their push, and after that.
    synced: [bool; 2],
    /// Whether the rename stopped once before, with the branch called so and nothing else done.
    halfway: bool,
}

fn case() -> impl Strategy<Value = Case> {
    let there = prop_oneof![
        5 => any::<bool>().prop_map(|after| There::Another { after }),
        1 => Just(There::More),
        1 => Just(There::Rewritten),
        2 => any::<bool>().prop_map(|with_trunk| There::GoesOn { with_trunk }),
    ];
    let lands = prop::sample::select(vec![Lands::Squashed, Lands::EachCommit, Lands::ByMerge, Lands::AsItIs]);
    let host = prop::sample::select(ProviderKind::ALL.to_vec());
    (host, 1..=2usize, 0..=2usize, 1..=2usize, lands, there, any::<bool>(), any::<[bool; 2]>(), any::<bool>())
        .prop_map(|(host, own, unsent, theirs, lands, there, fetched, synced, halfway)| Case {
            host,
            own,
            unsent,
            theirs,
            // Nothing tells work on it from work on trunk then.
            lands: if matches!(there, There::GoesOn { .. }) && lands == Lands::AsItIs {
                Lands::ByMerge
            } else {
                lands
            },
            there,
            fetched,
            // One with nothing left to send goes with that sync.
            synced: if unsent > 0 && matches!(there, There::Another { .. }) { synced } else { [false; 2] },
            halfway,
        })
}

struct World {
    _t: tempfile::TempDir,
    work: PathBuf,
    origin: PathBuf,
    git: Recording,
    forge: FakeForge,
}

const MATE: [&str; 4] = ["-c", "user.name=Mate", "-c", "user.email=mate@example.com"];

fn made(c: &Case) -> World {
    let (t, work, git) = repo();
    let forge = FakeForge::new(c.host);
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "-b", "low"]);
    (0..c.own).for_each(|n| adds(&work, &format!("own-{n}")));
    track(&git, "low", "main").unwrap();
    push_branch(&git, "low").unwrap();
    let pr = forge.create_pr(&opens("low", "main")).unwrap();
    forge.set_source_commit("low", &sh(&work, &["rev-parse", "low"]));
    sync(&git, &forge).unwrap();
    (0..c.unsent).for_each(|n| adds(&work, &format!("unsent-{n}")));
    let origin = work.with_file_name("origin.git");
    let mate = clone_at(&origin, "mate", "main");
    let does = |args: &[&str]| sh(&mate, &[&MATE[..], args].concat());
    let from = does(&["rev-parse", "HEAD"]);
    if c.lands == Lands::AsItIs && matches!(c.there, There::Another { .. }) {
        does(&["merge", "-q", "--ff-only", "origin/low"]);
    }
    if c.lands != Lands::AsItIs || c.fetched {
        adds(&mate, "elsewhere");
    }
    if matches!(c.there, There::Another { .. } | There::GoesOn { .. }) {
        match c.lands {
            Lands::Squashed => {
                does(&["merge", "-q", "--squash", "origin/low"]);
                does(&["commit", "-q", "-m", &format!("low (#{})", pr.id)]);
            }
            Lands::EachCommit => drop(does(&["cherry-pick", "HEAD..origin/low"])),
            Lands::AsItIs => {}
            Lands::ByMerge => drop(does(&["merge", "-q", "--no-ff", "-m", "Merge low", "origin/low"])),
        }
        forge.set_state("low", PrState::Merged);
    }
    does(&["push", "-q", "origin", "main"]);
    if c.synced[0] {
        does(&["push", "-q", "origin", ":low"]);
        sync(&git, &forge).unwrap();
    }
    let at = match c.there {
        There::Another { after: true } => "main".to_string(),
        There::Another { after: false } => from,
        There::More | There::GoesOn { .. } => "origin/low".into(),
        There::Rewritten => format!("origin/low~{}", c.own),
    };
    does(&["checkout", "-q", "-B", "low", &at]);
    if c.there == (There::GoesOn { with_trunk: true }) {
        does(&["merge", "-q", "--no-ff", "-m", "with trunk", "main"]);
    }
    if c.there == There::Rewritten {
        does(&["commit", "-q", "--allow-empty", "-m", "in place of it"]);
    }
    (0..c.theirs).for_each(|n| {
        stage(&mate, &format!("theirs-{n}"), "theirs");
        does(&["commit", "-q", "-m", &format!("theirs-{n}")]);
    });
    does(&["push", "-q", "-f", "origin", "low"]);
    if c.fetched {
        sh(&work, &["fetch", "-q", "--prune"]);
    }
    if c.synced[1] {
        sync(&git, &forge).unwrap();
    }
    World { _t: t, work, origin, git, forge }
}

impl World {
    fn files(&self, at: &std::path::Path, rev: &str, of: &str) -> usize {
        sh(at, &["ls-tree", "--name-only", rev]).lines().filter(|f| f.starts_with(of)).count()
    }

    /// Where low is, here and there.
    fn stands(&self) -> [String; 2] {
        [sh(&self.work, &["rev-parse", "low"]), sh(&self.origin, &["rev-parse", "low"])]
    }
}

fn holds(c: &Case) -> Result<(), TestCaseError> {
    let w = made(c);
    let (git, forge) = (&w.git, &w.forge);
    let is_another = matches!(c.there, There::Another { .. });
    let was = w.stands();
    let push = plan::push_stack(git, forge, "low");
    let pushed = push_branch(git, "low");
    if !is_another {
        let said = pushed.err().map(|e| format!("{e:#}")).unwrap_or_default();
        prop_assert!(!said.contains("another branch"), "{said}");
        reused::hear(git, "low").unwrap();
        prop_assert_eq!(reused::known(git, "low").unwrap(), None);
        return Ok(());
    }
    let names = |said: &str| said.contains("another branch now, by Mate") && said.contains(" rename low NEW");
    let told = format!("{:#}", pushed.unwrap_err());
    // With nothing of mine left to meet it an ordinary word will do.
    prop_assert!(names(&told) || c.unsent == 0, "{told}");
    let planned = match push {
        Ok(plan) => plan.blocked.unwrap_or_default(),
        Err(e) => format!("{e:#}"),
    };
    prop_assert!(names(&planned) || c.unsent == 0, "{planned}");
    if let Err(e) = restack(git, "low") {
        let said = format!("{e:#}");
        prop_assert!(said.contains("another branch"), "{said}");
    }
    prop_assert_eq!(&w.stands(), &was, "a push and a restack leave both");

    let mine = c.unsent;
    let pulled = pull_remote(git, "low");
    let known = reused::known(git, "low").unwrap();
    if mine == 0 {
        // Nothing here is lost: all of it landed.
        pulled.unwrap();
        prop_assert_eq!(w.stands(), [was[1].clone(), was[1].clone()]);
        return Ok(());
    }
    prop_assert!(pulled.unwrap_err().is::<Unpicked>());
    prop_assert_eq!(&w.stands(), &was, "a pull nobody picked for leaves both");
    let shown = plan::pull(git, forge, "low").unwrap();
    prop_assert!(shown.blocked.is_some() && shown.keeps.is_some_and(|k| k.renames && k.take.is_none()));
    let known = known.expect("it was heard of");
    let subjects: Vec<_> = known.mine.iter().rev().map(|c| c.message.subject.clone()).collect();
    prop_assert_eq!(subjects, (0..mine).map(|n| format!("unsent-{n}")).collect::<Vec<_>>());
    prop_assert_eq!((known.by.as_str(), known.pr), ("Mate", Some(1)));

    let row = row(git, forge, "low").unwrap();
    prop_assert!(row.says().contains("another low on origin now, by Mate"), "{}", row.says());
    prop_assert_eq!(word_in(&[row], 0), Word::Pull);

    if c.halfway {
        sh(&w.work, &["branch", "-m", "low", "mine"]);
    }
    let plan = rename::plan(git, Some(forge), "low", "mine").unwrap();
    prop_assert!(!plan.reaches_host(), "{:?}", plan.steps());
    rename::run(git, Some(forge), &plan, false).unwrap();
    prop_assert_eq!(sh(&w.work, &["rev-parse", "mine"]), was[0].clone());
    prop_assert_eq!(sh(&w.origin, &["rev-parse", "low"]), was[1].clone());
    prop_assert!(!git.follows_its_own("mine") && !git_ok(&w.work, &["config", "branch.mine.merge"]));
    let t = Store::load(git).unwrap().get("mine").cloned().unwrap();
    prop_assert_eq!((t.upstream, t.on_host, t.pushed.len()), (None, None, 0));
    sync(git, forge).unwrap();
    prop_assert_eq!(w.files(&w.work, "mine", "unsent"), mine);
    prop_assert_eq!(w.files(&w.work, "mine", "theirs"), 0);
    prop_assert_eq!(sh(&w.origin, &["rev-parse", "low"]), was[1].clone());
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn a_name_used_again_is_said_before_mine_meets_theirs(c in case()) {
        holds(&c)?;
    }
}

/// Without the record of what origin had, nothing tells the two apart, and a pull puts mine on theirs.
#[test]
fn the_doors_take_theirs_in_where_nothing_says_that_it_is_another() {
    let c = Case {
        host: ProviderKind::GitHub,
        own: 1,
        unsent: 1,
        theirs: 1,
        lands: Lands::Squashed,
        there: There::Another { after: true },
        fetched: true,
        synced: [false; 2],
        halfway: false,
    };
    holds(&c).unwrap();
    let w = made(&c);
    let was = w.stands();
    let mut store = Store::load(&w.git).unwrap();
    store.branches.get_mut("low").unwrap().upstream = None;
    store.save(&w.git, "forget").unwrap();
    pull_remote(&w.git, "low").unwrap();
    assert_ne!(w.stands(), was);
    assert_eq!((w.files(&w.work, "low", "theirs"), w.files(&w.work, "low", "unsent")), (1, 1));
}
