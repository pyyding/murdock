# Daemon and pairing

`murdock serve` answers the phone and other computers over HTTP (`/v1/…`). `machines pair` prints a
one-time code (and a QR) with a scope: Read, Run (named actions) or Act (writes). Another computer pairs
with `remote add URL CODE`, then lists the machine's branches and pull requests and pushes from its
checkout. `machines revoke` shuts one out; `remote forget` lets go.

## Sub-features

- `serve`: `serve --bind ADDR --port N`.
- `pair`: `machines rename`, `machines pair [--act] --ttl MIN --url URL`.
- `remote`: `remote add URL CODE`, `remote list`, `remote NAME prs`, `remote NAME push BRANCH`.
- `scopes`: a Read token's push is refused; an Act token's goes through.
- `revoke`: `machines list`, `machines revoke NAME`, then the other side is refused; `remote forget`.

## How to get to it (user POV)

- A terminal on each computer; the phone's pairing screen (`phone-app.md`).

## Driving it with vm

Preconditions: baseline. The world is one computer, `--world client` a second. Pick a free port `P`.

| Action | Command | Observe |
|---|---|---|
| Serve | `$V serve daemon-1-serve -- --bind 127.0.0.1 --port $P` | "serving as pid …" |
| Name | `$V cli daemon-2 -- machines rename studio-made-up` | |
| Code | `$V cli daemon-3-pair -- machines pair --ttl 10 --url http://127.0.0.1:$P` | a `ggp_…` code, a QR, the `remote add` line |
| Pair | `$V cli daemon-4-add --world client -- remote add http://127.0.0.1:$P CODE` | "paired with studio-made-up (Read)" |
| List | `remote list`, `remote studio-made-up prs` (both `--world client`) | the machine answers; billing-api's and web-console's branches |
| Scope | `--world client -- remote studio-made-up push node-22-runners` | "refused (403): this token may Read but not Act" |
| Revoke | `machines list`; `machines revoke NAME`; `--world client -- remote studio-made-up prs` | "refused (403): this token was revoked" on stderr, exit 1 |
| Forget | `--world client -- remote forget studio-made-up`; `remote list` | no paired machines |
| Act | a new `machines pair --act` code; `remote add`; `remote studio-made-up push node-22-runners`; `git ls-remote origin node-22-runners` in the world | pushed bd24f0b; on origin |

## Gotchas

- The client world's machine name is the host name unless it runs `machines rename`.
- The serving process keeps its fake host for its whole life, so `remote NAME prs` shows #1 open even after the window merged it.
- `vm cleanup` stops the daemon by the pid it recorded. Pairing codes and tokens end up in `.out` files
  of a world that is deleted; do not paste them anywhere.
