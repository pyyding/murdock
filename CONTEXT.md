# Murdock: what it is and is not

**An open-source PR workbench: stacked pull requests and diff review on Bitbucket,
GitHub and GitLab, as a desktop app and a command line, with a phone app to read and approve.**
Never call it "local-first".

For people who review big pull requests and ship work as chains of dependent ones, first of all on
Bitbucket Cloud, whose own site knows nothing of stacks. The aim is that they never have to open the
host's site. Their data stays on their computer and in their repository, and their own agent works
through the same commands they do.

This page and `docs/` are limits, not a design. How the app looks and is laid out is open to be redone.

## Non-goals

- **No AI.** Murdock never calls a model, holds no model key and starts no agent. The user's own agent uses
  Murdock through its commands, and a comment, a failed build or a conflict can be handed to the T3 Code
  thread that built the branch.
- **No merge queue.** No local process waits, owns trunk or orders other people's merges. A host may
  wait for builds on one reviewed commit (`docs/merge-rules.md`). Merging a whole stack is one person's
  act: it stops and says why (`docs/stack-merge.md`).
- **Not a general git client.** No commit graph and no screen about the index. Work in the tree can be
  read as a page of the change it belongs to.
- No team dashboards, insights or billing.
- No Electron, web view or React layer for the desktop app, but one web view: on macOS an HTML
  artifact's page runs in the system's WKWebView inside the artifacts panel, and once for the picture on its
  tile (`docs/artifacts.md`). Zed's own `editor` crate is GPL-3.0: never depend on it.

## Hard rules

- **All logic lives in `crates/core`.** The desktop app and the CLI link it, and the phone is a thin client
  of the daemon (`murdock serve`, loopback or Tailscale only, `docs/multi-machine.md`). What needs git or
  a host goes in core first, with tests. The phone runs no git.
- **What the app can do, an agent can do headless**: every feature has a command.
- **The host decides** what may merge. Murdock keeps no copy of its rules and says "not known" where it
  could not find out.
- **A write is never guessed into the truth.** What is shown before the host answers is taken back if it
  refuses (`docs/optimistic.md`).
- **Never run codiff with `--share` on work code**: it uploads the diff to a hosted service.
- What hosts do that their documentation does not say is in `docs/hosts.md`.

### One window, state in parts

The window is one gpui entity with its state in parts each concern owns. **Drawing reads state and
nothing else**: git, HTTP, configuration and files are read off the window's thread and land in state.
Splitting the window into more entities was measured and makes nothing faster.

### Key mechanism: stacks

Git lacks one fact: **each branch's parent, and the base commit it was last rebased onto.** It is stored
in `refs/murdock/data` and never derived from history. Because of it a child can be moved after its
parent is squash-merged without replaying the parent's commits. Rebases and pushes run the `git` command
line, never gix or libgit2, since resuming after a conflict is its behaviour. `docs/stacking-model.md`
is the rule for everything in `stack/`.

### Key mechanism: diffs and hunk ids

- One diff engine for local changes, commits, ranges and pull requests: fetch the source and diff against
  the merge base. Never the host's own diff: it is cut short and has other hunks.
- A hunk id is `<path>:<scope>:h<n>`, by which an agent names a part of a change. Never mix uncommitted
  hunks into a pull request's diff: every id after them would move.
