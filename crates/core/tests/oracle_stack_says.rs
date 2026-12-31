//! Law: what a merge says beforehand of a stack where some merged before it is what becomes of that stack: which branches
//! are deleted, restacked and pointed elsewhere, and which stay as their work never reached trunk. It stops at none that
//! was not named.
//!
//! Source: `docs/stack-merge.md`, "What the plan says is what comes".
//! Domain: a chain of two to four, some of it merged from the bottom up, each into trunk or into the one under it once
//! that had merged; the host names the commit it ended on or not; I made a commit since or not; origin has the branch,
//! deleted it, or has somebody else's of that name. Then the next of the chain merges, or a branch beside it.
//! Held apart: why one with a commit since stays, which is a draft again: the sync alone says it; a deletion on origin that no fetch from here heard of, beside a commit made since: the plan cannot know.
//! Reference: the branches here and the destinations at the host, before and after.
//! Production path: `merge::{plan_as, run_as, sync_after}` and `effect::after_plan`, the host moving the refs of a real
//! remote.
//! Prove it rejects: it said "Delete mid" and "Restack and push #3" where the sync then kept `mid`, and #3 with it.

mod oracle;
mod support;

use std::collections::BTreeSet;

use murdock_core::config::Commits;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{MergeStrategy, PrState, ProviderKind};
use murdock_core::stack::effect::{Effect, after_plan};
use murdock_core::stack::merge::{plan_as, run_as, sync_after};
use murdock_core::stack::track;
use proptest::prelude::*;
use support::*;

const CHAIN: [&str; 4] = ["low", "mid", "top", "peak"];

/// What origin has under that name now.
#[derive(Debug, Clone, Copy, PartialEq)]
enum There {
    Same,
    Gone,
    /// Somebody else's work.
    Another,
}

/// How one of the chain merged.
#[derive(Debug, Clone, Copy)]
struct Went {
    /// Into the one under it, which had merged by then.
    late: bool,
    /// The host names no commit it ended on.
    headless: bool,
    /// I made a commit on it here since.
    more: bool,
    there: There,
}

#[derive(Debug, Clone)]
struct Case {
    went: Vec<Went>,
    open: usize,
    /// The host points the lowest open one at trunk.
    to_main: bool,
    /// The lowest open one merges, and not the one beside the chain.
    next: bool,
    /// A fetch from here took away the refs of what is gone there.
    heard: bool,
}

fn case() -> impl Strategy<Value = Case> {
    let there = prop::sample::select(vec![There::Same, There::Gone, There::Gone, There::Another]);
    let one = (any::<bool>(), prop::bool::weighted(0.2), prop::bool::weighted(0.3), there);
    let went = one.prop_map(|(late, headless, more, there)| Went { late, headless, more, there });
    (prop::collection::vec(went, 1..4), 0..3usize, any::<bool>(), any::<bool>()).prop_map(
        |(went, open, to_main, next)| {
            let open = open.min(CHAIN.len() - went.len());
            Case { went, open, to_main, next: next && open > 0, heard: true }
        },
    )
}

/// A branch, where it was here, and where its pull request went.
type Was = (&'static str, Option<String>, String);

/// How many branches stay as they went into one that had merged. None where the merge that was asked for cannot be planned.
fn says_what_it_does(c: &Case) -> Result<Option<usize>, TestCaseError> {
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.set_strategies(&[MergeStrategy::Squash]);
    let chain = &CHAIN[..c.went.len() + c.open];
    let under = |n: usize| if n == 0 { "main" } else { CHAIN[n - 1] };
    for (b, on) in chain.iter().enumerate().map(|(n, b)| (*b, under(n))).chain([("one", "main")]) {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        adds(&work, b);
        track(&git, b, on).unwrap();
    }
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    forge.moves_refs(&origin);
    let has = |of: &str| sh(&origin, &["rev-parse", of]);
    for (n, went) in c.went.iter().enumerate() {
        let b = CHAIN[n];
        if went.late && n > 0 {
            let on = under(n);
            let made = ["commit-tree", &format!("{b}^{{tree}}"), "-p", on, "-p", b, "-m", "Merged it"];
            forge.set_merge_commit(b, &sh(&origin, &made));
            forge.set_source_commit(b, &has(b));
            forge.set_state(b, PrState::Merged);
        } else {
            merges(&origin, &forge, b);
            forge.set_merge_commit(b, &has("main"));
        }
        if went.headless {
            forge.set_source_commit(b, "");
        }
    }
    for (b, went) in CHAIN.iter().zip(&c.went) {
        match went.there {
            There::Same => {}
            There::Gone => drop(sh(&origin, &["update-ref", "-d", &format!("refs/heads/{b}")])),
            There::Another => {
                sh(&origin, &["update-ref", &format!("refs/heads/{b}"), "one~1"]);
                mates_commit(&origin, b, "Theirs", &CARLA);
            }
        }
        if went.more {
            sh(&work, &["checkout", "-q", b]);
            adds(&work, &format!("mine on {b}"));
        }
    }
    let next = chain.get(c.went.len());
    if let Some(next) = next.filter(|_| c.to_main) {
        forge.set_destination(next, "main");
    }
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["fetch", "-q", if c.heard { "--prune" } else { "--no-prune" }, "origin"]);

    let lands = next.filter(|_| c.next).map_or("one", |b| *b);
    let rows = infos(&git, &forge);
    let p = plan_as(&git, &forge, &rows, lands, Commits::One).unwrap();
    if p.steps.is_empty() {
        prop_assert!(c.next, "{:?}", p);
        return Ok(None);
    }
    let after = after_plan(&git, &forge, &rows, &p).unwrap();
    let said = |of: fn(&Effect) -> Option<&String>| -> BTreeSet<String> {
        after.effects.iter().filter_map(of).filter(|b| *b != lands).cloned().collect()
    };
    let deletes = said(|e| if let Effect::Delete { branch } = e { Some(branch) } else { None });
    let restacks = said(|e| if let Effect::Restack { branch, .. } = e { Some(branch) } else { None });
    let retargets = said(|e| if let Effect::Retarget { branch, .. } = e { Some(branch) } else { None });

    let at = |b: &str| git.rev_parse(b).ok();
    let goes_to = |b: &str| forge.pr(b).destination_branch;
    let all = chain.iter().copied().chain(["one"]).filter(|b| *b != lands);
    let was: Vec<Was> = all.map(|b| (b, at(b), goes_to(b))).collect();
    let ran = run_as(&git, &forge, &p, false).unwrap();
    let synced = sync_after(&git, &forge, &ran, &after.agreed).unwrap();
    let both = format!("{lands} merges\nsaid {after:#?}\ndid {synced:#?}");
    let which = |is: &dyn Fn(&Was) -> bool| -> BTreeSet<String> {
        was.iter().filter(|one| is(one)).map(|(b, ..)| b.to_string()).collect()
    };
    prop_assert_eq!(deletes, which(&|(b, ..)| at(b).is_none()), "deleted: {}", both);
    prop_assert_eq!(restacks, which(&|(b, was, _)| at(b).is_some() && at(b) != *was), "restacked: {}", both);
    prop_assert_eq!(retargets, which(&|(b, _, was)| goes_to(b) != *was), "pointed elsewhere: {}", both);
    if let Some(at) = synced.stopped.as_ref().and_then(|s| s.at.as_ref()) {
        prop_assert!(after.notes.iter().any(|n| n.contains(at)), "it stops at {}: {}", at, both);
    }
    let mut stay = 0;
    for (n, b) in chain.iter().enumerate().skip(1) {
        let says = format!("{} merged without {b}", under(n));
        let planned = after.notes.iter().any(|l| l.contains(&says));
        let told = synced.told().contains(&says);
        let draft = c.went.get(n).is_some_and(|w| w.more);
        prop_assert!(planned == told || draft && told, "why {} stays: {}", b, both);
        prop_assert!(!planned || at(b).is_some(), "{} stays: {}", b, both);
        stay += usize::from(planned);
    }
    Ok(Some(stay))
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]
    #[test]
    fn what_a_merge_says_of_a_stack_that_merged_in_part_is_what_comes(c in case()) {
        says_what_it_does(&c)?;
    }
}

/// `mid` went into `low` after that had merged, so its work never reached trunk.
#[test]
fn one_that_merged_too_late_is_said_to_stay() {
    let low = Went { late: false, headless: false, more: false, there: There::Gone };
    for (there, heard) in [(There::Gone, true), (There::Gone, false), (There::Another, true)] {
        for to_main in [false, true] {
            let mid = Went { late: true, there, ..low };
            let c = Case { went: vec![low, mid], open: 1, to_main, next: false, heard };
            assert_eq!(says_what_it_does(&c).unwrap(), Some(1), "{c:?}");
        }
    }
}
