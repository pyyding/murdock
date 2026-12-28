# Pull request list

The window's first page, one column in the middle: every picked repository's changes in flight, one line each: the
repository, the author's face, a word (Review, Fix, Merge, Waiting, Approved, Draft, Local…) or for a stack its icon
and how many are approved (`1/2 ! 1`), the title, then the comments, the reviewers' faces and the date. They stand under "Your turn", "Waiting for others" and
"Not ready yet". A stack is one row.

## Sub-features

- `rows`: every repository's pull requests and local pull requests, in groups by whose move it is. Merged and a search
  have no groups, newest first.
- `card`: the pointer resting on a row, or Space on the marked one, brings up what its line has no room for.
- `filter`: the magnifier beside the tabs opens a box that narrows the rows as you type.
- `tabs`: In flight, Merged, More; the Mine N and To review N toggles.
- `tags`: More › Tags lists the tags of the chosen repositories, or of all, newest first, each with the pull request its
  commit came in with. The magnifier finds one by its name or its pull request. A row opens the tag's page
  (`change-page.md`).
- `repo-picker`: "All repositories" at the top left opens a menu of repositories with counts and Add a connection.
- `several-repositories`: Ctrl-click on names in the row, or the boxes in that menu, choose several at once.
- `open-row`: a click on a row opens its page in place of the list. The arrow, Escape or the mouse's back button
  brings the list back as it was, with the mark on that row.

## How to get to it (user POV)

- It is the window's first screen, and Back from a page opened on it.
- `/` puts the keyboard in the filter (the shortcut sheet: "Search Settings, or filter the list").

## Driving it with vm

Preconditions: baseline; `$V up`.

| Action | Command | Observe |
|---|---|---|
| Rows | `$V shot list-0-start` | Your turn: #3 Review, the stack of #1 and #2 `1/2 ! 1`; Not ready yet: #4 Draft and the Local rows of three repositories |
| Card | `$V key j space; $V shot list-0-card`, then `$V key Escape` | the card of the marked row under it or beside it, then gone |
| Filter | `$V key slash; $V type retry; $V shot list-1-filter` | only `#2 PAY-412 Honour Retry-After…` (the row of a stack, or its own row) |
| Clear | `$V key ctrl+a BackSpace Escape` | all rows back |
| To review | `$V press "To review"; $V shot list-2-to-review` then `$V press "To review"` | only #3 |
| Merged | `$V press Merged; $V shot list-3-merged`, then `$V press "In flight"` | `fix-stripe-webhook-retries` merged |
| Tags | `$V press More; $V press Tags; $V shot list-tags`, then `$V press "In flight"` | billing-api `api-v1.4.0-rc1` and `prod`, web-console `v2.1.3`, the newest first |
| Picker | `$V press Local/ledger; $V press ledger; $V shot list-4-repo-picker` | All repositories 7, billing-api, ledger, web-console, Add a connection; ledger is ticked |
| Several, in that menu | `$V key Up; $V key ctrl+Return; $V shot list-4-several; $V key Escape` | the menu stays; "2 repositories" at the top left, ledger and web-console ticked and lit in the row, the list is only theirs |
| Several, in the row | `$V x keydown ctrl; $V press acme/billing-api; $V x keyup ctrl; $V shot list-4-row` | "3 repositories", the three names lit. `$V press "All repositories"` brings the rest back |
| Open | `$V press "#4, "` | the change page (`change-page.md`) |
| Back | `$V press "Back to the list"; $V shot list-5-back` | the same rows at the same place, #4 marked |

## Gotchas

- A pull request's row is named `#N, title, word, who was asked`, a local one `title, word`. A press on a stack opens the
  one that waits for the person, which its name says ("#2 is yours to fix").
- In a fresh world #1 and #2 are one stack row (`1/2 ! 1`); after a branch is
  stacked on #1 they show as separate rows. Both are the product's.
