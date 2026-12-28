Usage endpoints had no limit per workspace, so one noisy integration could slow everyone else down. Each workspace now has a token bucket. When it is empty, `/v2/usage/*` answers `429` and says when to try again.

```mermaid
flowchart LR
  A[Request] --> B{Token left?}
  B -->|yes| C[Usage API]
  B -->|no| D[429, Retry-After]
```

The admin panel shows it: [before](before.png), [after](after.png), and [a workspace that reaches its limit](limit.mp4).

## What changed

- `RateLimiter` middleware keyed on the workspace id, backed by the Redis counters from PAY-411
- Limits come from the plan: `free` 60/min, `team` 600/min, `enterprise` configurable per contract
- `429` responses carry `Retry-After` and `X-RateLimit-Remaining`, so the SDKs can back off without guessing

> The limiter fails open: if Redis is unreachable the request goes through and we log a warning, rather than taking billing down with the cache.

## Testing

- [x] Unit tests for the bucket refill and the plan lookup
- [x] Load test on staging: 2k req/s from one workspace, other workspaces' p95 unchanged
- [ ] Watch `usage.rate_limited` for a day after deploy
