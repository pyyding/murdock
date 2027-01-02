//! Law: after one pull request of a stack merged on the host, or two one after the other, sync (and the
//! tidy every refresh runs) declines exactly the pull requests whose commits reached the base inside that
//! merge, loses nobody's work, leaves every surviving pull request pointed at the branch it sits on, but one
//! that a person moved where they put it, says which goes elsewhere or shows what is not its own, and moves
//! nothing the second time. A refresh moves only a pull request that still goes to a branch that landed. A
//! stranger's is never taken for one of a branch here, and a push after it sends what is in one that is open only
//! with a yes.
//!
//! Source: `docs/stacking-model.md` decision 6 — "the subsumed-parent case" — and decision 5;
//! here, 2026-12-12: merged *over* its parent means onto the stack's base, with the parent's
//! head inside it. Into the parent itself, or anywhere else, lands nothing.
//! Domain: trees of 2–4 branches, each writing its own file, all with open pull requests; one of
//! them merged (squash or fast-forward) onto its parent, onto the base over what is between, or
//! onto a branch outside the stack; or squashed into its parent here by hand, having no
//! pull request; maybe a second one merged after it, where its own pull request goes by then; maybe a
//! teammate's on top; maybe a branch under it that got a commit after it was cut; maybe a branch on top
//! that edits the merged one's file, where that file is still under it; on each host, whose merge may move
//! what went to the branch it deletes; maybe a stranger's open pull request from a fork's branch of the same
//! name as one of them, which is another branch and stays as it was; maybe a branch the host kept, deleted there
//! later; maybe a pull request that a person points elsewhere after the merges; maybe a commit here on the first
//! one since it merged; maybe a stranger's own branch checked out here, whose pull request is open, merged or
//! declined, with one of mine on it.
//! Around it: the cast of `world/cast.rs`, who push, delete, retarget and commit before and in the middle of it, and
//! what lies in the clone from before; `world/judge.rs` holds what came of it and what is said.
//! Held apart: a pull request a person moved to where the host may have, which nobody can tell; a restack that
//! conflicts (the conflict oracle's); a branch fast-forwarded into its parent by hand, which is then an empty
//! branch, and sync keeps those.
//! Reference: which branch sits on which and what each wrote, kept beside the repository.
//! Production path: `stack::{sync, tidy}`, `murdock sync` and every refresh of the list.
//! Prove it rejects: `the_work_check_sees_a_lost_file`; a child put onto a parent that landed too, a parent
//! declined that has a later commit, a pull request left where it was, one moved back that a person moved, a
//! stranger's branch taken for mine, and a sync that says nothing of one that goes elsewhere each fail it. With the
//! cast: a branch somebody deleted made again, and git's own words for one each fail the judges.

mod oracle;
mod support;
mod world;

use murdock_core::forge::fake::opens;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::stack::deed::{Act, Deed};
use murdock_core::stack::{PutsBack, Store, sync_agreed, tidy_agreed, track};
use proptest::prelude::*;
use support::*;
use world::campaign::{Judged, campaign, holds};
use world::cast::When;
use world::pulls::{MOVED_BACK, Pulls, Racing};
use world::{Cast, World, cast};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Into {
    Parent,
    Base,
    Elsewhere,
    /// `git merge --squash` into the parent in this checkout; the branch never had a pull request.
    ParentByHand,
}

fn show(dir: &Path, rev: &str, file: &str) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["show", &format!("{rev}:{file}")])
        .output();
    let out = out.unwrap();
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether `file` is somewhere a person still meets it: landed, on an open pull request, or on a
/// branch here.
fn kept(origin: &Path, work: &Path, forge: &FakeForge, names: &[String], file: &str) -> bool {
    let open: BTreeSet<String> = forge
        .list_open_prs()
        .unwrap()
        .iter()
        .filter(|p| !p.from_fork)
        .map(|p| p.source_branch.clone())
        .collect();
    ["main", "staging"].iter().any(|b| show(origin, b, file).is_some())
        || names
            .iter()
            .any(|b| (open.contains(b) && show(origin, b, file).is_some()) || show(work, b, file).is_some())
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    /// Whether each merge deletes its branch.
    deletes: [bool; 2],
    /// Whether somebody deletes the merged branches the merge kept.
    later: bool,
    fork: Option<prop::sample::Index>,
    /// The one whose pull request a person points at `staging` after the merges: mostly one that sat on the first.
    by_hand: Option<(bool, prop::sample::Index)>,
    /// The first one merged has a commit here since.
    fresh: bool,
    /// A stranger's branch is checked out here with one of mine on it, and how their pull request is.
    bobs: Option<PrState>,
    /// Each branch's parent: an earlier branch counted back, mostly the one before it.
    back: Vec<usize>,
    at: prop::sample::Index,
    into: Into,
    squash: bool,
    late: Option<prop::sample::Index>,
    edits: bool,
    /// Any other branch, or mostly one that sits on the first.
    second: Option<(bool, prop::sample::Index)>,
    theirs: bool,
    full: bool,
}

fn case() -> impl Strategy<Value = Case> {
    use self::Into::{Base, Elsewhere, Parent, ParentByHand};
    let back = prop_oneof![5 => Just(1usize), 1 => Just(2), 1 => Just(9)];
    let on_host = (
        prop::sample::select(ProviderKind::ALL.to_vec()),
        any::<[bool; 2]>(),
        prop::option::weighted(0.3, any::<prop::sample::Index>()),
        any::<bool>(),
    );
    let since = (
        prop::option::weighted(0.3, (prop::bool::weighted(0.7), any::<prop::sample::Index>())),
        prop::bool::weighted(0.2),
        prop::option::weighted(
            0.3,
            prop::sample::select(vec![PrState::Open, PrState::Merged, PrState::Declined]),
        ),
    );
    (
        (on_host, since),
        prop::collection::vec(back, 2..=4),
        any::<prop::sample::Index>(),
        prop_oneof![3 => Just(Parent), 3 => Just(Base), 2 => Just(Elsewhere), 1 => Just(ParentByHand)],
        prop::bool::weighted(0.7),
        prop::option::weighted(0.3, any::<prop::sample::Index>()),
        any::<bool>(),
        prop::option::weighted(0.7, (prop::bool::weighted(0.7), any::<prop::sample::Index>())),
        prop::bool::weighted(0.7),
        prop::bool::weighted(0.7),
    )
        .prop_map(
            |(
                ((host, deletes, fork, later), since),
                back,
                at,
                into,
                squash,
                late,
                edits,
                second,
                theirs,
                full,
            )| Case {
                host,
                deletes,
                later,
                fork,
                by_hand: since.0,
                fresh: since.1,
                bobs: since.2,
                back,
                at,
                into,
                squash,
                late,
                edits,
                second,
                theirs,
                full,
            },
        )
}

fn syncs(c: Case, others: &Cast) -> Judged {
    let Case { host, deletes, later, fork, by_hand, fresh, bobs, back, .. } = c;
    let Case { at, into, squash, late, edits, second, theirs, full, .. } = c;
    let w = World::new(host);
    let World { work, origin, git, .. } = &w;
    let forge = &*w.forge;
    sh(work, &["push", "-q", "origin", "main:staging"]);
    let n = back.len();
    let names: Vec<String> = (0..n).map(|j| format!("b{j}")).collect();
    let parent: Vec<Option<usize>> = back.iter().enumerate().map(|(j, d)| j.checked_sub(*d)).collect();
    let under = |j: usize| {
        let (mut out, mut at) = (Vec::new(), parent[j]);
        while let Some(p) = at {
            out.push(p);
            at = parent[p];
        }
        out
    };
    let pairs: Vec<(usize, usize)> = (0..n).filter_map(|j| parent[j].map(|p| (p, j))).collect();
    let (k, second) = match second {
        Some((true, i)) if !pairs.is_empty() => (i.get(&pairs).0, Some(i.get(&pairs).1)),
        other => (at.index(n), other.map(|(_, i)| i.index(n))),
    };
    // By hand is for a branch nothing sits on, over another: anything else has a pull request.
    let into = match into {
        Into::ParentByHand if parent[k].is_none() || parent.contains(&Some(k)) => Into::Parent,
        i => i,
    };
    let late = late.map(|i| i.index(n)).filter(|l| under(k).contains(l) && into != Into::ParentByHand);
    // What landed with the first has nothing left to merge, and what it went into by hand is not pushed.
    let sits = matches!(into, Into::Base | Into::ParentByHand);
    let merges = |m: &usize| *m != k && !(sits && under(k).contains(m));
    let second = second.filter(merges);
    let merged: Vec<usize> = [k].into_iter().chain(second).collect();
    // A second one that edits the first is a conflict on the host, for a person there.
    let above = second.is_some_and(|m| parent[m] == Some(k));
    // It went into one under the first, which so has something trunk does not.
    let since = second.and_then(|m| parent[m]).filter(|b| under(k).contains(b));
    let edits = edits && late.or(since).is_none() && into != Into::Elsewhere && !above;
    let top = (0..n).rev().find(|j| !merged.contains(j) && !parent.contains(&Some(*j))).filter(|_| theirs);
    let on = |j: usize| parent[j].map_or("main".to_string(), |p| names[p].clone());

    for j in 0..n {
        sh(work, &["checkout", "-q", "-b", &names[j], &on(j)]);
        commit(work, &format!("{}.txt", names[j]), &format!("b{j}\n"), &format!("b{j}: its file"));
        if edits && parent[j] == Some(k) {
            commit(
                work,
                &format!("{}.txt", names[k]),
                &format!("b{k}\nby b{j}\n"),
                &format!("b{j}: edits b{k}"),
            );
        }
        track(git, &names[j], &on(j)).unwrap();
    }
    if let Some(l) = late {
        sh(work, &["checkout", "-q", &names[l]]);
        commit(work, "late.txt", "late\n", &format!("b{l}: after the next was cut"));
    }
    for j in (0..n).filter(|j| *j != k || into != Into::ParentByHand) {
        sh(work, &["push", "-q", "origin", &names[j]]);
        forge.create_pr(&opens(&names[j], &on(j))).unwrap();
        forge.set_source_commit(&names[j], &sh(work, &["rev-parse", &names[j]]));
    }
    if let Some(top) = top {
        forge.set_author(&names[top], "alice");
    }
    sh(work, &["checkout", "-q", "main"]);

    let dest = match into {
        Into::Parent | Into::ParentByHand => on(k),
        Into::Base => "main".into(),
        Into::Elsewhere => "staging".into(),
    };
    if into == Into::ParentByHand {
        sh(work, &["checkout", "-q", &dest]);
        sh(work, &["merge", "--squash", "-q", &names[k]]);
        sh(work, &["commit", "-q", "-m", "squashed by hand"]);
        sh(work, &["checkout", "-q", "main"]);
    }
    let (mut gone, mut went) = (BTreeSet::new(), BTreeMap::new());
    for (m, close_source_branch) in
        merged.iter().copied().zip(deletes).filter(|(m, _)| *m != k || into != Into::ParentByHand)
    {
        let goes = if m == k || parent[m] == Some(k) { dest.clone() } else { on(m) };
        let id = forge.pr(&names[m]).id;
        forge.update_pr_destination(id, &goes).unwrap();
        went.insert(m, goes.clone());
        let head = sh(origin, &["rev-parse", &names[m]]);
        let ahead = sh(origin, &["rev-list", "--count", &format!("{}..{goes}", names[m])]);
        let strategy = match squash || ahead != "0" {
            true => MergeStrategy::Squash,
            false => MergeStrategy::FastForward,
        };
        let req = MergeRequest {
            strategy,
            message: None,
            close_source_branch,
            head: Some(head),
            ..Default::default()
        };
        forge.merge(id, &req).unwrap();
        gone.extend(close_source_branch.then_some(m));
    }
    if later {
        for m in
            merged.iter().copied().filter(|m| (*m != k || into != Into::ParentByHand) && !gone.contains(m))
        {
            forge.deletes(&names[m]);
        }
        gone.extend(merged.iter().copied());
    }

    let fresh = fresh && into != Into::ParentByHand;
    if fresh {
        sh(work, &["checkout", "-q", &names[k]]);
        commit(work, "fresh.txt", "fresh\n", "since it merged");
        sh(work, &["checkout", "-q", "main"]);
    }
    let carried = |j: &usize| merged.contains(j) || (dest == "main" && under(k).contains(j));
    let left: Vec<usize> = (0..n).filter(|j| !carried(j)).collect();
    // Where the host may have taken it to `staging` itself, nobody can tell a person did.
    let hosts = |j: usize| {
        let mut at = parent[j].map(|p| names[p].clone());
        while let Some(m) = at.as_ref().and_then(|b| merged.iter().find(|m| names[**m] == *b)) {
            if host == ProviderKind::Bitbucket || !gone.contains(m) {
                return false;
            }
            at = went.get(m).cloned();
        }
        at.as_deref() == Some("staging")
    };
    let sat: Vec<usize> = left.iter().copied().filter(|j| parent[*j] == Some(k)).collect();
    let by_hand = by_hand.filter(|_| !left.is_empty());
    let by_hand = by_hand
        .map(|(on_it, i)| *i.get(if on_it && !sat.is_empty() { &sat } else { &left }))
        .filter(|j| !hosts(*j));
    if let Some(j) = by_hand {
        forge.set_destination(&names[j], "staging");
    }
    let his = bobs.map(|state| {
        sh(work, &["checkout", "-q", "-b", "bobs", "main"]);
        std::fs::write(work.join("bobs.txt"), "bobs\n").unwrap();
        sh(work, &["add", "bobs.txt"]);
        sh(work, &["commit", "-q", "--author", "Bob <bob@example.com>", "-m", "bobs"]);
        track(git, "bobs", "main").unwrap();
        sh(work, &["checkout", "-q", "-b", "on-bobs"]);
        commit(work, "on-bobs.txt", "mine\n", "on bobs");
        track(git, "on-bobs", "bobs").unwrap();
        sh(work, &["checkout", "-q", "main"]);
        let id = forge.open_from_fork("bob", "bobs", "staging");
        forge.set_source_commit("bobs", &sh(work, &["rev-parse", "bobs"]));
        forge.set_state("bobs", state);
        (id, state)
    });

    let stranger = fork.map(|i| forge.open_from_fork("bob", &names[i.index(n)], "main"));
    let strangers = || stranger.map(|id| forge.get_pr(id).unwrap());
    let as_opened = strangers();

    let run = |full: bool, agreed: &[Deed]| match full {
        true => sync_agreed(git, forge, agreed),
        false => tidy_agreed(git, forge, agreed),
    };
    let scene = others.on(&w, &names);
    let is_under = |a: &str, b: &str| {
        let at = |of: &str| names.iter().position(|n| n == of);
        at(a).zip(at(b)).is_some_and(|(a, b)| under(b).contains(&a))
    };
    let touched = |j: usize| scene.touched(&names[j], is_under);
    scene.half_done(|| run(true, &[]))?;
    scene.now(When::BeforePlan);

    let goes = || forge.list_open_prs().unwrap().into_iter().map(|p| (p.id, p.destination_branch));
    let mut full = full;
    if !full {
        let was: BTreeMap<u64, String> = goes().collect();
        let tidied = tidy_agreed(git, forge, &[]).unwrap();
        for (id, to) in goes().filter(|(id, to)| was[id] != *to && was[id] != "old") {
            let with_it = if dest == "main" { under(k) } else { Vec::new() };
            let sat = merged.iter().chain(&with_it).any(|m| names[*m] == was[&id]);
            prop_assert!(
                sat || !scene.is_calm(),
                "a refresh moved #{id} from {} to {to}: {tidied:?}",
                was[&id]
            );
        }
        // One that goes somewhere else waits for a sync, and what it sat on is here until then.
        let store = Store::load(git).unwrap();
        full = left.iter().filter(|j| store.is_tracked(&names[**j])).any(|j| {
            let on = &store.get(&names[*j]).unwrap().parent;
            let to = forge.pr(&names[*j]).destination_branch;
            // So does one the host took to where that went, which merged as well and is still there.
            let went = merged.iter().any(|m| names[*m] == to && gone.contains(m));
            merged.iter().any(|m| names[*m] == *on) && !went && to != *on
        });
    }
    let run = |agreed: &[Deed]| run(full, agreed);
    scene.history().shows();
    let asked = run(&[]).unwrap();
    prop_assert_eq!(forge.calls("decline"), 0, "closed with no yes; {:?}", asked);
    scene.now(When::BeforePress);
    scene.now(When::BeforeClean);
    let unnamed = scene.unnamed(&[], &asked.lines());
    prop_assert!(unnamed.is_empty(), "{unnamed:?}");
    scene.starts();
    let report = scene.during(|| run(&asked.asks)).unwrap();
    if let Some(stop) = report.stopped.as_ref().filter(|_| scene.is_calm()) {
        // The one with a commit since went into a branch of the stack, which has that merge on origin alone.
        let to_pull = fresh && names.contains(&dest) && stop.reason.contains(&format!("Pull {dest} first"));
        prop_assert!(to_pull, "{report:?}");
        for file in (0..n).map(|j| format!("b{j}.txt")).chain(["fresh.txt".to_string()]) {
            prop_assert!(kept(origin, work, forge, &names, &file), "{file} is gone; {report:?}");
        }
        return Ok(scene.judge((&report, true), &run));
    }

    // One that somebody merged after that was shown is asked about for the first time.
    let twice = report.asks.iter().any(|deed| asked.asks.contains(deed)) && scene.is_settled(&report);
    let twice = twice || scene.is_calm() && !report.asks.is_empty();
    prop_assert!(!twice, "it was told yes, and asks again: {:?}", report);

    prop_assert_eq!(strangers(), as_opened, "a stranger's pull request changed; {:?}", report);

    // Declined: what the merge carried onto the base and nothing merged into since, and nothing else.
    // What went in with one that has a commit since is left open, unless another took it along as well.
    let want: BTreeSet<u64> = match dest == "main" && (!fresh || above) {
        true => under(k)
            .into_iter()
            .filter(|b| ![late, since].contains(&Some(*b)))
            .map(|b| forge.pr(&names[b]).id)
            .collect(),
        false => BTreeSet::new(),
    };
    let is_theirs = |b: &str| (0..n).any(|j| names[j] == b && touched(j));
    let theirs = forge.all_now().into_iter().filter(|p| is_theirs(&p.source_branch));
    let theirs: BTreeSet<u64> = theirs.map(|p| p.id).collect();
    let declined: BTreeSet<u64> = forge.declined().into_iter().collect();
    prop_assert_eq!(&declined - &theirs, &want - &theirs, "declined; {:?}", report);

    // Everybody's work is landed, on an open pull request, or on a branch here.
    for j in (0..n).filter(|j| !touched(*j)) {
        prop_assert!(
            kept(origin, work, forge, &names, &format!("b{j}.txt")),
            "b{j}'s work is gone; {:?}",
            report
        );
    }
    prop_assert!(
        late.is_none_or(touched) || kept(origin, work, forge, &names, "late.txt"),
        "the late commit is gone; {:?}",
        report
    );

    prop_assert!(
        !fresh || touched(k) || kept(origin, work, forge, &names, "fresh.txt"),
        "the commit since is gone; {report:?}"
    );

    // Somebody acted in the middle, and the next one does the rest.
    if report.stopped.is_some() {
        return Ok(scene.judge((&report, true), &run));
    }

    // Who is left points, on the host, at what it sits on here, and still holds its own work.
    let store = Store::load(git).unwrap();
    // What merged waits with somebody's pull request on it, or on one above it, whose move needs a yes.
    let is_moved_off = |d: &Deed, b: usize| matches!(d.act, Act::Move { .. }) && names[b] == d.onto;
    let waits = |j: usize| {
        (merged.contains(&j) || under(k).contains(&j))
            && report.asks.iter().any(|d| under(j).into_iter().chain([j]).any(|b| is_moved_off(d, b)))
    };
    for m in merged.iter().filter(|m| !touched(**m) && !waits(**m)) {
        let kept = store.is_tracked(&names[*m]);
        let has_more = fresh && *m == k;
        prop_assert_eq!(kept, has_more, "b{} is still here: {:?}", m, report);
    }
    let of_mine = |b: &String| {
        names.iter().position(|n| n == b).is_some_and(|j| !touched(j) && !waits(j))
            && !(fresh && *b == names[k])
    };
    for (b, t) in store.branches.iter().filter(|(b, _)| of_mine(b)) {
        let pr = forge.pr(b);
        prop_assert_eq!(pr.state, PrState::Open);
        if by_hand.is_some_and(|j| names[j] == *b) {
            prop_assert_eq!(&pr.destination_branch, "staging", "{} was put there; {:?}", b, report);
        }
        let told = full && report.lines().iter().any(|l| l.starts_with(&format!("#{} goes to ", pr.id)));
        // It shows the commit since where its own branch has that and the one it goes to does not.
        let there = |b: &str| show(origin, b, "a.txt").is_some();
        let has = |b: &str| show(origin, b, "fresh.txt").is_some();
        let to = pr.destination_branch.as_str();
        let right = to == t.parent && there(to) && (has(to) || !has(b));
        // A refresh of the list says nothing of it.
        let quiet = !full && (fresh || by_hand.is_some());
        prop_assert!(right || told || quiet, "{b} goes elsewhere: {report:?}");
        prop_assert!(show(work, b, &format!("{b}.txt")).is_some(), "{b} lost its own file; {report:?}");
    }
    // After a sync, what sat on the merged branch sits on its parent, the merged work under it.
    if full {
        for j in
            (0..n).filter(|j| !touched(*j) && parent[*j] == Some(k) && !fresh && store.is_tracked(&names[*j]))
        {
            let p = &store.get(&names[j]).unwrap().parent;
            prop_assert!(
                git.is_ancestor(p, &names[j]) || scene.trunk_moved(),
                "b{j} is not on {p}; {report:?}"
            );
            if matches!(into, Into::Parent) || (dest == "main" && late.or(since).is_none()) {
                let there = show(work, &names[j], &format!("b{k}.txt"));
                let mine = if edits { format!("b{k}\nby b{j}\n") } else { format!("b{k}\n") };
                prop_assert_eq!(there, Some(mine), "b{} over the merged b{}; {:?}", j, k, report);
            }
        }
    }

    if bobs.is_some() {
        prop_assert!(store.is_tracked("bobs"), "bob's branch here is left alone; {:?}", report);
        prop_assert_eq!(&store.get("on-bobs").unwrap().parent, "bobs", "what sits on it; {:?}", report);
    }

    // Run again, it may note that a branch already holds its new parent (`heal`) or is kept, and no more.
    if scene.is_settled(&report) {
        let refs = || sh(work, &["for-each-ref", "refs/heads", "refs/remotes"]);
        let (before, calls) = (refs(), (forge.calls("decline"), forge.calls("update_pr_destination")));
        let again = run(&[]).unwrap();
        prop_assert!(again.stopped.is_none(), "{again:?}");
        let notes = |l: &String| {
            // It says so again of one that is closed with a commit since, and moves nothing.
            let draft = |b: &str| {
                again.done.iter().any(|d| d.starts_with(&format!("{b}: ")) && d.ends_with("a new draft"))
            };
            let since = l.ends_with("a new draft") || l.strip_suffix(": restacked").is_some_and(draft);
            let astray = l.starts_with('#') && l.contains(" goes to ");
            since || astray || l.ends_with("base updated")
        };
        prop_assert!(again.done.iter().all(notes), "a second run did more: {again:?}; the first: {report:?}");
        prop_assert!(
            again.left.iter().all(|l| report.left.contains(l) || is_theirs(&l.branch)),
            "it left more: {again:?}; {report:?}"
        );
        // Commits made by somebody on what had merged are put on its base by this one.
        let puts_on = !scene.is_calm() && again.done.iter().any(|l| l.ends_with("a new draft"));
        prop_assert!(puts_on || refs() == before, "it moved something: {again:?}; the first: {report:?}");
        prop_assert_eq!((forge.calls("decline"), forge.calls("update_pr_destination")), calls);
    }
    let found = scene.judge((&report, true), &run);

    if let Some((his, state)) = his.filter(|_| scene.is_settled(&report)) {
        let went = submit_all(git, forge, &asks_nobody(git));
        let sent = sh(origin, &["log", "--all", "--author=bob@example.com", "--format=%s"]);
        let untold = went.as_ref().err().and_then(|e| e.downcast_ref::<PutsBack>());
        let about: Vec<u64> =
            untold.iter().flat_map(|e| &e.0).filter_map(|b| Some(b.theirs.as_ref()?.pr)).collect();
        prop_assert_eq!(about.contains(&his), state == PrState::Open, "{:?}", went);
        let known = about.iter().all(|id| *id == his || Some(*id) == stranger);
        prop_assert!(known, "asked about another: {went:?}");
        prop_assert!(untold.is_none() || sent.is_empty(), "bob's commits went to origin: {sent}");
    }
    Ok(found)
}

fn cases() -> BoxedStrategy<(Case, Cast)> {
    (case(), cast()).boxed()
}

/// `just others`.
#[test]
fn others_around_a_sync() {
    campaign(cases, |(c, others)| syncs(c, &others));
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn sync_retires_what_landed_and_nothing_else((c, others) in cases()) {
        holds(syncs(c, &others))?;
    }
}

/// The one case of a line of `n` branches on Bitbucket whose pull request at `at` merges into its parent, and then the
/// one at `second`. `with` says the rest.
fn one_case(n: usize, (at, second): (usize, usize), with: impl FnOnce(&mut Case)) -> Case {
    use proptest::strategy::ValueTree;
    let mut c = Case {
        host: ProviderKind::Bitbucket,
        deletes: [false; 2],
        later: false,
        fork: None,
        by_hand: None,
        fresh: false,
        bobs: None,
        back: vec![1; n],
        at: nth(n, at),
        into: Into::Parent,
        squash: false,
        late: None,
        edits: false,
        second: Some((false, nth(n, second))),
        theirs: false,
        full: false,
    };
    fn nth(n: usize, j: usize) -> prop::sample::Index {
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        let mut any = || any::<prop::sample::Index>().new_tree(&mut runner).unwrap().current();
        std::iter::repeat_with(&mut any).find(|i| i.index(n) == j).unwrap()
    }
    with(&mut c);
    c
}

/// `b0 ← b1 ← b2 ← b3`: `b2` is squashed into `b1`, which has a commit since, and then `b1` goes into `b0`.
fn into_one_that_merged_after(squash: bool, deletes: bool, theirs: bool) {
    let c = one_case(4, (2, 1), |c| {
        (c.squash, c.deletes, c.theirs, c.full) = (squash, [deletes; 2], theirs, theirs);
        c.late = Some(c.second.unwrap().1);
    });
    holds(syncs(c, &Cast::default())).unwrap();
}

/// `b0 ← b1 ← b2`: `b0` merged into trunk, is gone from origin and has a commit since here, and then `b1` merged. One
/// yes takes somebody else's `b2` to trunk, not to `b0` first.
#[test]
fn one_yes_points_it_at_where_it_ends() {
    let c = one_case(3, (0, 1), |c| (c.later, c.fresh, c.theirs, c.full) = (true, true, true, true));
    holds(syncs(c, &Cast::default())).unwrap();
}

#[test]
fn what_went_into_one_that_was_then_fast_forwarded_is_retired_at_once() {
    into_one_that_merged_after(false, true, false);
}

#[test]
fn a_yes_holds_where_the_host_kept_the_branch_of_one_that_merged_after() {
    into_one_that_merged_after(true, false, true);
}

#[test]
#[ignore = "docs/oracle.md, Open: What went into one that was taken off trunk is told of by the next clean-up"]
fn one_clean_up_tells_of_what_went_into_one_that_was_taken_off_trunk() {
    let w = World::new(ProviderKind::Bitbucket);
    for (b, on) in [("low", "main"), ("high", "low")] {
        sh(&w.work, &["checkout", "-q", "-b", b, on]);
        adds(&w.work, &format!("{b}-1"));
        track(&w.git, b, on).unwrap();
        sh(&w.work, &["push", "-q", "origin", b]);
        w.forge.create_pr(&opens(b, on)).unwrap();
        w.forge.set_source_commit(b, &sh(&w.work, &["rev-parse", b]));
    }
    let merge = |b: &str, strategy, close_source_branch| {
        let head = Some(sh(&w.origin, &["rev-parse", b]));
        let how = MergeRequest { strategy, head, close_source_branch, ..Default::default() };
        w.forge.merge(w.forge.pr(b).id, &how).unwrap();
    };
    merge("high", MergeStrategy::FastForward, false);
    sh(&w.work, &["checkout", "-q", "high"]);
    commit(&w.work, "fresh.txt", "fresh\n", "since it merged");
    sh(&w.work, &["checkout", "-q", "main"]);
    let said = || sync_agreed(&w.git, &*w.forge, &[]).unwrap().lines();
    said();
    let was = sh(&w.origin, &["rev-parse", "main"]);
    merge("low", MergeStrategy::Squash, true);
    sh(&w.origin, &["update-ref", "refs/heads/main", &was]);
    let (first, then) = (said(), said());
    let about = |all: &[String]| all.iter().any(|l| l.starts_with("high is kept"));
    assert_eq!(about(&first), about(&then), "first: {first:?}, then: {then:?}");
}

/// #1 is pointed at `staging` and merges there, and GitHub takes #2 along. Nobody chose that place for #2, so it may go
/// where its branch sits. Where a person put it somewhere after that, or it went there with no merge, it may not.
#[test]
fn the_judge_knows_a_place_a_person_chose_from_one_the_host_did() {
    let judged = |merges: bool, then: Option<&str>| {
        let forge = FakeForge::new(ProviderKind::GitHub);
        let ids =
            [("low", "main"), ("high", "low")].map(|(b, on)| forge.create_pr(&opens(b, on)).unwrap().id);
        let mut pulls = Pulls::default();
        pulls.begins(forge.all_now(), Default::default());
        pulls.plans();
        forge.set_destination("low", "staging");
        pulls.theirs(forge.all_now(), (&BTreeSet::new(), &BTreeSet::new()), Racing::No);
        let gone: BTreeSet<String> = merges.then(|| "low".to_string()).into_iter().collect();
        match merges {
            true => {
                let how = MergeRequest { close_source_branch: true, ..Default::default() };
                forge.merge(ids[0], &how).unwrap();
                assert_eq!(forge.pr("high").destination_branch, "staging", "the host took it along");
            }
            false => forge.set_destination("high", "staging"),
        }
        pulls.theirs(forge.all_now(), (&BTreeSet::new(), &gone), Racing::No);
        if let Some(to) = then {
            forge.set_destination("high", to);
            pulls.theirs(forge.all_now(), (&BTreeSet::new(), &BTreeSet::new()), Racing::No);
        }
        forge.set_destination("high", "main");
        pulls.ours(forge.all_now(), &BTreeSet::new());
        pulls.unnamed(&[]).iter().filter(|d| d.kind == MOVED_BACK).count()
    };
    assert_eq!([judged(true, None), judged(true, Some("release")), judged(false, None)], [0, 1, 1]);
}

/// A branch merged into one that is then thrown away is what the law is for: the check says so.
#[test]
fn the_work_check_sees_a_lost_file() {
    let (t, work, _git) = repo();
    let origin = t.path().join("origin.git");
    sh(&work, &["push", "-q", "origin", "main:staging"]);
    sh(&work, &["checkout", "-q", "-b", "b0"]);
    commit(&work, "b0.txt", "b0\n", "b0");
    sh(&work, &["push", "-q", "origin", "b0"]);
    sh(&work, &["checkout", "-q", "main"]);
    let (forge, names) = (FakeForge::new(ProviderKind::Bitbucket), vec!["b0".to_string()]);
    assert!(kept(&origin, &work, &forge, &names, "b0.txt"));
    sh(&work, &["branch", "-D", "b0"]);
    assert!(!kept(&origin, &work, &forge, &names, "b0.txt"), "origin's leftover branch is nobody's work");
}
