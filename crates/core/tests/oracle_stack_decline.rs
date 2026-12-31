//! Law: once a pull request is declined, every open one that went to its branch goes onto what it went onto, and no
//! other went anywhere; no branch moved, here or on origin; the record of the stack says what the host says; and the
//! next restack keeps every commit. Every commit of the declined one, the newest too, is in each pull request that stood
//! on it, or the question had said that it is not; where one of mine would go on without some, nothing is done at all.
//! A clean-up after it leaves each of those commits on some branch. The declined one says once where they went. Where the host refused a write, it is not declined, and what is said of the rest is
//! what the host has (`stack::decline`). Left alone, only it closes. On the host's own stacks, all that are left of a
//! line are one again, and none beside it takes the place of one.
//!
//! Law of a whole stack and of the branches on origin: whatever is picked, refused or happens to the branches, every
//! commit that was on a branch, here or on origin, still is; no branch moved here; what went on origin is of a pull
//! request that was declined, and nothing that is open, no base and no branch here needs it; all that could go went
//! where it was asked, and nothing where it was not. Of the stack all mine are declined from the top down and somebody
//! else's only where that was picked, so that a stop leaves none on a declined one, and the same again ends it.
//!
//! Law of the reason: each that is declined says it once, in the host's place for it or in a comment, or the answer has
//! the words. Without one nothing is written.
//!
//! Source: `docs/stacking-model.md` decisions 35 and 36.
//! Domain: two to five branches in any tree on trunk, one or two commits each, each with an open pull request, some of
//! them somebody else's and some not tracked here; on each host, and on GitHub maybe linked from the bottom up; beside
//! them one from a fork's branch of the same name, and one of a branch that is only here; any of them declined, moving
//! what stands on it or not; what it goes onto amended since, with nothing restacked; any one write to the host
//! refused, unanswered and not made, or made with its answer lost; the declined one amended or gone on with since,
//! pushed, only here, or by somebody else on origin; its branch deleted on origin and nobody here told.
//! Of a whole stack, one branch at a time also: a second pull request open from it, into the stack or out of it.
//! Held apart: a branch others build on, which has a test of its own below; two people at once (`Changed`); one that
//! stands on one we have no record of whose own base was amended, whose later restack may stop on a conflict.
//! Reference: the tree as the case has it, `onto[c]` of a child becoming `onto[k]`.
//! Production path: `decline::{plan, run, next}`, which the window and the command call.
//! Prove it rejects: `a_plan_that_forgets_one_would_fail`.

mod oracle;
mod support;

use std::collections::{BTreeMap, BTreeSet};

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::decline::{self, First, Holds, Picks, goes_on, next, plan, run};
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
    assert_eq!(would().steps, ["Point #2 at main", "Delete the branch one"], "origin has it");
    sh(std::path::Path::new(&origin), &["update-ref", "-d", "refs/heads/one"]);
    let p = would();
    assert!(
        p.steps.is_empty() && p.notes[0].starts_with("one is kept: 1 commit on it is nowhere else: "),
        "{p:?}"
    );
    let ran = clean_up(&git, &forge, &one).unwrap();
    assert!(ran.done.is_empty() && ran.left[0].typed().contains("“better”"), "{ran:?}");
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

/// Opens one, by a teammate or by me.
fn open(forge: &FakeForge, mates: bool, from: &str, onto: &str) -> u64 {
    match mates {
        true => forge.open_as("Bo", from, onto),
        false => forge.open_another(from, onto),
    }
}

fn origin_of(git: &Recording) -> std::path::PathBuf {
    git.remote_url("origin").unwrap().into()
}

/// Every commit on a branch, here or on origin.
fn all_commits(work: &std::path::Path, origin: &std::path::Path) -> BTreeSet<String> {
    let of = |at: &std::path::Path| sh(at, &["rev-list", "--branches"]);
    [of(work), of(origin)].iter().flat_map(|all| all.lines()).map(str::to_string).collect()
}

fn branches_at(at: &std::path::Path) -> BTreeMap<String, String> {
    let all = sh(at, &["for-each-ref", "--format=%(refname:short) %(objectname)", "refs/heads"]);
    all.lines().filter_map(|l| l.split_once(' ')).map(|(b, sha)| (b.into(), sha.into())).collect()
}

/// What happened to a branch before the question.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Odd {
    /// Somebody pushed a commit that is not here.
    Ahead,
    Amended,
    NotHere,
    GoneThere,
    AlsoOpen,
    /// The same onto another branch of these, by a teammate or by me.
    Twice(bool),
    /// A fork's pull request goes to it.
    ForkOn,
    Base,
    /// A branch here with no pull request yet sits on it.
    Sits,
}

const ODD: [Odd; 10] = [
    Odd::Ahead,
    Odd::Amended,
    Odd::NotHere,
    Odd::GoneThere,
    Odd::AlsoOpen,
    Odd::Twice(false),
    Odd::Twice(true),
    Odd::ForkOn,
    Odd::Base,
    Odd::Sits,
];

/// The nth write of its kind goes wrong.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Wrong {
    No,
    Decline(usize, &'static str),
    /// Origin takes no branch away.
    Protected,
}

fn wrong() -> impl Strategy<Value = Wrong> {
    let how = prop::sample::select(vec!["422 not that one", "timeout", "lost"]);
    prop_oneof![
        3 => Just(Wrong::No),
        2 => (1..=4usize, how).prop_map(|(n, how)| Wrong::Decline(n, how)),
        1 => Just(Wrong::Protected),
    ]
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: oracle::config().cases / 32, ..oracle::config() })]

    #[test]
    fn a_whole_stack_goes_and_no_commit_with_it(
        tree in trees(),
        k in any::<prop::sample::Index>(),
        host in prop::sample::select(ProviderKind::ALL.to_vec()),
        (whole, theirs, moves, deletes) in (prop::bool::weighted(0.7), any::<bool>(), any::<bool>(), prop::bool::weighted(0.8)),
        odd in prop::option::of((any::<prop::sample::Index>(), prop::sample::select(ODD.to_vec()))),
        wrong in wrong(),
    ) {
        let picks = Picks { whole, theirs, moves, deletes };
        let (_t, work, git) = repo();
        let forge = FakeForge::new(host);
        let origin = origin_of(&git);
        let name = |i: usize| if i == 0 { "main".to_string() } else { format!("b{i}") };
        for (i, (on, n, ..)) in tree.iter().enumerate() {
            sh(&work, &["checkout", "-q", "-b", &name(i + 1), &name(*on)]);
            for c in 0..*n {
                commit(&work, &format!("b{}", i + 1), &format!("{c}\n"), &format!("b{}: {c}", i + 1));
            }
            track(&git, &name(i + 1), &name(*on)).unwrap();
        }
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        sh(&work, &["checkout", "-q", "main"]);
        let id: Vec<u64> = (0..=tree.len()).map(|i| if i == 0 { 0 } else { forge.pr(&name(i)).id }).collect();
        for (i, (_, _, theirs, _)) in tree.iter().enumerate() {
            if *theirs {
                forge.set_author(&name(i + 1), "Astrid");
            }
        }
        let k = 1 + k.index(tree.len());
        let odd = odd.map(|(at, odd)| (1 + at.index(tree.len()), odd));
        let is = |i: usize, what: Odd| odd == Some((i, what));
        // The second one from a branch: from where, onto what, by whom, and its number.
        let mut second: Option<(usize, usize, bool, u64)> = None;
        if let Some((at, odd)) = odd {
            let b = name(at);
            match odd {
                Odd::Ahead => {
                    let sha = mate_pushes(&origin, &b, ("mate", "x\n"), "from a mate");
                    forge.set_source_commit(&b, &sha);
                }
                Odd::Amended => {
                    sh(&work, &["checkout", "-q", &b]);
                    std::fs::write(work.join(&b), "amended\n").unwrap();
                    sh(&work, &["commit", "-qa", "--amend", "--no-edit"]);
                    sh(&work, &["checkout", "-q", "main"]);
                }
                Odd::NotHere => drop(sh(&work, &["branch", "-qD", &b])),
                Odd::GoneThere => drop(sh(&origin, &["update-ref", "-d", &format!("refs/heads/{b}")])),
                Odd::AlsoOpen => {
                    forge.open_as("Bo", &b, "release");
                }
                // Onto the lowest that it does not go to yet. The first has none under it.
                Odd::Twice(mates) => {
                    if let Some(onto) = (1..at).find(|i| *i != tree[at - 1].0) {
                        let nr = open(&forge, mates, &b, &name(onto));
                        second = Some((at, onto, mates, nr));
                    }
                }
                Odd::ForkOn => {
                    forge.open_from_fork("Bo", "main", &b);
                }
                Odd::Base => forge.set_shared(&[&b]),
                Odd::Sits => {
                    sh(&work, &["checkout", "-q", "-b", "here", &b]);
                    commit(&work, "here", "x\n", "here");
                    track(&git, "here", &b).unwrap();
                    sh(&work, &["checkout", "-q", "main"]);
                }
            }
        }

        // The reference: the tree that `k` is in, cut where a branch is no link of a stack.
        let links = |i: usize| i > 0 && !is(i, Odd::Base) && !is(i, Odd::AlsoOpen) && second.is_none_or(|s| s.0 != i);
        let mut low = k;
        while links(tree[low - 1].0) {
            low = tree[low - 1].0;
        }
        let mut stack = BTreeSet::from([low]);
        for i in 1..=tree.len() {
            let on = tree[i - 1].0;
            if stack.contains(&on) && links(on) {
                stack.insert(i);
            }
        }
        let is_theirs = |i: usize| tree[i - 1].2;
        let closes: BTreeSet<usize> =
            if whole { stack.iter().copied().filter(|i| *i == k || theirs || !is_theirs(*i)).collect() } else { [k].into() };
        let second_in = second.filter(|s| stack.contains(&s.1) && links(s.1));
        let closes_second = second_in.is_some_and(|s| whole && (theirs || !s.2));
        let on = |i: usize| (1..=tree.len()).filter(|c| tree[c - 1].0 == i).collect::<Vec<_>>();
        // A branch another one is open from too, or that others build on, keeps what goes to it.
        let goes_on = moves && !whole && links(k);
        let fork = odd.is_some_and(|(_, o)| o == Odd::ForkOn);
        let free = |i: usize| {
            let needed = on(i).iter().any(|c| !closes.contains(c))
                || is(i, Odd::AlsoOpen)
                || second.is_some_and(|s| (s.0 == i || s.1 == i) && !closes_second)
                || is(i, Odd::ForkOn) && !(whole && theirs)
                || is(i, Odd::Sits);
            let needed = needed && !(goes_on && i == k);
            let odd_one = [Odd::Ahead, Odd::Amended, Odd::NotHere, Odd::GoneThere, Odd::Base].iter().any(|o| is(i, *o));
            let mates = second_in.is_some_and(|s| s.0 == i && s.2);
            closes.contains(&i) && !needed && !odd_one && !mates && (i == k || !is_theirs(i))
        };

        let all: Vec<u64> = id[1..].to_vec();
        let (before, commits) = (on_host(&forge, &all), all_commits(&work, &origin));
        let (here, there) = (branches_at(&work), branches_at(&origin));
        let p = plan(Some(&git), &forge, id[k], &[]).unwrap();
        let named: BTreeSet<u64> = p.declines(Picks { whole: true, theirs: true, ..picks }).iter().map(|o| o.pr).collect();
        let want_all: BTreeSet<u64> = stack.iter().map(|i| id[*i]).chain((fork && stack.iter().any(|i| is(*i, Odd::ForkOn) )).then(|| forge.list_open_prs().unwrap().iter().find(|p| p.from_fork).unwrap().id)).chain(second_in.map(|s| s.3)).collect();
        prop_assert_eq!(&named, &want_all);
        prop_assert_eq!(p.reach().is_some(), want_all.len() > 1);
        if p.behind(picks).is_some() {
            prop_assert!(goes_on);
            return Ok(());
        }
        // The question names each it closes, and each that it leaves open.
        let says = p.says(picks);
        if whole {
            for pr in &want_all {
                prop_assert!(says.iter().any(|l| l.contains(&format!("#{pr} "))), "{} in {:?}", pr, says);
            }
        }
        let off: Vec<String> = p.off_origin(picks).into_iter().map(|(b, _)| b).collect();
        prop_assert_eq!(off.len(), off.iter().collect::<BTreeSet<_>>().len(), "one is named twice: {:?}", off);
        let off: BTreeSet<String> = off.into_iter().collect();
        let want_off: BTreeSet<String> = (1..=tree.len()).filter(|i| deletes && free(*i)).map(name).collect();
        prop_assert_eq!(&off, &want_off, "{:?}", p.stays_on_origin(picks));
        // Somebody else's goes only after a yes to this plan.
        if closes.iter().any(|i| *i != k && is_theirs(*i)) || closes_second && second.is_some_and(|s| s.2) || is_theirs(k) && off.contains(&name(k)) {
            prop_assert!(p.needs_a_yes(picks));
        }

        match wrong {
            Wrong::No => {}
            Wrong::Decline(n, how) => forge.refuse_next("decline", n, how),
            Wrong::Protected => drop(sh(&origin, &["config", "receive.denyDeletes", "true"])),
        }
        let ran = run(Some(&git), &forge, &p, picks, &[]);
        let check = |ended: bool, ran: &str| -> Result<(), TestCaseError> {
            let after = on_host(&forge, &all);
            let now = branches_at(&origin);
            prop_assert_eq!(&branches_at(&work), &here, "no branch moves here");
            prop_assert_eq!(all_commits(&work, &origin), commits.clone(), "a commit is on no branch any more");
            let open = forge.list_open_prs().unwrap();
            for i in 1..=tree.len() {
                let (b, (state, goes)) = (name(i), &after[&id[i]]);
                let closed = *state == PrState::Declined;
                prop_assert!(!closed || closes.contains(&i), "{} was not to be declined", b);
                prop_assert!(!ended || closed == closes.contains(&i), "{} is {:?}: {}", b, state, ran);
                let moved = goes_on && tree[i - 1].0 == k;
                prop_assert!(*goes == before[&id[i]].1 || moved, "{} moved", b);
                // A stop halfway leaves none of them on a declined one.
                let under = tree[i - 1].0;
                if whole && !closed && closes.contains(&i) && closes.contains(&under) {
                    prop_assert_eq!(after[&id[under]].0, PrState::Open, "{} went before {}", name(under), b);
                }
                match now.get(&b) {
                    Some(at) => {
                        prop_assert_eq!(Some(at), there.get(&b));
                        prop_assert!(!closed || !off.contains(&b) || wrong != Wrong::No, "{} is still there: {}", b, ran);
                    }
                    None if there.contains_key(&b) => {
                        prop_assert!(closed && off.contains(&b), "{} went on origin", b);
                        let needs = open.iter().find(|p| p.destination_branch == b || !p.from_fork && p.source_branch == b);
                        prop_assert!(needs.is_none(), "{} went, and {:?} needs it", b, needs);
                        prop_assert!(ran.contains(" on origin. "), "{}", ran);
                    }
                    None => {}
                }
            }
            if let Some((.., nr)) = second {
                let closed = forge.get_pr(nr).unwrap().state == PrState::Declined;
                prop_assert!(closed == closes_second || !ended && !closed, "#{} is declined: {}", nr, closed);
            }
            prop_assert_eq!(now.get("main"), there.get("main"));
            Ok(())
        };
        let (ended, said) = match &ran {
            Ok(r) => (r.stopped.is_none(), r.describe()),
            Err(e) => (false, format!("{e:#}")),
        };
        check(ended, &said)?;
        for b in there.keys().filter(|b| !branches_at(&origin).contains_key(*b)) {
            prop_assert!(!said.contains(&format!("{b} stays on origin")), "{} went: {}", b, said);
        }
        if wrong == Wrong::Protected && !off.is_empty() && ran.is_ok() {
            prop_assert!(off.iter().all(|b| said.contains(&format!("{b} stays on origin: origin did not take it"))), "{}", said);
        }
        // The same again goes on from there, also where the one that was picked is declined by now.
        let again = if whole { decline::goes_on(Some(&git), &forge, id[k], &[]) } else { Ok(id[k]) };
        if !ended && let Err(e) = &again {
            let e = format!("{e:#}");
            let open: Vec<usize> = closes.iter().copied().filter(|i| forge.get_pr(id[*i]).unwrap().state == PrState::Open).collect();
            // Only a second one from a branch, or that all left are a teammate's, may keep it from going on.
            let two = second.is_some() || odd == Some((k, Odd::AlsoOpen));
            prop_assert!(two || open.iter().all(|i| is_theirs(*i)), "{}", e);
            let left = forge.list_open_prs().unwrap();
            let named = left.iter().any(|p| e.contains(&format!("decline {} --stack`", p.id)));
            prop_assert!(open.is_empty() || second.is_some() || named, "{}", e);
        }
        if let Ok(on) = &again {
            let mine = forge.get_pr(*on).unwrap().author_is_me;
            prop_assert!(*on == id[k] || mine, "a teammate's #{} is taken for the one that was picked", on);
        }
        // One of two from a branch went, so more stands on it than was shown: nobody decided that.
        let of_two = |id: u64| forge.get_pr(id).unwrap().state == PrState::Declined;
        let reaches_on = second_in.is_some_and(|s| of_two(id[s.0]) != of_two(s.3));
        if !ended && !reaches_on && let Ok(on) = &again && let Ok(p) = plan(Some(&git), &forge, *on, &[]) && p.behind(picks).is_none() {
            let ran = run(Some(&git), &forge, &p, picks, &[]).unwrap();
            check(ran.stopped.is_none(), &format!("{said}; {}", ran.describe()))?;
        }
        if !ended && reaches_on && let Ok(on) = &again && let Ok(p) = plan(Some(&git), &forge, *on, &[]) {
            let _ = run(Some(&git), &forge, &p, picks, &[]);
            prop_assert_eq!(all_commits(&work, &origin), commits.clone());
        }
        // What tidies up after it takes none of them either.
        let mine: Vec<String> = closes.iter().map(|i| name(*i)).filter(|b| git.branch_exists(b)).collect();
        if ended {
            clean_up(&git, &forge, &mine).unwrap();
            prop_assert_eq!(all_commits(&work, &origin), commits);
        }
    }
}

#[test]
#[ignore = "docs/oracle.md, Open: A stack that got longer by a decline that stopped"]
fn the_same_decline_again_declines_only_what_the_first_one_named() {
    let (_t, work, git, forge) = two(ProviderKind::Bitbucket);
    for (b, on) in [("three", "two"), ("four", "three")] {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        commit(&work, b, "x\n", b);
        track(&git, b, on).unwrap();
    }
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    forge.open_as("Bo", "three", "one");
    forge.set_author("four", "Astrid");
    let (one, four) = (forge.pr("one").id, forge.pr("four").id);
    let picks = Picks { theirs: true, ..STACK };
    let asked = |id: u64| plan(Some(&git), &forge, id, &[]).unwrap();
    let names = |p: &decline::Plan| p.declines(picks).iter().any(|one| one.pr == four);
    let first = asked(one);
    assert!(!names(&first));
    forge.refuse_next("decline", 2, "422 not that one");
    assert!(run(Some(&git), &forge, &first, picks, &[]).unwrap().is_partial());
    assert!(!names(&asked(goes_on(Some(&git), &forge, one, &[]).unwrap())), "#{four} was to stay open");
}

/// Where the host has `why` of one: in its own place or as comments.
fn whys_on(forge: &FakeForge, id: u64, why: &str) -> usize {
    let kept = forge.get_pr(id).unwrap().declined.and_then(|d| d.why).is_some_and(|has| has == why);
    let said = forge.comments_of(id).into_iter().filter(|c| !c.deleted && c.body.starts_with(why)).count();
    usize::from(kept) + said
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: oracle::config().cases / 16, ..oracle::config() })]

    /// Whatever the host refuses or leaves without an answer, one that is declined says why once, or the answer has the
    /// words. One that is still open is declined by the same again. Nothing typed, nothing written.
    #[test]
    fn why_it_is_declined_is_on_the_host_once_or_in_the_answer(
        host in prop::sample::select(ProviderKind::ALL.to_vec()),
        why in prop::sample::select(vec!["", "Superseded by the rewrite", "Two reasons:\n- slow\n- wrong", " no \r\n"]),
        (whole, moves, drops) in (any::<bool>(), any::<bool>(), any::<bool>()),
        fails in prop::collection::vec((
            prop::sample::select(vec!["decline", "comment", "update_pr_destination"]),
            1..=3usize,
            prop::sample::select(vec!["422 not that one", "timeout", "lost"]),
        ), 0..=2),
    ) {
        let (_t, _work, git, forge) = two(host);
        if drops {
            forge.drops_why();
        }
        let (one, two) = (forge.pr("one").id, forge.pr("two").id);
        let picks = if whole { STACK } else { moves.into() };
        let typed = why.replace("\r\n", "\n").trim().to_string();
        for (call, n, how) in &fails {
            forge.refuse_next(call, *n, how);
        }
        let mut said = String::new();
        for _ in 0..4 {
            let Ok(on) = (if whole { goes_on(Some(&git), &forge, one, &[]) } else { Ok(one) }) else { break };
            let Ok(p) = plan(Some(&git), &forge, on, &[]) else { break };
            match run(Some(&git), &forge, &p.because(why), picks, &[]) {
                Ok(r) => said += &r.describe(),
                Err(e) => said += &format!("{e:#}"),
            }
        }
        let closed = |id: u64| forge.get_pr(id).unwrap().state == PrState::Declined;
        prop_assert!(closed(one), "{}", said);
        for id in [one, two] {
            let there = if typed.is_empty() { 0 } else { whys_on(&forge, id, &typed) };
            prop_assert!(there <= 1, "#{} says it {} times: {}", id, there, said);
            let told = said.contains(&format!("It was: {typed}"));
            prop_assert!(typed.is_empty() || !closed(id) || there == 1 || told, "#{} does not say why: {}", id, said);
            // None is told why it is declined, and then is not.
            let lost = fails.iter().any(|(.., how)| *how != "422 not that one");
            prop_assert!(closed(id) || lost || there == 0, "#{} is open and says why: {}", id, said);
            prop_assert!(!typed.is_empty() || forge.comments_of(id).iter().all(|c| c.body.starts_with("Declined. ")));
        }
        // Where both are comments they are one.
        if !whole && moves && fails.is_empty() && !typed.is_empty() {
            prop_assert_eq!(forge.comments_of(one).len(), 1, "{}", said);
        }
    }
}

/// Without it nobody would ever read why.
#[test]
fn a_reason_that_the_host_refuses_leaves_it_open() {
    let (_t, _work, git, forge) = two(ProviderKind::GitHub);
    let one = forge.pr("one").id;
    forge.refuse_next("comment", 1, "403 no comments here");
    let p = plan(Some(&git), &forge, one, &[]).unwrap().because("Not now");
    let e = run(Some(&git), &forge, &p, false, &[]).unwrap_err();
    let e = format!("{e:#}");
    assert!(e.starts_with("why it is declined could not be left on it: "), "{e}");
    assert_eq!(forge.get_pr(one).unwrap().state, PrState::Open);
}

/// Else the next words would stand beside these.
#[test]
fn a_decline_that_is_refused_takes_its_reason_back() {
    let (_t, _work, git, forge) = two(ProviderKind::GitLab);
    let one = forge.pr("one").id;
    let ask = |why: &str| {
        run(Some(&git), &forge, &plan(Some(&git), &forge, one, &[]).unwrap().because(why), true, &[])
    };
    let there = || -> Vec<String> {
        forge.comments_of(one).into_iter().filter(|c| !c.deleted).map(|c| c.body).collect()
    };
    forge.refuse_next("decline", 1, "403 not yours");
    assert!(ask("Not now").unwrap().stopped.is_some());
    assert_eq!(there(), [""; 0]);
    assert!(ask("Superseded").unwrap().stopped.is_none());
    assert_eq!(there(), ["Superseded"]);
}

const STACK: Picks = Picks { whole: true, theirs: false, moves: false, deletes: false };
const OFF: Picks = Picks { deletes: true, ..STACK };

/// The ordinary case, word for word.
#[test]
fn a_whole_stack_of_mine_is_a_short_question() {
    let (_t, work, git, forge) = two(ProviderKind::Bitbucket);
    let (one, two) = (forge.pr("one").id, forge.pr("two").id);
    let p = plan(Some(&git), &forge, one, &[]).unwrap();
    assert_eq!(p.reach().unwrap(), [format!("Only #{one}"), "The whole stack (2)".into()]);
    assert_eq!(
        p.says(STACK),
        [format!("#{two} two"), format!("#{one} one"), "The work is then in no open pull request.".into()]
    );
    assert_eq!(p.theirs(), None);
    let tick = p.tick(STACK).unwrap();
    assert_eq!((tick.says.as_str(), tick.can), ("Also delete two and one on origin", true));
    assert!(p.off_origin(STACK).is_empty() && !p.needs_a_yes(OFF));
    assert_eq!(
        p.steps(OFF),
        [
            format!("Decline #{two} two"),
            format!("Decline #{one} one"),
            "Delete two on origin".into(),
            "Delete one on origin".into()
        ]
    );
    // Only the one, with what stands on it moved or not.
    let alone = Picks { deletes: true, ..Picks::default() };
    let moves = Picks { moves: true, ..alone };
    assert_eq!(p.tick(moves).unwrap().says, "Also delete one on origin");
    let tick = p.tick(alone).unwrap();
    assert_eq!((tick.says, tick.can), (format!("one stays on origin: #{two} stands on it"), false));

    let ran = run(Some(&git), &forge, &p, OFF, &[]).unwrap();
    assert_eq!(
        ran.lines(),
        [
            format!("Declined #{two} and #{one}"),
            "Deleted two and one on origin. They are still on this computer".into()
        ]
    );
    assert_eq!(forge.calls("update_pr_destination"), 0);
    assert_eq!(branches_at(&origin_of(&git)).into_keys().collect::<Vec<_>>(), ["main"]);
    assert_eq!(branches_at(&work).len(), 3);
}

/// Somebody else's in the middle stays open and keeps the branch under it, until it is picked.
#[test]
fn a_teammates_in_the_stack_is_left_open_and_named() {
    let (_t, _work, git, forge) = two(ProviderKind::GitHub);
    let (one, two) = (forge.pr("one").id, forge.pr("two").id);
    forge.set_author("two", "Astrid");
    let ask = || plan(Some(&git), &forge, one, &[]).unwrap();
    let p = ask();
    assert_eq!(p.theirs().unwrap(), format!("Also decline Astrid's #{two}"));
    assert_eq!(
        p.says(STACK),
        [
            format!("Astrid's #{two} two stays open."),
            format!("#{one} one"),
            format!("Only what Astrid's #{two} has is then still in an open pull request.")
        ]
    );
    assert!(!p.needs_a_yes(STACK));
    assert_eq!(p.stays_on_origin(OFF), [format!("one stays on origin: Astrid's #{two} stands on it.")]);
    let both = Picks { theirs: true, ..OFF };
    assert!(p.needs_a_yes(both));
    assert_eq!(p.stays_on_origin(both), ["two stays on origin: it is Astrid's."]);
    run(Some(&git), &forge, &p, both, &[]).unwrap();
    let after = on_host(&forge, &[one, two]);
    assert!(after.values().all(|(state, _)| *state == PrState::Declined), "{after:?}");
    assert_eq!(branches_at(&origin_of(&git)).into_keys().collect::<Vec<_>>(), ["main", "two"]);
}

/// Between the question and the delete: a push, a new pull request on it, the branch here rewritten.
#[test]
fn a_branch_that_somebody_needs_by_now_stays() {
    type Between = fn(&std::path::Path, &Recording, &FakeForge);
    let cases: [(Between, &str); 3] = [
        (
            |_, git, _| drop(mate_pushes(&origin_of(git), "two", ("mate", "x\n"), "from a mate")),
            "two stays on origin: somebody pushed to it since",
        ),
        (
            |_, _, forge| {
                forge.open_as("Bo", "more", "two");
            },
            "two stays on origin: #",
        ),
        (
            |work, _, _| drop(sh(work, &["branch", "-qf", "two", "main"])),
            "two stays on origin: origin has commits that are not in it here",
        ),
    ];
    for (between, says) in cases {
        let (_t, work, git, forge) = two(ProviderKind::GitLab);
        sh(&work, &["checkout", "-q", "main"]);
        let id = forge.pr("one").id;
        let p = plan(Some(&git), &forge, id, &[]).unwrap();
        let held = forge.hold_next("decline");
        let ran = std::thread::scope(|scope| {
            let ran = murdock_core::work::spawn_scoped(scope, "decline", || {
                run(Some(&git), &forge, &p, OFF, &[]).unwrap()
            });
            held.came();
            between(&work, &git, &forge);
            drop(held);
            ran.join().unwrap()
        });
        assert!(!ran.is_partial(), "{ran:?}");
        assert!(ran.lines().iter().any(|l| l.starts_with(says)), "{ran:?}");
        let there = branches_at(&origin_of(&git));
        assert_eq!((there.contains_key("two"), there.contains_key("one")), (true, false), "{ran:?}");
    }
}

/// Two from one branch, both in the stack: it goes once, after the second. A teammate's keeps it, whichever comes last.
#[test]
fn a_branch_that_two_are_open_from_goes_once() {
    for mates in [false, true] {
        for first in [false, true] {
            let (_t, work, git, forge) = two(ProviderKind::Bitbucket);
            sh(&work, &["checkout", "-q", "-b", "x", "two"]);
            commit(&work, "x", "x\n", "x");
            sh(&work, &["push", "-q", "origin", "x"]);
            open(&forge, mates && first, "x", "one");
            open(&forge, mates && !first, "x", "two");
            let p = plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap();
            let all = Picks { theirs: true, ..OFF };
            let x = p.off_origin(all).iter().filter(|(b, _)| b == "x").count();
            assert_eq!(x, usize::from(!mates), "{:?}", p.stays_on_origin(all));
            let ran = run(Some(&git), &forge, &p, all, &[]).unwrap();
            assert!(forge.list_open_prs().unwrap().is_empty());
            assert_eq!(branches_at(&origin_of(&git)).contains_key("x"), mates, "{ran:?}");
            assert!(!ran.describe().contains("stays on origin"), "{ran:?}");
        }
    }
}

/// A stop says what is known: merged meanwhile is not open, and of one with no answer the branch is named.
#[test]
fn a_stop_halfway_says_only_what_is_known() {
    let (_t, _work, git, forge) = two(ProviderKind::GitHub);
    let (one, two) = (forge.pr("one").id, forge.pr("two").id);
    let p = plan(Some(&git), &forge, one, &[]).unwrap();
    let held = forge.hold_next("decline");
    let ran = std::thread::scope(|scope| {
        let ran = murdock_core::work::spawn_scoped(scope, "decline", || {
            run(Some(&git), &forge, &p, STACK, &[]).unwrap()
        });
        held.came();
        forge.set_state("one", PrState::Merged);
        drop(held);
        ran.join().unwrap()
    });
    let said = ran.describe();
    assert!(ran.is_partial() && said.contains("it is merged by now"), "{said}");
    assert!(!said.contains("still open"), "{said}");

    let (_t, _work, git, forge) = self::two(ProviderKind::GitHub);
    let p = plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap();
    forge.refuse_next("decline", 1, "timeout");
    forge.fail_next("get_pr", 3, "timeout");
    let said = run(Some(&git), &forge, &p, OFF, &[]).unwrap().describe();
    assert!(said.contains("may be declined by now"), "{said}");
    let lease = format!("--force-with-lease=refs/heads/two:{}", branches_at(&origin_of(&git))["two"]);
    assert!(
        said.contains(&format!("`git push {lease} origin :refs/heads/two` deletes it there, once")),
        "{said}"
    );
    assert!(
        said.contains(&format!("two stays on origin: nobody knows yet whether #{two} is declined")),
        "{said}"
    );
}

/// Three of mine in a row, and the run stopped under the two on top, the picked one among them. The same goes on with
/// the last one, unless the host does not lead there for sure: then the error names an open one.
#[test]
fn a_run_on_a_declined_one_goes_on_where_that_is_sure() {
    let stopped = || {
        let (t, work, git, forge) = two(ProviderKind::Bitbucket);
        sh(&work, &["checkout", "-q", "-b", "three", "two"]);
        commit(&work, "three", "x\n", "three");
        sh(&work, &["push", "-q", "origin", "three"]);
        let three = forge.open_another("three", "two");
        let p = plan(Some(&git), &forge, three, &[]).unwrap();
        forge.refuse_next("decline", 3, "422 not now");
        assert!(run(Some(&git), &forge, &p, OFF, &[]).unwrap().is_partial());
        assert_eq!(forge.list_open_prs().unwrap().len(), 1);
        (t, git, forge, three)
    };
    let (_t, git, forge, three) = stopped();
    let one = forge.pr("one").id;
    let go = || goes_on(Some(&git), &forge, three, &[]);
    assert_eq!(go().unwrap(), one);
    let p = plan(Some(&git), &forge, one, &[]).unwrap();
    run(Some(&git), &forge, &p, OFF, &[]).unwrap();
    assert_eq!(branches_at(&origin_of(&git)).into_keys().collect::<Vec<_>>(), ["main"]);
    let e = go().unwrap_err().to_string();
    assert_eq!(e, format!("#{three} is declined already, and nothing under it is open"));

    type Then = fn(&FakeForge);
    let cases: [Then; 4] = [
        // Hers is hers to decline, or to pick by its number.
        |forge| forge.set_author("one", "Astrid"),
        |forge| forge.shared_unknown(),
        // Somebody went on with it since.
        |forge| assert_ne!(forge.open_another("four", "two"), 0),
        // The middle one was declined onto two.
        |forge| {
            let other = forge.open_another("two", "release");
            forge.ended(other, PrState::Declined, "0");
        },
    ];
    for (n, then) in cases.into_iter().enumerate() {
        let (_t, git, forge, three) = stopped();
        then(&forge);
        let e = goes_on(Some(&git), &forge, three, &[]).expect_err("not sure").to_string();
        assert!(e.contains(&format!("decline {} --stack`", forge.pr("one").id)), "case {n}: {e}");
    }
    // Others build on the picked one's branch, so what goes to it was never of the stack.
    let (_t, git, forge, three) = stopped();
    forge.set_shared(&["three"]);
    assert_ne!(forge.open_another("four", "three"), 0);
    assert_eq!(goes_on(Some(&git), &forge, three, &[]).unwrap(), forge.pr("one").id);
    let (_t, git, forge, three) = stopped();
    forge.fail_next("list_prs", 1, "timeout");
    let e = goes_on(Some(&git), &forge, three, &[]).expect_err("not read").to_string();
    assert!(e.ends_with("what else its stack has could not be read"), "{e}");
}

/// The host does not say whether anything needs the branch: it stays, with the command that deletes that very commit.
/// The window has no room for it, and the name is safe to paste.
#[test]
fn a_branch_that_stays_for_no_answer_comes_with_its_command() {
    for branch in ["two", "it's$(two)"] {
        let (_t, work, git, forge) = two(ProviderKind::GitLab);
        if branch != "two" {
            sh(&work, &["branch", "-q", branch, "two"]);
            sh(&work, &["push", "-q", "origin", branch]);
            forge.set_state("two", PrState::Merged);
            forge.open_another(branch, "one");
        }
        let origin = origin_of(&git);
        let p = plan(Some(&git), &forge, forge.pr(branch).id, &[]).unwrap();
        forge.fail_next("list_open_prs", 2, "timeout");
        let ran = run(Some(&git), &forge, &p, Picks { deletes: true, ..Picks::default() }, &[]).unwrap();
        let said = ran.describe();
        assert!(!ran.told().contains("git push"), "{}", ran.told());
        let command = said.split('`').nth(1).unwrap_or_else(|| panic!("{said}"));
        assert!(command.starts_with("git push "), "{said}");
        let was = branches_at(&origin)[branch].clone();
        let push = || {
            let out = std::process::Command::new("sh").args(["-c", command]).current_dir(&work).output();
            out.unwrap().status.success()
        };
        mate_pushes(&origin, branch, ("mate", "x\n"), "from a mate");
        assert!(!push(), "it goes only at the commit that was shown");
        sh(&origin, &["update-ref", &format!("refs/heads/{branch}"), &was]);
        assert!(push(), "{command}");
        assert!(!branches_at(&origin).contains_key(branch));
    }
}

/// One changed since the question: what is on top of it went, and it stays with all that is under it.
#[test]
fn a_stack_that_changed_since_is_asked_about_again() {
    let (_t, _work, git, forge) = two(ProviderKind::GitLab);
    let p = plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap();
    forge.open_as("Bo", "three", "two");
    assert!(run(Some(&git), &forge, &p, STACK, &[]).unwrap_err().is::<Changed>());
    assert_eq!(forge.calls("decline"), 0);
    // Who declines only the one is told nothing of what is further up.
    run(Some(&git), &forge, &p, true, &[]).unwrap();
}

#[test]
fn no_branch_goes_where_nobody_can_look() {
    // No checkout.
    let (_t, _work, _git, forge) = two(ProviderKind::GitHub);
    let p = plan(None, &forge, forge.pr("one").id, &[]).unwrap();
    assert!(p.tick(STACK).is_none() && p.off_origin(OFF).is_empty());
    run(None, &forge, &p, OFF, &[]).unwrap();
    assert_eq!(forge.pr("two").state, PrState::Declined);
    // The host cannot say what others build on.
    let (_t, _work, git, forge) = two(ProviderKind::Bitbucket);
    forge.shared_unknown();
    let p = plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap();
    assert!(p.off_origin(OFF).is_empty() && p.needs_a_yes(STACK) && !p.tick(STACK).unwrap().can);
    assert_eq!(p.warns(STACK), ["Bitbucket could not say whether others build on one."]);
    // Origin does not answer.
    let (_t, work, git, forge) = two(ProviderKind::GitLab);
    sh(&work, &["remote", "set-url", "origin", "/nowhere/at/all.git"]);
    let p = plan(Some(&git), &forge, forge.pr("one").id, &[]).unwrap();
    assert!(p.off_origin(OFF).is_empty());
    assert_eq!(p.stays_on_origin(OFF)[0], "two stays on origin: origin does not answer.");
}
