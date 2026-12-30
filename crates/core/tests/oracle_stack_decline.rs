//! Law: once a pull request is declined, every open one that went to its branch goes onto what it went onto, and no
//! other went anywhere; no branch moved, here or on origin; the record of the stack says what the host says; and the
//! next restack keeps every commit. Every commit of the declined one, the newest too, is in each pull request that stood
//! on it, or the question had said that it is not; where one of mine would go on without some, nothing is done at all.
//! A clean-up after it leaves each of those commits on some branch. The declined one says once where they went. Where the host refused a write, it is not declined, and what is said of the rest is
//! what the host has (`stack::decline`). Left alone, only it closes. On the host's own stacks, all that are left of a
//! line are one again, and none beside it takes the place of one.
//!
//! Source: `docs/stacking-model.md` decision 35.
//! Domain: two to five branches in any tree on trunk, one or two commits each, each with an open pull request, some of
//! them somebody else's and some not tracked here; on each host, and on GitHub maybe linked from the bottom up; beside
//! them one from a fork's branch of the same name, and one of a branch that is only here; any of them declined, moving
//! what stands on it or not; what it goes onto amended since, with nothing restacked; any one write to the host
//! refused, unanswered and not made, or made with its answer lost; the declined one amended or gone on with since,
//! pushed, only here, or by somebody else on origin; its branch deleted on origin and nobody here told.
//! Held apart: a branch others build on, which has a test of its own below; two people at once (`Changed`); one that
//! stands on one we have no record of whose own base was amended, whose later restack may stop on a conflict.
//! Reference: the tree as the case has it, `onto[c]` of a child becoming `onto[k]`.
//! Production path: `decline::{plan, run, next}`, which the window and the command call.
//! Prove it rejects: `a_plan_that_forgets_one_would_fail`.

mod oracle;
mod support;

use std::collections::BTreeMap;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::decline::{First, Holds, next, plan, run};
use murdock_core::stack::deed::Changed;
use murdock_core::stack::{Store, clean_up, plan as plans, restack, submit_all, track, update};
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

/// What became of the declined one after all that stands on it was cut.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Since {
    Nothing,
    /// Whether it was pushed too.
    Amended(bool),
    Grew(bool),
    /// Somebody else's push, not fetched here.
    Theirs,
}

fn since() -> impl Strategy<Value = Since> {
    prop_oneof![
        4 => Just(Since::Nothing),
        1 => any::<bool>().prop_map(Since::Amended),
        1 => any::<bool>().prop_map(Since::Grew),
        1 => Just(Since::Theirs),
    ]
}

/// The commits of `tip` that nothing under `under` has.
fn between(work: &std::path::Path, under: &str, tip: &str) -> Vec<String> {
    sh(work, &["rev-list", tip, "--not", under, "--"]).lines().map(str::to_string).collect()
}

fn note_on(forge: &FakeForge, id: u64) -> Vec<String> {
    let all = forge.comments_of(id).into_iter();
    all.map(|c| c.body).filter(|b| b.starts_with("Declined. Its commits go on in ")).collect()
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
        since in since(),
        local in any::<bool>(),
        gone in any::<bool>(),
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
        if local {
            track(&git, "here", &name(k)).unwrap();
        }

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

        // The newest of the declined one is on nothing yet.
        let push = |force: &str| {
            sh(&work, &["push", "-q", force, "origin", &name(k)]);
            forge.set_source_commit(&name(k), &sh(&work, &["rev-parse", &name(k)]));
        };
        let theirs_new = match since {
            Since::Nothing => None,
            Since::Theirs => {
                let origin = git.remote_url("origin").unwrap();
                let sha = mate_pushes(std::path::Path::new(&origin), &name(k), ("mate", "x\n"), "from a mate");
                forge.set_source_commit(&name(k), &sha);
                Some(sha)
            }
            Since::Amended(pushed) | Since::Grew(pushed) => {
                sh(&work, &["checkout", "-q", &name(k)]);
                std::fs::write(work.join(name(k)), "newer\n").unwrap();
                let how = if matches!(since, Since::Grew(_)) { vec!["-m", "newer"] } else { vec!["--amend", "--no-edit"] };
                sh(&work, &[&["commit", "-qa"], &*how].concat());
                sh(&work, &["checkout", "-q", "here"]);
                if pushed {
                    push("--force");
                }
                None
            }
        };
        let own: Vec<String> = between(&work, &old, &name(k)).into_iter().chain(theirs_new).collect();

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
        let lacks = |of: &str| own.iter().filter(|c| !git_ok(&work, &["merge-base", "--is-ancestor", c, of])).count();
        for (g, c) in p.goes.iter().map(|g| (g, on_it.iter().find(|c| id(**c) == g.deed.pr).unwrap())) {
            prop_assert_eq!(g.holds, Holds::Of { has: own.len() - lacks(&name(*c)), all: own.len() }, "{:?}", g);
        }
        // One of mine would go on without some of them, so nothing is done.
        let short = |b: &str| lacks(b) > 0;
        let stops = moves && (on_it.iter().any(|c| !tree[c - 1].2 && short(&name(*c))) || local && short("here"));
        prop_assert_eq!(p.behind(moves).is_some(), stops, "{:?}", p);
        let says = p.says(moves);
        if stops {
            let writes = forge.asked_to_write();
            let e = format!("{:#}", run(Some(&git), &forge, &p, moves, &[]).unwrap_err());
            prop_assert!(e.contains("does not have the newest commits") && e.contains("Nothing was changed"), "{}", e);
            prop_assert_eq!(forge.asked_to_write(), writes);
            prop_assert_eq!(&record().branches, &was.branches);
            return Ok(());
        }
        // Each commit is in all that stood on it, or the question says so.
        for c in &on_it {
            let line = says.iter().find(|l| l.contains(&format!("#{} ", id(*c)))).unwrap();
            prop_assert_eq!(line.contains(" keeps the "), !short(&name(*c)), "{}", line);
        }
        let in_one = |c: &String| (1..=tree.len()).any(|i| i != k && git_ok(&work, &["merge-base", "--is-ancestor", c, &name(i)]));
        for c in own.iter().filter(|c| (!on_it.is_empty() || local) && !in_one(c)) {
            prop_assert!(says.iter().any(|l| l.contains("in no other pull request") && l.contains(&c[..7])), "{} of {:?}", c, says);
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
                    let has = p.goes.iter().any(|g| g.deed.pr == *id && matches!(g.holds, Holds::Of { has, all } if has == all));
                    let how = if has { "and has its commits" } else { "with " };
                    let told = said.contains(&format!("#{id} goes onto {onto} {how}"));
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
        // It has no pull request, so it goes once the one it is on is closed.
        let follows = local && moves && !refused;
        if follows {
            prop_assert_eq!(&now.get("here").unwrap().parent, &onto);
            prop_assert!(says.iter().any(|l| l.starts_with("here, which has no pull request yet")), "{:?}", says);
        } else {
            prop_assert_eq!(now.get("here"), was.get("here"));
        }
        let went: Vec<String> = p.ids().into_iter().map(|id| host.links_to(id)).collect();
        let holders: Vec<&String> = p.goes.iter().zip(&went).filter(|(g, _)| matches!(g.holds, Holds::Of { has, all } if has == all)).map(|(_, l)| l).collect();
        let notes = note_on(&forge, me.0);
        prop_assert_eq!(notes.len(), usize::from(moves && !refused && !holders.is_empty()), "{:?}", notes);
        prop_assert!(notes.iter().all(|n| went.iter().all(|l| holders.contains(&l) == n.contains(l.as_str()))), "{:?}", notes);
        prop_assert_eq!(now.get(&me.1), was.get(&me.1));

        // What is left of the line is one stack still, whatever stands beside it.
        if !refused && is_linked && moves && line.contains(&k) && !on_it.is_empty() {
            let held = |i: usize| forge.pr(&name(i)).stack.map(|s| s.number);
            let left: Vec<usize> = line.iter().copied().filter(|i| *i != k).collect();
            if left.len() > 1 {
                prop_assert!(left.iter().all(|i| held(*i).is_some() && held(*i) == held(left[0])), "{:?}", ran);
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
            if follows {
                let had = commit_titles(&work, "here");
                prop_assert!(update(&git, &forge, "here").is_ok());
                prop_assert_eq!(commit_titles(&work, "here"), had);
            }
        }
        // A clean-up never takes the last of them.
        if !refused {
            sh(&work, &["checkout", "-q", "main"]);
            let origin = git.remote_url("origin").unwrap();
            let origin = std::path::Path::new(&origin);
            if gone {
                sh(origin, &["update-ref", "-d", &format!("refs/heads/{}", name(k))]);
            }
            let here = between(&work, &old, &name(k));
            clean_up(&git, &forge, &[name(k)]).unwrap();
            for c in here {
                let held = |at: &std::path::Path| !sh_or(at, &["for-each-ref", "--contains", &c, "refs/heads"]).is_empty();
                prop_assert!(held(&work) || held(origin), "{} is on no branch any more", c);
            }
        }
    }
}

fn commit_titles(work: &std::path::Path, branch: &str) -> String {
    sh(work, &["log", "--format=%s", &format!("main..{branch}")])
}

/// Empty where git does not know the commit at all.
fn sh_or(at: &std::path::Path, args: &[&str]) -> String {
    if git_ok(at, args) { sh(at, args) } else { String::new() }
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
    let ran = run(Some(&git), &forge, &p, true, &[]).unwrap();
    let top = forge.pr("two").id;
    assert_eq!(
        ran.lines(),
        [format!("Declined #{id}"), format!("#{top} goes onto main and has its commits")]
    );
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
    assert_eq!(says(), format!("#{two} two goes onto main instead. It keeps the commit of #{one}."));
    forge.set_author("two", "Astrid");
    sh(&work, &["checkout", "-q", "one"]);
    commit(&work, "one", "y\n", "one: more");
    sh(&work, &["push", "-q", "origin", "one"]);
    forge.set_source_commit("one", &sh(&work, &["rev-parse", "one"]));
    let shown = format!(
        "Astrid's #{two} two goes onto main instead. It has only 1 of the 2 commits of #{one}.\n1 commit of #{one} is in no other pull request: {} “one: more”.",
        &sh(&work, &["rev-parse", "one"])[..7]
    );
    assert_eq!(says(), shown);
    // They are on main by now, so nothing of them is left to say.
    sh(&work, &["push", "-q", "origin", "one:main"]);
    assert_eq!(says(), format!("Astrid's #{two} two goes onto main instead."));
}

/// The lowest of two, and the lowest and the middle of three: the one that lacks the newest is named, with what helps.
#[test]
fn it_waits_until_what_stands_on_it_has_the_newest() {
    for host in ProviderKind::ALL {
        for (line, k) in [(2, 0), (3, 0), (3, 1)] {
            let (_t, work, git) = repo();
            let forge = FakeForge::new(host);
            let names = &["one", "two", "three"][..line];
            for (i, b) in names.iter().enumerate() {
                let on = if i == 0 { "main" } else { names[i - 1] };
                sh(&work, &["checkout", "-q", "-b", b, on]);
                commit(&work, b, "x\n", b);
                track(&git, b, on).unwrap();
            }
            submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
            let (under, over) = (names[k], names[k + 1]);
            let (id, above) = (forge.pr(under).id, forge.pr(over).id);
            amends(&work, under, "better");
            let ask = || plan(Some(&git), &forge, id, &[]).unwrap();
            let p = ask();
            let behind = p.behind(true).unwrap();
            assert_eq!(
                behind.says,
                format!("#{above} does not have the newest commits of #{id} yet. Restack first.")
            );
            assert_eq!((behind.first, behind.branch.as_str()), (First::Restack, over));
            let e = run(Some(&git), &forge, &p, true, &[]).unwrap_err().to_string();
            assert!(e.contains("Restack first. Nothing was changed"), "{e}");
            assert_eq!((forge.calls("update_pr_destination"), forge.calls("decline")), (0, 0));
            // Left alone it says what goes nowhere.
            assert!(p.behind(false).is_none());
            assert!(
                p.says(false).iter().any(|l| l.contains("1 commit of #") && l.contains("“better”")),
                "{p:?}"
            );

            // The window's Restack pushes too. The command's is here alone, and its pull request has them after a push.
            if k == 0 {
                update(&git, &forge, over).unwrap();
            } else {
                restack(&git, over).unwrap();
                assert_eq!(ask().behind(true).unwrap().first, First::Push);
                sh(&work, &["push", "-qf", "origin", over]);
            }
            forge.set_source_commit(over, &sh(&work, &["rev-parse", &format!("origin/{over}")]));
            let p = ask();
            assert_eq!(p.behind(true), None, "{p:?}");
            assert!(p.says(true)[0].ends_with(&format!("It keeps the commit of #{id}.")), "{p:?}");
            let onto = p.onto.clone();
            let ran = run(Some(&git), &forge, &p, true, &[]).unwrap();
            assert_eq!(
                ran.lines()[..2],
                [format!("Declined #{id}"), format!("#{above} goes onto {onto} and has its commits")]
            );
        }
    }
}

/// What was pushed is here and there alike, also where the host says the first digits of it.
#[test]
fn what_is_pushed_needs_no_pull() {
    for host in ProviderKind::ALL {
        let (_t, work, git, forge) = two(host);
        amends(&work, "one", "better");
        sh(&work, &["push", "-qf", "origin", "one"]);
        let sha = sh(&work, &["rev-parse", "refs/heads/one"]);
        for said in [&sha[..], &sha[..12]] {
            forge.set_source_commit("one", said);
            let behind = plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap().behind(true).unwrap();
            assert_eq!(behind.first, First::Restack, "{host:?} {said}");
        }
    }
}

/// Commits on origin that are not here: no restack takes those along.
#[test]
fn it_says_to_pull_what_only_origin_has() {
    let (_t, _work, git, forge) = two(ProviderKind::GitHub);
    let origin = git.remote_url("origin").unwrap();
    let sha = mate_pushes(std::path::Path::new(&origin), "one", ("mate", "x\n"), "from a mate");
    forge.set_source_commit("one", &sha);
    let behind = plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap().behind(true).unwrap();
    assert_eq!((behind.first, behind.branch.as_str()), (First::Pull, "one"));
    assert!(behind.says.ends_with("Pull one first, then restack."), "{}", behind.says);
}

/// The commit that the question named is the newest there is, or nothing happens.
#[test]
fn a_push_after_the_question_stops_one_left_alone_too() {
    let (_t, _work, git, forge) = two(ProviderKind::GitLab);
    let id = forge.pr("one").id;
    let p = plan(Some(&git), &forge, id, &[]).unwrap();
    let origin = git.remote_url("origin").unwrap();
    let sha = mate_pushes(std::path::Path::new(&origin), "one", ("mate", "x\n"), "from a mate");
    forge.set_source_commit("one", &sha);
    assert!(run(Some(&git), &forge, &p, false, &[]).unwrap_err().is::<Changed>());
    assert_eq!(forge.calls("decline"), 0);
}

#[test]
fn it_says_once_where_the_commits_went() {
    for (host, link) in [
        (ProviderKind::Bitbucket, "pull request #"),
        (ProviderKind::GitHub, "#"),
        (ProviderKind::GitLab, "!"),
    ] {
        let (_t, _work, git, forge) = two(host);
        let (one, two) = (forge.pr("one").id, forge.pr("two").id);
        let decline =
            || run(Some(&git), &forge, &plan(Some(&git), &forge, one, &[]).unwrap(), true, &[]).unwrap();
        decline();
        assert_eq!(note_on(&forge, one), [format!("Declined. Its commits go on in {link}{two}.")]);
        // Opened again and declined again.
        forge.set_state("one", PrState::Open);
        forge.set_destination("two", "one");
        assert!(!decline().is_partial());
        assert_eq!(note_on(&forge, one).len(), 1);
    }
}

/// The note is the least of it: without it the decline stands.
#[test]
fn a_note_the_host_does_not_take_is_said() {
    for (how, says) in [("403 no", "was not taken"), ("timeout", "may have gone through"), ("lost", "")] {
        let (_t, _work, git, forge) = two(ProviderKind::Bitbucket);
        let (one, two) = (forge.pr("one").id, forge.pr("two").id);
        let p = plan(Some(&git), &forge, one, &[]).unwrap();
        forge.refuse_next("comment", 1, how);
        let ran = run(Some(&git), &forge, &p, true, &[]).unwrap();
        assert!(!ran.is_partial());
        assert_eq!(on_host(&forge, &[one])[&one].0, PrState::Declined);
        let said = format!("The note on #{one} that its commits go on in #{two} {says}");
        assert_eq!(ran.lines().iter().any(|l| l.starts_with(&said)), !says.is_empty(), "{ran:?}");
    }
}

/// Its newest commit is on no other branch. What origin was last known to have does not count, only what it has now.
#[test]
fn a_clean_up_keeps_the_only_copy() {
    let (_t, work, git, forge) = two(ProviderKind::GitHub);
    let origin = git.remote_url("origin").unwrap();
    amends(&work, "one", "better");
    sh(&work, &["push", "-qf", "origin", "one"]);
    forge.set_source_commit("one", &sh(&work, &["rev-parse", "one"]));
    sh(&work, &["checkout", "-q", "main"]);
    let id = forge.pr("one").id;
    run(Some(&git), &forge, &plan(Some(&git), &forge, id, &[]).unwrap(), false, &[]).unwrap();
    let one = ["one".to_string()];
    let would = || plans::clean_up(&git, &forge, &one).unwrap();
    assert_eq!(would().steps, ["Delete the branch one"], "origin has it");
    sh(std::path::Path::new(&origin), &["update-ref", "-d", "refs/heads/one"]);
    let p = would();
    assert!(
        p.steps.is_empty() && p.notes[0].starts_with("one is kept: 1 commit on it is nowhere else: "),
        "{p:?}"
    );
    let ran = clean_up(&git, &forge, &one).unwrap();
    assert!(ran.done.is_empty() && ran.left[0].says.contains("“better”"), "{ran:?}");
    assert!(git.branch_exists("one"));
}

/// The end of it all: what took the commits on was merged as one commit, and its branch is gone.
#[test]
fn a_clean_up_takes_one_whose_work_landed_with_the_next() {
    let (_t, work, git, forge) = two(ProviderKind::GitHub);
    let id = forge.pr("one").id;
    run(Some(&git), &forge, &plan(Some(&git), &forge, id, &[]).unwrap(), true, &[]).unwrap();
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "-q", "--squash", "two"]);
    sh(&work, &["commit", "-q", "-m", "two, as one commit"]);
    sh(&work, &["push", "-q", "origin", "main", ":one", ":two"]);
    sh(&work, &["branch", "-qD", "two"]);
    assert_eq!(plans::clean_up(&git, &forge, &["one".into()]).unwrap().steps, ["Delete the branch one"]);
}

/// Of two that go in one clean-up, neither counts as where the other's commits stay. The plan and the run agree.
#[test]
fn a_clean_up_of_both_keeps_the_one_with_everything() {
    let (_t, work, git, forge) = two(ProviderKind::GitHub);
    for b in ["two", "one"] {
        let p = plan(Some(&git), &forge, forge.pr(b).id, &[]).unwrap();
        run(Some(&git), &forge, &p, true, &[]).unwrap();
    }
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["push", "-q", "origin", ":one", ":two"]);
    let both = ["one".to_string(), "two".to_string()];
    let would = plans::clean_up(&git, &forge, &both).unwrap();
    assert_eq!(would.steps, ["Delete the branch one"], "{would:?}");
    clean_up(&git, &forge, &both).unwrap();
    assert_eq!((git.branch_exists("one"), git.branch_exists("two")), (false, true));
}

/// One of mine from another computer: no restack here can help it.
#[test]
fn it_says_that_the_one_on_it_is_not_here() {
    let (_t, work, git, forge) = two(ProviderKind::GitHub);
    amends(&work, "one", "better");
    sh(&work, &["branch", "-qD", "two"]);
    let behind = plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap().behind(true).unwrap();
    assert_eq!(behind.first, First::CheckOut);
    assert!(behind.says.ends_with("two is not here: check it out and restack it first."), "{}", behind.says);
}

#[test]
fn a_plan_that_forgets_one_would_fail() {
    let before: Goes = [(1, (PrState::Open, "main".into())), (2, (PrState::Open, "one".into()))].into();
    let mut after = before.clone();
    after.get_mut(&1).unwrap().0 = PrState::Declined;
    assert_eq!(wanted(&before, (1, "one", "main"), false), after);
    assert_ne!(wanted(&before, (1, "one", "main"), true), after);
}

/// The declined one is on another computer, and nobody fetched since: a restack would find nothing to do.
#[test]
fn it_says_to_fetch_what_a_restack_cannot_see() {
    for windows in [false, true] {
        let (_t, work, git, forge) = two(ProviderKind::GitHub);
        let origin = git.remote_url("origin").unwrap();
        sh(&work, &["checkout", "-q", "two"]);
        sh(&work, &["branch", "-qD", "one"]);
        let sha = mate_pushes(std::path::Path::new(&origin), "one", ("mate", "x\n"), "from a mate");
        forge.set_source_commit("one", &sha);
        let ask = || plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap();
        let behind = ask().behind(true).unwrap();
        assert_eq!((behind.first, behind.branch.as_str(), behind.on.as_str()), (First::Fetch, "one", "two"));
        assert!(behind.says.ends_with("one is not here: fetch first, then restack."), "{}", behind.says);
        sh(&work, &["fetch", "-q", "origin"]);
        assert_eq!(ask().behind(true).unwrap().first, First::Restack);
        if windows {
            update(&git, &forge, "two").unwrap();
        } else {
            restack(&git, "two").unwrap();
            assert_eq!(ask().behind(true).unwrap().first, First::Push);
            sh(&work, &["push", "-qf", "origin", "two"]);
        }
        forge.set_source_commit("two", &sh(&work, &["rev-parse", "refs/heads/two"]));
        assert_eq!(ask().behind(true), None);
    }
}

/// The host answers and origin does not. One of mine waits, a teammate's is asked about as ever, and one left where it
/// is stops nothing.
#[test]
fn it_waits_for_origin_where_nobody_knows_what_mine_has() {
    for theirs in [false, true] {
        let (_t, work, git, forge) = two(ProviderKind::GitHub);
        let (one, over) = (forge.pr("one").id, forge.pr("two").id);
        if theirs {
            forge.set_author("two", "Astrid");
        }
        let origin = git.remote_url("origin").unwrap();
        let sha = mate_pushes(std::path::Path::new(&origin), "one", ("mate", "x\n"), "from a mate");
        forge.set_source_commit("one", &sha);
        sh(&work, &["remote", "set-url", "origin", "/nowhere/at/all.git"]);
        let ask = || plan(Some(&git), &forge, one, &[]).unwrap();
        let p = ask();
        assert_eq!(p.goes[0].holds, Holds::NotKnown);
        assert_eq!(p.behind(true).map(|b| b.first), (!theirs).then_some(First::Unread), "{p:?}");
        assert_eq!(p.behind(false), None);
        if !theirs {
            let e = run(Some(&git), &forge, &p, true, &[]).unwrap_err().to_string();
            let says = format!("Whether #{over} has every commit of #{one} could not be read from origin.");
            assert!(e.starts_with(&says) && e.ends_with("Nothing was changed"), "{e}");
            assert_eq!((forge.calls("update_pr_destination"), forge.calls("decline")), (0, 0));
            run(Some(&git), &forge, &ask(), false, &[]).unwrap();
            assert_eq!(on_host(&forge, &[one])[&one].0, PrState::Declined);
        }
    }
}

/// What stood on it went, the host did not decline it, and it got a commit since: that one is named. One that shares
/// nothing with those beside it is declined as ever.
#[test]
fn a_second_run_names_what_came_since() {
    let (_t, work, git, forge) = two(ProviderKind::GitHub);
    let id = forge.pr("one").id;
    let ask = || plan(Some(&git), &forge, id, &[]).unwrap();
    forge.refuse_next("decline", 1, "422 not now");
    assert!(run(Some(&git), &forge, &ask(), true, &[]).unwrap().is_partial());
    assert!(ask().says(true).is_empty());
    sh(&work, &["checkout", "-q", "one"]);
    commit(&work, "one", "y\n", "one: more");
    for pushed in [false, true] {
        if pushed {
            sh(&work, &["push", "-q", "origin", "one"]);
            forge.set_source_commit("one", &sh(&work, &["rev-parse", "refs/heads/one"]));
        }
        let says = ask().says(true);
        assert!(
            says.len() == 1
                && says[0].contains("in no other pull request")
                && says[0].contains("“one: more”"),
            "{says:?}"
        );
    }
    run(Some(&git), &forge, &ask(), true, &[]).unwrap();
    assert!(plan(Some(&git), &forge, forge.pr("two").id, &[]).unwrap().says(true).is_empty());
}
