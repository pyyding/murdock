//! Law: where an open pull request goes is the host's word. After any order of declines and moves, on the host and
//! here, a sync or a push leaves each branch on the place its pull request goes to, or says in one line that the two
//! differ, or a person put it elsewhere here and its own push has yet to say so. A push opens and points what its plan
//! said, and points no pull request elsewhere that a person did not move here since the host last did. It touches none
//! below the first open one under it: the push of a new branch on an open one is of that branch alone. No branch moves
//! for any of it. One whose parent merged on the host gets rid of that one's commits at the next sync, whatever ran
//! before it and whichever answer of the host was missing then; or, where all it has landed there with another one, the
//! sync asks to close its pull request. Where that parent sat elsewhere here than it merged, the sync after that asks where
//! this one goes, and on the host's place it is rid of them.
//!
//! Source: `docs/stacking-model.md` decision 38.
//! Domain: two to four branches in any tree on trunk, one commit each, with an open pull request or never pushed; two to
//! six acts on them, each one of: the host moves or declines one, a person declines one here, or puts one elsewhere
//! here, a sync, a refresh, the push or the restack of one, a merge on the host of one, whose children it points on, each with or without
//! one answer of the host missing; and the cast of `world` before, between and in the middle of a sync.
//! Held apart: a branch the cast acted on, and its kin, but for the move and the decline; what is said while an
//! answer is missing, or before the sync after a merge; what the record of a clone
//! made before the decision says, which asks (`stack_host_parent`).
//! Reference: where the host has each pull request before and after, and what the person put where, noted by the case.
//! Production path: `sync`, `tidy`, `decline::run`, `track_known`, `plan::push_stack` and `submit_stack`.
//! Prove it rejects: with `placed::hear` that hears nothing it fails on two branches and a move; with one that takes back
//! what a person moved here, on that; with a record that forgets where one went, on the first move; and with a push that
//! goes down to trunk, on the new branch at the end. With a `landed_at` that takes a failed lookup for no merge it fails
//! on a merge, a missing answer and a restack.

mod oracle;
mod support;
mod world;

use std::collections::{BTreeMap, BTreeSet};

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::stack::deed::Act as Asked;
use murdock_core::stack::{Store, decline, plan, submit_stack, sync, tidy, track, track_known};
use proptest::prelude::*;
use proptest::sample::Index;
use support::*;
use world::campaign::{Judged, campaign, holds, nth};
use world::cast::When;
use world::{Cast, World, cast};

#[derive(Debug, Clone, Copy)]
enum Act {
    HostMoves(Index, Index),
    HostDeclines(Index),
    Declines(Index),
    Puts(Index, Index),
    Syncs,
    Refreshes,
    Pushes(Index),
    /// The host squashes it, and points what went onto it where it went.
    HostMerges(Index, bool),
    /// One of those that something merged under, where there are any.
    Restacks(Index),
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    /// What each sits on, counted back from it, and whether it has a pull request.
    line: Vec<(usize, bool)>,
    /// Each with which of its questions about a branch the host leaves without an answer.
    acts: Vec<(Act, Option<usize>)>,
    last: Index,
}

fn act() -> impl Strategy<Value = Act> {
    let i = any::<Index>;
    prop_oneof![
        4 => (i(), i()).prop_map(|(b, to)| Act::HostMoves(b, to)),
        2 => i().prop_map(Act::HostDeclines),
        2 => i().prop_map(Act::Declines),
        3 => (i(), i()).prop_map(|(b, to)| Act::Puts(b, to)),
        2 => Just(Act::Syncs),
        1 => Just(Act::Refreshes),
        3 => i().prop_map(Act::Pushes),
        4 => (i(), any::<bool>()).prop_map(|(b, deletes)| Act::HostMerges(b, deletes)),
        3 => i().prop_map(Act::Restacks),
    ]
}

fn cases() -> BoxedStrategy<(Case, Cast)> {
    let hosts = vec![ProviderKind::Bitbucket, ProviderKind::GitHub, ProviderKind::GitLab];
    let line = prop::collection::vec((prop_oneof![3 => Just(1usize), 1 => 0..4usize], any::<bool>()), 2..=4);
    let act = (act(), prop_oneof![2 => Just(None), 1 => (1..=2usize).prop_map(Some)]);
    let case = (prop::sample::select(hosts), line, prop::collection::vec(act, 2..=6), any::<Index>());
    let case = case.prop_map(|(host, line, acts, last)| Case { host, line, acts, last });
    (case, cast()).boxed()
}

type Goes = BTreeMap<String, String>;
/// What a person put where here, each with where its pull request went by then.
type Put = BTreeMap<String, (String, Option<String>)>;

/// Where each open pull request of `names` goes.
fn goes(forge: &FakeForge, names: &[String]) -> Goes {
    let all = forge.all_now().into_iter().filter(|p| p.state == PrState::Open && !p.from_fork);
    all.filter(|p| names.contains(&p.source_branch))
        .map(|p| (p.source_branch, p.destination_branch))
        .collect()
}

/// Whether one goes to `b` by way of `from`.
fn comes_back(on: &Goes, from: &str, b: &str) -> bool {
    let mut seen = vec![from];
    while let Some(up) = on.get(*seen.last().unwrap()).filter(|up| !seen.contains(&up.as_str())) {
        seen.push(up);
    }
    seen.contains(&b)
}

/// `from` and those under it, by the records here.
fn lines(store: &Store, from: &str) -> impl Iterator<Item = String> {
    let sits: Goes = store.branches.iter().map(|(b, t)| (b.clone(), t.parent.clone())).collect();
    let mut seen = vec![from.to_string()];
    while let Some(on) = sits.get(seen.last().unwrap()).filter(|on| !seen.contains(on)) {
        seen.push(on.clone());
    }
    seen.into_iter()
}

/// The push of `top`, held to what its plan said and to what a person had `put` where.
fn pushes(
    w: &World,
    names: &[String],
    top: &str,
    (put, firm): (&Put, &BTreeSet<String>),
) -> Result<(), TestCaseError> {
    let (git, forge) = (&w.git, &w.forge);
    let before = goes(forge, names);
    let p = plan::push_stack(git, &**forge, top).unwrap();
    prop_assert_eq!(&goes(forge, names), &before, "a plan did something");
    let went = submit_stack(git, &**forge, top, false, &p.asks);
    let after = goes(forge, names);
    let stops = went.as_ref().map_or(true, |r| r.stopped.is_some());
    prop_assert_eq!(p.blocked.is_some(), stops, "{:?}: {:?}", p, went.map(|r| r.stopped));
    if let Some(why) = &p.blocked {
        prop_assert!(!firm.contains(top) || !why.contains("follows the host"), "{put:?} was said: {why}");
        prop_assert_eq!(&after, &before, "a refused push did something: {:?}", p);
        return Ok(());
    }
    for (b, to) in &after {
        let was = before.get(b);
        if was == Some(to) {
            continue;
        }
        let id = forge.pr(b).id;
        let said = match was {
            Some(_) => format!("Point #{id} at {to}"),
            None => format!("Open the pull request from {b} onto {to}"),
        };
        prop_assert!(p.steps.contains(&said), "{said}: not in the plan: {:?}", p.steps);
        prop_assert!(was.is_none() || b == top, "a push of {top} moved {b} to {to}: {:?}", p.steps);
        let asked = put.get(b).is_some_and(|(onto, from)| onto == to && from.as_ref() == was);
        prop_assert!(was.is_none() || asked, "nobody put {b} on {to}: {put:?}, {:?}", p.steps);
    }
    Ok(())
}

/// The host squashes `b` into where it goes, and points what went onto it there. The commits that each of those had of it
/// by way of its record here, which have to go; and each open one that landed whole with it, with where.
fn merges(w: &World, names: &[String], b: &str, deletes: bool) -> (Vec<(String, String)>, Goes) {
    let (git, forge) = (&w.git, &w.forge);
    let on = goes(forge, names);
    let there = tips(&w.origin);
    let (Some(to), Some(head)) = (on.get(b), there.get(b)) else { return Default::default() };
    let how = MergeRequest {
        strategy: MergeStrategy::Squash,
        head: Some(head.clone()),
        close_source_branch: deletes,
        ..Default::default()
    };
    if !there.contains_key(to) || forge.merge(forge.pr(b).id, &how).is_err() {
        return Default::default();
    }
    let within = |up: &String| there.get(up).is_some_and(|tip| git.is_ancestor(tip, head));
    let whole = on.keys().filter(|up| *up != b && within(up)).map(|up| (up.clone(), to.clone())).collect();
    let store = Store::load(git).unwrap();
    let mut owed = Vec::new();
    for (up, _) in on.iter().filter(|(_, onto)| *onto == b) {
        forge.set_destination(up, to);
        let sits = store.get(up).is_some_and(|t| t.parent == b && t.base == *head);
        if sits && git.branch_exists(up) && git.is_ancestor(head, up) {
            owed.push((up.clone(), head.clone()));
        }
    }
    (owed, whole)
}

fn follows(c: Case, others: &Cast) -> Judged {
    let w = World::new(c.host);
    let (work, git, forge) = (&w.work, &w.git, &w.forge);
    let names: Vec<String> = (0..c.line.len()).map(|n| format!("b{n}")).collect();
    for (n, (back, open)) in c.line.iter().enumerate() {
        let on = n.checked_sub(*back).filter(|at| *at < n).map_or("main", |at| &names[at]);
        // Nothing is open onto a branch that is only here.
        let is_there = on == "main" || git.remote_tip("origin", on).is_some();
        sh(work, &["checkout", "-q", "-b", &names[n], on]);
        adds(work, &names[n]);
        track(git, &names[n], on).unwrap();
        if *open && is_there {
            sh(work, &["push", "-q", "origin", &names[n]]);
            forge.create_pr(&opens(&names[n], on)).unwrap();
            forge.set_source_commit(&names[n], &sh(work, &["rev-parse", &names[n]]));
        }
    }
    sh(work, &["checkout", "-q", "main"]);
    // What a refresh of the list knew of them before any of it.
    tidy(git, &**forge).unwrap();
    let scene = others.on(&w, &names);
    let kin = |_: &str, _: &str| false;
    let mut put = Put::new();
    // Those the host has said nothing of since, which is where they have to stay.
    let mut firm: BTreeSet<String> = BTreeSet::new();
    let mut crowded = true;
    // What sat on one that merged elsewhere than that sat here: it goes where that one sat, and is asked of.
    let mut led = BTreeSet::<String>::new();
    // Those that merged on the host, and what of each has to leave the one that sat on it.
    let (mut merged, mut owed) = (BTreeSet::<String>::new(), BTreeMap::<String, String>::new());
    let mut whole = Goes::new();
    let tip = |b: &str| git.rev_parse(b).ok();
    let is_mine =
        |b: &str| forge.all_now().iter().rfind(|p| p.source_branch == b).is_none_or(|p| p.author_is_me);

    for (at, (act, missing)) in c.acts.iter().enumerate() {
        match at {
            0 => scene.now(When::BeforePlan),
            1 => scene.now(When::BeforePress),
            2 => scene.now(When::BeforeClean),
            _ => {}
        }
        let onto: Vec<String> = ["main".to_string()].into_iter().chain(names.iter().cloned()).collect();
        let was: Vec<_> = names.iter().map(|b| tip(b)).collect();
        let went = goes(forge, &names);
        let deaf = || {
            forge.forget_failures();
            missing.iter().for_each(|nth| forge.refuse_next("prs_for_branches", *nth, "timeout"));
        };
        deaf();
        match act {
            Act::HostMerges(b, deletes) => {
                let now = goes(forge, &names);
                let under: Vec<_> =
                    names.iter().filter(|b| now.values().any(|to| to == *b)).cloned().collect();
                let b = b.get(if under.is_empty() { &names } else { &under });
                // In a ring the one above has its commits by right.
                if now.get(b).is_some_and(|to| !merged.contains(to) && !comes_back(&now, to, b)) && is_mine(b)
                {
                    // Nor did a sync hear yet that the host had moved it (docs/oracle.md, Open).
                    let stale =
                        Store::load(git).unwrap().get(b).is_some_and(|t| Some(&t.parent) != now.get(b));
                    if put.contains_key(b) || led.contains(b) || stale {
                        led.extend(now.iter().filter(|(_, to)| *to == b).map(|(up, _)| up.clone()));
                    }
                    let (has, with_it) = merges(&w, &names, b, *deletes);
                    owed.extend(has);
                    whole.extend(with_it);
                    if !goes(forge, &names).contains_key(b) {
                        merged.insert(b.clone());
                        owed.remove(b);
                        // What a person had put on it goes where that sat, as any other on it.
                        let on_it: Vec<_> =
                            put.extract_if(.., |_, (onto, _)| onto == b).map(|(up, _)| up).collect();
                        firm.retain(|up| !on_it.contains(up));
                        led.extend(on_it);
                    }
                }
            }
            Act::Restacks(b) => {
                let over: Vec<_> = owed.keys().cloned().collect();
                let b = b.get(if over.is_empty() { &names } else { &over });
                if tip(b).is_some() {
                    drop(update(git, &**forge, b));
                }
                let now = goes(forge, &names);
                firm.retain(|b| now.get(b) == went.get(b));
                continue;
            }
            Act::HostMoves(b, to) => {
                let (b, to, now) = (b.get(&names), to.get(&onto), goes(forge, &names));
                let there = tips(&w.origin).contains_key(to.as_str());
                let stands = !merged.contains(to);
                if b != to && now.contains_key(b) && there && stands && !comes_back(&now, to, b) {
                    forge.set_destination(b, to);
                    owed.remove(b);
                }
            }
            Act::HostDeclines(b) if goes(forge, &names).contains_key(b.get(&names)) => {
                forge.set_state(b.get(&names), PrState::Declined);
            }
            Act::HostDeclines(_) => {}
            Act::Declines(b) => {
                let b = b.get(&names);
                if let Some(id) = goes(forge, &names).contains_key(b).then(|| forge.pr(b).id)
                    && let Ok(plan) = decline::plan(Some(git), &**forge, id, &[])
                {
                    drop(decline::run(Some(git), &**forge, &plan, true, &[]));
                }
            }
            Act::Puts(b, to) => {
                let (b, to) = (b.get(&names), to.get(&onto));
                if tip(b).is_some() && !merged.contains(to) && track_known(git, Some(&**forge), b, to).is_ok()
                {
                    if merged.contains(b) {
                        led.extend(Store::load(git).unwrap().children(b));
                    }
                    put.insert(b.clone(), (to.clone(), went.get(b).cloned()));
                    firm.insert(b.clone());
                    owed.remove(b);
                }
            }
            Act::Syncs | Act::Refreshes => {
                let press = || match act {
                    Act::Syncs => sync(git, &**forge),
                    _ => tidy(git, &**forge),
                };
                // Each of the cast acts once.
                let report = if std::mem::take(&mut crowded) { scene.during(press) } else { press() };
                let now = goes(forge, &names);
                firm.retain(|b| now.get(b) == went.get(b));
                let Ok(report) = report else { continue };
                if report.stopped.is_some() || missing.is_some() {
                    continue;
                }
                level(&w, &names, (&put, &firm, &led), &report.lines(), matches!(act, Act::Syncs), |b| {
                    let waits = matches!(act, Act::Refreshes) && merged.contains(b);
                    waits || scene.touched(b, kin)
                })?;
                continue;
            }
            Act::Pushes(b) => {
                let top = b.get(&names);
                let is_here = Store::load(git).unwrap().is_tracked(top) && tip(top).is_some();
                if is_here && missing.is_some() {
                    if let Ok(p) = plan::push_stack(git, &**forge, top) {
                        deaf();
                        drop(submit_stack(git, &**forge, top, false, &p.asks));
                    }
                } else if is_here {
                    pushes(&w, &names, top, (&put, &firm))?;
                }
            }
        }
        let after = goes(forge, &names);
        firm.retain(|b| after.get(b) == went.get(b));
        let now: Vec<_> = names.iter().map(|b| tip(b)).collect();
        prop_assert_eq!(now, was, "{:?} moved a branch", act);
    }

    forge.forget_failures();
    if !merged.is_empty() {
        sh(work, &["fetch", "-q", "--prune", "origin"]);
        let Some(report) = sync(git, &**forge).ok().filter(|r| r.stopped.is_none()) else {
            return Ok(Vec::new());
        };
        let (open, store) = (goes(forge, &names), Store::load(git).unwrap());
        let mut elsewhere = Vec::new();
        for (b, commit) in owed.iter().filter(|(b, _)| open.contains_key(*b) && !scene.touched(b, kin)) {
            let sits = store.get(b).expect("it is open");
            let own = sh(work, &["rev-list", &format!("{}..{b}", git.newest(&sits.parent))]);
            let has = own.lines().any(|l| l == commit) && !scene.touched(&sits.parent, kin);
            // Over work that somebody took off trunk nothing is moved, and the record has where its own begins.
            let mut line = lines(&store, &sits.parent);
            let waits = line.any(|on| scene.touched(&on, kin)) && sits.base == *commit;
            if !has || waits {
                continue;
            }
            // One that landed whole with another has nothing left to restack: its pull request is to be closed.
            let (id, to) = (forge.pr(b).id, &open[b]);
            let asks = report.asks.iter().any(|d| d.pr == id && matches!(d.act, Asked::Close { .. }));
            if asks && whole.get(b) == Some(to) {
                continue;
            }
            let on = &sits.parent;
            prop_assert!(led.contains(b), "{b} on {on} has {commit} of the one that merged under it: {own}");
            if !scene.touched(to, kin) {
                elsewhere.push((b, commit, id, to));
            }
        }
        // Its parent merged elsewhere than it sat here. The sync above took that away, the next one asks, and
        // on the host's place it is rid of the commits.
        let said = if elsewhere.is_empty() { Vec::new() } else { sync(git, &**forge).unwrap().lines() };
        for (b, commit, id, to) in elsewhere {
            prop_assert!(said.iter().any(|l| l.starts_with(&format!("#{id} goes "))), "{b}: {said:?}");
            track_known(git, Some(&**forge), b, to).unwrap();
            update(git, &**forge, b).unwrap();
            let own = sh(work, &["rev-list", &format!("{}..{b}", git.newest(to))]);
            prop_assert!(own.lines().all(|l| l != commit), "{b} went onto {to} with {commit}: {own}");
        }
        sh(work, &["checkout", "-q", "main"]);
    }

    // A new branch on an open one goes up alone, whatever happened below.
    let on = c.last.get(&names);
    let open = goes(forge, &names).contains_key(on) && is_mine(on);
    if open && !scene.touched(on, kin) && tip(on).is_some() && git.remote_tip("origin", on).is_some() {
        sh(work, &["checkout", "-q", "-B", "next", on]);
        adds(work, "next");
        track(git, "next", on).unwrap();
        let p = plan::push_stack(git, &**forge, "next").unwrap();
        let steps = ["Push next to origin".to_string(), format!("Open the pull request from next onto {on}")];
        prop_assert_eq!((p.blocked.as_deref(), &p.steps[..]), (None, &steps[..]), "on {}", on);
        pushes(&w, &names, "next", (&put, &firm))?;
    }
    Ok(Vec::new())
}

/// Each sits where its pull request goes, or `said` has a line of it, or a person put it where it sits.
fn level(
    w: &World,
    names: &[String],
    (put, firm, led): (&Put, &BTreeSet<String>, &BTreeSet<String>),
    said: &[String],
    whole: bool,
    touched: impl Fn(&str) -> bool,
) -> Result<(), TestCaseError> {
    let store = Store::load(&w.git).unwrap();
    for (b, to) in goes(&w.forge, names) {
        let Some(t) = store.get(&b).filter(|_| w.git.branch_exists(&b)) else { continue };
        if touched(&b) || touched(&t.parent) {
            continue;
        }
        if let Some((onto, _)) = put.get(&b).filter(|(onto, _)| firm.contains(&b) && !touched(onto)) {
            prop_assert_eq!(&t.parent, onto, "{} was put there: {:?}", b, said);
        }
        let id = w.forge.pr(&b).id;
        // One nobody moved here follows, but where that would put it on itself, which is asked about.
        let sits: Goes = store.branches.iter().map(|(b, t)| (b.clone(), t.parent.clone())).collect();
        let circles = comes_back(&sits, &to, &b);
        if !put.contains_key(&b) && !led.contains(&b) && !circles {
            prop_assert_eq!(&t.parent, &to, "{} did not follow #{}: {:?}", b, id, said);
        }
        let is_said = said.iter().any(|l| l.starts_with(&format!("#{id} goes ")));
        let mine = put.get(&b).is_some_and(|(onto, from)| *onto == t.parent && from.as_ref() == Some(&to));
        // A refresh of the list asks nothing, and the question stands at the next sync or push.
        let waits = !whole && (put.contains_key(&b) || led.contains(&b) || circles);
        prop_assert!(
            t.parent == to || is_said || mine || waits,
            "{b} sits on {} and #{id} goes onto {to}: {said:?}",
            t.parent
        );
    }
    Ok(())
}

/// Its pull request goes to trunk all along, and a person put it on the one under it, which merged.
#[test]
fn what_a_person_put_on_one_goes_where_that_merged() {
    for host in [ProviderKind::Bitbucket, ProviderKind::GitHub, ProviderKind::GitLab] {
        for hears in [Act::Syncs, Act::Refreshes] {
            let acts = [Act::Puts(nth(1), nth(1)), Act::HostMerges(nth(0), true), hears];
            let acts = acts.into_iter().map(|act| (act, None)).collect();
            let case = Case { host, line: vec![(1, true), (0, true)], acts, last: nth(0) };
            holds(follows(case, &Cast::default())).unwrap();
        }
    }
}

/// `just others`.
#[test]
fn others_around_a_moved_parent() {
    campaign(cases, |(c, others)| follows(c, &others));
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 96, max_shrink_iters: 192, ..oracle::config() })]

    #[test]
    fn a_branch_sits_where_its_pull_request_goes((c, others) in cases()) {
        holds(follows(c, &others))?;
    }
}
