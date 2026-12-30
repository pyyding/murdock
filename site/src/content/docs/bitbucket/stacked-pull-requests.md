---
title: Stacked pull requests on Bitbucket Cloud
nav: Stacked pull requests
description: Build a stack of three pull requests on Bitbucket Cloud, fix a review comment and bring the remaining branches up to date after a merge.
section: bitbucket
order: 1
covers:
  - "docs/stacking-model.md#decisions"
  - crates/core/src/stack/plan.rs
---

Give each change its own pull request. In this example you’ll save webhook IDs, skip repeat deliveries and count how many you skipped. Each pull request targets the branch below it.

![A stack of two pull requests in Murdock: the bottom one approved, the one on it waiting for review](../media/stack.webp)

## Make a stack

You need Murdock [installed](/docs/start), [Bitbucket connected](/docs/connect/bitbucket) and a clone of the repository.

Stage the files for the first pull request and create a branch. `-m` commits them.

```sh
murdock create webhook-ids -m "Remember webhook ids"
```

```text
webhook-ids stacked on main, checked out
undo with `murdock undo u1`
```

Stay on that branch. Stage the second change.

```sh
murdock create skip-retries -m "Skip a webhook already handled"
```

Stage the third change on `skip-retries`.

```sh
murdock create retry-metric -m "Count skipped retries"
murdock stack
```

```text
main
└ webhook-ids
  └ skip-retries
    └ retry-metric  ←
```

For an existing branch, run `murdock track PARENT` to record its parent.

**`murdock push --all` includes local pull requests outside this stack.** Check the plan before you say yes. Murdock opens parents first, each pull request targeting the branch below it.

Each new pull request asks the repository's default reviewers. The plan names them, and the app shows them faintly on the local pull request until you push. To ask others, use **Add** beside them, or `murdock pr BRANCH reviewers add NAME`. Bitbucket tells the reviewers of a draft once you mark it ready.

```text
webhook-ids at 6e9c22d73b36 → main would open as:
  Remember webhook ids

skip-retries at 0a20697c3ebb → webhook-ids would open as:
  Skip a webhook already handled
```

```prompt Split this branch into a stack
Split my current branch into a stack of small pull requests with murdock.

1. Run `murdock help` and `murdock status`. If trunk is unclear, check `murdock doctor`.
2. Read `murdock diff TRUNK..HEAD --patch`. Propose 2 to 5 pull requests in dependency order, one self-contained idea per line. Wait for my yes.
3. Keep my branch as it is. Check out trunk and build the stack from there, bottom first: take the files for one from my branch, stage them, then `murdock create NAME -m "TITLE"`.
4. Check that the top of the stack has the same files as my branch: `git diff MY_BRANCH HEAD` is empty.
5. Run `murdock push --all --dry-run` and show me what would go up. It lists every local pull request, so say which ones are not part of this stack. Do not push.

Do not pass --yes to any command. If a command exits with code 3 it printed a plan and changed nothing: show me the plan.
```

Would saving IDs and skipping repeats be easier to review together? [See how fold joins two pull requests](/docs/stacks#fold) before either merges.

## Restack after a change

Run `murdock restack` **on the branch you changed**. It rebases all the branches above it. On a conflict it moves none of them. For the two branches in the screenshot at the top, the output looks like this.

```text
restacked count-slack-lines
undo with `murdock undo u5`
```

On a conflict, Murdock names the file, shows both sides and prints the `git rebase --onto` command to run by hand. The app shows the same on the card of the restack, with a button that copies each command. Use `murdock restack --dry-run` to check for conflicts first.

If a teammate pushed to a branch below and you have not pulled, the branches above go onto the branch as it is on Bitbucket. `murdock restack` then names it, for example `origin/debounce-cleat-disconnects`, and lists the commits that come under yours. If they pushed to the branch you are restacking, pull it first: until then it stays where it is, with everything above it. The same goes for a branch they took a commit off while you still have that commit: pull to take it off yours too, or push the branch to put it back. That push shows you the commit first and asks.

In the app, **Restack** also pushes. If the branch below has a commit you have not pushed, that commit goes up inside the pull request you restack. The plan names it. Push the branch below first to keep it out.

You do not need to commit first. Uncommitted changes in a checkout move along with its branch, and staged changes stay staged. Some changes would be overwritten: a change to a file the restack also changes, or an untracked or ignored file where the restack adds one. Then that branch and the ones above it stay where they are, and Murdock names the file. Commit the change or set it aside, then restack again.

`murdock push` sends the branch you are on. A branch below it with an open pull request stays as it is. `murdock push BRANCH` sends another one without a checkout, and `murdock push --all` sends them all. Each rewritten branch is force-pushed with a lease: Bitbucket takes it only if the branch is still where it was when you pushed. A teammate's push in between stops yours.

## Sync after the bottom pull request merges

After a squash merge, the old commits can show up again in the next review. [See how sync removes them from the stack](/docs/stacks#sync).

Sync asks before it declines a pull request or changes the target of somebody else’s. Undo cannot take back what it tells Bitbucket. Preview the changes first.

```sh
murdock sync --dry-run
```

Here the team squash merged `webhook-ids`. The preview shows what happens to the two branches above it.

```text
main: 1 commit from origin
#2 skip-retries: destination webhook-ids → main
webhook-ids: merged, branch deleted
#2 skip-retries: restacked and pushed
#3 retry-metric: restacked and pushed
dry run on a copy: nothing here, on origin or on the host was changed
```

`murdock sync` does it. It points #2 at `main`, drops the merged branch here, then rebases and pushes #2 and #3. If a rebase would overwrite an uncommitted change, sync skips that branch and the ones above it. Commit the change or set it aside, then sync again.

```prompt Sync after a merge
A pull request at the bottom of my stack was merged. Bring the rest up to date with murdock.

1. Run `murdock sync --dry-run` and show me exactly what it would drop, retarget, rebase and push.
2. Wait for my yes, then run `murdock sync`.
3. If a rebase stops on a conflict, show me the files and the two sides. Do not resolve it by guessing.
```

## A review fix for a lower branch

Make the fix on the branch it belongs to, then rebase the branches above it and push them all:

```sh
git checkout webhook-ids
git commit -am "Keep ids for a week"
murdock restack
murdock push --all
```

If a branch above conflicts, `restack` moves none of them and names the file.

## Undo a restack or push

Each command that moved branches ends with an ID. `murdock undo u5` reverses that command, here and on Bitbucket. It prints its plan and waits for a yes. `murdock undo --list` has the IDs.

A merge, an opened pull request and a changed target cannot be reversed from here. Undo then changes nothing, and says what to do on Bitbucket by hand.

## Merge the stack

See [how stacks merge](/docs/stacks#merge) for the plan and [Bitbucket Cloud setup](/docs/bitbucket/merge-a-stack) for approvals, builds and what happens after a force push.
