//! Law: a restack moves every branch it has to, or none. Stopped on a conflict it has changed
//! nothing — not a branch, not the store, not a checkout's files, and no rebase is left in
//! progress — and the fix its brief names (`git rebase --onto ONTO BASE BRANCH`, resolved by
//! hand) followed by Restack again finishes as if it had never stopped. `--explain` says
//! "conflicts" exactly while Restack would stop, and changes nothing either.
//!
//! Source: `docs/stacking-model.md` decision 29 (2026-12-06: a restack either works or throws
//! an error; the person presses Restack again after a fix, which an agent does by hand from
//! the brief and never pushes).
//! Domain: one to four stacked branches, each writing its own file; one or two of them also
//! rewriting a shared file that trunk then rewrites, so the restack stops there; the checkout on
//! trunk or on one of the branches; maybe a linked worktree holding another of them, whose
//! files must follow when it moves.
//! Reference: what each branch wrote and how each conflict was resolved, kept beside the repo;
//! every ref, the store and each checkout's files read before a restack that stops.
//! Production path: `stack::restack` and `stack::restack_explain`, behind Restack, Sync
//! and `murdock restack [--explain]`.
//! Prove it rejects: `a_stop_that_moved_a_branch_is_seen` — a branch moved under a stop shows in
//! the before/after snapshot.

mod oracle;
mod support;

use std::path::Path;

use murdock_core::stack::{Restacked, Store, restack, restack_explain, track};
use proptest::prelude::*;
use support::*;

/// Everything a stopped restack must leave as it was.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    refs: String,
    head: String,
    files: Vec<String>,
}

fn seen(work: &Path, others: &[&Path]) -> Seen {
    let status = |at: &Path| sh(at, &["status", "--porcelain"]);
    Seen {
        refs: sh(
            work,
            &[
                "for-each-ref",
                "--format=%(refname) %(objectname)",
                "refs/heads",
                &format!("refs/{}", murdock_core::brand::ID),
            ],
        ),
        head: sh(work, &["rev-parse", "HEAD"]),
        files: std::iter::once(work).chain(others.iter().copied()).map(status).collect(),
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_restack_moves_everything_or_nothing(
        (n, sharers, at, held) in (1..=4usize).prop_flat_map(|n| (
            Just(n),
            prop::sample::subsequence((0..n).collect::<Vec<_>>(), 1..=2.min(n)),
            prop::option::of(0..n),
            prop::option::of(0..n),
        ))
    ) {
        let (t, work, git) = repo();
        commit(&work, "s.txt", "base\n", "main: shared");
        let names: Vec<String> = (0..n).map(|j| format!("b{j}")).collect();
        for j in 0..n {
            sh(&work, &["checkout", "-q", "-b", &names[j]]);
            std::fs::write(work.join(format!("b{j}.txt")), format!("b{j}\n")).unwrap();
            if sharers.contains(&j) {
                std::fs::write(work.join("s.txt"), format!("b{j} wrote this\n")).unwrap();
            }
            sh(&work, &["add", "-A"]);
            sh(&work, &["commit", "-q", "-m", &format!("b{j}: own")]);
            track(&git, &names[j], if j == 0 { "main" } else { &names[j - 1] }).unwrap();
        }
        sh(&work, &["checkout", "-q", "main"]);
        commit(&work, "s.txt", "trunk moved\n", "main: moved");
        // Where the person is, and another checkout holding a branch of the stack.
        let here = at.map(|j| names[j].clone()).unwrap_or_else(|| "main".into());
        sh(&work, &["checkout", "-q", &here]);
        let held = held.filter(|j| names[*j] != here);
        let wt = t.path().join("wt");
        if let Some(j) = held {
            sh(&work, &["worktree", "add", "-q", wt.to_str().unwrap(), &names[j]]);
        }
        let others: Vec<&Path> = held.map(|_| wt.as_path()).into_iter().collect();

        let mut stops = 0;
        let mut resolved: Vec<(usize, String)> = Vec::new();
        loop {
            let before = seen(&work, &others);
            let explained = restack_explain(&git, None, &names[0]).unwrap();
            prop_assert_eq!(&seen(&work, &others), &before, "--explain changed something");
            let result = restack(&git, &names[0]).unwrap();
            prop_assert_eq!(
                matches!(explained, Restacked::Conflict(_)),
                matches!(result, Restacked::Conflict(_)),
                "--explain said {:?}, Restack did {:?}", explained, result
            );
            let Restacked::Conflict(c) = result else {
                prop_assert!(matches!(result, Restacked::Done(_)), "{result:?}");
                break;
            };
            prop_assert_eq!(&seen(&work, &others), &before, "a stopped restack changed something");
            prop_assert!(!git.rebase_in_progress());
            let j: usize = c.branch[1..].parse().unwrap();
            prop_assert!(sharers.contains(&j), "stopped at {}, which wrote no shared line", c.branch);
            prop_assert!(stops < 3, "stopped {stops} times");
            prop_assert!(c.brief.contains(&format!("git rebase --onto {} {} {}", c.onto, c.base, c.branch)), "{}", c.brief);
            prop_assert!(c.brief.contains("Do not push"), "{}", c.brief);
            prop_assert!(c.brief.contains(&format!("restack {} --explain", names[0])), "it names where the restack starts: {}", c.brief);
            stops += 1;
            // The fix, by hand where the branch is checked out (here when it is nowhere),
            // exactly as the brief says.
            let fix_at = &c.by_hand.path;
            if !git_ok(fix_at, &["rebase", "--onto", &c.onto, &c.base, &c.branch]) {
                let text = format!("resolved at b{j}\n");
                std::fs::write(fix_at.join("s.txt"), &text).unwrap();
                sh(fix_at, &["add", "s.txt"]);
                prop_assert!(git_ok(fix_at, &["-c", "core.editor=true", "rebase", "--continue"]));
                resolved.retain(|(r, _)| *r != j);
                resolved.push((j, text));
            }
            if fix_at.as_path() == work.as_path() && here != c.branch {
                sh(&work, &["checkout", "-q", &here]);
            }
        }
        prop_assert!(!git.rebase_in_progress());
        prop_assert!(stops >= 1, "no conflict reached");

        let store = Store::load(&git).unwrap();
        let mut shared = "trunk moved".to_string();
        for (j, b) in names.iter().enumerate() {
            let parent = if j == 0 { "main".to_string() } else { names[j - 1].clone() };
            let tip = sh(&work, &["rev-parse", &parent]);
            let t = store.get(b).unwrap();
            prop_assert!(git.is_ancestor(&tip, b), "{b} not on {parent}");
            prop_assert_eq!(&t.base, &tip, "{}'s base", b);
            let own: usize = sh(&work, &["rev-list", "--count", &format!("{parent}..{b}")]).parse().unwrap();
            prop_assert_eq!(own, 1, "{}'s own commits", b);
            prop_assert_eq!(file_at(&work, b, &format!("{b}.txt")), format!("b{j}"));
            if let Some((_, text)) = resolved.iter().find(|(r, _)| *r == j) {
                shared = text.trim_end().to_string();
            }
            prop_assert_eq!(file_at(&work, b, "s.txt"), shared.clone(), "{}'s shared file", b);
        }
        // Every checkout's files are its branch's, and clean.
        prop_assert_eq!(sh(&work, &["rev-parse", "--abbrev-ref", "HEAD"]), here.clone());
        prop_assert_eq!(sh(&work, &["status", "--porcelain"]), "");
        if let Some(j) = held {
            prop_assert_eq!(sh(&wt, &["rev-parse", "HEAD"]), sh(&work, &["rev-parse", &names[j]]));
            prop_assert_eq!(sh(&wt, &["status", "--porcelain"]), "");
        }
    }
}

/// The check this law leans on sees a branch that moved: a snapshot taken before differs from
/// one taken after a branch is moved by hand.
#[test]
fn a_stop_that_moved_a_branch_is_seen() {
    let (_t, work, _git) = repo();
    sh(&work, &["checkout", "-q", "-b", "b0"]);
    commit(&work, "x.txt", "x\n", "b0");
    sh(&work, &["checkout", "-q", "main"]);
    let before = seen(&work, &[]);
    commit(&work, "y.txt", "y\n", "main: more");
    sh(&work, &["branch", "-f", "b0", "main"]);
    assert_ne!(seen(&work, &[]), before);
}
