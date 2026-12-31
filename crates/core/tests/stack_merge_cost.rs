//! What the window of a merge costs in gits before Merge can be pressed, and what it says of branches beside it. On a Mac
//! where git takes 20 ms to start it was 10 seconds: 453 of them, one after another.

use std::path::PathBuf;

use murdock_core::config::Commits;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{MergeStrategy, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::git::look;
use murdock_core::stack::effect::{self, After, There, after_merge, after_plan};
use murdock_core::stack::merge::{plan_as, run_as, sync_after};
use murdock_core::stack::state::BranchInfo;
use murdock_core::stack::{self, track};
use murdock_core::trace::{Flow, Outcome};

mod support;
use support::*;

/// What follows a merge of `landed` with every tick on and off and by every way, as the window reads it with the `rows` of
/// the list.
fn each_way(git: &Recording, forge: &FakeForge, rows: &[BranchInfo], landed: &str) -> Vec<After> {
    let (open, trees) = (effect::open_of(rows), effect::trees_of(git, &[landed]).unwrap());
    let mut all = Vec::new();
    for there in [There::Goes, There::Kept] {
        for way in [MergeStrategy::Squash, MergeStrategy::MergeCommit, MergeStrategy::FastForward] {
            for trees in [&[][..], &trees] {
                all.push(after_merge((git, forge, there), &open, rows, &[landed], way, trees).unwrap());
            }
        }
    }
    all
}

#[test]
fn the_window_of_a_merge_costs_a_handful_of_gits_however_many_branches_have_nothing_to_do_with_it() {
    let cost = |others: usize, lows: usize| {
        let (_t, _work, git, forge) = busy(others, lows);
        let rows = infos(&git, &forge);
        let flow = Flow::start("test", "merge window");
        let at_once = look::one(|| each_way(&git, &forge, &rows, "wt-one"));
        let cost = flow.cost().git();
        flow.end(Outcome::Ok);
        assert!(at_once.iter().all(|after| after.agreed.known), "{at_once:?}");
        assert_eq!(at_once, each_way(&git, &forge, &rows, "wt-one"), "each by itself says the same");
        cost
    };
    let one = cost(12, 1);
    assert!(one <= 20, "{one}");
    assert_eq!([cost(4, 1), cost(12, 3)], [one; 2]);
}

/// Merging `wt-one` said a paragraph about `low`, with commands to type.
#[test]
fn a_merge_says_nothing_of_a_branch_it_does_not_touch_and_names_no_command_for_one_it_does() {
    let (_t, _work, git, forge) = busy(0, 1);
    let rows = infos(&git, &forge);
    for after in each_way(&git, &forge, &rows, "wt-one") {
        assert!(!after.notes.iter().any(|n| n.contains("low-0")), "{after:?}");
        assert!(after.agreed.left.is_empty() && after.agreed.beside.contains_key("low-0"), "{after:?}");
        assert!(after.effects.iter().all(|e| e.restacks().is_none()), "{after:?}");
    }
    // `low` sits on what merges now.
    let (_t, _work, git, forge) = busy(0, 1);
    forge.set_state("done-0", PrState::Open);
    for after in each_way(&git, &forge, &infos(&git, &forge), "done-0") {
        let of_it: Vec<_> = after.notes.iter().filter(|n| n.starts_with("low-0 is not restacked")).collect();
        let [says] = of_it[..] else { panic!("{after:?}") };
        assert!(
            says.ends_with("Pull low-0 to give mine a name of its own, or to take theirs in here"),
            "{says}"
        );
        assert!(!says.contains('`'), "{says}");
        let typed =
            after.notes_typed().into_iter().find(|n| n.starts_with("low-0 is not restacked")).unwrap();
        assert!(typed.contains(" rename low-0 NEW`"), "a terminal has commands: {typed}");
        assert_eq!(after.notes_typed().len(), after.notes.len());
    }
}

/// `mid` goes into `low`, whose name on origin is somebody else's branch now.
#[test]
fn a_merge_says_what_stays_of_the_branch_it_goes_into() {
    for low in [PrState::Merged, PrState::Open] {
        let (_t, _work, git, forge) = busy(0, 1);
        forge.set_state("low-0", low);
        for after in each_way(&git, &forge, &infos(&git, &forge), "mid-0") {
            let of_it = after.notes.iter().filter(|n| n.starts_with("low-0 is not restacked")).count();
            assert_eq!((of_it, after.agreed.beside.len()), (1, 0), "{low:?}: {after:?}");
        }
    }
}

/// `low` stays where it was, as before the merge, and its row in the list says so.
#[test]
fn a_merge_does_not_end_in_a_stop_at_a_branch_it_did_not_name() {
    let (_t, _work, git, forge) = busy(0, 1);
    let rows = infos(&git, &forge);
    let p = plan_as(&git, &forge, &rows, "wt-one", Commits::One).unwrap();
    let after = after_plan(&git, &forge, &rows, &p).unwrap();
    assert!(!after.notes.iter().any(|n| n.contains("low-0")), "{after:?}");
    let was = ["low-0", "mid-0"].map(|b| git.rev_parse(b).unwrap());
    let synced = sync_after(&git, &forge, &run_as(&git, &forge, &p, false).unwrap(), &after.agreed).unwrap();
    assert!(!synced.is_partial() && !synced.told().contains("not restacked"), "{synced:#?}");
    assert_eq!(was, ["low-0", "mid-0"].map(|b| git.rev_parse(b).unwrap()));
    // Asked for by itself, a sync says it.
    let alone = stack::sync(&git, &forge).unwrap();
    assert!(alone.told().contains("low-0 is not restacked"), "{alone:#?}");
}

/// A commit made here after the window was read, or a branch taken off origin: no window and no row had that yet.
#[test]
fn a_merge_says_why_one_beside_it_stays_where_the_reason_is_a_new_one() {
    for deleted in [false, true] {
        let (t, work, git, forge) = busy(0, 1);
        let rows = infos(&git, &forge);
        let p = plan_as(&git, &forge, &rows, "wt-one", Commits::One).unwrap();
        let after = after_plan(&git, &forge, &rows, &p).unwrap();
        if deleted {
            sh(&t.path().join("origin.git"), &["update-ref", "-d", "refs/heads/low-0"]);
        } else {
            sh(&work, &["checkout", "-q", "low-0"]);
            adds(&work, "Later");
            sh(&work, &["checkout", "-q", "main"]);
        }
        let ran = run_as(&git, &forge, &p, false).unwrap();
        let synced = sync_after(&git, &forge, &ran, &after.agreed).unwrap();
        assert!(synced.told().contains("low-0"), "{deleted}: {synced:#?}");
    }
}

/// Mine alone is on origin, and I went back a commit here: nobody has news of it, and origin still has it.
#[test]
fn a_branch_that_is_only_behind_origin_is_left_until_it_is_pulled() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for (b, on) in [("low", "main"), ("feat", "low")] {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        (1..=2).for_each(|i| adds(&work, &format!("{b}-{i}")));
        track(&git, b, on).unwrap();
    }
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    sh(&work, &["checkout", "-q", "main"]);
    for after in each_way(&git, &forge, &infos(&git, &forge), "low") {
        assert!(after.notes.iter().any(|n| n.ends_with("Pull feat first")), "{after:?}");
        assert!(after.effects.iter().all(|e| e.restacks().is_none()), "{after:?}");
    }
}

/// `wt-one` is open in a worktree and about to merge, and `wt-two` in another. `others` are stacked in fours. Each of `lows`
/// is three more: `done` merged and is still here, `low` on it merged too, has a commit of mine and is somebody else's on
/// origin now, and `mid` sits on that. Main has new commits on origin.
fn busy(others: usize, lows: usize) -> (tempfile::TempDir, PathBuf, Recording, FakeForge) {
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let make = |b: &str, on: &str, n: usize| {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        (1..=n).for_each(|i| adds(&work, &format!("{b}-{i}")));
        track(&git, b, on).unwrap();
    };
    for n in 0..lows {
        make(&format!("done-{n}"), "main", 1);
        make(&format!("low-{n}"), &format!("done-{n}"), 1);
        make(&format!("mid-{n}"), &format!("low-{n}"), 1);
    }
    make("wt-one", "main", 2);
    make("wt-two", "main", 1);
    let mut under = "main".to_string();
    for n in 0..others {
        let b = format!("other-{n}");
        make(&b, if n % 4 == 0 { "main" } else { &under }, 1);
        under = b;
    }
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    for n in 0..lows {
        let (done, low) = (format!("done-{n}"), format!("low-{n}"));
        for b in [&done, &low] {
            merges(&origin, &forge, b);
            forge.set_merge_commit(b, &sh(&origin, &["rev-parse", "main"]));
        }
        // Somebody else's work under the name of mine.
        sh(&origin, &["update-ref", &format!("refs/heads/{low}"), "main~2"]);
        mates_commit(&origin, &low, "Theirs", &CARLA);
        sh(&work, &["checkout", "-q", &low]);
        adds(&work, &format!("Mine {n}, never pushed"));
    }
    sh(&work, &["checkout", "-q", "main"]);
    for n in 1..=2 {
        mates_commit(&origin, "main", &format!("main {n}"), &CARLA);
    }
    for b in ["wt-one", "wt-two"] {
        sh(&work, &["worktree", "add", "-q", t.path().join(b).to_str().unwrap(), b]);
    }
    sh(&work, &["fetch", "-q", "origin"]);
    (t, work, git, forge)
}
