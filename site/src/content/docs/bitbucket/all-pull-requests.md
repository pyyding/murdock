---
title: All your Bitbucket pull requests in one list
nav: All pull requests in one list
description: List open pull requests from the Bitbucket Cloud repositories you choose across workspaces. See which need your review. GitHub and GitLab too.
section: bitbucket
order: 8
covers:
  - crates/core/src/forge/filter.rs
  - "docs/ui-flow.md#the-lists-filter"
  - "docs/ui-flow.md#the-list-is-home"
---

Murdock puts open pull requests from all the repositories you pick in one list, across Bitbucket workspaces and hosts. Click **To review** to see where someone has asked for your review.

![Pull requests of four repositories in one list, each with its state](../media/list.webp)

## Bitbucket lists one workspace at a time

Bitbucket's own lists show [one workspace at a time](https://www.atlassian.com/blog/bitbucket/improving-navigation-for-bitbucket-users). A [dashboard across workspaces](https://jira.atlassian.com/browse/BCLOUD-22551) is an open request. Checked 14 December 2026.

## Pick the repositories

Pick repositories when you [connect](/docs/connect/bitbucket) or later in Settings › Repositories. Add a connection for each Bitbucket account. GitHub and GitLab connections join it too.

The menu at the top narrows the list to one account or one repository. To see several at once, tick their boxes there, or hold Ctrl (⌘ on a Mac) and click their names over the list.

![The menu with two of four repositories ticked, each with its count](../media/switcher.webp)

## Read the list

Open pull requests stand in three groups: **Your turn**, **Waiting for others** and **Not ready yet**. Each is one line.

- The repository, and who opened it.
- One word for where it stands. On your turn it is what to do: `Review`, `Fix`, `Push`, `Merge`. Otherwise it is `Waiting`, `Approved`, `Changes`, `Draft` and so on.
- The title, with its Jira key.
- How many comments, in amber while some of yours are not sent yet, and the faces of the reviewers. A tick is on those who approved, a red mark on those who ask for changes.

Rest the pointer on a line, or press **Space**, to see who said what.

A stack is one line with the stack icon. It shows how many of its pull requests are approved, such as `1/4`, and turns green with a tick when all are. A red mark says how many have changes requested, such as `! 1`. If something else is in the way, it says that instead, such as `Restack`. Rest the pointer on it to see which pull request needs you. Work that is not on Bitbucket yet is in the list as `Local`.

The list can also suggest a pull request for a branch you just worked on. That is off until you turn it on in Settings › Suggestions. Click the branch to read the diff. Hover and press **Hide** to put it away until its next commit. To bring it back sooner, open **Branches** and choose **Show in In flight again** from its menu.

The newest pull requests come first in each group. Merged pull requests and what a search finds have no groups. **Mine** and **To review** each show a count. A pull request leaves **To review** once you approve it or request changes, and comes back when you are asked again. Click either to filter the list.

A long group shows its first lines and then **View all 40**. Click that to see the group alone, with its own search. **Escape** goes back to the whole list.

## Search by author, state or target branch

Press **/** or the magnifier beside the filters, and type in GitHub's notation:

| Type | Finds |
|---|---|
| `is:merged author:@me` | merged pull requests you wrote |
| `review-requested:@me` | what waits for your review |
| `reviewer:@me` | what you are a reviewer of, answered or not |
| `base:main is:draft` | drafts onto `main` |
| `login page` | words in the title. In the open ones also in the name of who opened them |
| `#6` | pull request 6, and nothing else |

## From a terminal

```sh
murdock prs
```

```text
baltic-marina-guild/foghorn-sync — 4 open
#142   Debounce phantom cleat disconnects during heavy harbor swell debounce-cleat-disconnects → main  [Noora Halonen]
  #143   Count the slack lines the filter held back                   count-slack-lines → debounce-cleat-disconnects  [Noora Halonen]
#144   Drop AIS sentences with a wrong checksum                     ais-checksum → main  [Noora Halonen]
#139   Redraw only the berth that changed                           redraw-one-row → main  [Tomasz Zieliński]
```

It takes the same filters, and `--json` for a script.

## Limits

- It does not send notifications by e-mail or to a chat.
- It reads only the repositories you picked.
- `murdock prs` lists one repository. The list across repositories is in the app.

[Read and review a pull request](/docs/review) is what opens when you click a row. [A command line for Bitbucket](/docs/bitbucket/cli) has the rest of the commands.
