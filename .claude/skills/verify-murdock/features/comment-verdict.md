# Comment and verdict

On someone else's pull request: write a comment, post it now or hold it for a review, then Approve,
Request changes, or Submit review with a summary. Held comments go with the verdict.

## Sub-features

- `post-or-hold`: the comment box offers Post now (Ctrl+Enter) and Start review.
- `held`: a held comment shows as "Submit review · N" and "Added to review". With nothing held there is no such button.
- `words`: "Approve with a summary…" and "Request changes…" in the page's ⋮ menu open the same sheet, held or not.
- `approve`: Approve with held comments opens Submit review: the comments, a summary, a verdict, "Approve and send N comment".
- `after`: "2 of 2 approved", Unapprove, the list row's reviewers; the same after Ctrl+R.

## How to get to it (user POV)

- The To review toggle, then a row; the buttons at the top right of the page.

## Driving it with vm

Preconditions: baseline; `$V up`; #3 (Carla's) is open on the host and `chart-tooltip-dates` exists on
origin (no CLI merge in this world yet).

| Action | Command | Observe |
|---|---|---|
| Open #3 | `$V press "#3, "` | "Chart tooltips show dates…", 1 of 2 approved, Approve top right |
| Write | `$V press "Write a comment"; $V type "Checked the three offices."; $V shot verdict-2-typed` | the box, Start review, Post now |
| Hold | `$V press "Start review"; $V shot verdict-3-held` | "Submit review · 1", status "Added to review" |
| Approve | `$V press Approve; $V shot verdict-4-approve-asks` | Submit review: 1 pending comment, summary, Approve chosen |
| Send | `$V press "Approve and send"; $V shot verdict-5-approved` | "2 of 2 approved", Unapprove, Threads 2 open, "Review sent" |
| Re-read | `$V key ctrl+r; $V shot verdict-6-reread` | the same |

## Gotchas

- A CLI `merge 3` in the same world deletes `chart-tooltip-dates` on origin while the window's fake host
  still has #3 open: the page then says "Could not read this change … couldn't find remote ref". Drive
  this before `cli-push-merge.md`, or in a new run.
- After the approval the list row keeps "review requested" next to "Astrid, Aino Laine". Seen in full2;
  not judged.
