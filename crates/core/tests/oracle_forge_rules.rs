//! Law: what is said about a merge agrees with the host's own verdict. Where the host would merge,
//! nothing is said to be in the way; where it would not, at least one reason is given, in words;
//! and nothing the host did not find out is said as a fact.
//! Source: `docs/merge-rules.md`, "Who decides".
//! What is a person's to fix is Blocked and nothing else is: a missing approval, the merge queue, a right
//! somebody else has, and on GitLab another merge request that goes first or an hour to wait for, are waits.
//! Domain: every answer GitHub's, Bitbucket's and GitLab's schemas allow, also ones whose parts disagree,
//! because the verdict and the facts beside it are worked out at different moments. Held apart: a
//! GitHub verdict of `UNKNOWN`, which is no verdict.
//! Reference: the verdict alone, with the two things GitHub calls mergeable and still refuses: a
//! draft, and a branch that takes merges only through its queue.
//! Production path: `rules::of_github`, `rules::of_bitbucket` and `rules::of_gitlab`, which `Forge::merge_rules` gives
//! to the window, the phone and the command line.
//! Prove it rejects: `the_law_sees_a_verdict_ignored`.
//!
//! Law of `rules::beside`, which asks them beside the pull request: it says what asking one after the other would, or
//! what the host says now, whatever was read before and whatever happens to the pull request while it asks.
//! Domain: reads of the list and of the page, waits over every window, pushes, moves to another branch, drafts,
//! approvals and closings, one of them before the pull request's answer. Held apart: an approval while it asks.
//! Prove it rejects: take `same` or `is_old` out of `beside`.

use murdock_bitbucket::types::MergeChecks;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::Duration;

use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::rules::{
    self, Check, Judged, MergeRules, Rule, Standing, Word, of_bitbucket, of_github, of_gitlab,
    of_gitlab_status,
};
use murdock_core::forge::{Build, BuildState, Forge, PrState, ProviderKind, PullRequest};
use proptest::prelude::*;
use serde_json::{Value, json};

#[derive(Debug, Clone)]
struct Said {
    state: &'static str,
    mergeable: &'static str,
    draft: bool,
    queue: bool,
    in_line: bool,
    decision: Option<&'static str>,
    need: u64,
    approvals: usize,
    threads: Option<bool>,
    run: Option<(bool, Option<&'static str>)>,
    asked: bool,
}

fn said() -> impl Strategy<Value = Said> {
    use proptest::option::of;
    use proptest::sample::select;
    (
        (
            select(vec!["CLEAN", "UNSTABLE", "HAS_HOOKS", "BLOCKED", "BEHIND", "DIRTY", "DRAFT"]),
            select(vec!["MERGEABLE", "CONFLICTING", "UNKNOWN"]),
            proptest::bool::weighted(0.2),
            proptest::bool::weighted(0.15),
            any::<bool>(),
        ),
        of(select(vec!["APPROVED", "CHANGES_REQUESTED", "REVIEW_REQUIRED"])),
        (0..4u64, 0..4usize),
        of(any::<bool>()),
        of((any::<bool>(), of(select(vec!["SUCCESS", "FAILURE", "SKIPPED", "TIMED_OUT"])))),
        any::<bool>(),
    )
        .prop_map(
            |(
                (state, mergeable, draft, queue, in_line),
                decision,
                (need, approvals),
                threads,
                run,
                asked,
            )| Said {
                state,
                mergeable,
                draft,
                queue,
                in_line: queue && in_line,
                decision,
                need,
                approvals,
                threads,
                run,
                asked,
            },
        )
}

fn answer(s: &Said) -> (Value, Value) {
    let ran: Vec<Value> = s
        .run
        .iter()
        .map(|(required, end)| json!({"name": "ci", "conclusion": end, "isRequired": required}))
        .collect();
    let data = json!({"repository": {
        "squashMergeAllowed": true, "mergeCommitAllowed": true, "rebaseMergeAllowed": false,
        "pullRequest": {
            "state": "OPEN", "isDraft": s.draft, "mergeable": s.mergeable, "mergeStateStatus": s.state,
            "reviewDecision": s.decision, "isMergeQueueEnabled": s.queue, "isInMergeQueue": s.in_line, "viewerCanMergeAsAdmin": false,
            "latestOpinionatedReviews": {"nodes": vec![json!({"state": "APPROVED"}); s.approvals]},
            "reviewThreads": {"nodes": [{"isResolved": s.threads != Some(true)}]},
            "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": ran}}}}]},
        }
    }});
    let mut rules = vec![json!({"type": "pull_request", "parameters": {
        "required_approving_review_count": s.need,
        "required_review_thread_resolution": s.threads.is_some(),
    }})];
    if s.asked {
        rules.push(json!({"type": "required_status_checks", "parameters": {
            "required_status_checks": [{"context": "ci"}],
        }}));
    }
    (data, Value::Array(rules))
}

/// Whether the host would refuse it.
fn reference(s: &Said) -> bool {
    !matches!(s.state, "CLEAN" | "UNSTABLE" | "HAS_HOOKS") || s.draft || s.queue
}

/// A pull request with one reviewer, who asks for changes or does not.
fn pr(objects: bool) -> PullRequest {
    let fake = FakeForge::new(ProviderKind::GitHub);
    let id = fake.open_as("bo", "feat", "main");
    if objects {
        fake.request_changes(id, "abc").unwrap();
    }
    fake.get_pr(id).unwrap()
}

fn honest(rules: &MergeRules, objects: bool) -> Result<(), TestCaseError> {
    for c in &rules.checks {
        let says = c.says();
        prop_assert!(!says.trim().is_empty());
        prop_assert!(!says.contains("  "), "{}", says);
        if c.standing == Standing::Met {
            prop_assert!(!c.blocks, "{says} is met and blocks");
        }
        if c.standing == Standing::Unknown && !matches!(c.rule, Rule::Other(_)) {
            prop_assert!(says.starts_with("Not known yet") || says.contains("could not be read"));
        }
    }
    let judged = rules.judged(&PRS.with(|prs| prs[objects as usize].clone())).kept();
    let word = judged.word();
    prop_assert!(word != Word::Ready || rules.refusal().is_none(), "{:?} is not ready", rules);
    // It is Blocked exactly when something in the way is a person's to fix, in words, whoever asks.
    let approvals = [Rule::Approvals, Rule::DefaultReviewers, Rule::CodeOwners];
    let not_to_fix = |c: &Check| {
        matches!(c.rule, Rule::Queue | Rule::InLine | Rule::Permission | Rule::AnotherFirst | Rule::Hours)
    };
    let unmet = |rules: &[Rule], c: &&Check| rules.contains(&c.rule) && c.standing == Standing::Unmet;
    let missing = rules.blocking().any(|c| unmet(&approvals, &c));
    let to_fix =
        rules.blocking().any(|c| c.standing == Standing::Unmet && !unmet(&approvals, &c) && !not_to_fix(c));
    prop_assert_eq!(word == Word::Blocked, to_fix || (missing && objects), "{:?}", judged);
    prop_assert_eq!(judged.blocking().any(|c| c.own_word() == Word::Blocked), word == Word::Blocked);
    prop_assert_eq!(judged.refusal().is_some(), rules.refusal().is_some(), "only what is said changes");
    Ok(())
}

/// GitLab's reasons that hold a merge back, from its list of `detailed_merge_status`, and whether one is a
/// person's to fix. Written down here by what each means, not taken from the code.
const GITLAB: [(&str, bool); 17] = [
    ("not_open", true),
    ("draft_status", true),
    ("conflict", true),
    ("not_approved", false),
    ("requested_changes", true),
    ("ci_must_pass", true),
    ("security_policy_pipeline_check", true),
    ("status_checks_must_pass", true),
    ("discussions_not_resolved", true),
    ("need_rebase", true),
    ("commits_status", true),
    ("merge_request_blocked", false),
    ("merge_time", false),
    ("jira_association_missing", true),
    ("title_regex", true),
    ("locked_paths", true),
    ("one_from_next_year", true),
];

thread_local! {
    static PRS: [PullRequest; 2] = [pr(false), pr(true)];
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2048, ..ProptestConfig::default() })]

    #[test]
    fn github_is_taken_at_its_word(s in said(), objects in any::<bool>()) {
        let (data, sets) = answer(&s);
        let rules = of_github(&data, &sets, None).unwrap();
        prop_assert_eq!(rules.refusal().is_some(), reference(&s), "{:?}", rules);
        honest(&rules, objects)?;
    }

    #[test]
    fn bitbucket_is_taken_at_its_word(
        all in proptest::collection::vec((
            proptest::sample::select(vec![
                "pullrequest_state_check", "current_user_permission_check", "git_mergeability_check",
                "standard_merge_check", "custom_pre_merge_check", "merge_queue_check", "one_from_next_year",
            ]),
            proptest::sample::select(vec!["PASSED", "FAILED", "PENDING", "UNKNOWN", "SOMETHING_NEW"]),
            any::<bool>(),
            proptest::sample::select(vec![
                "require_approvals", "require_default_reviewer_approvals", "require_tasks_completed",
                "require_passing_builds", "something_else", "",
            ]),
            proptest::option::of((0..4u64, 0..4u64)),
        ), 0..8),
        objects in any::<bool>(),
    ) {
        let values: Vec<Value> = all.iter().map(|(kind, status, blocking, check, n)| json!({
            "type": kind, "status": status, "check": {"kind": check},
            // A check that passed stops nothing.
            "blocking": *blocking && *status != "PASSED",
            "requirement": n.map(|(need, _)| json!({"minimum": need})),
            "observed": n.map(|(_, have)| json!({"count": have})),
        })).collect();
        let checks: MergeChecks = serde_json::from_value(json!({"values": values})).unwrap();
        let rules = MergeRules { checks: of_bitbucket(&checks), ..Default::default() };
        let held = all.iter().any(|(_, status, blocking, ..)| *blocking && *status != "PASSED");
        prop_assert_eq!(rules.refusal().is_some(), held);
        honest(&rules, objects)?;
    }

    #[test]
    fn gitlab_is_taken_at_its_word(
        all in proptest::collection::btree_map(
            0..GITLAB.len(),
            proptest::sample::select(vec!["SUCCESS", "FAILED", "CHECKING", "INACTIVE", "SOMETHING_NEW"]),
            0..6,
        ),
        status in proptest::sample::select(vec!["MERGEABLE", "CI_STILL_RUNNING", "UNCHECKED", "BLOCKED_STATUS"]),
        may in any::<bool>(),
        objects in any::<bool>(),
    ) {
        let checks: Vec<Value> = all
            .iter()
            .map(|(n, says)| json!({"identifier": GITLAB[*n].0.to_uppercase(), "status": says}))
            .collect();
        let data = json!({"project": {"mergeRequest": {
            "detailedMergeStatus": status, "mergeabilityChecks": checks, "userPermissions": {"canMerge": may},
        }}});
        let rules = MergeRules { checks: of_gitlab(&data).unwrap(), ..Default::default() };
        let holds = all.values().any(|says| matches!(*says, "FAILED" | "CHECKING"));
        prop_assert_eq!(rules.refusal().is_some(), holds || !may, "{:?}", rules);
        // What GitLab calls failed and is still at work on.
        let at_work = |id: &str| {
            (id == "ci_must_pass" && status == "CI_STILL_RUNNING") || (id == "conflict" && status == "UNCHECKED")
        };
        let failed = |n: usize| all.get(&n) == Some(&"FAILED") && !at_work(GITLAB[n].0);
        let to_fix = (0..GITLAB.len()).any(|n| failed(n) && (GITLAB[n].1 || (objects && n == 3)));
        let word = rules.judged(&PRS.with(|prs| prs[objects as usize].clone())).word();
        prop_assert_eq!(word == Word::Blocked, to_fix, "{:?}", rules);
        honest(&rules, objects)?;
    }
}

/// An older GitLab names one reason at a time.
#[test]
fn one_reason_of_gitlab_has_the_word_the_list_gives_it() {
    for (reason, to_fix) in GITLAB {
        let rules = MergeRules { checks: of_gitlab_status(reason), ..Default::default() };
        let word = rules.judged(&pr(false)).word();
        assert_eq!(word, if to_fix { Word::Blocked } else { Word::Waiting }, "{reason}");
    }
}

#[test]
fn the_law_sees_a_verdict_ignored() {
    // An approval is missing by the facts, and the host would merge it all the same.
    let s = Said {
        state: "CLEAN",
        mergeable: "MERGEABLE",
        draft: false,
        queue: false,
        in_line: false,
        decision: Some("REVIEW_REQUIRED"),
        need: 2,
        approvals: 0,
        threads: None,
        run: None,
        asked: false,
    };
    assert!(!reference(&s));
    assert!(reference(&Said { state: "BLOCKED", ..s.clone() }));
    assert!(reference(&Said { draft: true, ..s }));
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Wait(u64),
    List,
    Open,
    Pushed(u8),
    Goes(&'static str),
    Draft(bool),
    Approved(bool),
    Closed,
}

fn on_the_host(host: &FakeForge, step: Step, at: u64) {
    match step {
        Step::Pushed(n) => host.set_source_commit("feature-a", &format!("{n:x}").repeat(12)),
        Step::Goes(to) => host.set_destination("feature-a", to),
        Step::Draft(on) => host.set_draft("feature-a", on),
        Step::Approved(true) => host.approve(1, "abc").unwrap(),
        Step::Approved(false) => host.unapprove(1).unwrap(),
        Step::Closed => host.set_state("feature-a", PrState::Declined),
        Step::Wait(_) | Step::List | Step::Open => return,
    }
    let date = chrono::DateTime::from_timestamp(at as i64, 0).unwrap();
    host.moved_at(1, &date.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
}

fn in_turn(forge: &dyn Forge) -> Option<Judged<'static>> {
    let pr = forge.get_pr(1).ok().filter(|pr| pr.state == PrState::Open)?;
    Some(rules::read(forge, &pr)?.judged(&pr).kept())
}

struct Asked {
    host: Arc<FakeForge>,
    cached: Cached,
    clock: Arc<AtomicU64>,
    how: fn(&dyn Forge) -> Option<Judged<'static>>,
}

impl Asked {
    fn new(how: fn(&dyn Forge) -> Option<Judged<'static>>) -> Self {
        // GitLab's say whether they are of the commit and the branch they were asked for.
        let host = Arc::new(FakeForge::seeded(ProviderKind::GitLab));
        host.require("builds;approvals=1");
        host.set_builds(1, vec![Build::new("test", BuildState::Running)]);
        let clock = Arc::new(AtomicU64::new(1_800_000_000));
        let now = clock.clone();
        let cached = Cached::new(host.clone()).with_clock(move || now.load(SeqCst));
        on_the_host(&host, Step::Pushed(1), clock.load(SeqCst));
        Self { host, cached, clock, how }
    }

    fn step(&self, step: Step) -> Option<Judged<'static>> {
        match step {
            Step::Wait(secs) => _ = self.clock.fetch_add(secs, SeqCst),
            Step::List => _ = self.cached.list_open_prs().unwrap(),
            Step::Open => return (self.how)(&self.cached),
            _ => on_the_host(&self.host, step, self.clock.fetch_add(1, SeqCst)),
        }
        None
    }
}

fn meanwhile() -> impl Strategy<Value = Step> {
    prop_oneof![
        (1..4u8).prop_map(Step::Pushed),
        proptest::sample::select(vec!["main", "release"]).prop_map(Step::Goes),
        Just(Step::Closed),
    ]
}

/// The commit and the branch it goes into, after `step`.
fn moved((commit, to): (u8, &'static str), step: Step) -> (u8, &'static str) {
    match step {
        Step::Pushed(n) => (n, to),
        Step::Goes(to) => (commit, to),
        _ => (commit, to),
    }
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => proptest::sample::select(vec![1, 10, 20, 31]).prop_map(Step::Wait),
        2 => Just(Step::List),
        3 => Just(Step::Open),
        1 => any::<bool>().prop_map(Step::Draft),
        1 => any::<bool>().prop_map(Step::Approved),
        2 => meanwhile(),
    ]
}

proptest! {
    #[test]
    fn rules_asked_beside_the_pull_request_are_those_asked_after_it(
        left_open: bool,
        steps in proptest::collection::vec(step(), 1..10),
        last in proptest::option::of(meanwhile()),
    ) {
        // Moved while it is read, back to where it was before: open in `docs/oracle.md`.
        let mut been = vec![(1, "main")];
        for step in &steps {
            been.push(moved(been[been.len() - 1], *step));
        }
        let now = been[been.len() - 1];
        let last = last.filter(|step| moved(now, *step) == now || !been.contains(&moved(now, *step)));
        let (ours, reference) = (Asked::new(|f| rules::beside(f, 1)), Asked::new(in_turn));
        // What the host said after each step, and since which of them it is at this commit, going there.
        let (mut said_by_host, mut since) = (vec![in_turn(ours.host.as_ref())], 0);
        let same = |host: &[Option<Judged<'static>>], since: usize| -> Result<(), TestCaseError> {
            let (said, told) = (ours.step(Step::Open), reference.step(Step::Open));
            let now = in_turn(ours.host.as_ref());
            // Kept from another moment it may be, but from none before the one that asking in turn gives.
            let from = host.iter().rposition(|h| *h == told).unwrap_or(0).max(since);
            prop_assert!(
                said == told || said == now || host.get(from..).is_some_and(|h| h.contains(&said)),
                "{said:?}\nin turn {told:?}\nnow {now:?}"
            );
            Ok(())
        };
        // Then the rules that are kept are newer than the list, and a catch-up may tell of a change since.
        let before = [Step::List, Step::Open, Step::Wait(20), Step::Open];
        let mut at = been[0];
        for step in before.into_iter().filter(|_| left_open).chain(steps) {
            if let Step::Open = step {
                same(&said_by_host, since)?;
            } else {
                ours.step(step);
                reference.step(step);
                said_by_host.push(in_turn(ours.host.as_ref()));
                if moved(at, step) != at {
                    (at, since) = (moved(at, step), said_by_host.len() - 1);
                }
            }
        }
        if let Some(step) = last {
            if moved(now, step) != now {
                since = said_by_host.len();
            }
            for asked in [&ours, &reference] {
                let (host, at) = (Arc::downgrade(&asked.host), asked.clock.load(SeqCst));
                asked.host.before_next("get_pr", 1, move || on_the_host(&host.upgrade().unwrap(), step, at));
            }
        }
        same(&said_by_host, since)?;
    }
}

#[test]
fn rules_of_a_listed_pull_request_do_not_wait_for_it() {
    let asked = Asked::new(|f| rules::beside(f, 1));
    asked.step(Step::List);
    let (host, came) = (Arc::downgrade(&asked.host), Arc::new(AtomicU64::new(0)));
    let seen = came.clone();
    asked.host.before_next("get_pr", 1, move || {
        let host = host.upgrade().unwrap();
        for _ in 0..500 {
            if host.calls("merge_rules") > 0 {
                return seen.store(1, SeqCst);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    assert!(asked.step(Step::Open).is_some());
    assert_eq!((came.load(SeqCst), asked.host.calls("merge_rules")), (1, 1), "asked at once, and once");
}
