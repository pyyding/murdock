//! What the stack merge setup reads off a repository's last merges (`stack::setup`).

mod support;

use murdock_core::config::Commits;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Capabilities, Forge, MergeStrategy, PrState, ProviderKind, PullRequest};
use murdock_core::stack::setup::{Known, classify, default_commits, needs};
use support::*;

fn merged(id: u64, merge: &str, head: Option<&str>, approvals: u64) -> PullRequest {
    let any = FakeForge::seeded(ProviderKind::GitHub).list_open_prs().unwrap().remove(0);
    let (merge_commit, source_commit) = (Some(merge[..12].into()), head.map(|h| h[..12].into()));
    PullRequest {
        id,
        state: PrState::Merged,
        merge_commit,
        source_commit,
        approvals,
        destination_branch: "main".into(),
        ..any
    }
}

#[test]
fn each_merge_is_read_by_how_its_commit_sits() {
    let (_t, work, git) = repo();
    let rev = |r: &str| sh(&work, &["rev-parse", r]).trim().to_string();

    // A fast-forward: main becomes the branch's own head.
    sh(&work, &["checkout", "-q", "-b", "ff"]);
    commit(&work, "ff.txt", "ff\n", "ff");
    let ff = rev("ff");
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "-q", "--ff-only", "ff"]);

    // A merge commit: two parents.
    sh(&work, &["checkout", "-q", "-b", "mc"]);
    commit(&work, "mc.txt", "mc\n", "mc");
    let mc_head = rev("mc");
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "-q", "--no-ff", "-m", "Merged in mc (pull request #2)", "mc"]);
    let mc = rev("main");

    // The host's squash: one parent, its own commit, the host's message.
    sh(&work, &["checkout", "-q", "-b", "sq"]);
    commit(&work, "sq.txt", "sq\n", "sq");
    let sq_head = rev("sq");
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["merge", "-q", "--squash", "sq"]);
    sh(&work, &["commit", "-q", "-m", "Squash it (pull request #3)"]);
    let sq = rev("main");

    let prs = vec![
        merged(1, &ff, Some(&ff), 2),
        merged(2, &mc, Some(&mc_head), 3),
        merged(3, &sq, Some(&sq_head), 2),
    ];
    let h = classify(&git, &prs);
    assert_eq!((h.read, h.fast_forward, h.merge_commit, h.squash, h.rebased), (3, 1, 1, 1, 0));
    assert_eq!(h.min_approvals, Some(2));
    assert_eq!(h.destinations["main"], 3);

    // Unread rules: what was used counts as allowed, the rest is not seen or asked.
    let caps = Capabilities { strategies_read: false, ..Capabilities::default() };
    let one = needs(&caps, Some(&h), &[], Commits::One);
    assert_eq!(
        (one[0].id, &one[0].known),
        ("squash", &Known::Seen { n: 1, of: 3 }),
        "the host's squash was used"
    );
    let every = needs(&caps, Some(&h), &[], Commits::Every);
    assert_eq!(every[0].known, Known::Seen { n: 1, of: 3 }, "fast-forward was used");
    assert_eq!(every[1].known, Known::NotSeen { of: 3 }, "no rebase merges seen");
    // One commit rewrites nothing, so nothing asks about force-pushing.
    assert!(one.iter().chain(&every).all(|x| x.id != "force_push"));
    let ticked = needs(&caps, Some(&h), &["merge_checks".to_string()], Commits::One);
    assert!(ticked.iter().any(|x| x.id == "merge_checks" && x.known == Known::Checked));
}

#[test]
fn a_team_that_keeps_its_commits_keeps_them_by_default() {
    let read = |strategies: Vec<MergeStrategy>| Capabilities {
        merge_strategies: strategies,
        strategies_read: true,
        ..Capabilities::default()
    };
    assert_eq!(default_commits(&read(vec![MergeStrategy::FastForward]), None), Commits::Every);
    assert_eq!(
        default_commits(&read(vec![MergeStrategy::FastForward, MergeStrategy::Squash]), None),
        Commits::One
    );
    let unread = Capabilities { strategies_read: false, ..Capabilities::default() };
    let never = murdock_core::stack::setup::History { read: 12, fast_forward: 12, ..Default::default() };
    assert_eq!(default_commits(&unread, Some(&never)), Commits::Every);
    assert_eq!(default_commits(&unread, None), Commits::One);
}

#[test]
fn a_host_that_merges_the_group_does_not_ask_for_fast_forward_or_squash() {
    let caps = Capabilities { merges_stacks: true, strategies_read: true, ..Default::default() };
    for choice in [Commits::Every, Commits::One] {
        let checks = needs(&caps, None, &[], choice);
        assert_eq!(checks.iter().map(|n| n.id).collect::<Vec<_>>(), ["merge_checks"]);
    }
}

#[test]
fn the_group_method_is_independent_of_the_hidden_commit_choice() {
    use murdock_core::{config::Commits, forge::MergeStrategy::*, stack::merge::merge_method};
    for pick in [Commits::Every, Commits::One] {
        assert_eq!(merge_method(true, &[Squash, MergeCommit, Rebase], pick), Rebase);
        assert_eq!(merge_method(true, &[MergeCommit, Squash], pick), Squash);
        assert_eq!(merge_method(true, &[MergeCommit], pick), MergeCommit);
    }
}
