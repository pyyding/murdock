# Failures as toasts, and what the host says meanwhile

A write the host refuses shows as a toast (what failed, why, a way on) and in History, and
the page keeps its last true state. A teammate's comment that arrives while a page is open shows on
the next read, marked New.

## Sub-features

- `fail-toast`: `MURDOCK_FAKE_FAIL="call[:nth]=message"` makes the fake host refuse; the toast names it.
- `rollback`: the page stays at what the host has.
- `arrives`: `MURDOCK_FAKE_SAYS="Name@path:line=text"` speaks on #1 from the second read; Ctrl+R brings it, marked New.

## How to get to it (user POV)

- Any write in the window (Approve, Merge, a comment) when the host refuses it; any refresh.

## Driving it with vm

Preconditions: baseline. Each part starts the window with the variable set.

| Action | Command | Observe |
|---|---|---|
| Refusing host | `$V down; MURDOCK_FAKE_FAIL="approve=401 token expired" $V up` | the window |
| Approve #3 | `$V press "#3, "; $V press Approve; $V shot toasts-1-approve-401` | toast "Approve failed · The host rejected the token · Settings" and a red dot on History, bottom left; still "1 of 2 approved" |
| A talking teammate, in a home where #1 is open | `$V down; MURDOCK_FAKE_SAYS="Carla Mendes@src/limits/plans.rs:10=Should Team get a bigger burst?" VM_WORLD=says $V up` | the window on the second home |
| Read #1 | `$V open "murdock://diff$(…)/says/code/billing-api#overview"; $V key ctrl+r; $V key shift+n; $V shot toasts-7` | "1 of 3"; Carla's comment under plans.rs line 10, "New" |
| Back | `$V down; $V up` | the team world |

## Gotchas

- `MURDOCK_FAKE_SAYS` speaks on the first pull request (#1). In the team world after `stack.md` merged #1,
  #1's page cannot load ("couldn't find remote ref"): use the second home `says`, as above.
- Nothing announces the new comment; it is found by reading or stepping threads.
- History of a new window starts with the lines of the one before (it is kept).
