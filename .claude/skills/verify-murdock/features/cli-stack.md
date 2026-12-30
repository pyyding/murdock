# Building a stack (command line)

Local pull requests and stacks: where a branch stands, starting a branch on top, moving through the
stack, tracking and untracking, restacking onto a moved parent, taking in a teammate's push, folding,
deleting, cleaning up, and undo.

## Sub-features

- `read`: `status`, `stack`, `branches`, `local`, `history`.
- `create`: `create NAME -m TEXT` commits what is staged on a new branch stacked here.
- `move`: `up`, `down`, `top`, `bottom`.
- `track`: `untrack`, `track PARENT --title TEXT`.
- `restack`: after the parent moved.
- `pull`: a teammate's commits on the branch, from origin.
- `fold`, `delete BRANCH`, `clean-up`: each prints a plan, exit 3, then `--yes=CODE`.
- `undo`: `undo --list`, `undo` (the newest's plan), `undo ID --yes=CODE`.

## How to get to it (user POV)

- A terminal in the repository; an agent following `murdock rules`.

## Driving it with vm

Preconditions: baseline. web-console (local pull requests, no host) for most; ledger for clean-up;
billing-api for pull. `y()` below is `sed -n 's/.*--yes=\([0-9a-f]*\).*/\1/p' target/verify-murdock/RUN/NAME.err`.

| Action | Command | Observe |
|---|---|---|
| Read | `$V cli … --in web-console -- status` (and stack, branches, local, history) | keyboard-filter → main local · 1 commit; icon-components |
| Create | `$V sh … --in web-console -- sh -c 'printf "export const probe = 1;\n" > src/probe.ts && git add src/probe.ts'`; `$V cli … -- create probe-a -m "Add a probe"` | probe-a stacked on keyboard-filter |
| Move | `down`, `up`, `bottom`, `top` | each prints from → to |
| Parent moves | `$V sh … -- sh -c 'git checkout -q keyboard-filter && echo "Keyboard: / filters." >> README.md && git commit -qam "Say how to filter" && git checkout -q probe-a'`; `status` | needs restack → Restack |
| Restack | `$V cli … -- restack` | probe-a on the new parent |
| Undo | stage an edit, `create probe-b -m "Again"`; `undo --list`; `undo` (exit 3); `undo --yes` (refused); `undo ID --yes=CODE`; then `git reset --hard` | probe-b gone, probe-a checked out; the plan and the result say the staged edit is staged again; `git diff --cached` shows it |
| Fold | `fold` (exit 3), `fold --yes=CODE` | keyboard-filter gains probe-a's commit, probe-a deleted |
| Track | `untrack`, `local`, `track main --title "Filter workspaces from the keyboard"`, `local` | gone, back |
| Delete | `delete icon-components` (exit 3), `--yes=CODE`, `branches` | gone |
| Clean-up | in ledger: a branch merged into main and pushed, then `clean-up BRANCH` (exit 3), `--yes=CODE` | the branch deleted, "Nothing on the host changes"; without its name it is listed and stays, as no pull request of it merged |
| Pull | clone the world's origin into `$HOME/teammate`, commit on pay-412-usage-rate-limits, push; then `pull` in billing-api | "Pulled pay-412-usage-rate-limits: 1 commit from origin" |
| Reset | `$V sh … -- sh -c 'git push -qf origin fd5ebad:refs/heads/pay-412-usage-rate-limits && git reset -q --hard fd5ebad'` | billing-api as before, for the files after this one |

## Gotchas

- A command that told the host something (`push` with a retarget, `fold` of an open pull request) ends with "no undo
  covers this", and `undo` exits 1 with what to do by hand. `MURDOCK_FAKE_WRITES=FILE` lists what the host was told.
- `history` in a fresh world lists "pr description of keyboard-filter: set" three times: docs-world sets it so.
- `clean-up` in billing-api says "nothing to clean up": its merged branch is already gone. Use ledger.
