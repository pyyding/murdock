# Oracle tests

An **oracle** is the rule that judges a result, kept apart from what picks the inputs: a law
Murdock promises, a reference written from the decision that made the promise (not from the
code), and generated inputs that drive the production function until the two disagree. The
practice is TanStack DB's (`docs/contributing/oracle-rubric.md` in TanStack/db); here it runs on
`proptest`, which is what `fast-check` is there: generated cases, shrinking to the smallest
input that still fails, and a committed replay file.

This page is where oracles meet decisions. A decision stays where it was made, such as
`stacking-model.md` decision 21, and a law cites it. What an
oracle *finds* that no decision answers is written here under **Open**, with the smallest case,
until someone decides; the decision then goes into the document it belongs to, the law's
`#[ignore]` comes off, and the entry here is struck to one line saying where it went.

## Writing one

- One file per law, `crates/<crate>/tests/oracle_<area>_<what>.rs`, laws only: no ordinary
  unit test in it beyond the one that proves the reference can fail. Shared machinery is
  `tests/oracle/mod.rs` and registers nothing.
- The file opens with the law card:

  ```text
  Law:              (the first line: what is promised)
  Source:           the decision(s) it comes from, by document and number or date
  Domain:           which inputs the law covers, and which it holds apart
  Reference:        the model, and that it was written from the source
  Production path:  the function judged, and where the app calls it
  Prove it rejects: the test that breaks one answer each way
  ```

- The generator reaches the rare shapes on purpose — a parent that is not a row, a cycle, a
  merged or base parent — weighted so 2048 cases hit each many times.
- A law the code does not yet keep is `#[ignore = "docs/oracle.md, Open: TITLE"]`, with the title of its
  entry, never deleted and never bent to match the code. `scripts/run-tests.py` fails
  for a test its program left out that names no entry, however it was switched off, and
  `scripts/test_open_laws.py` for an entry that names a test that runs.

## The gap check

`cargo mutants -p murdock-core --file <file> --re '<fn>' -- --test oracle_<name>` makes small
changes to a copy of the code (`<` for `<=`, a guard set to `false`) and lists each one no law
notices. A missed mutant is a law to add, a limit to write down, or a change that behaves the
same. `skills/murdock-oracles-explore` is the whole loop: probe, propose, build, gap check.

## Running

`just test --test 'oracle_*'` runs every law at 2048 cases; `scripts/check.sh`
runs them with the rest, and the laws of a file the change touches up to ten times, so one that holds
by chance fails there. `MURDOCK_CASES=50000` is a long campaign, of which a slow law takes its part
and one with a number of its own keeps that (`PROPTEST_CASES` gives both all 50000); `-- --ignored` runs the open ones. A failure prints the shrunk
input, and proptest writes its seed to
`<file>.proptest-regressions` beside the test: commit that file, so the case replays first on
every run from then on.

## Other people and clutter

`core/tests/world/` is what the laws of a clean-up share: origin, my clone, the host, and a *cast* that each case
draws beside the law's own shape. Somebody pushes, takes a commit off, deletes, retargets, declines, commits in a
worktree, or merges on the host's page (over a commit never fetched here, after mine was pushed away, a stack from the
top, or one that is then taken off again): before the plan, before the press, in the middle of it, or after. Files, worktrees, old branches and
a half-done rebase lie about. It is quiet in a quarter of the cases. The law holds what it says for the branches
nobody touched, and the judges of `world/judge.rs` hold the rest. *Others*: no commit leaves origin, comes back to origin,
or leaves or comes back here, unless what the person saw first named it, and what a refused operation wrote is nothing;
`world/history.rs` reads both sides before and after each thing anybody does, so it knows whose a change is. A clean-up
asks nothing, so its report is what names. But a commit that is on no branch at the end, here or on origin, is a fault
whoever took it off elsewhere and whatever the report says: only the plan excuses that, or a person who dropped it
here. *Pull requests* (`world/pulls.rs`): none of somebody
else's is closed, pointed elsewhere or pushed over unless the plan named its number; none is closed whose target or
commits somebody changed since the plan, or whose words another in its place lacks; and nobody's newer target, draft or
words are written over. Somebody who acts as the host answers that very write, or as the push begins, is past the last
read: that is no fault. Nor is it one to move what the host itself took along as the branch under it merged and went: nobody
chose that place (`stacking-model.md` 5). *Said*: no words of git, each thing that stays said once and with a step, a second clean-up quiet, and the step a
line names clears it: the judge does it. The clutter is as it lay.

`world/operation.rs` is the one table of operations, each with the functions that do it. A new operation is a line there
and a driver in `oracle_stack_others.rs`, a new function a name in its line and an arm of that driver: without the name
`git_door` fails, and a function that does nothing in a quiet run, or has no arm, fails too.

What a check of that law finds every time are its fixed cases: the 32 ways to push over what a teammate did, one for
each bug that was put in on purpose, and what it found before. The rest is by chance, as a check draws 192 cases, and
twice as many for a change to the law itself: a bug that shows in one case of a hundred is found by 85 checks of 100,
one in a thousand by 17. An operation that writes to a pull request is drawn three times as often as one that does not,
and half of the time somebody is at that very pull request before the write (`cast::at_it`). Each of the seven bugs put in there on
2026-12-31 was found by 87 to 99 checks of 100, by its cases in a minute's campaign. A push is held beside it by `oracle_stack_exact`, and so is a restack over commits that are not
here, which loses nothing by itself.

`just others 10m` draws for that long outside the check, counts what it finds by kind and gives a seed line for each; with
`keep` those go into the law's `.proptest-regressions`. A case that has not ended half a minute after the time is up is
counted as one that never ends. A press takes the cast through `world/press.rs`: the plan writes nothing, a merge calls
merged what the host merged, and a clean-up follows, which the judges take with it.

## Laws

A law is the card its file opens with: `rg -A8 '^//! Law:' crates` lists them. Here stands what no card says whole, and
the laws that live beside their code.

| Law | File | Source | Domain held apart |
|---|---|---|---|
| Whatever is kept of what git said, in a look or until a ref moves, is what git says now, in each checkout, whoever changed something; in a look it is this app that does | `core/src/git/look.rs` | `robustness.md` C2 | what somebody else changes during a look, which is seen after it; a shallow clone (a case in `git/mod.rs`) |
| An artifact's page goes the first way that takes it, in one order: the adapter's `attach`, its `put`, then Downloads only where the connection uses it, so at most one place holds it; a refusal of the file passes it on, any other failure stops and nothing later is tried; when none takes it the refusal is about the file, so the comment is text | `core/tests/oracle_artifact_attach.rs` | decided 2026-12-18 | the adapter's transport; the host's Downloads call |
| On Bitbucket a picture or a page is in one place or in none: a connection's own place first, and a failure there sends it nowhere else; the repository's own Downloads, and no other's, where nothing else is named; off sends nothing there; what the app said beforehand is what happens, and looking writes nothing | `core/tests/files_by_default.rs` | decided 2026-12-26 | the adapter's program; the fake host, on the Free plan and with a token that lacks the scope too |
| An artifact's page among a pull request's attachments: once a step on an artifact has answered, my attachments for it are the page its comment names or none, with what earlier failed steps left gone too; a step that failed early, was made as the wrong account, or had its comment refused leaves nothing new; an edit that landed with its answer lost has answered; no comment names a page that is gone, but for a removal that failed half way, which a second one finishes; the attachments of others and of no known uploader, and the description, stay; a page is read as its author attached it, whoever put other bytes under its name; no token or link to one is sent or said | `core/tests/oracle_artifact_attached.rs` | decided 2026-12-18 | the adapter's own requests (the extension's tests); two sessions at once |
| A new title or description waits while the branch has commits that are not pushed, unless it was to go now; a push of the app's takes it along and names it as a step, one of plain git does not; it goes only over the text it was written on, and what waits is on the host, or here, until somebody throws it away | `core/tests/oracle_waiting_text.rs` | the owner's yes to #61, 2026-12-29 | who changed the host's text; a merge that runs |
| A description's media take one route: only the branch's own artifacts go up, never another branch's or a private review's; what the description held before stays byte for byte; an upload failing at file k writes nothing, reports 1 to k-1, notes none as in the description, and the retry sends only k onwards; a dropped recording goes up on save like a picture | `core/tests/oracle_artifact_route.rs` | review r2 of inline media, 2026-12-17 | the window's splice (`markdown::put_chunks`); the host's own markdown |
| Setting a picture's caption writes the form its host shows (Bitbucket's `data-caption` with `&amp;`-style entities, or the line under it, also after GitLab's `{width=}` and for `<img>`), takes any title away, and reads back as given, with every address and every other caption kept; a picture among words takes none; taking it away gives back the text byte for byte; a caption already there, set back, gives back the text; a caption line is a paragraph of its own; moving captions to another host's form keeps each caption's markdown, drops Bitbucket's block outside Bitbucket, and goes back again unchanged; editing other text or moving the picture keeps its caption; core, desktop and phone read `testdata/captions/corpus.json` alike | `core/tests/oracle_artifact_caption.rs` | decided 2026-12-17: captions on description media | how a host's page draws its form |
| A setting reads back without rewriting other settings. Two saves both land and a failed save leaves the file alone. | `core/tests/oracle_config_write.rs` | `config::edit_config`, `secrets::write_private` | writes through the app and CLI, no external editor racing them |
| A merge lands the target and its live ancestors, bottom first; the whole stack is what a merge of its top lands, with no base and no branch without a pull request on the way up | `core/tests/oracle_stack_chain.rs` | `stacking-model.md` 17, 20, 21; here, 2026-12-05 | — |
| A row is a base where another lands on it and it has more than `MAX_STACK_RUN` commits that no other branch has, also where trunk holds it already, unless it was tracked by hand and has one stacked on it, and nowhere else | `core/tests/oracle_stack_base.rs` | `stacking-model.md` 21 | branches git cannot read |
| After any order of acts with git, the command line and the host, the window's stacks are those of `stack`: the same branches over and under each branch of the record, and its page is in a stack exactly when the command says so | `core/tests/oracle_stack_shown.rs` | `stacking-model.md` 21; decided 2026-12-30 | a stack with a branch that is not here; a pull request that makes a circle with the record; a base the settings or the host name |
| A clone is in the list once, whatever its origin names and whichever of its worktrees is met | `core/src/session/tests.rs`, `a_clone_is_opened_once…` | here, 2026-12-14 | two entries of one host at one clone |
| A change reads bottom-up, each test after its source | `core/tests/oracle_review_order.rs` | `review/order.rs`'s module doc | import cycles: only "every file once" |
| The arrow and Escape go one page up, where the arrow says: from a commit to its pull request, from a pull request to the list; the mouse's button and a swipe go one page back the way one came, a stack arrow being no step; Forward goes the same steps again; from every page in whichever tab | `desktop/src/app/way_back.rs`, `the_arrow_goes_up…` | `ui-flow.md` "One page up, one page back"; decided 2026-12-23 | runs of agents, artifacts |
| The list comes back as it was left, wherever one goes from it | `desktop/src/app/way_back.rs`, `the_list_comes_back…` | `ui-flow.md` "The list is home"; decided 2026-12-19 | rows that moved meanwhile |
| A key that searches, steps or takes back shows something from every page | `desktop/src/app/way_back.rs`, `a_key_never_does_nothing` | `ui-flow.md` "Find"; decided 2026-12-19 | the keys of a list, of a file tree and of a menu |
| Find in the code finds the same matches in a comment however its lines wrap, each once, and marks all of it on every row it is on | `desktop/src/find.rs`, `a_match_is_found_wherever_the_line_wraps` | here, 2026-12-23 | what a wrap takes out is a space or nothing |
| Whatever lays the code out anew (a push, a comment, a wider window, more lines round a hunk, a box to write in), an open search stands on the match it stood on, or where that is gone on the first after it; what is marked and counted holds the word, and the row at the top of the screen stays; lines shown over a hunk come over the screen, those under one where the button was | `desktop/src/app/find_place.rs` | `ui-flow.md` "Find"; decided 2026-12-23 | a push that moves a line past another, or writes two neighbours anew; a match that lines come to the base push out of sight |
| A page read again by itself, or a comment that comes, takes away nothing a person set on it but what is itself gone: tabs, their order and the one in front, how far each is read, lines shown around a hunk, folders folded, lines struck, picked and selected, threads opened, a comment being written, and how far the files and the threads are scrolled; a file taken out of the change keeps its tab as one from outside it; a closed tab comes back where it stood, at the line it was read to, and is not read before; those and the list of the whole repository are then as the diff beside them, and a file that is gone says so | `desktop/src/app/refresh_keeps.rs` | `ui-flow.md` "A page read again"; decided 2026-12-23 | which of two brackets next to each other is which; a file known by its path alone that is renamed; an added one that one push both renames and changes; whether lines stay shown where another hunk only borders on them, or where lines of the base come between |
| A comment is sent to the line it was written on, as the host has that line then, on each host, or is not sent and its words are kept, whatever is pushed before, while the page is read again or before it is known; its box, with words or without, stands on that line and closes once it is gone; what is shown of the repository beside a diff is of the commit the diff was read at, at every moment; a line that is looked up, on the page or on disk, is opened where it stands at that commit | `desktop/src/app/line_written_on.rs` | `ui-flow.md` "A page read again"; decided 2026-12-23 | lines that read the same, of which git may take one for another; a renamed file that git takes for a new one; commits that are not pushed; a comment on more lines than one |
| After a pull nothing that origin had once and has no more is here, on the branch or on one that sits on it, whoever pushed it and however they took it off; with nothing left that was never sent, the branch is exactly what origin has and a push has nothing to send; every commit never sent is still here or was named before it left; what the plan opens with goes through; with no record of what was there it picks nothing, moves nothing, and a push of what a person kept asks; what a push asks about is there to take off; origin does not move | `core/tests/oracle_stack_handover.rs` | `stacking-model.md` 7; decided 2026-12-30 | what another computer sent and this one never fetched, which is asked about; a lost record where origin has nothing new, which is an ordinary push, also of a branch put on a newer trunk since |
| What somebody took off or rewrote under mine is named on every door exactly where my pull request shows it still: the row of mine ends with the step, theirs has Pull, a push of mine names each such commit, asked of origin then; that step takes them out of mine and nothing else | `core/tests/oracle_stack_lost_under.rs` | `stacking-model.md` 7 | theirs with commits of my own never sent; a branch between the two |
| Where mine merged and its name on origin is somebody's new branch, a push, a pull and a restack say so and leave both as they are until a person picked; a new name for mine leaves theirs as it is and keeps every commit never sent; a branch that is not another is never called one | `core/tests/oracle_stack_reused.rs` | `stacking-model.md` 39 | mine landed with a commit of somebody's never here; mine on trunk as it is, and pushed on from where it ended |
| Every commit a restack, a rename, a fold or a pull request's sync shows on the host for the first time is one its plan names, as the window, the phone and the command line say it, and a whole repository's sync, which asks nothing, names it once done; one called new was not where it goes, and one said to come along is on that branch after, in the text of a fold's one commit where it went into that, and the parent has the child's files; a merge's card names what its own sync takes along | `core/tests/oracle_stack_restack.rs`, `core/tests/oracle_stack_squash.rs`, `core/tests/oracle_remote_phone.rs` | `stacking-model.md` 22; decided 2026-12-23 | a push, whose steps count what they send |
| Where a branch can be moved to is what a retarget then does: every branch offered is taken, and none that would be taken is left out; a new pull request is offered only where its push may open it; the list, which reads the history once for all rows, says of each what git says one by one; "Push the stack" counts the branches its plan pushes or opens, and is there only where the plan runs; a push is refused where git, asked by name, says it would swallow another | `core/tests/oracle_stack_targets.rs` | `stacking-model.md` 23 | a move the host refuses; what a push says where a branch below it is gone here; "Push the stack" over a branch with no pull request that somebody else pushed to (it is on offer, and the press is refused) |
| Where an open pull request goes is the host's word: after any order of declines and moves, on the host and here, a sync or a push leaves each branch on the place its pull request goes to, or says that the two differ, or a person put it elsewhere here and that stands until its own push says so; a push opens and points what its plan said, points no pull request elsewhere that nobody moved here, and touches none below the first open one under it; no branch moves for it. One whose parent merged on the host is rid of that one's commits after the next sync, whichever answer of the host was missing before, or, where all of it landed there with another, is asked about to be closed. Where that parent sat elsewhere here than it merged, the sync after asks where this one goes, and on the host's place it is rid of them | `core/tests/oracle_stack_host_parent.rs` | `stacking-model.md` 38 | a branch the cast acted on, and one on it; what is said while an answer is missing |
| A push that names no destination points a pull request elsewhere only where its plan said so, and never that of a branch that is not tracked | `core/tests/oracle_stack_targets.rs` | `stacking-model.md` 2 | — |
| Whatever branches are deleted here or on origin outside the app, the list reads and holds every other row as it was; one that sat on a deleted branch says so and counts its own commits; a sync moves none of them and names each; where it goes is said to have what it was built on only if it has, also after a rebase by hand and of a parent that had no commit yet; put on another, a branch keeps its title and every file it had, and moves only where its parent landed; the record of a merged branch that is not here goes exactly when nothing sits on it but such records; the sync after a merge names, of what merged without being shown with it, exactly what is over or under something that was shown | `core/tests/oracle_stack_gone.rs` | `stacking-model.md` 34 | a later commit of the parent that a rebase by hand took in, which counts as the branch's own; a parent that comes back between the read and the press; what a pull request says on the host |
| A rename never loses a local pull request, a parent link, a child's stacking, its files, hop, hidden offer or worktree, and undo puts everything back; on each host, directly or through the cache, the pull request's text, destination, draft and reviewers go to a new one from the new name, what was onto the old name follows, origin keeps only the new name and the branch pulls from it, after any sequence of failures (host refused or lost, push refused or lost, delete refused, the store here) and a teammate's pull request or push at any step, the commit they pushed kept on the new name, each run started again until one finishes, every kind of failure seen to fire; a run says it told the host exactly when it wrote there | `core/tests/oracle_stack_rename.rs` | `stacking-model.md` 15; here, 2026-12-17 | a lost answer from linking the stack (cannot be told from a refusal); GitHub's own rename call |
| Once a pull request is declined, every open one that went to its branch goes onto what it went onto and no other went anywhere, no branch moved, the record says what the host says and the next restack keeps every commit; every commit of the declined one, the newest too, is in each that stood on it or the question had said that it is not, and a clean-up leaves each on some branch; where the host refused a write it is not declined, and what is said of the rest is what the host has | `core/tests/oracle_stack_decline.rs` | `stacking-model.md` 35 | two people at once, past the check that the plan is still the same |
| Whatever the host refuses or leaves unanswered, each that is declined says once why, in the host's place for it or in a comment, or the answer has the words; nothing typed, nothing written | `core/tests/oracle_stack_decline.rs` | `stacking-model.md` 35 | a reason that somebody else gave it meanwhile |
| Whatever of a stack is declined, with its branches on origin or without, every commit that was on a branch, here or on origin, still is; no branch here moved; a branch goes on origin only where that was picked, with its own pull request, and where nothing open, no base and no branch here needs it, and each that could go goes; mine go from the top down, somebody else's only where that was picked; a stop leaves none on a declined one, and the same again ends it | `core/tests/oracle_stack_decline.rs` | `stacking-model.md` 36 | what happens between the question and the delete, which has examples; two people at once |
| A clean-up says of each branch once whether it may go; what is ticked goes and nothing else, whatever is ticked; where it says that the work is, it is; no commit is lost but where a squash has its work; a branch that moved or got an open pull request since it was shown stays, with what a pull request goes to on it; and what becomes of each open pull request was read before | `core/tests/oracle_stack_survey.rs` | `stacking-model.md` 26, 37 | what others do meanwhile |
| On each host a fold leaves the parent with the child's tree and the right commits and a stranger's pull request from a fork as it was, or, refused by the host, changes nothing | `core/tests/oracle_stack_fold.rs` | `stacking-model.md` 24 | review threads on the folded pull request |
| What somebody took off a branch on origin, in however many pushes, is on no branch there after a fold unless its plan said so; every ref a fold moves, there or here, was named in its plan at the commit it was at; one that stops changes nothing and one that runs does not stop; what a person is told of it names no commit | `core/tests/oracle_stack_fold_origin.rs` | `stacking-model.md` 24 | a commit squashed into another here; a branch made again on origin after a teammate's commit on it was taken in here; a push while it runs (`oracle_stack_teammate`) |
| A press of Fold, Rename or Sync changes on the host only the pull requests it named, each only while it is as it was named, and loses nobody's commit, whatever one thing a teammate or a commit here does before the press or before any of its reads; a fold or rename that changed before the press writes nothing | `core/tests/oracle_stack_press.rs` | `stacking-model.md` 32; decided 2026-12-18 | between a read and the write after it; a write the host refuses (`oracle_stack_fold`, `oracle_stack_rename`) |
| On each host, after one merge or two there, which may keep the branch or delete it, sync and tidy, once told yes, decline exactly what the merge carried onto the base, lose nobody's work, point every pull request at what its branch sits on or say which does not, leave one where a person moved it, leave a stranger's from a fork's branch of the same name, leave a stranger's branch that is checked out here, and move nothing the second time; a refresh moves only a pull request that goes to a branch that landed | `core/tests/oracle_stack_sync.rs` | `stacking-model.md` 5, 6 | a restack that conflicts; a branch fast-forwarded into its parent by hand (then empty, and kept); one a person moved to where the host would have |
| After a merge into a base that is not trunk, that base is here where origin has it, or one line says why not and it stands where it stood; trunk here never moves and is not spoken of, and none of it is a failure | `core/tests/oracle_stack_merge_base.rs` | `stacking-model.md` 5 | a tracked base, a level of a stack (`oracle_stack_sync`); one with uncommitted edits (`oracle_stack_dirty`); one the host does not answer for |
| A push of my own branch is never refused over a stranger's pull request from a repository of their own, and asks first exactly where that one is open and goes elsewhere, and has the name of a branch the push makes on origin or a commit that goes up; the plan names it and counts the commits by others; with no yes nothing changes, and it is not asked twice | `core/tests/oracle_stack_strangers.rs` | `stacking-model.md` 7 ("A stranger's work is asked about") | a commit of theirs that got another ID here; the project's remote under another name than `upstream`; a partial clone with a git too old to know `GIT_NO_LAZY_FETCH`, which fetches; a fold (`oracle_stack_fold`) |
| The push of named branches is the push of each by itself, those under others first, or of none where one of them could not go; in whichever order they are named; it does what its plan said, and nothing checked out moves, here or in another worktree | `core/tests/oracle_stack_push_named.rs`, and by the program `desktop/tests/oracle_cli_yes.rs` (`a_named_branch_goes_…`) | `stacking-model.md` 38, 2026-12-30 | a teammate's pull request among several, which is refused |
| Around every operation of `core/tests/world/operation.rs` (each push, pull, restack, fold, rename, merge, decline, delete, sync, amend and undo, ready for review and an edit of a comment), whatever somebody does on origin or here before the plan, before the press, in the middle of it or after: no commit leaves origin, comes back to origin, or leaves or comes back here, unless what the person saw first named it; none is on no branch at the end but by that; and what a refused operation wrote is nothing; no pull request of somebody else is closed, pointed elsewhere or pushed over unless the plan named it, no newer words of any, or of a comment, are written over, and none is marked ready with another head, target or reviewer than was seen | `core/tests/oracle_stack_others.rs` | the owner, 2026-12-30; `stacking-model.md` 7, 32 | a pull request onto a branch that a plain push or a restack rewrites; a commit that changes nothing; one reworded with the same lines; what is taken off in the middle of a press and made again here, or was only there |
| A restack moves every branch or none: a stop changes no branch, store, checkout or rebase state, `--explain` agrees with it, and the brief's fix by hand then Restack ends where one without conflicts would | `core/tests/oracle_stack_conflict.rs` | `stacking-model.md` 29 | — |
| The tag another is compared with by itself is the nearest behind it of the same letters, else the nearest behind it, else none | `core/tests/oracle_tags_behind.rs` | `ui-flow.md` "Tags" | — |
| What origin no longer has is forgotten after a refresh or a sync, but for a name a branch here has; no commit is let go and no branch here moves; an origin that is away, empty or fetched under other names forgets nothing; a commit kept for its sake goes after 90 days and no sooner | `core/tests/oracle_git_gone.rs` | `stacking-model.md` 33 | — |
| After one refresh the rows say what they would after a `git fetch` of everything, whatever a teammate pushed, took off or deleted; origin is asked one question, one more where something moved, and one that is slow holds up no row | `core/tests/oracle_session_catch_up.rs` | `ui-flow.md` "A refresh" | — |
| An undo never takes a teammate's commit off origin, whenever a fetch brought it in | `core/tests/oracle_git_undo.rs` | `stacking-model.md` 30 | — |
| An undo leaves in the index and the files, byte for byte, what was there before the command, with what was staged or edited since; or changes nothing where an edit since is in the way, somebody moved the branch it left, or origin refuses the push. One who stages between two of the command's gits leaves no undo | `core/tests/oracle_git_undo.rs` | `stacking-model.md` 30, 2026-12-18 | a submodule; a conflict nobody resolved (no undo is offered) |
| A command or an undo that is killed, or has a write fail, before any step of it or halfway through the files one writes, loses no commit and is named by the next; undoing that, over again where the undo was stopped too, gives back all there was | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 30 | a git killed by itself, which leaves its own lock; a worktree that was removed; what a fetch brought in |
| What a person stages between a cut and its undo, a new file or an edit, is in the folder and staged as they left it, whether the undo goes through or refuses | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 30; an undo threw it away, 2026-12-31 | a stopped merge or rebase, whose undo is refused; what a command staged in a second worktree where most of it was put back by hand |
| No command, from whichever worktree, and no undo of it leaves a branch checked out in two of them | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 24; a commit in one took back the other's, 2026-12-25 | a merge itself, whose tidying is held; a worktree a person forced onto a branch |
| A command or an undo started while another runs, also from another worktree, ends as if it had been started after it | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 30 | plain git beside it |
| An undo record cut short at any byte, left as zeros, of another version or gone is still listed, until the command it says is run; its ID is not given again, the refs that hold commits stay, and the other records still take back what they did | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 30 | a record whose file and ref are both gone |
| After a power cut that took any of the lines of the last record, its last ref or a branch that an undo had put back, an undo gives back all there was or changes nothing; its ID is not given again, and the next command and its undo, a fetch and `git gc` work | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 30, 2026-12-29 | commits and trees of git's own that it lost; what a person did between an undo and the cut |
| A command that a power cut stopped before its first step is not listed, whatever is left of its record | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 30, 2026-12-29 | one stopped between its ref and its first step |
| An undo stopped and run again since the computer started does the same whether its command ran before that start or after it: a branch that the person or another command moved meanwhile stays | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 30, 2026-12-29 | — |
| An undo of a commit changes no file, whatever the person's hooks staged, wrote or moved, and the index is what it was before; or it is refused and changes nothing | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 30 | — |
| A read of the undo records writes nothing under `.git`, whatever was cut off, and names what the undo then takes; beside a command in another worktree it changes nothing of that, and every index in its record was that checkout's own | `core/tests/oracle_git_undo_cut.rs` | `stacking-model.md` 30; must-fix 1 of round 8, 2026-12-19 | — |
| Each write to the host that a stack operation makes leaves no undo, with what was told and what a person can do about it; one the host refuses leaves the undo there was | `core/tests/oracle_git_undo.rs`; that none is made unnoted, `forge/cache.rs` (`what_a_stack_operation_tells_the_host_is_noted_for_undo`) | `stacking-model.md` 30 | a write outside a command that moves branches, which has no record |
| A pull request whose older commit was built, whether that passed, failed or still runs, and whose newest was not, with nobody meaning that, does not merge for three minutes after the push, by a plan or alone; after that, or where the builds cannot be read, only for a person who read which it is; one that passed, was meant to have no build or never had one merges with nothing said | `core/tests/oracle_stack_unbuilt.rs` | `stack-merge.md` "No build yet" (decided 2026-12-27) | "Merge when the builds pass"; the window's and phone's drawing of it (`ops.rs`, `oracle_remote_phone.rs`) |
| A stack merge plans bottom-up to the first that cannot land, onto the stack's base; two or more that the host merges in one request wait for a restack when trunk moved, one alone goes on | `core/tests/oracle_stack_merge.rs` | `stack-merge.md`, "The plan is the safety" (2026-12-18); `stacking-model.md` 17 | a release branch that moved (17: the host's history or `bases` settles it) |
| What a stack merge's report calls merged is merged on the host, at the commit the plan read, on the plan's base; the pull request it stops at it calls "not known yet" exactly when the host has the request and does not show it merged, and after that it writes nothing: to the host, to origin's branches or to the branches here, also where builds are carried; nor does a second press with a new plan while the host still shows it open, which says the same | `core/tests/oracle_stack_merge.rs` | `stack-merge.md` "What the host answered"; `hosts.md`, merges a host takes | the window's single merge and the phone (the same `stack::merge::one`, unit and HTTP tests); a host that rewrites a head as it merges |
| What a merge says of a stack where some merged before it is what comes: which branches are deleted, restacked and pointed elsewhere, and which stay as their work never reached trunk; it stops at none that was not named | `core/tests/oracle_stack_says.rs` | `stack-merge.md`, "What the plan says is what comes" (2026-12-31) | why one with a commit since stays, which the sync alone says; a deletion on origin nobody here heard of, beside such a commit |
| A merge closes no pull request that is not merged. On GitHub a merged branch is gone after the sync, but for one that an open pull request the sync does not move still goes to: that stays, and the plan said so | `core/tests/oracle_stack_merge.rs` | `stack-merge.md` "The plan is the safety"; `hosts.md` GitHub | one opened between the last look and the delete; what GitHub really does with one that goes to a deleted branch |
| A commit made after the plan of a stack merge was read, on trunk here, on what merges or on what sits on it, tracked or not, before the press, during the merge or before the sync after it, is on origin at no time through the end of that sync, and is still here | `core/tests/oracle_stack_squash.rs` | `stack-merge.md` "The plan is the safety" (one pin) | a sync somebody asks for, which takes it |
| A push rewrites trunk or a base only with a person's yes, and never loses the old tip without one; refused, it leaves the stack's record as it was | `core/tests/oracle_stack_rewrite.rs` | `stacking-model.md` 7 ("Shared branches") | — |
| A one-commit stack merge loses no edit of a pull request that puts back a line the one under it changed, and says merged only what the host merged; on Bitbucket and GitLab it lands no head whose files no build had passed on when it merged, however long a build takes, or how late it starts while the pull request still lists the pass of the commit before, and each squash puts exactly those files on trunk; a run that finishes starts no build on files one already passed on before it started, where builds are carried: an up-to-date stack builds nothing, one behind trunk builds once, all of it; a status is said only where the base requires builds, on a commit with the files of the one it names, where a pipeline passed, and none once the host refused one; where the merge checks cannot be read nothing is carried; the marker never reaches trunk, and no open pull request's head keeps it after a stop; a push by somebody else to trunk builds what is restacked onto it or stops the run where the plan did not name that branch, and to a branch of the stack stops the run before that pull request merges, their commit kept | `core/tests/oracle_stack_carry.rs` | `stack-merge.md` "Carrying a build", "Behind trunk" | a CI that ignores `[skip ci]`; a branch asking for more than one passing build; a push between the last check and the host's merge; approvals a push resets |
| A branch sent by the phone never becomes a git option. Both names of a repository share one turn to write and invalidate the same readings. | `core/tests/oracle_remote_phone.rs` | `mobile.md` "What was read is what is written on" | names supplied by a host |
| A comment from the phone lands on the line that was tapped or nowhere; a picture it sends is kept byte for byte, once, or refused; a plan runs exactly while nothing it acts on has moved; an approval is of the commits that were read, also on a host that does not name its head; the last answer given stands; words are written over only as they were read; changing reviewers drops nobody else; a merge lands the way and with the words that were confirmed; a viewed file stays viewed until its lines change; a merge takes what sits on it along, names first every branch on origin and every pull request that moves by it, on each host and beside a stranger's of the same name, moves its tasks only where it was told and removes a worktree only with nothing of its own in it; an undo puts back what the write moved and nothing else, or changes nothing; whatever a branch's page offers can be planned and runs as it was read, and its undo puts back every branch, origin and the stack's records; a comment held back in a review lands on the lines it was written on whatever was pushed or whichever branch it goes into meanwhile, or the whole review stays held, and none is lost or sent twice; browsing shows every committed file once, as git holds it, and no other file; a picture is handed over only where the change shows it and it is a stored file; a row in a list offers what its page does, and new work is offered until it is answered; a slow host holds up no list; somebody else's pull request merges by its number as it was read, and moves no branch of mine but trunk; a merge "when the builds pass" is left to the host only as it was read; no answer to any write of any act, edit or answer, from the host or from origin, is told as a refusal, and a new one does not compile or pass until the test names it; a merge without an answer stands on the page until it is known, and is asked again only by a press on "Ask again"; what a page puts first can be planned, or names the branch under it that comes first; a list that was read stays with its age when the daemon starts anew and the host fails; a held comment that moves never stands twice; after a plan ran, the page and the list have what the host says since, asked plainly | `core/tests/oracle_remote_phone.rs` | `mobile.md` "What was read is what is written on" | a move between the daemon's check and the host's answer |
| The first button of a change's page in the window is what `offers::first` says, by which the phone draws its own, whatever the branch and the one under it are, with a pull request or without | `desktop/src/app/detail/facts.rs` (`a_page_puts_first_what_the_phone_does`) | `mobile.md` "The computer does the work"; `walk-5`, 2026-12-23 | what only a computer does: Retry, Resolve in T3, adding an origin; an unfinished rebase |
| A refused action leaves the connection usable unless the host also refuses the token. | `core/tests/oracle_forge_expiry.rs` | `permissions.md`, `ui-flow.md` “An expired token” | three forge clients, simulated replies, no tracker |
| A comment on a line reaches the host only on the commit its lines were numbered on, a removed line only while its base is the one it was read on, and then on that line, whoever sends it; a reply goes to its thread whatever was pushed | `core/tests/oracle_forge_comment.rs` | `mobile.md` "What was read is what is written on"; here, 2026-12-14 | a push between Bitbucket's last look and its write |
| On a host that draws no Mermaid, no text of a chart is ever sent or shown in a plan, whatever is written and by whichever road; each chart is shown once; one that cannot be attached stays here and goes with the next save; one gone from the host is said to be and goes up again; a merge's message has none; only this account's files are taken off | `core/tests/oracle_forge_charts.rs` | `diagrams.md`; decided 2026-12-19 | the picture itself; the adapter's protocol (`tests/artifact_attach.rs`) |
| An artifact kept in a comment reads back as it was put up — name, kind, commit, words — whatever its words hold, nothing else in a conversation reads as one, and a page's text holds nothing it runs and every word apart from the next element's, table cells without end tags and a table in a table too; whatever its tags are, it is read and loses no word; a comment that only keeps an artifact is no talk until it is answered, and nothing else is left out of the talk | `core/tests/oracle_forge_artifacts.rs` | `artifacts.md`; decided 2026-12-16 | a host that escapes the words themselves |
| A comment on several picked lines is about every one of them that its side has, first to last, and that side has at least as many as the other | `core/tests/oracle_forge_lines.rs` | `ui-flow.md` "Sending a review", 2026-12-15 | a run over two hunks (Open) |
| A call asks for the route with its segments, whatever base, values and query it is written with, and for none with another segment, one more or one fewer | `core/src/intel/entrypoints.rs`, `a_call_asks_for_the_route_it_writes…` | `code-intelligence.md` §12, 2026-12-20 | catch-all routes; a path put together before the call |
| When a change takes doors away, the screens left behind are exactly those that ask for a path a door answered before and none answers now, whichever way it was registered; a door carried to another file or whose path a second one takes over leaves nobody | `core/tests/oracle_intel_gone_doors.rs` | `code-intelligence.md` §12 "Door states", 2026-12-22 | paths with values in them; languages other than TypeScript |
| A method called on a variable is followed to the type the declarations give it (a parameter, a field, what a pattern takes out, what a call returns, out of its `Result` or `Option`), to no other type with such a method, and nowhere where no declaration says it | `core/tests/oracle_intel_types.rs` | `code-intelligence.md` §12 "What a call is not", 2026-12-22 | languages other than Rust, which have fixed cases in `intel_reach_languages.rs` |
| A name in a Rust file is what the file declares or its `use` lines bring in (plain, renamed, by its module, by a whole path, handed on, by a wildcard), never another of the name in the next file, another module, another crate or a library | `core/tests/oracle_intel_names.rs` | `code-intelligence.md` §12 "What a call is not", 2026-12-23 | other languages; `#[path]`, modules written inside a file; names a macro declares and `type` aliases, which have fixed cases in `intel_reach_languages.rs`; a free function may be left out |
| Of files with one name in several crates, a Rust `use` that starts with a crate's name is of that crate's and never of the one that writes it, alone or in a group; `crate::` is of its own, and a first word that fits no crate's folder rules nothing out | `core/src/intel/index.rs`, `a_rust_path_is_of_the_crate_it_starts_with` | `code-intelligence.md` §12 "What a call is not", 2026-12-22 | a package called after another crate's folder |
| What is said of a name before the whole repository is read is what the whole index says of it, whatever the cache or an index held from before says of files that changed since | `core/tests/oracle_intel_first_answer.rs` | `code-intelligence.md`, "What an answer may claim", 2026-12-22 | a file saved while the name is looked up; names a library declares |
| A click on a library's name in Java, Kotlin, Swift and C# has a link to its public page exactly where nothing in the project says it may be private: no registry but a public one, no settings file that could not be read, not from a folder or an owner of the project's, no name like its own. What the platform's maker publishes always has one, and a sign about another library takes none away | `core/tests/oracle_intel_link.rs` | `code-intelligence.md`, "A library that is not here", 2026-12-28 | languages with a lock file, which `core/tests/oracle_intel_library.rs` holds |
| No tool is fetched or started, no toolchain looked for and the person's shell not asked for one, but for a clone they said yes for, in any of its worktrees, and only while that holds: not for the clone beside it, one from the same place, or another one in the same folder. One that lies in the checkout of another needs the yes for both, asked and given as one, and either taken back ends its tools. A no that comes while the shell is asked counts. One yes is for every tool, that of a language only clicked in a pull request too, and taken back it ends them all. A tool whose toolchain is not there fetches nothing and says so. Without a yes the question comes exactly where our own answer is nothing or several that nothing tells apart, and that answer stays as it is. A phone is told and cannot say yes | `core/tests/oracle_intel_asks.rs` | decided 2026-12-25; `code-intelligence.md`, "One yes for a repository" | what the answers are (`oracle_intel_exact`); how a person is asked (`oracle_cli_yes`, the card's own tests); what a build does once it may run; the shell asked before a library is fetched (`oracle_intel_library_click`) |
| Whatever is in the folder of a taught language, a try says that all of it passes or what is wrong, in one line, of a file that is there and on a line it has; what passed before stays read until something else passes, and no other language changes | `core/tests/oracle_intel_taught.rs` | decided 2026-12-26; `code-intelligence.md`, "A language the person taught" | whether a person understands a fault; a folder with a parser |
| Of a person's environment, no folder of `PATH` and no variable that leads into a checkout this app knows is handed on, by a link or by another name either; the toolchain is the first of its name in what is left, and none in a checkout is run to find out. Where it lacks what the tool itself runs on, or the version the project asks for, that is said with the version, and a shell that does not answer is said to be that | `core/tests/oracle_intel_setup.rs` | `code-intelligence.md`, "As the project builds"; decided 2026-12-25 | a checkout the app never heard of; what the build itself starts; what a real shell says (`exact/setup.rs`, its tests) |
| What a tool is after it was fetched is every wanted file of its makers' package with its bytes and nothing beside them, or it is not there at all; one that is built here is what its build made and nothing of the build, which ends with all it started where it is too slow or the yes went. What it leaves goes, read-only folders too, and nothing a link in it leads to. The line said of a build that failed has no sign-in in it | `core/tests/oracle_intel_packages.rs` | `code-intelligence.md`, "The language's own tool", 2026-12-25 | the makers' real packages (`scripts/exact-real.py`, by hand); what a build makes of a source, whose hash nobody can know before |
| What a program said is shown without what signs in and with the rest of its words, whatever the shape build tools print it in | `core/tests/oracle_text_secrets.rs` | `code-intelligence.md`, "One yes for a repository", 2026-12-26 | a secret in a shape nobody thought of |
| A name a project writes by a shortcut it declares leads to the file the declaration says, or to none, and never to a library or another file of the name; one it does not declare is read as before | `core/tests/oracle_intel_shortcuts.rs` | `code-intelligence.md` §7 "Shortcuts", 2026-12-24 | import maps of Deno and aliases only a bundler's own code says; `baseUrl` where no file is there |
| Whatever name is looked up, in whatever file, an answer with no declaration has a reason in one line, and one with a declaration has none | `core/tests/oracle_intel_nothing.rs` | `code-intelligence.md` §7 "Nothing found", 2026-12-24 | that the reason is the right one, and which comes first where two hold: fixed cases in the same file |
| A name on a module leads to that module's declaration, on an enum to that enum's member, and as a literal's label to that type's field, first and whatever else has the name: another module, another type, the asking file | `core/tests/oracle_intel_meant.rs` | `code-intelligence.md` §7, 2026-12-25 | Rust paths, which `oracle_intel_names.rs` has; Go's embedded fields; names a module hands on; labels in Java, TypeScript and JavaScript, which have none |
| A name that an import binds to a library, or that stands on one, is never answered with a declaration of the project's; one from the project itself always has its own among the answers | `core/tests/oracle_intel_outside.rs` | `code-intelligence.md` §7 "Libraries", 2026-12-25 | Swift and C#, whose imports name no name; a library the build files do not name, in TypeScript and JavaScript; what a language has without an import; in Java and Kotlin, a method of the project's where the class extends another |
| The daemon reads one bounded request as sent or refuses it. A file answers exactly the bytes named. | `core/tests/oracle_remote_http.rs` | `multi-machine.md`, the HTTP reader | one fixed-length frame, one start and optional end, immutable file |
| A write from the phone happens at most once for its key, also when the daemon restarts between two sends; every retry hears the first answer, or that nobody knows it | `core/tests/oracle_remote_once.rs` | `mobile.md` "A write happens once" | a machine that loses power as it writes the key down |
| What is said about a merge agrees with the host's verdict: a reason where it would refuse, none where it would not, and nothing it did not find out said as a fact. Its word is Blocked exactly when something is a person's to fix, and the merge queue, a right somebody else has and GitLab's two waits are not. Asked beside the pull request, the rules are those asked after it, or the host's of now | `core/tests/oracle_forge_rules.rs` | `merge-rules.md` "Who decides", "One word"; the second and the queue's words, 2026-12-19 | GitHub's `UNKNOWN`, which is no verdict |
| From a press on, the page and the merge card say what the host says now, that it is being checked, or that a pull request drawn as a draft is one; never a can-merge the host would refuse; and once the write is over, what the host says | `desktop/src/app/detail/read.rs`, `follows_writes` | the same | one order of writes; a push, reviewers and a new destination, which the law above has |
| A title or a description that could not be saved comes back as it was typed, in its editor on its own page, takes the keyboard from nobody who types, and does not come back once a newer save has it in it; one of a pull request that merged meanwhile can be copied | `desktop/src/app/text_comes_back.rs` | `ui-flow.md` "Whose words they are" | a restart before it was seen; a task ticked while it waits, which its save would take back |
| A page read before a push, with the push's guess laid over it, also where the branch was made again meanwhile, shows each of its commits pushed exactly when a read after the push says so, whichever commit was pushed and whichever the page was read at; with no guess it is its read; once the push is in, its refs read again say what a fresh read's do; and in no order of push, answer, list read and page read does the page show "not pushed" for a commit a read started after the push says is pushed | `core/tests/oracle_push_guess.rs`; the order, `app/guess.rs` (`no_order_of_reads_…`) | `optimistic.md` rules 3 and 6; decided 2026-12-17 | the row's guess (a unit test in `app/guess.rs`); a push the host refuses part of |
| A page program gets a frame read only in its turn, only where all of it is in the shared memory, whose size it cannot change, and it is no bigger than was asked for, and then the app sees the page's own pixels and no others, whatever the program says | `page-lines/tests/oracle_page_frames.rs` | `artifacts.md` "Inside the window on Linux" | a program that writes while the app reads: a torn picture of its own page |
| A table's columns share its place by the first step that fits: every cell on one line, else sentences wrap with the rest shared out, else every word whole, else pressed to their least, and it scrolls inside itself only when not even that fits and is then not pressed; a heading keeps to three lines until then and a long word gives way first; no column is wider than its one line, more room takes from none, and three columns with headings of ordinary length are whole wherever a description stands | `desktop/src/app/tables.rs` (`columns_share_their_place_…`, `more_room_…`, `three_columns_…`, `a_heading_keeps_three_lines_…`) | decided 2026-12-18: a table of three columns shows all three | what the text system measures (`select::asks`); how gpui wraps a cell given its width |
| CSV rows come back as they were written | `core/review/drawn.rs` | RFC 4180 | — |
| A setup that comes from another computer changes no account and no token that is here, and no repository that is here is read by another account after; each account that came is here with its own token, and each repository that came is read by the account it was read by there; a save that fails at any write leaves the settings and the tokens byte for byte as they were; each command that is new in the settings after was in the plan, which then waits for a yes | `core/tests/oracle_remote_bring.rs` | `multi-machine.md` "Bringing a setup over"; decided 2026-12-29 | who may ask and when it is given (`remote/bring/tests.rs`); two entries of one file that share a name |
| A query is read back as the phone wrote it | `core/tests/oracle_remote_query.rs` | `mobile.md` "Asking"; RFC 3986 | — |
| A printed plan has a code, and `--yes=CODE` does what that plan said, or prints the plan as it is now, changes nothing and ends with 3; another code has another text; the code of one thing a sync left does that as it was and nothing else, or the sync says it did not and ends with 1; a push rewrites on origin exactly the branches its plan calls rewritten; with nobody there a push opens drafts with no yes only where the person's own setup said so, and then only where it adds to what is there; it sends what its plan had or nothing; a dry run writes nothing | `desktop/tests/oracle_cli_yes.rs` | here, 2026-12-14; `AGENTS.md`, "Ask the person first" | what changes between the second run's plan and its last write; what `push --over` rewrites, which it names by commit; what a dry run fetches; a bare `--yes`; `update`, `packs add` and `packs update`, which need a release or the network |
| Typing a name finds it, first when it is typed whole, and each letter more keeps it; separators, capitals and accents never matter; letters in a run come before letters apart; words go in any order; asking for fewer gives the first of them | `core/tests/oracle_search_names.rs` | `search.md` "Names" | which of two equal fits is wanted, and how looser fits rank among themselves: `testdata/search/queries.txt` |
| A setup writes what its plan said, a second one nothing; clear leaves every file as it was with what was written since; git sees none of it; it holds in the picked repositories alone; unshare puts a repository back and share touches nothing of the person's; one that stopped is finished by the next | `desktop/tests/oracle_cli_setup.rs` | `agent-setup.md`; the files before and after | two at once; a file that was empty is gone |
| A scroll thumb taken and not moved changes nothing; dragged, it stays under the pointer where it was taken and the content goes the pointer's way only; past an end is exactly that end; content that grows meanwhile moves neither | `desktop/kit/src/scroll/bar.rs` | decided 2026-12-18: the editor's thumb can be dragged | how a list lays out the place it is given |
| A scroll bar is up while the pointer is at it and for 1.3 s after that or after its content moved, then gone; content that is longer or another has not moved; it comes and goes one way at a time, and a bar that stands asks for no frame | `desktop/kit/src/scroll/bar.rs` | the interface kit's rules, 2026-12-20 | a Mac set to always show scroll bars |
| Only the text shown large is held whole; what stands for a file never becomes an older read of it, in whatever order the answers come; its tile and its page say the same; and once all have come it is what the file holds | `desktop/src/app/detail/artifacts/looked.rs` (`what_stands_is_the_newest_read_…`) | decided 2026-12-23: the app holds less in memory | the read of the file itself (`page.rs`, `settled`) |
| A key moves the mark of a list to the next row that can be marked, to an end or a page away, never past an end and never off one; the marked row is seen whole after it, with no more scrolling than that takes; a row that goes gives its mark to the next one still there, else to the one before | `desktop/kit/src/list.rs` | the interface kit's rules, 2026-12-20; a plain walk over the rows is the reference | rows that change height between two keys |
| A thing dragged in a list stays in its group and on its axis; those whose middle it has passed stand aside and no others; let go, by pointer or by key, whoever draws the list hears that one move, and of a drag put back nothing; a press picks a thing at once, or only where it never moved, as the list asks; a glide turns round where it is and never swings past | `desktop/kit/src/order.rs` | decided 2026-12-19: things move while one is dragged | the order changing under a drag: it is put back, and only a list that goes away is tried |
| The repositories stand in the person's own order: only a drag moves one, inside its connection, and all others stand as they did; one that comes in stands last, one that is hidden or named anew has its place again, and the file gives all of it back | `core/src/order.rs` | decided 2026-12-19: one order, kept in the config, changed by dragging | two windows writing at once |
| The row over the list stands in the menu's order from its start, whatever is pressed, chosen, stepped to, ticked, dragged, put back or made narrow, or however the repositories are read again; a press moves no name and takes none away; what is lit is seen and is what was asked for; the row, the selector and the list always say the same repositories, never none, also after a restart; nothing lies on another or on the window's own buttons, and what is free moves the window | `desktop/src/app/repo_row.rs` | `design.md` "The row of repositories" and "Several repositories"; decided 2026-12-19 and 2026-12-23 | hiding one, which writes the config of the person; a Mac's strip |
| What a branch is called changes nothing about what is read of it or done to it; a name is told what is wrong with it exactly when git refuses it | `core/tests/oracle_git_names.rs` | here, 2026-12-14; the same repository with plain names is the reference | a branch called `HEAD`, `origin/…` or forty or sixty-four hex digits |
| Every row of the list is in exactly one group, and the group says whose move it is; its word is true of the branch it names, and never an approved one's while another of the same group is not; a stack counts its approvals and the changes asked for, unless something else is in the way; the faces at its end are everybody asked in it, once | `core/tests/oracle_stack_turn.rs`, and the headings in `desktop/src/app/groups.rs` | decided 2026-12-19; `ui-flow.md` "Whose move a pull request is" | which word speaks first inside one group; the phone's list |
| What was committed or rewritten here is first sent by a push that moves nothing else, also where trunk moved, with the sync beside it; never before what somebody else pushed, a stack's restack, or the way on from a merged parent; a draft out of date is marked ready first and has both | `core/tests/state_decision.rs` | decided 2026-12-28; `ui-flow.md` "What is here goes up as it is, first" | facts are made up, one branch at a time |

Limits the gap check shows (2026-12-05) — changes no law notices yet, the next laws to write:

- `review/order.rs`: which import syntaxes name a file (`specifiers`, `resolve`: quoted and
  relative paths, `mod`/`index` files named by their folder) and how a test finds its source
  (`covered_source`) — 21 of 73 changes. The oracle writes only `use crate::x;` imports and
  `<name>_test.rs` tests.
- `review/kinds.rs`: the folder and suffix rules beyond class names and doc files (`tests/`,
  `_test`, `.spec.`, `generated`) — 11 of 20; the unit test `defaults_read_the_usual_layouts`
  holds them by example.
- `Store::load`: the version a new store starts with — not the merge's to check.
- `merge::landing` (2026-12-06): a tracked base row under a merged bottom (`i.base`) — 1 of
  4; the merge oracle cuts stacks from trunk or an untracked `release` only.
- `shared_branches` (2026-12-06): the bases come from `[[repos]] bases` alone, so a checkout
  whose config does not load or does not list it guards trunk only — the setup's chips are
  where a base is named.
- `forge/cache.rs` (2026-12-14): an answer that lands while a catch-up is out (`vouched_at >= since`,
  `vouched_at > asked` in `apply`): the cache oracle asks from one thread. Reading again what could have
  been kept breaks no law, it costs a request (so a wrong `can_be_vouched`, since `get` holds the ten
  minutes too): the unit tests in `cache.rs` hold that.
- `t3.rs` (2026-12-15, before the review's fixes): a 64-digit (SHA-256) commit read as a detached HEAD, a worktree added
  on a detached HEAD, and a first branch named without a commit on it (it is the recorded
  branch, linked anyway) — 3 of 15; the oracle's repositories are SHA-1 and its worktrees start
  on a branch. An empty row id — 1; T3 writes none.
- `upload`, `upload_over` (2026-12-06): the retry after a refused push — the push oracle's, not the
  rewrite oracle's, to hold.

## Open

- **Taken off, merged, deleted, and pushed again** (2026-12-30): a teammate took my commit off a branch on origin, it
  merged without that and was deleted there. A push of it here opens a new pull request with that commit and does not
  ask. For asking: what somebody took off never goes back unasked. Against: the branch has merged, and the push is a new
  start. The laws take the new pull request as the word for it. `core/tests/oracle_stack_teammate.rs`,
  `a_push_after_the_merge_asks_about_what_was_taken_off_before_it` (ignored).

- **A branch that was kept on another computer** (2026-12-30): I keep `b0` as it merges, and it stays here and on origin.
  My other clone knows of no such choice, and its next refresh deletes its own copy of `b0`, as of all that merged.
  Origin keeps it, so nothing is lost. For keeping it there too: kept is kept. Against: the choice would have to be
  written at the host, where everybody sees it. `core/tests/oracle_stack_kept.rs`,
  `another_clone_keeps_its_own_copy_of_what_was_kept` (ignored).

- **What was kept for a commit under it goes with the next clean-up** (2026-12-30): `a ← b ← c` were merged from the top on
  the host's page, and `a` had a commit here that was not sent, which `b` got by a restack. The first clean-up keeps `b`,
  as it merged without that, and makes `a` a new draft; the second deletes `b`, whose work `c` keeps. No work is lost.
  For doing it at once: one clean-up is enough. Against: it reads what each one needs once. The judge gives it that
  second run, and one where a pull request merged with commits that are not here: only the next one says what became
  of the branch it went into. So it is where a merge was taken off again and the first keeps the branch, as its work is
  nowhere else, while a teammate's push that is not fetched yet has it: the next one deletes it.
  `core/tests/oracle_stack_others.rs`,
  `one_clean_up_is_enough_after_a_merge_from_the_top_under_a_commit_of_mine` (ignored).

- **A clean-up over a base that others build on** (2026-12-30): it lets go of the base's record, so that what sat under
  it is only looked at by the next one, and an offer to close one that went in with that base is not made again. Nothing
  is lost. The judge gives it that second run. `core/tests/oracle_stack_gone.rs`,
  `one_clean_up_is_enough_over_a_base_that_others_build_on` (ignored).

- **What went into one that was taken off trunk is told of by the next clean-up** (2026-12-30): `high` merged into `low`
  and got a commit since here; after a sync `low` merged, and a teammate took that off trunk. The next clean-up names
  `high` only as what still has the work of `low`; the one after says that `high` is kept too, as its base was brought up
  to date in between. Nothing is lost. For saying it at once: a person may delete `low` by the first. Against: what
  stays would have to be read again once the records are. The judge lets it be. `core/tests/oracle_stack_sync.rs`,
  `one_clean_up_tells_of_what_went_into_one_that_was_taken_off_trunk` (ignored).

- **A stack on a base that the settings or the host name** (2026-12-30): `release/2` is tracked onto trunk and `fix` onto
  it, and the host's branching model has `release/`. The window ends the stack at `release/2` (`stacking-model.md` 17), and
  `stack` shows both as one, as it asks no host. For cutting it there too: the two say the same. Against: a request to
  the host in a command that needs none.

- **One that the host moved and merged before a sync heard of it** (2026-12-31): top sits on mid, and mid on low. On the
  host mid's pull request is pointed at base and merges there, all since the last sync. The next one puts top on low,
  where mid sat here, and asks whether low or base is right. Nothing is lost, and following the host rids top of mid's
  commit. For following by itself: nobody moved anything here, so the host's word stands. Against: the sync would have to
  read where a merged one went as it does for an open one. `core/tests/stack_host_parent.rs`,
  `what_sat_on_one_the_host_moved_and_merged_follows_it` (ignored).
- **A stack that got longer by a decline that stopped** (2026-12-30): a branch has two open pull requests, so the stack
  ends there, and the question says that what stands on it stays open. The run declines one of the two and stops. The
  same command again finds one pull request of that branch, so the stack goes on over it: with `--theirs` it also
  declines what the first question left open. It names it and asks by a new code, and no commit is lost. For keeping to
  what was named first: that was the answer. Against: nothing of the first run is kept, and the new question says it.
  `core/tests/oracle_stack_decline.rs`, `the_same_decline_again_declines_only_what_the_first_one_named` (ignored).

- **A base that was tracked by hand** (2026-12-27): somebody ran `track develop main`, `develop` merged before, and it
  merges again. By `stacking-model.md` 17 the store's own link comes first, so it goes as a parent in a stack does,
  unless the settings name it or the host protects it. For keeping it: a link merges once. Against: a name that is used
  again would stay for good. `core/tests/oracle_stack_keeps_bases.rs`, `one_tracked_by_hand_that_merged_before_stays`
  (ignored).
- **The same files, and nothing says which commit had them** (2026-12-27): a commit is only given other words and
  pushed from another computer, or by its author, before this checkout ever saw the old one. It reads as not built, and
  stops for three minutes; then "Merge anyway". For asking the host for its older commits: it would merge at once.
  Against: more requests, for a push few make. The law holds it as the stop.

- **"Merge when the builds pass" with no build begun** (2026-12-27): on GitLab, a merge request whose required pipeline
  has not begun can still be set to merge by itself, and is not stopped. GitLab waits for the pipeline and drops it
  at a new commit. For stopping it: one rule everywhere. Against: waiting for the build is what it is for.

- **A commit that skips CI and is not here** (2026-12-27): the commit's message is not here (somebody else's pull
  request, or no checkout), so a `[skip ci]` in it is not seen. It stops for three minutes, then "Merge anyway". For
  fetching it: right at once. Against: a fetch before every such merge.

- **A change pushed back to an earlier commit while the phone opens it** (2026-12-27): what its merge takes is asked for the
  commit in the list, beside the pull request itself. The host was at another one in between, answered for that, and is
  back when the pull request is read: the page lacks "merge when the builds pass" until the next look. For asking once
  more: it is whole at once. Against: a request at every opening, for two pushes inside one. Nothing merges on it.

- **A sync past a branch whose parent landed and was deleted here** (2026-12-26): a parent went into trunk, and somebody
  deleted it here before a sync ran. The sync now names what sat on it and moves nothing; with the branch still here
  it would have moved that onto trunk. For moving it: the same facts, and it is what 5 does. Against: nobody asked,
  and what landed is told from git alone where there was no pull request. The button does it with one press.

- **A name that comes back as another branch** (2026-12-26): what a branch sat on is deleted, and somebody makes a new
  one of that name. The branch sits on it again, and reads as needing a restack onto it. For: names are all there is
  to a parent. Against: it is another branch. Nothing moves until a person asks, and the plan names what it lands on.

- **A list caught up in two answers** (2026-12-23) — the host is asked what changed, and then for each pull request
  I wrote to that it did not name. Somebody changes #2 and then #1 between the two: the list has the new #1 beside
  the old #2, which the host never held at once. Each row by itself is in time, and the next catch-up has both. For
  asking again: a list is one moment of the host's. Against: more requests after most writes, for a row that is
  half a minute late at most. Found by `oracle_forge_cache`, which holds only each row there, with an ignored test.

- **Lines shown around a hunk that is gone, with another right beside them** (2026-12-23) — somebody shows more lines
  around a hunk, a push takes that hunk back, and it adds a hunk that begins on the very next line. The lines
  stay shown, around the new hunk, since they still go on from it. For: nothing jumps. Against: the hunk they were
  shown for is gone, and lines go with their hunk. Found in review of `refresh_keeps.rs`, whose law leaves it out.

- **Lines shown under a line that is only added, with lines of the base come between** (2026-12-23): somebody shows more
  lines under a hunk, and a push brings lines from the base right under the line the pull request adds there. The lines
  shown go, though the added line is still there. For: to keep them, everything that came between would be shown too.
  Against: their hunk is not gone. About one case in 3,000 of `refresh_keeps.rs`, whose law leaves it out.

- **A head left skipping CI outside a stack merge** (2026-12-15) — a run that did not finish, and one that
  stopped at a merge not known yet (on the branches above it too), can leave a pull request's head with
  `[skip ci]`. The next stack merge pushes it again, once the host has settled that merge; a single pull
  request's merge, GitHub's one-request stack merge and the host's own page do not look. For refusing or
  cleaning it there too: the line never reaches trunk. Against: a check on every merge for what only a
  crash or a host that has not answered leaves. Found in review of `oracle_stack_carry`.
- **A put-back edit on a branch not restacked onto its parent's tip** (2026-12-15) — the check for an edit the
  host's squash would lose measures from the parent the branch sits on; where the parent was amended and the
  branch never restacked, git's merge base is older still and the loss is not seen. Older than carrying.

- **A squash stack that does not carry builds, on a trunk that moved** (2026-12-15) — one that needs no
  restack, or cannot carry, lands on a trunk somebody moved meanwhile without building that combination, as
  any squash on the host does. Only a run that carries builds restacks and builds then. For doing it always:
  nothing would land unbuilt. Against: a build round on stacks that merge at once today. Found by
  `oracle_stack_carry`; its squash law holds only where builds are carried.

- **A merge card whose head a stack's merge moved** (2026-12-15) — a card opened on a pull request while
  the one under it merges is read again as the run goes, and the run's restack gives it new commits with
  the same changes. Today the card says so and merges nothing until it is opened again, as the host's
  head guard would refuse anyway. Smallest case: A under B, open B's card, A lands, B is restacked onto
  trunk. For taking the new head without asking: Murdock made it, from what was read. Against: the
  person said yes to other commits, and a restack that resolved a conflict is not the same change. Found
  by review.

- **A comment on lines from two hunks** (2026-12-15) — a drag may cross the lines the diff hides between
  two hunks, and the comment is then numbered over them too. Smallest case: lines 12 to 40 picked where the
  diff shows 12-14 and 38-40. For refusing it: GitHub is thought to refuse a range whose ends are in
  different hunks (not checked against a host). Against: Bitbucket takes it. `oracle_forge_lines` keeps
  such runs out of its domain. Found by review.

- **Edits that clash with a merged branch's switch to trunk** (2026-12-15) — the merged branch is
  kept checked out, and the sync after the person commits deletes it. Their commit then sits on a
  branch whose pull request is merged: the next sync says "it has commits here that its
  pull request did not". Whether the edits should instead go onto a new branch off
  trunk is undecided. Found by the dirty-sync oracle's domain.

- **A name a person types that is two things** (2026-12-14) — what the app writes itself is a full ref
  name, apart from the page of a branch only origin has, which says
  `origin/x`. So this is about that one and a word typed into the command line or a link. Today a local branch wins.
  Smallest cases: a branch `origin/main` hides origin's `main`; a branch `abc1234` hides the commit
  whose hash starts so (as in git); a branch `staged` or `15` cannot be given to `diff`, where the word
  means the staged change or pull request 15. For refusing with both readings named: a wrong diff looks
  right. Against: one more question for a name almost nobody has. Found by reading.

- **A branch called `HEAD`, or by forty or sixty-four hex digits** (2026-12-14) — git's own commands make
  only the one of sixty-four, a host can hold any. All are read as the commit. Found by reading.

- **A device's name that is no longer kept** (2026-12-14) — a crash may be older than a rename.
  Smallest cases: a paired "Anna's MacBook" is forgotten, or paired again under another name, and the
  line `has no say` from before still has the old one; a paired machine is renamed there and says its new
  name in a refusal before it is asked for anything that is kept. For keeping old names to take out: they
  are as private as they were. Against: forgetting a machine should leave nothing of it here. Found by
  reading.

- **A name of one or two letters** (2026-12-14) — "Bo's iPhone" is taken whole and "Bo's" with it, and `Bo`
  alone stays, as any name that short does. For taking it: it is a name. Against: "An" and "My" are names
  too, and words of every line. Held apart by
  `oracle_reports_scrub`.

- **A refusal that names a token permission** (2026-12-14) — GitLab's 403 names the permission a
  fine-grained token lacks, and Bitbucket's may say `required` without `granted`. Smallest case: GitLab
  refuses Merge in one project and names `Merge Request: Merge`; Merge stays live in the next. For
  reading it as the whole token's: it is the token that lacks it, so each repository refuses once
  more. For the repository alone: a token can be given other permissions per group, so the next one is a
  guess. Held as it is now, the repository alone, by `oracle_forge_access`.

- **A `--yes` with no code** (2026-12-14) — from something that is no terminal it is still a yes to
  whatever the plan is when the command runs. Smallest case: an agent that learnt `--yes` from an older
  page is shown the merge of #1, a teammate pushes to #1, and `merge --yes` lands that commit too. For
  keeping it: scripts that never read a plan go on working, and who writes it means "whatever it is". Against:
  the one who most needs the code is the one who does not know there is one. Held as it is now by
  `oracle_cli_yes` (`bare_yes…`). Decided for `push` (2026-12-29): always refused.

- **A held comment rewritten while nobody knows whether the host has it** (2026-12-14) — the host took a
  comment of a review, its answer was lost, and the list could not be read either. The comment is still
  held here. Rewritten before the next try, it no longer looks like the one on the host, so both end up
  there. Either it cannot be rewritten until the host has been asked, or the host's one is edited.

- **The words of a phone's answer when the daemon stops** (2026-12-14) — the phone holds the words of an
  answer itself. If the daemon stops after the host took them and before the phone heard, the phone
  sends them again, and nothing is left here to say they went: the batch's file goes with the last thing
  in it. The law leaves this stop out. Either the receipt outlives the batch until the phone has heard,
  or the phone asks first. A lost answer alone does not do this, the key of the press covers it.

- **Drafts on GitLab's own page go with a review** (2026-12-14) — `bulk_publish` publishes every draft I
  have on the merge request, also one written on GitLab's page. Found by reading. Either each is
  published alone, at one notification each, or the sheet says how many more will go.

## Decided

One line for each decision that no other page holds. How each was found is in git.

- A clean-up deletes a merged branch here only when its work is on a branch at origin as read then, or on one here that
  stays, or it has none. Otherwise it keeps the branch and says why in one line (2026-12-30, `stacking-model.md` 37).
- A restacked head is built when its tree is one a build passed on. Merge checks that could not be read carry
  nothing, and a status is posted only where they name builds (2026-12-15, `stack-merge.md`).
- A refused status turns carrying off for the rest of the run, and that head is pushed again to build
  (2026-12-15).
- An ignored file where a move puts a tracked one holds that branch back like any uncommitted work; it is
  never written over (2026-12-15, `stacking-model.md` 31).

- A clone is one repository, whatever its origin names and whichever worktree is met (2026-12-14).
- Declining `b`, restacked or amended while `c` on it was not: it stops until `c` has the newest commits, if `c` is mine
  and would move. Where `b` is not in our record and `a` under it was amended, `c` has all of `b` and it goes on; a later
  restack of `c` may stop on a conflict, and nothing is lost (2026-12-29).
- A branch on two rows: the open pull request speaks, a merged or declined one never over it (2026-12-05).
- A dismissal, like `hop` and `opens_onto`, is one value, so the later save's answer stands (2026-12-05).
- A remote url names `owner/repo`, and the provider where its host shows it (an ssh alias shows none). A GitLab
  owner is every segment before the repository's. A host that does not nest takes exactly `owner/repo`, so a
  layout no supported host uses is not read. A `_` leading a name is kept. A remote on this disk is no hosted
  repository (2026-12-05).
- Trailers are what git's own rule says they are, and a description leaves them out (2026-12-05).
- A fold into a branch with no commits of its own goes on that branch's tip, never under trunk's (2026-12-05).
- `Latest.java` is no test, `README` is docs, `.env.example` is config. Odd layouts are for
  `.murdock/kinds.toml` (2026-12-05).
- Two stores begun apart are both kept, the one under the present name where both have a branch (2026-12-12).
- What a person names is a branch's name and never an option, a file or a tag (`git::rev::Rev`, 2026-12-14).
- An answer's date moves forward only when the host vouched for it, and a write forgets what it may have
  changed whatever answer was heard. A list's row that leaves approvals out says so (`forge/cache.rs`,
  2026-12-14).
- A line's number goes with the commit it was read on, and a host that is not on it refuses (2026-12-14).
- Only `INACTIVE` GitLab checks are left out. A merge set to go by itself is said to be on only for the commit
  that was read (2026-12-14).
- `--yes=CODE` is a yes to the plan that printed it and to no other (2026-12-14). It is made of the printed text
  alone, so a person sees why it is another one (2026-12-19).
- Git's output is split where a name or a message cannot hold the separator, at NUL (2026-12-18).
- A merged branch is kept only for commits its pull request never had. Being behind what was merged is
  nothing to lose (2026-12-18, `stacking-model.md` 5).
- A branch made again while its page is open has nothing to push once the host has all of it as it is now,
  whatever commits the page was read at (2026-12-18).
- A removed line goes with the branch it was read into as well as the commit, and is refused where the pull
  request goes into another. One held in a review is numbered again for the new base, or stays held
  (2026-12-18). Origin is asked where that branch is now before such a comment goes, as somebody else may
  have rewritten it. With no answer it does not go (2026-12-19).
- A branch that lacks commits origin has of it is pulled before it is restacked or pushed, and a plan holds
  the tips it was read from, or it does not run (2026-12-19, `stacking-model.md` 22, `ui-flow.md`).
- A branch only behind origin says so and offers Pull, never a push (2026-12-19).
- A yes to a sync that a later pass of it no longer finds to be needed is said not to be done, and the sync ends
  with 1 (2026-12-20). Not with 3, as the sync changed other things by then.
- A merge left to the host names its commit and its branch, on the command line too (2026-12-18).
- A write of mine is seen in the list although the host's "what moved" does not name it: that one pull request
  is read (2026-12-18, `robustness.md` C7).
