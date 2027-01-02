---
title: "Stacks: pull requests that build on each other"
nav: Stacks
description: "Choose a base, review one change at a time and merge a stack on GitHub, GitLab or Bitbucket Cloud. See when a branch needs a force push."
section: using
order: 1
covers:
  - "docs/stacking-model.md#branch-states-the-ui-must-show"
  - "docs/ui-flow.md#one-state-per-branch-one-action"
  - crates/desktop/src/cli/safe.rs
  - "docs/stack-merge.md#the-plan-is-the-safety"
  - "docs/stack-merge.md#while-it-runs"
  - crates/core/src/stack/setup.rs
---

A stack is a chain of pull requests. Each one builds on the one below it. You can ask for review of the first change while you work on the next.

Suppose a service sometimes receives the same webhook twice. You want to remember each webhook’s ID, skip repeats and count how often that happens. Give each change its own branch. Open the first pull request against `main`, the second against the first branch and the third against the second branch. The branch directly below each change is its **parent**.

```text
main
└─ #1  Save webhook IDs
   └─ #2  Skip repeats
      └─ #3  Count repeats
```

A reviewer opening #2 sees the code that skips repeats. The code that saves IDs is already on its parent, so it stays out of that diff. Murdock records the parent and the commit you started from in the repository’s Git data.

[GitHub](#github), [GitLab](#gitlab) and [Bitbucket Cloud](#bitbucket-cloud) handle the merge differently.

## Where a stack ends

The **base** is the branch you want to merge the stack into. In this example it’s `main`.

Suppose your team merges into `test`, then opens a pull request from `test` to `main`. Without a base set at `test`, Murdock can include that pull request at the bottom of your stack. Mark `test` as a base to merge your changes into `test` and leave its pull request to `main` open.

Open a stacked pull request and choose **Set up** under the stack. **Bases** lists the trunk and any other bases you’ve added. If a branch is missing, choose **Add base…** and enter its name or a pattern like `release/*`.

Murdock suggests the branch this stack lands on and branches that several open or recently merged pull requests target. A branch can appear here even if it has a pull request of its own. Choose **Add as base** to accept a suggestion. You can also type a name before the branch exists.

Base edits save immediately, even if you choose **Not now** for stack merges. **Undo** reverses the last edit. Removing a base leaves the branch in Git. You can edit the same list in **Settings → Repositories → Bases**.

## Merge

Set up stack merges once per repository. Check the merge methods and rules on the host. Recent merges give clues, but the host decides what it allows today. **Turn on stack merges** saves your choices. Nothing merges until you confirm a plan.

On #2, choose **Merge 2 PRs** to land the first two changes. With one squash commit per pull request, the result looks like this.

```text
main ── Save IDs ── Skip repeats
                    └─ #3  Count repeats
```

Now #3 targets `main` and stays open for review. **Merge whole stack (3)** would include all three. Check the destination, the last pull request in the plan and the branches that will be rewritten.

From a terminal, `murdock merge setup` shows what to check. After setup, `murdock merge --dry-run` previews the current branch and the ones below it. Use `murdock merge BRANCH` to choose another top. Read the plan before saying yes.

### One commit or every commit

**One commit** squashes each pull request separately. If #1 has four commits and #2 has two, you get two squash commits. The host may also add merge commits.

**Every commit as written** keeps the individual changes. A fast-forward moves the base to the last commit and preserves all six IDs. A rebase replays commits on a new base and gives them new IDs. On GitHub you won’t see this choice. Murdock picks a [merge method for the group](#github) and shows it in the plan.

### When a branch needs a force push

After a squash, #2 still contains the original commits from #1. Often Murdock can point #2 at the base and merge it as it stands. But suppose #1 changes a timeout from 5 to 10 seconds and #2 changes it back to 5. Compared with the old base, #2 looks like it made no change. A merge could silently leave the timeout at 10.

Murdock rehearses the squashes. If a change would disappear or conflict, it plans to rebase that branch and the branches above it, then [force push with a lease](#force-pushes). A branch above your chosen top can be rewritten even though its pull request stays open. If a different branch needs to move, or someone pushes new work, the run stops for a new plan.

Murdock looks at every pull request in the plan once more before the first merge. If somebody pushed to one, or it goes somewhere else now, nothing merges. You see what moved, who pushed and the new plan. If Murdock can’t reach your Git remote to check, nothing merges either.

### Builds, approvals and Stop

If someone changes a pull request’s destination, Murdock stops when it sees the new destination, unless it’s already the planned base. A draft, a conflict, an unpushed commit or a build that hasn’t passed can hold up the merge. So can a newest commit that [has no build yet](/docs/review#what-a-merge-still-needs). When a restack force pushes a branch, the host can start new builds and dismiss approvals on that pull request. Check the host’s rules for the base. Run `murdock pr 2 checks` to see what the host reports for #2.

**Stop** ends the run after the merge already in progress. Anything merged stays merged. On GitHub that one request can cover the whole group. Check the host before trying again. Closing the page leaves the run going.

Murdock calls a pull request merged only once the host shows it merged into the planned base. If the host accepts the request but hasn’t merged yet, Murdock stops and tells you the pull request may still merge. That can be a merge queue, a slow merge or a lost reply. Check it on the host before merging again. Murdock changes nothing until then. It looks again when the list refreshes, and once the host shows it merged it cleans up as after any merge. If the host never got the request, press **Ask again**, or run `murdock merge PR --ask-again`. Murdock reads the host first and shows you the plan. It never asks twice by itself.

After merging, Murdock cleans up (the same as [`murdock sync`](#sync)) to bring your checkout up to date and restack the remaining branches. It touches only what the plan showed. A branch you added or committed to since then stays where it is, and Murdock names it so you can run `murdock sync` again. If your commit is on a branch that was still to merge, the run stops there: push the branch, then merge the rest. If the cleanup stops, finish it. If only #1 merged, fix what blocked #2 and preview the remaining stack. [Undo](#undo) cannot reverse either operation.

A merge deletes the branches it merged, on your computer and on the host. To keep them, untick **Delete the branch** in the app or on the phone, which remember it for the repository, or add `--keep-branches` to the command. A branch you kept stays until you delete it yourself. If GitHub is set to delete merged branches, it still deletes them there, and the plan says so.

A worktree stays unless you tick **Remove the worktree**. Its branch then stays on your computer too, and **Clean up** offers it once the folder is gone. The command never removes a worktree when it merges.

## GitHub

Keep all branches in the same repository. Murdock links the pull requests above your base into a [GitHub stack](https://docs.github.com/en/pull-requests/get-started/about-stacked-prs). If linking fails or GitHub shows a different group or base, Murdock stops before asking GitHub to merge.

Adding a base in Murdock leaves an existing GitHub stack intact. If GitHub’s stack still includes `test → main`, merging the top on GitHub would include that pull request too. To separate them, use [`gh stack unstack`](https://docs.github.com/en/pull-requests/reference/stacked-prs-cli-commands#gh-stack-unstack) with the stack number Murdock shows. This removes the stack from the GitHub CLI’s local tracking and unlinks the pull requests on GitHub. Check for [queued or merging pull requests](https://docs.github.com/en/rest/pulls/stacks#remove-pull-requests-from-a-pull-request-stack) first. They can stay linked. Then preview the merge into `test` again.

Murdock [asks GitHub once](https://docs.github.com/en/pull-requests/reference/stacked-pull-requests-apis-and-webhooks) to merge the highest pull request you chose. GitHub includes the open pull requests below it. Murdock prefers rebase, then squash, then a merge commit, depending on the methods available.

[GitHub checks the group](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/merging-stacked-pull-requests) against the stack base. Each branch must build directly on the one below it. If the base has commits your stack doesn’t, Murdock stops before asking GitHub and tells you to restack. One pull request on its own still merges.

If the group goes into a merge queue, or Murdock stops waiting for a reply, the merge can still finish on GitHub. **Stop cannot recall that request.**

## GitLab

Murdock asks GitLab to merge one **merge request** at a time, bottom first. It targets each one at the base before merging it and sends the [source commit ID](https://docs.gitlab.com/api/merge_requests/#merge-a-merge-request) so GitLab can reject a tip that changed.

Check the project’s [merge method](https://docs.gitlab.com/user/project/merge_requests/methods/). To keep every commit in a stack merge, the project must allow fast-forward merges without squashing. With **One commit**, each merge request produces a squash commit. The **Merge commit** and **Merge commit with semi-linear history** methods also add a merge commit for each one. After a push, [approval settings](https://docs.gitlab.com/user/project/merge_requests/approvals/settings/) determine which reviews still count.

## Bitbucket Cloud

Murdock retargets and merges one pull request at a time, bottom first. On Bitbucket Cloud it can reuse a passing build after a restack when every file is unchanged. See [when a build can be reused](/docs/bitbucket/merge-a-stack) or [make the webhook stack step by step](/docs/bitbucket/stacked-pull-requests).

## Read the stack

Each branch shows its current state and, if it needs work, one action.

```sh
murdock branches
```

```text
  ais-checksum #144 → main  draft
  debounce-cleat-disconnects #142 → main  approved  → Merge
* count-slack-lines #143 → debounce-cleat-disconnects  needs restack  → Restack
  lamp-after-dark → main  local · 1 commit  → Push & create PR
  redraw-one-row #139 → main  review requested  → Review
```

| State | Means | Action |
|---|---|---|
| `local` | no pull request on the host yet | Push & create PR |
| `open` | waiting for review | |
| `changes requested` | a reviewer asked for changes | |
| `draft` | the host holds it as a draft | |
| `review requested` | a teammate's, waiting for you | Review |
| `approved` | ready | Merge |
| `1 commit not pushed` | you have commits the host does not, also when somebody deleted the branch there | Push |
| `rewritten, not pushed` | you amended or rebased commits the host already has | Force push |
| `1 commit not pushed · main has 3 new commits` | both. The push sends your commits as they are | Push. Preview rebase stands beside the news |
| `needs restack` | the branch below moved | Restack |
| `main has 3 new commits` | your branch does not have them yet, and nothing conflicts. A draft says `draft` first | Preview rebase, or Preview merge if you picked that. It shows each step first |
| `conflicts with main` | a merge would conflict | Restack, when it is stacked |
| `conflict` | a rebase stopped halfway | Resolve |
| `1 commit behind origin` | origin has commits on top of yours | Pull |
| `changed on origin` | somebody else pushed to it or took commits off. Pull makes yours what they have. Commits you never pushed go on top, or you leave them out | Pull |
| `billing changed on origin` | a teammate took commits off `billing`, which yours sits on. Your pull request still shows them as yours | Pull `billing`, then restack |
| `merged as #7 · another billing on origin now` | yours merged, and a teammate pushed a new branch under the same name | Rename yours, or pull theirs |
| `diverged` | it no longer contains the commit it started from | Re-track |
| `x is gone` | `x`, the branch below, was deleted | Put on `main`, or where `x` landed |
| `declined` | the pull request was declined | Delete branch |
| `merged` | done; Murdock deletes the branch, unless you kept it or a worktree has it open | |

In the app the action is the button on the pull request's page, and the first item in its row's menu.

## Make a stack

| Command | Does |
|---|---|
| `murdock create NAME -m TEXT` | starts a branch on this one, and commits what is staged |
| `murdock track PARENT` | adds a branch you already have, or moves it to another parent |
| `murdock push` | pushes this branch, with [a new title or description that waits](/docs/review), and opens its pull request if it has none. Branches below go up too, down to the first with an open pull request, which stays as it is |
| `murdock push BRANCH…` | does the same for the branches or pull request numbers you name. You need not check them out |
| `murdock push --all` | pushes every branch that has something new, and opens every local pull request, parents first |
| `murdock push --onto BRANCH` | pushes this branch alone, and opens its pull request onto that branch or points it there |
| `murdock up`, `murdock down` | checks out the branch above or below |
| `murdock rename NEW` | renames this branch. Its local pull request moves with it, and the branches on it stay stacked on it |

Opening a pull request asks for confirmation, unless [agent setup](/docs/agent-setup) says finished changes go up as drafts and the push does no more than open them. An ordinary push to your open pull request does not, unless it points it elsewhere or puts back what somebody took off on origin. A push to somebody else's always asks. In a script, a command waiting for confirmation exits with code 3. Check the plan, then repeat the command with the `--yes=CODE` it printed.

A branch only your computer has is renamed at once, and `murdock undo` with the ID it printed puts the old name back. A pushed branch asks first. Murdock needs to replace any open pull request on it. If it has an open pull request, the rename is refused until you add `--replace-pr`, and the refusal says how many approvals and comments stay on the old pull request. With it, Murdock pushes the new name and opens the pull request again from it, with the same title, description and reviewers. It points the pull requests on top at the new name, declines the old one with a note and deletes the old name, then renames the branch on your computer. If somebody edits the old pull request or pushes to it meanwhile, the rename stops before it closes anything. If a step fails, run the same command again to finish. In the app, use **Rename…** in the branch's menu. A pushed branch shows its plan first, and the button names the pull request it replaces. If your branch merged and a teammate has since pushed another one under its name, renaming yours leaves theirs alone.

## Restack

```sh
murdock restack
```

Run this on the branch you changed. Murdock rebases that branch and the ones above it onto any parents that moved. If a branch further down needs a restack too, it says which. It works out the whole rebase before moving a single branch. A branch with commits on origin that you don't have, fetched or not, is left where it is, with everything above it, until you pull it. On a conflict it names the file, shows both sides and prints the `git rebase --onto` line to run by hand.

## Decline

```sh
murdock decline 1
```

Decline #1 when its work should go on in #2. **Declining keeps the upper pull request. Folding keeps the lower one**: `murdock fold` puts the commits of #2 into #1 and closes #2.

1. Murdock shows what moves: #2 goes onto the branch #1 went onto and keeps the commits of #1. A branch on top with no pull request yet moves too.
2. Say yes. #2 changes its target on the host, and then #1 is declined. No branch is rebased or pushed.
3. #1 gets a note that its commits go on in #2.

If you changed #1 and #2 does not have the newest commits yet, nothing is declined. Restack and push #2 first. The app has a button for it and then asks again. The same goes for a commit that somebody pushes to #1 while #2 is moved: #1 stays open.

If one of the pull requests on top is somebody else's, it moves only when you say so: tick it in the app, or repeat the command with the `--yes=CODE` it printed. `--alone` declines #1 and moves nothing else. In the app, the pull request that stood on it opens next.

To give up all of it, pick **The whole stack** in the app, or add `--stack`. Every open pull request of the stack is declined, from the top down, and nothing changes its target. The work is then in no open pull request. If it stops halfway, run the same command again. Somebody else's in the stack stays open unless you tick it, or add `--theirs`.

Write why in **Why (optional)**, or add `--reason TEXT` or `--reason-file FILE`. Bitbucket keeps it as the reason of the decline, and the pull request’s page in Murdock shows it with who declined it. On GitHub and GitLab it is a comment. Of a whole stack, each one gets the same words.

**Also delete … on origin** in the app, or `--delete-branches`, deletes the branches of what is declined. It is off until you pick it. The branches on your computer stay, so `git push origin BRANCH` brings one back. A branch stays on origin if it has a commit that yours lacks, if another open pull request needs it, if others build on it, or if a teammate once had a pull request from it that was declined. Murdock says which and why. If the host gave no answer, the command prints the `git push` that deletes it.

## Sync

After a merge, one sync updates the rest of the stack on your computer and on the host.

To bring changes from the target branch into a single pull request, the host’s button is enough. Look for [Sync now on Bitbucket Cloud](https://support.atlassian.com/bitbucket-cloud/kb/bitbucket-cloud-pull-request-unable-to-sync-branch/), [Update branch on GitHub](https://docs.github.com/en/pull-requests/how-tos/create-pull-requests/keeping-your-pull-request-in-sync-with-the-base-branch) or [Rebase source branch on GitLab](https://docs.gitlab.com/user/project/merge_requests/conflicts/#rebase-in-the-gitlab-ui).

Now suppose #1, **Save IDs**, goes into `main` as one new commit. That’s a **squash merge**. Even if you point #2 at `main`, the old commit stays on its branch. A reviewer can see **Save IDs** again in #2. The branch for #3 carries it too, but its diff against #2 still shows only **Count repeats**.

Murdock remembers where each change started. It replays only **Skip repeats** on the new `main`, then **Count repeats** on top. Read the branches from the bottom up.

![Before sync, branches #2 and #3 build on the old Save IDs commit. After sync, #2 builds on the squash commit in main and #3 still builds on #2.](./media/stack-sync.svg)

You or your agent can run `murdock sync --dry-run` to preview the whole sync on a copy. Run the second command to apply it.

```sh
murdock sync --dry-run
murdock sync
```

[GitLab can change the target of #2](https://docs.gitlab.com/user/project/merge_requests/#update-merge-requests-when-target-branch-merges) if you delete the branch for #1 as part of the merge. [GitHub rebases a linked stack](https://docs.github.com/en/pull-requests/get-started/about-stacked-prs#rebasing) when its bottom pull request merges. If the host already rebased your changes, sync takes those commits into your clone.

<figure class="stack-steps" aria-label="Sync checks and Git operations after #1 merges">
  <figcaption>How sync updates the stack</figcaption>
  <ol role="list">
    <li><div><strong>Find what merged.</strong> Run <code>git fetch</code>, advance <code>main</code> and check the pull requests on the host.</div></li>
    <li><div><strong>Change the target of #2 to main.</strong> Drop the merged branch here if it has no new work and Git can delete it.</div>
      <span><b>Ask</b> Closing a pull request or changing the target of a teammate’s pull request needs a yes. Sync asks about each one.</span></li>
    <li><div><strong>Check origin.</strong> Compare your branches with the ones on the server using <code>git ls-remote</code>.</div>
      <span><b>Skip</b> If a teammate pushed to #2 and you haven’t pulled, #2 and #3 stay put. Pull #2, then sync again.</span></li>
    <li><div><strong>Try the rebase.</strong> Replay #2, then #3, with <code>git merge-tree</code> and <code>git commit-tree</code>.</div>
      <span><b>Stop</b> A conflict stops the rebase. The new target of #2 still stands.</span></li>
    <li><div><strong>Move your branches, then push.</strong> Use <code>git update-ref</code> locally, then <code>git push</code> with a <a href="#force-pushes">lease</a> for both branches together.</div>
      <span><b>If refused</b> You keep the rebase on your computer.</span></li>
  </ol>
</figure>

Sync does the rest and lists what it skipped. It also leaves a branch and those above it alone if a teammate deleted it on origin or removed a commit you still have. Pull that branch to take the commit off here too. To put it back, push that branch. Murdock shows what would come back and asks first.

A merged branch also stays if a teammate took the merge back, or deleted the branch it went into, and nothing else has its work. Sync names it and says what to do.

If the branch below one of yours was deleted, sync leaves yours where it is and names it. `murdock track main` puts it on `main` and keeps its title and description. `murdock untrack` removes the local pull request and keeps the branch.

The open app does the safe part by itself when it refreshes: it drops the merged branch, unless you kept it or a worktree has it open, and points your own next pull request at `main`. If the next one is a teammate's, it offers to move it, with **Move it**. A branch that was deleted on origin leaves **Branches** then too, unless you have one of that name.

[Undo](#undo) can’t reverse a change to a pull request on the host.

## Fold

Use fold when you split one change too finely. A reviewer looking at **Save IDs** has to open **Skip repeats** to see why you saved them. If you want separate reviews, you can merge the pull requests one at a time on the host, bottom first.

To review them together **before either merges**, fold #2 into #1. Both changes go into #1 for review. The count stays separate in #3. Nothing lands on `main`.

![Before fold, #1 saves IDs, #2 skips repeats and #3 counts them. After fold, #1 saves IDs and skips repeats, #2 closes and #3 targets #1.](./media/stack-fold.svg)

Run `murdock fold` on the upper branch of the pair, here `skip-retries` (#2).

```sh
git checkout skip-retries
murdock fold
```

<figure class="stack-steps" aria-label="Fold checks and Git operations for two open pull requests">
  <figcaption>How fold joins #2 to #1</figcaption>
  <ol role="list">
    <li><div><strong>Check the pair.</strong> Both pull requests must be yours. If #1 has merged, sync first. Check origin with <code>git ls-remote</code>.</div>
      <span><b>Stop</b> If a teammate removed a commit you still have, fold names it. The same goes for a commit you haven’t pulled.</span></li>
    <li><div><strong>Try the new stack.</strong> Check that #2 includes the latest #1. Use <code>git commit-tree</code> to join the changes, then try replaying #3.</div>
      <span><b>Stop</b> If #2 needs a restack, #3 conflicts, or a pull request would go to a branch that is not on origin, no branch moves.</span></li>
    <li><div><strong>Show the plan.</strong> It lists the branches that move and the pull requests that change. Comments and approvals on #2 stay there.</div>
      <span><b>Ask</b> After your yes, fold checks again. If the plan changed, it stops for another look.</span></li>
    <li><div><strong>Push first.</strong> Send #1 and the rebased #3 together with <code>git push --atomic</code>. A lease protects each branch.</div>
      <span><b>If refused</b> Neither branch moves here or on origin.</span></li>
    <li><div><strong>Move the local branches.</strong> Run <code>git update-ref</code>, switch to #1 and delete the local branch for #2.</div></li>
    <li><div><strong>Update the pull requests.</strong> Close #2 with a note saying where its code went. Point #3 at #1.</div></li>
  </ol>
</figure>

In this example #1 has one commit, so fold makes one new commit with both changes. If #1 has several, it keeps them and adds the commits from #2.

The plan says how many approvals and comments stay on #2, and whether #1 was already approved. If a teammate took a commit off #1 and yours still has it, the plan says that the fold puts it back, and asks. If #1 is open in another worktree, fold stops and gives you the command to run there first.

Check the plan for other branches that build on #1. Fold can move those too. It can miss a removed commit if you’ve squashed it into another commit.

If you commit while the push runs, fold leaves that branch in place here. Run the command it prints to bring it level. Until then sync leaves what sits on #1 alone, and Murdock does not merge it.

A fold with nothing to push and no pull requests to change can run without asking. Use the ID it prints to [undo](#undo) it.

## Undo

```sh
murdock undo --list
murdock undo u17
```

A command that moved something ends with an ID, such as `u17`. Undo shows who did it and what goes back: the branches, the stack, the checkout with what was staged, and the copies on origin. Then it waits for your yes. Without an ID it shows the newest. What you did in the app or from your phone is in the same list, and so is a command that failed halfway.

A command that was killed halfway, or stopped by a full disk, can be undone too. The next command and the app name it, with the ID to undo. That stops working once the computer has restarted, because the end of its record may be lost. Murdock then says so, and gives you the command that shows the commits it kept. If an undo is stopped, run it again and it goes on from there.

One command changes a repository at a time, whichever worktree it runs in. A second one waits up to 30 seconds and says what it waits for. Commands that only look, and dry runs, never wait.

Undo stops if it would lose work, for example if a teammate has pushed since. If a later command here moved the same branch, it names that one: undo it first. It also stops if a branch you pushed later sits on the one it would take back on origin. Undo that push first. If somebody else has an open pull request from a branch it takes back on origin, `murdock undo` names it and asks, and **Undo** in the app stops. If a pull request goes into a branch it would delete, nothing is undone until you point that one elsewhere. What someone else committed in another worktree while the command ran stays as it is. A worktree that was deleted is not made again.

It cannot take back what the host was told, such as a merge, an opened pull request or a new target. Then it changes nothing, and says what was told and how to put it right by hand. `murdock undo --list` marks those.

`murdock history` lists every change to the stack's record.

## Force pushes

A restack rewrites commits. To recover a replaced commit, find its old ID in `git reflog` or `murdock history`, then run `git branch rescue OLD_ID` to keep it on a new branch.

Here’s what happens when you push the rewritten branches.

- The push has a lease. Origin takes it only if the branch is still where it was when you pushed.
- Each replaced branch is a line in the output, with the old and new commit.
- `main`, and a branch others build on, need a separate yes.
- `murdock push --over BRANCH` names each open pull request of somebody else from that branch or into it, and asks.
- A push of your own rewritten commits names each open pull request of somebody else into that branch, and doesn’t ask about it.

```text
origin/count-slack-lines  99f30dc → 6d556c1, force-pushed with a lease over 1 commit (the same changes, rebased)
```

Murdock leaves a teammate's branch alone. The greyed-out button tells you why.
