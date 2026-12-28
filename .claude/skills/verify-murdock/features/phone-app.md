# Phone app

The iPhone app (`apps/mobile`, Expo): pairs with a computer by a code or QR, lists what waits for
review and the person's own stacks, shows a change, approves and requests changes, merges with its plan
and Face ID. It draws what the daemon answers (`/v1/home`, `/v1/change`, `/v1/verdict`, `/v1/plan`, …;
`apps/mobile/src/api/shapes.ts`).

## Sub-features

- `pair`: `/v1/pair` with a `machines pair` code returns a token and the machine.
- `home`: `/v1/home`: review (waiting, approvals) and mine (stacks).
- `change`: `/v1/change?repo=…&pr=N`.
- `artifact`: `/v1/artifact?repo=…&pr=N&key=…`, the key from the change's `artifacts`; the demo's #1 has a Markdown
  one with a chart and an HTML one with a script.
- `verdict`: `/v1/verdict` approve, seen in the next `/v1/home`.
- `plan`: `/v1/plan … op=merge head=…`, the plan the phone shows before a merge.
- `screens`: the app itself on the simulator (`scripts/phone.sh`).
- `check`: `just mobile-check` (lint, types, tests).

## How to get to it (user POV)

- The app on a phone, paired with a computer running `murdock serve`.

## Driving it with vm

Preconditions: `daemon-pairing.md`'s Serve row (a daemon in the world on port `P`).

| Action | Command | Observe |
|---|---|---|
| Code | `$V cli phone-1-code -- machines pair --act --ttl 10 --url http://127.0.0.1:$P` | a code |
| Pair | `$V sh phone-2-pair -- curl -s http://127.0.0.1:$P/v1/pair -d '{"code":"CODE","client":{"id":"verify-phone","name":"verify phone"}}'` | `{"machine":{…"name":"studio-made-up"…},"token":"…","scope":"act"}`; keep the token out of evidence |
| Home | `$V sh phone-3-home -- curl -s -H "authorization: Bearer $T" http://127.0.0.1:$P/v1/home` | review: #3 waiting, 1 approval; mine: #1 |
| Change | `… /v1/change?repo=acme/billing-api&pr=3` | #3's text and head |
| Approve | `… /v1/verdict -d '{"key":"verify-1","repo":"bitbucket:acme/billing-api","pr":3,"verdict":"approved","head":HEAD,"body":null,"held":0}'` | `{"said":"Approved",…}` |
| Seen | `/v1/home` again | #3 verdict approved, 2 approvals, not waiting |
| Merge plan | `/v1/plan?repo=bitbucket:acme/billing-api&branch=chart-tooltip-dates&pr=3&op=merge&head=HEAD` | Squash merge #3 into main, Delete chart-tooltip-dates, notes |
| Screens | `MURDOCK_PHONE=verify-RUN scripts/phone.sh up`, `see`, `open 'change?repo=acme/billing-api&pr=1'`, `shot`, `down` | with the everyday phone running, only when told yes (below) |
| Check | `just mobile-check` | exit 0 |

## Gotchas

- `scripts/phone.sh` starts systemd `--user` services named for the checkout, with no display, under x86Sim's one data
  root (`~/.local/share/x86sim`). On 2026-12-19 a worktree's phone ran beside the everyday one (`murdock-sim`, `-opener`,
  `-computer`, `-bundler`, the share) and changed none of it. Compare their MainPIDs before `up` and after `down`;
  `murdock-opener` ends and starts again every 70 s by itself. With the everyday phone running, ask before `up`, never
  run `setup` or `share`, and leave 8 GB free.
- `up` takes two minutes. After one `reset` nothing opened the app any more, `restart` neither: `down`, then `up`.
- `open` on the route already shown keeps the screen and gives it the new parameters.
- `just mobile-check` installs `apps/mobile/node_modules` when missing. `./scripts/check.sh` runs the phone app's checks in its own tree.
- `/v1/plan` without `head` answers "a merge is planned on the commit that was read".
