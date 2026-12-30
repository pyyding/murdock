//! Law: a press of Fold, Rename or Sync changes on the host only the pull requests it named, each only while it
//! is as it was named, and loses nobody's commit. Something that changed before the press stops a fold and a
//! rename before they write. One thing is never asked: a pull request of mine that follows its merged parent.
//!
//! Source: decided 2026-12-18: the checks run when a button is pressed; `docs/stacking-model.md` decision 32.
//! Domain: three branches stacked on trunk with pull requests and a fourth beside the middle one, maybe the last
//! two a teammate's, and maybe a teammate's own onto the middle one. The middle one is folded or renamed, or it
//! landed, in its parent, over it on trunk or after it, and a sync follows, or a refresh whose offers are taken
//! one at a time, from either end. Once what it would do is shown, one thing happens, before the
//! press or before any of the host reads the run makes: a commit here or on origin, an approval, a comment,
//! another destination, a merge, a decline, or one more pull request.
//! Held apart: what happens between a read and the write after it, as no host takes an expected version; a
//! write the host refuses (`oracle_stack_fold`, `oracle_stack_rename`).
//! Reference: the fake host's pull requests before and after, and which file is on which branch.
//! Production path: `fold::{plan, run}`, `rename::{plan, run}`, `sync_agreed` and `tidy_agreed`.
//! Prove it rejects: `each_outcome_comes_up`, and the seeded faults in the change that made it.
//!
//! And: a fold or a rename, with the cast of `world/` about, passes both of its judges, and so does the
//! clean-up after it (`docs/oracle.md`, "Other people and clutter").

mod oracle;
mod support;
mod world;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use murdock_core::flow::Report;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::stack::deed::{Act, Deed};
use murdock_core::stack::{fold, rename, submit_all, sync_agreed, tidy_agreed, track};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Press {
    Fold,
    Rename,
    Sync,
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Event {
    Commit,
    Push,
    Approved,
    Said,
    Goes,
    Ended(PrState),
    Opened,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Landed {
    InParent,
    /// On trunk, over its parent.
    Over,
    /// Its parent was squashed into trunk, and then it was.
    Both,
}

#[derive(Debug, Clone)]
struct Case {
    kind: ProviderKind,
    press: Press,
    theirs: bool,
    how: Landed,
    /// Which end the offers are taken from.
    first: bool,
    /// What happens, to which of the pull requests named, and before which read; 0 is before the press.
    event: Option<(Event, usize, usize)>,
}

fn case() -> impl Strategy<Value = Case> {
    let event = prop_oneof![
        Just(Event::Commit),
        Just(Event::Push),
        Just(Event::Approved),
        Just(Event::Said),
        Just(Event::Goes),
        Just(Event::Ended(PrState::Merged)),
        Just(Event::Ended(PrState::Declined)),
        Just(Event::Opened),
    ];
    let press = prop_oneof![
        1 => Just(Press::Fold),
        1 => Just(Press::Rename),
        2 => Just(Press::Sync),
        2 => Just(Press::Refresh)
    ];
    let event = prop::option::weighted(0.6, (event, 0..3usize, 0..7usize));
    let how = prop::sample::select(vec![Landed::InParent, Landed::Over, Landed::Both]);
    (prop::sample::select(ProviderKind::ALL.to_vec()), press, how, any::<[bool; 2]>(), event).prop_map(
        |(kind, press, how, [theirs, first], event)| Case { kind, press, theirs, how, first, event },
    )
}

/// Every pull request: whether it is open, and where it goes.
type Host = BTreeMap<u64, (PrState, String)>;

fn host(fake: &FakeForge, theirs: bool) -> Host {
    let branches = ["b0", "b1", "b2", "b3", "their-work"].into_iter().take(4 + usize::from(theirs));
    branches.map(|b| fake.pr(b)).map(|p| (p.id, (p.state, p.destination_branch))).collect()
}

fn files(at: &Path) -> BTreeSet<String> {
    let heads = sh(at, &["for-each-ref", "--format=%(refname)", "refs/heads"]);
    let of = |b: &str| sh(at, &["ls-tree", "--name-only", b]);
    heads.lines().flat_map(|b| of(b).lines().map(str::to_string).collect::<Vec<_>>()).collect()
}

fn judge(c: &Case) -> Result<&'static str, String> {
    macro_rules! check {
        ($cond:expr, $($why:tt)+) => { if !$cond { return Err(format!($($why)+)); } };
    }
    let (t, work, git) = repo();
    let (tmp, origin) = (t.path().to_path_buf(), t.path().join("origin.git"));
    let fake = Arc::new(FakeForge::new(c.kind));
    fake.moves_refs(&origin);
    let stack = [("b0", "main"), ("b1", "b0"), ("b2", "b1"), ("b3", "b0")];
    for (b, on) in stack {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, &format!("{b}.txt"), "x\n", &format!("{b}: work"));
        track(&git, b, on).unwrap();
    }
    submit_all(&git, fake.as_ref(), &asks_nobody(&git)).unwrap();
    for (b, _) in stack {
        fake.set_source_commit(b, &sh(&work, &["rev-parse", b]));
    }
    sh(&work, &["checkout", "-q", "main"]);
    if c.theirs {
        fake.set_author("b2", "alice");
        fake.set_author("b3", "alice");
        fake.open_as("alice", "their-work", "b1");
    }
    let landed = matches!(c.press, Press::Sync | Press::Refresh);
    if landed {
        let into = if c.how == Landed::InParent { "b0" } else { "main" };
        let clone = tmp.join("host");
        sh(&tmp, &["clone", "-q", origin.to_str().unwrap(), clone.to_str().unwrap()]);
        if c.how == Landed::Both {
            for b in ["b0", "b1"] {
                sh(&clone, &["checkout", "-q", "main"]);
                sh(&clone, &["merge", "-q", "--squash", &format!("origin/{b}")]);
                sh(&clone, &["commit", "-q", "-m", &format!("{b} squashed")]);
            }
            sh(&clone, &["push", "-q", "origin", "main"]);
            fake.set_state("b0", PrState::Merged);
        } else {
            sh(&clone, &["push", "-q", "origin", &format!("origin/b1:refs/heads/{into}")]);
        }
        fake.set_destination("b1", into);
        fake.set_state("b1", PrState::Merged);
    }
    let ids = c.theirs;
    let start = host(&fake, ids);

    // What is shown: all of it is named, or asks nobody.
    let mut plan = None;
    let shown: Vec<Deed> = match c.press {
        Press::Fold => {
            let p = fold::plan(&git, fake.as_ref(), "b1").map_err(|e| format!("{e:#}"))?;
            let deeds = p.deeds.clone();
            plan = Some((Some(p), None));
            deeds
        }
        Press::Rename => {
            let p = rename::plan(&git, Some(fake.as_ref()), "b1", "new").map_err(|e| format!("{e:#}"))?;
            let deeds = p.deeds();
            plan = Some((None, Some(p)));
            deeds
        }
        Press::Sync => sync_agreed(&git, fake.as_ref(), &[]).map_err(|e| format!("{e:#}"))?.asks,
        Press::Refresh => tidy_agreed(&git, fake.as_ref(), &[]).map_err(|e| format!("{e:#}"))?.asks,
    };
    let now = host(&fake, ids);
    for (id, at) in &now {
        let mine = [3, 4].contains(id) && !c.theirs && landed && at.0 == PrState::Open;
        check!(*at == start[id] || mine, "#{id} changed unasked: {at:?}");
    }

    // The pull requests just before and just after the event.
    let seen: Arc<Mutex<Option<(Host, Host)>>> = Arc::default();
    let about = c.event.filter(|_| !shown.is_empty()).map(|(_, i, _)| shown[i % shown.len()].clone());
    let branch = match &about {
        Some(d) if stack.iter().any(|(b, _)| *b == d.branch) => d.branch.clone(),
        _ => "b1".into(),
    };
    if let (Some((event, _, when)), Some(deed)) = (c.event, about.clone()) {
        let (seen, host_, tmp, work) = (seen.clone(), fake.clone(), tmp.clone(), work.clone());
        let happens = move || {
            let was = host(&host_, ids);
            let at = if event == Event::Commit { work } else { tmp.join("origin.git") };
            let there = !sh(&at, &["for-each-ref", &format!("refs/heads/{branch}")]).is_empty();
            match event {
                Event::Commit | Event::Push if !there => return,
                Event::Commit | Event::Push => {
                    drop(mate_pushes(&at, &branch, ("late.txt", "late\n"), "late"))
                }
                Event::Approved => host_.approve(deed.pr, "abc").unwrap(),
                Event::Said => drop(host_.comment_as("bob", deed.pr, "wait", None)),
                Event::Goes => host_.set_destination(&deed.branch, "staging"),
                Event::Ended(to) => host_.set_state(&deed.branch, to),
                Event::Opened => drop(host_.open_as("alice", "one-more", "b1")),
            }
            *seen.lock().unwrap() = Some((was, host(&host_, ids)));
        };
        match when {
            0 => happens(),
            n => fake.before_next("get_pr", n, happens),
        }
    }
    let refs = || sh(&work, &["for-each-ref", "refs/heads"]) + &sh(&origin, &["for-each-ref", "refs/heads"]);
    let before = (refs(), fake.writes());
    let out: anyhow::Result<Report> = match (c.press, plan) {
        (_, Some((Some(p), _))) => fold::run(&git, fake.as_ref(), &p, None),
        (_, Some((_, Some(p)))) => rename::run(&git, Some(fake.as_ref()), &p, true),
        (Press::Sync, _) => sync_agreed(&git, fake.as_ref(), &shown),
        _ if c.event.is_some() => tidy_agreed(&git, fake.as_ref(), &shown),
        _ => {
            let mut report = Report::ok(vec![]);
            let mut left = shown.clone();
            for _ in 0..shown.len() {
                let Some(next) = (if c.first { left.first().cloned() } else { left.pop() }) else { break };
                let agreed = [next];
                report = tidy_agreed(&git, fake.as_ref(), &agreed).map_err(|e| format!("{e:#}"))?;
                left = report.asks.clone();
                check!(!left.contains(&agreed[0]), "{agreed:?} was agreed to and not done: {report:?}");
            }
            Ok(report)
        }
    };
    let end = host(&fake, ids);
    let happened = seen.lock().unwrap().clone();

    // Each change on the host is one that was shown, and to nothing that had changed since.
    let (event, late_at) = (c.event.map(|e| e.0), c.event.map(|e| e.2));
    let stale = |d: &Deed| match (event, &d.act) {
        (Some(Event::Commit | Event::Opened) | None, _) => false,
        (Some(Event::Approved | Event::Said | Event::Push), Act::Move { .. }) => false,
        _ => about.as_ref().is_some_and(|a| a.pr == d.pr),
    };
    let spans = match &happened {
        Some((was, then)) => vec![(&now, was, false), (then, &end, true)],
        None => vec![(&now, &end, false)],
    };
    for (from, to, since) in spans {
        for id in from.keys().filter(|id| from[*id] != to[*id]) {
            let deed = shown.iter().find(|d| d.pr == *id);
            let Some(deed) = deed else { return Err(format!("#{id} was changed and never shown: {out:?}")) };
            check!(!since || !stale(deed), "#{id} changed on the host, and was changed anyway: {out:?}");
            let as_shown = match &deed.act {
                Act::Move { to: onto } => to[id] == (PrState::Open, onto.clone()),
                Act::Close { .. } => to[id].0 == PrState::Declined,
            };
            check!(as_shown, "#{id} is not as {deed:?} says: {:?}", to[id]);
        }
    }
    let (here, there) = (files(&work), files(&origin));
    for f in ["b0.txt", "b1.txt", "b2.txt", "b3.txt"] {
        check!(here.contains(f) || there.contains(f), "{f} is gone: {out:?}");
    }
    match event.filter(|_| happened.is_some()) {
        Some(Event::Commit) => check!(here.contains("late.txt"), "the commit made here is gone: {out:?}"),
        Some(Event::Push) => check!(there.contains("late.txt"), "the teammate's commit is gone: {out:?}"),
        _ => {}
    }

    let about_stale = about.as_ref().is_some_and(stale);
    let others = match event {
        Some(Event::Commit | Event::Push) => {
            about.as_ref().is_none_or(|d| !["b2", "b3"].contains(&&*d.branch))
        }
        other => other == Some(Event::Opened),
    };
    if !landed && happened.is_some() && late_at == Some(0) && (about_stale || others) {
        check!(out.is_err(), "it ran after {event:?}: {out:?}");
        check!((refs(), fake.writes()) == before, "a refused press wrote something");
        return Ok("refused");
    }
    let Ok(report) = out else { return Ok("refused") };
    if report.stopped.is_some() {
        check!(happened.is_some(), "it stopped with nothing in its way: {report:?}");
        return Ok("stopped");
    }
    if happened.is_none() {
        for d in &shown {
            let done = match &d.act {
                Act::Move { to } => end[&d.pr].1 == *to,
                Act::Close { .. } => end[&d.pr].0 == PrState::Declined,
            };
            check!(done, "{d:?} was agreed to and not done: {report:?}");
        }
        check!(report.asks.is_empty(), "it asks for more than it named: {report:?}");
    }
    Ok(if shown.is_empty() { "asked nothing" } else { "done" })
}

proptest! {
    #![proptest_config(Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_press_changes_what_it_named_as_it_was_named(c in case()) {
        judge(&c).map_err(TestCaseError::fail)?;
    }
}

#[test]
fn each_outcome_comes_up() {
    let seen = Mutex::new(BTreeSet::new());
    TestRunner::new_with_rng(
        Config { cases: 48, failure_persistence: None, ..Config::default() },
        proptest::test_runner::TestRng::deterministic_rng(proptest::test_runner::RngAlgorithm::ChaCha),
    )
    .run(&case(), |c| {
        seen.lock().unwrap().insert(judge(&c).map_err(TestCaseError::fail)?);
        Ok(())
    })
    .unwrap();
    assert_eq!(*seen.lock().unwrap(), BTreeSet::from(["asked nothing", "done", "refused", "stopped"]));
}

fn around() -> BoxedStrategy<(ProviderKind, bool, prop::sample::Index, world::Cast)> {
    let host = prop::sample::select(ProviderKind::ALL.to_vec());
    (host, any::<bool>(), any::<prop::sample::Index>(), world::cast()).boxed()
}

fn with_others(
    (host, folds, of, others): (ProviderKind, bool, prop::sample::Index, world::Cast),
) -> world::campaign::Judged {
    let w = world::World::new(host);
    let names = w.line(&["b0", "b1", "b2"], &[]);
    let (git, forge) = (&w.git, &*w.forge);
    match folds {
        true => {
            let b = &names[1 + of.index(2)];
            let run = |p: &fold::Plan| fold::run(git, forge, p, None);
            let mut found = world::press::pressed(&w, &names, &others, || fold::plan(git, forge, b), run)?;
            // Its merge into the parent was taken back there, and folding it in is what the press is for.
            let folded = format!("{b}-1 on {}", names[names.iter().position(|n| n == b).unwrap() - 1]);
            found.retain(|f| {
                f.kind != "what somebody took off is back on origin" || !f.detail.starts_with(&folded)
            });
            Ok(found)
        }
        false => {
            let b = &names[of.index(3)];
            let run = |p: &rename::Plan| rename::run(git, Some(forge), p, true);
            let mut found =
                world::press::pressed(&w, &names, &others, || rename::plan(git, Some(forge), b, "new"), run)?;
            // A worktree of it is on the new name by then.
            let follows = git.worktree_of("new").unwrap().is_some();
            found.retain(|f| !(follows && f.detail.starts_with(&format!("the worktree of {b};"))));
            Ok(found)
        }
    }
}

/// `just others`.
#[test]
fn others_around_a_fold_or_a_rename() {
    world::campaign::campaign(around, with_others);
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 16, ..oracle::config() })]

    /// What others do around a fold or a rename, for the two judges of `world/judge.rs`.
    #[test]
    fn a_fold_or_a_rename_with_others_about_loses_nothing_and_says_what_stays(c in around()) {
        world::campaign::holds(with_others(c))?;
    }
}
