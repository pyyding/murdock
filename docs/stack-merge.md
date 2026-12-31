# Merging a stack

The rule for a stack's merge (`crates/core/src/stack/merge.rs`). The model under it is `stacking-model.md`.

A stack lands bottom first, one pull request at a time, keeping a commit per change on trunk. What cost a
wait was never the merging: each squash makes a new commit, so a loop of merge, restack and push builds every
branch again. So nothing above is rewritten unless it must be.

Never squash the whole stack into one commit: it throws away the parts, and the host records all but the top
as declined.

## Two ways to land

- **Every commit:** fast-forward, bottom first. Each branch already descends from the one under it, so nothing
  is rewritten, pushed or built again. If trunk moves under the run and the repository allows the host's
  rebase (`rebase_fast_forward`), the host does the rest that way. Else the run stops.
- **One commit for each pull request:** see below.

**Check the destination before merging.** On GitHub the plan's pull requests, and no other, are linked
onto the plan's base first. Before asking for a merge, compare the open pull requests through the selected
one and their base with the plan (`forge::rules`). On other hosts read each destination before changing it:
it is the one the plan read or already the base, or the run stops. Read it again before each attempt.
Left to the host, two pull requests once fast-forwarded into a side branch, were marked merged, and
trunk never saw the work.

The stack lands on what its bottom one was opened onto, a team's `test` or a release branch too, and never past
a base. Where the bottom has already merged, the rest go where it went.

### One commit per pull request

The default, unless the host's squash is off or the history shows that the team does not squash. It is **the
host's own squash**, bottom first, each titled like its pull request.

- No branch is rewritten as a rule, so builds and approvals stand.
- The exception is a pull request that edits lines the one under it changed, which the host calls a conflict,
  or one that puts back a line the one under it changed, which the host's squash would quietly lose: git's
  merge base for it is older than the one under it, so its edit reads as no change. Murdock asks both in
  memory, in the plan and again before every merge. Such a branch and what is stacked on it are restacked onto
  trunk and pushed, and it lands once its files are built green: carried where they are unchanged (below),
  built again where they are not.
- Only the pull request about to merge is waited for. Those above wait for their own turn.
- **The plan names every branch that will move.** It makes the squashes in memory first. A run that would have
  to move a branch its plan does not name, or one that has other commits by then, stops instead.
- It stops where a branch is not in this checkout, a restack cannot be done, a build fails, or origin holds
  commits the plan did not read.
- Something uncommitted where a branch it restacks is checked out stops it before anything lands; elsewhere
  it stays as it is and is no reason (`stacking-model.md` 31).

### Carrying a build

A restack that only moves a branch onto the squash of the one under it often leaves its files exactly as they
were: the squash holds the same lines the parent had. A build of the same files says nothing new.

- **The rule:** a restacked head counts as built when its tree (`^{tree}`) is the tree of a commit whose
  builds passed. It merges at once. Its files differ in any way: it waits for a real build on the new commit,
  and one that never starts (3 minutes) stops the run instead of merging unbuilt.
- **Only on Bitbucket Cloud**, the one host it is turned on for (`skip_ci` in the capabilities). The restack
  writes `[skip ci] files unchanged from SHA, whose builds passed` as the second paragraph of the tip's
  message, only on such a head. Every commit made again loses the line first, so it never sticks to a head
  whose files changed, and the host's squash message is the pull request's title, so it never reaches trunk.
- **Where the base requires passing builds** (the merge checks name builds, `merge-rules.md`), one passing
  status is posted on the new commit for each build that passed on the built one, keyed by the pull request,
  naming that commit and linking the build. Only then. A refusal is asked once more. A host that still
  refuses, a token without `write:repository` (`permissions.md`), or a branch that asks for more passing
  builds than passed: the head is pushed again without the line, so it builds, and the run says why. From
  then on the run carries nothing.
- **A CI that does not read the line** and starts a build on the head anyway is waited for before the status
  is posted.
- **Merge checks it cannot read:** nothing is carried, and the plan says why.
- **Nothing new came in, checked before each merge and again after any wait:** trunk is fetched and the
  host's squash made in memory. Where it would put other files on trunk than the head has (somebody landed
  something meanwhile), the pull request is restacked onto trunk and builds, and is checked again after; a
  trunk that keeps moving (three rounds) stops the run. Where the plan did not name that branch to move, the
  run stops there and asks to be run again. Each head on the host must be one this run pushed; a head somebody else
  pushed stops the run before that pull request merges, and nothing is pushed over it.
- **A run that stops**, also one you stopped, pushes each open pull request's head that the host shows with
  the line again without it, and what is stacked on it follows, so each builds like any push. Only where the
  branch here is that head, or a restack of this run whose push was refused: a commit made here meanwhile,
  and a head somebody else pushed, stay as they are. A stop at a merge not known yet pushes nothing ("What
  the host answered").
- **A head left with the line** by a run that did not finish (the app closed) has no build said on it: the next
  run pushes it again without the line, and it builds. The plan says so, and does not stop at the build the
  base requires, which nothing else would start. Merged from the host's own page before that, its
  squash message can carry the line onto trunk and skip trunk's pipeline once.
- **Builds are read on the commit itself**, on every host, while the run waits: a pull request's own list may hold
  the pass of a head it had before. No build on that commit is no pass: the run waits, and stops after 3 minutes.
  For the same reason a run that may carry reads each pull request that had builds once more at its commit before
  it starts: one request for each. One that was run again since the plan carries nothing.
- A head this run pushed earlier whose build passed meanwhile is read once before the next restack, so a
  restack to the same files carries that build instead of starting another. Where its builds cannot be read
  then, the run stops there, as at any other read of CI: unread is not "no build passed".

The plan says which: **up to date: merging without rebuilding**, or **behind trunk: one build round first,
then merging without rebuilding**. Each step says whether its files are unchanged from the build that passed,
or change, and build.

### Behind trunk

Where the bottom of the stack does not sit on trunk as it is now, the whole stack is restacked onto trunk in
one push before anything merges, its builds run side by side and are waited for once, and then each step
merges as above, carried. Every pull request is pushed again, so where the repository resets approvals on a
push the run stops at the first that lost them: where the branch requires approvals, the plan says so. A stop
in this round is a stop before anything lands. Where the bottom's own restack conflicts, the plan stops there.
One that cannot be done for another reason (the bottom is somebody else's or not here, or a branch further up
conflicts) carries nothing: the stack merges as it did without it, each restacked one building.

## No build yet

A pull request's own list of builds can hold the pass of a commit it had before, and that says nothing of the commit
that merges. Nor does one that failed or still runs. So a merge, of a stack and of one alone, in the window, on the phone and in the command, reads the builds
of that commit (`forge/unbuilt.rs`, decided 2026-12-27). Where an older commit of it was built and the newest was
not:

- **Pushed less than 3 minutes ago:** the merge stops there and says "No build yet for the newest commit". It is no
  question: a build may still begin.
- **The host's own trouble locks nobody out:** 3 minutes after the push with none begun (a push of docs alone looks the
  same), or where the builds cannot be read, it says which of the two it is, and the button reads "Merge anyway".
  Only a person who read that merges it. In the command it is the usual plan and its `--yes=CODE`.
- **Nobody is told anything where it was meant,** and it merges as ever: the commit says in its host's own words that
  CI skips it (`hosts.md`), it has the files of a commit that passed, or the pull request never had a build.

The push is as old as git's record of origin's branch says, which a fetch makes younger and never older. Without one
it counts from when Murdock first looked at the commit and found no build (`unbuilt-seen.json` beside the undo records).

A merge waits for no build a person was told is missing, but looks once more: one that began meanwhile and has not
passed stops it, and so does one that cannot be read, where that is not what they were told. A branch it restacks waits
for its build as ever. The host merges what it was told to merge once the builds pass, or was asked for before ("Ask
again"), without this.

The wait ends at once where the pull request is declined or merged meanwhile, or its branch is deleted on origin before
the host shows the commit that was pushed. The stop says which.

The page of a pull request says the same words, in the window where nothing else holds the merge and on the phone
beside what else does, and lists the builds of the newest commit alone: none, where it has none. A failed build of an earlier commit marks no
stack in the home list either, but for one of a merged results pipeline, as whose it is costs a request. The host's list says which commit each build ran on, so the page of a commit that was
built asks nothing more. It asks again, one to three requests, where the list has none of the newest; once for each
merged results pipeline on GitLab, which names a commit of its own; and once for each head without builds on GitHub.
The window looks again by itself for the three minutes in which one may begin.

A merge costs one request for each pull request whose list has builds, a stack's side by side, and one on GitHub where the
head has none, as GitHub lists the head's alone. Files are compared here; each commit that has the same, three at most,
costs one more.

## The plan is the safety

- The plan writes nothing. It names the pull requests bottom first, what each lands, what is rewritten, and the
  first that cannot land with its reason. Only a yes to that plan runs it: if a commit, a target or a build is
  another by then, it is shown again (`--yes=CODE`). The code covers the title a squash gets too.
- **One pin from the plan to the end of the sync** (`effect::Agreed`): every branch that lands or sits on one, the
  commit it was at, and trunk as origin has it, never as it is here. The run and the sync after it restack, push,
  move and delete those alone. A branch that joined or got a commit since stays as it is with what sits on it, and
  is named; a sync somebody asks for takes it. What merged in a stack that this merge has
  nothing to do with is not named: the next refresh follows it. So no commit nobody was shown leaves this checkout. A stop over a
  commit made here says which branch got it, its title and that it was not sent. Where what
  follows could not be read there is no pin, and the sync leaves all of it and says so.
- **Everything it names is looked at once more before the first merge**: one read of the host's list and one of
  origin's branches (`git ls-remote`). A push, a commit here, another destination, a draft or a decline, on any of
  them or on a branch above that goes along: nothing runs, and it says what moved and who pushed. The window's card
  comes back with the new plan and keeps that sentence on top. Trunk moving is
  no reason, as the run deals with that. Where the list or origin cannot be read nothing runs. Origin is asked at the
  address a push goes to.
- **The host client's last read before a merge goes out** is held to the same pin: open, no draft, the branch it goes
  to, the commit, and for a GitHub stack every member's. What the host still leaves open is in `hosts.md`.
- **No stop leaves an open pull request on a branch that merged.** Each step points its pull request at trunk first,
  before the restack, the push and the wait that can stop it, and before this checkout says that it sits on trunk.
  The sync points any other that still goes to a branch that merged and is gone (`leave_what_merged`).
- **A merged branch is deleted on GitHub only at the commit that merged.** One with a newer commit stays there, and
  the report says so.
- **And never under an open pull request** (2026-12-23). It goes after the merge, or after the sync that moved what
  went to it. One that something still goes to stays on GitHub, and the card says which pull request it is. Bitbucket
  and GitLab are not asked to delete one that a teammate's goes to, where they would not move it (2026-12-30).
- **Whether they are deleted is the person's to pick** (the owner, 2026-12-30). The window and the phone have a tick,
  on at first and then as it was last left in this repository, pressed with a merge (`merge_picks.keep_branches`). The
  command deletes unless it is given `--keep-branches`. One tick is for here and for the host. Kept stays kept: the
  store has the branch with the number of its pull request (`Store::kept`), written before the host is asked, and no
  sync, clean-up or refresh deletes it. What sat on it goes onto its base as always. "Delete branch" takes it, and the
  next pull request of that name starts anew. Where GitHub deletes what merged by a setting of its own, the plan says so.
- **A worktree is the person's, or their tool's** (the owner, 2026-12-30). A second tick, off at first and then as it was
  left (`merge_picks.remove_worktree`), takes the clean worktrees of what merges, and what git ignores in them is named.
  Off, the folder stays and so does the branch it has open, here alone: the plan says so once, no sync deletes it, and
  Clean up offers it once the folder is gone. The command never removes one.
- Each one is looked at again on its own turn, for a push during the merge. The stop names who pushed: the
  committer of the newest commit, or "somebody" where that is me or cannot be read.
- It stops at a draft, a declined one, a build that failed, stopped or still runs, commits not pushed, a needed
  restack, a conflict, a newest commit not built yet (above), a host head that is not the commit that was read, a
  destination that is not the branch below, or a rule of the host (`merge-rules.md`). A pull request with no builds is
  not held.
- Approvals and the author are the host's to judge, not ours: Bitbucket counts no author's approval of their
  own pull request, so a gate here would lock a one-person repository out of its own stack.
- A stack of two or more that the host merges in one request (GitHub) waits for a restack when its base has
  commits it does not, whatever the method: the request would land it on a base no build of it saw. The plan
  stops there, and the run checks once more before it asks. One pull request alone goes on, as the host
  merges any (decided 2026-12-18).
- What is stacked above the one asked for is left open, and that is said before the merge.
- After what merged, the branches above are restacked, except after a fast-forward. One that lacks a teammate's
  commit is left as it is with all on it (`stacking-model.md` 22), and the plan says so.
- **What the plan says is what comes.** A branch that merged before, into one that had merged by then, never reached
  trunk: the plan and the sync ask the same judge (`stack/alone.rs`), say that it stays and why, and leave what sits on it.
- A branch that the merge has nothing to do with and that stays as it is anyway is not named, and the sync after the merge
  does not stop at it, but for a reason that came since (`Agreed::beside`). Its row in the list says it, and so does a sync
  that is asked for by itself. One that merged before is always named: the sync after any merge tidies all that merged.
- The sync after a merge restacks and points elsewhere only what was read for the window (`Agreed::follow`).

## While it runs

- **Merged means the host shows it merged.** See "What the host answered".
- **Stop** ends the run after the merge in hand. What merged stays merged, the rest are open pull requests
  again, and merging again plans what is left.
- Closing a page does not stop it. Closing the app does, so it asks first.
- **The merges and the sync after them are two flows**, each with its own report. A sync that stops is never
  told as a merge that failed.
- My open pull requests are tracked before the first merges: once one has, the host no longer says what sat
  on it, and the sync after it could not follow a stack nobody tracked.
- Tasks move only for the pull requests that landed, after the run. A fold moves none.

## What the host answered

A merge that was asked for has three ends (`forge::rules::Merge`), and only a read of the host after its
answer tells them apart (`rules::settle`). The stack run, the one request for a GitHub stack, the window's
single merge, the phone and the command all ask through it. No client says "merged" itself.

- **Landed:** the host shows the pull request merged, into the plan's base, at the commit the plan read.
  A host that shows no commit leaves none to compare.
- **Refused:** the host said no, or shows it merged somewhere else or at another commit. The run stops and
  says which. A read that fails before the request is sent is a refusal too: nothing was asked. So is a
  merge Bitbucket took and then failed, in Bitbucket's words.
- **Not known yet:** the host took the request and does not show it merged. Bitbucket answered 202 and is
  still pending after the last ask, or queued it. GitHub put it in a merge queue, is still merging, or
  stopped saying how it went. No answer came in time, or it broke off. The run stops there and writes
  nothing more, to the host, to origin or here: it points nothing at another branch, moves no branch (one
  pushed with a line that skips CI stays as the host was asked to merge it), asks for no further merge,
  counts none and runs no sync. It says one sentence, the same in the window, the command line and on the
  phone (`flow::Asked::says`): "Asked 2 minutes ago, and Bitbucket has not answered. #1 may still merge."
  The host's raw words go to the log and under the step. A window closes no tab for it.

What was asked is kept (`flow::Asked`: the pull requests, their commits and the base) and read again, never
asked again (`rules::look_again`). The window reads it with every refresh of the list, and every few seconds
while its card is open. A landing is then followed like one seen at once: counted, its tasks moved, the
checkout synced to what the card showed. A refusal is said, with everything that landed before it. The rest of a stack waits for a press. The window keeps it until it is
closed. The command says to run `sync` once the host shows it merged.

The repository remembers it too (`merges-asked.json` beside the undo records). A second press, from any
window, the phone or the command, reads the host before its first write (`stack::merge::run_as` and `one`).
While the host still shows the pull request open at the commit that was asked for, it says the same
sentence and writes nothing: no request, no push. A run that waited for a build looks there again before it goes on, as
it let others work meanwhile. It goes on once the host shows the merge made or
refused, or the pull request at another commit.

A request that never reached the host looks the same, so there is one way on that a person takes: "Ask again"
on the card, in the window and on the phone, or `merge PR --ask-again`. Nothing asks twice by itself. It reads the host first and sends nothing
where the merge was made or refused, or the pull request has another commit. Then it is the ordinary plan and
run (`run_as`, `one`), with three limits:

- It names the commit that was asked for, where the host takes one (`hosts.md`).
- It never moves or pushes a branch that was asked for: the first request may still be running and read the
  branch only when it merges. Where the plan needs that, it stops and names Restack. The new commit settles
  the first request. For the same reason a refused fast-forward is not tried by rebase.
- A refusal may come because the first request is running. The note stays, the host's words are shown, and
  the next press waits.

The phone's pull request says that its merge waits, each time it is read, and its Merge button reads "Ask again".
That plan is another one than a merge's, so a press on a plan read before does nothing.

What the report names as merged is what was read as landed, bottom first, up to the first that was not.
A second run on what already merged says so before it looks at trunk: "#1 and #2 are already merged into
main."

## Setting it up

Off in a repository until somebody sets it up (`[[repos]] stack_merge`, `stack::setup::needs`,
`murdock merge setup`). What it needs is told by how it is known:

- **Read from the host**, where the token may. Bitbucket shows merge strategies, merge checks and branch
  restrictions only to an admin token, which few people have and nobody should hand out for this.
- **Seen in the history** of the last 50 merged pull requests: one request to the host, and how each merge
  commit sits in local git. A strategy never used is *not seen*, not *not allowed*. A guess is said as one.
- **Asked when it merges**, whatever the setup says.
- **Checked by the person**, with the host's page linked.

## What it is not

Not a merge queue. Bitbucket's own queue is not stack-aware, and only its check is read (`merge-rules.md`).
It waits for the builds of its own stack and nothing else, owns no trunk, orders nobody
else's work and keeps nothing between runs. When trunk moves under it in a way it cannot follow, it stops.
