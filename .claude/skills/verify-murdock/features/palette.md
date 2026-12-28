# Name search

Ctrl+Shift+O: one box that finds repositories, pull requests and branches, and the files of the
change in front. Enter opens what is selected, and Tab goes into a repository to look for its files.

## Sub-features

- `pull-requests`: a title word finds a pull request ("Pull requests and branches").
- `files`: a file name finds a file of the repository ("Files"); it opens in the editor, marked
  "Not in this change" when it is not.
- `repositories`: a repository name finds the repository ("Repositories").
- `inside`: Tab on a repository looks inside it: its files on trunk, and `Search for “…” in every file` with the count of
  lines. BackSpace on the empty box goes out. On a repository's page the box opens inside.
- `scope`: opened from a file editor it is scoped to "Open file"; BackSpace drops the scope.

## How to get to it (user POV)

- Ctrl+Shift+O anywhere ("Find a repository, pull request or branch" on the shortcut sheet).

## Driving it with vm

Preconditions: baseline; `$V up`; a change page open (`$V open "murdock://diff$W#overview"`).

| Action | Command | Observe |
|---|---|---|
| A pull request | `$V key ctrl+shift+o; $V key BackSpace; $V type retry; $V shot palette-4` | `PAY-412 Honour Retry-After in the SDK client · billing-api #2` |
| Open it | `$V key Down Return; $V shot palette-5` | #2's page: 1 build failing, changes requested |
| A file | `$V key ctrl+shift+o; $V type handlers; $V shot palette-6; $V key Return` | `handlers.rs src/usage`, then the file opens |
| A repository | `$V key ctrl+shift+o; $V type ledger; $V shot palette-3; $V key Escape` | Repositories: ledger · Local |
| Inside one | `$V key ctrl+shift+o; $V type billing; $V key Tab; $V type plan; sleep 1; $V shot palette-7` | the chip billing-api, `plans.rs src/limits`, the search row with its count |
| Every file | `$V key ctrl+shift+f; sleep 1; $V shot palette-8` | the lines, `src/limits/plans.rs:3` among them |

## Gotchas

- From a file editor the box opens with an "Open file" chip, and a pull request's title matches
  nothing ("retry": Nothing matches). Press BackSpace on the empty box first, or start from the change
  page. That is the product's scope, not a failure.
