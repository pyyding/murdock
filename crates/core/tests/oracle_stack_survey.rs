//! Law: a clean-up says of each branch once whether it may go; what is ticked goes and nothing else does, whatever is
//! ticked; no commit is lost but where a squash has its work; where the window says that the work is, it is; and a
//! branch that moved since it was shown stays, with what a pull request goes to on it.
//!
//! Source: `docs/stacking-model.md` 26 and 37.
//! Domain: two to five branches of one commit, each on trunk or on one before it, tracked or not, pushed or not, with
//! no pull request, a declined one, or one that merged by a merge or a squash; a tracked branch on any of them, with an
//! open pull request that goes to it; one of them maybe in a worktree, clean or not; any of them ticked; one of them
//! maybe moved after it was shown, to a commit that another branch has too, or given a new pull request.
//! Held apart: what others do meanwhile (`world/`).
//! Reference: git's own `--contains`, over every branch here and on origin.
//! Production path: `cleanup::survey`, `Survey::shown` and `clean_up_shown`, which the window and the command call.
//! Prove it rejects: `a_place_that_has_not_the_work_is_noticed`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::stack::cleanup::survey;
use murdock_core::stack::{clean_up_shown, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    /// Never had a pull request.
    None,
    Declined,
    Merged,
    Squashed,
}

#[derive(Debug, Clone)]
struct Made {
    /// Counted back from it; nothing that far back is trunk.
    onto: usize,
    end: End,
    tracked: bool,
    pushed: bool,
    ticked: bool,
    /// An open pull request goes to it.
    open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tree {
    Clean,
    Dirty,
}

fn made() -> impl Strategy<Value = Made> {
    let end = prop::sample::select(vec![End::None, End::Declined, End::Merged, End::Merged, End::Squashed]);
    (0..4usize, end, any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(onto, end, tracked, pushed, ticked, open)| Made { onto, end, tracked, pushed, ticked, open },
    )
}

/// In no order that the stack has.
fn name(i: usize) -> String {
    format!("b{}", [3, 1, 4, 0, 2][i])
}

/// Whether a branch here or on origin, or `only` that one, has `commit`.
fn held(work: &Path, commit: &str, only: Option<&str>) -> bool {
    let at =
        ["for-each-ref", "--format=%(refname:short)", "--contains", commit, "refs/heads", "refs/remotes"];
    sh(work, &at).lines().any(|r| only.is_none_or(|only| r == only))
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn what_is_ticked_goes_and_nothing_is_lost(
        all in prop::collection::vec(made(), 2..=5),
        tree in prop::option::of((0..5usize, prop::sample::select(vec![Tree::Clean, Tree::Dirty]))),
        moved in prop::option::of(0..5usize),
        asked in prop::option::of(0..5usize),
    ) {
        let (t, work, git) = repo();
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let on = |i: usize| match all[i].onto {
            0 => "main".to_string(),
            back => i.checked_sub(back).map_or("main".to_string(), name),
        };
        for (i, b) in all.iter().enumerate() {
            sh(&work, &["checkout", "-q", "-b", &name(i), &on(i)]);
            commit(&work, &format!("{}.txt", name(i)), "x\n", &name(i));
            if b.tracked {
                track(&git, &name(i), &on(i)).unwrap();
            }
            if b.pushed {
                sh(&work, &["push", "-q", "origin", &name(i)]);
            }
        }
        let opens_on = |i: usize| {
            let up = format!("up{i}");
            sh(&work, &["checkout", "-q", "-b", &up, &name(i)]);
            commit(&work, &format!("{up}.txt"), "x\n", &up);
            track(&git, &up, &name(i)).unwrap();
            sh(&work, &["push", "-q", "origin", &up]);
            let id = forge.create_pr(&opens(&up, &name(i))).unwrap().id;
            forge.set_head(id, &sh(&work, &["rev-parse", &up]));
            sh(&work, &["checkout", "-q", "main"]);
            id
        };
        let mut open: Vec<u64> = (0..all.len()).filter(|i| all[*i].open).map(opens_on).collect();
        sh(&work, &["checkout", "-q", "main"]);
        // Of these a squash has the work, and maybe no branch the commits.
        let mut squashed: BTreeSet<String> = BTreeSet::new();
        for (i, b) in all.iter().enumerate().filter(|(_, b)| b.end != End::None) {
            let head = sh(&work, &["rev-parse", &name(i)]);
            let id = forge.create_pr(&opens(&name(i), "main")).unwrap().id;
            forge.set_head(id, &head);
            match b.end {
                End::Merged => { sh(&work, &["merge", "-q", "--no-ff", "-m", "merge", &name(i)]); }
                End::Squashed => {
                    squashed.extend(sh(&work, &["rev-list", &format!("main..{}", name(i))]).lines().map(String::from));
                    sh(&work, &["merge", "-q", "--squash", &name(i)]);
                    sh(&work, &["commit", "-q", "--allow-empty", "-m", &name(i)]);
                }
                _ => {}
            }
            if b.end == End::Declined {
                forge.set_state(&name(i), PrState::Declined);
            } else {
                forge.set_merge_commit(&name(i), &sh(&work, &["rev-parse", "HEAD"]));
                forge.set_state(&name(i), PrState::Merged);
            }
        }
        sh(&work, &["push", "-q", "origin", "main"]);
        if let Some((i, tree)) = tree.filter(|(i, _)| *i < all.len()) {
            let at = t.path().join("wt");
            sh(&work, &["worktree", "add", "-q", at.to_str().unwrap(), &name(i)]);
            if tree == Tree::Dirty {
                std::fs::write(at.join("scratch.txt"), "wip").unwrap();
            }
        }

        let mut names: Vec<String> = (0..all.len()).map(name).collect();
        names.sort();
        let seen = survey(&git, &forge, &names, Vec::new()).unwrap();
        let mut said: Vec<&String> = seen.goes.iter().map(|g| &g.branch).chain(seen.stays.iter().map(|s| &s.branch)).collect();
        said.sort();
        prop_assert_eq!(said, names.iter().collect::<Vec<_>>(), "each once: {:?}", seen);
        for g in &seen.goes {
            let there = g.kept_in.as_deref().is_none_or(|at| squashed.contains(&g.tip) || held(&work, &g.tip, Some(at)));
            prop_assert!(there, "{} is not in {:?}", g.branch, g.kept_in);
            let stays = g.kept_in.as_ref().is_none_or(|at| !seen.goes.iter().any(|o| o.branch == *at));
            prop_assert!(stays, "{} is kept in {:?}, which may go", g.branch, g.kept_in);
        }

        let ticks = |b: &str| (0..all.len()).any(|i| name(i) == b && all[i].ticked);
        let shown = seen.shown(&|g| ticks(&g.branch));
        let mut goes: BTreeSet<String> = shown.tips.keys().cloned().collect();
        let commits = sh(&work, &["rev-list", "--branches", "--remotes"]);
        if let Some(i) = moved.filter(|i| *i < all.len() && tree.is_none_or(|(at, _)| at != *i)) {
            sh(&work, &["checkout", "-q", &name(i)]);
            commit(&work, "late.txt", "late\n", "late");
            sh(&work, &["checkout", "-q", "main"]);
            sh(&work, &["branch", "late", &name(i)]);
            goes.remove(&name(i));
        }
        if let Some(i) = asked.filter(|i| *i < all.len() && !all[*i].open) {
            open.push(opens_on(i));
            goes.remove(&name(i));
        }
        // One that a pull request goes to waits for what it sits on, where that was to go first.
        for (i, b) in all.iter().enumerate() {
            let under = on(i);
            if b.tracked && b.open && shown.tips.contains_key(&under) && !goes.contains(&under) {
                goes.remove(&name(i));
            }
        }
        let read = seen.says(&|g| ticks(&g.branch))[0].clone();
        let was: Vec<String> = open.iter().map(|id| forge.get_pr(*id).unwrap().destination_branch).collect();
        let ran = clean_up_shown(&git, &forge, &shown).unwrap();
        prop_assert!(ran.stopped.is_none(), "{:?}", ran);
        let gone: BTreeSet<String> = names.iter().filter(|b| !git.branch_exists(b)).cloned().collect();
        prop_assert_eq!(&gone, &goes, "{:?} of {:?}", ran, seen);
        for (id, was) in open.iter().zip(was) {
            let now = forge.get_pr(*id).unwrap().destination_branch;
            let told = read.contains(&format!("#{id} goes to {now} instead"));
            prop_assert!(now == was || told, "#{id} went from {was} to {now}: {read}");
            let left = !gone.contains(&was) || now != was || read.contains(&format!("#{id} still goes to {was}"));
            prop_assert!(left, "#{id} stays on {was}, which went, and nobody was told: {read}");
        }
        for c in commits.lines().filter(|c| !squashed.contains(*c)) {
            prop_assert!(held(&work, c, None), "{} is on no branch any more: {:?}", c, ran);
        }
    }
}

#[test]
fn a_place_that_has_not_the_work_is_noticed() {
    let (_t, work, _git) = repo();
    sh(&work, &["checkout", "-q", "-b", "b0"]);
    commit(&work, "x.txt", "x\n", "x");
    let tip = sh(&work, &["rev-parse", "b0"]);
    assert!(!held(&work, &tip, Some("main")) && held(&work, &tip, Some("b0")));
}
