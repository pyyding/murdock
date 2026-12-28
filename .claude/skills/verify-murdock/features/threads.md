# Threads at a line

Teammates' comments where they sit in the code, each thread with Reply, Resolve and Copy. Shift+N and
Shift+P step through them.

## Sub-features

- `inline`: threads under their lines on the change page and in the editor.
- `thread-steps`: Shift+N / Shift+P step through the threads; "N of M" is at the top beside the code only.

## How to get to it (user POV)

- Any change page with comments on it.

## Driving it with vm

Preconditions: baseline; `$V up`; `W=…/billing-api` as in `change-page.md`.

| Action | Command | Observe |
|---|---|---|
| Overview | `$V open "murdock://diff$W#overview"; $V shot threads-1-overview` | the threads in the code |
| Next thread | `$V key shift+n; $V shot threads-2-next` | the first of two: Carla's general comment |
| Next thread | `$V key shift+n; $V shot threads-3-next2` | the second: Jonas's thread at line 14 |

## Gotchas
