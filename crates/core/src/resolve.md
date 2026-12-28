# Resolve a conflict with the destination

The pull request on branch `{branch}` conflicts with `{onto}`, which moved on after the branch
was cut. Bring the branch up to date by rebasing it onto `{onto}`'s tip, resolving each
conflict so that both sides' intent survives.

Where: the checkout at `{worktree}`, which has `{branch}` checked out.

1. `git fetch origin {onto}`, then `git rebase {onto_tip}` (the tip this run waits for).
2. For each file git stops on, read both sides and what each commit meant, then resolve it.
   Keep what both sides wanted. Never drop a side to make the conflict go away.
3. Run the repository's checks (its agent notes say which), and fix what the resolution broke.
4. `git rebase --continue` until the rebase is finished.
5. **Do not push**, and do not touch the pull request on the host. The person pushes.

If the two sides want different things — not merely touch the same lines — and you cannot keep
both: `git rebase --abort`, and say why in your reply. That is a good answer.

When it is finished either way, end your reply with what you did:

- One line per file that conflicted: the file, `resolved` or `aborted`, and how it was resolved
  and what each side wanted, or why you gave up.
- A last line that starts with `Confidence N/10 · risk low|medium|high` and says why. An import
  reorder or a rename on one side is a 10. Two rewrites of the same function, or a resolution the
  checks do not cover, are not.
