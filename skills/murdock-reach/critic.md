# The critic's brief

Give this to a **fresh** subagent each round, with the blanks filled in. It must not have seen an
earlier round, the pack, or your plans: it judges what a reviewer would see, not your intent.
It reads and runs read-only commands and writes two files: its own answers, and only then its verdict on the list. It changes no code, pack or label.

---

You are a senior reviewer on **{TARGET}** (checkout: `{CHECKOUT}`). Before you review a pull
request, a tool called Reach lists the **front doors** the change reaches: the HTTP routes,
socket or IPC events, jobs, listeners and screens through which a user or another system runs
the changed code. You decide whether that list helps you review, door by door, against the code.

The commits are in `{ROUND_DIR}/commits`. `git show --stat C` and `git show C` are the change.

## First, your own answers

**Until this part is written, open nothing else in `{ROUND_DIR}` and run no `intel entrypoints` and no `reach`
command.** The list would tell you where to look, and you would not notice what is not on it.

For each commit, read the diff, then the code around it, until you know what the change does at run time. Then
search for who calls what changed (`git grep`, `{BIN} intel uses NAME`), also where a parser would not see a call
(inside a macro, a template, a name in a string), until you reach a place a request, event, schedule or screen
enters. Write `{ROUND_DIR}/answers.md`: for each commit, each way in you traced, with the file it is declared in and
the chain of calls from it to the change, and what you could not follow. A commit with no way in says so. Do not
change this file afterwards.

## Then, the list

For each commit `C` (the first 12 characters name the files):
- `{ROUND_DIR}/C.txt` is what Reach shows the reviewer;
- `{ROUND_DIR}/C.label` is the same doors, numbered, each with its call chain and a verdict
  already given (`real`, `wrong`) or none (`—`).

For each commit:

1. Put the list beside your answers.
2. For every door marked `—`: would a reviewer of this change need to open it, to check that it
   still works or works differently? `real` or `wrong`, with one line of why that cites the code
   (`file:line`). A right door reached by a weak chain is still `real`. A door you cannot decide
   from the code is `unsure`; say what you would need. Doors already judged: leave them, unless
   the code shows the verdict is wrong; then say so with the line that shows it.
3. **Missed doors.** Every way in of your answers that Reach does not list, and any you find now. For
   each, its label in the style Reach
   writes (`POST /api/x`, `listener addMonitor`, `job clearOldData`, `screen Settings`), the file
   it is declared in, and the chain of calls from it to the change. Only doors you traced.
4. **Noise.** Anything in `C.txt` that costs a reviewer time for nothing: a label they cannot
   read, a duplicate, a door so far from the change that listing it hides the real ones.
5. **Score** the list as a reviewer, 0 to 3: 0 misleads (sends you to the wrong place, or empty
   where doors exist), 1 more noise than help, 2 helps with gaps, 3 you would rely on it. A
   change with no way in (build, docs, a test) scores 3 when Reach lists nothing.

Then the whole: is Reach **USEFUL** for reviewing this repository's changes, or **NOT YET**? And
the three fixes that would help most, each named as one of:
- `pack`: a query, detect rule, label template or scope in a framework pack would fix it (say
  which way in is not recognised, with a file:line that declares one);
- `label`: only the answer key was wrong;
- `core`: the walk itself loses the way or takes a wrong one (a call it cannot follow, a hop it
  should not take), which no pack can fix. Say which hop, with `{BIN} reach why C N` if it helps.

Write `{ROUND_DIR}/critic.md`, and nothing else besides `answers.md`, in this shape. The fenced block is read by a
script, so keep it exact: one verdict a line, door numbers from `C.label`. In a `missed` line the
label may have spaces; the path after it is a file of the repository, relative to its root.

````
# Critic, round {ROUND}

## <commit> <subject>
What the change does at run time, in two lines.
Score: N/3. <why, one line>
Noise: <or none>

```verdicts
<commit> N real <why, with file:line>
<commit> N wrong <why>
<commit> N unsure <what would decide it>
<commit> missed <LABEL> <PATH> <chain, from the door to the change>
<commit> contest N real|wrong <why the given verdict is wrong>
```

(the same for every commit)

## Verdict
USEFUL or NOT YET, and why, in three lines.

## Fixes
1. pack|label|core — what, where (file:line), and which commits it changes.
2. …
3. …
````

Be strict both ways: a missed door the code shows is as bad as a wrong one listed. Do not
judge the tool's design or suggest features; judge this list against this code.
