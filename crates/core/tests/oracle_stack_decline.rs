//! Law: once a pull request is declined, every open one that went to its branch goes onto what it went onto, and no
//! other went anywhere; no branch moved, here or on origin; the record of the stack says what the host says; and the
//! next restack keeps every commit. Where the host refused a write, it is not declined, and what is said of the rest is
//! what the host has (`stack::decline`). Left alone, only it closes. On the host's own stacks, all that are left of a
//! line are one again.
//!
//! Source: `docs/stacking-model.md` decision 35.
//! Domain: two to five branches in any tree on trunk, one or two commits each, each with an open pull request, some of
//! them somebody else's and some not tracked here; on each host, and on GitHub maybe linked from the bottom up; beside
//! them one from a fork's branch of the same name, and one of a branch that is only here; any of them declined, moving
//! what stands on it or not; what it goes onto amended since, with nothing restacked; any one write to the host
//! refused, unanswered and not made, or made with its answer lost.
//! Held apart: a branch others build on, which has a test of its own below; two people at once (`Changed`); one that
//! stands on an older copy of the declined one, or on one we have no record of whose own base was amended, which
//! `docs/oracle.md` has under Open.
//! Reference: the tree as the case has it, `onto[c]` of a child becoming `onto[k]`.
//! Production path: `decline::{plan, run, next}`, which the window and the command call.
//! Prove it rejects: `a_plan_that_forgets_one_would_fail`.

mod oracle;
mod support;

use std::collections::BTreeMap;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::decline::{Holds, next, plan, run};
use murdock_core::stack::deed::Changed;
use murdock_core::stack::{Store, submit_all, track, update};
use proptest::prelude::*;
use support::*;

type Goes = BTreeMap<u64, (PrState, String)>;

fn on_host(forge: &FakeForge, ids: &[u64]) -> Goes {
    ids.iter().map(|id| forge.get_pr(*id).unwrap()).map(|p| (p.id, (p.state, p.destination_branch))).collect()
}

/// What the host has once `k` is declined, by the tree alone.
fn wanted(before: &Goes, (k, branch, onto): (u64, &str, &str), moves: bool) -> Goes {
    let mut after = before.clone();
    for (id, (state, goes)) in &mut after {
        if *id == k {
            *state = PrState::Declined;
        } else if moves && goes == branch {
            *goes = onto.to_string();
        }
    }
    after
}

#[derive(Debug, Clone, Copy)]
enum Fail {
    None,
    /// The nth retarget, or the decline.
    Move(usize, &'static str),
    Decline(&'static str),
}

fn fails() -> impl Strategy<Value = Fail> {
    let how = prop::sample::select(vec!["422 not that one", "timeout", "lost"]);
    prop_oneof![
        4 => Just(Fail::None),
        2 => (1..=3usize, how.clone()).prop_map(|(n, how)| Fail::Move(n, how)),
        1 => how.prop_map(Fail::Decline),
    ]
}

/// Each branch with what it is on: any earlier one, or trunk.
fn trees() -> impl Strategy<Value = Vec<(usize, usize, bool, bool)>> {
    let one =
        (any::<prop::sample::Index>(), 1..=2usize, prop::bool::weighted(0.2), prop::bool::weighted(0.2));
    prop::collection::vec(one, 2..=5).prop_map(|all| {
        // Half the time on the one before it, so that long lines are as common as wide trees.
        let on = |i: usize, at: prop::sample::Index| if at.index(2) == 0 { i } else { at.index(i + 1) };
        all.into_iter()
            .enumerate()
            .map(|(i, (at, n, theirs, untracked))| (on(i, at), n, theirs, untracked))
            .collect()
    })
}

fn refs(work: &std::path::Path, git: &Recording) -> (String, String) {
    let origin = git.remote_url("origin").unwrap();
    (heads(work), heads(std::path::Path::new(&origin)))
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: oracle::config().cases / 32, ..oracle::config() })]

    #[test]
    fn what_stands_on_a_declined_one_goes_onto_what_it_went_onto(
        tree in trees(),
        k in any::<prop::sample::Index>(),
        host in prop::sample::select(ProviderKind::ALL.to_vec()),
        linked in 0..=5usize,
        moves in prop::bool::weighted(0.8),
        fail in fails(),
        amended in prop::bool::weighted(0.3),
    ) {
        let (_t, work, git) = repo();
        let forge = FakeForge::new(host);
        let stacks = host == ProviderKind::GitHub && linked > 1;
        if stacks {
            forge.links_stacks();
        }
        let name = |i: usize| if i == 0 { "main".to_string() } else { format!("b{i}") };
        for (i, (on, n, ..)) in tree.iter().enumerate() {
            sh(&work, &["checkout", "-q", "-b", &name(i + 1), &name(*on)]);
            for c in 0..*n {
                commit(&work, &format!("b{}", i + 1), &format!("{c}\n"), &format!("b{}: {c}", i + 1));
            }
            track(&git, &name(i + 1), &name(*on)).unwrap();
        }
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        forge.unlink();
        let id = |i: usize| forge.pr(&name(i)).id;
        let k = 1 + k.index(tree.len());
        // A line of it up from trunk.
        let line: Vec<usize> = (1..=tree.len()).scan(0, |under, i| Some((tree[i - 1].0 == *under).then(|| { *under = i; i }))).flatten().take(linked).collect();
        let is_linked = stacks && line.len() > 1;
        if is_linked {
            forge.link_stack(&line.iter().map(|i| id(*i)).collect::<Vec<_>>(), "main").unwrap();
        }
        let mut store = Store::load(&git).unwrap();
        for (i, (_, _, theirs, untracked)) in tree.iter().enumerate() {
            let b = name(i + 1);
            if *theirs {
                forge.set_author(&b, "Astrid");
            }
            if *untracked {
                store.branches.remove(&b);
            }
        }
        store.save(&git, "as the case has it").unwrap();
        // Neither is on it: a fork's branch has the name alone, and this one was never sent.
        let fork = forge.open_from_fork("Bo", &name(k), "main");
        sh(&work, &["checkout", "-q", "-b", "here", &name(k)]);
        commit(&work, "here", "x\n", "here");
        track(&git, "here", &name(k)).unwrap();

        // What it goes onto was amended since, and nothing is restacked yet.
        let under = tree[k - 1].0;
        let old = sh(&work, &["rev-parse", &name(under)]);
        let amended = amended && under > 0 && !tree[k - 1].3;
        if amended {
            sh(&work, &["checkout", "-q", &name(under)]);
            std::fs::write(work.join(name(under)), "amended\n").unwrap();
            sh(&work, &["commit", "-qa", "--amend", "--no-edit"]);
            sh(&work, &["checkout", "-q", "here"]);
        }

        let all: Vec<u64> = (1..=tree.len()).map(id).chain([fork]).collect();
        let (before, stood) = (on_host(&forge, &all), refs(&work, &git));
        let (me, onto) = ((id(k), name(k)), name(tree[k - 1].0));
        let on_it: Vec<usize> = (1..=tree.len()).filter(|c| tree[c - 1].0 == k).collect();
        let commits = |i: usize| sh(&work, &["log", "--format=%s", &format!("main..{}", name(i))]);
        let work_of: Vec<String> = (1..=tree.len()).map(commits).collect();
        let record = || Store::load(&git).unwrap();
        let was = record();
        let rows = infos(&git, &forge);
        let shown = next(&rows.iter().collect::<Vec<_>>(), &me.1);

        let p = plan(Some(&git), &forge, me.0, &[]).unwrap();
        let mut ids = p.ids();
        ids.sort();
        prop_assert_eq!(&ids, &on_it.iter().map(|c| id(*c)).collect::<Vec<_>>());
        prop_assert_eq!(p.asks(), on_it.iter().any(|c| tree[c - 1].2));
        for g in &p.goes {
            prop_assert_eq!(g.holds, Holds::Of { has: tree[k - 1].1, all: tree[k - 1].1 }, "{:?}", g);
        }
        // Where a page is shown after it, it is of one that stood on it.
        prop_assert!(shown.is_none_or(|id| ids.contains(&id)) && shown.is_some() == !ids.is_empty(), "{:?} of {:?}", shown, ids);

        match fail {
            Fail::None => {}
            Fail::Move(n, how) => forge.refuse_next("update_pr_destination", n, how),
            Fail::Decline(how) => forge.refuse_next("decline", 1, how),
        }
        let ran = run(Some(&git), &forge, &p, moves, &[]);
        let after = on_host(&forge, &all);
        prop_assert_eq!(refs(&work, &git), stood, "no branch moves");
        let refused = match fail {
            Fail::Move(n, how) => moves && how != "lost" && n <= on_it.len(),
            Fail::Decline(how) => how != "lost",
            Fail::None => false,
        };
        let want = wanted(&before, (me.0, &me.1, &onto), moves);
        let now = record();
        if !refused {
            let ran = ran.as_ref().unwrap();
            prop_assert!(ran.stopped.is_none(), "{:?}", ran);
            prop_assert_eq!(&after, &want);
        } else {
            let said = match &ran {
                Ok(ran) => {
                    prop_assert!(ran.stopped.is_some());
                    ran.describe()
                }
                Err(e) => {
                    let said = format!("{e:#}");
                    prop_assert!(on_it.is_empty() || !moves || said.contains("nothing was changed"), "{}", said);
                    prop_assert_eq!(&after, &before);
                    prop_assert_eq!(&now.branches, &was.branches);
                    said
                }
            };
            prop_assert_eq!(&after[&me.0], &before[&me.0], "it is not declined: {}", said);
            for (id, at) in &after {
                prop_assert!(*at == before[id] || *at == want[id], "{} went somewhere else", id);
                if ran.is_ok() && ids.contains(id) {
                    let told = said.contains(&format!("#{id} now goes onto {onto}"));
                    prop_assert_eq!(told, *at == want[id], "{}: {}", id, said);
                }
            }
        }
        // The record and the host say one thing of all that are tracked, and what is only here stays.
        for i in 1..=tree.len() {
            let goes = &after[&id(i)].1;
            if let Some(t) = now.get(&name(i)) {
                prop_assert_eq!(&t.parent, goes);
                let went = on_it.contains(&i) && *goes == onto;
                let base = match (went, amended) {
                    (false, _) => was.get(&name(i)).unwrap().base.clone(),
                    (true, true) => old.clone(),
                    (true, false) => sh(&work, &["merge-base", goes, &name(i)]),
                };
                prop_assert_eq!(&t.base, &base);
            }
        }
        prop_assert_eq!(now.get("here"), was.get("here"));
        prop_assert_eq!(now.get(&me.1), was.get(&me.1));

        if !refused && is_linked && moves && line.contains(&k) && !on_it.is_empty() {
            // One line of what is left, by the first that went.
            let first = p.goes.iter().find(|g| line.contains(&(1..=tree.len()).find(|i| id(*i) == g.deed.pr).unwrap()));
            if let Some(first) = first {
                let held = |id: u64| forge.get_pr(id).unwrap().stack.map(|s| s.number);
                let left: Vec<u64> = line.iter().filter(|i| **i != k).map(|i| id(*i)).collect();
                // With what is beside it a line can go another way up, but never is one left out that is under it.
                if left.len() > 1 && p.goes.len() == 1 {
                    prop_assert!(left.iter().all(|id| held(*id).is_some() && held(*id) == held(first.deed.pr)), "{:?}", ran);
                }
            }
        }
        // What was the declined one's is theirs now: a restack of any of them drops nothing.
        if !refused && moves {
            sh(&work, &["checkout", "-q", "main"]);
            for c in on_it.iter().filter(|c| now.is_tracked(&name(**c)) && !tree[**c - 1].2) {
                let again = update(&git, &forge, &name(*c));
                prop_assert!(again.is_ok(), "{:?}", again.err());
                prop_assert_eq!(commits(*c), work_of[*c - 1].clone());
            }
        }
    }
}

/// `one` on main, `two` on it, both open there.
fn two(host: ProviderKind) -> (tempfile::TempDir, std::path::PathBuf, Recording, FakeForge) {
    let (t, work, git) = repo();
    for (b, on) in [("one", "main"), ("two", "one")] {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, b, "x\n", b);
        track(&git, b, on).unwrap();
    }
    let forge = FakeForge::new(host);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    (t, work, git, forge)
}

/// To decline a release leaves the features on the branch where they are.
#[test]
fn what_others_build_on_keeps_what_goes_to_it() {
    for host in ProviderKind::ALL {
        let (_t, _work, git, forge) = two(host);
        let (one, two) = (forge.pr("one").id, forge.pr("two").id);
        let stays = |bases: &[String]| {
            let p = plan(Some(&git), &forge, one, bases).unwrap();
            assert!(p.goes.is_empty() && p.also().is_none(), "{p:?}");
            assert_eq!(p.says(true), [format!("#{two} stays on one: others build on it.")]);
            p
        };
        stays(&["one".into()]);
        forge.set_shared(&["one"]);
        let p = stays(&[]);
        run(Some(&git), &forge, &p, true, &[]).unwrap();
        assert_eq!(on_host(&forge, &[one, two])[&two], (PrState::Open, "one".into()), "{host:?}");
        assert_eq!(forge.pr("one").state, PrState::Declined);
    }
}

#[test]
fn a_host_that_cannot_say_what_it_is_leaves_it_to_the_person() {
    let (_t, _work, git, forge) = two(ProviderKind::Bitbucket);
    assert!(!plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap().asks());
    forge.shared_unknown();
    let (_t, _work, git, other) = two(ProviderKind::Bitbucket);
    other.shared_unknown();
    let p = plan(Some(&git), &other, other.pr("one").id, &[]).unwrap();
    assert!(p.asks() && p.goes.len() == 1, "{p:?}");
    assert!(p.says(true).contains(&"Bitbucket could not say whether others build on one.".to_string()));
}

/// The branch goes elsewhere too, so what stands on it still stands on something.
#[test]
fn one_that_is_open_from_the_same_branch_too_keeps_them() {
    let (_t, _work, git, forge) = two(ProviderKind::GitLab);
    let (one, two) = (forge.pr("one").id, forge.pr("two").id);
    let also = forge.open_as("Astrid", "one", "release");
    let p = plan(Some(&git), &forge, one, &[]).unwrap();
    assert_eq!(p.says(true), [format!("#{two} stays on one: #{also} is open from it too.")]);
}

/// What was shown is what is done.
#[test]
fn what_changed_since_it_was_shown_stops_it() {
    let (_t, _work, git, forge) = two(ProviderKind::GitHub);
    let top = forge.pr("two").id;
    let p = plan(Some(&git), &forge, top, &[]).unwrap();
    forge.open_as("Astrid", "three", "two");
    assert!(run(Some(&git), &forge, &p, true, &[]).unwrap_err().is::<Changed>(), "the first to stand on it");
    assert_eq!(forge.calls("decline"), 0);

    let changes: [fn(&FakeForge); 3] = [
        |f| {
            f.open_as("Astrid", "three", "one");
        },
        |f| f.set_destination("one", "release"),
        |f| f.set_destination("two", "main"),
    ];
    for change in changes {
        let (_t, _work, git, forge) = two(ProviderKind::GitHub);
        let id = forge.pr("one").id;
        let p = plan(Some(&git), &forge, id, &[]).unwrap();
        change(&forge);
        let e = run(Some(&git), &forge, &p, true, &[]).unwrap_err();
        assert!(e.is::<Changed>(), "{e:#}");
        assert_eq!((forge.calls("update_pr_destination"), forge.calls("decline")), (0, 0));
    }
}

/// One that is only on origin just now is noted by what it has there.
#[test]
fn one_with_no_branch_here_keeps_the_commits_too() {
    let (_t, work, git, forge) = two(ProviderKind::GitLab);
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["branch", "-qD", "two"]);
    let id = forge.pr("one").id;
    let p = plan(Some(&git), &forge, id, &[]).unwrap();
    run(Some(&git), &forge, &p, true, &[]).unwrap();
    let now = Store::load(&git).unwrap();
    let two = now.get("two").unwrap();
    assert_eq!((two.parent.as_str(), &two.base), ("main", &sh(&work, &["rev-parse", "main"])));
}

/// A fork's pull request from a branch of the same name says nothing of ours.
#[test]
fn a_forks_of_the_same_name_is_not_ours() {
    let (_t, _work, git, forge) = two(ProviderKind::GitHub);
    forge.open_from_fork("Bo", "two", "one");
    let p = plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap();
    assert_eq!(p.goes.len(), 2, "{p:?}");
    for nth in [1, 2] {
        let was = Store::load(&git).unwrap();
        forge.refuse_next("update_pr_destination", nth, "422 no");
        let ran = run(Some(&git), &forge, &plan(Some(&git), &forge, p.pr, &[]).unwrap(), true, &[]);
        assert!(ran.is_err() || ran.unwrap().stopped.is_some());
        let ours =
            forge.list_open_prs().unwrap().into_iter().find(|p| p.source_branch == "two" && !p.from_fork);
        let now = Store::load(&git).unwrap();
        assert_eq!(now.get("two").unwrap().parent, ours.unwrap().destination_branch);
        if nth == 1 {
            assert_eq!(now.branches, was.branches);
        }
    }
}

/// Without a checkout it goes on the host alone.
#[test]
fn without_a_checkout_it_moves_on_the_host() {
    let (_t, _work, _git, forge) = two(ProviderKind::Bitbucket);
    let (one, two) = (forge.pr("one").id, forge.pr("two").id);
    let p = plan(None, &forge, one, &[]).unwrap();
    assert_eq!(p.goes[0].holds, Holds::NotKnown);
    run(None, &forge, &p, true, &[]).unwrap();
    assert_eq!(on_host(&forge, &[one, two])[&two], (PrState::Open, "main".into()));
}

#[test]
fn it_says_whose_it_is_and_what_it_still_has() {
    let (_t, work, git, forge) = two(ProviderKind::Bitbucket);
    let (one, two) = (forge.pr("one").id, forge.pr("two").id);
    let says = || plan(Some(&git), &forge, one, &[]).unwrap().says(true).join("\n");
    assert_eq!(says(), format!("#{two} two goes onto main instead. It still has the commit of #{one}."));
    forge.set_author("two", "Astrid");
    sh(&work, &["checkout", "-q", "one"]);
    commit(&work, "one", "y\n", "one: more");
    sh(&work, &["push", "-q", "origin", "one"]);
    forge.set_source_commit("one", &sh(&work, &["rev-parse", "one"]));
    let shown =
        format!("Astrid's #{two} two goes onto main instead. It still has 1 of the 2 commits of #{one}.");
    assert_eq!(says(), shown);
    // They are on main by now, so nothing of them is left to say.
    sh(&work, &["push", "-q", "origin", "one:main"]);
    assert_eq!(says(), format!("Astrid's #{two} two goes onto main instead."));
}

#[test]
fn a_plan_that_forgets_one_would_fail() {
    let before: Goes = [(1, (PrState::Open, "main".into())), (2, (PrState::Open, "one".into()))].into();
    let mut after = before.clone();
    after.get_mut(&1).unwrap().0 = PrState::Declined;
    assert_eq!(wanted(&before, (1, "one", "main"), false), after);
    assert_ne!(wanted(&before, (1, "one", "main"), true), after);
}
