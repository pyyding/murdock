# A repository's page

One repository as its trunk is on origin: its file tree, its README, and a few of its pull requests with the way to
all of them. A file opens on the same page. Nothing on it writes.

## Sub-features

- `page`: the tree, the README, the line that says which commit it is, the branches with the clean-up, and In flight, Tags (where it has any) and Merged.
- `file`: a file from the tree, a link of the README or the name box, with find and go to definition as on the code page.
- `no-readme`: the pull requests merged last stand where the README would.
- `trunk`: `browse trunk [PATH[:LINE]]`, `browse trunk --search TEXT` and `open trunk` say and open the same.

## How to get to it (user POV)

- Ctrl+Shift+O, the repository's name, Enter.
- `murdock open trunk [PATH[:LINE]]` in a checkout.

## Driving it with vm

Preconditions: baseline; `$V up`; `R=$($V where | sed -n 's/^worlds //p')/world/code/billing-api`.

| Action | Command | Observe |
|---|---|---|
| The page | `$V key ctrl+shift+o; $V type billing; sleep 1; $V key Return; sleep 1; $V shot repository-1` | `main on origin`, the README, In flight with the list's words |
| A file | `$V press src; $V press src/limits; $V press src/limits/plans.rs; $V shot repository-2` | `billing-api › src/limits/plans.rs`, one column of numbers, the tree where it stood |
| Up | `$V press "Back to the repository's page"; $V press "Back to the list"` | the page, then the list |
| Its tags | `$V sh repository-tag -- git -C $R tag v1 main; $V open murdock://trunk$R; sleep 1; $V shot repository-3` | Tags over Merged; View all goes to More › Tags |
| Clean up | `$V sh repository-clean -- sh -c 'git checkout -qb tidy-1 main && git commit -q --allow-empty -m Tidy && git checkout -q main && git merge -q --no-ff tidy-1 && git push -q origin main'`; `$V key ctrl+r`; `$V press "Clean up merged branches…"; sleep 2; $V shot repository-4` | the window: what goes, by why, tidy-1 not ticked |
| By a link | `$V open "murdock://trunk$R?file=src/limits/plans.rs:3"` | the file |
| In a terminal | `$V cli repository-browse -- browse trunk` | branch, commit, author, every file |
| A search there | `$V cli repository-search -- browse trunk --search plan` | `src/limits/plans.rs:3` |

## Gotchas

- It is trunk as origin had it at the last fetch. A commit made in the checkout is not on it.
- `vm names` lists the tree and not the rows at the right: those controls have their name on a node of no size.
