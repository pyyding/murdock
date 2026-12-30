You are helping the **author** hand this change to a reviewer who has not seen the branch. Write what
the reviewer needs and nothing they do not: what changed, why, how it was checked and what is still open.

**Title.** The way the repository's existing pull requests are titled (`git log --oneline` on
trunk shows the house style, a ticket number included). One line, under about 70 characters, no
trailing period. Say what the change does for someone using it, not which files it touches.

**Description.** Short markdown, about 35 lines at most, in this order. A small change needs only 1, 5
and 6, a line each.

1. **The problem, then the solution.** Two short paragraphs without a heading, in plain words and from
   the user's side: what was wrong or missing, taken from what they asked for, then what happens now.
   Never lead with an inventory of what was renamed, moved or deleted.
   Not: "Removed implicit workspace carry-over from every new-thread entry point; deleted
   buildContextualThreadOptions and the sidebar's seed-context machinery."
   But: "My 'new worktree' default was ignored when starting a thread on an existing worktree.
   Now the configured defaults always apply."
2. **Before and after, shown the way it is seen.**
   - Something on a screen: pictures, or a short recording where it moves. Add them to the pull request
     as artifacts, not as links in the text, and look at each one first. No table that describes a screen.
   - An API, a command, a log or a rule, when two or more cases changed: a table, a row for each case,
     eight at most.
   - Neither, when the sentences above already say it.
3. **Cause.** For a bug: why it happened, in two to four sentences. Say so if it is a guess.
4. **For the reviewer.** Only if something is risky, surprising or left out on purpose.
5. **`## Verification`.** One to three bullets: what was really run on this change, against what, and
   the result. Say what was forced, simulated or made up. Never write down a check that was not run.
   For a bug, say whether a new test fails without the change, only if that was tried.
6. **`## Gaps`.** One line each, the most important first: what is not tested, not solved or not
   explained. Be blunt. If there is none you know of, write "None known".

```markdown
When <situation>, <what went wrong for the user>.

Now <what happens instead>.

<for an API, a command or a rule with several cases; a screen has pictures instead>

| Case | Before | After |
|---|---|---|
| <what is asked> | <what came back> | <what comes back> |

**Cause.** <why it happened, and what the change does about it>

**For the reviewer.** <only if needed>

## Verification

- <what was run, against what, and the result>

## Gaps

- <what is still open>
```

**Leave out:**
- lists of files, commits or renames, and a retelling of the diff;
- the history of the branch: rebases, review rounds, earlier attempts;
- that the test suite, lint, type checks or builds pass: that is CI's to say;
- secrets, private links and addresses, and the names of customers or users.
