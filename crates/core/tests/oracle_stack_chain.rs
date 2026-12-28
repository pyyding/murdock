//! Law: the chain a merge of a branch lands (`stack::merge::chain`), and the whole stack it is in
//! (`stack::merge::whole`): what a merge of its top lands, the branch among them, with an open pull
//! request on every one above it, and no base under any of those.
//!
//! Source: `docs/stacking-model.md` decisions 17, 20 and 21 — a stack merges bottom-up in one
//! go; a base or trunk ends it; a merged pull request is no longer a link — and
//! `docs/oracle.md` 2026-12-05: where one name stands on two rows, the open one speaks.
//! Domain: any rows — a parent that is not a row, a merged, declined or base parent, cycles,
//! and one branch name on several rows (a filtered list has a row per pull request).
//! Reference: `model` below, written from the decisions and not from the code.
//! Production path: `murdock_core::stack::merge::chain`, the read behind Merge's card choice.
//! Prove it rejects: `the_reference_tells_a_wrong_chain_apart` breaks one answer each way.

mod oracle;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{Forge, PrState, ProviderKind, PullRequest};
use murdock_core::stack::{
    BranchInfo, BranchState, Facts,
    merge::{chain, row_of, whole},
};
use proptest::prelude::*;

const NAMES: [&str; 6] = ["a", "b", "c", "d", "e", "main"];

#[derive(Debug, Clone)]
struct Row {
    branch: &'static str,
    parent: Option<&'static str>,
    merged: bool,
    declined: bool,
    base: bool,
}

/// An open pull request; which one is nothing to the chain.
fn open() -> PullRequest {
    static PR: std::sync::OnceLock<PullRequest> = std::sync::OnceLock::new();
    PR.get_or_init(|| {
        let req = opens("one", "main");
        FakeForge::new(ProviderKind::Bitbucket).create_pr(&req).unwrap()
    })
    .clone()
}

fn info(r: &Row) -> BranchInfo {
    BranchInfo {
        branch: r.branch.into(),
        parent: r.parent.map(Into::into),
        title: r.branch.into(),
        subject: String::new(),
        updated: String::new(),
        pr: None,
        state: if r.merged {
            BranchState::Merged
        } else if r.declined {
            BranchState::Declined
        } else {
            BranchState::Branch { commits: 1 }
        },
        destinations: vec![],
        offer: false,
        worktree: None,
        behind: false,
        current: false,
        stacked: false,
        base: r.base,
        facts: Facts::default(),
        lands_on: None,
        origin_only: vec![],
    }
}

fn row() -> impl Strategy<Value = Row> {
    (
        prop::sample::select(&NAMES[..]),
        prop::option::weighted(0.85, prop::sample::select(&NAMES[..])),
        prop::bool::weighted(0.15),
        prop::bool::weighted(0.1),
        prop::bool::weighted(0.1),
    )
        .prop_map(|(branch, parent, merged, declined, base)| Row {
            branch,
            parent,
            merged,
            declined,
            base,
        })
}

/// The decisions, read directly: a name's row is its first one still open, else its first; a
/// branch's parent is what that row says; the parent is a link when its own row is neither
/// merged nor a base; the chain walks links down from the target, never twice through one.
fn model(rows: &[Row], target: &str) -> Vec<String> {
    let first = |b: &str| {
        let open = rows.iter().find(|r| r.branch == b && !r.merged && !r.declined);
        open.or_else(|| rows.iter().find(|r| r.branch == b))
    };
    let mut down = vec![target.to_string()];
    let mut at = target.to_string();
    while let Some(p) = first(&at).and_then(|r| r.parent) {
        let link = first(p).is_some_and(|r| !r.merged && !r.base);
        if !link || down.iter().any(|b| b == p) {
            break;
        }
        down.push(p.to_string());
        at = p.to_string();
    }
    down.into_iter().rev().collect()
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn the_whole_stack_is_what_a_merge_of_its_top_lands(
        rows in prop::collection::vec((row(), prop::bool::weighted(0.8)), 0..8),
        target in prop::sample::select(&NAMES[..]),
    ) {
        let infos: Vec<BranchInfo> = rows
            .iter()
            .map(|(r, has)| BranchInfo { pr: (*has && !r.merged && !r.declined).then(open), ..info(r) })
            .collect();
        let all = whole(&infos, target);
        let at = all.iter().position(|b| b == target);
        prop_assert!(at.is_some(), "{target} is in {all:?}");
        prop_assert_eq!(&all, &chain(&infos, all.last().unwrap()));
        for two in all[at.unwrap()..].windows(2) {
            let under = row_of(&infos, &two[0]);
            let over = row_of(&infos, &two[1]).and_then(|i| i.pr.as_ref());
            prop_assert!(under.is_some_and(|i| !i.base), "{} is where {} lands", two[0], two[1]);
            prop_assert!(over.is_some_and(|p| p.state == PrState::Open), "{} has nothing to merge", two[1]);
        }
        // And it goes as far as it can, where there is one way up, one row for each name and no cycle.
        let top = all.last().unwrap();
        let up: Vec<_> = infos.iter().filter(|i| i.parent.as_deref() == Some(top.as_str())).collect();
        let mut names: Vec<_> = infos.iter().map(|i| &i.branch).collect();
        names.sort();
        let under = |b: &str| infos.iter().find(|i| i.branch == b).and_then(|i| i.parent.as_deref());
        let cycle = std::iter::successors(Some(target), |b| under(b)).nth(infos.len()).is_some();
        if let ([one], false) = (&up[..], cycle || names.windows(2).any(|w| w[0] == w[1]))
            && let Some(under) = row_of(&infos, top)
        {
            let ends = under.base || under.state == BranchState::Merged || one.pr.is_none() || all.contains(&one.branch);
            prop_assert!(ends, "{} could land too", one.branch);
        }
    }

    #[test]
    fn a_merge_lands_the_target_and_its_live_ancestors_bottom_first(
        rows in prop::collection::vec(row(), 0..8),
        target in prop::sample::select(&NAMES[..]),
    ) {
        let infos: Vec<_> = rows.iter().map(info).collect();
        prop_assert_eq!(chain(&infos, target), model(&rows, target));
    }
}

/// The comparison can fail: an answer that drops the bottom, or adds a merged parent, is told
/// apart from the right one.
#[test]
fn the_reference_tells_a_wrong_chain_apart() {
    let rows = [
        Row { branch: "c", parent: Some("b"), merged: false, declined: false, base: false },
        Row { branch: "b", parent: Some("a"), merged: false, declined: false, base: false },
        Row { branch: "a", parent: Some("main"), merged: true, declined: false, base: false },
    ];
    assert_eq!(model(&rows, "c"), ["b", "c"]);
    assert_ne!(model(&rows, "c"), ["c"]);
    assert_ne!(model(&rows, "c"), ["a", "b", "c"]);
    // The reused branch: merged first, open after. The open row speaks, so `e` is a link.
    let reused = [
        Row { branch: "e", parent: None, merged: true, declined: false, base: false },
        Row { branch: "e", parent: None, merged: false, declined: false, base: false },
        Row { branch: "d", parent: Some("e"), merged: false, declined: false, base: false },
    ];
    assert_eq!(model(&reused, "d"), ["e", "d"]);
}
