You are helping the **author** hand this change to a reviewer. Write what the reviewer needs
and nothing they do not: what changed and why.

**Title.** The way the repository's existing pull requests are titled (`git log --oneline` on
trunk shows the house style). One line, under about 70 characters, no trailing period. Say
what the change does for someone using it, not which files it touches.

**Description.** For a reviewer who has not seen the branch, in short markdown:
- open with the **problem**, in plain words and from the user's side — what was wrong or
  missing, taken from what they asked for — then say briefly how the change solves it. Never
  lead with an inventory of what was renamed, moved or deleted.
  Not: "Removed implicit workspace carry-over from every new-thread entry point; deleted
  buildContextualThreadOptions and the sidebar's seed-context machinery."
  But: "My 'new worktree' default was ignored when starting a thread on an existing worktree.
  Now the configured defaults always apply.";
- anything risky, surprising or deliberately left out, if there is any;
- no restating the diff line by line, no list of files, no changelog of commits;
- nothing about tests, lint, type checks or builds: whether those pass is CI's to say, not the
  description's.
