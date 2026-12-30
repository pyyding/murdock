# Stack and its primary action

A stack of pull requests: the card "Stack · 1 of 2" with each pull request's state, a popover from the
branch line, "Land the stack in one go · Set up", and the primary button (Merge #1). Merge shows its whole
plan, then merges, retargets and restacks what is above, and deletes the branch.

## Sub-features

- `card`: the stack card and its rows.
- `merge-plan`: Merge #1 opens a dialog: squash / merge commit / fast-forward, the commit message, what happens to #2, tasks.
- `merge`: Ctrl+Enter merges; origin moves, the branch is deleted, #2 is restacked on main.
- `land-setup`: "Land the stack in one go · Set up" (not pressed in a run).

## How to get to it (user POV)

- #1's page; the Merge #1 button at the top right.

## Driving it with vm

Preconditions: baseline; `$V up`; billing-api's #1 open on the host (no merge yet in this world).

| Action | Command | Observe |
|---|---|---|
| Before | `$V sh stack-0-before -- git ls-remote origin` | main 4a9f933, pay-412-usage-rate-limits fd5ebad |
| Open #1 | `$V press "#1, "; $V shot stack-1-pr1` | Stack · 1 of 2, #1 approved, #2 changes requested |
| Plan | `$V press "Merge #1"; $V shot stack-4-dialog` | "Merge #1 into main", squash, a tick "Delete the branch pay-412-usage-rate-limits" (on at first), Retarget #2 to main, Restack and push #2. With a worktree of the branch: "Remove the worktree NAME" (off at first), and "… stays here: it is open in a worktree" |
| Merge | `$V key ctrl+Return; $V shot stack-5-merged` | #1 gone from the list, a toast says it merged, History names the retarget and restack |
| After | `$V sh stack-6-after -- sh -c 'git ls-remote origin; git log --oneline -2 origin/main'` | main "Merged in pay-412-usage-rate-limits (pull request #1)", no pay-412-usage-rate-limits, pay-412-retry-after moved |

## Gotchas

- Do not press Escape before Merge: Escape closes the page, and the click then hits nothing.
- The window merges #1 over a running build, and its card says "1 build is still running"; `murdock merge 1` refuses
  the same with "stops at pay-412-usage-rate-limits: 1 build running". Decided so on 2026-12-29.
- After this, #1 is merged on origin while a new window's fake host has it open again: run `toasts.md`
  (which reads #1) in a second home, as it says.
