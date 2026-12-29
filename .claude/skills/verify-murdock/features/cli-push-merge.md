# Pushing and merging (command line)

Sending a stack to the host and landing it: push (opens the pull request, asks first), sync after
merges, merge a stack bottom first, land a branch straight onto trunk with no pull request, decline.

## Sub-features

- `push`: `push --dry-run`; `push [--draft]` prints the plan, exit 3, then `--yes=CODE` (with `push=draft` set up, `push --draft` goes on by itself; a bare `--yes` is refused); `push --onto BRANCH` opens or points it there, and a bare word is refused; new commits on an open pull request go up without asking, and so does a push with no host, which opens nothing.
- `merge-setup`: `merge setup` says what stack merges need here.
- `merge`: `merge PR --dry-run`, the plan, `--yes=CODE`; it stops at the first that cannot merge and says why.
- `land`: `land BRANCH --dry-run`, the plan, `--yes=CODE`.
- `decline`: `decline PR [--alone]`, the plan with where what stands on it goes, `--yes=CODE`.
- `sync`: `sync --dry-run` on a throwaway copy, then `sync`.

## How to get to it (user POV)

- A terminal; the window's primary button does the same for one change.

## Driving it with vm

Preconditions: baseline, or after `cli-stack.md` with its Reset row run. Drive this after the window
features: a merge here changes origin under the window's fake host.

| Action | Command | Observe |
|---|---|---|
| Dry run | `$V sh …-before -- git ls-remote origin`; `$V cli … -- push --dry-run`; ls-remote again | "would open as", refs unchanged |
| Push, no host | in web-console and ledger: `push --dry-run`; `push`; ls-remote; `local` | the plan says no pull request is opened; the branch on origin; still a local pull request |
| Push all, no host | in web-console: `push --all` (exit 3), ls-remote, `push --all --yes=CODE`, ls-remote | both branches listed and nothing opens; origin unchanged until the yes |
| Push, fake host | in billing-api: stage a file, `create probe-host -m …`, `push --draft` (exit 3), `--yes=CODE` | "Opened #7 onto main: Probe on the host", origin/probe-host |
| Merge setup | `merge setup` | stack merges off, what is needed |
| Refusals | `merge 1 --dry-run`, `merge 2 --dry-run`, `merge 4 --dry-run` | 1 build running; stack merges not set up; a draft |
| Merge | `merge 3 --dry-run`, `merge 3` (exit 3), `merge 3 --yes=CODE`; `git ls-remote origin main chart-tooltip-dates` | main → 8060d1b, the branch gone |
| Decline | `decline 4` (exit 3), `--yes=CODE` | "Declined #4" |
| Decline under another | on a new run: `decline 1` (exit 3), `--yes=CODE`; `prs` | "#2 … goes onto main instead. It still has the 2 commits of #1."; #2 → main |
| Land | in ledger: `land month-end-lock --dry-run`, plan, `--yes=CODE`; ls-remote | origin/main moved, the branch deleted |
| Sync | `git for-each-ref` before; `sync --dry-run`; after; `diff` | nothing changed |

## Gotchas

- `merge 1` refuses on "1 build running"; the window merges #1 on the same data (`stack.md`).
- After `merge 3` the window cannot read #3 ("couldn't find remote ref"): put origin back with
  `git push -f origin 4a9f933:refs/heads/main 8060d1b:refs/heads/chart-tooltip-dates`, or use a new run.
