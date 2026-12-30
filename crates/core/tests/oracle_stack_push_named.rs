//! Law: the push of named branches is the push of each by itself, those under others first: origin has the same work,
//! the host the same pull requests, and the record the same places. Where one of them could not go by itself, none
//! goes. In whichever order they are named it is the same, and it does what its plan said. Nothing that is checked out
//! moves for it, here or in another worktree, and no file changes.
//!
//! Source: decided 2026-12-30, `docs/stacking-model.md` decision 38.
//! Domain: two to five branches in any tree on trunk, each with an open pull request, only on origin, or never pushed,
//! and after that nothing, a commit, an amend, a teammate's commit on origin, or its pull request moved
//! on the host, one maybe with no record here; one to three of them named, one maybe checked out in a second worktree,
//! with uncommitted work in both; as drafts or not.
//! Held apart: a teammate's pull request among several, which goes up by itself (`cli_push`); what a host links as one.
//! Reference: the same world made twice, and in the second `submit_stack` of each, or `submit_onto` where it has no record.
//! Production path: `plan::push_named` and `submit_named`.
//! Prove it rejects: with a `push_chains` that takes the names alone it fails on a parent never pushed; with one that
//! has the last first, on the order; and with each sent as it is looked at, on a teammate's commit under the second.

mod oracle;
mod support;

use std::collections::BTreeMap;
use std::path::PathBuf;

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::{Store, plan, submit_named, submit_onto, submit_stack, track};
use proptest::prelude::*;
use proptest::sample::Index;
use support::*;

struct World {
    dir: tempfile::TempDir,
    work: PathBuf,
    git: Recording,
    forge: FakeForge,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Up {
    Never,
    Origin,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Since {
    Nothing,
    Commit,
    Amend,
    Mate,
    Moved,
}

#[derive(Debug, Clone)]
struct Case {
    /// What each sits on, counted back from it.
    line: Vec<(usize, Up, Since)>,
    /// One that has no record here.
    unknown: Option<Index>,
    named: Vec<Index>,
    elsewhere: Option<Index>,
    draft: bool,
}

impl World {
    fn origin(&self) -> PathBuf {
        self.dir.path().join("origin.git")
    }
}

fn cases() -> impl Strategy<Value = Case> {
    let up = prop_oneof![2 => Just(Up::Never), 1 => Just(Up::Origin), 3 => Just(Up::Open)];
    let since = prop_oneof![
        3 => Just(Since::Nothing),
        4 => Just(Since::Commit),
        2 => Just(Since::Amend),
        1 => Just(Since::Mate),
        1 => Just(Since::Moved),
    ];
    let line = prop::collection::vec((prop_oneof![3 => Just(1usize), 1 => 0..4usize], up, since), 2..=5);
    let named = prop::collection::vec(any::<Index>(), 1..=3);
    let one = any::<Option<Index>>;
    (line, one(), named, one(), any::<bool>()).prop_map(|(line, unknown, named, elsewhere, draft)| Case {
        line,
        unknown,
        named,
        elsewhere,
        draft,
    })
}

fn built(c: &Case, names: &[String]) -> World {
    let (dir, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.moves_refs(&dir.path().join("origin.git"));
    let w = World { dir, work, git, forge };
    let (work, git, forge) = (&w.work, &w.git, &w.forge);
    for (n, (back, up, _)) in c.line.iter().enumerate() {
        let on = n.checked_sub(*back).filter(|at| *at < n).map_or("main", |at| &names[at]);
        sh(work, &["checkout", "-q", "-b", &names[n], on]);
        adds(work, &names[n]);
        if c.unknown.is_none_or(|b| b.index(names.len()) != n) {
            track(git, &names[n], on).unwrap();
        }
        if *up != Up::Never {
            sh(work, &["push", "-q", "origin", &names[n]]);
        }
        // Nothing is open onto a branch that is only here.
        if *up == Up::Open && (on == "main" || git.remote_tip("origin", on).is_some()) {
            forge.create_pr(&opens(&names[n], on)).unwrap();
            forge.set_source_commit(&names[n], &sh(work, &["rev-parse", &names[n]]));
        }
    }
    for (b, (_, up, since)) in names.iter().zip(&c.line) {
        sh(work, &["checkout", "-q", b]);
        match since {
            Since::Commit => adds(work, &format!("{b}-more")),
            Since::Amend => amends(work, b, &format!("{b} again")),
            Since::Mate if *up != Up::Never => {
                mate_pushes(&w.origin(), b, (&format!("mate-{b}"), "theirs\n"), &format!("mate: {b}"));
                sh(work, &["fetch", "-q", "origin"]);
            }
            Since::Moved if forge.pr_for_branch(b).unwrap().is_some() => forge.set_destination(b, "main"),
            _ => {}
        }
    }
    sh(work, &["checkout", "-q", "main"]);
    w
}

type There = BTreeMap<String, String>;

/// What origin, the host and the record have of it, by words, as no two worlds make the same commits.
fn stands(
    w: &World,
    names: &[String],
) -> (There, Vec<impl PartialEq + std::fmt::Debug>, Vec<Option<String>>) {
    let there: There = tips(&w.origin())
        .into_iter()
        .map(|(b, at)| (b, sh(&w.origin(), &["log", "--format=%s", &at])))
        .collect();
    let mut prs: Vec<_> = (w.forge.all_now().into_iter())
        .map(|p| (p.source_branch, p.destination_branch, p.state, p.draft, p.title))
        .collect();
    prs.sort_by(|a, b| a.0.cmp(&b.0));
    let store = Store::load(&w.git).unwrap();
    let sits: Vec<_> = names.iter().map(|b| store.get(b).map(|t| t.parent.clone())).collect();
    (there, prs, sits)
}

/// Every branch here, what is checked out, and the files with what is not committed.
fn here(at: &std::path::Path) -> Vec<String> {
    let mut all = [&["symbolic-ref", "HEAD"][..], &["status", "--porcelain"], &["stash", "list"]]
        .map(|args| sh(at, args))
        .to_vec();
    all.push(heads(at));
    all.push(std::fs::read_to_string(at.join("loose")).unwrap());
    all
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, max_shrink_iters: 256, ..oracle::config() })]

    #[test]
    fn named_branches_go_as_each_would_by_itself(c in cases()) {
        let names: Vec<String> = (0..c.line.len()).map(|n| format!("b{n}")).collect();
        let mut named: Vec<String> = Vec::new();
        for i in &c.named {
            let b = i.get(&names);
            if !named.contains(b) {
                named.push(b.clone());
            }
        }
        let (one, other) = (built(&c, &names), built(&c, &names));
        let mut places = vec![one.work.clone()];
        if let Some(b) = &c.elsewhere {
            let at = one.dir.path().join("second");
            sh(&one.work, &["worktree", "add", "-q", at.to_str().unwrap(), b.get(&names)]);
            places.push(at);
        }
        places.iter().for_each(|at| std::fs::write(at.join("loose"), "mine\n").unwrap());
        let (start, was) = (stands(&one, &names), places.iter().map(|at| here(at)).collect::<Vec<_>>());

        let pushed = |w: &World, top: &str| {
            let (git, forge) = (&w.git, &w.forge);
            match Store::load(git)?.is_tracked(top) {
                true => submit_stack(git, forge, top, c.draft, &plan::push_stack(git, forge, top)?.asks),
                false => submit_onto(git, forge, (top, None), c.draft, &plan::push(git, forge, top, None)?.asks),
            }
        };
        // Each has its parent named before it, as the names go up with it.
        let alone: Vec<Result<_, String>> = names.iter().filter(|b| named.contains(b)).map(|top| {
            let went = pushed(&other, top).map_err(|e| format!("{e:#}"))?;
            went.stopped.map_or(Ok(()), |s| Err(s.describe()))
        }).collect();
        let stops = alone.iter().any(Result::is_err);

        let plan = plan::push_named(&one.git, &one.forge, &named).unwrap();
        prop_assert!(stands(&one, &names) == start, "a plan did something: {:?}", plan);
        let mut turned = named.clone();
        turned.reverse();
        let same = plan::push_named(&one.git, &one.forge, &turned).unwrap();
        prop_assert_eq!(&plan.steps, &same.steps);
        prop_assert_eq!(plan.blocked.is_some(), stops, "{:?}, and by itself: {:?}", plan, alone);

        let had = one.forge.all_now().iter().map(|p| p.id).max().unwrap_or(0);
        let went = submit_named(&one.git, &one.forge, &named, c.draft, &plan.asks);
        let now = stands(&one, &names);
        prop_assert_eq!(&places.iter().map(|at| here(at)).collect::<Vec<_>>(), &was);
        if stops {
            let went = went.map_or(true, |r| r.stopped.is_some() && r.done.is_empty());
            prop_assert!(went, "it says that it went");
            // Where the host has them it may have written down.
            prop_assert!((&now.0, &now.1) == (&start.0, &start.1), "it went in part: {:?}", now);
            return Ok(());
        }
        let went = went.unwrap();
        prop_assert!(went.stopped.is_none(), "{:?}", went.stopped);
        // The host numbers them as they open, and what a branch sits on opens before it.
        let ids: BTreeMap<_, _> = one.forge.all_now().into_iter().map(|p| (p.source_branch, (p.id, p.destination_branch))).collect();
        for (b, (id, onto)) in ids.iter().filter(|(_, (id, _))| *id > had) {
            prop_assert!(ids.get(onto).is_none_or(|(under, _)| under < id), "{b} opened before {onto}");
        }
        let by_itself = stands(&other, &names);
        prop_assert!(now == by_itself, "{named:?}: {now:#?}\nand by itself {by_itself:#?}");
    }
}
