use super::FakeForge;
use crate::forge::{Build, BuildState, CreatePr, Forge, InlineAnchor, PrState, ProviderKind, Reviewer};

pub const SEED_ENV: &str = crate::env_var!("FAKE_SEED");

pub(super) const MEMBERS: [(&str, &str); 4] = [
    ("me", "Astrid"),
    ("carla-mendes", "Carla Mendes"),
    ("jonas-berg", "Jonas Berg"),
    ("aino-laine", "Aino Laine"),
];

pub const DESCRIPTION: &str = r#"Usage endpoints had no limit per workspace, so one noisy integration could starve everyone else on the shard. This adds a token bucket per workspace in front of `/v2/usage/*`, answers `429` with a `Retry-After` header when it is empty, and shows the limit in the admin panel.

## What changed

- `RateLimiter` middleware keyed on the workspace id, backed by the Redis counters from PAY-411
- Limits come from the plan: `free` 60/min, `team` 600/min, `enterprise` configurable per contract
- `429` responses carry `Retry-After` and `X-RateLimit-Remaining`, so the SDKs can back off without guessing
- New `usage.rate_limited` metric, tagged by plan and endpoint

| Plan | Limit | Burst |
|:--|--:|--:|
| free | 60/min | 10 |
| team | 600/min | 100 |
| enterprise | per contract | 1000 |

> The limiter fails open: if Redis is unreachable the request goes through and we log a warning, rather than taking billing down with the cache.

## Testing

- [x] Unit tests for the bucket refill and the plan lookup
- [x] Load test on staging: 2k req/s from one workspace, other workspaces' p95 unchanged
- [ ] Watch `usage.rate_limited` for a day after deploy"#;

fn person(name: &str, approved: bool, changes: bool, me: bool) -> Reviewer {
    let id = name.to_lowercase().replace(' ', "-");
    Reviewer { approved, changes_requested: changes, is_me: me, ..super::reviewer(&id, name) }
}

fn build(name: &str, state: BuildState, description: Option<&str>, at: &str) -> Build {
    Build {
        links: Vec::new(),
        ran_on: None,
        name: name.into(),
        state,
        url: Some(format!("https://ci.example/{}", name.replace(' ', "-"))),
        description: description.map(Into::into),
        updated_on: at.into(),
    }
}

pub fn seed(kind: ProviderKind) -> FakeForge {
    let f = FakeForge::new(kind);
    if kind == ProviderKind::GitHub {
        use crate::forge::MergeStrategy::{MergeCommit, Rebase, Squash};
        f.links_stacks();
        f.set_strategies(&[Rebase, Squash, MergeCommit]);
    }
    f.slow.store(false, std::sync::atomic::Ordering::Relaxed);
    let open = |branch: &str, onto: &str, title: &str, description: &str, draft: bool| {
        f.create_pr(&CreatePr {
            source_branch: branch.into(),
            destination_branch: onto.into(),
            title: title.into(),
            description: description.into(),
            draft,
            stays: false,
        })
        .expect("a fresh branch")
    };
    let limits = open(
        "pay-412-usage-rate-limits",
        "main",
        "PAY-412 Per-workspace rate limits on the usage endpoints",
        DESCRIPTION,
        false,
    );
    let retry = open(
        "pay-412-retry-after",
        "pay-412-usage-rate-limits",
        "PAY-412 Honour Retry-After in the SDK client",
        "The client backs off for as long as a `429` says, up to 30 s, instead of retrying at once.",
        false,
    );
    let tooltip = open(
        "chart-tooltip-dates",
        "main",
        "Chart tooltips show dates in the workspace's timezone",
        "Tooltips formatted dates in the browser's timezone, so a team spread over three offices saw three different days for the same bar. Dates now go through `formatInWorkspaceTz`.",
        false,
    );
    open(
        "pay-398-empty-invoices",
        "main",
        "PAY-398 Empty state when a workspace has no invoices yet",
        "",
        true,
    );
    for (branch, title, state) in [
        ("fix-stripe-webhook-retries", "Stop double-counting Stripe webhook retries", PrState::Merged),
        ("second-cache", "Try a second cache in front of the plans table", PrState::Declined),
    ] {
        open(branch, "main", title, "", false);
        f.set_state(branch, state);
    }
    f.set_author("chart-tooltip-dates", "Carla Mendes");
    {
        let mut s = f.state.lock().unwrap();
        for (i, p) in s.prs.iter_mut().enumerate() {
            let at = format!("2026-11-{:02}T{:02}:20:00+00:00", 18 - i.min(6), 9 + i);
            p.created_on = at.clone();
            p.updated_on = at;
            match p.source_branch.as_str() {
                "pay-412-usage-rate-limits" => {
                    p.reviewers = vec![
                        person("Carla Mendes", true, false, false),
                        person("Jonas Berg", false, false, false),
                    ];
                    p.approvals = 1;
                }
                "pay-412-retry-after" => p.reviewers = vec![person("Jonas Berg", false, true, false)],
                "chart-tooltip-dates" => {
                    p.reviewers =
                        vec![person("Astrid", false, false, true), person("Aino Laine", true, false, false)];
                    p.reviewer_is_me = true;
                    p.approvals = 1;
                }
                _ => {}
            }
        }
    }
    f.set_builds(
        limits.id,
        vec![
            build("test", BuildState::Passed, None, "2026-11-18T09:31:00+00:00"),
            build("lint", BuildState::Passed, None, "2026-11-18T09:29:00+00:00"),
            Build {
                links: vec![crate::forge::RunLink {
                    url: "https://preview-412.example.dev".into(),
                    title: "preview-412".into(),
                }],
                ..build(
                    "deploy-preview",
                    BuildState::Running,
                    Some("Deploying to preview-412"),
                    "2026-11-18T09:40:00+00:00",
                )
            },
        ],
    );
    f.set_builds(
        retry.id,
        vec![build("test", BuildState::Failed, Some("2 of 118 tests failed"), "2026-11-18T08:02:00+00:00")],
    );
    f.set_builds(tooltip.id, vec![build("test", BuildState::Passed, None, "2026-11-17T16:00:00+00:00")]);
    f.comment_as(
        "Carla Mendes",
        limits.id,
        "Approved. One thing for a follow-up: the enterprise limit is read on every request — worth caching with the plan?",
        None,
    );
    f.comment_as(
        "Jonas Berg",
        limits.id,
        "Should this fail closed for the free plan? Failing open means a Redis outage removes the limit for exactly the workspaces most likely to abuse it.",
        Some(InlineAnchor { path: "src/limits/rate_limiter.rs".into(), to: Some(14), from: None, start_to: None, start_from: None }),
    );
    f.comment_as(
        "Aino Laine",
        tooltip.id,
        "Checked it with a workspace in Pacific/Auckland: the bars line up with the export now.",
        None,
    );
    {
        let mut s = f.state.lock().unwrap();
        s.me = Some("Astrid".into());
        for p in s.prs.iter_mut().filter(|p| p.author_is_me) {
            p.author = "Astrid".into();
        }
        for (i, c) in s.comments.iter_mut().enumerate() {
            c.created_on = format!("2026-11-18T{:02}:05:00+00:00", 10 + i);
        }
    }
    f.slow.store(true, std::sync::atomic::Ordering::Relaxed);
    f
}
