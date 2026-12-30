# What a merge takes

A repository decides, branch by branch, what has to hold before a pull request lands: approvals,
green builds, closed threads, a branch that is up to date. Each host has its own names for these and
its own ways to block. This page is how they are read and shown. The code is
`crates/core/src/forge/rules.rs`.

## Who decides

The host does. There is no setting here for any of it, because a second copy of the rules would be
wrong the day somebody changes the first. So:

- A rule is said to block only when the host says that the merge is blocked.
- Where the host would refuse and does not say why, that is what is said.
- What the host could not find out is said as not known, never as a fact.
- A host that does not answer holds up no merge. The merge is sent, and the host judges it.
- One thing is asked here whatever the host requires: whether the commit that merges was built, where one before it was
  (`stack-merge.md`, "No build yet").

## What each host is asked

| | Asked | Ways to merge |
|---|---|---|
| Bitbucket | `GET …/pullrequests/{id}/mergeability/checks`. Needs `read:pullrequest`, not an admin | `merge_strategies` of the destination branch |
| GitHub | GraphQL: `mergeStateStatus` is the verdict; `reviewDecision`, threads and required builds are the reasons. REST: `rules/branches/{branch}` for the rulesets | The repository's, less what a ruleset or a linear history takes away |
| GitLab | GraphQL: `mergeabilityChecks`, and approvals where the edition has them. Before 16.5: `detailed_merge_status`, one reason at a time | The project's merge method |

What their documentation does not say:

- GitHub calls a draft `UNSTABLE`, which otherwise means that it would merge. It refuses drafts.
- GitHub hides check runs in GraphQL from a fine-grained token. The builds are then listed over REST.
- A failed Bitbucket check stops a merge only where it has `blocking`. The others are shown as a
  warning where the merge is confirmed.
- A GitLab check that answers with a word not known here is said as not known. Only `INACTIVE` is
  left out: that rule does not apply.
- GitLab's external status checks are services outside it, and what one waits for can be a person. One is said
  on a line of its own, never as a build, so a merge is not set to wait for it. GitLab's one rule does
  not say whether a check said no or has not answered: `GET …/merge_requests/{iid}/status_checks` does, with
  their names, and is asked only while that rule is in the way.
- An admin's merge on GitHub goes over the rules without asking. Nobody goes over a draft or a
  conflict.

A one-commit stack merge on Bitbucket Cloud reads the builds rule to decide one thing: whether a head it
restacked to files a build already passed on needs a passing status said on it (`stack-merge.md`, "Carrying
a build"). It posts one, `POST …/commit/{sha}/statuses/build`, keyed `{ID}-carried-{pr}` and linking the
build that passed, only where the rule is there. Rules it could not read carry nothing: those heads build.

An answer is kept for as long as running builds are, 15 seconds.

### An answer a write made old

The cache says when a write last made the rules of a pull request old (`Forge::rules_old_since`): draft and back, an answer and its
taking back, a comment or a thread resolved, reviewers, a new destination, a push, a build that moved, and a merge, for every pull
request of the repository. A write that was refused or whose answer was lost counts too, and so does a pull request a catch-up finds moved.
**A new write to the host passes `Cached::outdate`, which asks whose rules it makes old.**

**One word** says what the rules come to (`Judged::word`), and every screen and command takes the word and its colour from it.
"Waiting", in amber, is when nothing is wrong: approvals are missing, a build still runs, it is not merged from here, or something else
has to happen first. Each says which: "In line to merge" only when the host has it in its queue, else "Not in the merge queue yet", as a
person has to add it; "Somebody with the right must merge it"; on GitLab "Another merge request has to merge first" and "It may not merge
at this time". "Blocked", in red, is when somebody has to fix something: a conflict, a failed build, changes asked for (also where the
host has no rule on them and approvals are missing), open threads, a draft.
The rules alone have no word: `MergeRules::judged(pr)` adds the pull request's own objections, and only that has one.

The window holds one answer per pull request (`RulesHeld`), and the page, its Merge button and the merge card all read that one. It
stands while nothing made it old since it was asked, no write of that pull request is out, and it speaks of the pull request as drawn:
the same draft flag, approvals and objections (`rules::Answer::stands`). One that does not stand:

- is never said as what the host says now. The status line reads "Checking whether it can merge", or "Blocked · it is a draft" where the
  pull request is drawn as one. The rows keep their places and lose their marks;
- is offered to nobody: Merge in the card waits for the next answer;
- is asked again at once when the write ends, also behind another window, and by the two-second watch for whatever nobody here
  heard of. That watch rests behind another window, but for a merge card that waits.

A host can go on answering from before the write. An answer that contradicts the pull request is asked again after 2, 4 and 8 seconds,
and then the host is believed. No report says Bitbucket does this after a draft is marked ready; it was not measured.

**A build that still runs** (2026-12-29): where the host would merge all the same, the window's card says "1 build is still running"
beside a Merge that is on. A person who reads it may go on. `murdock merge` refuses, as nobody may be reading.

A stack's merge asks about the bottom pull request only. Those above go into a branch of the stack until it has landed, and that branch's
rules are not the ones they will meet. Going over the rules is asked for in words, and a merge pressed before they were read is held back.
`murdock pr PR checks` lists every rule, also those that hold.

To see it on the fake host, set `MURDOCK_FAKE_RULES`, such as
`approvals=2;builds;external=Security review;threads;bypass;ways=squash,rebase`. `queue` sends merges through a queue, `queue=in` has the
pull request in it, and `norights` is a reader who may not merge. Its merge refuses by the same rules. `edits=no` lets nobody change a title or a
description, and `edits` says that I may.

## Merge when the builds pass

For one open pull request, the only blockers must be required builds still running. Unknown
checks and an account that can override rules keep the option off. The host must accept the
reviewed commit with the request and cancel when someone pushes new commits. It is said to be on only
when the host's answer names that commit.

[GitLab](https://docs.gitlab.com/user/project/merge_requests/auto_merge/) does both. Its
[merge request API](https://docs.gitlab.com/api/merge_requests/) takes `auto_merge` and `sha`.
Whether it is on comes with the requirements, in the same question; cancellation uses
`cancel_auto_merge`. A server that cannot list its requirements is not asked to wait, only shown and
cancelled.
An older server may only know `cancel_merge_when_pipeline_succeeds`, where even a refusal
gets HTTP 201, so read the status in the body.

The phone and window offer it from Merge. On the command line, `pr PR checks` gives the full
commit and the branch for `pr PR auto-merge HEAD --into BRANCH`, which is refused once either is another. Use `pr PR auto-merge cancel` to take it back. The host
keeps the request. There is no local queue, branch deletion, restack or Jira transition.

[GitHub](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/automatically-merging-a-pull-request)
can keep auto-merge on after a writer pushes. [Bitbucket Cloud's merge call](https://developer.atlassian.com/cloud/bitbucket/rest/api-group-pullrequests/)
does not document a way to pin the reviewed commit for this. Neither offers it here.
