//! `stack::merge` against real repositories: what a stack merge would do, and what stops it.
//!
//! The plan is the whole safety of the thing — it is what `--dry-run` prints and what the
//! preview draws — so these say, shape of stack by shape of stack, which pull requests land
//! and where the run gets no further.

use std::path::PathBuf;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{Build, BuildState, Forge, MergeStrategy, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::merge::{Why, chain, plan, run_as};
use murdock_core::stack::{Store, branch_states, track, track_known};

mod support;
use support::*;

/// main ← feat-a ← feat-b ← feat-c, every one of them an open pull request.
fn stacked() -> (tempfile::TempDir, PathBuf, Recording, FakeForge) {
    stacked_on(ProviderKind::Bitbucket, true)
}

/// The same on another host, GitHub with its own stacks, and with or without feat-c.
fn stacked_on(kind: ProviderKind, top: bool) -> (tempfile::TempDir, PathBuf, Recording, FakeForge) {
    let (t, work, git) = repo();
    greek(&work, &git, top);
    let forge = FakeForge::new(kind);
    if kind == ProviderKind::GitHub {
        forge.links_stacks();
        forge.set_strategies(&[MergeStrategy::Rebase]);
    }
    submit_all(&git, &forge, &asks_as_planned(&git, &forge)).unwrap();
    (t, work, git, forge)
}

#[test]
fn a_stack_plans_bottom_first_each_branch_onto_the_one_below() {
    let (_t, _w, git, forge) = stacked();
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    let steps: Vec<(&str, &str)> = p.steps.iter().map(|s| (s.branch.as_str(), s.onto.as_str())).collect();
    assert_eq!(steps, [("feat-a", "main"), ("feat-b", "feat-a"), ("feat-c", "feat-b")]);
    assert_eq!(p.stop, None, "nothing in the way, so the whole chain lands");
    assert_eq!(p.trunk, "main");
    // What each one puts on the branch below: fast-forward makes no commit of its own.
    assert_eq!(p.steps[0].lands, ["a: greek"]);
    assert_eq!(p.steps[2].lands, ["c: sea"]);
}

#[test]
fn the_plan_is_the_stack_below_the_branch_asked_for() {
    let (_t, _w, git, forge) = stacked();
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-b").unwrap();
    let steps: Vec<&str> = p.steps.iter().map(|s| s.branch.as_str()).collect();
    assert_eq!(steps, ["feat-a", "feat-b"], "what is stacked above is left where it is");
    assert_eq!(p.stop, None);
}

#[test]
fn a_draft_stops_the_run_under_it_and_everything_below_still_lands() {
    let (_t, _w, git, forge) = stacked();
    forge.set_draft("feat-b", true);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    let steps: Vec<&str> = p.steps.iter().map(|s| s.branch.as_str()).collect();
    assert_eq!(steps, ["feat-a"]);
    let stop = p.stop.expect("a draft is a stop");
    assert_eq!(stop.branch, "feat-b");
    assert_eq!(stop.why, Why::NotOpen("still a draft"));
    assert!(stop.describe().contains("feat-b"), "the line names the branch: {}", stop.describe());
}

/// The host judges approvals, so a "changes requested" is said beside the step and stops nothing.
#[test]
fn who_asks_for_changes_is_named_on_the_step_and_stops_nothing() {
    let (_t, _w, git, forge) = stacked();
    forge.request_changes(forge.pr("feat-b").id, "abc").unwrap();
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    let asks: Vec<&[String]> = p.steps.iter().map(|s| s.objectors.as_slice()).collect();
    assert_eq!(asks, [&[][..], &["me".to_string()], &[]]);
    assert_eq!(p.stop, None);
    let said = |who: &[&str]| murdock_core::forge::objection(who);
    assert_eq!(said(&[]), None);
    assert_eq!(said(&["Carla"]).unwrap(), "Carla asks for changes");
    assert_eq!(said(&["Carla", "Jonas"]).unwrap(), "Carla and Jonas ask for changes");
    assert_eq!(said(&["Carla", "Jonas", "Aino"]).unwrap(), "Carla and 2 others ask for changes");
}

#[test]
fn another_authors_pull_request_can_land_when_the_host_allows_it() {
    let (_t, _w, git, forge) = stacked();
    forge.set_author("feat-b", "Carla");
    forge.set_source_commit("feat-b", &git.rev_parse("feat-b").unwrap());
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    assert_eq!(p.steps.len(), 3);
    assert_eq!(p.stop, None);
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{report:?}");
    assert_eq!(forge.pr("feat-b").state, PrState::Merged);
}

/// The branch under a teammate's pull request outlives its own merge, as that still goes to it, and no longer than the
/// run: it goes as the plan said.
#[test]
fn a_branch_under_a_teammates_step_goes_once_that_has_landed_too() {
    use murdock_core::stack::{effect, merge::sync_after};
    for kind in [ProviderKind::Bitbucket, ProviderKind::GitLab] {
        let (t, _work, git, forge) = stacked_on(kind, true);
        let origin = t.path().join("origin.git");
        forge.moves_refs(&origin);
        forge.set_author("feat-b", "Carla");
        let all = infos(&git, &forge);
        let p = plan(&git, &forge, &all, "feat-c").unwrap();
        assert_eq!((p.steps.len(), &p.stop), (3, &None), "{kind:?}");
        let after = effect::after_plan(&git, &forge, &all, &p).unwrap();
        let ran = run_as(&git, &forge, &p, false).unwrap();
        assert!(!ran.is_partial(), "{kind:?}: {ran:?}");
        let synced = sync_after(&git, &forge, &ran, &after.agreed).unwrap();
        assert_eq!(heads(&origin).lines().count(), 1, "{kind:?}: {synced:?} {}", heads(&origin));
    }
}

#[test]
fn another_authors_draft_still_stops_the_stack() {
    let (_t, _w, git, forge) = stacked();
    forge.set_author("feat-b", "Carla");
    forge.set_draft("feat-b", true);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    assert_eq!(p.steps.len(), 1);
    assert_eq!(p.stop.unwrap().why, Why::NotOpen("still a draft"));
}

#[test]
fn the_preview_stops_when_the_hosts_head_differs_from_the_local_branch() {
    let (_t, _w, git, forge) = stacked();
    forge.set_author("feat-b", "Carla");
    forge.set_source_commit("feat-b", "000000000000");
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    assert_eq!(p.steps.len(), 1);
    assert_eq!(p.stop.unwrap().why, Why::HeadChanged);
}

#[test]
fn a_host_visible_stack_plans_from_remote_branches_without_local_stack_metadata() {
    let (_t, work, git, forge) = stacked();
    for branch in ["feat-a", "feat-b", "feat-c"] {
        forge.set_author(branch, "Carla");
        forge.set_source_commit(branch, &git.rev_parse(branch).unwrap());
    }
    sh(&work, &["checkout", "-q", "main"]);
    for branch in ["feat-a", "feat-b", "feat-c"] {
        sh(&work, &["branch", "-D", branch]);
    }

    let rows = infos(&git, &forge);
    let p = plan(&git, &forge, &rows, "feat-c").unwrap();
    assert_eq!(p.steps.len(), 3);
    assert_eq!(p.stop, None);
    assert_eq!(p.steps[2].tip, git.rev_parse("origin/feat-c").unwrap());
}

#[test]
fn authored_pull_requests_stay_in_the_list_without_local_branches() {
    let (_t, work, git, forge) = stacked();
    for branch in ["feat-a", "feat-b", "feat-c"] {
        forge.set_source_commit(branch, &git.rev_parse(branch).unwrap());
    }
    sh(&work, &["checkout", "-q", "main"]);
    for branch in ["feat-a", "feat-b", "feat-c"] {
        sh(&work, &["branch", "-D", branch]);
    }

    let rows = infos(&git, &forge);
    assert_eq!(chain(&rows, "feat-c"), ["feat-a", "feat-b", "feat-c"], "{rows:?}");
    let p = plan(&git, &forge, &rows, "feat-c").unwrap();
    assert_eq!(p.steps.len(), 3);
    assert_eq!(p.stop, None);
}

#[test]
fn a_branch_that_needs_a_restack_stops_the_run() {
    let (_t, work, git, forge) = stacked();
    // feat-a moves under feat-b, which is exactly the state `needs restack` names.
    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "a2.txt", "more\n", "a: more");
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    assert!(p.steps.is_empty(), "the bottom branch itself moved past what the host has");
    let stop = p.stop.expect("a moved branch is a stop");
    assert_eq!(stop.branch, "feat-a");
    assert!(matches!(stop.why, Why::State(_)), "the state's own words are the reason: {:?}", stop.why);
}

/// On the host it starts a stack of its own, and that is what lands.
#[test]
fn a_pull_request_somebody_pointed_at_trunk_lands_without_the_one_it_sat_on() {
    let (_t, _w, git, forge) = stacked();
    let id = forge.pr("feat-b").id;
    forge.update_pr_destination(id, "main").unwrap();
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    let lands: Vec<_> = p.steps.iter().map(|s| (s.branch.as_str(), s.onto.as_str())).collect();
    assert_eq!((lands, &p.stop), (vec![("feat-b", "main"), ("feat-c", "feat-b")], &None));
}

/// Moved here, and its push has not told the host yet.
#[test]
fn a_pull_request_pointing_somewhere_else_stops_the_run() {
    let (_t, _w, git, forge) = stacked();
    let id = forge.pr("feat-b").id;
    forge.update_pr_destination(id, "main").unwrap();
    // The person keeps it on feat-a.
    track_known(&git, Some(&forge), "feat-b", "feat-a").unwrap();
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    assert_eq!(p.steps.len(), 1, "feat-a still lands");
    assert_eq!(
        p.stop.unwrap().why,
        Why::Retarget { onto: "main".into(), expected: "feat-a".into() },
        "merging it would put the work somewhere the stack did not say"
    );
}

#[test]
fn a_host_without_fast_forward_plans_nothing_at_all() {
    let (_t, _w, git, forge) = stacked();
    forge.set_strategies(&[MergeStrategy::Squash, MergeStrategy::MergeCommit]);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    assert!(p.is_empty());
    assert_eq!(p.stop.unwrap().why, Why::NoFastForward, "the fast path does not exist here");
}

#[test]
fn a_branch_the_host_already_merged_is_neither_a_step_nor_a_stop() {
    let (_t, _w, git, forge) = stacked();
    forge.set_state("feat-a", PrState::Merged);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-b").unwrap();

    assert!(p.steps.is_empty(), "feat-a is gone and feat-b still points at it");
    assert_eq!(
        p.stop.unwrap().why,
        Why::Retarget { onto: "feat-a".into(), expected: "main".into() },
        "the sync that retargets it has not run yet, and the plan says so rather than guessing"
    );
}

#[test]
fn the_run_points_every_step_at_trunk_and_merges_it_bottom_first_by_fast_forward() {
    let (_t, _w, git, forge) = stacked();
    assert_eq!(forge.pr("feat-b").destination_branch, "feat-a", "stacked, as pushed");
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    let log = run_as(&git, &forge, &p, false).unwrap();
    assert!(!log.is_partial(), "{log:?}");

    let ids: Vec<u64> = ["feat-a", "feat-b", "feat-c"].iter().map(|b| forge.pr(b).id).collect();
    let asked: Vec<(u64, MergeStrategy)> = forge.merges();
    assert_eq!(
        asked,
        ids.iter().map(|id| (*id, MergeStrategy::FastForward)).collect::<Vec<_>>(),
        "bottom first, and fast-forward every time — the strategy is the design"
    );
    // Merged into the branch below, a fast-forward moves that branch and not trunk — the host
    // is not trusted to retarget, so the run does it, for every one but the bottom.
    for b in ["feat-a", "feat-b", "feat-c"] {
        assert_eq!(forge.pr(b).destination_branch, "main", "{b}");
        assert_eq!(forge.pr(b).state, PrState::Merged, "{b} landed");
    }
    assert_eq!(forge.calls("update_pr_destination"), 2, "the bottom already pointed at trunk");
    assert!(log.iter().any(|l| l.contains("merged #") && l.contains("feat-a → main")), "{log:?}");
    assert!(log.iter().all(|l| l.contains("→ main")), "{log:?}");
}

/// A teammate pushes to the second once the first is in. The stop says who, and no commit by its full name.
#[test]
fn a_push_during_a_stack_merge_is_told_by_who_made_it() {
    let (t, work, git, forge) = stacked();
    let origin = t.path().join("origin.git");
    sh(&work, &["push", "-q", "origin", "main"]);
    forge.moves_refs(&origin);
    let mate = t.path().join("mate");
    sh(t.path(), &["clone", "-q", "origin.git", "mate"]);
    let push = move || {
        sh(&mate, &["checkout", "-q", "feat-b"]);
        commit(&mate, "theirs.txt", "theirs\n", "theirs");
        let mates = ["-c", "user.name=Mate", "-c", "user.email=mate@example.com"];
        sh(&mate, &[&mates[..], &["commit", "-q", "--amend", "--reset-author", "--no-edit"]].concat());
        sh(&mate, &["push", "-q", "origin", "feat-b"]);
    };
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    forge.before_next("merge", 2, push);
    let ran = run_as(&git, &forge, &p, false).unwrap();
    let stop = ran.stopped.clone().expect("the second moved");
    assert_eq!((stop.at.as_deref(), &*stop.reason), (Some("feat-b"), "Mate pushed to it"));
    assert_eq!(p.landed(&ran), 1);
    let long = |w: &str| matches!(w.len(), 40 | 64) && w.bytes().all(|b| b.is_ascii_hexdigit());
    assert!(!ran.lines().iter().flat_map(|l| l.split(|c: char| !c.is_alphanumeric())).any(long), "{ran:?}");
}

#[test]
fn the_sync_after_a_merge_follows_a_stack_of_pull_requests_nobody_tracked() {
    let (_t, _w, git, forge) = stacked();
    for b in ["feat-c", "feat-b", "feat-a"] {
        murdock_core::stack::untrack(&git, b).unwrap();
    }
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-a").unwrap();
    assert!(!run_as(&git, &forge, &p, false).unwrap().is_partial());
    assert_eq!(forge.pr("feat-a").state, PrState::Merged);

    murdock_core::stack::sync(&git, &forge).unwrap();
    assert_eq!(forge.pr("feat-b").destination_branch, "main", "what sat on the merged one moves to trunk");
    assert_eq!(Store::load(&git).unwrap().get("feat-b").map(|t| t.parent.as_str()), Some("main"));
}

#[test]
fn a_plan_that_lands_nothing_runs_nothing() {
    let (_t, _w, git, forge) = stacked();
    forge.set_draft("feat-a", true);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    assert!(p.is_empty());
    run_as(&git, &forge, &p, false).unwrap();
    assert_eq!(forge.merges(), [], "nothing to land, nothing asked of the host");
}

fn build(state: BuildState) -> Build {
    Build {
        links: Vec::new(),
        ran_on: None,
        name: "Pipeline".into(),
        state,
        url: None,
        description: None,
        updated_on: "2026-01-01T00:00:00+00:00".into(),
    }
}

#[test]
fn a_build_that_is_not_green_stops_the_run_and_what_waits_above_is_named() {
    let (_t, _w, git, forge) = stacked();
    forge.set_builds(forge.pr("feat-a").id, vec![build(BuildState::Passed), build(BuildState::Passed)]);
    forge.set_builds(forge.pr("feat-b").id, vec![build(BuildState::Passed), build(BuildState::Failed)]);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    let steps: Vec<&str> = p.steps.iter().map(|s| s.branch.as_str()).collect();
    assert_eq!(steps, ["feat-a"], "green builds land");
    assert_eq!(p.steps[0].builds.len(), 2, "the step carries the runs the card shows");
    let stop = p.stop.as_ref().expect("a failed build is a stop");
    assert_eq!(stop.branch, "feat-b");
    assert_eq!(stop.why, Why::Build("1 build failed".into()), "in the change page's own words");
    assert_eq!(stop.reason(), "1 build failed");
    let waiting: Vec<(&str, Option<u64>)> = p.waiting.iter().map(|w| (w.branch.as_str(), w.pr)).collect();
    assert_eq!(waiting, [("feat-c", Some(forge.pr("feat-c").id))], "the rest of the chain, not judged");
    assert_eq!(p.chain_len(), 3, "what lands, the stop, and what waits");
}

#[test]
fn a_rule_of_trunk_stops_the_run_before_anything_lands() {
    let (_t, _w, git, forge) = stacked();
    forge.require("approvals=1");
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    assert!(p.is_empty());
    assert_eq!(p.stop.unwrap().why, Why::Rules("Needs 1 approval, has 0".into()));

    // Somebody who may go over the rules can, and reads that it is what this does.
    forge.require("approvals=1;bypass");
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    assert_eq!(p.steps.len(), 3);
    assert!(p.note.unwrap().contains("over the branch's rules. Needs 1 approval, has 0"));
}

/// The plan has asked for the builds, and whether its bottom one is a base, while the host still thinks about the rules.
#[test]
fn a_plan_asks_what_it_needs_side_by_side_and_nothing_twice() {
    let (_t, _w, git, forge) = stacked();
    let mut store = Store::load(&git).unwrap();
    store.branches.values_mut().for_each(|t| t.adopted = true);
    store.save(&git, "adopted").unwrap();
    let forge = std::sync::Arc::new(forge);
    let asked = || ["merge_rules", "builds", "shared_branches", "list_prs"].map(|c| forge.calls(c));
    let rows = infos(&git, forge.as_ref());
    let host = murdock_core::forge::cache::Cached::new(forge.clone());
    let before = asked();
    let [rules, builds, shared] = ["merge_rules", "builds", "shared_branches"].map(|c| forge.hold_next(c));
    std::thread::scope(|s| {
        let planned =
            murdock_core::work::spawn_scoped(s, "plan", || plan(&git, &host, &rows, "feat-c").unwrap());
        [&rules, &builds, &shared].into_iter().for_each(|held| held.came());
        // What merged into a branch and what merged from it are asked at the same time too.
        let life = forge.hold_next("list_prs");
        drop(shared);
        life.came();
        let till = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while forge.calls("list_prs") < before[3] + 2 {
            assert!(std::time::Instant::now() < till, "they wait for one another");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drop((life, rules, builds));
        assert_eq!(planned.join().unwrap().steps.len(), 3);
    });
    let more: Vec<usize> = asked().iter().zip(before).map(|(now, was)| now - was).collect();
    assert_eq!(more, [1, 3, 1, 6], "rules, builds of three, what is protected once, two lists of each");
}

/// Which of several things in the way is shown, and that nobody asks about builds or bases where the rows say it.
#[test]
fn the_first_thing_in_the_way_is_the_one_shown() {
    let (_t, _w, git, forge) = stacked();
    let stop = |branch: &str| {
        let was = ["builds", "shared_branches"].map(|c| forge.calls(c));
        let p = plan(&git, &forge, &infos(&git, &forge), branch).unwrap();
        let more = [forge.calls("builds") - was[0], forge.calls("shared_branches") - was[1]];
        (p.stop.unwrap().why, more)
    };
    forge.require("approvals=1;ways=squash");
    forge.set_builds(forge.pr("feat-a").id, vec![build(BuildState::Failed)]);
    forge.shared_unknown();
    assert_eq!(stop("feat-c").0, Why::NoFastForward);
    forge.require("approvals=1");
    assert_eq!(stop("feat-c").0, Why::Build("1 build failed".into()));
    forge.set_builds(forge.pr("feat-a").id, vec![]);
    assert_eq!(stop("feat-a").0, Why::Rules("Needs 1 approval, has 0".into()));
    forge.set_draft("feat-a", true);
    assert_eq!(stop("feat-a"), (Why::NotOpen("still a draft"), [0, 0]));
    forge.set_draft("feat-a", false);
    forge.set_destination("feat-a", "test");
    let onto = Why::Retarget { onto: "test".into(), expected: "main".into() };
    assert_eq!(stop("feat-a"), (onto, [0, 0]));
}

#[test]
fn a_stack_lands_the_way_its_own_branch_takes() {
    let (_t, _w, git, forge) = stacked();
    let how = |said: &str| {
        forge.require(said);
        let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
        (p.strategy, p.stop.map(|s| s.why))
    };
    assert_eq!(how("ways=rebase"), (MergeStrategy::Rebase, None));
    assert_eq!(how("ways=squash").1, Some(Why::NoFastForward), "though the repository has it elsewhere");
}

#[test]
fn a_build_still_running_is_not_green_either_and_no_builds_at_all_is_fine() {
    let (_t, _w, git, forge) = stacked();
    forge.set_builds(forge.pr("feat-a").id, vec![build(BuildState::Running)]);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    assert!(p.is_empty());
    assert_eq!(p.stop.as_ref().unwrap().why, Why::Build("1 build running".into()));
    assert_eq!(p.waiting.len(), 2);

    forge.set_builds(forge.pr("feat-a").id, vec![]);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    assert_eq!(p.steps.len(), 3);
    assert!(p.waiting.is_empty());
}

#[test]
fn a_host_without_fast_forward_still_names_the_whole_chain() {
    let (_t, _w, git, forge) = stacked();
    forge.set_strategies(&[MergeStrategy::Squash]);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    assert_eq!(p.stop.as_ref().unwrap().branch, "feat-a");
    let waiting: Vec<&str> = p.waiting.iter().map(|w| w.branch.as_str()).collect();
    assert_eq!(waiting, ["feat-b", "feat-c"]);
    assert_eq!(p.chain_len(), 3);
}

#[test]
fn the_chain_read_off_the_rows_is_the_plan_s_chain() {
    let (_t, _w, git, forge) = stacked();
    let rows = infos(&git, &forge);
    assert_eq!(chain(&rows, "feat-c"), ["feat-a", "feat-b", "feat-c"]);
    assert_eq!(chain(&rows, "feat-a"), ["feat-a"], "the bottom alone is one pull request, not a stack");

    forge.set_state("feat-a", PrState::Merged);
    let rows = infos(&git, &forge);
    assert_eq!(chain(&rows, "feat-c"), ["feat-b", "feat-c"]);
}

/// main gets a commit the stack does not have — someone else landed something.
fn trunk_moves(work: &std::path::Path) {
    sh(work, &["checkout", "-q", "main"]);
    sh(work, &["commit", "-q", "--allow-empty", "-m", "someone else's change"]);
    sh(work, &["checkout", "-q", "feat-c"]);
}

#[test]
fn trunk_moving_under_the_stack_stops_fast_forward_and_names_the_setting() {
    let (_t, work, git, forge) = stacked();
    trunk_moves(&work);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    let stop = p.stop.expect("fast-forward cannot land on a trunk that moved");
    assert_eq!(stop.why, Why::Behind { onto: "main".into() });
    assert!(stop.reason().contains("Rebase, fast-forward"), "{}", stop.reason());
}

#[test]
fn trunk_moving_under_the_stack_lands_by_rebase_where_the_host_has_it() {
    let (_t, work, git, forge) = stacked();
    forge.set_strategies(&[MergeStrategy::FastForward, MergeStrategy::Rebase]);
    trunk_moves(&work);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    assert_eq!(p.stop, None, "the host rebases each one onto the trunk that moved");
    assert_eq!(p.steps.len(), 3);
    assert_eq!(p.strategy, MergeStrategy::Rebase);
    assert!(p.note.as_deref().is_some_and(|n| n.contains("moved")), "{:?}", p.note);
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(!report.is_partial(), "{report:?}");
    assert!(forge.merges().iter().all(|(_, s)| *s == MergeStrategy::Rebase), "{:?}", forge.merges());
}

#[test]
fn everything_above_a_stop_is_judged_on_its_own() {
    let (_t, _w, git, forge) = stacked();
    forge.set_draft("feat-a", true);
    forge.set_draft("feat-c", true);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();

    assert_eq!(p.stop.as_ref().map(|s| s.branch.as_str()), Some("feat-a"));
    let why: Vec<(&str, Option<&Why>)> =
        p.waiting.iter().map(|w| (w.branch.as_str(), w.why.as_ref())).collect();
    assert_eq!(why, [("feat-b", None), ("feat-c", Some(&Why::NotOpen("still a draft")))]);
}

/// A team's `test`, promoted to `main` by an open `test → main`, with a pull request of mine
/// onto it. Once `test` is a base (`stack::bases`), merging mine merges it into `test` alone:
/// the release under it is not part of the chain, and mine is never pointed at `main`.
#[test]
fn a_pull_request_onto_a_base_merges_into_the_base_and_leaves_the_release_alone() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "test"]);
    commit(&work, "t.txt", "release\n", "test: release work");
    sh(&work, &["push", "-q", "origin", "test"]);
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "f.txt", "feature\n", "feat: the thing");
    sh(&work, &["push", "-q", "origin", "feat"]);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for (source, destination) in [("test", "main"), ("feat", "test")] {
        forge.create_pr(&opens(source, destination)).unwrap();
    }
    let mut rows = infos(&git, &forge);
    assert_eq!(chain(&rows, "feat"), ["test", "feat"], "unmarked, it reads as a stack");
    for r in rows.iter_mut().filter(|r| r.branch == "test") {
        r.base = true;
    }
    assert_eq!(chain(&rows, "feat"), ["feat"]);
    let p = plan(&git, &forge, &rows, "feat").unwrap();
    let steps: Vec<(&str, &str)> = p.steps.iter().map(|s| (s.branch.as_str(), s.onto.as_str())).collect();
    assert_eq!(steps, [("feat", "test")]);
    assert_eq!(p.stop, None, "{:?}", p.stop);
    assert_eq!(p.trunk, "test", "it lands where its pull request points");

    run_as(&git, &forge, &p, false).unwrap();
    assert_eq!(forge.calls("update_pr_destination"), 0, "never pointed at main");
    let prs = forge.list_prs(&murdock_core::forge::filter::Filter::default(), 10).unwrap();
    let state = |b: &str| prs.iter().find(|p| p.source_branch == b).unwrap().state;
    assert_eq!(state("feat"), PrState::Merged);
    assert_eq!(state("test"), PrState::Open, "the release is not merged");
}

/// A team's `test` is not a branch of anyone's stack, so a pull request onto it is not folded.
#[test]
fn folding_into_a_base_is_refused_by_the_fold_itself() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "test"]);
    commit(&work, "t.txt", "release\n", "test: release work");
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "f.txt", "feature\n", "feat: the thing");
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for (source, destination) in [("test", "main"), ("feat", "test")] {
        forge.create_pr(&opens(source, destination)).unwrap();
    }
    let err = murdock_core::stack::fold::plan(&git, &forge, "feat").unwrap_err();
    assert!(format!("{err:#}").contains("nothing under it to fold into"), "{err:#}");
}

/// A report can hold more lines than merges: a run whose trunk moves partway, or that restacks a squash, says so in
/// a line of its own.
#[test]
fn what_landed_is_counted_from_the_stop_not_from_the_report_s_lines() {
    use murdock_core::flow::{Next, Report, Stopped};
    let (_t, _w, git, forge) = stacked();
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    let mut done = run_as(&git, &forge, &p, false).unwrap().done;
    done.insert(1, "main moved under the stack; the rest land by the host's rebase".into());
    assert!(done.len() > p.steps.len());
    assert_eq!(p.landed(&Report::ok(done.clone())), 3);

    let stopped = Report::stopped(done, Stopped::at("feat-b", "refused", Next::Again));
    assert_eq!(p.landed(&stopped), 1, "only what sits under the stop landed");
}

/// A restack waits for the builds of what is above it as well, which can be half an hour each: the one
/// waited for says so, and the next in turn is still the next.
#[test]
fn a_wait_for_builds_shows_on_the_one_waited_for() {
    use murdock_core::progress::{self, Progress};
    use murdock_core::stack::{merge::Stage, plan::title};
    let (_t, _w, git, forge) = stacked();
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    let progress = Progress::planned(p.titles());
    let _on = progress.attach();
    progress::run(title::merge_pr(p.steps[0].pr, "main"), || Ok(())).unwrap();
    let _waits = progress::step(title::wait_builds(p.steps[2].pr));
    let stages = p.stages(&progress.snapshot().1, None);
    assert!(matches!(stages[..], [Stage::Merged, Stage::Next, Stage::Building(_)]), "{stages:?}");
}

#[test]
fn github_must_link_the_whole_group_before_any_merge() {
    let (_t, _w, git, forge) = stacked_on(ProviderKind::GitHub, true);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    assert!(p.one_request);
    assert_eq!(p.steps.len(), 3);
    forge.fail_next("link_stack", 1, "stacks disabled");
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(report.done.is_empty());
    assert_eq!(p.landed(&report), 0);
    let reason = report.stopped.unwrap().reason;
    assert!(reason.contains("Nothing merged") && reason.contains("stacks disabled"), "{reason}");
    assert!(forge.merges().is_empty());
    for step in p.steps {
        assert_eq!(forge.pr(&step.branch).state, PrState::Open);
    }
}

#[test]
fn a_new_destination_after_the_preview_stops_before_merging() {
    let (_t, _w, git, forge) = stacked();
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
    forge.update_pr_destination(p.steps[0].pr, "test").unwrap();
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert!(report.plan_again().unwrap().contains("goes to test now, not to main"), "{report:?}");
    assert!(forge.merges().is_empty());
}

#[test]
fn a_new_local_base_does_not_silently_split_an_existing_github_group() {
    let (_t, _w, git, forge) = stacked_on(ProviderKind::GitHub, true);
    let mut rows = infos(&git, &forge);
    rows.iter_mut().find(|r| r.branch == "feat-a").unwrap().base = true;
    let p = plan(&git, &forge, &rows, "feat-c").unwrap();
    assert!(p.steps.is_empty());
    let why = p.stop.unwrap().describe();
    assert!(why.contains("#1") && why.contains("feat-a") && why.contains("unstack"), "{why}");
}

/// A teammate opens pull requests onto the top of my stack. My next push links none of them.
#[test]
fn a_push_links_no_pull_request_of_a_branch_that_is_not_tracked_here() {
    let (_t, _w, git, forge) = stacked_on(ProviderKind::GitHub, false);
    let mine = forge.pr("feat-b").stack.expect("my two are linked");
    forge.open_as("t1", "their-x", "feat-b");
    forge.open_as("t2", "their-y", "feat-b");
    submit_all(&git, &forge, &asks_as_planned(&git, &forge)).unwrap();
    assert_eq!(forge.pr("their-x").stack, None);
    assert_eq!(forge.pr("their-y").stack, None);
    assert_eq!(forge.pr("feat-b").stack, Some(mine), "my stack is as it was");
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-b").unwrap();
    assert_eq!(p.steps.iter().map(|s| s.pr).collect::<Vec<_>>(), [1, 2]);
}

/// One request lands a linked stack on whatever trunk is by then, whatever the method.
#[test]
fn a_linked_stack_waits_for_a_restack_when_trunk_moved_and_one_alone_goes_on() {
    for way in [MergeStrategy::Rebase, MergeStrategy::Squash, MergeStrategy::MergeCommit] {
        let (_t, work, git) = repo();
        greek(&work, &git, true);
        let forge = FakeForge::new(ProviderKind::GitHub);
        forge.links_stacks();
        forge.set_strategies(&[way]);
        submit_all(&git, &forge, &asks_as_planned(&git, &forge)).unwrap();
        let made_before = plan(&git, &forge, &infos(&git, &forge), "feat-b").unwrap();
        assert_eq!(made_before.steps.len(), 2);
        trunk_moves(&work);
        sh(&work, &["push", "-q", "origin", "main"]);

        let report = run_as(&git, &forge, &made_before, false).unwrap();
        let why = report.stopped.expect("trunk moved after the plan").reason;
        assert!(why.starts_with("main has commits the stack does not; restack onto it"), "{way:?}: {why}");
        assert!(forge.merges().is_empty() && forge.calls("merge_stack") == 0, "{way:?}");

        let two = plan(&git, &forge, &infos(&git, &forge), "feat-b").unwrap();
        assert_eq!(two.stop.as_ref().map(|s| &s.why), Some(&Why::Stale { onto: "main".into() }), "{way:?}");
        assert!(two.steps.is_empty());

        let one = plan(&git, &forge, &infos(&git, &forge), "feat-a").unwrap();
        assert_eq!((one.stop.as_ref(), one.steps.len()), (None, 1), "{way:?}");
        assert!(run_as(&git, &forge, &one, false).unwrap().stopped.is_none());
        assert_eq!(forge.pr("feat-a").state, PrState::Merged);
        assert_eq!(forge.pr("feat-b").state, PrState::Open);
    }
}

/// The same plan run twice, as a second press or a second window would.
#[test]
fn a_second_run_says_what_is_already_merged_and_asks_for_no_merge() {
    // The host moves origin's base as it merges, or (the fake alone) leaves it where the plan read it.
    for (kind, moves) in [
        (ProviderKind::GitHub, true),
        (ProviderKind::Bitbucket, true),
        (ProviderKind::GitHub, false),
        (ProviderKind::Bitbucket, false),
    ] {
        let (t, work, git) = repo();
        greek(&work, &git, true);
        sh(&work, &["push", "-q", "origin", "main"]);
        let forge = FakeForge::new(kind);
        if moves {
            forge.moves_refs(&t.path().join("origin.git"));
        }
        if kind == ProviderKind::GitHub {
            forge.links_stacks();
            forge.set_strategies(&[MergeStrategy::Rebase]);
        }
        submit_all(&git, &forge, &asks_as_planned(&git, &forge)).unwrap();
        let p = plan(&git, &forge, &infos(&git, &forge), "feat-b").unwrap();
        let first = run_as(&git, &forge, &p, false).unwrap();
        assert_eq!(p.landed(&first), 2, "{kind:?}, the base moved: {moves}: {:?}", first.lines());
        let second = run_as(&git, &forge, &p, false).unwrap();
        let why = second.stopped.as_ref().expect("nothing is left to merge").reason.clone();
        assert_eq!(why, "#1 and #2 are already merged into main.", "{kind:?}, the base moved: {moves}");
        assert_eq!(p.landed(&second), 0);
        assert_eq!(forge.merges().iter().map(|(id, _)| *id).collect::<Vec<_>>(), [1, 2], "{kind:?}");
        assert_eq!(forge.pr("feat-c").state, PrState::Open);
    }
}

/// The host took the merge and has not made it: the run stops, says where to look and writes no more.
#[test]
fn a_merge_the_host_took_and_has_not_made_stops_the_run_as_not_known() {
    use murdock_core::flow::Next;
    for (kind, call) in [(ProviderKind::Bitbucket, "merge"), (ProviderKind::GitHub, "merge_stack")] {
        let (_t, _w, git, forge) = stacked_on(kind, true);
        let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
        forge.refuse_next(call, 1, "later never");
        let report = run_as(&git, &forge, &p, false).unwrap();
        let stop = report.stopped.clone().expect("the host has not merged it");
        assert_eq!(p.landed(&report), 0, "{kind:?}");
        assert!(matches!(&stop.next, Next::CheckHost(asked) if asked.base == "main"), "{kind:?}: {stop:?}");
        let host = forge.kind().label();
        let says = format!("Asked just now, and {host} does not show it merged yet. #1");
        assert!(stop.why().starts_with(&says) && stop.why().ends_with(" may still merge."), "{}", stop.why());
        assert_eq!(forge.calls(call), 1, "{kind:?}: asked once");
        assert_eq!(forge.calls("update_pr_destination"), 0, "{kind:?}: nothing is pointed elsewhere");
        assert!(["feat-a", "feat-b", "feat-c"].iter().all(|b| forge.pr(b).state == PrState::Open));
    }
}

/// After "not known yet" nothing is written, by the run or by what follows it. What was asked is
/// kept, and a later look says how it went: landed, still not known, or refused.
#[test]
fn a_merge_not_known_yet_is_looked_at_again_and_nothing_is_written_until_then() {
    use murdock_core::forge::rules::{self, Merge};
    use murdock_core::stack::merge::sync_after;
    for (words, ends) in [("later late", "landed"), ("later never", "not known"), ("later never", "declined")]
    {
        let (t, work, git, forge) = stacked();
        let origin = t.path().join("origin.git");
        forge.moves_refs(&origin);
        let p = plan(&git, &forge, &infos(&git, &forge), "feat-c").unwrap();
        let before = (heads(&origin), heads(&work));
        forge.refuse_next("merge", 1, words);
        let report = run_as(&git, &forge, &p, false).unwrap();
        let asked = report.asked().expect("not known yet").clone();
        assert_eq!((asked.base.as_str(), asked.prs.len()), ("main", 1), "{asked:?}");
        assert_eq!(asked.prs[0], (forge.pr("feat-a").id, Some(p.steps[0].tip.clone())));

        let writes = forge.writes().len();
        let after = sync_after(&git, &forge, &report, &Default::default()).unwrap();
        assert_eq!(after.lines(), ["Nothing else was changed, here or on the host."]);
        assert_eq!(forge.writes().len(), writes, "{ends}");
        assert_eq!((heads(&origin), heads(&work)), before, "{ends}");

        if ends == "declined" {
            forge.decline(asked.prs[0].0, None).unwrap();
        }
        let mut looked = rules::look_again(&forge, &asked);
        for _ in 0..6 {
            if !matches!(looked, Merge::Unknown { .. }) {
                break;
            }
            looked = rules::look_again(&forge, &asked);
        }
        match (ends, looked) {
            ("landed", Merge::Landed(all)) => assert_eq!(all[0].state, PrState::Merged),
            ("not known", Merge::Unknown { asked, .. }) => assert_eq!(
                asked.says(""),
                "Asked just now, and Bitbucket does not show it merged yet. #1 may still merge."
            ),
            ("declined", Merge::Refused { why, .. }) => assert_eq!(why.to_string(), "#1 is no longer open."),
            (_, other) => panic!("{ends}: {other:?}"),
        }
        assert_eq!(forge.calls("merge"), 1, "{ends}: a look sends nothing");
    }
}

/// The yes to a merge moves the teammate's pull request its card named, and one that turns up later is left.
#[test]
fn what_follows_a_merge_moves_the_teammates_pull_request_it_named_and_no_other() {
    use murdock_core::stack::{effect, merge::sync_after};
    for late in [false, true] {
        let (t, _work, git, forge) = stacked_on(ProviderKind::Bitbucket, true);
        forge.moves_refs(&t.path().join("origin.git"));
        let theirs = || forge.set_author("feat-b", "alice");
        if !late {
            theirs();
        }
        let all = infos(&git, &forge);
        let p = plan(&git, &forge, &all, "feat-a").unwrap();
        let after = effect::after_plan(&git, &forge, &all, &p).unwrap();
        let says = after.notes.iter().any(|n| n == "alice's #2 goes to main instead of feat-a");
        assert_eq!((after.agreed.deeds.len(), says), (usize::from(!late), !late), "{after:?}");
        let moves = after.effects.iter().any(|e| matches!(e, effect::Effect::Retarget { pr: 2, .. }));
        assert_eq!(moves, late, "said once: {after:?}");
        let ran = run_as(&git, &forge, &p, false).unwrap();
        theirs();
        let synced = sync_after(&git, &forge, &ran, &after.agreed).unwrap();
        let goes = if late { "feat-a" } else { "main" };
        assert_eq!(forge.pr("feat-b").destination_branch, goes, "{synced:?}");
        assert_eq!(synced.asks.len(), usize::from(late), "{synced:?}");
    }
}

/// One pull request merged apart from a run, pressed again while the host still has it: the same
/// words, nothing sent or moved, and a run that names it waits as well. Two merges asked for are both
/// remembered. One declined, or at another commit by then, is asked for anew.
#[test]
fn a_second_press_on_one_pull_request_the_host_still_has_writes_nothing() {
    use murdock_core::forge::MergeRequest;
    use murdock_core::forge::rules::Merge;
    use murdock_core::stack::merge::one;
    use murdock_core::stack::track;
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    for b in ["one", "two"] {
        sh(&work, &["checkout", "-q", "-b", b, "main"]);
        commit(&work, &format!("{b}.txt"), "x\n", b);
        track(&git, b, "main").unwrap();
    }
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.moves_refs(&origin);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let press = |b: &str| {
        let head = Some(git.rev_parse(b).unwrap());
        let request = MergeRequest { head, ..Default::default() };
        one(Some(&git), &forge, (forge.pr(b).id, "main"), &request, None, false)
    };
    let words = |merge: Merge| match merge {
        Merge::Unknown { why, asked, .. } => (why, asked),
        other => panic!("{other:?}"),
    };
    for b in ["one", "two"] {
        forge.refuse_next("merge", 1, "lost never");
        let first = words(press(b));
        let before = (heads(&origin), heads(&work), forge.writes(), forge.calls("merge"));
        assert_eq!(words(press(b)), first);
        let p = plan(&git, &forge, &infos(&git, &forge), b).unwrap();
        let ran = run_as(&git, &forge, &p, false).unwrap();
        assert!(ran.asked() == Some(&first.1) && ran.stopped.is_some_and(|s| s.reason.is_empty()));
        assert_eq!((heads(&origin), heads(&work), forge.writes(), forge.calls("merge")), before);
    }
    words(press("one"));
    assert_eq!(forge.calls("merge"), 2, "the second asked merge did not push the first out");

    forge.decline(forge.pr("one").id, None).unwrap();
    assert!(matches!(press("one"), Merge::Refused { .. }));
    sh(&work, &["checkout", "-q", "two"]);
    commit(&work, "two.txt", "y\n", "two, again");
    sh(&work, &["push", "-q", "origin", "two"]);
    // This host never lets go of the first request, so it answers "still merging" to the new one.
    words(press("two"));
    assert_eq!(forge.calls("merge"), 3, "another commit than the one asked for is asked for");
}

/// One pull request is held to where its branch was when the merge was shown, as a stack is to its plan: a commit
/// made or reworded here since stops it before the host is told. One brought to what merges does not.
#[test]
fn one_pull_request_is_merged_only_as_it_was_shown() {
    use murdock_core::forge::MergeRequest;
    use murdock_core::forge::rules::Merge;
    use murdock_core::stack::merge::{Shown, one};
    let (t, work, git, forge) = stacked();
    forge.moves_refs(&t.path().join("origin.git"));
    let head = git.rev_parse("feat-a").unwrap();
    let ask = |shown: &Shown, again| {
        let request = MergeRequest { head: Some(head.clone()), ..Default::default() };
        one(Some(&git), &forge, (forge.pr("feat-a").id, "main"), &request, Some(shown), again)
    };
    let press = |shown: &Shown| ask(shown, false);
    let now = || Shown::now(&git, &forge.pr("feat-a")).unwrap();
    let writes = forge.writes();
    let shown = now();
    sh(&work, &["checkout", "-q", "feat-a"]);
    for change in [
        &["commit", "-q", "--allow-empty", "-m", "late"][..],
        &["commit", "-q", "--amend", "--allow-empty", "-m", "x"],
    ] {
        sh(&work, change);
        match press(&shown) {
            Merge::Refused { why, .. } => {
                let why = why.to_string();
                assert!(why.contains("feat-a has other commits since the plan was made"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(forge.writes(), writes, "nothing is told to the host");
    }
    let ahead = now();
    sh(&work, &["reset", "-q", "--hard", &head]);
    // One the host may still make is waited for, also where asking again is refused.
    forge.refuse_next("merge", 1, "timeout");
    assert!(matches!(press(&ahead), Merge::Unknown { .. }));
    let shown = now();
    sh(&work, &["commit", "-q", "--allow-empty", "-m", "later"]);
    let calls = forge.calls("merge");
    match ask(&shown, true) {
        Merge::Unknown { why, .. } => assert!(why.contains("feat-a has other commits"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(forge.calls("merge"), calls);
    sh(&work, &["reset", "-q", "--hard", &head]);
    assert!(matches!(ask(&ahead, true), Merge::Landed(_)), "it is here as it merges");
}

/// A stranger's branch is none of here, whatever is here under its name.
#[test]
fn a_strangers_pull_request_is_not_held_to_a_branch_here() {
    use murdock_core::forge::MergeRequest;
    use murdock_core::forge::rules::Merge;
    use murdock_core::stack::merge::{Shown, one};
    let (_t, _work, git, forge) = stacked();
    let id = forge.open_from_fork("eve", "main", "main");
    forge.set_source_commit("main", "123456789abc");
    let pr = forge.get_pr(id).unwrap();
    let request = MergeRequest { head: pr.source_commit.clone(), ..Default::default() };
    let shown = Shown::of(&pr, None);
    let merge = one(Some(&git), &forge, (id, "main"), &request, shown.as_ref(), false);
    assert!(matches!(merge, Merge::Landed(_)), "{merge:?}");
}

/// "Ask again" on one pull request: refused, the first request is still waited for, in the host's
/// words. Taken, it merges at the commit that was asked for, whatever the press names. With nothing
/// asked for it sends nothing.
#[test]
fn asking_again_for_one_pull_request_names_the_commit_that_was_asked_for() {
    use murdock_core::forge::MergeRequest;
    use murdock_core::forge::rules::Merge;
    use murdock_core::stack::merge::one;
    let (t, _work, git, forge) = stacked_on(ProviderKind::Bitbucket, false);
    forge.moves_refs(&t.path().join("origin.git"));
    let (id, head) = (forge.pr("feat-a").id, git.rev_parse("feat-a").unwrap());
    let press = |head: Option<String>, again| {
        let request = MergeRequest { head, ..Default::default() };
        one(Some(&git), &forge, (id, "main"), &request, None, again)
    };
    assert!(matches!(press(Some(head.clone()), true), Merge::Refused { .. }));
    assert_eq!(forge.calls("merge"), 0, "nothing was asked for, so nothing is asked again");

    forge.refuse_next("merge", 1, "timeout");
    assert!(matches!(press(Some(head.clone()), false), Merge::Unknown { .. }));
    forge.refuse_next("merge", 1, "409 not now");
    let refused = press(None, true);
    assert!(
        matches!(&refused, Merge::Unknown { why, .. } if why.contains("409") && why.contains("not now")),
        "{refused:?}"
    );
    assert!(matches!(press(Some(head.clone()), false), Merge::Unknown { .. }));
    assert_eq!(forge.calls("merge"), 2, "a plain press still waits");
    assert!(matches!(press(None, true), Merge::Landed(_)));
    assert!(forge.pr("feat-a").is_at(Some(&head)));
    assert!(matches!(press(None, true), Merge::Refused { .. }), "and then nothing is left to ask again");
}

#[test]
fn a_lost_group_reply_is_checked_against_the_host() {
    let (_t, _w, git, forge) = stacked_on(ProviderKind::GitHub, true);
    let p = plan(&git, &forge, &infos(&git, &forge), "feat-b").unwrap();
    forge.refuse_next("merge_stack", 1, "lost");
    let report = run_as(&git, &forge, &p, false).unwrap();
    assert_eq!(p.landed(&report), 2, "{report:?}");
    assert!(report.stopped.is_none());
    assert_eq!(forge.pr("feat-c").state, PrState::Open);
    assert_eq!(forge.pr("feat-c").destination_branch, "main");
}

#[test]
fn a_tracked_test_branch_can_have_its_own_pull_request_before_or_after_linking() {
    use murdock_core::stack::track;
    for promotion_first in [true, false] {
        let (_t, work, git) = repo();
        let forge = FakeForge::new(ProviderKind::GitHub);
        forge.links_stacks();
        forge.set_shared(&["test"]);
        forge.set_strategies(&[MergeStrategy::Rebase]);
        for (branch, parent) in [("test", "main"), ("first", "test"), ("second", "first")] {
            sh(&work, &["checkout", "-q", "-b", branch]);
            commit(&work, branch, "change", branch);
            track(&git, branch, parent).unwrap();
            if branch == "test" && !promotion_first {
                sh(&work, &["push", "-q", "-u", "origin", "test"]);
            } else {
                submit_current_branch(&git, &forge, Some(parent), false, &asks_nobody(&git)).unwrap();
            }
            if promotion_first && branch == "first" {
                break;
            }
        }
        if !promotion_first {
            let ids = ["first", "second"].map(|b| forge.pr(b).id);
            assert!(forge.link_stack(&ids, "test").unwrap());
            sh(&work, &["checkout", "-q", "test"]);
            submit_current_branch(&git, &forge, Some("main"), false, &asks_nobody(&git)).unwrap();
        }
        assert!(forge.pr("test").stack.is_none());
        let mut rows = infos(&git, &forge);
        rows.iter_mut().find(|r| r.branch == "test").unwrap().base = true;
        let target = if promotion_first { "first" } else { "second" };
        let p = plan(&git, &forge, &rows, target).unwrap();
        assert_eq!(p.trunk, "test");
        assert_eq!(p.steps.len(), if promotion_first { 1 } else { 2 });
        let result = run_as(&git, &forge, &p, false).unwrap();
        assert!(result.stopped.is_none(), "{result:?}");
        assert_eq!(forge.pr("test").state, PrState::Open);
        assert_eq!(forge.pr(target).lands_on(), "test");
    }
}

/// No read can stop a teammate who points a pull request elsewhere as the merge is sent. What the
/// host then merged is not said to have landed on the plan's base, also where its answer was lost.
#[test]
fn a_merge_that_landed_elsewhere_is_not_reported_as_landed() {
    for (kind, lost) in
        [(ProviderKind::Bitbucket, false), (ProviderKind::GitHub, false), (ProviderKind::GitHub, true)]
    {
        let (_t, work, git) = repo();
        greek(&work, &git, false);
        let forge = std::sync::Arc::new(FakeForge::new(kind));
        let call = if kind == ProviderKind::GitHub { "merge_stack" } else { "merge" };
        if kind == ProviderKind::GitHub {
            forge.links_stacks();
            forge.set_strategies(&[MergeStrategy::Rebase]);
        }
        submit_all(&git, forge.as_ref(), &asks_as_planned(&git, forge.as_ref())).unwrap();
        let p = plan(&git, forge.as_ref(), &infos(&git, &forge), "feat-a").unwrap();
        assert_eq!(p.steps.len(), 1);
        let (host, id) = (forge.clone(), p.steps[0].pr);
        forge.before_next(call, 1, move || drop(host.update_pr_destination(id, "release").unwrap()));
        if lost {
            forge.refuse_next(call, 1, "lost");
        }
        let report = run_as(&git, forge.as_ref(), &p, false).unwrap();
        let landed = forge.pr("feat-a");
        assert_eq!((landed.state, landed.destination_branch.as_str()), (PrState::Merged, "release"));
        assert_eq!(p.landed(&report), 0, "{kind:?} {report:?}");
        let why = report.stopped.expect("it did not land on main").reason;
        assert!(why.contains("#1 merged into release, not main."), "{why}");
    }
}

/// What its yes was for and did not come to yet is as it was. The stop says how far it got.
#[test]
fn a_merge_that_stops_says_nothing_of_a_yes_for_later() {
    use murdock_core::stack::{effect, merge::sync_after};
    let (t, _work, git, forge) = stacked_on(ProviderKind::Bitbucket, true);
    forge.moves_refs(&t.path().join("origin.git"));
    forge.set_author("feat-c", "alice");
    let all = infos(&git, &forge);
    let p = plan(&git, &forge, &all, "feat-b").unwrap();
    let after = effect::after_plan(&git, &forge, &all, &p).unwrap();
    assert_eq!(after.agreed.deeds.len(), 1, "{after:?}");
    forge.fail_next("merge", 2, "no");
    let ran = run_as(&git, &forge, &p, false).unwrap();
    assert!(ran.stopped.is_some() && forge.pr("feat-a").state == PrState::Merged, "{ran:?}");
    let synced = sync_after(&git, &forge, &ran, &after.agreed).unwrap();
    assert_eq!(synced.stopped, None);
    assert_eq!(forge.pr("feat-c").destination_branch, "feat-b");
}

/// #1 is mine from `a`, with `b` on it, and bob has an open one from his own `a`. What follows the merge of mine is
/// said as it is without bob's, also where neither is written down here. A merge of bob's is followed by nothing.
#[test]
fn what_follows_a_merge_is_said_beside_a_strangers_of_that_name() {
    for tracked in [true, false] {
        let mut said = vec![];
        for strangers in [false, true] {
            let (t, work, git) = repo();
            let forge = FakeForge::new(ProviderKind::Bitbucket);
            forge.moves_refs(&t.path().join("origin.git"));
            for (b, on) in [("a", "main"), ("b", "a")] {
                sh(&work, &["checkout", "-q", "-b", b, on]);
                adds(&work, b);
                track(&git, b, on).unwrap();
            }
            submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
            for b in ["b", "a"] {
                forge.set_source_commit(b, &sh(&work, &["rev-parse", b]));
                if !tracked {
                    murdock_core::stack::untrack(&git, b).unwrap();
                }
            }
            sh(&work, &["checkout", "-q", "main"]);
            let his = strangers.then(|| forge.open_from_fork("bob", "a", "main"));
            let infos = branch_states(&git, &forge, &Store::load(&git).unwrap(), &[]).unwrap();
            let mut made = plan(&git, &forge, &infos, "a").unwrap();
            assert_eq!(made.steps.iter().map(|s| s.pr).collect::<Vec<_>>(), [1], "tracked {tracked}");
            let of = |made: &_| {
                murdock_core::stack::effect::after_plan(&git, &forge, &infos, made).unwrap().effects
            };
            let all: Vec<String> = of(&made).iter().map(|e| e.will()).collect();
            said.push(all);
            if let Some(his) = his {
                made.steps[0].pr = his;
                assert_eq!(of(&made), [], "tracked {tracked}: his was merged");
            }
        }
        let want = ["Retarget #2 to main", "Delete a"].map(String::from);
        assert_eq!(said, [want.to_vec(), want.to_vec()], "tracked {tracked}");
    }
}

/// Asked last, as reading the host takes a while in which a person goes on working.
#[test]
fn a_commit_made_while_the_host_is_read_stops_the_merge() {
    use murdock_core::forge::MergeRequest;
    use murdock_core::stack::merge::{Shown, one};
    let (t, work, git, forge) = stacked();
    forge.moves_refs(&t.path().join("origin.git"));
    sh(&work, &["checkout", "-q", "feat-a"]);
    let id = forge.pr("feat-a").id;
    let shown = Shown::now(&git, &forge.get_pr(id).unwrap());
    let head = Some(git.rev_parse("feat-a").unwrap());
    forge.before_next("list_open_prs", 1, move || {
        commit(&work, "late", "late\n", "late");
    });
    let request = MergeRequest { head: head.clone(), ..Default::default() };
    let outcome = one(Some(&git), &forge, (id, "main"), &request, shown.as_ref(), false);
    assert_ne!(git.rev_parse("feat-a").ok(), head);
    assert!(forge.merges().is_empty(), "{outcome:?}");
}

/// The same for one the host is to merge once its builds pass.
#[test]
fn a_commit_made_while_the_host_is_read_stops_an_auto_merge() {
    use murdock_core::forge::MergeRequest;
    use murdock_core::stack::merge::{Shown, schedule};
    let (_t, work, git, forge) = pushed(ProviderKind::GitLab);
    let (id, head) = (forge.pr("feat-a").id, git.rev_parse("feat-a").unwrap());
    forge.set_source_commit("feat-a", &head);
    forge.require("builds");
    forge.set_builds(id, vec![build(BuildState::Running)]);
    sh(&work, &["checkout", "-q", "feat-a"]);
    let request = MergeRequest { head: Some(head), ..Default::default() };
    let ask = |shown: &Option<Shown>| schedule(Some(&git), &forge, (id, "main"), &request, shown.as_ref());
    let shown = Shown::now(&git, &forge.get_pr(id).unwrap());
    let at = work.clone();
    forge.before_next("merge_rules", 1, move || commit(&at, "late", "late\n", "late"));
    let why = ask(&shown).unwrap_err().to_string();
    assert!(why.contains("the host was asked nothing, as feat-a has other commits"), "{why}");
    assert!(forge.asked_to_wait().is_empty());
    ask(&Shown::now(&git, &forge.get_pr(id).unwrap())).unwrap();
    assert_eq!(forge.asked_to_wait().len(), 1);
}

/// Whatever it is at by now would merge, and nobody read that.
#[test]
fn nothing_merges_where_the_host_does_not_say_at_which_commit() {
    use murdock_core::forge::MergeRequest;
    use murdock_core::stack::merge::one;
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let id = forge.open_from_fork("Ann", "topic", "main");
    forge.says_no_head();
    let head = forge.get_pr(id).unwrap().source_commit;
    assert_eq!(head, None);
    forge.set_source_commit("topic", "123456789abc");
    let request = MergeRequest { head, ..Default::default() };
    let outcome = one(None, &forge, (id, "main"), &request, None, false);
    assert!(forge.merges().is_empty(), "{outcome:?}");
}
