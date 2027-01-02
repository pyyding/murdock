# What the app must say and ask

Rules for meaning, consent and whose words are sent, on every surface: window, phone, command line.
Nothing here says where a thing stands or how it looks. That is open.

**Show branch states, not git verbs.** Fetch, track, sync, retarget and cleanup follow from a press and
show only when they cannot finish.

## One state per branch, one action

A branch is in exactly one state, with at most one primary action. Core decides
(`stack::state::state_of`), so every surface says the same words. The table is
`crates/core/tests/state_decision.rs`. A state that is not asserted there does not ship. What it must keep:

- **Order when several hold:** conflict, merged, a fast-forward commit to push on an open pull request or a rewrite
  that conflicts with trunk, somebody else's, diverged, declined, behind origin, changed on origin, parent gone,
  deleted on origin with its pull request open (then unpushed), needs restack, cannot merge, outdated with commits to push, unpushed, approved, outdated, open, local, branch.
  Where the parent is gone, that comes before commits to push and before diverged: a push would go to what is gone.
- **One branch never costs the list.** Where a branch cannot be read, or what it sat on was deleted, its own row
  says so and every other row reads as usual (2026-12-26).
- **Behind trunk is not broken.** A branch straight on trunk that fell behind never reads "needs restack".
  It is worth a word when it conflicts, or can be brought up to date.
- **Commits to push come before Merge**, so a merge never leaves them out.
- **Only my branches are rewritten.** Somebody else's show their state and Review, or Pull (below). Whose new commits on
  origin are is told by their author, not guessed.
- **Force push** is the action only where this repository made what origin holds, with a lease on it. Over
  somebody else's commits the action is Pull. Force push is then the second choice, and first lists the
  commits origin loses and whose they are. With nothing here that was never pushed there is Pull alone, and
  Force push is in the menu (2026-12-30).
- **Taken off under mine** (2026-12-31). A teammate's branch that is here and lost commits on origin says "changed on
  origin" with Pull, as mine would, on its row and its page. A review I was asked for stays first on the row. What I have
  on it says "theirs changed on origin", and its page leads there before Merge.
- **A name used again** (2026-12-31, `stack/reused.rs`). Mine merged, and origin has somebody's new branch under its
  name: the row says "merged as #1 · another low on origin now, by Rowan". Pull opens its window with nothing picked and
  **Rename mine…** first, then only theirs, then both. No Force push stands beside it.
- **What is here goes up as it is, first** (2026-12-28). Where trunk moved under a branch with commits to push, or one
  rewritten here, the action is Push or Force push, which moves nothing else. The words say the push first, then the
  parent: "rewritten, not pushed · main has 3 new commits". A stack whose parent moved here is still restacked first.
- **Two kinds of new commits, two places** (2026-12-28, words in `stack/newer.rs`). What the branch goes to got new
  ones: a line of the page under where it stands, with **Preview rebase** or **Preview merge into this branch**, and
  no button in the header. The branch itself got new ones while its page was open: the notice that floats over the
  page, with **Refresh page**, which changes no branch. They are never one line. The first comes and goes without
  moving what is read.
- **A destination is never chosen silently.** It is named before it is written. A branch with
  none is read against the tracked branch whose tip it contains, else trunk. Where more than one fits, ask.
- **A push touches no open pull request below** (`stacking-model.md` 38). It says when commits of the parent that
  are not pushed go up with it. A branch above one with no open pull request waits, and says for which.
- **Moved in both places is asked on the push** (2026-12-30, `stack/placed.rs`, `app/flowcard/placed.rs`). The page's
  line under where it stands says "Goes to main on the host, sits on mid here", with **Choose…**. That and Push open
  the same window, with the question and its two answers: **Keep it on mid** and **Follow the host: main**. Cancel and
  Push stand where they stand for every push, and Push is off until it is answered. The answer is written down at the
  press, with Undo, and the same window goes on to the plan. Where nothing is left to push it closes,
  and where what it is kept on has no pull request yet the plan opens that one too. The phone has
  the two on its plan, and writes the answer down with the push.
- **Approved speaks for all it stands for** (`stack::approved_of`). A pull request is approved when somebody
  approved it, nobody asks for changes and it is no draft. A stack is when every branch still to land is:
  until then nothing its row says has the colour of success.
- **Whose move a pull request is** (`stack::stands`) groups what is in flight: your turn, waiting for others, not
  ready yet. A stack is yours if anything in it waits for you, and a press opens that one. No row changes its group
  under the pointer: it does when the list is opened or read again without it.
- **A stack's row says how all of it stands** (`Stands::short`): how many are approved of those still to land and in
  how many changes are asked for or a build failed (`1/4 ! 1`), which also takes its tick. Where the one it
  speaks of has something else in the way it is that word (Restack, Draft), and while it merges how far that is
  (`2 of 3`). Its tooltip and a screen reader say it in full, with the one that waits for you ("#2 is ready to
  merge").
- **A draft says draft**, also to whoever was asked to review it. One that is out of date says that beside it.
  **Mark as ready** stays its main action, and the push the second where it has commits to push. It is
  never one to merge, in a stack either.
- The title and description taken from commits say so until somebody writes them.
- A branch checked out with uncommitted changes shows them as work of its own, never inside the pull
  request's diff.
- A pull request of mine that is ahead of the host is read as it will be once pushed, with what the host
  has not got marked.

## When the app must ask

- **Rewriting follows a press, never a timer.** A refresh never rewrites a commit. It does
  write: my pull request goes where its merged parent went, and local branches that trunk holds are deleted.
  Moving somebody else's, or closing one, it offers once, with a button (`stacking-model.md` 32).
- A write of several steps shows its plan first, read without writing, with the reason it would refuse.
  Running, the same steps show what happened.
- **A plan runs as it was shown.** It holds the branches it was read from (`Plan.pin`). If one of them moved
  before the press, here or on origin, nothing runs and the new plan is shown. A force-push never replaces
  a commit the plan did not name.
- Deleting a branch that is not merged names the commits it would lose. A worktree with uncommitted work is
  kept and named.
- A merge shows what lands, the message that is sent, and what follows: retargets, deletes, restacks. The deletes are one
  tick with the names, and what follows with it on or off is read before it is pressed, so it moves nothing. The
  worktrees of what merges have a second one, off at first. What stays is said right under the ticks.
- A stack write offers **Undo** where it can put everything back. Its toast loses it once a later step makes it not fit.
  One that told the host what no push takes back, as a merge does, offers none, nor does the sync that follows it.
- A list is read more often than acted on. One stray press in it must not write to a remote. A button that
  comes up under a pointer already on its way is not pressed by that press.
- Nothing behind a dialog answers a press or a key. It opens with the keyboard in its first field, else on its main
  button unless that takes something away for good, and gives it back to what had it. A field nobody has to fill in does
  not come first (`answers()`).
- **Decline…** asks first, wherever it is pressed, and says whether the host can reopen it
  (`ProviderKind::after_decline`). It names each pull request that stands on it and where that goes, with one tick to
  leave them, off where one is somebody else's. Where one of mine lacks the newest commits, its button is **Restack…**
  instead, and the question comes back after it. The first of them opens in its place; with none the list does.
  Where there is a stack it also offers all of it, and its branches on origin go only on a tick. The card keeps
  its size and its buttons whatever is chosen, and what is ticked stands over what it changes. **Why (optional)** has
  the room that is left. It is one field for each that is declined and no step on the way: the keyboard opens on
  Cancel, not in it. What was typed stays until the decline went through.
- A button that shows Ctrl+Enter (`Button::sends`) is pressed by it from anywhere in its dialog.
- The click that closes a menu only closes it. A right-click may open the next menu in one go.
- A right-click on any text that can be selected offers Copy: of the selection, else of the paragraph under the
  pointer. A menu the place has stays, with Copy first where text is selected.
- A click on a field's label puts the caret in it. What was wrong with what it was given stands under it.
- ⌘W closes what lies on top (a card, a menu, Settings, History, a large artifact) as Escape does, and only then a
  tab or the window. A comment being written is part of its page.
- A box between two lines of code has as much free over it as under it, however high what is in it is.
- Escape in a field closes the list or the menu that hangs from it, then leaves the field, and with it the dialog.
- Enter answers once for each time it goes down. Only a line break and the next match of Find repeat.
- Opening Settings asks a host nothing: what was added shows at once, from this machine. A host's repositories
  are searched only on a press, one page, never read whole.
- A short repository name is taken only when every host gave its whole answer and one repository has it.
  Otherwise the candidates are shown and nothing is done.
- An offer that was hidden stays hidden until the branch's next commit.
- **Rename…** types the new name on the branch's row. One that cannot be stays there, with what is wrong with
  it. A branch only this clone has is renamed at once, with Undo. A pushed one shows the flow card first, since
  no host lets a pull request change its branch: an open one is replaced only on **Replace #N**, which says
  first what stays behind on it. If what the card was decided on changed by the time it runs (a commit, origin,
  the pull requests), the card comes back with the new plan instead. A run that stopped keeps the card's size and
  offers **Resume** where the plan's button stood, which plans again from where it stopped.

## Whom a push asks

- A local pull request shows whom its push asks, faint until then: the default reviewers of the host, or
  whoever somebody chose for it. Choosing is kept with its title and description, and goes with the push.
- The people asked are exactly the ones the plan of the push named (`Plan.asks`). Nothing looks them up after
  the yes. Where the choice changed since, or a pull request opens that the plan did not name, the push stops
  before it sends anything and the card comes back with the new plan. Where the host could not be read the
  card says so and nobody is asked. A push also prints whom it asked.
- Coming back to the default ones follows them again, as the host has them at the next plan.
- `default_reviewers` of a repository counts only where the host has none or will not say (`config.md`).
- Nobody is asked to review their own.
- Nobody hears of a draft before it is marked ready. Where the host holds it back by itself the reviewers go
  with the push; elsewhere (`ProviderKind::tells_on_drafts`) they are kept here, also one added with **+** on
  the open draft. **Mark ready** names them and asks exactly those. The faces stay faint until then.
- Only that press asks. One marked ready on the host's own page says they are not asked yet, and has a button
  that asks them.
- The pull request opens whatever the host says to the reviewers. Whoever it would not ask is named after the
  push, and can be asked with **+** once it is open.

## Sending a review

- A comment is posted alone or held for a review, and the button says which. What is held is marked
  pending and waits on this machine.
- Only a press on a button that says what it will send sends a review. Approve is one press when nothing
  waits; with held comments, a summary or a comment being written, it shows them first.
- **Submit review** is offered only while something waits to be sent. A verdict with words and nothing held back
  is in the page's menu: **Request changes…** and **Approve with a summary…**.
- Comments go first, the verdict last. What went is kept with a receipt, so a second press goes on and
  posts nothing twice. Where the host did not say whether it took a comment, look for it before sending
  again (`forge::post`, which nothing posts past).
- A verdict is for the commits that were read. New commits clear it, and the dialog says who pushed. Nothing goes, a
  comment neither, until one is chosen again. An Approve refused for them has the page read again, with what is new
  marked in the menu of commits and the reader's place kept.
- A held comment is carried to its line at the new head. Where that line has changed, nothing is sent until
  the writer picks new lines or discards it.
- A comment on several lines is about all that were picked. Where some were added and some removed, it is
  numbered on the side that has most of them (`InlineAnchor::over`).
- A comment on lines the host has not got is refused: not pushed yet.
- A draft is never sent with a review, and the writer is told that there are some.

## Whose words they are

- Drafts, held comments, their pictures and what has been seen belong to the account that wrote them.
  Whoever else signs in sees and sends none of them, and they are there again on the way back.
- While the host has not said whose a token is, what is written stays with the token.
- What is typed is never thrown away by Escape, a closed tab or a restart. Only Discard or Cancel does it.
- A title or description that could not be saved opens again as it was typed, or waits for its page and says so.
- A new title or description of an open pull request waits here while its branch has commits that are not pushed,
  and every push from here takes it along (`review::words`). **Send now** sends it before them.
- It never goes over what somebody else wrote on the host since. Then both stay, and the person picks.
- Leaving the title's field sends nothing.
- A picture is uploaded when its comment is sent, before it. If it cannot be, nothing is sent. It is found by its
  name in the store, also after the clone moved. No text goes to the host with the path of a kept file: the last look is
  in `forge/cache.rs`. A path in code or plain words is the person's own.
- A picture written by its path on this computer goes the same way (`review::typed`): `/…`, `~/…`, `file://…`, and a
  relative path where a command runs and the file is there. Any other relative one stays, as on a host it may be a file
  of the repository. It goes up only from the checkout, the temporary folder or `/tmp`, and never from a quote, whose
  words are somebody else's: a path there that is no file here goes out as text, and one that is stops it. What is pasted, dropped or picked goes from anywhere. What the host has already in the text that is written over stops nothing.
- Only my own comments open for writing. A title and a description do on any open pull request, unless the host has said
  that I may not (`review::words::editable`). Where it has not said, it decides as they are written.
- On a teammate's branch new words wait only for commits on top of theirs, never for an older copy of it here.

## Reading

- Nothing that happens elsewhere replaces what is being read, moves the view or takes the keyboard. New
  commits are offered.
- A read that fails keeps what was on screen and says so. Old rows are never shown as new.
- A merged pull request shows its own change, as it did while it was open, whatever merged with it. Where nothing
  says which commits were its own, that is said.
- A repository without an origin is told so on its page, with **Add origin…**, and offers no push anywhere.
- The page of a declined pull request says so for as long as its branch is here, and the one on top of it names it.
  It says who declined it, and why where the host keeps that apart. Elsewhere why is a comment on the page.
- **In flight** is not every branch. What it leaves out is always reachable, and that list is read from git
  alone, so it answers offline.

## Escape

One press undoes one thing, the nearest first: a drag, which puts back what it changed, what is raised over the
page, the recording that was pressed last, the lines being chosen, selected text, the find bar, the lines picked
in the gutter, a file from outside the change, the editor, the page. A comment being written
folds to its draft. A file from outside the change closes, back to the file read before it, or to the page where
it brought the editor up. A file of the change stays open.

Whatever closes over the page gives the keyboard back to what had it, or to the window if that is gone.

A key, a menu item and a command act on what is seen. On the page of a pull request nothing changes its code,
which is out of sight there: what needs the code opens it at the right line, and the rest does nothing.

## The list's filter

A count beside a filter is of the rows already read. Where only the host knows, there is none.

It has one text form, GitHub's (`is:merged author:@me base:main words`), the same in the app and in
`murdock prs`. An empty answer names every narrowing that made it empty.
`#6` finds number 6 and nothing else, with its own title when it stands in a stack, and Enter opens it. A bare 6 may
stand in titles too, and the number comes first. Words are looked for in who opened it too,
but for what Bitbucket is asked: its search is of titles and branches.

## The list is home

The list of pull requests is the window's first page and the only place to start from. Nothing stands beside a
page that is open, and the list comes back as it was left: scrolled to the same place, under the same tab, search
and people, with the mark on the row that was opened.

- The list is of all repositories, of one connection, of one repository or of several. A click on a name in the row
  is only that one. With Cmd or Ctrl held it adds the name or takes it out, as its box in the menu does and
  Cmd/Ctrl-Enter on it. The click that chose a name alone, made again, is one step back: its connection, or all.
- There is no empty choice: the last one taken out is the same step back. Hiding a repository only takes it out.
- What is ticked is read once the hand rests (`place::RESTS`), and is chosen again at the next start.
- A row's card says what has no room on its line: its pull requests one by one, who said what, and the same task in
  other repositories. It comes up where the pointer rests, and on the row the keys are on with Space. It then goes
  along with the keys, and Escape or Space puts it away.
- What asks for a setup at the foot of the list has a way to what it does before the way to do it, and Back or
  Escape from there is the list again.
- Comments of mine that are not sent yet count among a row's comments, whose sign is then amber and says how many.
- A review is asked of a person until they answer, and again when the host asks again
  (`Reviewer::unanswered`, `hosts.md`).

## Long lists

A list with something below it shows a few rows, then how many more there are. A list that is cut says so. With no
more than three rows left out, all are shown (`change::left_out`).

- A group of the list ends in "View all N", which opens it alone in the list's place, with its search. Escape, the
  arrow and the mouse's back button give the list back where it stood. What is not shown is in every count and is
  found by a search.
- On a page the row that says how many stays where it is pressed, and what it hid comes under it. Every reviewer who
  asked for changes stands first, builds that passed are one row, and a thread shows its first comment and its last
  three answers.
- What is gone to, or being written in, is never hidden. "New" stands on the row that hides something new.
- A list that opens anew, by a tab, a filter or a search, opens at its top.

## One page up, one page back

The strip's arrow, and Escape once nothing is left to close, go one page up: from a commit to the pull request it was
opened from, from a pull request to the list, whatever it was opened from. The mouse's back button and two fingers to
the right on a trackpad retrace the person's steps, and Forward goes the same steps again.

- A commit says the path in the strip: repository › pull request › commit, and a tag's page repository › Tags ›
  tag. Each part before the last goes to its page. "Tags" is the whole list of them, and the arrow the list as it
  stood. A commit opened from a repository's page goes back to that page, whatever was open before it.
- The strip's stack arrows and their menu swap the pull request in place, which is no step: back is what was there
  before the first of them. A link and a row of the Stack card are steps.
- **Commits.** "5 commits" on a pull request's page opens the first of them, the oldest: its message and its diff. No
  page is only a list of them. "Commit 2 of 5 ▾" in the strip steps through them the same way, and is the one menu of
  them all, with **All changes** first. Over the code of the whole pull request the same menu stands under "All
  changes ▾". Choosing it goes to the pull request's own code, and is no new page on the way. The file that is read
  goes along. Commit 1 is the oldest in the window and on the command line. The phone lists the newest first.
  A commit's message stands over its code, and beside it on a page 1600 points wide or wider.
- What is not committed is in no diff and no commit: "2 uncommitted files" in the page's Code group leads to it.
- A file opened on a repository's page goes to that page, and the page to the list. The strip says repository › file.
- History and Settings give back what they were opened over, whichever way they are closed.
- The code is no page of the way: it is expanded from its page and has no arrow on it. Its collapse button, Escape
  and the mouse's back button lead onto that page, and no way comes to a page's code.
- The arrow's tooltip says where it goes: "Back to #1", "Back to the list".
- A swipe takes the page along with the fingers, over the one it goes back to. Not the code, Settings or an
  artifact that fills the page, nor anything a dialog or a menu is open on. What scrolls sideways under the
  pointer scrolls first, and a scroll never turns into a swipe. It follows the Mac's "Swipe between pages" and
  Reduce Motion. On Linux there is none: the system does not say when the fingers lift.
- The arrow leaves the page at once. Escape first closes what is open on it.

## A repository's page

Enter on a repository in the name box opens its page: its files at the left, its README, and at the right a few of
its pull requests and its tags, each group with the way to all of them in the list. Tab goes into the repository in the box: its
files by name, and last the search of every file, with how many lines have it. Backspace on the empty box goes out.

- It shows trunk as origin had it at the last fetch, never the working tree, and the line over the README says so:
  the branch, the commit, who made it and when. With no origin it is trunk here, and it says that. A fetch that
  moves trunk while the page is open has it read again.
- Only reading: no comment, no edit. A file opens on the page with what the code page has, and Ctrl+Shift+F
  searches every file of it. On this page the name box opens inside the repository.
- The way out of a file leaves the tree where it was, its open folders too. Only a file or a folder that was opened is
  brought in sight.
- "Clean up merged…" stands here beside the branches, where there is one to clean, and in the repository's own menu.
  Nowhere else, and with no number: how many go is for its window to say.
- In flight has the list's own order and words, with what waits for the person first. A group with none is not there.
- The README's harmless HTML is read as the Markdown it means (`core/src/artifact_files/tags.rs`): `details` stand open, and a
  tag the app does not know stays as written. A picture that is a file of the repository is read from the same commit, and
  is as wide as the README asks, never wider than it is. A link that leads nowhere in the app is only its words.
- With no README the pull requests merged last stand in its place.
- Nothing of it is read before it is opened, and only the merged ones are asked of the host. The tags are as the clone
  has them: their own list asks for newer ones. Where the host does not answer, the page says so.

`murdock browse trunk` says the same in a terminal, and `murdock open trunk [PATH[:LINE]]` opens the page.

## Find

Ctrl+F searches what is in front: on the list its rows, on a pull request its code, from every place of the page.
Where the code is not on the page it opens the code with the search ready. No key does nothing: where there is
nothing to search, the app says so.

A search stands on its match until the person moves it, however the code is laid out anew meanwhile. Where that text
is gone it stands on the next one, and the page does not scroll to it. What it counts is marked, in comments too.

## A line of many megabytes

Of a line longer than 10,000 characters no more is drawn or searched. The line and the search say so, and the line has
buttons that copy all of it and open the file in the editor. A copy of what is selected goes past what is shown only
where the line was taken from its first letter, or the selection goes on into the next one.

## A refresh

One refresh, pressed or by itself, says what a `git fetch` would: origin is asked once, for the branches here, what
they sit on and trunk, and the rows are read after its answer. Where it takes more than a second longer than the host,
the rows come without it and are read again once it answers. A list just opened waits for nothing.

With a page in front a refresh reads that page, and of the list only the rows of its repository, which the page's
stack is read from. A refresh offered where a read failed reads the whole list too. Of a pull request it reads the
pull request, its comments, its checks and its builds. Builds that could not be read stand
as they were. What is shown once it is done is no older than the last press: what was on its way by then is read once
more after it came, however often it was pressed.

One that a person pressed is said by the stroke at the window's top edge (`app/reload.rs`), until all it asked for has
come. What the window reads by itself is not shown, and History's arc is for writes alone.

## A page read again

A push, a comment or the timer has a page read again. What the person set on it stays, and goes only with what it was
on: a tab with its file, the lines shown around a hunk with that hunk. A renamed file is the file it was. The line at
the top of the screen stays there, or the box being written in where that is on the screen.

All of it is of one commit: a file opened from outside the change and the list of the whole repository are read again
with the diff. A file that is taken out of the change keeps its tab, as one from outside it, and one that is gone from
the repository says so there. One whose tab was closed is read when the tab is brought back.

A box to write in stands on the line it was opened on, with words or without, and closes when that line is gone: words
are kept, and no comment goes to another line.

## Tags

A tag is a name for one commit. What it means is never guessed: `prod`, `v1.4.0-rc1` and `before-redis` stand in one
list alike, the newest first. The list is under **More**; a tag has a page.

- The tags are origin's as they stand now, one it moved included, with those only here. They are read when the list, a
  tag's page or the page of a merged pull request is opened, and never for a refresh. Origin's are kept under refs of
  our own (`refs/murdock-tags/`): `refs/tags/` is the person's, and nothing of theirs is written or moved.
- A commit is said to have come in with a pull request only where that is certain: the host says it landed as this
  commit, or the merge brought it. Where it is not certain there is none, never a wrong one.
- What is different from another tag or branch is what this one has and the other has not: the pull requests, then the
  commits that came in with none. A pull request that is not whole in it says "in part". What the other has more is
  counted in one line.
- It is compared by itself with the nearest tag behind it whose name has the same letters, digits aside, else with the
  nearest one behind it, else with none.
- What the host says merged is asked back as far as one long look goes (1,000). Where commits are older, that is said.
- The page of a merged pull request names the tags it is in, the oldest first. Where they do not all fit it shows the
  first three and the last two, since a tag that is moved along stands late.

## Related across repositories

Two changes are related by a task key in a title or a branch name. A key in a description relates nothing.

## Toasts

A press always gets an answer. Where the screen does not show it by itself, a few words do, for three seconds
("Copied the branch"). Progress, and what the app did by itself, is in **History** only.

A failure is told once, where the person is looking: on the card of the write that failed, else on the
page that shows it, else as a toast. History keeps all of them. A read nobody pressed never interrupts. The
second line is the error's own words, or plainer ones for what a person cannot read (`core/notice.rs`).

An error, a question, and a warning with a way on stay until dismissed, or until the button can do nothing more. An
Undo of what was done stays five seconds, as long as a deleted comment waits, and eight on a warning. A title or
description that was typed and not saved waits with its Undo for good. The rest goes by itself sooner, a merge after
six. Only the newest step in a repository offers Undo (owner, 2027-01-02): a later one takes the button off the older
notice, which goes as one without. What a person wrote keeps its own, as it has no other way back. Every clock waits
while the pointer or the keyboard is in the toasts or the window is behind. Toasts stand over menus and beside the
card of a write, or under it where there is no room: never over its buttons. A press in one closes nothing under it.
One is seen, the newest. An error stays in the corner until somebody was in the toasts, and a later answer is seen
over it for its time. "2 more" over it says how many wait, with a red dot where one of them is an error. The pointer
or the keyboard in them shows them all. How they behave is `crates/desktop/kit/src/toast.rs`.

No toast and no card shows git's own output: a few words say what happened (`core/notice.rs`). The whole of it is in
History, in **Show git commands** and in what the copy button takes.

The page a merge was pressed on stays open and says that it merged (owner, 2026-12-28).
A merge is told in one toast, the sync after it included, or in its own window where that is up. What merged is first ("Merged #7. Stopped at #8"), then why
it stopped, by the name of who pushed, then where the checkout went if its branch was deleted. It stands for six seconds.
What a merge leaves here is no failure: one plain sentence each, never red, with **Clean up** where a sync would take it.

A merge that stopped or failed comes up over no page by itself. **Open** on its toast, in History and on the page's own line
goes to the pull request it was started on, with its window up, until it is tried again or the app quits (owner, 2026-12-30).

A title starts with what was done ("Pulled export-2"). A name in front of it stays as it is spelled.

A warning before something is lost stays for as long as it counts, and never covers the button it speaks of.

**The dot on History** is red for a failure and grey for a question, and goes when History is opened. The line
there keeps its button. Work that takes more than a second turns a small arc on the icon, which says what runs
under the pointer and on a press. A commit has no History icon: it shows on the next page up.

## Offline

The first read that cannot reach any host says so once, and the failures after it are folded in. While the list
says that a host cannot be reached, work nobody asked for raises no toast and no dot. A write
that was pressed still gets its own error. Once a host answers, what is on screen is read again.

- The list and the pages are the last ones read, and say how old they are (`core/forge/kept.rs`).
- A pull request never opened before shows what the list knows of it, says that the rest was never read, and fills in
  once the host answers.
- A command that only reads prints what was read last, and says its age and why on stderr. It exits 0
  (`git_alone`, `core/session/reads.rs`). One that writes, or decides by the host's answer, fails.
- A pushed branch that no pull request is known of is **Not known**, also where no connection reads the repository:
  it is offered no push, and nothing is said not to need you.
- A press on what is that old asks the host first whether it still stands (`Session::still_as_read`). With no answer,
  or where it changed, nothing is written. A new comment is sent as it is, or stays in its box.

## An expired token

`core/forge/expiry.rs`, with `permissions.md`.

- A refused action leaves the connection usable. A 401 on a write needs a fresh 401 on the account. A 403
  belongs to its action and repository, for an hour; a merge's counts only where the host spoke of the
  token. A rate limit expires nothing.
- A refused token, or one that may not read pull requests, expires the connection: no call is made through
  it, by any process and after a restart too, until a token passes the check or the person presses
  Try again.
- It is told once, and stays findable with the one thing that fixes it. Lists go on as "Offline" says.
- `git fetch` still runs: it never uses Murdock's token.

## A repository's own connection

`Config::binding`; the law is `core/tests/oracle_config_binding.rs`.

- A repository is read through the connection it is bound to and no other. One that is signed out, gone or
  on another host, or several that could each read it, is said once over the list, with **Sign in** or
  **Choose**, and the repository shows its local branches. Nothing is asked of a host for it.
- Settings lists every connection set up, a signed-out one as that; opening it signs it in again with its
  own settings and repositories.
- No write moves a repository to another account without the person choosing it
  (`core/tests/oracle_config_writers.rs`).
- A failure of one repository's read, such as a 404, names the repository, not its connection.


## T3 Code

A comment, a failed build or a conflict can be handed to the T3 Code thread that built the branch. The app
starts no agent itself. A comment can be wrong, so its thread first says whether it is right, and changes nothing
before a yes. A failed build or a conflict is fixed at once. A thread commits and **never pushes**.
People answer people: nothing here asks an agent for a reply. `[t3] enabled = false` hides all of it (`config.md`).

**Resolve in T3** is a button on a pull request that conflicts with its destination, shown when a thread built
the branch. It sends the conflict to that thread and waits for its turn to end (`murdock t3 resolve TARGET`).
The thread says in its reply how it resolved each file, or why it gave up, and the command prints the reply. It
succeeds when the branch holds the destination's tip, and fails with the reason when it does not.

### Which thread built a change

A thread built a branch when it committed on it in its own worktree, while it had the worktree. Each commit is
read from the worktree's reflog with its time, so every branch of a stack one thread built is the thread's, also
after it moved on, and a worktree a later thread took over gives each commit to whichever had it then. It also
built a branch `murdock track` ran on inside it (`T3CODE_THREAD_ID`), which outlives the worktree. A subagent
working in its parent's worktree counts as the parent, for commits and `track` alike; one in a worktree of its
own is its own thread. The branch T3 recorded for a thread and the one its worktree has checked out now are the
thread's too. Checking a branch out, fast-forwarding, resetting or rebasing it is not building it
(`t3::Threads`, the law in `core/tests/oracle_t3_threads.rs`).

A branch several threads built shows each on its page and in its row's menu: first those that committed on it
(or tracked it), the last to do so first, then those that only have it as their branch, by when T3 last saw them
busy. What is handed to "the thread that built it" goes to the first.

A thread's link is written as T3 Code writes it, both ids escaped (`t3::link`). T3 opens a subagent's and a settled
thread by it, and shows its start page for an archived one.

## Finished branches

Cleaning up is asked for with the list of what goes. A branch or worktree with work in it is kept.
Its window says first that only this computer changes, then how many go and where their work is, then how many stay
and why. Under that is each branch by why it may go, the newest first, with a tick of its own and one for its group; what
is not plainly merged, or is open in a worktree, starts without. A search shows fewer and changes no tick. The button counts what is ticked. Enter
presses nothing here, and Escape shows all again and then closes it.

## Disabled only with a reason

A control is off only when it is certain that it cannot work, and says why. What has not been tried stays
on. A missing feature of a host is absent, not off (`permissions.md`).

A window that is read after it opens, as those of a merge, a plan and a decline, has its size and its buttons in their
place from its first frame: what comes later fills room that was kept for it, and more than that scrolls.
No line of a plan is cut in half before somebody scrolls: one that does not fit whole is not seen (`scroll::whole`).
While work runs its window says one line, and all that git and the host did is behind **Show git commands**.

In a merge card the reason stands beside the button (`Dialog::why`), in the words of the page's line under the
title. A conflict is one of them, and the card then offers Restack. Merge on one up a stack where stack merges are
not set up opens their setup, which says why it came and what is in the way of that pull request.

## A recording

A press plays it where it stands, where the artifacts panel shows it large, and never two at once. It ends with
the page it was started on, and pauses once it is not drawn: scrolled away, or in another file or pane. One in a
comment plays there, on the page and beside the code, and a poster that leads to a recording is that recording.
Where a name does not say what a file is, its first bytes do, once it was read for showing it. The picture is ours and the sound is
not played: where the file has some, the button for the system's player reads "Play with sound". `ffmpeg` and
`ffprobe` read it (`desktop/src/app/player.rs`) and are not shipped with the app. Without them, and for a file
they cannot read, the system's player opens the recording and a toast says why. "Open" in the player does
the same on request.

**The size is ours, never the file's.** `ffprobe` is asked for the shape first. A recording of more than
8192 × 4320 pixels is not decoded. Any other is scaled into 1920 × 1920, and exactly that many bytes are
read for a frame, whatever the file turns into on the way. One guard holds the process: it ends with the player,
the page, the window and the app.

**`ffmpeg` may hold 768 MB.** A file of 49 kB can have it keep 16 frames in full colour, which took 1.1 GB, also for
the still that is cut without a press. Ordinary 8K takes 650 MB. The kernel keeps the limit on Linux, and ends
`ffmpeg` when the app is killed. Past the limit it gives up, and the recording opens in the system's player with the
reason. A Mac keeps no such limit: there a recording of more than 6016 × 3384 pixels is not decoded, a file made for
it can still take about 2.4 GB, and a killed app's `ffmpeg` ends at the next frame it writes.

**A recording that lost its rest says so.** The frames that came are played. Where more than a quarter of the
picture's named length is missing after them and `ffmpeg` reported an error, it opens in the system's player, and
the toast says how much was read. How `ffmpeg` exits does not count: it can end well on half a file.

## A picture that moves

A GIF or an animated WebP plays by itself wherever a picture is drawn (`pictures::img`), at the times and as often as
its file says. A small one that leads to the large one, and a face, stand still (`pictures::still`). It plays only on
the screen, under no dialog, in the window in front; elsewhere it asks for no frame. Where the system reduces motion it
stands still until it is pressed, and the next press opens it.

**No sound and no player**: it is unpacked in the app (`reel.rs`, `crates/frames`), two frames ahead and never all of it, and
all of them together on one core. One of more than 3840 × 2160 pixels stands still, and a press opens it in the
system's viewer and says why. Those that play may hold 288 MB together; past that the next one stands still. A file
that is cut off or broken shows its first frame.

## A link opens a change

`murdock://diff/<absolute path>[:<line>][?base=<branch>]` opens the change of the branch checked out at that
path. The innermost checkout wins. A pull request's own destination wins over `base`. A path the change does
not touch opens the change and says so. A link that opens nothing says which reason it is.
`murdock open [PATH[:LINE]] [BASE]` makes one.
`murdock://pr/<host>/<workspace>/<repository>/<number>` opens a pull request and `…/<repository>:<branch>` a local one,
or its pull request once it is pushed; `murdock link` prints them. A repository without an origin is `pr/local/<its git
folder>:<branch>` and opens only on its computer.
`murdock link --web` prints the same as `/open#pr/…` on the site, for chats that open only web links, and the app's menus
copy that one ("Copy the link" of a pull request on a host copies the host's address). The page hands
it to the app and refuses every link that is not of a pull request; what follows the `#` never reaches the site. `murdock open`,
the key that opens a copied link and the palette take either form. A repository that is not on the list is offered in Settings, never added. `murdock://settings/<name>` names a section.
`murdock://trunk/<absolute path>[?file=<path>[:<line>]]` opens the page of the repository checked out
there, or a file of it on trunk. **A link only opens:** `#artifact=N` one kept here, `#artifact=NAME` one on the pull request. None writes anything. A link shows something at once, and leaves a comment being written as its draft.

## Shortcuts

Every key is in the table of `crates/desktop/src/keys.rs`, for a Mac and for Linux, and what says one (the sheet on `?`,
a tooltip, a Mac's menu bar, the table below) reads it there. `keys/laws.rs` holds the two on either system: no act on a
key the system or a text field keeps, no two on one, and each to be typed on the common keyboards. Of two that share a key
the nearer one hears it: a recording over its page, a page over what holds everywhere. On Linux nothing is on Super, which
the desktop keeps.

Every shortcut but `send` can be rebound by name in `[keys]`. What cannot be done as written (two acts on one key, a key or a
name that is none, `back` on a key that types) is said as the window opens, on the sheet and by `murdock doctor`. A bare
letter, one set in `[keys]` too, works only while no text field has the keyboard; that condition is stated as what holds, never as a
list of panels. No action is reachable only by a key that some keyboards lack.

**Tab** goes to the next button or field in the order they are read, and Shift+Tab back; a ring shows where. Enter
presses the button as it goes down and Space as it is let go, and held they press once. The arrows give the keys
back to the page. A press with the mouse never takes the keyboard to a button. Over code Tab goes to the file
tree, from there to the code and back, and Shift+Tab to the file tabs, then to Changes and Files, then to the
buttons of the page; Tab from Changes and Files goes into the tree. On a commit's page the keys read its text
until Tab or a press puts them in the tree: the message first and then the code, side by side too. A key that
opens a menu of commits or files leaves the keyboard on what it was opened by, and Tab out of a menu chooses
nothing and goes on from there. In the code a ring shows the
line the keys are on, and `c` comments on it. On a page the keys for files and hunks open the code. What closes,
is sent or is gone back from leaves the keyboard where it was.

| name | does | Mac | Linux |
|---|---|---|---|
| `down` | Next row, or a few lines down the page or the code | `j  ↓` | `j  ↓` |
| `up` | Previous row, or a few lines up | `k  ↑` | `k  ↑` |
| `first` | First row, or the top of the page or the code | `Home  ⌘↑` | `Home` |
| `last` | Last row, or the end of the page or the code | `End  ⌘↓` | `End` |
| `page-down` | A page down the rows, the text or the code | `PgDn` | `PgDn` |
| `page-up` | A page up the rows, the text or the code | `PgUp` | `PgUp` |
| `open` | Open what is selected; in the file tree fold the folder, or go into the file's code | `↵` | `Enter` |
| `look` | What the row in the list leaves out, or put it away | `Space` | `Space` |
| `back` | Back | `Esc` | `Esc` |
| `fold-folder` | Fold a folder of the file tree or go to the one it is in, or go to the tab before | `←` | `←` |
| `open-folder` | Open a folder of the file tree, go into it or into the file's code, or go to the next tab | `→` | `→` |
| `repository-before` | The list of the repository before, in the row over it | `←` | `←` |
| `repository-after` | The list of the next repository | `→` | `→` |
| `refresh` | Ask the host again | `⌘R` | `Ctrl+R` |
| `open-link` | Open the link on the clipboard | `⌘V` | `Ctrl+V` |
| `palette` | Find a repository, pull request or branch | `⇧⌘O  ⌘K  ⌘P` | `Ctrl+Shift+O  Ctrl+K  Ctrl+P` |
| `reopen-tab` | Reopen the tab closed last; again for the one before | `⇧⌘T` | `Ctrl+Shift+T` |
| `go-back` | Back a page in the tab | `⌥←  ⌘[` | `Alt+←  Ctrl+[` |
| `go-forward` | Forward a page in the tab | `⌥→  ⌘]` | `Alt+→  Ctrl+]` |
| `go-to-tab` | The list, a tab by its place, or by the ninth key the last tab | `⌘1 … ⌘9` | `Ctrl+1 … Ctrl+9` |
| `close-tab` | Close the tab, or the window | `⌘W` | `Ctrl+W` |
| `settings` | Settings | `⌘,` | `Ctrl+,` |
| `quit` | Quit | `⌘Q` | `Ctrl+Q` |
| `hide` | Hide the window | `⌘H` |  |
| `hide-others` | Hide every other app | `⌥⌘H` |  |
| `minimize` | Put the window in the Dock | `⌘M` |  |
| `window-full-screen` | The window over the whole screen, or back | `⌃⌘F` |  |
| `copy` | Copy what is selected | `⌘C` | `Ctrl+C` |
| `send` | Send what is written, or press a dialog's button | `⌘↵` | `Ctrl+Enter` |
| `select-all` | Select the whole file's code | `⌘A` | `Ctrl+A` |
| `keys` | This sheet | `?` | `?` |
| `search` | Search Settings, or filter the list | `/` | `/` |
| `read-on` | On through the text, a page at a time | `Space` | `Space` |
| `read-back` | Back up the text | `⇧Space` | `Shift+Space` |
| `next-file` | Next file of the change. On its page: open the code | `]  l` | `]  l` |
| `prev-file` | Previous file | `[  h` | `[  h` |
| `next-hunk` | Next hunk | `n` | `n` |
| `prev-hunk` | Previous hunk | `p` | `p` |
| `next-line` | Next line of the code | `↓` | `↓` |
| `prev-line` | Previous line | `↑` | `↑` |
| `pick-down` | Pick the lines from here down | `⇧↓` | `Shift+↓` |
| `pick-up` | Pick them upwards | `⇧↑` | `Shift+↑` |
| `comment` | Comment on the line, on the picked ones, or on the change | `c` | `c` |
| `next-thread` | Next thread | `⇧N` | `Shift+N` |
| `prev-thread` | Previous thread | `⇧P` | `Shift+P` |
| `stack-help` | Show stack merge help. Enter opens the guide | `i` | `i` |
| `focus-pane` | The file tree, then the code and back; elsewhere the next button or field | `⇥` | `Tab` |
| `focus-tabs` | The file tabs, where Space takes one to move it, then Changes and Files, then the button before | `⇧⇥` | `Shift+Tab` |
| `strike` | Strike out the picked or selected lines, or put them back | `⌫  ⌦` | `Backspace  Del` |
| `undo-strike` | Take back the last strike | `⌘Z` | `Ctrl+Z` |
| `redo-strike` | Strike it out again | `⇧⌘Z` | `Ctrl+Shift+Z  Ctrl+Y` |
| `artifacts` | Open or close the artifacts beside a pull request | `a` | `a` |
| `zoom-in` | Zoom in on the artifact in front | `⌘=  ⌘+` | `Ctrl+=  Ctrl++` |
| `zoom-out` | Zoom out | `⌘-` | `Ctrl+-` |
| `zoom-fit` | Back to its first size | `⌘0` | `Ctrl+0` |
| `expand-below` | Expand context under the hunk in view | `e` | `e` |
| `expand-above` | Expand context over it | `⇧E` | `Shift+E` |
| `expand-file` | Show the whole file | `⇧X` | `Shift+X` |
| `file-menu` | What can be done with the file the tree or the tabs are on | `⇧F10` | `Shift+F10  Menu` |
| `find` | Find in the file showing, search Settings, or filter the list | `⌘F` | `Ctrl+F` |
| `search-files` | Search every file of the change's checkout | `⇧⌘F` | `Ctrl+Shift+F` |
| `find-next` | Next match | `⌘G` | `Ctrl+G` |
| `find-prev` | Previous match | `⇧⌘G` | `Ctrl+Shift+G` |
| `find-case` | Find: match case | `⌥⌘C` | `Alt+C` |
| `find-word` | Find: whole word | `⌥⌘W` | `Alt+W` |
| `find-regex` | Find: regular expression | `⌥⌘R` | `Alt+R` |
| `next-tab` | Previously opened file | `⌃⇥` | `Ctrl+Tab` |
| `prev-tab` | Back the other way through opened files | `⌃⇧⇥` | `Ctrl+Shift+Tab` |
| `play-pause` | Play or pause the recording | `Space` | `Space` |
| `seek-back` | A second back, or the artifact before | `←` | `←` |
| `seek-forward` | A second on, or the next artifact | `→` | `→` |
| `to-start` | Back to the start | `Home` | `Home` |
| `speed` | Play at 1×, 1.5× or 2× | `s` | `s` |
| `full-screen` | Full screen, or out of it | `f` | `f` |
| `copy-frame` | Copy the frame showing, to paste into the pull request | `c` | `c` |

## Vocabulary

| Word | Means |
|---|---|
| local PR | a pull request the host has not seen. Never "draft" |
| draft | the host's own not-ready flag |
| Push | the first push of a local PR opens it. Never "Submit". Its button spins for its own push alone, and says "Waiting" while another write of the repository runs before it |
| Force push | a push that replaces what origin holds. Always said where it applies |
| Restack | rebase onto the parent and push |
| Hide / Untrack / Delete branch | put an offer away / forget the local PR and keep the branch / remove the branch |
| new commits | "main has 3 new commits": trunk has what the branch has not. The phone's chip says outdated, as does a comment whose line is gone |
| Clean up after merge | what follows a merge here: drop what merged, retarget and restack the rest. `sync` in the CLI |
| ~~Sync~~ | never in the window: say what moves |
| review | what may be wrong with a change |

The CLI keeps the plumbing names (`track`, `restack`, `sync`) for scripts.

## Trying it on the fake host

`MURDOCK_FAKE_FAIL="call[:nth]=message;…"` makes calls fail (a message that opens with a status is that
status, `timeout` is no answer, `offline` no network). `MURDOCK_FAKE_SAYS="Carla@src/cache.rs:14=Why?"` adds a comment from the
second read on. `MURDOCK_FAKE_SEED=FILE.json` adds pull requests and comments, and
`MURDOCK_FAKE_WRITES=FILE` notes each write. `MURDOCK_FAKE_UNBUILT="1,3"` leaves the newest commits of #1 and #3 without a build. `MURDOCK_FAKE_REVIEWERS="Carla Mendes,Someone Gone"` sets the
default reviewers (a name it has no member for is somebody who left). What is written to the host lasts one process, or with
`MURDOCK_FAKE_KEEP=FILE` as long as the file, which a home of `scripts/sandbox.sh` has.

`MURDOCK_FAKE_TEAM=FILE.json` is a host with many repositories, each with pull requests of its own, and the only one that starts
the first run. `scripts/first-run-world.py DIR` makes one with a home around it. The file is read again at each call, so an edit is
what the host does next: `"away": true` is no network, and `"fail"`, on the team (`search`, `find`, `lately`, `probe`) or on a
repository, is what `MURDOCK_FAKE_FAIL` takes, `slow SECONDS` included.
