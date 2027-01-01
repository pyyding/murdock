//! Law: after a Pull every commit made here and not pushed yet is still on the branch, by its change and its whole
//! message, and so is all that somebody else put on origin; or nothing changed and it says why. What origin has of the
//! person's own from before they rewrote it here is no news: it does not come back, is not named, and where it is all
//! that origin has more, there is nothing to pull. And whatever became of the Pull, a push that goes after it takes no
//! commit of somebody else's off origin.
//! (`stack::pull_remote`, what Pull does in the window, on the phone and in the command line, and `push_branch`.)
//!
//! Source: `docs/stacking-model.md` decision 7, "Pull loses nothing made here" and "Mine is what a push from here brought
//! there first", 2026-12-23.
//! Domain: one branch of two commits, pushed once. It may have a past with a teammate's commit: pulled, pulled and
//! undone, pulled and reset away, that with mine pushed on top first, looked at under the branch's name, or pulled
//! before the branch was deleted and made again. Then here up to three of: a commit, one with nothing in it, the
//! newest reworded, changed, dropped, both made one, the branch put on a moved trunk. On the teammate's clone,
//! which may be my own other machine, nothing, up to two commits, one with my own change under another message,
//! that and one with my message on another change, the newest amended, or the branch put on a moved trunk. The
//! branch in a stack or in none, checked out or not.
//! Held apart: what was pushed and somebody took off or rewrote on origin (`oracle_stack_handover`), and
//! merges in what is moved, which stop it (`stack_pull`).
//! Reference: each commit's message and the lines it adds, read before the pull and after it with plain git.
//! Production path: `murdock_core::stack::{pull_remote, push_branch}`, and `stack::plan::pull_as`, which has to say the
//! same first.
//! Prove it rejects: `the_check_sees_a_reworded_commit_that_is_gone`, `the_check_sees_messages_that_changed_places`.

mod oracle;
mod support;

use std::path::Path;

use murdock_core::git::journal::{self, By};
use murdock_core::stack::{PutsBack, Store, Take, plan, pull_remote, track};
use proptest::prelude::*;
use support::*;

/// What the branch went through with a teammate's commit before.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Past {
    Nothing,
    Pulled,
    Undone,
    Reset,
    LookedAt,
    MadeAgain,
    /// Pulled, mine pushed on top, and both reset away.
    PushedOn,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Here {
    Commit,
    Empty,
    Reword,
    Change,
    Drop,
    Squash,
    Rebase,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mate {
    Nothing,
    One,
    Two,
    /// The change my next commit makes, under words of their own.
    MyChange,
    /// That, and my words on another change.
    MyWords,
    Amend,
    Rebase,
}

/// The whole message and the added lines of a commit.
type Made = (String, Vec<String>);

fn commits(dir: &Path, range: &str) -> Vec<Made> {
    let log = sh(dir, &["log", "--reverse", "--format=commit%x00%B%x00", "-p", "-U0", range, "--"]);
    let mut all: Vec<Made> = Vec::new();
    for one in log.split("commit\0").skip(1) {
        let (message, patch) = one.split_once('\0').unwrap();
        let adds = patch.lines().filter(|l| l.starts_with('+') && !l.starts_with("+++"));
        all.push((message.trim().to_string(), adds.map(str::to_string).collect()));
    }
    all
}

/// Those of `before` that no commit of `after` stands for: with the message, and with the lines but for such as another
/// one there adds. Each stands for one.
fn lost(before: &[Made], after: &[Made]) -> Vec<Made> {
    let (mut left, mut gone) = (after.to_vec(), before.to_vec());
    let there = |line: &String| after.iter().any(|(_, adds)| adds.contains(line));
    let stands = |(said, adds): &Made, (says, has): &Made| {
        said == says
            && adds.is_empty() == has.is_empty()
            && has.iter().all(|l| adds.contains(l))
            && adds.iter().all(|l| has.contains(l) || there(l))
    };
    gone.retain(|c| match left.iter().position(|a| stands(c, a)) {
        Some(at) => {
            left.remove(at);
            false
        }
        None => true,
    });
    gone
}

/// A message of which more than the title counts.
fn says(title: &str) -> String {
    format!("{title}\n\nWhy: {title}")
}

fn does(work: &Path, here: Here, n: usize) {
    let amend =
        |title: &str| drop(sh(work, &["commit", "-q", "--amend", "--allow-empty", "-m", &says(title)]));
    match here {
        Here::Commit => {
            commit(work, &format!("mine-{n}"), &format!("mine {n}\n"), &says(&format!("me: more {n}")))
        }
        Here::Empty => {
            sh(work, &["commit", "-q", "--allow-empty", "-m", &says(&format!("me: empty {n}"))]);
        }
        Here::Reword => amend(&format!("me: reworded {n}")),
        Here::Change => {
            stage(work, &format!("changed-{n}"), &format!("changed {n}\n"));
            amend(&format!("me: changed {n}"));
        }
        Here::Drop => {
            sh(work, &["reset", "-q", "--hard", "HEAD~1"]);
        }
        Here::Squash => {
            sh(work, &["reset", "-q", "--soft", "HEAD~1"]);
            amend(&format!("me: squashed {n}"));
        }
        Here::Rebase => {
            sh(work, &["checkout", "-q", "main"]);
            commit(work, &format!("trunk-{n}"), "trunk\n", "main: moved");
            sh(work, &["checkout", "-q", "feat"]);
            sh(work, &["rebase", "-q", "main"]);
        }
    }
}

/// Mine, and mine to take off again.
const ON_TOP: &str = "me: on top";

/// `work` goes through it with what `mate` put on origin.
fn lives(work: &Path, git: &murdock_core::git::journal::Recording, past: Past, pushed: &str) {
    let pull = || journal::recorded(git, By::Command, "pull", |git| pull_remote(git, "feat")).unwrap().1;
    match past {
        Past::Nothing => {}
        Past::Pulled => drop(pull()),
        Past::Undone => {
            journal::undo(git, &pull().entry.unwrap()).unwrap();
        }
        Past::Reset => {
            pull();
            sh(work, &["reset", "-q", "--hard", pushed]);
        }
        Past::LookedAt => {
            sh(work, &["fetch", "-q"]);
            sh(work, &["checkout", "-q", "main"]);
            sh(work, &["branch", "-m", "feat", "saved"]);
            sh(work, &["checkout", "-q", "-b", "look", "origin/feat"]);
            sh(work, &["branch", "-m", "feat"]);
            sh(work, &["reset", "-q", "--hard", "saved"]);
        }
        Past::PushedOn => {
            pull();
            commit(work, "on-top", "on top\n", ON_TOP);
            push_branch(git, "feat").unwrap();
            sh(work, &["reset", "-q", "--hard", pushed]);
        }
        Past::MadeAgain => {
            pull();
            sh(work, &["checkout", "-q", "main"]);
            sh(work, &["branch", "-q", "-D", "feat"]);
            sh(work, &["checkout", "-q", "-b", "feat", pushed]);
        }
    }
}

fn past() -> impl Strategy<Value = Past> {
    use Past::*;
    prop::sample::select(vec![Pulled, Undone, Reset, LookedAt, MadeAgain, PushedOn])
}

fn here() -> impl Strategy<Value = Here> {
    prop_oneof![
        3 => Just(Here::Commit),
        1 => Just(Here::Empty),
        3 => Just(Here::Reword),
        2 => Just(Here::Change),
        1 => Just(Here::Drop),
        1 => Just(Here::Squash),
        1 => Just(Here::Rebase),
    ]
}

fn mate() -> impl Strategy<Value = Mate> {
    prop_oneof![
        2 => Just(Mate::Nothing),
        3 => Just(Mate::One),
        1 => Just(Mate::Two),
        1 => Just(Mate::MyChange),
        1 => Just(Mate::MyWords),
        1 => Just(Mate::Amend),
        1 => Just(Mate::Rebase),
    ]
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 96, ..oracle::config() })]

    #[test]
    fn a_pull_loses_no_commit_made_here_and_brings_all_of_theirs(
        mine in prop::collection::vec(here(), 0..=3),
        theirs in mate(),
        tracked in prop::bool::weighted(0.8),
        away in any::<bool>(),
        my_machine in any::<bool>(),
    ) {
        holds(Past::Nothing, &mine, theirs, (tracked, away, my_machine))?;
    }

    #[test]
    fn nor_where_a_commit_of_theirs_was_on_the_branch_before(
        past in past(),
        mine in prop::collection::vec(here(), 0..=2),
        theirs in mate(),
        tracked in prop::bool::weighted(0.8),
        my_machine in any::<bool>(),
    ) {
        holds(past, &mine, theirs, (tracked, false, my_machine))?;
    }
}

fn holds(
    past: Past,
    mine: &[Here],
    theirs: Mate,
    (tracked, away, my_machine): (bool, bool, bool),
) -> Result<(), TestCaseError> {
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    let first = sh(&work, &["rev-parse", "main"]);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "one", "one\n", &says("me: one"));
    commit(&work, "two", "two\n", &says("me: two"));
    if tracked {
        track(&git, "feat", "main").unwrap();
    }
    push_branch(&git, "feat").unwrap();
    let pushed = sh(&work, &["rev-parse", "feat"]);

    let mate = clone_at(&origin, "mate", "feat");
    // `sh` signs as nobody in particular, over what a checkout says.
    let me = sh(&work, &["config", "user.email"]);
    let email = if my_machine { me } else { "mate@example.com".into() };
    let signs = |args: &[&str]| {
        let by = format!("user.email={email}");
        sh(&mate, &[&["-c", &by, "-c", "user.name=Mate"], args].concat())
    };
    let commit_there = |file: &str, content: &str, message: &str| {
        std::fs::write(mate.join(file), content).unwrap();
        sh(&mate, &["add", file]);
        signs(&["commit", "-q", "-m", message]);
    };
    if past != Past::Nothing {
        commit_there("before", "before\n", &says("mate: before"));
        sh(&mate, &["push", "-q", "origin", "feat"]);
    }
    lives(&work, &git, past, &pushed);
    sh(&mate, &["pull", "-q", "--ff-only"]);

    for (n, how) in mine.iter().enumerate() {
        // A branch with nothing on it is another matter.
        let left = sh(&work, &["rev-list", "--count", "main..feat"]);
        let needs = match how {
            Here::Drop | Here::Squash => 2,
            _ => 1,
        };
        if left.parse::<usize>().unwrap() >= needs {
            does(&work, *how, n);
        }
    }

    let my_change = || commit_there("mine-0", "mine 0\n", &says("mate: the same"));
    match theirs {
        Mate::Nothing => {}
        Mate::One | Mate::Two => {
            for n in 0..if theirs == Mate::One { 1 } else { 2 } {
                commit_there(&format!("mate-{n}"), &format!("mate {n}\n"), &says(&format!("mate: {n}")));
            }
        }
        Mate::MyChange => my_change(),
        Mate::MyWords => {
            my_change();
            commit_there("other", "other\n", &says("me: more 0"));
        }
        Mate::Amend => {
            stage(&mate, "mate-a", "mate a\n");
            signs(&["commit", "-q", "--amend", "-m", &says("mate: amended")]);
        }
        Mate::Rebase => {
            sh(&mate, &["checkout", "-q", "main"]);
            commit_there("mate-trunk", "x\n", "main: theirs");
            sh(&mate, &["checkout", "-q", "feat"]);
            signs(&["rebase", "-q", "main"]);
        }
    }
    sh(&mate, &["push", "-q", "-f", "origin", "feat"]);
    if away {
        sh(&work, &["checkout", "-q", "main"]);
    }

    let was = sh(&work, &["rev-parse", "feat"]);
    let on = git.current_branch().unwrap();
    let mut put_on = commits(&mate, &format!("{pushed}..feat"));
    put_on.retain(|c| c.0 != ON_TOP);
    // Not trunk's, which the branch was put on, or theirs, which it was made on.
    let mut made = commits(&work, &format!("{pushed}..feat"));
    made.retain(|c| c.0.starts_with("me: ") && !put_on.contains(c));
    if theirs == Mate::Amend {
        // What they took off is theirs to say, also where it was put on a moved trunk here.
        let sent = commits(&work, &format!("{first}..{pushed}"));
        let there = commits(&mate, &format!("{first}..feat"));
        made.retain(|c| !sent.contains(c) || there.contains(c));
    }
    let old = commits(&work, &format!("feat..{pushed}"));
    let here_before = commits(&work, &format!("{first}..feat"));
    sh(&work, &["fetch", "-q"]);
    let shown =
        plan::pull_as(&git, &murdock_core::forge::local::LocalForge::default(), "feat", Some(Take::Both))
            .unwrap();
    prop_assert_eq!(&sh(&work, &["rev-parse", "feat"]), &was, "the plan moved it");
    let pulled = pull_remote(&git, "feat");
    let now = sh(&work, &["rev-parse", "feat"]);
    let has = commits(&work, &format!("{first}..feat"));
    let told = pulled.as_ref().map_or_else(|e| format!("{e:#}"), Clone::clone);
    let case = format!("{told}\n{}", sh(&work, &["log", "--graph", "--oneline", "feat", "origin/feat"]));

    prop_assert_eq!(git.current_branch().unwrap(), on);
    prop_assert_eq!(sh(&work, &["status", "--porcelain"]), "", "{}", case);
    prop_assert!(!told.contains("git rebase origin/feat"), "{}", case);
    let changes = now != was;
    prop_assert!(shown.blocked.is_none() == changes, "the card says {:?}: {case}", shown.blocked);
    if changes {
        prop_assert!(pulled.is_ok(), "it failed and moved the branch: {case}");
        let gone = lost(&made, &has);
        prop_assert!(gone.is_empty(), "lost {gone:?}: {case}");
        let missing = lost(&put_on, &has);
        prop_assert!(missing.is_empty(), "theirs did not come: {missing:?}: {case}");
        let taken = commits(&work, "main..feat").iter().any(|(m, _)| m.starts_with("main: moved"));
        prop_assert!(!taken, "trunk's came along as mine: {case}");
    }
    let on_top = matches!(theirs, Mate::Nothing | Mate::One | Mate::Two);
    if !old.is_empty() && on_top && !mine.contains(&Here::Drop) {
        let back = old.iter().filter(|c| has.contains(c) && !made.contains(c)).count();
        prop_assert_eq!(back, 0, "old ones came back: {}", case);
        let title = |c: &Made| c.0.lines().next().unwrap().to_string();
        prop_assert!(!old.iter().any(|c| told.contains(&title(c))), "old ones are named: {case}");
    }
    // With nothing here that origin lacks, what it has more was dropped here, and Pull is how it comes back.
    let behind = made.is_empty() && was != pushed && !put_on.iter().any(|c| here_before.contains(c));
    let nothing = told.starts_with("Nothing to pull into feat: ");
    if theirs == Mate::Nothing && !behind && lost(&put_on, &here_before).is_empty() {
        prop_assert!(!changes && nothing, "{case}");
    }
    if nothing {
        prop_assert!(lost(&put_on, &has).is_empty(), "theirs is not said to be there: {case}");
    }
    if changes && tracked {
        prop_assert!(pull_remote(&git, "feat").unwrap().starts_with("Nothing to pull"), "{case}");
        prop_assert_eq!(sh(&work, &["rev-parse", "feat"]), now);
        let noted = Store::load(&git).unwrap().get("feat").unwrap().upstream.clone().unwrap().head;
        prop_assert_eq!(noted, sh(&work, &["rev-parse", "origin/feat"]));
    }
    let sent = push_branch(&git, "feat");
    // Theirs took a commit off that was put on another base here meanwhile: a push asks.
    let asks = theirs == Mate::Amend && sent.as_ref().is_err_and(|e| e.is::<PutsBack>());
    let goes = (changes && tracked) || (nothing && !behind);
    prop_assert!(!goes || sent.is_ok() || asks, "what was pulled cannot be pushed: {sent:?}: {case}");
    let there = commits(&origin, &format!("{first}..feat"));
    let taken_off = lost(&put_on, &there);
    prop_assert!(taken_off.is_empty(), "a push took {taken_off:?} off origin: {sent:?}: {case}");
    Ok(())
}

#[test]
fn the_check_sees_a_reworded_commit_that_is_gone() {
    let (_t, work, _git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "one", "one\n", "me: one");
    let old = commits(&work, "main..feat");
    sh(&work, &["commit", "-q", "--amend", "-m", "me: better"]);
    let made = commits(&work, "main..feat");
    assert_eq!((lost(&made, &old).len(), lost(&made, &made)), (1, vec![]));
}

/// The same titles and lines, each on another commit and with nothing under the title.
#[test]
fn the_check_sees_messages_that_changed_places() {
    let (_t, work, _git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "one", "one\n", "one\n\nfirst explanation");
    commit(&work, "two", "two\n", "two\n\nsecond explanation");
    let made = commits(&work, "main..feat");
    for (first, second) in [("two", "one"), ("one", "two")] {
        sh(&work, &["checkout", "-q", "-B", "broken", "main"]);
        commit(&work, "one", "one\n", first);
        commit(&work, "two", "two\n", second);
        assert_eq!(lost(&made, &commits(&work, "main..broken")).len(), 2);
    }
}
