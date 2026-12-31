# Writes that do not wait

A merge takes a host about seven seconds. This is the rule for what a write shows while it runs. The code is
`app/guess.rs`.

## The rules

1. **Nothing a write does holds the window.**
2. **One write for each repository at a time.** A press meanwhile waits its turn and says so. Reads are never blocked. A merge holds the
   repository until the sync after it is done too. A waiting
   write says "Waiting" on its own branch's button and on no other. One that laid nothing but guesses at its press, as a push
   does, can be taken back in the running card.
3. **A guess only where the answer is all but certain.** It is laid over what was read and never written into it: one pull request's
   merge, a decline, a push to an open pull request, a verdict, draft, reviewers, a comment posted or edited, a title or description
   written (one that waits for the push is laid on its page alone), a merged branch's worktree removed. A guess is laid on the row and on every page of it alike, and goes with the
   write that made it (`OpSpec::guesses`): a write refused before it starts, cancelled or out of time takes its own off and leaves a
   second write's. One that nothing holds and nothing confirmed comes off 15 seconds after it was made.
   - **"Not pushed" is a local fact**, this machine's commits against `origin/<branch>`, so it is no guess. A page holds it apart from its
     read (`Change::here`) and works it out again off the window's thread whenever that ref moves: a push answered, a list read, a page
     read (`Main::read_refs`, `Session::on_origin`). Only a push on its way is guessed, from its press to that answer, and a push of a
     stack guesses each branch of it with a pull request, unless it forces one: a commit it sends
     (that commit or one under it, `PushShown`) is drawn pushed, and the head says "not pushed" with no count while it sent some.
   - **The host's read keeps its own marks**, as the host numbers lines by the head it said it has. A line comment posted while that head
     moves (a push on its way, or `origin/<branch>` past what the page read) waits, says so, and is sent, placed again, once the page is
     read. The merge card waits for that read too, so it counts what the host will merge.
   - **Deleting a comment** reads as done with Undo, and the host is asked after 8 seconds, since no host can take it back. A quit before that
     deletes nothing.
   - **Sending a review is never guessed:** what was sent and what was not has to be true.
   - **Merging a stack is never guessed:** each reads as merged when the host has merged it (`stack-merge.md`, "While it runs").
4. **Where the answer is not certain, nothing is guessed and nothing blocks:** restack, sync, fold, pull, a forced push, trunk, a
   delete, a first push. A rebase shown as done that then conflicts is worse than a wait. What the answer says is then shown at
   once ("In step"), a forced push's too.
5. **A refusal puts everything back** as it was before the press: the rows, the closed page, and the words, with why and a way to go on.
6. **A confirmed guess stays until a read that began after it has landed**, or a read already under way would bring the old row back. Never
   longer than a minute: the reads are the truth. A write cancelled or out of time never answers: the guesses waiting on it come off, and
   the rows and the page shown are read again. A page never shows "not pushed" for a commit that a read started after the push says
   is pushed, at any step, in any order its reads land in (`app/guess.rs`, `no_order_of_reads_shows_a_pushed_commit_not_pushed`): the
   push's guess is confirmed only once the refs are laid on its pages, and a page read asked before them keeps them when it lands.
   The page's comments are dated the same way, so a page read asked before a comment was sent does not take it off (`keeps_comments_of`).
7. **Where the reader goes meanwhile is theirs.** A write that ends opens nothing under them.

## In step

**When a write says it is done, all that shows it changes in that same update:** the row, the page in front and every page behind it, the
stack in its right column, the button and the words. The words wait for no read of the host.

- **A first push** turns the page of the branch into the page of the pull request the host answered with (`Change::opens`): number,
  target, author, title, state and reviewers. The hunks, the scroll and what somebody is typing stay. What the answer does not say (builds,
  merge rules, tasks) has its room kept, and reads as not read where that read fails. Until the page's own read lands (`Change::opening`)
  the merge card and comments on lines wait.
- **A write that moved git here** (restack, sync, fold, pull, rename) reads the rows, and a local pull request in front, after its work
  and before its words (`app/in_step.rs`). The words wait at most 120 ms for that; a slower read is laid the moment it is there, asks the
  host nothing, and never goes over what was read after it began or under another write. The commits
  and the diff of an open pull request are the host's to say, so they come with its page's read.
- **A write refused halfway** shows what it did the same way: a branch that went up is on `origin`, and the plan's window says so at the
  size it had, with its buttons where they stood.

A new write that changes a row or a page gets its line in the table of `app/detail/in_step.rs`, which holds every read back and compares
what is drawn at the words with what is drawn once all is read.

**One pull request, one copy** (2026-12-17). A pull request's shared facts — title, state, draft, who answered, comment count — are held
once, by its repository (`PrStore` in `guess::Facts`, which nothing outside `Main::land` can change). Every copy read lands in it there:
a list read, "show more", a page read before anything else looks at it, a host view (Open, Merged, Draft, Declined), the pull request a
push answered with and a merge the host confirmed; a batch is drawn once, after it all landed. A read that comes back after its
repository was opened again lands nowhere, and opening the repositories again forgets the host views read under the numbers they had.
A merge heard of before any copy of the pull request is held lands with its first copy. The list's rows, a host view's rows (a copy
drawn from them each time, the read kept as read), and every page of the pull
request, a page of one kind of its files included, are drawn from it with the presses still out laid on in the order they were pressed
(`Guesses::draw`); a refusal takes off that one alone. A row's title and state are then said by its pull request, by the rule every row
is read with (`stack::restate`, `state_of`), so a row and its page cannot disagree about whether it is open, merged or approved.

Each copy says when the host gave it (`PullRequest::as_of`, dated by the cache when it asks; a catch-up that vouches for it again
leaves the date, as it cannot see an approval that moves nothing), and of two the one asked later says what is (`AsOf::is_after`, the
order this program asked in, which no clock set back can turn). Who answered has a date of its own: a list that could not read the
reviews says nothing of them and moves nothing. A merge the host confirmed sets the state alone and dates nothing, and Merged stays: no
copy takes it back. So a read asked before a merge and landing after it takes nothing back, a read asked after a write, ⌘R included,
shows the write however soon it comes, and an approval the list shows is on the page at once. A copy nothing dated is older than any
dated one. What only the page's own read holds stays the page's: its description, the head it was read at, where comments sit, and
"not pushed", which comes from this machine's refs.

## Interruptions

**Nothing that happens elsewhere replaces what is being read.** New commits on the branch in front are offered, not swapped in, and a page
behind is marked and read again when it comes to the front. A write's answer belongs to the change it was pressed on, not to the page in
front when it comes. Right after a push, `origin/<source>` is the head where the host's own answer still lags.
