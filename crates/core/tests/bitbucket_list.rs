//! Recorded Bitbucket answers read into Murdock's types: what a pull request, a comment and a
//! build status become. The request bodies are the client crate's own tests.

use murdock_core::forge::bitbucket::{parse_builds_page, parse_comments_page, parse_page};
use murdock_core::forge::{BuildState, InlineAnchor, PrState, build_summary, stack_order};

const ME: &str = "{11111111-1111-1111-1111-111111111111}";
const OPEN: &str = include_str!("fixtures/bitbucket_pullrequests_open.json");
const COMMENTS: &str = include_str!("fixtures/bitbucket_comments.json");
const STATUSES: &str = include_str!("fixtures/bitbucket_statuses.json");

#[test]
fn parses_recorded_open_list() {
    let (prs, next) = parse_page(OPEN, ME).unwrap();
    assert!(next.is_none());
    assert_eq!(prs.len(), 3);

    let pr = prs.iter().find(|p| p.id == 412).unwrap();
    assert_eq!(pr.title, "PAY-12: invoice page");
    assert_eq!(pr.description, "Adds the invoice page.");
    assert_eq!(pr.state, PrState::Open);
    assert_eq!(pr.author, "Ada Byron");
    assert_eq!(pr.source_branch, "pay-12-invoice-page");
    assert_eq!(pr.source_commit.as_deref(), Some("bbbbbbbbbbbb"));
    assert_eq!(pr.destination_branch, "master");
    assert_eq!(pr.comment_count, 2);
    assert_eq!(pr.created_on, "2026-08-20T08:12:44.123456+00:00");
    assert_eq!(pr.updated_on, "2026-08-26T15:02:11.000000+00:00");
    assert_eq!(pr.approvals, 1);
    assert!(!pr.reviewer_is_me);
    assert_eq!(pr.reviewers.len(), 1);
    assert_eq!(pr.reviewers[0].name, "Teammate One");
    assert!(pr.reviewers[0].approved);
    assert!(!pr.approved_by_me());
    assert_eq!(pr.url.as_deref(), Some("https://bitbucket.org/acme/webapp/pull-requests/412"));

    let review_me = prs.iter().find(|p| p.id == 399).unwrap();
    assert!(review_me.reviewer_is_me);
    assert_eq!(review_me.approvals, 0);
}

#[test]
fn stacked_pr_is_listed_under_its_parent() {
    let (prs, _) = parse_page(OPEN, ME).unwrap();
    let order: Vec<(usize, u64)> = stack_order(&prs).iter().map(|(d, p)| (*d, p.id)).collect();
    assert_eq!(order, vec![(0, 412), (1, 413), (0, 399)]);
}

#[test]
fn parses_recorded_comments() {
    let (comments, next) = parse_comments_page(COMMENTS, ME).unwrap();
    assert!(next.is_none());
    assert_eq!(comments.len(), 5);

    let c = &comments[0];
    assert_eq!(c.id, 501);
    assert_eq!(c.author, "Teammate One");
    assert_eq!(c.body, "Should this be `>=`?");
    assert_eq!(c.parent, None);
    assert_eq!(c.inline, Some(InlineAnchor::line("src/forge/mod.rs", Some(42), None)));

    assert_eq!(comments[1].parent, Some(501));
    assert_eq!(comments[2].inline, None);

    let gone = &comments[3];
    assert!(gone.deleted);
    assert_eq!(gone.inline.as_ref().unwrap().from, Some(7));

    // A comment is read from the host's own rendering: the account id behind a mention, the
    // `:smile:` and the backslashes markdown put in front of punctuation are all source, not
    // what the person wrote.
    assert_eq!(comments[4].body, "@Grace Hopper that works (mostly) 😄");
}

#[test]
fn parses_recorded_build_statuses() {
    let (builds, next) = parse_builds_page(STATUSES).unwrap();
    assert!(next.is_none());
    assert_eq!(builds.len(), 4);

    let pipeline = &builds[0];
    assert_eq!(pipeline.name, "Pipeline #482 for pay-12-invoice-page");
    assert_eq!(pipeline.state, BuildState::Failed);
    assert_eq!(pipeline.url.as_deref(), Some("https://bitbucket.org/acme/webapp/pipelines/results/482"));
    assert_eq!(pipeline.description.as_deref(), Some("2 of 118 tests failed"));
    assert_eq!(pipeline.updated_on, "2026-09-02T09:19:03.000000+00:00");

    // A checker that posts no name is read by its key, which is what Bitbucket shows too.
    assert_eq!(builds[1].name, "SONARCLOUD");
    assert_eq!(builds[1].state, BuildState::Passed);

    // A run still going has no `updated_on`; when it started dates it instead.
    assert_eq!(builds[2].state, BuildState::Running);
    assert_eq!(builds[2].updated_on, "2026-09-02T09:41:17.000000+00:00");
    assert_eq!(builds[2].description, None);

    // A state Bitbucket adds later is unknown, not a parse failure, and a blank name still
    // falls back to the key.
    assert_eq!(builds[3].state, BuildState::Unknown);
    assert_eq!(builds[3].name, "CUSTOM-CHECK");
    assert_eq!(builds[3].url, None);

    let (summary, worst) = build_summary(&builds).unwrap();
    assert_eq!((summary.as_str(), worst), ("1 build failed", BuildState::Failed));
}
