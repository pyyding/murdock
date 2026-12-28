//! Law: a review is requested of me exactly when the host asks me now, I have not answered since, and the pull
//! request is a teammate's, open and no draft. A row says so, and of the open ones **To review** holds those and no other. Of the closed ones
//! it holds what I was asked about.
//!
//! Source: decided 2026-12-18. Domain: every state, draft or not, mine or not, me asked or not, every answer,
//! asked again or not. Reference: the match in `asked`.

use murdock_core::forge::{PrState, PullRequest, filter::Filter};
use murdock_core::stack::{BranchState, of_pull_request};

#[test]
fn a_review_is_requested_until_it_is_answered() {
    let states = [PrState::Open, PrState::Merged, PrState::Declined, PrState::Superseded, PrState::Unknown];
    let to_review = Filter::parse("review-requested:@me");
    let the_rest = Filter::parse("-review-requested:@me");
    for at in 0..states.len() * 2 * 2 * 2 * 3 * 2 {
        let bit = |n: usize| at / 5 / (1 << n) % 2 == 1;
        let (state, draft, mine, reviewer, again) = (states[at % 5], bit(0), bit(1), bit(2), bit(3));
        let said = [None, Some(true), Some(false)][at / (5 * 16)];
        let me = serde_json::json!({ "name": "Ada", "approved": said == Some(true), "is_me": true,
            "changes_requested": said == Some(false), "asked_again": again });
        let pr: PullRequest = serde_json::from_value(serde_json::json!({
            "id": 1, "title": "A", "description": "", "state": state, "author": "Bea", "author_is_me": mine,
            "source_branch": "a", "source_commit": null, "from_fork": false, "partial": false, "destination_branch": "main", "draft": draft,
            "comment_count": 0, "approvals": 0, "reviewer_is_me": reviewer, "created_on": "", "updated_on": "",
            "reviewers": if reviewer { vec![me] } else { Vec::new() }, "url": null,
        }))
        .unwrap();
        let asked = matches!((state, draft, mine, reviewer), (PrState::Open, false, false, true))
            && (said.is_none() || again);
        assert_eq!(pr.waits_on_my_review(), asked, "{pr:?}");
        if let BranchState::Theirs { review_requested, .. } = of_pull_request(&pr, "main").state {
            assert_eq!(review_requested, asked, "the row of {pr:?}");
        }
        let held = if state == PrState::Open { asked } else { reviewer };
        assert_eq!(to_review.matches(&pr), held, "To review and {pr:?}");
        assert_eq!(the_rest.matches(&pr), !held, "all but To review and {pr:?}");
    }
}
