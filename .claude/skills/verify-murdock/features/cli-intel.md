# What a change reaches (command line)

Code intelligence over a change: the routes, jobs and screens it reaches, what it declares and
who else writes those names, a name's declarations, a file's declarations, front doors and syntax tree;
labelling and checking what Reach finds; the framework packs and language packs.

## Sub-features

- `entrypoints`: `intel entrypoints TARGET`.
- `impact`, `uses NAME`, `peek NAME --from PATH`, `symbols PATH`, `doors PATH`, `tree PATH`.
- `reach`: `reach label REV`, `reach label mark REV N real|wrong WHY`, `reach why REV N`, `reach check`, `reach teach`.
- `packs`: `frameworks`, `packs`.

## How to get to it (user POV)

- A terminal.

## Driving it with vm

Preconditions: baseline. billing-api is axum, which no pack knows, so make a small express repository in the world:

```sh
$V sh cli-intel-express-setup -- sh -c 'd="$HOME/code/express-probe"; mkdir -p "$d/src" && cd "$d" && git init -q -b main && …'
```

with `package.json` naming express, `src/app.js` (`app.get("/invoices/:id/total", (req, res) => res.json(total(req.params.id)))`)
and `src/total.js`, committed, then a branch that changes `total`. Make it once with `require` and once with `import` (branches `change` and `esm-change`).

| Action | Command | Observe |
|---|---|---|
| billing-api | `intel entrypoints 1`, `intel impact 1`, `intel uses RateLimiter`, `intel peek RateLimiter --from src/usage/handlers.rs`, `intel symbols src/limits/rate_limiter.rs` | no pack applies; 8 declarations touched; declared twice, written 3 times |
| Doors | `--in express-probe -- intel doors src/app.js` | `route 4 GET /invoices/:id/total (express)` |
| Tree | `--in express-probe -- intel tree src/app.js` | the syntax tree |
| ESM | `--in express-probe -- intel entrypoints esm..esm-change` | also reached: GET /invoices/:id/total src/app.js:4 |
| CommonJS | `--in express-probe -- intel entrypoints main..change` | the same door |
| Label | `reach label esm-change`, `reach label mark esm-change 1 real "…"`, `reach why esm-change 1`, `reach check` | [1] the door; written; the chain; recall 1/1 |
| Teach, packs | `reach teach`, `frameworks`, `packs` | where to write a pack; each pack idle or applied |

## Gotchas

- Callers are read from the checkout: check out the branch (`change`, `esm-change`) before its `entrypoints`.
- `reach why` takes a door number, not its name.
- `reach check` with no labels still counts what the packs see and fails on what they lost; it says no walk was checked.
