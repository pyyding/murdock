#!/bin/sh
set -e
DIR="$1"; [ -n "$DIR" ] || { echo "usage: sandbox.sh DIR" >&2; exit 1; }
BIN="${MURDOCK_BIN:?MURDOCK_BIN is the murdock binary}"
rm -rf "$DIR"; mkdir -p "$DIR"
ORIGIN="$DIR/origin.git"; CLONE="$DIR/code/billing-api"
git init -q --bare -b main "$ORIGIN"
git clone -q "$ORIGIN" "$CLONE" 2>/dev/null
cd "$CLONE"
git config user.email astrid@example.invalid && git config user.name Astrid
at() { GIT_AUTHOR_DATE="$1" GIT_COMMITTER_DATE="$1"; export GIT_AUTHOR_DATE GIT_COMMITTER_DATE; }

mkdir -p src/limits src/usage sdk web/chart tests
cat > src/limits/mod.rs <<'R'
pub mod plans;

pub use plans::Plan;
R
cat > src/limits/plans.rs <<'R'
/// What a workspace pays for, and what that buys it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Free,
    Team,
    Enterprise { per_minute: u32 },
}
R
cat > src/usage/handlers.rs <<'R'
use axum::{extract::Path, Json};

use crate::usage::{Usage, WorkspaceId};

pub async fn usage(Path(ws): Path<WorkspaceId>) -> Json<Usage> {
    Json(Usage::for_workspace(ws).await)
}
R
cat > sdk/client.ts <<'R'
export async function request(path: string, init?: RequestInit): Promise<Response> {
  return fetch(`${BASE}${path}`, init);
}
R
cat > web/chart/tooltip.ts <<'R'
export function tooltipDate(d: Date): string {
  return d.toLocaleDateString();
}
R
printf '# billing-api\n\nUsage, invoices and plans for every workspace.\n' > README.md
git add . && at 2026-11-01T10:00:00Z && git commit -qm "Usage endpoints and plans" && git push -q origin main

git checkout -qb pay-412-usage-rate-limits
cat > src/limits/rate_limiter.rs <<'R'
use std::time::Duration;

use crate::limits::Plan;
use crate::redis::Buckets;

/// A token bucket per workspace in front of the usage endpoints.
pub struct RateLimiter {
    buckets: Buckets,
}

impl RateLimiter {
    pub async fn check(&self, ws: WorkspaceId, plan: Plan) -> Result<Remaining, Limited> {
        let (limit, burst) = plan.limits();
        // Fails open: an unreachable Redis lets the request through and logs a warning.
        let Ok(bucket) = self.buckets.get(ws, limit, burst).await else {
            tracing::warn!(%ws, "rate limiter: redis unreachable, letting the request through");
            return Ok(Remaining(limit));
        };
        match bucket.take(1).await {
            Ok(left) => Ok(Remaining(left)),
            Err(wait) => Err(Limited { retry_after: wait.min(Duration::from_secs(60)) }),
        }
    }
}
R
cat >> src/limits/plans.rs <<'R'

impl Plan {
    /// Requests a minute, and how many may come at once.
    pub fn limits(self) -> (u32, u32) {
        match self {
            Plan::Free => (60, 10),
            Plan::Team => (600, 100),
            Plan::Enterprise { per_minute } => (per_minute, 1000),
        }
    }
}
R
sed -i 's/^pub mod plans;$/pub mod plans;\npub mod rate_limiter;/' src/limits/mod.rs
cat > tests/rate_limiter.rs <<'R'
#[tokio::test]
async fn a_free_workspace_is_limited_after_its_burst() {
    let limiter = RateLimiter::in_memory();
    for _ in 0..10 {
        assert!(limiter.check(WS, Plan::Free).await.is_ok());
    }
    assert!(limiter.check(WS, Plan::Free).await.is_err());
}
R
git add . && at 2026-11-17T15:00:00Z && git commit -qm "Token bucket per workspace"
sed -i 's|Json(Usage::for_workspace(ws).await)|// 429 with Retry-After when the bucket is empty.\n    Json(Usage::for_workspace(ws).await)|' src/usage/handlers.rs
git add . && at 2026-11-18T09:20:00Z && git commit -qm "429 with Retry-After" && git push -q origin pay-412-usage-rate-limits

git checkout -qb pay-412-retry-after
cat > sdk/client.ts <<'R'
const MAX_WAIT_MS = 30_000;

export async function request(path: string, init?: RequestInit): Promise<Response> {
  for (;;) {
    const res = await fetch(`${BASE}${path}`, init);
    if (res.status !== 429) return res;
    const wait = Number(res.headers.get("Retry-After") ?? "1") * 1000;
    await sleep(Math.min(wait, MAX_WAIT_MS));
  }
}
R
git add . && at 2026-11-18T08:00:00Z && git commit -qm "Honour Retry-After in the client" && git push -q origin pay-412-retry-after

git checkout -q main && git checkout -qb chart-tooltip-dates
cat > web/chart/tooltip.ts <<'R'
import { formatInWorkspaceTz } from "../time";

export function tooltipDate(d: Date, tz: string): string {
  return formatInWorkspaceTz(d, tz, "EEE d MMM");
}
R
git add . && at 2026-11-17T16:00:00Z && git commit -qm "Tooltips in the workspace's timezone" && git push -q origin chart-tooltip-dates

git checkout -q main && git checkout -qb pay-398-empty-invoices
mkdir -p web/invoices && printf 'export const Empty = () => <p>No invoices yet.</p>;\n' > web/invoices/empty.tsx
git add . && at 2026-11-18T08:10:00Z && git commit -qm "Empty state for invoices" && git push -q origin pay-398-empty-invoices

for b in fix-stripe-webhook-retries second-cache; do
  git checkout -q main && git checkout -qb "$b" && echo "$b" > "notes-$b.txt" && git add . && at 2026-11-14T10:00:00Z && git commit -qm "$b" && git push -q origin "$b"
done

mkdir -p "$DIR/.config/murdock"
cat > "$DIR/.config/murdock/config.toml" <<CFG
[[repos]]
provider = "bitbucket"
workspace = "acme"
repo = "billing-api"
path = "$CLONE"
CFG
export HOME="$DIR" GIT_CONFIG_GLOBAL="$DIR/.gitconfig" XDG_DATA_HOME="$DIR/.local/share" XDG_CONFIG_HOME="$DIR/.config" XDG_CACHE_HOME="$DIR/.cache"
git checkout -q main && git checkout -qb node-22-runners
printf 'FROM node:22-bookworm\n' > Dockerfile.ci && git add . && at 2026-11-17T11:30:00Z && git commit -qm "Node 22 on the CI runner images"
MURDOCK_FORGE=fake MURDOCK_FAKE_SEED=showcase "$BIN" track main --title "Node 22 on the CI runner images" >/dev/null 2>&1 || true
git checkout -q pay-412-usage-rate-limits
echo "$CLONE"
