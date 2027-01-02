# Stacking model

The rule for everything in `crates/core/src/stack/`. Decisions keep their numbers: the code and the
oracles cite them.

Git lacks one fact for each branch: its **parent**, and the **base**, the parent commit it was last put
on. Restack is "replay `base..branch` onto the parent's tip, then record that tip as the base". Because the
base says which commits are the branch's own, the same step is right after the parent was squashed,
rebased, merged, amended or moved. Commits at the front that the parent already holds are skipped
(`Git::landed_prefix`). A branch has one parent and any number of children. Cycles are refused on write.
The base is never worked out from history.

## Decisions

1. **Two sources of structure.** The host's pull request destination is the shared structure, for anybody's
   pull request. The store adds what the host cannot hold: the base, local PRs and their text. Adopting a
   branch that has a pull request: parent is the destination, base is the merge base. Later too, the parent follows
   where an open one goes (38).
2. **Stacking is optional.** A branch on trunk is a plain pull request. Stack operations ignore an untracked
   branch.
   A pull request of mine that shares no commit with where it goes stays untracked, and stops no sync.
3. **Trunk is only an untracked parent.** A root may land on `release/1.2`. There is no single trunk.
4. **Ownership gates rewriting.** A branch is mine when I wrote its pull request, or it has none. One that is
   not mine is never rebased or force-pushed; say why. A token that cannot name the author may still push a
   plain fast-forward to an open pull request when the host's head equals `origin/<branch>` and is an
   ancestor of the local branch. It may not rewrite or retarget it.
5. **Sync** pulls trunk, retires what merged, reparents, retargets, then restacks and pushes **my** branches
   above what merged, now or in an earlier sync that left them: a branch whose base is no longer in its
   parent's history is restacked by the next Sync. A root that only fell behind trunk is left alone: behind
   is not broken. A declined pull request's branch is never deleted by itself. Where an open pull request of
   mine would conflict with its moved destination (asked with `git merge-tree`, in memory), it says so.
   It ends the same on every host: where one moved a pull request itself, to where the branch under it was
   merged, Sync puts it on the branch it now sits on (2026-12-22). A refresh leaves that one for the sync, which takes
   the merged branch away. One that a person moved elsewhere on the host takes its branch along (38). Where the branch it now sits on
   merged too, is gone from origin and has commits since here, it goes to where that one ended (2026-12-23). Sync
   says of each open one that goes to another branch than it sits on here, or shows commits that are not its own,
   and names one that the host closed with the branch under it.
   After a merge into another base, that base is brought up to date here and trunk is left alone.
6. **Merged is the host's word, then git's.** Where there is a pull request, its state decides. Without one,
   or with no host, the branch is merged when its changes are in trunk, which squashes pass too.
   - **Subsumed parent:** a child squash-merged onto the stack's base, with the parent's head inside what was
     merged, retires the parent (decline, delete). A child merged *into* its parent does not: the parent
     stays open and is brought up to origin. Nor does it where the parent got a commit after the child was
     cut.
   - **A worktree folder is the user's.** Nothing deletes one, clean or not, but a tick or a command that named it,
     and then without `--force`, so uncommitted work keeps it. A merged branch open in one stays with it
     (`Tracked::in_worktree`), said once; no sync deletes it later, and Clean up offers it. Nor does a refresh
     switch a checkout off a merged branch: that is a press. A branch git will not let go of is
     named and skipped, and does not stop the run.
   - An untracked branch whose merged pull request ended on its tip is done, not new work.
7. **Remote-changed guard.** Every push stores `upstream {branch, head}`, what origin took of it, and in
   `pushed` that it went and over what. A pull moves `head` alone.
   - **A push is exact** (2026-12-19). When a push, a restack or a fold is pressed, origin is asked, at the
     address that is pushed to, where every branch it may move is, with a pull request or without
     (`stack/exact.rs`). The push sends the commits that were here then, or that the restack made, each leased
     on that answer or on absence, and those pairs are what is judged: no branch is read again by its name. It
     is sent once. A lease origin refuses is not widened. Any answer but this git's own no is not known, and
     origin is asked what it took.
   - A branch with a commit on origin that the result would not hold stays, and the commit is named.
   - **A stranger's work is asked about** (2026-12-22). A pull request from a repository that is neither origin
     nor mine is never the pull request of a branch here: a sync, a fold, a merge and the list leave it and the
     branch alone. A push of any branch asks first, like the one below, where such a pull request is open and has
     the name of a branch that the push would make on origin, or has commits that would go up. It says whose, its
     number and how many of the commits are by others. Only commits that are here are compared. One that goes to
     the branch being pushed was taken in on purpose, and so were its commits that a branch under it has, where it
     goes to that one. What the project's own branches have is no stranger's. None of these asks. Nor do commits by others with no such pull request.
   - **A push is held against the pull request too** (2026-12-31). A commit can be the one that was shown and its pull
     request somebody else's by now. So a force push reads what is open right before it writes, and asks where somebody
     else has one from the branch, or one into it that shows other commits then. A plain push and a restack do not
     ask for that, as they are the everyday case: one of my own rewritten commits names the one into the branch in its
     plan, and `push` prints it. An undo that pushes reads the same (`stack/undo.rs`): it asks for somebody else's from the
     branch, and refuses, with what to do, where it would delete the branch that an open one goes into, or take off
     commits that one has, or where the host does not say whether it has them. A yes brings its plan made anew, so it asks
     the host once.
   - **What somebody took off stays off** (2026-12-20). Where somebody took a commit off a branch on origin and the
     one here still has it, a push would put it back. So every press that moves a branch and then pushes it leaves
     that branch, and what sits on it, where they are. It names the commit, does the rest, and says what to do:
     pull that branch to take it off here too, or push it to put it back on purpose. Where its open pull request is
     somebody else's it names the pull alone (2027-01-01): a push there may be refused. `Look::taken_off` is the one rule, for a sync,
     a restack, a merge of trunk into a branch, a stack merge, a rename, a push and a fold. What was dropped
     here too and comes again from the branch it sits on stays in the same way, until that branch is pushed. How
     a commit is known is in 24. Where origin cannot be asked, a restack goes on by what was last heard of it,
     and says so.
   - **A push puts back only what the person was told.** Any push that would put such a commit back, or make a
     branch again that somebody deleted there, prints that as its plan, changes nothing and ends with 3. It goes
     with the `--yes=CODE` it printed: a bare `--yes` does not count, and one more commit taken off is a new plan.
     Whether a fetch had heard of it does not matter. In the window and on the phone it is in the card. A push from
     a paired machine has nobody to ask, so it refuses and names the commit. `Look::refuse_untold` is the one place.
   - **A branch deleted on origin stays deleted there.** A sync or a restack leaves it, and what sits on it, and
     says so. Only a push of it, as above, makes it again. One whose pull request merged, or whose work landed, was
     deleted by the merge, and is not this. That origin had it is known by a push from here, by an earlier fetch
     or by its open pull request, whoever pushed it (2026-12-30). A sync says it in one line that is no failure, and
     points no other pull request at such a branch.
   - **A host's rebase is Sync's to take.** GitHub rebases what sits on a stack it merges. A push over that
     stops and says so. Sync takes the host's commits where they are ours on another base, the whole stack
     of them, and writes that down before it restacks anything, so a conflict after it leaves them here.
   - **Mine is what a push from here brought there first** (2026-12-23, `news` in `stack/exact.rs`). Only that may
     a push replace. Git's own record of origin's branch says it, or what the store noted of the last pushes
     (`pushed`), which has those that got no answer too. A teammate's commit stays theirs under mine, after an undo
     put it back, and where a checkout or a reset had it here. Every commit that is not mine must be here, by its
     change and its whole message, once origin's was taken in. Else it is news: the row says so, a push stops and
     names it, and Pull brings it in, or Force push names what it loses. A merge just as git makes it by itself is
     nobody's work. What cannot be told apart is somebody else's, so amending in a clone what was pushed from
     another one asks. What the host rebased and Sync took is as pushed from here: it was compared.
   - **What was on origin once is not mine to bring back** (2026-12-30, `own` in `stack/exact.rs`). Each commit
     here that origin lacks was there once, or was never sent. Pull takes off here what was there, also where a
     teammate only took my last commit off. Where nothing is left that was never sent, the branch is then exactly
     what origin has: nothing to push, no question. A restack of mine that was never pushed goes too, as it holds
     nothing of its own; one I reworded or changed is new work, and one I dropped here stays out where nobody took
     anything off, or is named as it comes back. Git's own record of origin's branch says what was
     there, whoever pushed it, from the last push from here on: what that push took off is not somebody else's word.
     A refresh, a push and a pull note with the stack where origin had it too (`seen`), as git's record expires, goes
     with a branch that is deleted there, and can be off. Such a note is nobody's act: it is no undo entry, and an undo
     leaves it. With no record at all it is of the tip alone, as nobody can say whose push took the rest off.
     - **No record is "not known", never "never sent"** (2026-12-30). Where neither goes back, without a gap, to a push
       from here or to such a note, and origin has something new, Pull says so and picks nothing: Enter does nothing
       until the person has, and the command asks with its code. The push after they kept theirs asks too (`kept`).
       Not where origin has the changes of all of mine still, under other words: nothing was taken off (2026-12-31).
     - **What a push would ask about, Pull offers.** A commit they took off that I reworded or changed since is there to
       take off, though origin has nothing new. A plain `pull` moves nothing and names `--theirs`.
     - **Only what the plan said goes.** Where somebody takes more off origin after it was read, Pull stops, moves
       nothing and asks to look again.
     - **Commits never sent have a choice**, theirs first: **Only theirs**, or **Theirs, and my 2 commits on
       top**. It opens with both where they go together, else with only theirs, so a conflict still leaves a way
       on. Only theirs names what leaves the branch, and `undo` brings it back. The command keeps both, or moves
       nothing; `pull --theirs` names what leaves and asks.
     - **A branch on top** goes onto their version without what they took off. What left its parent by **Only
       theirs** stays on it, but where one that they took off sits over it: a restack would bring that back too.
     - **Force push** stands beside Pull only with something that was never sent. Its menu item is always there.
   - **Taken off under mine** (2026-12-31, `lost_under` in `stack/exact.rs`). Where somebody took a commit off the branch
     mine sits on, and I have that one here, my pull request shows it as mine. The row of mine, the command and a sync end
     with the step: "Pull theirs, then restack mine". A push of mine asks origin after that branch too and names each such
     commit. It is not stopped: that they show is no loss of anybody's work.
   - **"The host rebased"** is said only where what is under a branch merged. The same commits on another base are
     somebody's restack else, and Pull takes them.
   - **Pull loses nothing made here unasked** (2026-12-23, `stack/pull.rs`). Where all that origin has more is from before
     the person rewrote it here, there is nothing to pull: no button, no name of an old commit as news, nothing
     written. Where somebody else's commit sits on such an old version, theirs goes on top of the branch here.
     Else what was made here goes on top of origin's. Every commit, mine or theirs, keeps its change and its
     message, or nothing moves and it says why: a conflict, a merge that would have to be moved, one change under
     two messages. It is worked out in memory, so a conflict never leaves the checkout halfway, and the branch and
     what is noted of it go in one step.
   - Knowing where origin is gives no leave to replace it: whose commits are there is judged first.
   - A tip our history holds is a fast-forward.
   - **Shared branches.** A lease does not protect history people already pulled. A push that would replace
     commits on trunk or a base is refused until a person says yes: in the app, by typing the name in a
     terminal, or with `--rewrite BRANCH`, which an agent passes only after asking. A paired machine's push
     never carries that yes.
   - **Everything is decided before anything is sent**: whose each pull request is, whether it merged, whether
     it needs a new base, and whether the destination exists on the host. A stack holding a branch Murdock
     must not touch stops with the remote as it was. Only the branch asked for may open a pull request.
   - Each stack goes up in one atomic push, so it goes whole or not at all, and `pre-push` hooks run once
     over all its refs. They get the commit's ID as the local name, and the branch as the name on origin.
     `push.followTags` sends nothing along. One origin refuses is named, keeps its restack here, and holds
     back no other stack. `--no-verify` is never passed.
8. **The record heals itself.** A branch that contains its parent's tip has its base advanced. One that does
   not contain its base is *diverged*: ask again, and never rebase from it. Rebasing and merging by hand stay
   legal.
9. **The merge strategy is picked for each merge**, from what the host offers. The model does not depend on it.
10. **Rebase or merge to catch up.** **Preview rebase** of one pull request straight on its trunk does either and
    remembers the pick (`[[repos]] sync`). A merge that conflicts is aborted. A stacked branch is always rebased.
11. *Replaced by 29.*
12. **A local PR's text** is the commits' until somebody writes it, and says so. What is written is kept in the
    store until the push hands it to the host. Emptied, it is the commits' again.
13. **The store is a commit log** on `refs/murdock/data`: every write is a commit with a message. A save writes
    its own changes field by field over what the ref holds by then, so two writers lose nothing: a title typed
    while a rebase ran and the base that rebase recorded both stay. A branch either side let go of is gone,
    whatever the other wrote on it. Read it with
    `murdock history` or `git log -p refs/murdock/data`. `git update-ref refs/murdock/data SHA` puts back the
    record alone and moves no branch; `murdock undo` puts back everything (30).
14. Not built: the stack listed in the pull request's description.
15. **Rename carries what is kept under the name** (2026-12-17). Without it an agent renamed five
    branches and re-tracked each local pull request onto its renamed parent by hand. `rename
    [BRANCH] NEW` (`stack/rename.rs`) is one `git branch -m`, so the ref, its reflog, its config
    and every checkout's HEAD move together, then one write to the store: the record (parent, base,
    title, description, reviewers) under the new name, every child's parent the new name, and the dismissed
    tip, the hop and `opens_onto` where they name it. The branch's artifacts move with it. A name that
    already has files from an earlier branch is refused.
    - **Here, undoable.** A branch only this machine has is renamed at once. `undo` reads which
      branches were renamed from git's own record of it, the reflog line `git branch -m` writes
      (`Git::renamed_from`), keeps it with the way back, and renames each back first, as one of its
      steps (`git/undo.rs`), carrying the files back; the store is taken back as any write is.
    - **On the host, asked.** No host lets a pull request change the branch it comes from: GitHub's
      `PATCH /pulls` takes `base` and never `head`, Bitbucket's `PUT` takes the destination, GitLab's
      `PUT` takes `target_branch` and never `source_branch` (what `update_pr_destination` uses on
      each). So a branch origin has is a plan that waits for a yes, and one with an open pull
      request also needs `--replace-pr` (the app's **Replace #N**). Without it the plan and what
      stays behind, counted (approvals, comments, builds), are printed first, `--dry-run` included,
      then the refusal. The host goes first and the rename here last: the new name goes up (leased
      on absence), the open pull request is opened again from it with the same title, description,
      destination, draft flag and reviewers, every open pull request onto the old name is pointed at
      the new one, the old one gets a note where it went and is declined (closed), the old name is
      deleted on origin, leased on the commit origin had (gone already is done; pushed to since stops it),
      then the branch is renamed here and pulls from origin's new name (`branch --set-upstream-to`). Deleting last keeps a host from closing
      anything by itself: GitHub closes a pull request whose head or base branch is deleted.
    - **Finished by running it again.** Origin is asked what it has, not the last fetch, when the
      plan is made and again before the first write; a branch ever pushed is not renamed while it
      cannot be asked. The host's pull requests are asked of it, never of the cache. Each step is
      looked for before it is taken: the new name on origin at the same commit, my open pull request
      from it and its reviewers, the note on the old one. A stop at any step, the host's answer
      refused or lost, origin's refused or lost, or the store here not written after the branch was
      renamed (planned again from the reflog's record, as what is left), is finished by the same
      command, to one open pull request and one note.
    - **What others do meanwhile.** Just before the old name is deleted the host is asked again what
      is open from it or onto it: anything stops the run, so the next plan shows it. Origin's old name is asked again just before the old pull request is closed; a push
      there stops the run. A push after that makes the leased delete fail. Either way, once the push
      is pulled, the next plan moves origin's new name on to it (leased on where it was), because my
      pull request from it, or the old name, holds that commit.
      The old pull request is read again right before it is opened again, and is copied as it is then. Before it
      closes, both are read once more, and both names on origin: a tip, words, a draft flag, a target or a reviewer
      the new one lacks stops the run with both open. What the new one was opened with is kept here, so a later edit of
      the new one alone stops nothing.
    - **What the host was told** is noted where every host write is (30), so `undo` stops there.
    - **Runs only what was shown** (32): the run plans again and compares `Plan::key` (the tip, both
      origin heads, what it does to pull requests, the one taken up, tracked and children).
    - **Not used:** GitHub's own `POST /branches/{b}/rename`. By GitHub's documentation on renaming
      a branch it retargets the pull requests *onto* the branch and closes the ones *from* it, so it
      keeps nothing the steps above do not, and Bitbucket and GitLab have no such call.
    - **Refused:** trunk or a base; someone else's open pull request (renaming would close it); more
      than one open pull request from the branch; a name git cannot hold beside another, here or
      on origin (`feat` and `feat/x`); origin's copy with commits this one has not, until pulled.
16. **The hop** checks out the stack's top and remembers where it left. It refuses over uncommitted work or a
    rebase, and stashes nothing. A second hop keeps the first starting point.
17. **A branch where work lands is a base**, not a link: a team's `test`, a release branch. It can be a parent,
    and a stack ends there. It is never adopted, given a state or pushed. Who says so, in order
    (`stack::bases`): the store's own link, the user's `[[repos]] bases`, the host's branching model or
    protected branches, then its life: two or more pull requests merged onto it, or it merged once and is open
    again. A name settles nothing. With no host, only the user's word and what the host said before count. A
    host that cannot answer leaves it a link and is asked again on the next read; a yes from its life holds for
    the session, a no for ten minutes.
    - **No merge deletes a base** (2026-12-27, `bases::Keep`), here or on the host, by any door, whether or not anything
      open goes to it now. Trunk, the user's bases and what the host protects always stay. Its life counts only for a
      branch that nobody tracked by hand: one adopted from its pull request is no link. What sits on it stays on it, and
      the record of it goes. The plan says "develop stays, because others build on it". Where the host cannot say, it
      stays too, the plan says that, and the next sync asks again. A person can still delete it. A pull request opened
      from a base on Bitbucket says there that the branch stays, for a merge on its own page.
    - **Nor one that a person kept** as it merged (`stack-merge.md`). It is done with all the same: nothing sits on it.
18. **Trunk with unpushed commits is a change too**, and its one action is a plain push, refused unless it
    fast-forwards. **Nothing ever forces or moves trunk** where it has commits of its own. A sync says so and
    goes on with the rest.
19. **A branch is a branch until a pull request says otherwise.** Its own commits are those no other ref has.
    The branches that hold the fork point are offered as destinations, nearest first, and **the user picks**:
    a list is not a guess. A *local pull request* has a destination and text in the store and no number.
    *Draft* is the host's flag. (For git: `--all` includes `HEAD`, and `--exclude` takes short names and binds
    to the next glob only.)
20. **A stack merges bottom first in one go** (`stack-merge.md`). Where one branch name has several pull
    requests, the open one speaks.
21. **A base ends a stack; only a link passes work up.** A list reads a branch as a base also when two or more
    items land on it, or it holds more than `MAX_STACK_RUN` commits of its own. Both only guess
    (2026-12-30): one tracked by hand with something stacked on it is a link however long it is, and a second item on a
    branch parts nothing that the store has stacked on it. One adopted from its pull request still ends by its length,
    or a merge of what is on `develop` would land `develop` too. The window and `stack` go by the same.
22. **A branch is measured against its parent's newest tip**: origin's copy when that is strictly ahead of the
    local one, else the local one (`Git::newest`). Restack goes onto that same tip and leaves the local parent
    where it is, so what needs a restack can be given one before the parent is pulled. The plan, a conflict's
    brief and the command name the copy it lands on, and list every commit that comes under the branch from
    there. A branch whose own copy on origin has commits it lacks here is pulled first: a restack or a push
    names them and leaves it, and what stacks on it, where they are. What sits on a parent that a fold
    changed and that does not have that fold here (24) waits for it in the same way, on origin or not. So does a restack of one that somebody took
    a commit off on origin, while it is still here (7). Untrack drops the
    store's entry and leaves the branch. With branches stacked on it, the app takes them along and says so, and
    the command refuses and names them.
    A push takes along what is under the branch, so the plan names each commit of the parent that is not on origin
    yet, and says to push the parent first to keep it out. One with an open pull request is not pushed by itself
    (2026-12-23, 38). So do
    a restack, a sync, a rename and a fold, which name the branch's own new commits too (`plan::first_seen`). A restack
    starts at the lowest branch whose parent moved: above it, the page leads there and offers no Restack.
23. **A parent that would swallow another pull request's commits is refused**, when tracking and before a push:
    the branch's history holds a tracked tip that the chosen parent does not (`stack::swallowed`). Name it.
24. **Fold** puts a branch into its parent because they are one change. A parent of one commit stays one, with
    its message; one of several gets the child's commits as they are. Either way the parent ends with the
    child's tree. The order is the safety: the plan writes nothing and runs only as shown (32). All that go to
    origin go first, in **one atomic push** (2026-12-20), which holds only while origin has the child as it was seen.
    Every branch here is read again just before it. Only then do they move here, the checkout only if it is still
    on the child, and no pull request is touched
    before that push is known to have gone.
    - Refused, or an origin that takes no atomic push: nothing moved, here or there, and the fold says so.
    - Not known, the fold is kept here and says what was not done and how to go on: what brings a branch here
      level first, then the push. It never guesses.
    - The folded branch got a commit, or another worktree took it up, as it was to be deleted: it stays, on the parent,
      and the rest of the fold is done.
    - Gone, but a branch here has a commit made meanwhile, or is in a folder git cannot move: that one stays where it
      is. The fold says what is on origin, what is here and the command that brings it level, with the folder if the
      branch is checked out in another one, and ends with 1. Where it is the parent, the child stays too.
    - Gone, but the parent has the fold **neither here nor on origin**, as it has no open pull request and so was not
      sent: the fold touches no pull request, keeps the child, names what it did not do and ends with 1. Nothing but
      the branches above has the child's work then.
    - **What sits on a parent that lacks the fold waits until the parent here has had it** (2026-12-20), whatever
      becomes of the parent: merged without it, declined, renamed, pushed over, gone here. `waits_for` is the one
      rule. A sync says why and what to run. While it waits, a merge of the parent from here is refused before the host
      is asked, and so is landing it, deleting it here and any other fold that would move what waits. The same fold
      again is not, and where that one stops too, what has the first one waits as well.
    - Gone, origin is asked once more where the child is. If somebody moved or deleted it since: the fold names it,
      touches no pull request, keeps the child here and ends with 1.
    - Gone, and none of that: the child's branch is deleted and its pull request told in one comment where the code
      went and declined. What was stacked on it, here or on the host, moves to the parent.

    With origin out of reach nothing is folded that the host knows of; the rest is, and says that origin was not
    asked. Refused: a parent that merged or that is a base. A child that is gone from origin is folded, said and
    with a yes, and is not made again there.
    It moves more than the two: what sits beside the branch and above it is restacked, and pushed where it has a
    pull request of mine (2026-12-19). One look at origin is of all of them. The plan names each with the commit
    it is at, and the run moves those from there or writes nothing. The plan itself refuses, and says why:
    - origin has a commit on one of them that this clone lacks (7);
    - somebody took a commit off one that gets pushed, or off the branch or its parent, and it is still here: a
      fold would put it back unasked, and a push of that branch does it on purpose (decided 2026-12-19: it
      stops). Every step on origin since the last push from here counts, or since the clone. What trunk or a branch
      under it has on origin is taken off nowhere. A commit is known by its change, and one amended or restacked
      by who wrote it and when, with its subject or a file. **Not seen:** one squashed into another here;
    - a pull request would go to the parent, which is not on origin and has none of its own to be pushed for: no host
      takes that. It names the parent to push first (2026-12-30);
    - one of them does not go onto the folded parent, or is checked out with something in the way;
    - the branch is checked out here and its parent in another worktree (2026-12-25): both would be on the parent
      after it, and a commit in one would take back, unsaid, what was committed in the other. One that takes the
      parent while the fold goes to origin leaves this checkout on the child, which stays.
    One lost commit goes on, said and with a yes: the branch lost it and has dropped it here, and one it sits on
    brings it. "Puts COMMIT back on alpha, which lost it on origin". A stop there could never be cleared.
    One that sits on a branch that stays where it is gets nothing of the fold, and the plan says no such thing of it.
    If the host already calls it merged, it is told and not declined.
    Not a merge on the host, and it moves no task.
25. *Replaced by 29.* A branch that a linked worktree holds moves with that worktree's files when it is clean.
26. **Delete branch and Clean up** are for what is merged, declined, diverged, gone from origin or held whole by
    trunk. Both delete only local branches. A pull request stacked on a deleted branch is retargeted on the host. An open pull request refuses. A linked worktree goes with its branch
    only when clean, what was stacked moves to the parent, and the tip is kept in the history. What is not
    merged names the commits nobody else holds, first. Clean up keeps the only copy of any work (37). It goes on past a branch that refuses and names it,
    and keeps one that somebody else's pull request goes to. The window, the phone and the command line offer the
    same ones (`stack::residue`), and a branch that has a row goes by what its row says.
    Clean up says why each may go (`stack/cleanup.rs`): its pull request merged, trunk has its work without one, it was
    declined, or its work is on another branch that stays. Only the first is chosen for the person (2026-12-30): in the
    window the rest starts unticked, and the command takes one only by its name. One that a worktree has open is in a
    group of its own, unticked, as its folder goes too. The phone takes all but those.
27. **No branch goes straight into trunk from here** (2026-12-29): `land` is gone from the command line, the window
    and the phone. A pull request is merged, or plain git does it.
28. **Where a new pull request goes:** first the upstream the branch was cut from, then the destination last
    chosen here, each only if it holds the fork point. A destination need only exist on origin.
    With no code host connected (origin is a folder, or no account reaches it), Push sends the branches to
    origin and opens nothing: they stay local pull requests, and the plan says so (decided 2026-12-15).
29. **A restack moves every branch or none.** All of it is replayed in memory first (`Git::replay`), keeping
    authors and dates, so the same replay gives the same commits. Then one `update-ref` transaction moves the
    branches and the files of the checkouts holding them follow; one that cannot puts all of them back. A
    conflict changes nothing and says which commit and files. A checkout that cannot take its branch's move
    keeps that branch and what stacks on it, and the rest moves (31).
    `murdock restack BRANCH --explain` shows it again. Nothing runs again by itself, and a rebase somebody
    started by hand is theirs to finish.
30. **A command says what it did to origin, and can take it back.**
    - Each pushed branch is a line: new, moved on, or force-pushed over N commits, naming those whose change is
      on neither side.
    - `murdock undo ID` shows its plan and asks, then puts branches, the stack and the checkout back, and origin in
      one atomic push leased on what the command left. Anything it would put back that moved since refuses it: a
      later write is not its to throw away. A later write to the store is kept.
      A branch that was untracked and is gone since gets no parent back: the undo is refused (2026-12-29).
    - **No half a stack on origin** (2026-12-23). Where one stacked on the branch would keep on origin what the undo
      takes off, it refuses and names that one. Undone from the top down each fits. A toast's Undo goes as soon as a
      later step makes the same check refuse it (`journal::overtaken`).
    - **A later step goes first** (2027-01-02). Where a later command of the same checkout moved the branch on, the refusal
      names it, with no plan before it: "u6 (restack) moved b after this. Undo u6 first" (`Entry::in_turn`).
    - **No ID, no undo** (2026-12-18). Every command that moved something ends with its ID. Without one the newest is
      shown, and only a person at a terminal is asked: the newest may be another's by then.
    - **The checkout goes back by one merge** of git's own, from the index the command left to the one it found
      (`read-tree -m -u`, asked first with `-n`). So what was staged is staged again, and what was staged or edited
      since stays. An edit in the way of it refuses the undo, and nothing changes. A commit touched no file, and
      its undo touches none: `HEAD` and the index alone (2026-12-18).
      How a git that was cut off left the index is worked out from the record, as it may hold what a person staged
      since. Where the record cannot tell, the undo is refused (2026-12-31).
    - **What the host was told** beside moving a branch is noted where that write is (`Cached::noted`,
      `forge/cache.rs`), also where no answer came. Then, as for a moved trunk or base, there is no undo: it changes
      nothing, and says what was told and how a person puts it right there. A command that only tells the host
      something, as an approval or a comment does, has no record and waits for nobody (2026-12-19).
    - **A sync after a merge** can be undone from the command line, and its plan names what stays merged on the host.
    - **One record for all.** What moves a branch takes a `Recording`, and only `journal::recorded` makes one
      (`git/journal.rs`). So the command, the window and the phone all write to one list, also where the work
      failed or stopped halfway, and each can put back what another did from that checkout.
    - **The record comes first** (2026-12-18). It is one file, `.git/murdock/undo/ID`, with a line for each step,
      written before that step: where each ref and the checkout are, and where they go. A command that cannot
      write it does not begin. So one that is killed, or that a full disk stops, has a way back like any other. The
      next command, and the window as it opens the repository, name it and the one command that puts it back.
      Nothing is put back or finished by itself.
    - **Its lines do not wait for the disk** (2026-12-29). A kill loses none of them. A power cut can take the last
      ones, with the branches moved all the same: a record without an end that was begun before the computer last
      started has no undo, and says so and how to reach the commits it kept. One stopped before its first step has no
      ref yet, and is not listed. An undo that goes on after such a cut looks again where the branches are; one that
      was itself stopped since the computer started leaves them alone. Forced to the disk are its name, so that no ID
      is given twice, and what its ref adds to git: that ref, the commit it names and the tree of what was staged. A
      ref that names a lost object stops every fetch. The commits a person made are as safe as git makes them.
    - **An undo is written down the same way**, and the same undo again goes on where it was stopped: what is back
      already counts as done. Git holds every local ref ready to go in one transaction while origin is pushed to,
      so origin's no changes nothing here.
    - **One at a time in a repository** (`git/lock.rs`): command, window and phone, in any of its worktrees, from the
      first thing read until the record ends. A second one says what it waits for, and after 30 seconds stops with
      nothing changed. Nobody has the lock while a person is asked or a merge waits for builds: what was read is
      read again after. A push and a fetch keep it, as what they act on must not move under them.
    - **A read writes nothing and waits for nobody** (2026-12-19), `--dry-run` too: `journal::reading` refuses what
      would move something. What a cut-off command left staged is read only under the lock, as that takes a copy.
    - **A record that cannot be read is never taken for none.** It is listed and says so, its refs stay, and its ID is
      not given again: the next one follows the highest of the files and the refs. It says the command that drops it.
    - **It takes back what the command moved, and nothing else.** Every git goes through one door, which writes
      down the refs its words say it moves (`git/moved.rs`). What moved meanwhile in another checkout is not
      ours and stays. Nor is what a person's hook moved besides: nothing tells it from somebody else's work.
      A branch somebody else moved between two of our moves has no way back, and the record says so.
      Where they moved or deleted the branch the command started on, the undo is refused, as what is staged is
      from before that (2027-01-02).
    - **What it needs is held**, the old tips and what was staged, by `refs/murdock/undo/ID`, one for each
      record, so no `git gc` removes it. While a command runs it holds every tip there was. The ref goes with its
      record, when 50 newer ones of the same checkout push that out. No list, picker, push or fetch here reads them.
    - `git push --mirror` sends those refs, staged work included, as it sends every ref there is. Nothing git
      keeps from it holds as well (tried, 2026-12-18): it sends per-worktree refs too, and `gc` forgets those
      of a linked worktree; a reflog is emptied by `git reflog expire`; `gc` passes over a `MURDOCK_HEAD`; a
      pack with a `.keep` would need the whole history in it.
    - **Never a teammate's commit.** Only what the tracking ref's log calls *update by push* is ours to take back.
    - `push --over` lists the commits origin loses and whose they are, and pushes only over the commit it showed.
    - **A deleted worktree does not come back**, only its branch. The plan names the files git ignores in it before
      the delete, as no commit has them.
    - Sync has an undo only where it told the host nothing. `sync --dry-run` runs the real sync on a copy, with a
      host that is told nothing.
31. **Uncommitted work never stops a sync, and is never lost** (2026-12-15). Every branch moves by its ref; a
    checkout that has one out brings its files along with every edit as it was: staged, unstaged, deleted,
    untracked and ignored. Git's own two-tree merge (`read-tree -m -u`, asked first with `-n`) decides whether
    it can. Where an edit, an untracked file or an **ignored** one is on a path the move changes or adds, that
    branch stays exactly where it was with what stacks on it, the rest moves and is pushed, and the report
    names the branch and the file. A merged branch checked out here goes to trunk with the edits, or stays.
    - Only Pull, and what rebases or merges in the checkout itself, needs it clean: a Sync by merge, the hop.
    - A stack merge stops before anything lands when a branch it restacks on the way is checked out with
      anything uncommitted, untracked or ignored files included, so it never stops halfway.
    - The branch left is restacked by the next Sync, once its checkout can take it (5).
    - Undo checks every checkout before it puts anything back, and moves them the same way, staged work kept.
      The branches here go first; a push origin refuses puts them forward again.
    - The plans, the merge card and `sync --dry-run` (its copy is given the same uncommitted paths) say it first,
      with the branch, the files and the folder, and only where a branch does stay.

    - **A submodule at another commit than the branch says is no work of mine** (2026-12-31, `git/submodules.rs`),
      where that commit is one its own remotes have and no file in it is changed: a pull of somebody's move leaves it
      there. Nothing waits for it, a line says `git submodule update`, and no submodule command is run from here. One
      with changed files, or with a commit only it has, stops what uncommitted work stops and is named as that. A push
      that puts one back to an older commit than origin's branch gives it names the submodule and whose commit moved it.
32. **What undo cannot take back from a pull request is shown, then done as it was shown or not at all**
    (2026-12-19, `stack/deed.rs`). A fold, a rename and a sync fix a list: which pull request closes or goes
    where, and how it was. The run reads each again just before it writes. One that is otherwise stops it there.
    - That list is of pull requests alone. The branches a fold moves are a list of their own, in its plan (24).
    - A fold and a rename also plan again at the press. If anything differs they write nothing, and the new plan
      is shown.
    - **What was shown cannot be left out** (2026-12-31, `git_door.rs`). Every function that writes to a branch takes
      it as a required value. Where nobody is shown anything, as with a refresh, the function is named in
      `SHOWN_NOTHING` with what holds instead.
    - **Mine that follows its merged parent does not ask**, for it has nowhere else to go. Every close asks, and
      every move of somebody else's.
    - A refresh writes only the first kind to the host. The rest it offers, once each, and a yes does only that
      one, in any order: what shows that a parent landed stays until that parent has its answer. The merge card
      names all that the sync after it does, and what the host moves by itself (2026-12-22); what turns up later is
      offered.
    - `sync` does the safe part first and asks about the rest one by one, each with a code made of all of it. A no,
      or nobody to ask, leaves that one and ends with 0: exit 3 would say that nothing was changed.
    - **A code is made of the text that was printed and of nothing else** (2026-12-19), so what a code stands for
      is in the plan: a close names the commit its pull request is at on the host, in every place that shows it,
      and a fold names each branch it moves at its commit here, and origin's where that is another.
    - A commit made on a branch while a fold, a sync, a landing or a delete runs keeps the branch
      (`Git::delete_branch`).
    - A stack that a fold or a rename links again on the host is in its plan and its answer, as for a push
      (`stack/links.rs`).
    - A close is offered only where the pull request goes where its commits landed.
    - **What a write rests on is read again right before it** (2026-12-31, `stack/still.rs`): who, from, onto, the
      commit, draft, words and whom it asks, as far as that write rests on them. A push to another target points a pull
      request there only where it still goes where it went as the plan was read, and else says from what to what. Ready for review is a yes to a head, a target and the people
      it asks. A comment is written over only where it says what was last read, as a title is. One that nobody read here is
      shown first, and the next save is over that. A host that does not answer stops
      the write.
    - **The last moment stays open:** between reading a pull request and writing to it a teammate can still change
      it, because no host takes an expected version.

33. **What origin no longer has** (2026-12-23). A refresh and a sync ask origin for every branch it has, and forget
    `refs/remotes/origin/x` of each it does not name, so a branch the host deleted leaves Branches.
    - Nothing is forgotten where the ask fails, where the answer lacks trunk, or where a fetch is set up to put
      other names than origin's own branches there.
    - One stays while a branch here has its name, or where it moved since it was read.
    - A commit nothing else holds is kept under `refs/murdock/gone/`, by the time and its number, for 90 days, as long
      as git's own reflog: `git branch NAME COMMIT` has it back. A sync or a refresh after that lets go of it. Undo has
      no part in this.
34. **A parent that is gone** (2026-12-26). A branch whose parent is neither here nor on origin was left behind by
    somebody deleting that one outside the app. It is read from its recorded base, or from where it left trunk where
    it no longer contains that.
    - Nothing moves or deletes it by itself. A sync names it and goes on; a restack, a push onto the parent and a
      sync of its pull request refuse, and name the two commands that solve it.
    - **Put on** says where: where its open pull request goes, else where the parent landed, else the nearest that is
      left of what was under the parent, else trunk. Never where it would swallow another (23).
    - Where that has all the branch was built on, the base stays and it is restacked with its own commits alone. The
      host's word counts once its merge commit is there here too, else git's (6). In doubt it takes the parent's
      commits along, named first: they may be the only copy.
    - Never said of a parent it had nothing of, nor where its recorded base is not in it any more, as after a rebase
      by hand: all its commits count as its own then, and the plan says so.
    - Deleting a branch whose parent is gone hands those commits to its children the same way, unless it merged itself.
    - It keeps its title and description. **Remove local pull request** is an untrack: the branch and its commits stay.
35. **Declining one others stand on** (2026-12-28). Each open pull request that goes to its branch goes onto what it
    went onto, on the host and in our record, and only then is it declined. What stands on those stays. A branch on it
    that has no pull request yet goes too, in our record, once it is declined.
    - **Its commits always go on in what stood on it** (2026-12-29). After a decline that was not refused, every commit
      of the declined one is in the pull request above it, or the question had said that it is not. Its commits are the
      newest there are: on the host, and here where they are not pushed yet.
    - One of mine that would go on without some of them stops it before anything is written, with what helps: restack
      it, push it, pull the declined one first, check it out where it is not here, or fetch the declined one where
      that is not here. The window does the first three by their own plans and asks again. Nothing is restacked
      unasked. Where origin does not answer and nobody knows what mine has, it stops too. A teammate's, or one left
      where it is, stops nothing: the question says what it lacks, and names the commits that no other open pull
      request has.
    - Once they are moved the host and origin are asked again (2026-12-31): where somebody pushed to the declined one or
      pointed it elsewhere meanwhile, or rewrote one that went, it stays open and gets no note.
    - Stopped half way and run again, it names what the declined one got since and those that went do not have.
    - The declined one gets a note, "Declined. Its commits go on in #2.", if what went on has all of them. It is left
      once. Where the host does not take it, the decline stands and the answer says so.
    - **Why** (2026-12-30) is optional. It goes along where the host takes one, and else is a comment right before the
      decline, with the note in the same one. Where the host refuses that comment nothing is declined, and where it then refuses the decline the comment goes again. Where it took the
      decline and does not say the reason back, that becomes a comment, and if that fails too the answer has the words. One
      reason stands on each of a whole stack.
    - Clean up keeps a declined branch with the only copy of its work, by the one rule in 37.
    - No branch moves and nothing is pushed, so they keep its commits: the question says how many. Their base is where
      they left the new parent, so a later restack keeps those commits too.
    - One of somebody else's goes only on a yes that names it: the tick is off, a command ends with 3. The same where
      the host cannot say whether others build on the branch. Unticked, or `--alone`, only the decline is sent.
    - Where the branch is one others build on, or another open pull request comes from it, nothing goes elsewhere.
    - The host refuses one: nothing is declined. It refuses the decline after that: what went stays where it went, and
      the answer says so. No undo is offered.
    - The page of the first that stood on it, in the stack's order, comes in its place at once, moved or not.
    - GitHub takes its own stack apart when a base changes; what is left of a line is linked again,
      and one beside it takes the place of none. A push, a rename and a fold choose between the two the same way.
36. **A whole stack, and the branches on origin** (2026-12-30). A decline offers "Only #1" or "The whole stack (3)":
    every open pull request joined to it by where each goes, from the lowest up. It ends at trunk, at a base, and at a
    branch that two are open from. Nothing goes onto what is under it, and the question says that the work is then in
    no open pull request, or in whose it still is.
    - From the top down, each read again first. It stops at one the host refuses or that changed, so none is left
      on a declined one, and the same again goes on from there. A command on one that the run declined goes on with
      the open ones under it, where the host leads to one stack alone. Else it does nothing and names an open one. It
      never takes a teammate's for the one that was picked.
    - Somebody else's stays open and is named. It is declined on a tick of its own; a command needs `--theirs` and a
      yes by code. The pull request that was pressed needs neither, whoever's it is.
    - **"Also delete … on origin"** is off until ticked, names the branches, and works for only the one too. Each goes
      right after its decline, leased on the commit that was shown. No branch here goes, and the answer says so.
    - A branch stays on origin, named with why, where: the branch of that name here lacks a commit it has there, or is
      not here; it is trunk or a base, or the host cannot say; another open pull request goes to it or comes from it; a
      branch here with no pull request yet sits on it; it is somebody else's in the stack, or a declined one of theirs came
      from it (a run that stopped may have declined it); origin or the host does not answer. A fork's is never touched. What it rests on is asked again right before the delete.
    - With no checkout nobody knows what is only there, so nothing is offered.
    - A delete that origin refuses leaves the decline standing, and the answer says so. One that waited for an answer
      that did not come is offered by no later run. So the command gives the `git push` for it, leased, and so does the
      history of a run that changed a branch. No undo is offered: a push of the branch puts it back.
37. **The only copy of any work stays** (2026-12-30, the one rule in `stack/alone.rs`). A sync, a refresh and Clean up
    delete a branch here only where its work is on a branch that stays: one here, or one on origin as origin is read
    then. Or where it has none. "Merged" on the host is not enough: a teammate may since have pushed the branch it
    merged into back past the merge, or deleted it.
    - Its work is there by its commits, by the commit the host made of them, or by the same change in trunk, in what
      it sat on or in where it went.
    - One that merged with a commit that is not here (a teammate pushed last, or the stack was merged from the top on
      the host's page) has landed where its merge is on a branch that stays and what is here went into it: its change
      is found there, or the host lists its commit in the pull request. A teammate may have pushed it away before the
      merge, and then it is only here and stays. The host is asked for that list only where git finds neither, and
      where it does not answer the branch stays. What of it origin never had from here is a new draft. The list reads
      it as merged, and offers no pull request for it.
    - One that is kept has one line that says why and names a step that clears it. The window says it in about two
      lines, the command with every reason. What sits on it stays where it is, as a restack would take the work out
      of that.
    - Where only a branch on it still has the work, deleting it lets that one keep the commits as its own.
    - One that has the work only from an old parent does not count as staying: the same clean-up restacks it off that
      (2026-12-31).
    - A sync does not restack a branch off the last copy of what merged and went from here (2026-12-31), as where a teammate
      has since taken that off trunk and off its branch. It stays with what sits on it, and one line names the commit.
      Restack it to let the commit go, or make a branch at it to keep it. Whatever a person asks for that takes a
      branch off such a commit names it: a restack, the pull request's own sync, a fold, and a pull where origin's
      copy was rebased off it, which a sync does not take by itself (2027-01-01). The merge window says what stays.
      Where the merge commit the host names is in trunk still, nothing more is looked at, so no everyday merge stops by it. Where origin does not
      answer it stays too, and says that nobody can tell. A merge that would restack such a branch on its way stops
      before it, with the same line.
    - One that merged and has commits since is a new draft of those alone only where what merged is on a branch that
      stays. Else all of it is still its own, and it says so (2026-12-30). The restack that takes what merged off it may
      come later than that look, as after a refresh, and looks again: it stays by the rule above where somebody took
      that off in between (2027-01-02). One that was declined landed nowhere, so with
      commits since it keeps all of them, and so does what sits on it, and a sync says so.
      What sits on it is no such branch, also where the host merged it into that: a restack takes the work out of it
      (2027-01-01).
    - A worktree whose branch merged stays with the only copy of its work, as where the merge was taken off again.
    - Where origin does not answer, or git cannot compare the two, it stays, with a sync and with Clean up. A refresh keeps the same branches and says nothing.
    - A sync asks origin beside the pull requests, and once more right before the first branch goes (2026-12-31): a merge
      may be taken off again in between. Where trunk has lost a commit by then, or origin gives no answer, what merged
      stays, and says to sync again. New commits on trunk are
      taken in first, so what sits on one that merged just then goes onto a trunk that has it.
38. **Where an open pull request goes is the host's word** (2026-12-30, `stack/placed.rs`). After a decline, or a
    change on the host's page, the parent here was old, and the next push of anything above planned to point a pull
    request that others were reading back at it.
    - Its destination changed there since it was last known here (`on_host` in the record): the parent here follows,
      at the next refresh, sync, restack, fold or push. The record moves, no branch does, and its own commits are
      counted from the new place. One line says it. A plan, a row and a merge read it the same way and write nothing.
    - A person moved the branch here since, and the host's is as it was: their wish stands, and the push of that branch
      says the change and asks. No other push does it.
    - Both changed, or the record is from before and does not say: nothing is guessed. A sync says both places, a push
      of it changes nothing. The command line names the two `track` commands that settle it. The window and the
      phone have both answers on the push itself, and go on to its plan (`docs/ui-flow.md`). A move that a sync made
      by itself is no change of the host's.
    - Where the host does not say what became of the branch it sat on, nothing is followed and nothing is written
      down. A push stops there. Everything else goes on by the record as it was.
    - Not followed at once: a move that a merge on the host made, which the sync does as it takes the merged branch
      away; one onto a branch that is not here, until a fetch; and one that would put a branch on itself.
    - **A push stops going down at the first open pull request under it.** That one and all below are not pushed, not
      opened and not pointed elsewhere, as nobody named them. What is between, with no open one, opens with it, and
      the plan says each. `push --all` names them all. "Push the stack" counts what goes by the same rule.
    - **`push BRANCH` or `push 12` is the same push from anywhere** (2026-12-30): nothing is checked out and no file
      moves, in no worktree. Several names have one plan and one yes. One that cannot go keeps back all of them, where
      `push --all` leaves that stack out: these were asked for. A teammate's pull request goes up by itself only.
    - `push --onto OTHER` names another place: its pull request goes there, and the branch sits there from then on.
    - Where the host does not answer, a push stops. A restack goes by the record.

39. **A name on origin that is another branch now** (2026-12-31, `stack/reused.rs`). Mine merged, its branch was deleted
    there, I have a commit never sent, and somebody pushes new work under that name. Pull put mine on theirs, and the
    next push sent it to their branch.
    - It is another where what origin had last (`upstream`) landed in its parent or in trunk, and origin's holds none of
      it but by way of those. Work that goes on from where mine ended is not. Git and the record say so, so it is known
      with the host away. What a push sat on is kept beside it (`Upstream::base`), as a sync moves the branch's own base
      to what landed. A push, a pull and a restack ask origin after trunk too, only where origin's could be another.
    - Status, Pull and a push say it and stop. The first way offered is a new name for mine: `rename` then leaves origin's
      as it is, tells the host nothing, and the new name starts as one that was never pushed. Then only theirs, or both.
    - With nothing of mine that was never sent a pull just takes theirs, as all of mine landed.
    - Not seen: mine merged with a commit of somebody's on it that was never here. Git cannot tell that from work that did
      not land.

### Branch states the UI must show

What each means and its one action is decided in `state::state_of` and asserted in
`crates/core/tests/state_decision.rs`. Rules on them are in `ui-flow.md`. A state that names a problem says
whose it is to fix, and one on somebody else's branch offers no rewrite.
