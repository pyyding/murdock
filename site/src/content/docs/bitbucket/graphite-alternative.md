---
title: "What can I use instead of Graphite on Bitbucket Cloud?"
nav: Graphite alternatives
description: "Three ways to stack pull requests on Bitbucket Cloud: by hand, git-spice, and Murdock. What each does, with links."
section: bitbucket
order: 2
covers:
  - "docs/stacking-model.md#decisions"
---

Graphite works with GitHub. To stack pull requests on Bitbucket Cloud, you can use Git by hand, git-spice in a terminal or Murdock in a desktop app or terminal.

Each fact below was checked on 14 December 2026.

| | Graphite | git-spice | Murdock |
|---|---|---|---|
| Hosts | [GitHub](https://graphite.com/docs) | [GitHub, GitLab, Bitbucket, Gitea, Forgejo, Azure DevOps](https://abhinav.github.io/git-spice/) | Bitbucket Cloud, GitHub, GitLab |
| Where you use it | [Command line, web, VS Code](https://graphite.com/docs) | Command line | Desktop app and command line |
| Restack after a change | [Yes](https://graphite.com/docs/restack-branches) | [Yes](https://abhinav.github.io/git-spice/) | [Yes](/docs/stacks) |
| Merge a whole stack | [Yes](https://graphite.com/docs/merge-pull-requests) | [Experimental](https://abhinav.github.io/git-spice/guide/merge/) | Yes, [set up once per repository](/docs/bitbucket/merge-a-stack) |
| Read the diff and review | [On the web](https://graphite.com/docs) | [In the terminal](https://abhinav.github.io/git-spice/guide/review/) or on your host's page | [In the app](/docs/review) |
| Licence | Commercial | [GPL-3.0](https://abhinav.github.io/git-spice/) | MIT |
| Price | [Free tier, then per person](https://graphite.com/pricing) | Free | Free |

## By hand

Git has what you need for a short stack. Open the second pull request onto the first one's branch. After the first is squash-merged, move the second and retarget it on Bitbucket:

```sh
git fetch origin
git rebase --onto origin/main FIRST_BRANCH SECOND_BRANCH
git push --force-with-lease
```

`git rebase --update-refs` moves several local branches in one rebase. You keep track of which branch sits on which.

## git-spice

git-spice keeps each branch's parent in the repository, as Murdock does, and submits the whole stack from the terminal. It supports more hosts than Murdock. [Its Bitbucket setup](https://abhinav.github.io/git-spice/setup/auth/) covers Cloud and Data Center.

Murdock only supports the Cloud edition of Bitbucket.

## Murdock

In Murdock you can work on the stack from the same window where you review the diff.

- Each branch shows one state, such as `needs restack` or `approved`, and the one thing to do about it.
- `murdock restack` moves the branches above after a review fix, all of them or none.
- `murdock undo` puts back a restack or a push, on Bitbucket too.
- The diff, the comments and the builds are in the same window.

[Stacked pull requests on Bitbucket Cloud](/docs/bitbucket/stacked-pull-requests) goes through one from the first branch to the last merge. [Stacks](/docs/stacks) describes the model.

## If you are on GitHub

GitHub has offered [its own stacked pull requests](https://github.blog/changelog/2026-10-06-stacked-pull-requests-generally-available) since October 2026.
