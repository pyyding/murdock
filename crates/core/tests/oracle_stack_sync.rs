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
//! Held apart: a pull request a person moved to where the host may have, which nobody can tell; a restack that conflicts (the conflict oracle's); a branch fast-forwarded into its
//! parent by hand, which is then an empty branch, and sync keeps those; a branch that went into one that merged
//! after it (Open): what one that sat on it holds then, and all of it where that one was fast-forwarded into a
//! branch still open or its own branch is still on the host.
//! Reference: which branch sits on which and what each wrote, kept beside the repository.
//! Production path: `stack::{sync, tidy}`, `murdock sync` and every refresh of the list.
//! Prove it rejects: `the_work_check_sees_a_lost_file`; a child put onto a parent that landed too, a parent
//! declined that has a later commit, a pull request left where it was, one moved back that a person moved, a
//! stranger's branch taken for mine, and a sync that says nothing of one that goes elsewhere each fail it.

mod oracle;
mod support;

use murdock_core::forge::fake::opens;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::stack::deed::Deed;
use murdock_core::stack::{PutsBack, Store, submit_all, sync_agreed, tidy_agreed, track};
use proptest::prelude::*;
use support::*;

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

/// `left_out`: what is Open is checked too.
fn syncs(c: Case, left_out: bool) -> Result<(), TestCaseError> {
    let Case { host, deletes, later, fork, by_hand, fresh, bobs, back, .. } = c;
    let Case { at, into, squash, late, edits, second, theirs, full, .. } = c;
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    sh(&work, &["push", "-q", "origin", "main:staging"]);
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

    let forge = FakeForge::new(host);
    forge.moves_refs(&origin);
    for j in 0..n {
        sh(&work, &["checkout", "-q", "-b", &names[j], &on(j)]);
        commit(&work, &format!("{}.txt", names[j]), &format!("b{j}\n"), &format!("b{j}: its file"));
        if edits && parent[j] == Some(k) {
            commit(
                &work,
                &format!("{}.txt", names[k]),
                &format!("b{k}\nby b{j}\n"),
                &format!("b{j}: edits b{k}"),
            );
        }
        track(&git, &names[j], &on(j)).unwrap();
    }
    if let Some(l) = late {
        sh(&work, &["checkout", "-q", &names[l]]);
        commit(&work, "late.txt", "late\n", &format!("b{l}: after the next was cut"));
    }
    for j in (0..n).filter(|j| *j != k || into != Into::ParentByHand) {
        sh(&work, &["push", "-q", "origin", &names[j]]);
        forge.create_pr(&opens(&names[j], &on(j))).unwrap();
        forge.set_source_commit(&names[j], &sh(&work, &["rev-parse", &names[j]]));
    }
    if let Some(top) = top {
        forge.set_author(&names[top], "alice");
    }
    sh(&work, &["checkout", "-q", "main"]);

    let dest = match into {
        Into::Parent | Into::ParentByHand => on(k),
        Into::Base => "main".into(),
        Into::Elsewhere => "staging".into(),
    };
    if into == Into::ParentByHand {
        sh(&work, &["checkout", "-q", &dest]);
        sh(&work, &["merge", "--squash", "-q", &names[k]]);
        sh(&work, &["commit", "-q", "-m", "squashed by hand"]);
        sh(&work, &["checkout", "-q", "main"]);
    }
    // Squashed with a commit of the host's that was never here: that branch is kept, and says so.
    let mut unseen = BTreeSet::new();
    let (mut gone, mut went) = (BTreeSet::new(), BTreeMap::new());
    for (m, close_source_branch) in
        merged.iter().copied().zip(deletes).filter(|(m, _)| *m != k || into != Into::ParentByHand)
    {
        let goes = if m == k || parent[m] == Some(k) { dest.clone() } else { on(m) };
        let id = forge.pr(&names[m]).id;
        forge.update_pr_destination(id, &goes).unwrap();
        went.insert(m, goes.clone());
        let head = sh(&origin, &["rev-parse", &names[m]]);
        let ahead = sh(&origin, &["rev-list", "--count", &format!("{}..{goes}", names[m])]);
        let strategy = match squash || ahead != "0" {
            true => MergeStrategy::Squash,
            false => MergeStrategy::FastForward,
        };
        let ended_unseen = !git.has_commit(&head);
        // docs/oracle.md, Open: a branch that went into one that merged after it. Where that one was then
        // fast-forwarded into a branch still open, or is still on the host, a sync brings that up and has the
        // commit for the next one.
        let brought_up = strategy == MergeStrategy::FastForward && goes != "main";
        if ended_unseen && (brought_up || !close_source_branch) {
            prop_assume!(left_out);
        }
        if ended_unseen && strategy == MergeStrategy::Squash {
            unseen.insert(names[m].clone());
        }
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
        sh(&work, &["checkout", "-q", &names[k]]);
        commit(&work, "fresh.txt", "fresh\n", "since it merged");
        sh(&work, &["checkout", "-q", "main"]);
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
        sh(&work, &["checkout", "-q", "-b", "bobs", "main"]);
        std::fs::write(work.join("bobs.txt"), "bobs\n").unwrap();
        sh(&work, &["add", "bobs.txt"]);
        sh(&work, &["commit", "-q", "--author", "Bob <bob@example.com>", "-m", "bobs"]);
        track(&git, "bobs", "main").unwrap();
        sh(&work, &["checkout", "-q", "-b", "on-bobs"]);
        commit(&work, "on-bobs.txt", "mine\n", "on bobs");
        track(&git, "on-bobs", "bobs").unwrap();
        sh(&work, &["checkout", "-q", "main"]);
        let id = forge.open_from_fork("bob", "bobs", "staging");
        forge.set_source_commit("bobs", &sh(&work, &["rev-parse", "bobs"]));
        forge.set_state("bobs", state);
        (id, state)
    });

    let stranger = fork.map(|i| forge.open_from_fork("bob", &names[i.index(n)], "main"));
    let strangers = || stranger.map(|id| forge.get_pr(id).unwrap());
    let as_opened = strangers();

    let goes = || forge.list_open_prs().unwrap().into_iter().map(|p| (p.id, p.destination_branch));
    let mut full = full;
    if !full {
        let was: BTreeMap<u64, String> = goes().collect();
        let tidied = tidy_agreed(&git, &forge, &[]).unwrap();
        for (id, to) in goes().filter(|(id, to)| was[id] != *to) {
            let with_it = if dest == "main" { under(k) } else { Vec::new() };
            let sat = merged.iter().chain(&with_it).any(|m| names[*m] == was[&id]);
            prop_assert!(sat, "a refresh moved #{id} from {} to {to}: {tidied:?}", was[&id]);
        }
        // One that goes somewhere else waits for a sync, and what it sat on is here until then.
        let store = Store::load(&git).unwrap();
        full = left.iter().any(|j| {
            let on = &store.get(&names[*j]).unwrap().parent;
            let to = forge.pr(&names[*j]).destination_branch;
            merged.iter().any(|m| names[*m] == *on) && !merged.iter().any(|m| names[*m] == to) && to != *on
        });
    }
    let run = |agreed: &[Deed]| match full {
        true => sync_agreed(&git, &forge, agreed),
        false => tidy_agreed(&git, &forge, agreed),
    };
    let asked = run(&[]).unwrap();
    prop_assert_eq!(forge.calls("decline"), 0, "closed with no yes; {:?}", asked);
    let report = run(&asked.asks).unwrap();
    if let Some(stop) = &report.stopped {
        // The one with a commit since went into a branch of the stack, which has that merge on origin alone.
        let to_pull = fresh && names.contains(&dest) && stop.reason.contains(&format!("Pull {dest} first"));
        prop_assert!(to_pull, "{report:?}");
        for file in (0..n).map(|j| format!("b{j}.txt")).chain(["fresh.txt".to_string()]) {
            prop_assert!(kept(&origin, &work, &forge, &names, &file), "{file} is gone; {report:?}");
        }
        return Ok(());
    }

    prop_assert!(report.asks.is_empty(), "it was told yes, and asks again: {:?}", report);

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
    prop_assert_eq!(forge.declined().into_iter().collect::<BTreeSet<_>>(), want, "declined; {:?}", report);

    // Everybody's work is landed, on an open pull request, or on a branch here.
    for j in 0..n {
        prop_assert!(
            kept(&origin, &work, &forge, &names, &format!("b{j}.txt")),
            "b{j}'s work is gone; {:?}",
            report
        );
    }
    prop_assert!(
        late.is_none() || kept(&origin, &work, &forge, &names, "late.txt"),
        "the late commit is gone; {:?}",
        report
    );

    prop_assert!(
        !fresh || kept(&origin, &work, &forge, &names, "fresh.txt"),
        "the commit since is gone; {report:?}"
    );

    // Who is left points, on the host, at what it sits on here, and still holds its own work.
    let store = Store::load(&git).unwrap();
    for m in &merged {
        let kept = store.is_tracked(&names[*m]);
        let has_more = unseen.contains(&names[*m]) || (fresh && *m == k);
        prop_assert_eq!(kept, has_more, "b{} is still here: {:?}", m, report);
    }
    let of_mine = |b: &String| names.contains(b) && !unseen.contains(b) && !(fresh && *b == names[k]);
    for (b, t) in store.branches.iter().filter(|(b, _)| of_mine(b)) {
        let pr = forge.pr(b);
        prop_assert_eq!(pr.state, PrState::Open);
        if by_hand.is_some_and(|j| names[j] == *b) {
            prop_assert_eq!(&pr.destination_branch, "staging", "{} was put there; {:?}", b, report);
        }
        let told = full && report.done.iter().any(|l| l.starts_with(&format!("#{} goes to ", pr.id)));
        // It shows the commit since where its own branch has that and the one it goes to does not.
        let there = |b: &str| show(&origin, b, "a.txt").is_some();
        let has = |b: &str| show(&origin, b, "fresh.txt").is_some();
        let to = pr.destination_branch.as_str();
        let right = to == t.parent && there(to) && (has(to) || !has(b));
        // A refresh of the list says nothing of it.
        let quiet = !full && (fresh || by_hand.is_some() || unseen.contains(&t.parent));
        prop_assert!(right || told || quiet, "{b} goes elsewhere: {report:?}");
        prop_assert!(show(&work, b, &format!("{b}.txt")).is_some(), "{b} lost its own file; {report:?}");
    }
    // After a sync, what sat on the merged branch sits on its parent, the merged work under it.
    if full {
        for j in (0..n).filter(|j| parent[*j] == Some(k) && !fresh && store.is_tracked(&names[*j])) {
            let p = &store.get(&names[j]).unwrap().parent;
            prop_assert!(git.is_ancestor(p, &names[j]), "b{j} is not on {p}; {report:?}");
            // docs/oracle.md, Open: a branch that went into one that merged after it.
            if unseen.contains(p) {
                continue;
            }
            if matches!(into, Into::Parent) || (dest == "main" && late.or(since).is_none()) {
                let there = show(&work, &names[j], &format!("b{k}.txt"));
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
    let refs = || sh(&work, &["for-each-ref", "refs/heads", "refs/remotes"]);
    let (before, calls) = (refs(), (forge.calls("decline"), forge.calls("update_pr_destination")));
    let again = run(&[]).unwrap();
    prop_assert!(again.stopped.is_none(), "{again:?}");
    let notes = |l: &String| {
        // It says so again of one merged with a commit since, and moves nothing.
        let since =
            fresh && l.starts_with(&names[k]) && (l.ends_with("a new draft") || l.ends_with(": restacked"));
        let astray = l.starts_with('#') && l.contains(" goes to ");
        since || astray || l.ends_with("base updated")
    };
    prop_assert!(again.done.iter().all(notes), "a second run did more: {again:?}; the first: {report:?}");
    prop_assert!(again.left.iter().all(|l| report.left.contains(l)), "it left more: {again:?}; {report:?}");
    prop_assert_eq!(refs(), before);
    prop_assert_eq!((forge.calls("decline"), forge.calls("update_pr_destination")), calls);

    if let Some((his, state)) = his {
        let went = submit_all(&git, &forge, &asks_nobody(&git));
        let sent = sh(&origin, &["log", "--all", "--author=bob@example.com", "--format=%s"]);
        let untold = went.as_ref().err().and_then(|e| e.downcast_ref::<PutsBack>());
        let about: Vec<u64> =
            untold.iter().flat_map(|e| &e.0).map(|b| b.theirs.as_ref().unwrap().pr).collect();
        prop_assert_eq!(about.contains(&his), state == PrState::Open, "{:?}", went);
        let known = about.iter().all(|id| *id == his || Some(*id) == stranger);
        prop_assert!(known, "asked about another: {went:?}");
        prop_assert!(untold.is_none() || sent.is_empty(), "bob's commits went to origin: {sent}");
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn sync_retires_what_landed_and_nothing_else(c in case()) {
        syncs(c, false)?;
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
    syncs(c, true).unwrap();
}

/// `b0 ← b1 ← b2`: `b0` merged into trunk, is gone from origin and has a commit since here, and then `b1` merged. One
/// yes takes somebody else's `b2` to trunk, not to `b0` first.
#[test]
fn one_yes_points_it_at_where_it_ends() {
    let c = one_case(3, (0, 1), |c| (c.later, c.fresh, c.theirs, c.full) = (true, true, true, true));
    syncs(c, false).unwrap();
}

#[test]
#[ignore = "docs/oracle.md, Open: A branch that went into one that merged after it"]
fn what_went_into_one_that_was_then_fast_forwarded_is_retired_at_once() {
    into_one_that_merged_after(false, true, false);
}

#[test]
#[ignore = "docs/oracle.md, Open: A branch that went into one that merged after it"]
fn a_yes_holds_where_the_host_kept_the_branch_of_one_that_merged_after() {
    into_one_that_merged_after(true, false, true);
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
