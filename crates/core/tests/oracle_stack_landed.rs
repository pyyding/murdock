//! Law: whether a branch landed is what git says when it is asked in full, also where git is not asked since nothing
//! moved; and a tidy takes away the branches it says that of, and no other.
//!
//! Source: `docs/stacking-model.md` decision 5; here, 2026-12-27: a branch moved back behind its base
//! while its parent stands still counts as landed. One with the only copy of a commit that what it sits on was put back past
//! stays, decided 2026-12-30, also where what sits on it has that commit too (decision 37).
//! Domain: five branches (a chain of three, one more on its first, one alone) with no pull request. Up to six steps on
//! any of them or on trunk: a commit, an amend, moved back by one to three commits, put beside its base with a copy of
//! what the base had, deleted, or landed on its parent by fast-forward, merge, squash or rebase. An amend of the very
//! first commit leaves a branch and its parent with no commit in common.
//! Held apart: pull requests, whose merge the host tells (`oracle_stack_sync`); origin.
//! Reference: the whole question in git's own commands, with no way around it: is the tip in the parent, is each
//! commit since the base there, is all of them as one there.
//! An answer that is remembered is the one git gives anew, whichever of branch, parent and base has moved since; in a
//! shallow clone that is deepened, what was said to have landed has.
//! Production path: `Git::merged_among` and `stack::tidy`, which every refresh runs.
//! Prove it rejects: `a_parent_that_stands_still_is_no_answer_alone`; an answer remembered without one of the three
//! commits fails `what_is_remembered_is_what_git_says_anew`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::journal::Recording;
use murdock_core::stack::{Store, tidy, track};
use proptest::prelude::*;
use support::*;

/// Each with what it sits on.
const STACK: [(&str, &str); 5] = [("a", "main"), ("b", "a"), ("c", "b"), ("d", "a"), ("e", "main")];

#[derive(Debug, Clone, Copy)]
enum How {
    FastForward,
    Merge,
    Squash,
    Rebase,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Commit,
    Amend,
    Back(usize),
    /// Onto what its base sat on, with a copy of the base, and with its own commits or not.
    Beside(bool),
    Land(How),
    Delete,
}

fn made() -> (tempfile::TempDir, std::path::PathBuf, Recording) {
    static MADE: Made = Made::new();
    let (t, work, git) = MADE.repo(|work, git| {
        sh(work, &["branch", "desk"]);
        for n in 0..3 {
            commit(work, &format!("main{n}.txt"), "x\n", &format!("main {n}"));
        }
        for (b, on) in STACK {
            sh(work, &["checkout", "-q", "-b", b, on]);
            for n in 0..2 {
                commit(work, &format!("{b}{n}.txt"), "x\n", &format!("{b} {n}"));
            }
            track(git, b, on).unwrap();
        }
        sh(work, &["checkout", "-q", "desk"]);
    });
    sh(&work, &["remote", "remove", "origin"]);
    (t, work, git)
}

fn there(work: &Path, rev: &str) -> bool {
    git_ok(work, &["rev-parse", "-q", "--verify", &format!("{rev}^{{commit}}")])
}

/// The commit the two share. None where one of them begins at another first commit, which git says by a 1.
fn shared(work: &Path, on: &str, b: &str) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(work).args(["merge-base", on, b]).output().unwrap();
    match out.status.code() {
        Some(0) => Some(String::from_utf8(out.stdout).unwrap().trim().to_string()),
        Some(1) => None,
        _ => panic!("git merge-base {on} {b}: {out:?}"),
    }
}

/// What `theirs` did since `since`, done to `ours`. None where the two clash.
fn merged(work: &Path, since: &str, ours: &str, theirs: &str) -> Option<String> {
    // A first commit stands on none.
    if !there(work, since) {
        return None;
    }
    // Each one's files right over `since`: a git before 2.40 takes no base by name.
    let over = |of: &str| sh(work, &["commit-tree", &format!("{of}^{{tree}}"), "-p", since, "-m", "over"]);
    let args = ["merge-tree", "--write-tree", &over(ours), &over(theirs)];
    git_ok(work, &args).then(|| sh(work, &args))
}

/// The commits of `range` once more on `onto`.
fn replayed(work: &Path, onto: String, range: &str) -> Option<String> {
    let all = sh(work, &["rev-list", "--reverse", "--first-parent", range]);
    all.lines().try_fold(onto, |onto, c| {
        let tree = merged(work, &format!("{c}^"), &onto, c)?;
        Some(sh(work, &["commit-tree", &tree, "-p", &onto, "-m", "again"]))
    })
}

fn sits_on(b: &str, on: &str) -> bool {
    STACK.iter().find(|(of, _)| *of == b).is_some_and(|(_, under)| *under == on || sits_on(under, on))
}

/// A step that cannot be done here is none.
fn take(work: &Path, n: usize, (which, step): (usize, Step)) -> Option<()> {
    let (b, on) = if which == STACK.len() { ("main", None) } else { (STACK[which].0, Some(STACK[which].1)) };
    if !there(work, b) {
        return None;
    }
    let base = || Store::load(&unkept(work)).unwrap().get(b).map(|t| t.base.clone());
    let tip = sh(work, &["rev-parse", b]);
    let (moves, to) = match step {
        Step::Commit | Step::Amend => {
            sh(work, &["checkout", "-q", "--detach", b]);
            std::fs::write(work.join(format!("step{n}.txt")), "x\n").unwrap();
            sh(work, &["add", "-A"]);
            let more: &[&str] = if matches!(step, Step::Amend) { &["--amend"] } else { &[] };
            sh(work, &[&["commit", "-q", "-m", &format!("step {n}")], more].concat());
            (b, sh(work, &["rev-parse", "HEAD"]))
        }
        Step::Back(by) => {
            let to = format!("{b}~{by}");
            (b, there(work, &to).then(|| sh(work, &["rev-parse", &to]))?)
        }
        Step::Beside(own) => {
            let base = base()?;
            let under = sh(work, &["rev-parse", &format!("{base}^")]);
            let tree = format!("{base}^{{tree}}");
            let copy = sh(work, &["commit-tree", &tree, "-p", &under, "-m", "a copy"]);
            (b, if own { replayed(work, copy, &format!("{base}..{b}"))? } else { copy })
        }
        Step::Delete => {
            on?;
            sh(work, &["update-ref", "-d", &format!("refs/heads/{b}")]);
            return Some(());
        }
        Step::Land(how) => {
            let (on, base) = (on.filter(|on| there(work, on))?, base()?);
            let at = sh(work, &["rev-parse", on]);
            let to = match how {
                How::FastForward => git_ok(work, &["merge-base", "--is-ancestor", on, b]).then_some(tip)?,
                How::Merge => {
                    let tree = merged(work, &shared(work, on, b)?, on, b)?;
                    sh(work, &["commit-tree", &tree, "-p", &at, "-p", &tip, "-m", "merge"])
                }
                How::Squash => {
                    let tree = merged(work, &base, on, b)?;
                    sh(work, &["commit-tree", &tree, "-p", &at, "-m", "squash"])
                }
                How::Rebase => replayed(work, at, &format!("{base}..{b}"))?,
            };
            (on, to)
        }
    };
    sh(work, &["update-ref", &format!("refs/heads/{moves}"), &to]);
    Some(())
}

fn asked_in_full(work: &Path, branch: &str, parent: &str, base: &str) -> bool {
    let tip = sh(work, &["rev-parse", branch]);
    let all_there = |tip: &str| {
        let marks = sh(work, &["cherry", parent, tip, base]);
        !marks.is_empty() && marks.lines().all(|l| l.starts_with('-'))
    };
    let as_one = || sh(work, &["commit-tree", &format!("{tip}^{{tree}}"), "-p", base, "-m", "as one"]);
    tip != base
        && (git_ok(work, &["merge-base", "--is-ancestor", &tip, parent])
            || all_there(&tip)
            || all_there(&as_one()))
}

fn a_tidy_retires_what_landed(steps: &[(usize, Step)]) -> Result<(), TestCaseError> {
    let (_t, work, git) = made();
    for (n, step) in steps.iter().enumerate() {
        take(&work, n, *step);
    }
    sh(&work, &["checkout", "-q", "desk"]);
    let store = Store::load(&git).unwrap();
    let mut landed = BTreeSet::new();
    for (b, on) in STACK.iter().filter(|(b, on)| there(&work, b) && there(&work, on)) {
        let noted = store.get(b).unwrap().base.clone();
        // A tidy first notes the parent's commit as the base of one that holds it.
        let holds = git_ok(&work, &["merge-base", "--is-ancestor", on, b]);
        let base = if holds { sh(&work, &["rev-parse", on]) } else { noted.clone() };
        for since in BTreeSet::from([&noted, &base]) {
            let said = git.merged_among(&[(b.to_string(), on.to_string(), since.clone())]).remove(0);
            let whole = asked_in_full(&work, b, on, since);
            prop_assert_eq!(said.unwrap(), whole, "{} on {} since {}", b, on, since);
        }
        landed.extend(asked_in_full(&work, b, on, &base).then(|| b.to_string()));
    }
    let before = tips(&work);
    let report = tidy(&git, &FakeForge::new(ProviderKind::Bitbucket)).unwrap();
    prop_assert!(report.stopped.is_none(), "{:?}", report.stopped);
    let after = tips(&work);
    // What was put back, or made again without its own, lacks what it had, and a branch with the only copy of that stays.
    // What sits on it is no other copy: a restack would take it out of that.
    let mut backs = BTreeSet::new();
    for (of, step) in steps {
        let (b, on) = STACK.get(*of).map_or(("main", None), |(b, on)| (*b, Some(*on)));
        match step {
            Step::Back(_) | Step::Beside(false) => drop(backs.insert(b)),
            // It takes the same out of what it lands on.
            Step::Land(_) if backs.contains(b) => backs.extend(on),
            _ => {}
        }
    }
    let put_back = |b: &str| backs.iter().any(|of| *of == "main" || sits_on(b, of));
    // Nor is one that has it only from where it was cut, off which the next restack takes it.
    let now = Store::load(&git).unwrap();
    let has = |of: &str, b: &str| git_ok(&work, &["merge-base", "--is-ancestor", b, of]);
    let from_under = |o: &str, b: &str| {
        let mut at = now.get(o);
        while let Some(t) = at {
            if has(&t.base, b) && !(there(&work, &t.parent) && has(&t.parent, b)) {
                return true;
            }
            at = now.get(&t.parent);
        }
        false
    };
    let alone = |b: &String| {
        let others = after.keys().filter(|o| *o != b && !sits_on(o, b) && !from_under(o, b));
        let others = others.map(|o| format!("^{o}"));
        let asks: Vec<String> = ["rev-list".to_string(), b.clone()].into_iter().chain(others).collect();
        !sh(&work, &asks.iter().map(String::as_str).collect::<Vec<_>>()).is_empty()
    };
    let stays = |b: &String| !landed.contains(b) || put_back(b) && after.contains_key(b) && alone(b);
    let left: Vec<_> = before.iter().filter(|(b, _)| stays(b)).collect();
    prop_assert_eq!(after.iter().collect::<Vec<_>>(), left, "{:?}", report.done);
    Ok(())
}

/// Every branch since every commit it may be asked about, asked and asked in full. In a clone that lacks the base there
/// is nothing to compare.
fn said_and_so(work: &Path, git: &Recording, bases: &[(&str, &str, String)]) -> Vec<(String, bool, bool)> {
    let here = |(b, on, base): &&(&str, &str, String)| there(work, b) && there(work, on) && there(work, base);
    let asked: Vec<_> = bases.iter().filter(here).collect();
    let all: Vec<_> =
        asked.iter().map(|(b, on, base)| (b.to_string(), on.to_string(), base.clone())).collect();
    let said = git.merged_among(&all).into_iter().map(Result::unwrap);
    let so = asked.iter().map(|(b, on, base)| asked_in_full(work, b, on, base));
    all.iter()
        .zip(said.zip(so))
        .map(|((b, on, base), (said, so))| (format!("{b} on {on} since {base}"), said, so))
        .collect()
}

/// `a`, `b` and `e`, since where each was cut and since where it leaves its parent now, if it shares a commit with it.
fn bases(
    work: &Path,
    cut: &[(&'static str, &'static str, String)],
) -> Vec<(&'static str, &'static str, String)> {
    let mut all = cut.to_vec();
    for (b, on, base) in cut.iter().filter(|(b, on, _)| there(work, b) && there(work, on)) {
        let now = shared(work, on, b).filter(|now| now != base);
        all.extend(now.map(|now| (*b, *on, now)));
    }
    all
}

fn step() -> impl Strategy<Value = Step> {
    let how = prop::sample::select(vec![How::FastForward, How::Merge, How::Squash, How::Rebase]);
    prop_oneof![
        2 => Just(Step::Commit),
        2 => Just(Step::Amend),
        3 => (1..=3usize).prop_map(Step::Back),
        2 => any::<bool>().prop_map(Step::Beside),
        4 => how.prop_map(Step::Land),
        1 => Just(Step::Delete),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 32).max(16), ..oracle::config() })]

    #[test]
    fn a_branch_is_retired_where_git_asked_in_full_says_it_landed(
        steps in proptest::collection::vec((0..=STACK.len(), step()), 1..=6),
    ) {
        a_tidy_retires_what_landed(&steps)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 64).max(16), ..oracle::config() })]

    #[test]
    fn what_is_remembered_is_what_git_says_anew(
        steps in proptest::collection::vec((prop::sample::select(vec![0, 0, 1, 4, 4, 5]), step()), 2..=6),
        depth in 1..6usize,
    ) {
        let (t, work, git) = made();
        let store = Store::load(&git).unwrap();
        let cut: Vec<_> = [0, 1, 4].map(|n| STACK[n]).map(|(b, on)| (b, on, store.get(b).unwrap().base.clone())).to_vec();
        for (n, step) in steps.iter().enumerate() {
            take(&work, n, *step);
            for (what, said, so) in said_and_so(&work, &git, &bases(&work, &cut)) {
                prop_assert_eq!(said, so, "after step {}: {}", n, what);
            }
        }
        let shallow = t.path().join("shallow");
        let from = format!("file://{}", work.display());
        let deep = |more: usize| format!("--depth={}", depth + more);
        sh(&work, &["clone", "-q", "--no-single-branch", &deep(0), &from, shallow.to_str().unwrap()]);
        for (b, _) in STACK.iter().chain([&("main", "")]).filter(|(b, _)| there(&work, b)) {
            sh(&shallow, &["update-ref", &format!("refs/heads/{b}"), &format!("refs/remotes/origin/{b}")]);
        }
        let git = unkept(&shallow);
        for n in 1..=3 {
            for (what, said, so) in said_and_so(&shallow, &git, &bases(&work, &cut)) {
                prop_assert!(so || !said, "in a shallow clone: {}", what);
            }
            // Not `--deepen`, by which git 2.39 may cut a history shorter than it was.
            sh(&shallow, &["fetch", "-q", &deep(3 * n)]);
        }
    }
}

/// With its parent where it was, one that is behind its base landed, one beside it may have, and one on it has not.
#[test]
fn a_parent_that_stands_still_is_no_answer_alone() {
    let e = 4;
    for (step, landed) in [
        (Step::Back(3), true),
        (Step::Beside(false), true),
        (Step::Beside(true), false),
        (Step::Back(2), false),
        (Step::Back(1), false),
        (Step::Commit, false),
        (Step::Amend, false),
    ] {
        let (_t, work, git) = made();
        take(&work, 0, (e, step)).unwrap();
        let base = Store::load(&git).unwrap().get("e").unwrap().base.clone();
        assert_eq!(sh(&work, &["rev-parse", "main"]), base);
        assert_eq!(asked_in_full(&work, "e", "main", &base), landed, "{step:?}");
        a_tidy_retires_what_landed(&[(e, step)]).unwrap();
    }
}
