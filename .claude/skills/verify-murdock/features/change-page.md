# Reading a change

A change's page: title, state, branches, description, the files of the change with their hunks,
threads inline, the stack card, tasks, actions and artifacts on the right.
A file opens in a tabbed editor with a Changes/Files tree.

## Sub-features

- `pr-link`: `murdock://pr/HOST/WORKSPACE/REPO/N` or `…/REPO:BRANCH` (what `murdock link` prints) opens the pull request, or
  the local one; one that opens nothing says why, and leaves the page that was in front.
- `open-link`: `murdock://diff/PATH[:LINE]` (what `murdock open` makes) opens the checked-out branch's change at that line.
- `overview`: `#overview` shows the change page with every file.
- `next-file`: `]` and `[` go to the next and previous file of the change.
- `next-hunk`: `n` and `p` move between hunks.
- `find`: Ctrl+F finds in the file, with case, word and regex toggles and prev/next.
- `path`: on a commit the strip is a path, repository › pull request › commit. The arrow
  and Escape go one page up it, the mouse's back button the way one came, and the strip's stack arrows are no step.
- `commit-steps`: "5 commits" on the page opens the first. On a commit the path ends in `< Commit 2 of 5 >`, whose
  middle opens the menu of them, All changes first. Over the whole change's code the menu stands under All changes. `murdock pr PR commits` lists them.
- `list-keys`: Tab from a commit's text goes to its file tree, then the code; Shift+Tab to the file tabs, then
  Changes and Files, then the page's buttons. Enter on "5 commits" leaves the keyboard on `Commit 1 of 5`, whose menu
  goes by the arrows, Page Up and Page Down.
- `tag`: a tag's page: who tagged it, its commit and pull request, its message, and what is different from the tag
  before it or one chosen in the menu. A merged pull request's page names the tags it is in ("In tags").
- `shortcuts`: `?` shows the shortcut sheet.

## How to get to it (user POV)

- A click on a row of the list; `murdock open PATH:LINE` in a terminal; a `murdock://` link anywhere.
- The palette (Ctrl+Shift+O) finds a pull request or a file.

## Driving it with vm

Preconditions: baseline; `$V up`; `W=$($V where | sed -n 's/^worlds //p')/world/code/billing-api`.

| Action | Command | Observe |
|---|---|---|
| Open at a line | `$V open "$W/src/limits/rate_limiter.rs:14"; $V shot change-1-open-line` | rate_limiter.rs, Jonas Berg's thread under line 14 |
| A tag | `$V press "Back to the list"; $V press More; $V press Tags; $V press "api-v1.4.0-rc1, "; $V shot change-tag` | "What is different from" `prod`, "the tag before it"; the arrow brings the list of tags back |
| Next file | `$V key bracketright; $V shot change-2-next-file` | the next file in the tree: `src/usage/handlers.rs` |
| Next again | `$V key bracketright; $V shot change-3-next-file2` | `tests/rate_limiter.rs`, in the same tab: still three tabs |
| Previous file | `$V key bracketleft; $V shot change-4-prev-file` | `src/usage/handlers.rs` |
| Next hunk | `$V key n` | the next hunk of the file, if any |
| Find | `$V key ctrl+f; $V type Retry; $V shot change-4-find; $V key Escape` | the find bar, its match count |
| Shortcuts | `$V key question; $V shot change-5-shortcuts; $V key Escape` | Everywhere / Reading a change sections |
| Overview | `$V open "murdock://diff$W#overview"` | the change page with 5 files |
| Commits | `$V press "2 commits"; $V shot change-6-commits` | the oldest commit, its path `billing-api › #1 … › Commit 1 of 2`; no History, no shrink icon |
| A commit | `$V press "Commit 1 of 2"; $V press "429 with"; $V shot change-7-commit` | the path ends in `Commit 2 of 2`, the files have the whole column |
| All changes | `$V press "Commit 2 of 2"; $V press "All changes"; $V shot change-7-all; $V key Escape; $V press "2 commits"; $V press "Next commit"` | the whole diff, "All changes" beside the title; then commit 2 again |
| Step | `$V press "Previous commit"; $V press "Commit 1 of 2"; $V shot change-7-steps; $V key Escape; $V press "Next commit"` | the first commit, and the menu of both |
| Up | `$V press "Back to #1"; $V press "Back to the list"` | #1's page; then the list |
| Stack, in place | `$V press "#1, "; $V press "Next in the stack"; $V press "Previous in the stack"; $V x click 8` | the list, by the arrow as by the mouse |

## Gotchas

- `]` and `[` move one passing tab in the tree's order; a tab the reader opened (a click, a link) stays.
- In a file editor Ctrl+F searches only that file: "Retry" in tests/rate_limiter.rs says no matches.
- Escape from a file editor goes back to the change page with the list.
