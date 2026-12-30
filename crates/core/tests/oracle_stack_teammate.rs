//! Law: whatever somebody else does on origin before a press that moves branches, or while it runs: no commit they
//! took off a branch there is on it again after, and no branch they deleted is there again, unless it is a push and
//! the person was told of that one; no commit of theirs is gone; origin has all that a fold sends or none of it;
//! and a press that is refused changes nothing, here or there. What none of it was about is restacked and pushed,
//! and what is left behind is named. What somebody does to the folded branch after the push is named too, and no
//! pull request is touched then. A commit made here while a fold goes is still here, on its branch. No pull request
//! is closed for a fold that its parent has nowhere, and the sync after it takes the fold off nothing that has it,
//! also where the parent merged on the host in between, with the fold or without.
//!
//! Source: `docs/stacking-model.md` decisions 7 and 24, 2026-12-19 and 2026-12-20.
//! Domain: main ← alpha ← beta ← gamma ← delta, and sigma on alpha, of one or two commits each, on origin, each
//! with a pull request of mine, or some without where it is no push. A sync after alpha was squashed into trunk, a restack or a merge of trunk into alpha after
//! trunk moved, a fold of beta into alpha; or with a commit more on alpha and delta a push of all, of delta with
//! what is under it, or of delta alone, where the person was told what it puts back, or was not. Up to three times
//! somebody puts a commit on a branch on origin, amends its newest, takes that off, or deletes the branch: before
//! the press, fetched here or not, or right after a look, or before any step of it. Or a commit is made on it here
//! while a fold goes.
//! Held apart: what was done here too after it was taken off (`oracle_stack_fold_origin`); two who merge there;
//! origin's answer lost (`oracle_stack_exact`); a conflict (`oracle_stack_conflict`); a push over (`stack_sync`).
//! Reference: each commit is a file of its own, named as it, so the trees on origin say what is there. Origin is
//! read before and after each thing somebody does, and what differs otherwise is ours.
//! Production path: `stack::{sync, update, sync_pr, submit_all, submit_up_to, push_branch_with, fold::run}`, and
//! `plan::{push, push_all, back_by}`.
//! Prove it rejects: it goes red where a restack, a fold or a push asks nothing of what was taken off or deleted;
//! where a push goes over what is there by then; where a fold moves here before its push, sends its parent first,
//! does not mind what became of the folded one, or does not ask after it. That it reads the branches here again
//! is held by `oracle_stack_exact`.
//!
//! And: a restack, a merge of trunk into a branch, or a push of all or of what is under one, with the cast of `world/` about, passes both of its judges, and so does the
//! clean-up after it (`docs/oracle.md`, "Other people and clutter").

mod oracle;
mod support;
mod world;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use murdock_core::config::SyncHow;
use murdock_core::flow::Report;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{PrState, ProviderKind};
use murdock_core::git::fault::{Fate, during};
use murdock_core::stack::{
    PutsBack, Store, Yes, fold, plan, push_branch_with, submit_all, submit_up_to, sync, sync_pr, update,
};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Press {
    Sync,
    Restack,
    MergeIn,
    Fold,
    Push(Push, bool),
}

/// The flag beside it: whether the person was told what it puts back.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Push {
    All,
    UpToDelta,
    Delta,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Does {
    PutsOn,
    Amends,
    TakesOff,
    Deletes,
    CommitsHere,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum When {
    Before {
        fetched: bool,
    },
    Looked,
    Pushing,
    /// Right after something of ours went.
    Sent,
    Step(usize),
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    press: Press,
    commits: [usize; 5],
    /// Whether each has a pull request.
    open: [bool; 5],
    does: Vec<(When, Does, usize)>,
    /// alpha goes up after a fold, as it is here, and the host merges it before the next sync.
    merges_after: bool,
}

fn case() -> impl Strategy<Value = Case> {
    let press = prop_oneof![
        3 => Just(Press::Sync),
        2 => Just(Press::Restack),
        1 => Just(Press::MergeIn),
        3 => Just(Press::Fold),
        3 => (prop::sample::select(vec![Push::All, Push::UpToDelta, Push::Delta]), any::<bool>())
            .prop_map(|(push, told)| Press::Push(push, told)),
    ];
    let when = prop_oneof![
        4 => any::<bool>().prop_map(|fetched| When::Before { fetched }),
        2 => Just(When::Looked),
        2 => Just(When::Pushing),
        2 => Just(When::Sent),
        2 => (0..24usize).prop_map(When::Step),
    ];
    let does = prop_oneof![
        2 => Just(Does::PutsOn),
        1 => Just(Does::Amends),
        4 => Just(Does::TakesOff),
        2 => Just(Does::Deletes),
        1 => Just(Does::CommitsHere),
    ];
    // What becomes of beta then is what a fold asks after.
    let on = (when, does, 0..FAMILY.len()).prop_map(|(when, what, b)| match when {
        When::Sent if b > 1 => (when, what, 1),
        _ => (when, what, b),
    });
    let does = prop::collection::vec(on, 0..=3);
    let open = prop::array::uniform5(prop::bool::weighted(0.7));
    // Agents here, at work on branches that a fold moves.
    let agents = prop::collection::vec(prop_oneof![2 => Just(0), 1 => 0..FAMILY.len()], 0..=2);
    let host = prop::sample::select(ProviderKind::ALL.to_vec());
    (host, press, prop::array::uniform5(1..=2usize), open, does, agents, any::<bool>()).prop_map(
        |(host, press, commits, mut open, mut does, agents, merges_after)| {
            match press {
                Press::Push(..) => open = [true; 5],
                // What merged there, or is brought up to date, has one.
                Press::Sync | Press::MergeIn => open[0] = true,
                Press::Fold => {
                    // Seldom drawn else: alpha lacks the fold, and nothing of others stops what comes after.
                    if merges_after {
                        does = vec![(When::Pushing, Does::CommitsHere, 0)];
                    }
                    does.extend(agents.into_iter().map(|b| (When::Pushing, Does::CommitsHere, b)));
                }
                Press::Restack => {}
            }
            Case { host, press, commits, open, does, merges_after }
        },
    )
}

type Refs = BTreeMap<String, String>;
/// Each a file and what is in it.
type Files = BTreeSet<String>;

fn files(dir: &Path, at: Option<&String>) -> Files {
    let Some(at) = at else { return Files::new() };
    let all = sh(dir, &["ls-tree", "--format=%(path) %(objectname)", at]);
    all.lines().map(str::to_string).collect()
}

/// Somebody else, and what they and we did to origin, in turn.
struct Mate {
    origin: PathBuf,
    n: usize,
    /// Off a branch there, and not on it again.
    off: BTreeMap<String, Files>,
    /// Theirs, and where it is.
    on: BTreeMap<String, Files>,
    /// Origin as they left it, and what each thing we sent there changed.
    left: Refs,
    sent: Vec<Vec<String>>,
    /// After something of ours went.
    late: BTreeSet<String>,
    about: BTreeSet<String>,
    deleted: BTreeSet<String>,
    /// Origin was asked again after something of ours went, and beta was not what it had been.
    asked_after: bool,
    beta_seen: bool,
    /// Where beta was when that went.
    beta_was: Option<String>,
    /// Made here, by the branch it is on.
    here: BTreeMap<String, String>,
}

impl Mate {
    /// What differs since they last did something is ours.
    fn catches_up(&mut self) {
        let now = tips(&self.origin);
        let all: BTreeSet<&String> = self.left.keys().chain(now.keys()).collect();
        let ours: Vec<String> =
            all.into_iter().filter(|b| self.left.get(*b) != now.get(*b)).cloned().collect();
        if !ours.is_empty() {
            self.beta_was = now.get("beta").cloned();
            self.sent.push(ours);
        }
        self.left = now;
    }

    fn does(&mut self, what: Does, b: &str) {
        self.catches_up();
        if what == Does::CommitsHere {
            let work = self.origin.parent().unwrap().join("work");
            if tips(&work).contains_key(b) {
                self.n += 1;
                let name = format!("here-{}", self.n);
                puts_on(&work, b, &name);
                self.here.insert(name, b.into());
            }
            return;
        }
        let Some(at) = self.left.get(b).cloned() else { return };
        // Nothing is left to take off it.
        if matches!(what, Does::Amends | Does::TakesOff) && self.left["first"] == at {
            return;
        }
        self.n += 1;
        let name = format!("theirs-{}", self.n);
        match what {
            Does::PutsOn => puts_on(&self.origin, b, &name),
            Does::TakesOff => takes_off(&self.origin, b),
            Does::Amends => {
                takes_off(&self.origin, b);
                puts_on(&self.origin, b, &name);
            }
            Does::Deletes => drop(sh(&self.origin, &["update-ref", "-d", &format!("refs/heads/{b}")])),
            Does::CommitsHere => unreachable!(),
        }
        let had = files(&self.origin, Some(&at));
        self.left = tips(&self.origin);
        let has = files(&self.origin, self.left.get(b));
        let off = self.off.entry(b.into()).or_default();
        off.extend(had.difference(&has).cloned());
        off.retain(|f| !has.contains(f));
        let on = self.on.entry(b.into()).or_default();
        on.extend(has.difference(&had).cloned());
        on.retain(|f| has.contains(f));
        self.about.insert(b.into());
        if what == Does::Deletes {
            self.deleted.insert(b.into());
        }
        if !self.sent.is_empty() {
            self.late.insert(b.into());
        }
    }
}

/// What `branch` sits on, trunk last.
fn under(branch: &str) -> Vec<&'static str> {
    let on = |at: &str| FAMILY.iter().find(|(b, _)| *b == at).map(|(_, on)| *on);
    std::iter::successors(on(branch), |at| on(at)).collect()
}

fn presses(c: &Case) -> Result<(), TestCaseError> {
    let mut c = c.clone();
    let while_it_goes = |w: &When| !matches!(w, When::Before { .. });
    c.does.retain(|(w, what, _)| *what != Does::CommitsHere || c.press == Press::Fold && while_it_goes(w));
    let c = &c;
    let (t, work, git) = repo();
    family(&work, &git, c.commits);
    let (forge, origin) = (FakeForge::new(c.host), t.path().join("origin.git"));
    sh(&origin, &["branch", "first", "main"]);
    forge.moves_refs(&origin);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let is_open = |b: &str| FAMILY.iter().zip(c.open).any(|((of, _), open)| *of == b && open);
    for (b, _) in FAMILY.iter().filter(|(b, _)| !is_open(b)) {
        forge.set_state(b, PrState::Declined);
    }
    match c.press {
        Press::Sync => merges(&origin, &forge, "alpha"),
        Press::Restack | Press::MergeIn => adds(&work, "trunk"),
        Press::Fold => {}
        Press::Push(..) => {
            for b in ["alpha", "delta"] {
                sh(&work, &["checkout", "-q", b]);
                adds(&work, &format!("here-{b}"));
            }
            sh(&work, &["checkout", "-q", "main"]);
        }
    }
    let mate = Mate {
        origin: origin.clone(),
        n: 0,
        off: BTreeMap::new(),
        on: BTreeMap::new(),
        left: tips(&origin),
        sent: Vec::new(),
        late: BTreeSet::new(),
        about: BTreeSet::new(),
        deleted: BTreeSet::new(),
        asked_after: false,
        beta_seen: false,
        beta_was: None,
        here: BTreeMap::new(),
    };
    let mate = Rc::new(RefCell::new(mate));
    for (when, what, b) in &c.does {
        if let When::Before { fetched } = when {
            mate.borrow_mut().does(*what, FAMILY[*b].0);
            if *fetched {
                sh(&work, &["fetch", "-q", "--prune", "origin"]);
            }
        }
    }
    let plan = (c.press == Press::Fold).then(|| fold::plan(&git, &forge, "beta"));
    let plan = match plan {
        Some(Err(e)) => {
            let e = format!("{e:#}");
            prop_assert!(mate.borrow().about.iter().any(|b| e.contains(b)), "{e}");
            return Ok(());
        }
        plan => plan.map(Result::unwrap),
    };
    let asks = match c.press {
        Press::Push(Push::All, true) => plan::push_all(&git, &forge).unwrap().asks,
        Press::Push(Push::UpToDelta, true) => plan::push(&git, &forge, "delta", None).unwrap().asks,
        _ => asks_nobody(&git),
    };
    let told = match c.press {
        Press::Push(Push::Delta, true) => plan::back_by(&git, None, "delta").unwrap(),
        _ => asks.puts_back.clone(),
    };
    let (here, there, writes) = (tips(&work), tips(&origin), forge.writes().len());
    // Origin had more of these than is here when the press began, and nobody did a thing to them after.
    let later =
        |b: &str| c.does.iter().any(|(w, _, i)| !matches!(w, When::Before { .. }) && FAMILY[*i].0 == b);
    let more: Vec<&str> = FAMILY
        .iter()
        .map(|(b, _)| *b)
        .filter(|b| !later(b) && !files(&origin, there.get(*b)).is_subset(&files(&work, here.get(*b))))
        .collect();
    let store = Store::load(&git).unwrap().branches;
    let fate = {
        let (mate, does, mut n) = (mate.clone(), c.does.clone(), 0);
        let mut to_come: Vec<_> = does.into_iter().filter(|d| !matches!(d.0, When::Before { .. })).collect();
        move |step: &str| {
            let push = step.split(' ').nth(3) == Some("push");
            mate.borrow_mut().catches_up();
            let sent = !mate.borrow().sent.is_empty();
            if step == "looked" {
                let mut mate = mate.borrow_mut();
                mate.asked_after |= sent;
                mate.beta_seen |=
                    mate.late.contains("beta") && mate.left.get("beta") != mate.beta_was.as_ref();
            }
            to_come.retain(|(when, what, b)| {
                let now = match when {
                    When::Looked => step == "looked",
                    When::Pushing => push,
                    When::Sent => sent,
                    When::Step(at) => *at == n,
                    When::Before { .. } => false,
                };
                if now {
                    mate.borrow_mut().does(*what, FAMILY[*b].0);
                }
                !now
            });
            n += 1;
            Fate::Go
        }
    };
    let press = || match (c.press, &plan) {
        (Press::Push(Push::All, _), _) => submit_all(&git, &forge, &asks)
            .map(|r| Report { stopped: r.stopped, ..Report::ok(vec!["pushed".to_string()]) }),
        (Press::Push(Push::UpToDelta, _), _) => submit_up_to(&git, &forge, "delta", false, &asks)
            .map(|r| Report { stopped: r.stopped, ..Report::ok(vec!["pushed".to_string()]) }),
        (Press::Push(Push::Delta, _), _) => {
            push_branch_with(&git, None, "delta", &Yes { puts_back: &told, ..Yes::default() })
                .map(|said| Report::ok(vec![said]))
        }
        (Press::Sync, _) => sync(&git, &forge),
        (Press::Restack, _) => update(&git, &forge, "alpha"),
        (Press::MergeIn, _) => sync_pr(&git, &forge, "alpha", SyncHow::Merge, None),
        (Press::Fold, plan) => fold::run(&git, &forge, plan.as_ref().unwrap(), None),
    };
    let went = during(fate, press).unwrap();
    let mut mate = Rc::try_unwrap(mate).ok().unwrap().into_inner();
    mate.catches_up();
    let (here_now, there_now) = (tips(&work), tips(&origin));
    let said = match &went {
        Ok(r) => r.lines().join("\n"),
        Err(e) => format!("{e:#}"),
    };

    for (b, off) in &mate.off {
        // What was beta's is alpha's after a fold, and what came off beta after that push is theirs to see to.
        let to = match plan.is_some() && went.is_ok() && b == "beta" {
            true if mate.late.contains(b) => continue,
            true => "alpha",
            false => b,
        };
        let has = files(&origin, there_now.get(to));
        // One it sits on has it there.
        let has_it = |f: &&String| under(to).iter().any(|u| files(&origin, there_now.get(*u)).contains(*f));
        let back: Vec<&String> = off.intersection(&has).filter(|f| !has_it(f)).collect();
        let is_told = |f: &&String| match &plan {
            None => told.iter().any(|k| {
                k.branch == *b
                    && k.commit.as_ref().is_none_or(|c| f.split(' ').next() == Some(&c.message.subject))
            }),
            Some(p) => b == "beta" && p.costs().iter().any(|l| l.starts_with("beta is gone from origin")),
        };
        let is_said = back.iter().all(is_told);
        prop_assert!(back.is_empty() || is_said, "{back:?} is on {to} again, and it said: {said}");
    }
    for b in &mate.deleted {
        let is_told = told.iter().any(|k| k.branch == *b && k.commit.is_none());
        prop_assert!(!there_now.contains_key(b) || is_told, "{b} is on origin again: {said}");
    }
    for (file, b) in &mate.here {
        let has = files(&work, here_now.get(b));
        prop_assert!(has.iter().any(|f| f.starts_with(&format!("{file} "))), "{file} is off {b}: {said}");
        let moves = plan.as_ref().is_some_and(|p| p.moves.iter().any(|m| m.branch == *b) || b == "beta");
        prop_assert!(went.is_err() || !moves || said.contains(b.as_str()), "{b} is not named: {said}");
    }
    for (b, on) in &mate.on {
        let has = files(&origin, there_now.get(b));
        prop_assert!(on.is_subset(&has), "{on:?} was put on {b} and is gone: {said}");
    }
    let sends: BTreeSet<&str> = mate.sent.iter().flatten().map(String::as_str).collect();
    if let Some(plan) = &plan {
        let all = plan.moves.iter().map(|m| m.branch.as_str()).filter(|b| is_open(b));
        let all: BTreeSet<&str> = all.collect();
        let sends_none = all.is_empty();
        let sends: Vec<BTreeSet<&str>> =
            mate.sent.iter().map(|s| s.iter().map(String::as_str).collect()).collect();
        prop_assert!(sends.is_empty() || sends == [all], "a fold sent {sends:?}: {said}");
        prop_assert!(sends_none || went.is_ok() != mate.sent.is_empty(), "{said}");
    }
    let off_alone = |d: &(When, Does, usize)| matches!(d.1, Does::TakesOff | Does::Deletes);
    let races = c.does.iter().any(|d| while_it_goes(&d.0));
    if matches!(c.press, Press::Push(_, true)) && !races && c.does.iter().all(off_alone) {
        prop_assert!(went.is_ok(), "the person said yes to all of it: {said}");
    }
    let Ok(report) = went else {
        let stood = |b: &&String| !mate.here.values().any(|h| h == *b);
        for b in here.keys().filter(stood) {
            prop_assert_eq!(here_now.get(b), here.get(b), "{}: {}", b, said);
        }
        if matches!(c.press, Press::Push(_, false)) && !races && c.does.iter().all(off_alone) {
            prop_assert!(went.unwrap_err().is::<PutsBack>(), "{said}");
        }
        prop_assert_eq!(Store::load(&git).unwrap().branches, store, "{}", said);
        prop_assert!(sends.is_empty() && forge.writes().len() == writes, "{sends:?} went: {said}");
        prop_assert!(!mate.about.is_empty() || !mate.here.is_empty(), "refused with nobody there: {said}");
        return Ok(());
    };
    if let Some(plan) = &plan {
        // One that sends nothing asks no more, and its pull request says that beta moved there.
        let unasked = mate.sent.is_empty() && mate.about.contains("beta");
        let stays = !mate.here.is_empty() || unasked;
        prop_assert!(
            mate.asked_after || mate.sent.is_empty(),
            "origin was not asked after the fold went: {said}"
        );
        prop_assert!(report.stopped.is_none() || mate.late.contains("beta") || stays, "{said}");
        if mate.beta_seen {
            let why = report.stopped.map(|s| s.reason).unwrap_or_default();
            prop_assert!(why.contains("beta") && why.contains("No pull request was touched"), "{said}");
            prop_assert!(here_now.contains_key("beta") && forge.writes().len() == writes, "{said}");
        }
        for b in plan.moves.iter().map(|m| &m.branch) {
            let level = here_now.get(b) == there_now.get(b) || !is_open(b);
            prop_assert!(level || mate.late.contains(b) || mate.here.values().any(|h| h == b), "{b}: {said}");
        }
        if !mate.late.is_empty() {
            return Ok(());
        }
        let fold = files(&work, here.get("beta"));
        let has = |at: &Path, refs: &Refs| fold.is_subset(&files(at, refs.get("alpha")));
        let told = forge.writes().len() > writes;
        prop_assert!(!told || has(&work, &here_now) || has(&origin, &there_now), "alpha has no fold: {said}");
        if c.merges_after && there_now.contains_key("alpha") {
            forge.set_state("alpha", PrState::Open);
            drop(push_branch_with(&git, None, "alpha", &Yes::default()));
            merges(&origin, &forge, "alpha");
            sh(&origin, &["update-ref", "-d", "refs/heads/alpha"]);
        }
        let after = sync(&git, &forge).map(|r| r.lines().join("\n"));
        let (here_then, there_then) = (tips(&work), tips(&origin));
        for b in ["gamma", "delta", "sigma"] {
            for (at, now, then) in [(&work, &here_now, &here_then), (&origin, &there_now, &there_then)] {
                let kept = files(at, now.get(b)).is_subset(&files(at, then.get(b)));
                prop_assert!(kept, "the sync after took the fold off {b}: {said}\n{after:?}");
            }
        }
        return Ok(());
    }

    let moves: &[&str] = match c.press {
        Press::Sync => &["beta", "gamma", "delta", "sigma"],
        Press::MergeIn => &["alpha"],
        // A push stops at the open pull request under it.
        Press::Push(Push::Delta | Push::UpToDelta, _) => &["delta"],
        // The others have nothing to send.
        Press::Push(Push::All, _) => &["alpha", "delta"],
        _ => &["alpha", "beta", "gamma", "delta", "sigma"],
    };
    for b in moves.iter().filter(|_| matches!(c.press, Press::Sync | Press::Restack)) {
        let stays = more.contains(b) || under(b).iter().any(|u| more.contains(u) && moves.contains(u));
        prop_assert!(
            !stays || here_now.get(*b) == here.get(*b),
            "{b} was moved over what origin has more: {said}"
        );
    }
    for b in moves {
        let same = there_now.get(*b) == here_now.get(*b) || !is_open(b);
        let is_there = same && git.is_ancestor("main", b);
        // It fetches alpha's branch as any, and one that is gone stands in nobody's way.
        // They go up together.
        let about = |of: &String| {
            matches!(c.press, Press::Push(Push::All, _))
                || of == b
                || under(b).contains(&of.as_str()) && moves.contains(&of.as_str())
        };
        if !races && !mate.about.iter().any(about) {
            prop_assert!(is_there, "{b} is not restacked and pushed: {said}\n{there:?}");
        }
        prop_assert!(same || said.contains(b) || mate.late.contains(*b), "{b} is not named: {said}");
        // One that they deleted is no failure, and it is said with what sits on it.
        let is_told = report.stopped.is_some() || report.left.iter().any(|l| l.typed().contains(b));
        prop_assert!(same || is_told || mate.late.contains(*b), "{b}: {said}");
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn what_somebody_else_does_there_is_neither_undone_nor_lost(c in case()) {
        presses(&c)?;
    }
}

fn around() -> BoxedStrategy<(ProviderKind, Press, world::Cast)> {
    let press = vec![
        Press::Restack,
        Press::MergeIn,
        Press::Push(Push::All, false),
        Press::Push(Push::UpToDelta, false),
    ];
    (prop::sample::select(ProviderKind::ALL.to_vec()), prop::sample::select(press), world::cast()).boxed()
}

fn with_others((host, press, others): (ProviderKind, Press, world::Cast)) -> world::campaign::Judged {
    let w = world::World::new(host);
    let names = w.line(&["alpha", "beta", "gamma"], &[]);
    let (git, forge) = (&w.git, &*w.forge);
    match press {
        Press::Push(..) => {
            sh(&w.work, &["checkout", "-q", "gamma"]);
            adds(&w.work, "here-gamma");
            sh(&w.work, &["checkout", "-q", "main"]);
        }
        _ => {
            puts_on(&w.origin, "main", "trunk");
            sh(&w.work, &["fetch", "-q", "origin"]);
        }
    }
    let lines = |r: Report<murdock_core::stack::Submitted>| Report {
        stopped: r.stopped,
        ..Report::ok(murdock_core::stack::said::push_lines(&r.done))
    };
    world::press::pressed(
        &w,
        &names,
        &others,
        || Ok(()),
        |()| match press {
            Press::Restack => update(git, forge, "alpha"),
            Press::MergeIn => sync_pr(git, forge, "alpha", SyncHow::Merge, None),
            Press::Push(Push::All, _) => submit_all(git, forge, &asks_nobody(git)).map(lines),
            _ => submit_up_to(git, forge, "gamma", false, &asks_nobody(git)).map(lines),
        },
    )
}

/// The host says "merged", trunk was put back, and `alpha` has a commit since: its first commit is only here, or in what
/// origin still has of it, which its next push goes over.
#[test]
fn work_that_was_taken_off_trunk_stays_as_the_branch_goes_on() {
    for on_origin in [false, true] {
        let w = world::World::new(ProviderKind::Bitbucket);
        w.line(&["alpha", "beta"], &[]);
        let was = sh(&w.origin, &["rev-parse", "main"]);
        merges(&w.origin, &w.forge, "alpha");
        sh(&w.origin, &["update-ref", "refs/heads/main", &was]);
        if !on_origin {
            sh(&w.origin, &["update-ref", "-d", "refs/heads/alpha"]);
        }
        sh(&w.work, &["checkout", "-q", "alpha"]);
        adds(&w.work, "since");
        sh(&w.work, &["checkout", "-q", "main"]);
        let said: Vec<String> =
            (0..2).flat_map(|_| murdock_core::stack::sync(&w.git, &*w.forge).unwrap().lines()).collect();
        let kept = tips(&w.work).values().any(|at| world::files(&w.work, at).contains("alpha-1"));
        assert!(kept, "{on_origin}: {said:?}");
        assert!(said.iter().any(|l| l.contains("somebody took that off main on origin")), "{said:?}");
    }
}

/// `just others`.
#[test]
fn others_around_a_restack_or_a_push() {
    world::campaign::campaign(around, with_others);
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 16, ..oracle::config() })]

    /// Any of the shared cast around a restack, a merge of trunk or a push, for the two judges of `world/judge.rs`.
    #[test]
    fn a_restack_or_a_push_with_others_about_loses_nothing_and_says_what_stays(c in around()) {
        world::campaign::holds(with_others(c))?;
    }
}

#[test]
#[ignore = "docs/oracle.md, Open: Taken off, merged, deleted, and pushed again"]
fn a_push_after_the_merge_asks_about_what_was_taken_off_before_it() {
    let w = world::World::new(ProviderKind::Bitbucket);
    w.line(&["alpha"], &[]);
    sh(&w.work, &["checkout", "-q", "alpha"]);
    adds(&w.work, "mine");
    sh(&w.work, &["checkout", "-q", "main"]);
    submit_all(&w.git, &*w.forge, &asks_nobody(&w.git)).unwrap();
    sh(&w.origin, &["update-ref", "refs/heads/alpha", "alpha~1"]);
    w.forge.set_source_commit("alpha", &sh(&w.origin, &["rev-parse", "alpha"]));
    merges(&w.origin, &w.forge, "alpha");
    sh(&w.origin, &["update-ref", "-d", "refs/heads/alpha"]);
    let went = submit_all(&w.git, &*w.forge, &asks_nobody(&w.git));
    assert!(went.unwrap_err().is::<PutsBack>());
}
