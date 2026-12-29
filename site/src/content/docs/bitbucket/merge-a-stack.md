---
title: Merge a stack of pull requests on Bitbucket Cloud
nav: Merge a stack
description: Merge stacked pull requests on Bitbucket Cloud. See when a build needs to run again, when it is carried, and how a stack differs from a merge queue.
section: bitbucket
order: 3
covers:
  - "docs/stack-merge.md#setting-it-up"
  - "docs/stack-merge.md#what-it-is-not"
  - "docs/stack-merge.md#carrying-a-build"
---

On Bitbucket Cloud, Murdock points each pull request at the stack’s base just before merging it. It starts at the bottom. If the second pull request is blocked, the first stays merged and the third stays open.

[How stacks merge](/docs/stacks#merge) explains how to choose the last pull request to include, read the plan and stop a run. To try it from the start, [make a stack](/docs/bitbucket/stacked-pull-requests).

## Set it up once per repository

Open a stacked pull request and choose **Set up** under its stack. Under **Bases**, add any branches your team merges into, such as `test`. A stack that lands on `test` leaves its pull request to `main` alone.

![Stack merge setup with the base, commit options and a preview of the two changes on main](../media/setup.webp)

Check the repository’s [merge strategies](https://support.atlassian.com/bitbucket-cloud/docs/merge-a-pull-request/). **One commit** needs squash merges. **Every commit as written** uses fast-forward when available. If the base moves, the merge stops until you restack, unless the repository allows Bitbucket to rebase. That gives the commits new IDs.

Check [which approvals and builds the base requires](https://support.atlassian.com/bitbucket-cloud/docs/suggest-or-require-checks-before-a-merge/). Bitbucket can reset approvals after a push. If your token can’t read a setting, verify it in Bitbucket before ticking **I checked**. Choose **Turn on stack merges** when you’re ready.

## Merging without rebuilding

A [restack after a squash](/docs/stacks#when-a-branch-needs-a-force-push) can change a commit’s ID without changing a single file. Murdock compares the whole Git tree with the one that passed its builds. Comparing the pull request’s diff alone would miss changes on the base.

When the trees match and Murdock can read the merge checks, it can reuse the build on Bitbucket Cloud.

- The new commit message names the original commit and includes [`[skip ci]`](https://support.atlassian.com/bitbucket-cloud/docs/pipeline-start-conditions/). If a build starts anyway, Murdock waits for it.
- If the base requires passing builds, Murdock posts a [build status](https://developer.atlassian.com/cloud/bitbucket/rest/api-group-commit-statuses/) for each passing build it reuses. Each links to the build that ran. If Bitbucket refuses the statuses or there aren’t enough, Murdock pushes again without the marker so CI can run.
- If the files change, the old build no longer counts. For a branch that had builds before, the run stops if no new build starts within three minutes.

This checks the files on the branch. It doesn’t run a pipeline on the future squash commit before it lands.

## When the base moves

If the plan calls for a build round first, Murdock restacks the branches onto the latest base and pushes them together. Their builds can run in parallel. Check for approvals that need renewing before you try again.

Murdock checks the base again before each merge. If a new commit changes what would land, the next branch may need another restack and build. A rewrite outside the plan stops the run.

## Where it stops

Use `murdock pr 1 checks` to see what Bitbucket reports for the first pull request. If Murdock can’t read the rules, it says so.

When a run stops, Murdock tries to push open branches again without its `[skip ci]` marker. It won’t overwrite someone else’s work. If Bitbucket may still make a merge, Murdock leaves the branches as they are, marker included, and pressing Merge again only looks. **Ask again** sends the request once more and still pushes none of the branches it asked for. If the app closed mid-merge, check for that marker before merging by hand. A squash message that includes it can skip the pipeline on the base. Run the stack merge again to clear it and rebuild.

```prompt Can this stack merge?
Check whether murdock can merge my stack. Change nothing.

1. Run `murdock merge setup`. Show me the requirements and the status of each. Do not run `murdock merge setup edit`.
2. Run `murdock merge --dry-run`. Show the plan bottom first, including where it would stop and why. If it says stack merges are not set up, stop here and tell me.
3. For the pull request it stops at, run `murdock pr NUMBER checks` and tell me in one line what is missing.

Never pass --yes. A merge cannot be undone.
```

## Bitbucket’s merge queue

If the base has a [merge queue](https://support.atlassian.com/bitbucket-cloud/docs/manage-pull-requests-with-merge-queues/), Bitbucket queues the pull request instead of merging it. Murdock stops and tells you. Finish it on Bitbucket.
