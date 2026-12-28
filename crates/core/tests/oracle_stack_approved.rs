//! Law: a stack is approved only when every branch of it still to land is (`stack::approved_of`). Which one of it
//! its row speaks of is `oracle_stack_turn.rs`'s.
//!
//! Source: `docs/ui-flow.md` "Approved speaks for all it stands for", 2026-12-14: one of four is not.
//! Domain: stacks of up to five branches, each with or without a pull request, open, merged or declined,
//! a draft or not, mine or a teammate's, with any answers of two reviewers.
//! Reference: `stands` reads the same facts off how the branch was made, never off a `BranchInfo`.
//! Production path: the stack's row and its count in the window's list, and each row's `approved` sent to
//! the phone (`BranchInfo::approval`), which only counts them.
//! Prove it rejects: `the_reference_refuses_one_of_four`.

mod oracle;

use murdock_core::forge::{PrState, PullRequest};
use murdock_core::stack::{BranchInfo, BranchState, approved_of, of_pull_request};
use proptest::prelude::*;

#[derive(Debug, Clone)]
struct Made {
    /// `None` is a branch without a pull request.
    pr: Option<PrState>,
    draft: bool,
    mine: bool,
    approvals: u64,
    objects: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stands {
    Approved,
    Waiting,
    /// Merged or declined.
    Gone,
}

fn stands(m: &Made) -> Stands {
    match m.pr {
        Some(PrState::Merged | PrState::Declined | PrState::Superseded) => Stands::Gone,
        Some(_) if !m.draft && m.approvals > 0 && !m.objects => Stands::Approved,
        _ => Stands::Waiting,
    }
}

fn green(all: &[Stands]) -> bool {
    all.contains(&Stands::Approved) && !all.contains(&Stands::Waiting)
}

fn info(at: usize, m: &Made) -> BranchInfo {
    let reviewers = if m.objects {
        serde_json::json!([{"name": "Bea", "approved": false, "changes_requested": true, "asked_again": false, "is_me": false}])
    } else {
        serde_json::json!([])
    };
    let pr: PullRequest = serde_json::from_value(serde_json::json!({
        "id": at, "title": "A", "description": "", "state": m.pr.unwrap_or(PrState::Open), "author": "Ada",
        "author_is_me": m.mine, "source_branch": format!("b{at}"), "source_commit": null, "from_fork": false, "partial": false,
        "destination_branch": "main", "draft": m.draft, "comment_count": 0, "approvals": m.approvals,
        "reviewer_is_me": !m.mine, "reviewers": reviewers, "created_on": "", "updated_on": "", "url": null,
    }))
    .unwrap();
    let info = of_pull_request(&pr, "main");
    match m.pr {
        Some(_) => info,
        None => BranchInfo { pr: None, state: BranchState::Local { commits: 1 }, ..info },
    }
}

fn made() -> impl Strategy<Value = Made> {
    let state = prop::sample::select(vec![
        None,
        Some(PrState::Open),
        Some(PrState::Open),
        Some(PrState::Open),
        Some(PrState::Merged),
        Some(PrState::Declined),
    ]);
    (state, prop::bool::weighted(0.2), any::<bool>(), 0u64..3, prop::bool::weighted(0.2))
        .prop_map(|(pr, draft, mine, approvals, objects)| Made { pr, draft, mine, approvals, objects })
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_stack_is_approved_only_when_all_of_it_is(stack in prop::collection::vec(made(), 1..6)) {
        let infos: Vec<BranchInfo> = stack.iter().enumerate().map(|(n, m)| info(n, m)).collect();
        let all: Vec<Stands> = stack.iter().map(stands).collect();
        let count = |s| all.iter().filter(|a| **a == s).count();
        let (n, of) = approved_of(&infos);
        prop_assert_eq!((n, of), (count(Stands::Approved), all.len() - count(Stands::Gone)));
        // What the phone is sent for each row, which it counts as the stack.
        for (i, a) in infos.iter().zip(&all) {
            let sent = match a { Stands::Gone => None, a => Some(*a == Stands::Approved) };
            prop_assert_eq!(i.approval(), sent, "{:?}", a);
        }
        prop_assert_eq!(n > 0 && n == of, green(&all));
    }
}

#[test]
fn the_reference_refuses_one_of_four() {
    use Stands::*;
    assert!(!green(&[Approved, Waiting, Waiting, Waiting]));
    assert!(!green(&[Gone]));
    assert!(green(&[Gone, Approved]));
}
