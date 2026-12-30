//! Law: I hand a branch over and a teammate takes off, rewrites, squashes, reorders or adds on it, and force-pushes.
//! After a Pull no commit is back that was on origin and is gone there. Where every commit here was on origin, the branch
//! is exactly what origin has, the row asks for no push and a push has nothing to send. A commit that was never there is
//! still here, or the plan named it before it left. What the plan opens with goes through. Origin does not move by a pull. What sits on the branch goes onto their version with its own commits,
//! and brings no old one along. A press that is refused changes nothing.
//!
//! Source: `docs/stacking-model.md` decision 7, "What was on origin once is not mine to bring back", 2026-12-30.
//! Domain: a branch of one to three commits, sent by the app, by plain git, by both, restacked first, from another
//! clone of mine, or found there by a fresh clone. One to three things a teammate does, sent at once or each by itself,
//! heard of in between or not. Here since then nothing, up to two commits, one that clashes with theirs, or the newest
//! reworded. A branch on it or none, cut before those or after, in a stack or not. What the plan opens with is taken, or one of its two ways.
//! Held apart: merges and what Pull does where nobody took anything off (`oracle_stack_pull`, `stack_pull`), and what a
//! push from here took off by itself, which is mine to put back (`stack_pull`).
//! Reference: the subjects of the commits, each of its own, as plain git reads them, and what the test itself sent.
//! Production path: `stack::{pull_as, push_branch, restack}`, `plan::pull_as` and `branch_states`.
//! Prove it rejects: before the rule all of it went red but the law of the origin.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::journal::Recording;
use murdock_core::stack::plan::pull_as as plan;
use murdock_core::stack::{BranchState, Restacked, Take, pull_as, pull_remote, push_branch, restack, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sent {
    App,
    Git,
    AppThenGit,
    RestackedThenApp,
    OtherClone,
    FreshClone,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mate {
    TakesOff,
    TakesOffAll,
    Rewords,
    Squashes,
    Reorders,
    Adds,
    Rebases,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mine {
    Commit,
    Clash,
    Reword,
}

#[derive(Debug, Clone)]
struct Case {
    commits: usize,
    sent: Sent,
    mate: Vec<Mate>,
    /// Each thing they do goes up by itself.
    each: bool,
    heard: bool,
    mine: Vec<Mine>,
    tracked: bool,
    child: bool,
    /// It was cut after what was never sent.
    late: bool,
    picked: Option<Take>,
}

fn case() -> impl Strategy<Value = Case> {
    use Mate::*;
    let sent = prop::sample::select(vec![
        Sent::App,
        Sent::Git,
        Sent::AppThenGit,
        Sent::RestackedThenApp,
        Sent::OtherClone,
        Sent::FreshClone,
    ]);
    let mate = prop::sample::select(vec![TakesOff, TakesOffAll, Rewords, Squashes, Reorders, Adds, Rebases]);
    let mine = prop_oneof![2 => Just(Mine::Commit), 1 => Just(Mine::Clash), 1 => Just(Mine::Reword)];
    let mine = prop_oneof![1 => Just(vec![]), 1 => prop::collection::vec(mine, 1..=2)];
    let flags = (any::<bool>(), any::<bool>(), prop::bool::weighted(0.8), any::<bool>(), any::<bool>());
    let picked = prop::sample::select(vec![None, Some(Take::Theirs), Some(Take::Both)]);
    (1..=3usize, sent, prop::collection::vec(mate, 1..=3), mine, flags, picked).prop_map(
        |(commits, sent, mate, mine, (each, heard, tracked, child, late), picked)| {
            let child = child && tracked;
            Case { commits, sent, mate, each, heard, mine, tracked, child, late, picked }
        },
    )
}

fn subjects(dir: &Path, range: &str) -> BTreeSet<String> {
    sh(dir, &["log", "--format=%s", range]).lines().map(str::to_string).collect()
}

const MATE: [&str; 4] = ["-c", "user.name=Carla", "-c", "user.email=carla@example.com"];

fn mate_does(mate: &Path, does: Mate, n: usize) {
    let by = |args: &[&str]| sh(mate, &[&MATE, args].concat());
    let adds = |file: &str, says: &str| {
        stage(mate, file, &format!("{says}\n"));
        by(&["commit", "-q", "-m", says]);
    };
    let own: usize = sh(mate, &["rev-list", "--count", "origin/main..HEAD"]).parse().unwrap();
    match does {
        Mate::TakesOff if own > 1 => drop(sh(mate, &["reset", "-q", "--hard", "HEAD~1"])),
        Mate::TakesOffAll => {
            sh(mate, &["reset", "-q", "--hard", "origin/main"]);
            adds("same.txt", &format!("carla: her way {n}"));
        }
        Mate::Rewords if own > 0 => {
            stage(mate, &format!("more-{n}"), "more\n");
            by(&["commit", "-q", "--amend", "-m", &format!("carla: reworded {n}")]);
        }
        Mate::Squashes if own > 1 => {
            sh(mate, &["reset", "-q", "--soft", "HEAD~2"]);
            by(&["commit", "-q", "-m", &format!("carla: squashed {n}")]);
        }
        Mate::Reorders if own > 1 => {
            let [last, before] = ["HEAD", "HEAD~1"].map(|r| sh(mate, &["rev-parse", r]));
            // Two that touch the same file stay as they are.
            sh(mate, &["checkout", "-q", "-b", "turned", "HEAD~2"]);
            let turned = git_ok(mate, &["cherry-pick", &last]) && git_ok(mate, &["cherry-pick", &before]);
            if !turned {
                git_ok(mate, &["cherry-pick", "--abort"]);
            }
            let to = if turned { sh(mate, &["rev-parse", "HEAD"]) } else { last };
            sh(mate, &["checkout", "-q", "feat"]);
            sh(mate, &["branch", "-q", "-D", "turned"]);
            sh(mate, &["reset", "-q", "--hard", &to]);
        }
        Mate::Rebases => {
            sh(mate, &["checkout", "-q", "main"]);
            adds(&format!("trunk-{n}"), &format!("main: moved {n}"));
            sh(mate, &["push", "-q", "origin", "main"]);
            sh(mate, &["checkout", "-q", "feat"]);
            by(&["rebase", "-q", "main"]);
        }
        _ => adds(&format!("carla-{n}"), &format!("carla: adds {n}")),
    }
}

/// `work` with feat sent as `sent` says.
fn sends(work: &Path, git: &Recording, origin: &Path, case: &Case) {
    sh(work, &["checkout", "-q", "-b", "feat"]);
    for n in 0..case.commits {
        commit(work, &format!("mine-{n}"), &format!("mine {n}\n"), &format!("me: {n}"));
    }
    if case.tracked {
        track(git, "feat", "main").unwrap();
    }
    match case.sent {
        Sent::App => drop(push_branch(git, "feat").unwrap()),
        Sent::Git | Sent::FreshClone => drop(sh(work, &["push", "-q", "-u", "origin", "feat"])),
        Sent::AppThenGit => {
            push_branch(git, "feat").unwrap();
            commit(work, "agent", "agent\n", "me: by an agent");
            sh(work, &["push", "-q", "origin", "feat"]);
        }
        Sent::RestackedThenApp => {
            push_branch(git, "feat").unwrap();
            sh(work, &["checkout", "-q", "main"]);
            commit(work, "trunk", "trunk\n", "main: moved");
            sh(work, &["push", "-q", "origin", "main"]);
            sh(work, &["checkout", "-q", "feat"]);
            match case.tracked {
                true => drop(restack(git, "feat").unwrap()),
                false => drop(sh(work, &["rebase", "-q", "main"])),
            }
            push_branch(git, "feat").unwrap();
        }
        Sent::OtherClone => {
            sh(work, &["push", "-q", "-u", "origin", "feat"]);
            let other = clone_at(origin, "other", "feat");
            commit(&other, "other", "other\n", "me: from my other computer");
            sh(&other, &["push", "-q", "origin", "feat"]);
            sh(work, &["pull", "-q", "--ff-only", "origin", "feat"]);
        }
    }
}

fn holds(case: &Case) -> Result<(), TestCaseError> {
    let (t, mut work, mut git) = repo();
    let origin = t.path().join("origin.git");
    sends(&work, &git, &origin, case);
    if case.sent == Sent::FreshClone {
        work = clone_at(&origin, "fresh", "feat");
        git = unkept(&work);
        sh(&work, &["branch", "-q", "main", "origin/main"]);
        if case.tracked {
            track(&git, "feat", "main").unwrap();
        }
    }
    let once = subjects(&work, "origin/main..feat");
    if case.child && !case.late {
        stacks(&work, &git);
    }

    let mate = clone_at(&origin, "mate", "feat");
    let mut ever = once.clone();
    for (n, does) in case.mate.iter().enumerate() {
        mate_does(&mate, *does, n);
        if case.each || n + 1 == case.mate.len() {
            sh(&mate, &["push", "-q", "-f", "origin", "feat"]);
            if case.heard {
                sh(&work, &["fetch", "-q"]);
                ever.extend(subjects(&work, "origin/main..origin/feat"));
            }
        }
    }
    let mut unsent = BTreeSet::new();
    for (n, does) in case.mine.iter().enumerate() {
        let says = format!("me: unsent {n}");
        match does {
            Mine::Commit => commit(&work, &format!("unsent-{n}"), "unsent\n", &says),
            Mine::Clash => commit(&work, "same.txt", &format!("mine {n}\n"), &says),
            Mine::Reword => {
                unsent.remove(&sh(&work, &["log", "-1", "--format=%s"]));
                stage(&work, &format!("reworded-{n}"), "reworded\n");
                sh(&work, &["commit", "-q", "--amend", "-m", &says]);
            }
        }
        unsent.insert(says);
    }

    if case.child && case.late {
        stacks(&work, &git);
    }

    sh(&work, &["fetch", "-q"]);
    let there = subjects(&work, "origin/main..origin/feat");
    let gone: BTreeSet<String> = ever.difference(&there).cloned().collect();
    let (was, was_there) = (heads(&work), heads(&origin));
    let old = sh(&work, &["log", "--graph", "--format=%h %s%d", "feat", "origin/feat"]);
    let shown = plan(&git, "feat", case.picked).unwrap();
    let take = case.picked.or(shown.keeps.map(|k| k.take)).unwrap_or(Take::Both);
    let pulled = pull_as(&git, "feat", take, shown.pin.as_ref());
    let said = pulled.as_ref().map_or_else(|e| format!("{e:#}"), Clone::clone);
    let told = format!(
        "{:?} {:?}\n{said}\n{old}\nthen\n{}",
        shown.steps,
        shown.notes,
        sh(&work, &["log", "--graph", "--format=%h %s%d", "feat"])
    );
    prop_assert_eq!(heads(&origin), was_there.clone(), "a pull moved origin: {}", &told);
    let has = subjects(&work, "origin/main..feat");
    let nothing = said.starts_with("Nothing to pull");
    prop_assert_eq!(pulled.is_err() || nothing, shown.blocked.is_some(), "{:?}: {}", shown.blocked, &told);
    if pulled.is_err() {
        prop_assert_eq!(case.picked, Some(Take::Both), "what it opens with stopped: {}", &told);
        prop_assert_eq!(heads(&work), was, "it was refused and moved something: {}", &told);
        prop_assert!(!unsent.is_empty(), "nothing of mine was in the way: {told}");
        return Ok(());
    }
    let back: Vec<_> = has.intersection(&gone).collect();
    prop_assert!(back.is_empty(), "{back:?} is back: {told}");
    let names = shown.notes.join("\n");
    let left: Vec<_> = unsent.difference(&has).collect();
    prop_assert!(take == Take::Theirs || left.is_empty(), "{left:?} is lost: {told}");
    prop_assert!(left.iter().all(|c| names.contains(*c)), "{left:?} left and was not named: {told}");
    let missing: Vec<_> = there.difference(&has).filter(|s| s.starts_with("carla: ")).collect();
    prop_assert!(missing.is_empty(), "{missing:?} did not come: {told}");
    if unsent.is_empty() || (take == Take::Theirs && left.len() == unsent.len()) {
        level(&work, &git, &told)?;
        prop_assert_eq!(heads(&origin), was_there, "a push after it moved origin: {}", &told);
    } else {
        prop_assert!(!said.contains("rebase"), "{told}");
    }
    if case.child {
        // What left the branch is still on the one that was cut from it.
        let own = if case.late { unsent } else { BTreeSet::new() };
        let clashes = case.late && take == Take::Theirs && case.mine.contains(&Mine::Clash);
        rides(&work, &git, (&gone, &has.union(&own).cloned().collect()), clashes, &told)?;
    }
    Ok(())
}

/// `top` on feat, sent by plain git.
fn stacks(work: &Path, git: &Recording) {
    sh(work, &["checkout", "-q", "-b", "top"]);
    commit(work, "top", "top\n", "me: on top");
    track(git, "top", "feat").unwrap();
    sh(work, &["push", "-q", "-u", "origin", "top"]);
    sh(work, &["checkout", "-q", "feat"]);
}

/// feat is where origin has it, nothing asks for a push of it, and one sends nothing.
fn level(work: &Path, git: &Recording, told: &str) -> Result<(), TestCaseError> {
    let at = |r: &str| sh(work, &["rev-parse", r]);
    prop_assert_eq!(at("feat"), at("origin/feat"), "not as on origin: {}", told);
    prop_assert!(!told.contains("Push when ready"), "there is nothing to push: {told}");
    let row = row(git, &FakeForge::new(ProviderKind::GitHub), "feat");
    let asks = row.as_ref().is_some_and(|r| {
        matches!(r.state, BranchState::Unpushed { .. } | BranchState::RemoteChanged | BranchState::Diverged)
    });
    prop_assert!(!asks, "{:?}: {told}", row.map(|r| r.state));
    let again = pull_remote(git, "feat").unwrap();
    prop_assert!(again.starts_with("Nothing to pull"), "{again}: {told}");
    drop(push_branch(git, "feat"));
    Ok(())
}

/// What sits on it goes onto their version, with its own commit and none of my old ones under it.
fn rides(
    work: &Path,
    git: &Recording,
    (gone, under): (&BTreeSet<String>, &BTreeSet<String>),
    clashes: bool,
    told: &str,
) -> Result<(), TestCaseError> {
    let went = restack(git, "top");
    // Mine that clashes with theirs clashes there as well, and is a person's to solve.
    if clashes && matches!(went, Ok(Restacked::Conflict(_))) {
        return Ok(());
    }
    prop_assert!(matches!(went, Ok(Restacked::Done(_))), "{went:?}: {told}");
    let has = subjects(work, "origin/main..top");
    let mut meant = under.clone();
    meant.insert("me: on top".into());
    prop_assert!(has.is_disjoint(gone), "old ones came along on top, {has:?}: {told}");
    prop_assert_eq!(has, meant, "{}", told);
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 96, ..oracle::config() })]

    #[test]
    fn a_pull_after_a_hand_over_gets_their_changes(case in case()) {
        holds(&case)?;
    }
}

/// What the owner met: they started over on it, and Pull put my old commits back on top.
#[test]
fn a_branch_that_was_started_over_by_a_teammate_is_theirs_after_a_pull() {
    let case = |sent, child| Case {
        commits: 2,
        sent,
        mate: vec![Mate::TakesOffAll],
        each: false,
        heard: true,
        mine: Vec::new(),
        tracked: true,
        child,
        late: false,
        picked: None,
    };
    for sent in [Sent::Git, Sent::App, Sent::AppThenGit, Sent::RestackedThenApp, Sent::OtherClone] {
        holds(&case(sent, true)).unwrap();
        holds(&case(sent, false)).unwrap();
    }
}
