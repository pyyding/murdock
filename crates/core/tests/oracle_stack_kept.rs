//! Law: a branch that a person kept as it merged stays, here and on the host, whatever runs after it: syncs, clean-ups, a
//! refresh. What sat on it goes onto its base as it always did, and it goes by hand, or with the next pull request of
//! that name that merges and is not kept (`stack::Store::keeps`).
//!
//! Source: the owner, 2026-12-30, "we should give control to user for dat"; `docs/stack-merge.md`.
//! Domain: a line of one to three with one on top, on the three hosts, merged as a stack or by its bottom alone, in each
//! way; the merge done at once, refused, or made and never answered; a GitHub repository that deletes what merged by
//! itself; up to four runs after it, in any order. Others about and old clutter: `oracle_stack_merge.rs`.
//! Reference: the names that merged, and what the case says of the host.
//! Production path: `merge::{plan_as, run, one, sync_after}`, `sync`, `tidy`, `clean_up`, `residue`, `delete_branch`, the
//! host moving the refs of a real remote.
//! Prove it rejects: `the_same_run_without_keeping_deletes_them`.

mod oracle;
mod support;
mod world;

use murdock_core::config::Commits;
use murdock_core::forge::{Build, BuildState, Forge, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::stack::effect::{Agreed, There, after_merge, after_plan};
use murdock_core::stack::{
    self, Store, branch_status, clean_up, delete_branch, merge, residue, submit_all, sync, sync_agreed, tidy,
    track,
};
use proptest::prelude::*;
use support::*;
use world::World;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Then {
    Sync,
    Tidy,
    CleanUp,
    /// The clean-up is asked for these by name, as a stale window would.
    CleanUpNamed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Answer {
    Done,
    /// Made, and the answer never came.
    Lost,
    Refused,
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    way: MergeStrategy,
    n: usize,
    /// As a stack, else the bottom alone.
    stack: bool,
    answer: Answer,
    itself: bool,
    then: Vec<Then>,
}

fn case() -> impl Strategy<Value = Case> {
    let way = [MergeStrategy::Squash, MergeStrategy::MergeCommit, MergeStrategy::FastForward];
    let then = [Then::Sync, Then::Tidy, Then::CleanUp, Then::CleanUpNamed];
    (
        prop::sample::select(ProviderKind::ALL.to_vec()),
        prop::sample::select(way.to_vec()),
        1..=3usize,
        any::<bool>(),
        prop_oneof![4 => Just(Answer::Done), 1 => Just(Answer::Lost), 1 => Just(Answer::Refused)],
        prop::bool::weighted(0.3),
        prop::collection::vec(prop::sample::select(then.to_vec()), 0..=4),
    )
        .prop_map(|(host, way, n, stack, answer, itself, then)| Case {
            host,
            way,
            n,
            stack,
            answer,
            itself,
            then,
        })
}

/// The world after the merge, the names that merged, and what the plan said.
fn merged(c: &Case, keep: bool) -> (World, Vec<String>, String) {
    own_home_that_waits_for_no_build();
    let w = World::new(c.host);
    // A stack lands one commit each, or as it is.
    let way = if c.way == MergeStrategy::MergeCommit && c.stack { MergeStrategy::FastForward } else { c.way };
    w.forge.set_strategies(&[way]);
    let commits = if way == MergeStrategy::Squash { Commits::One } else { Commits::Every };
    if c.itself && c.host == ProviderKind::GitHub {
        w.forge.deletes_what_merges();
    }
    let names = w.line(&["b0", "b1", "b2", "over"][3 - c.n..], &[]);
    let (git, forge) = (&w.git, &*w.forge);
    let lands = if c.stack { c.n } else { 1 };
    match c.answer {
        Answer::Done => {}
        Answer::Lost => forge.refuse_next("merge", 1, "lost"),
        Answer::Refused => forge.refuse_next("merge", 1, "409 not now"),
    }
    let rows = infos(git, forge);
    let plan = merge::plan_as(git, forge, &rows, &names[lands - 1], commits).unwrap();
    let plan = merge::Plan { keep, ..plan };
    let there = if keep { There::Kept } else { There::Goes };
    let after = match c.stack {
        true => after_plan(git, forge, &rows, &plan),
        false => {
            let open = forge.list_open_prs().unwrap();
            after_merge((git, forge, there), &open, &rows, &[&names[0]], way, &[])
        }
    }
    .unwrap();
    let said = after.notes.join("\n");
    if c.stack {
        let ran = merge::run(git, forge, &plan).unwrap();
        merge::sync_after(git, forge, &ran, &after.agreed).unwrap();
    } else {
        let pr = forge.pr(&names[0]);
        let req = MergeRequest {
            strategy: way,
            head: pr.source_commit.clone(),
            close_source_branch: !keep,
            kept: keep,
            ..Default::default()
        };
        let agreed = Agreed::standing(git, forge, (!keep).then_some(pr.id)).unwrap();
        if merge::one(Some(git), forge, (pr.id, "main"), &req, None, false).one().is_ok() {
            stack::sync_after_merge(git, forge, &agreed, true).unwrap();
        }
    }
    let landed = |b: &&String| forge.pr(b).state == PrState::Merged;
    let landed: Vec<String> = names.iter().filter(landed).cloned().collect();
    (w, landed, said)
}

fn runs(w: &World, landed: &[String], then: Then) {
    let (git, forge) = (&w.git, &*w.forge);
    match then {
        Then::Sync => drop(sync(git, forge).unwrap()),
        Then::Tidy => drop(tidy(git, forge).unwrap()),
        Then::CleanUp => {
            let rows = infos(git, forge);
            let goes = residue(&rows, branch_status(git, forge).ok().as_ref()).goes;
            clean_up(git, forge, &goes).unwrap();
        }
        Then::CleanUpNamed => drop(clean_up(git, forge, landed).unwrap()),
    }
}

fn stays(c: &Case) -> Result<(), TestCaseError> {
    let (w, landed, said) = merged(c, true);
    let (git, forge) = (&w.git, &*w.forge);
    let there_too = !(c.itself && c.host == ProviderKind::GitHub);
    let all_stay = |when: &str| {
        let (here, there) = (tips(&w.work), tips(&w.origin));
        for b in &landed {
            prop_assert!(here.contains_key(b), "{b} is gone here, {when}");
            prop_assert_eq!(there.contains_key(b), there_too, "{} on the host, {}", b, when);
        }
        Ok(())
    };
    if c.answer == Answer::Refused {
        prop_assert!(landed.is_empty());
        prop_assert!(Store::load(git).unwrap().kept.is_empty(), "a refused merge keeps nothing");
        return Ok(());
    }
    prop_assert!(said.contains(" stay"), "the plan says that they stay: {said}");
    prop_assert_eq!(there_too, !said.contains("deletes"), "and what the host does by itself: {}", said);
    all_stay("after the merge")?;
    for (i, then) in c.then.iter().enumerate() {
        runs(&w, &landed, *then);
        all_stay(&format!("after {:?}", &c.then[..=i]))?;
    }
    let rows = infos(git, forge);
    let goes = residue(&rows, branch_status(git, forge).ok().as_ref()).goes;
    prop_assert!(!goes.iter().any(|b| landed.contains(b)), "a clean-up is offered for them: {goes:?}");
    // What sat on them went on as ever.
    sync(git, forge).unwrap();
    let next = forge.all_now().into_iter().find(|p| p.state == PrState::Open).unwrap();
    prop_assert_eq!(&next.destination_branch, "main");
    let store = Store::load(git).unwrap();
    prop_assert_eq!(&store.get(&next.source_branch).unwrap().parent, "main");
    // By hand it goes as any other, from this computer.
    let b = &landed[0];
    delete_branch(git, forge, b).unwrap();
    prop_assert!(!tips(&w.work).contains_key(b), "deleted by hand");
    prop_assert!(!Store::load(git).unwrap().kept.contains_key(b), "nothing is remembered of it");
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn a_kept_branch_stays_whatever_runs_after_it(c in case()) {
        stays(&c)?;
    }

    #[test]
    fn the_same_run_without_keeping_deletes_them(c in case()) {
        let (w, landed, _) = merged(&c, false);
        for then in [Then::Sync, Then::Sync] {
            runs(&w, &landed, then);
        }
        let (here, there) = (tips(&w.work), tips(&w.origin));
        prop_assert!(landed.iter().all(|b| !here.contains_key(b) && !there.contains_key(b)), "{landed:?}");
    }
}

/// Kept by one merge, a branch of that name goes with the next pull request of it that merges and is not kept.
#[test]
fn the_next_pull_request_of_the_name_is_a_new_start() {
    let done = Case {
        host: ProviderKind::Bitbucket,
        way: MergeStrategy::Squash,
        n: 1,
        stack: true,
        answer: Answer::Done,
        itself: false,
        then: Vec::new(),
    };
    for host in ProviderKind::ALL {
        let (w, landed, _) = merged(&Case { host, ..done.clone() }, true);
        let (git, forge, b) = (&w.git, &*w.forge, &landed[0]);
        sh(&w.work, &["checkout", "-q", b]);
        commit(&w.work, "more.txt", "more\n", "more");
        track(git, b, "main").unwrap();
        submit_all(git, forge, &asks_nobody(git)).unwrap();
        sh(&w.work, &["checkout", "-q", "main"]);
        let id =
            forge.all_now().iter().find(|p| p.state == PrState::Open && p.source_branch == *b).unwrap().id;
        assert!(!Store::load(git).unwrap().keeps(b, Some(id)));
        forge.set_source_commit(b, &sh(&w.work, &["rev-parse", b]));
        forge
            .merge(id, &MergeRequest { head: Some(sh(&w.work, &["rev-parse", b])), ..Default::default() })
            .unwrap();
        sync_agreed(git, forge, &[]).unwrap();
        assert!(!tips(&w.work).contains_key(b), "{host:?}");
    }
}

/// A merge the host makes once the builds pass is kept too, and one that was cancelled is not.
#[test]
fn a_merge_that_waits_for_the_builds_keeps_its_branch() {
    own_home();
    for cancels in [false, true] {
        let w = World::new(ProviderKind::GitLab);
        let names = w.line(&["b0"], &[]);
        let (git, forge, pr) = (&w.git, &*w.forge, w.forge.pr(&names[0]));
        let head = pr.source_commit.clone();
        let req =
            MergeRequest { head: head.clone(), kept: true, close_source_branch: false, ..Default::default() };
        forge.require("builds");
        let build = |state| forge.set_builds(pr.id, vec![Build::new("test", state)]);
        build(BuildState::Running);
        merge::schedule(Some(git), forge, (pr.id, "main"), &req, None).unwrap();
        assert!(Store::load(git).unwrap().keeps("b0", Some(pr.id)));
        if cancels {
            merge::cancel_schedule(Some(git), forge, pr.id).unwrap();
        }
        build(BuildState::Passed);
        // The host merges as it hears of that.
        if forge.get_pr(pr.id).unwrap().state == PrState::Open {
            forge
                .merge(pr.id, &MergeRequest { head, close_source_branch: false, ..Default::default() })
                .unwrap();
        }
        sync(git, forge).unwrap();
        assert_eq!(tips(&w.work).contains_key("b0"), !cancels, "cancelled: {cancels}");
    }
}

/// Asked again, refused, and still open to the first request: the host may land it yet, and what was kept stays kept,
/// for one pull request and for a stack.
#[test]
fn a_refusal_while_the_first_request_still_waits_leaves_it_kept() {
    own_home();
    for stack in [false, true] {
        let w = World::new(ProviderKind::Bitbucket);
        let names = w.line(&["b0"], &[]);
        let (git, forge, pr) = (&w.git, &*w.forge, w.forge.pr(&names[0]));
        let req = MergeRequest { head: pr.source_commit.clone(), kept: true, ..Default::default() };
        let mut plan = merge::plan(git, forge, &infos(git, forge), "b0").unwrap();
        plan.keep = true;
        let press = |again| match stack {
            true => drop(merge::run_as(git, forge, &plan, again).unwrap()),
            false => drop(merge::one(Some(git), forge, (pr.id, "main"), &req, None, again)),
        };
        forge.refuse_next("merge", 1, "timeout");
        press(false);
        let kept = || Store::load(git).unwrap().keeps("b0", Some(pr.id));
        assert!(kept(), "stack: {stack}");
        forge.refuse_next("merge", 1, "409 not now");
        press(true);
        assert!(kept(), "stack: {stack}, refused while the first still waits");
    }
}

/// What was kept here, after another clone of mine that was told nothing of it synced: whether each is still on origin
/// as it was, and still in that clone.
fn after_another_clone(host: ProviderKind) -> (bool, bool) {
    let case = Case {
        host,
        way: MergeStrategy::Squash,
        n: 2,
        stack: true,
        answer: Answer::Done,
        itself: false,
        then: Vec::new(),
    };
    let (w, landed, _) = merged(&case, true);
    let there = tips(&w.origin);
    let other = unkept(&clone_at(&w.origin, "other", "main"));
    for b in &landed {
        sh(other.root(), &["branch", "-q", b, &format!("origin/{b}")]);
    }
    (0..2).for_each(|_| drop(sync(&other, &*w.forge).unwrap()));
    tidy(&other, &*w.forge).unwrap();
    (tips(&w.origin) == there, landed.iter().all(|b| other.branch_exists(b)))
}

#[test]
fn another_clone_leaves_what_was_kept_on_origin() {
    for host in ProviderKind::ALL {
        assert!(after_another_clone(host).0, "{host:?}");
    }
}

#[test]
#[ignore = "docs/oracle.md, Open: A branch that was kept on another computer"]
fn another_clone_keeps_its_own_copy_of_what_was_kept() {
    for host in ProviderKind::ALL {
        assert!(after_another_clone(host).1, "{host:?}");
    }
}
