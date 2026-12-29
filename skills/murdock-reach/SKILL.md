---
name: murdock-reach
description: Build or adapt Murdock's Reach for a repository, a framework or a language, and prove it helps a reviewer — packs, labels and a baseline, put through up to three rounds of a fresh critic judging Reach's output on the target's real merged changes against the code, with before and after kept as proof. Use when the user writes "/murdock-reach <repo|framework|language>", asks to "make Reach work for this repo", "gauntlet Reach", "adapt Reach", "build a Reach pack for <framework>", or when Reach is wrong on many changes of one repository rather than one door of one change (for one door, `murdock reach teach` and the murdock-framework skill are enough).
---

# Reach gauntlet

`murdock intel entrypoints` (Reach) lists the front doors a change reaches: routes, events, jobs,
screens. Whether that list helps depends on the repository: its frameworks, its own ways in, its
code. This skill makes it help, and shows that it does. You build or fix the **packs** and the
**labels** with Murdock's own mechanisms, then put Reach through a **gauntlet**: up to three
rounds in which a fresh critic, reviewing as a person would, judges what Reach shows on the
target's real merged changes. You fix what the critic finds, and stop when it says the output is
useful, or after round three, saying what is still wrong.

How to write one pack, query by query, is the **murdock-framework** skill (`murdock reach teach`
prints it). Read it before your first fix. This skill is the loop around it.

Nothing here is written where git sees it. Packs, labels, the baseline and the run's proof go in
the clone's own `.git/murdock/`; they move to the repository's `.murdock/` only when the person
asks to share them with their team.

## 0. The target

| Target | Checkout | Packs you edit | Changes you walk |
|---|---|---|---|
| **A repository** | the repository itself | `.git/murdock/frameworks/<name>/` (a pack of the repo's own, or a fix of a shipped one under the same name) | its last merged changes |
| **A framework** | 1–3 public repositories that use it, each cloned to a scratch folder | the pack in Murdock's checkout, `frameworks/<name>/` | each repository's last merged changes |
| **A language** | 2–3 public repositories in it, of different kinds (a server, an app) | the framework packs its usual frameworks need; `packs/<lang>/tags.scm` only for what the index misses | each repository's last merged changes |

For a framework or a language, the work is Murdock's: a pack under `frameworks/` and labels under
`evals/reach/labels/` ship with Murdock, and a change to them passes `evals/reach/run.py --check`.
Pick repositories `evals/reach/corpus.toml` does not hold yet, so the result says something new.

Real repositories are the person's. Never push, never commit there, never touch their config.
Work in a copy when the repository is not yours to write `.git/murdock/` in (a shared testbed,
an eval corpus, anything another agent measures against): `cp -a REPO
~/.cache/murdock-reach-gauntlet/<name>`, then `git remote remove origin` so nothing fetches. A
partial or shallow clone (`git clone --local` refuses those) keeps only the history it has
fetched: `G pick` stops where it runs out. For one repository of Murdock's own corpus,
`evals/reach/run.py --only REPO` clones and walks only that one.

`murdock` below is the binary you run. Inside Murdock's own checkout it is a debug build,
`target/debug/murdock`: it reads the packs in `frameworks/` as they are now, a release build the ones it was built with.

## 1. Set up the run

Run everything in the target checkout. `G` is the helper: `skills/murdock-reach/gauntlet.py`,
with `--bin` (or `$MURDOCK_BIN`) naming the binary.

```sh
murdock frameworks list        # which packs apply, and what each looked for
murdock reach teach            # the same, where this clone's packs go, and the pack skill
G pick --n 40                  # merged changes that touch code, newest first
```

Choose **8 to 11 commits** from `pick`: different kinds (a route handler, a shared service, a
model or schema, a job, a screen, one with no way in), not ten of one kind. Take one for each way
this repository calls into shared code (a helper, a hook, a call inside a macro or a template):
a way nobody samples is a hole nobody finds. Hold **two** of them out, and keep them **unseen until
the end**: leave them out of every `snap` and brief until the exam (2, g), and open neither their
list nor their code before it. Write their ids in the run's `held-out` file now, so that they are not
picked afterwards. Name the run `<target>-<yyyy-mm-dd>`.

```sh
G snap RUN 0 C1 C2 … C8        # the tuned ones only; round 0: Reach before any fix, kept under .git/murdock/reach/gauntlet/RUN/round-0/
```

Each commit gets `C.txt` (what the reviewer sees), `C.json`, and `C.label` (the doors numbered,
with chains). `summary.json` holds the counts and the seconds each walk took.

## 2. A round

Up to three rounds, numbered 1, 2, 3. Round N's critic judges the output of round N−1, and its
fixes make round N's output.

**a. The critic.** `G brief RUN N-1 "TARGET, in a line"` writes the critic's brief,
[`critic.md`](critic.md) with its blanks filled, into `round-(N−1)/brief.md`. Spawn a **new**
subagent (never one from an earlier round, never yourself) and tell it to read that file and do
what it says: read-only commands, two files written (`round-(N−1)/answers.md`, then `critic.md`),
nothing under an earlier round or the labels folder read. **It writes its own answers before it opens
Reach's list.** A critic who has seen the list judges what is on it, and what is missing it must think
of by itself. Check that `answers.md` is there, names doors for every commit, and is older than
`critic.md`; without that, the round does not count.

**b. Its verdicts become labels.** `G apply RUN N-1` turns each `real`, `wrong` and `missed` line
into `murdock reach label` (into `.git/murdock/reach/labels/`). It prints what it left for you:
`unsure` and `contest` lines. Read the code for each and label it, or leave it unlabelled. A
critic is one reader: where you find a verdict wrong against the code, change it and say so in
the run's summary.

**c. The numbers.** `G score RUN N-1` counts recall and precision the way `reach check` does,
but from the round's kept output, against the labels as they are now. `reach check` itself walks
the code with today's packs, so it cannot score a round that came before a fix: once you have
written a pack, only the snapshot says what round 0 was. Rescore every round after the labels
change (a new critic's verdicts, a relabel), so all rounds are measured against one answer key.
Round 0's score is the **before**. `murdock reach check` must agree with `G score` on the latest
round: a check of the helper, and of the labels' format.

**d. Stop?** When the critic's verdict is **USEFUL** and no commit scores below 2, go to the exam (g).
Otherwise, go on to the fixes.

**e. Fix.** Take the critic's fixes in its order:
- `pack`: write or fix the pack with the murdock-framework loop (`intel tree`, `intel doors`, the
  pack's `tests/` with `frameworks test --bless`). To widen a pack Murdock ships, copy it into
  `.git/murdock/frameworks/` under the same name: the copy replaces it in this clone. A door the
  critic named as missed counts only under the label and path Reach prints; when the pack names
  it differently, `G relabel OLD_LABEL OLD_PATH NEW_LABEL NEW_PATH` renames it in every
  commit's labels (`reach label rename C …` for one commit; `reach label drop LABEL PATH` takes a
  verdict away).
- **A door is where the program is entered.** Mark code entered by a timer, a signal or a lookup
  by string (a notification provider's `send`, picked by `providerList[type]`). The walk goes on
  past a door, so one on code a route also calls hides nothing.
- `label`: correct the label, with the line of code that decides it.
- `core`: the walk itself. Do not work around it with a pack that matches too much. Write it in
  the run's `gaps.md`: the commit, the door, `murdock reach why C N`, and the hop that is wrong or
  missing.
Change only packs and labels.

**f. Rerun.** `G snap RUN N` (same commits), `G diff RUN N-1 N` for what moved, `G score RUN N`.
Read every `-` line of the diff: a real door lost is a fix to undo or a trade to say out loud.
Then the next round, with a new critic.

**g. The exam.** Once, after the last fix: `G snap RUN N H1 H2` with the held-out commits alone, as the
next round number, a new critic, `G apply`, `G score`. Only this first score says how Reach does on a
change nobody tuned for, so write it down whatever it is, and call the run **useful** only when both
score 2 or more. Make no fix for them and score again: that is tuning on the test. What they missed
stays as a label, `murdock reach label gap LABEL PATH "WHY" --rev H`, and the next run needs new ones.

Round 3's critic is the last word on the tuned commits: apply its labels, score, and stop whatever the verdict. A fix
made after it would go to the person unjudged, so write its fixes down for them instead.

## 3. The proof

The run's folder, `.git/murdock/reach/gauntlet/RUN/`, keeps every round: Reach's output per
commit, the critic's file, `reach check`. Write `summary.md` there:

- the target, the commits, the packs written or changed, and the exam's score apart from the rest;
- `G table RUN`: doors, intended, seconds, recall and precision, per round;
- per round: the critic's verdict and its scores per commit, what you fixed, what you overruled;
- before and after for two or three commits, the lines of `C.txt` that changed (`G diff`);
- `gaps.md`: what no pack can fix;
- the honest close: **useful** (the critic's words, and the numbers), or **not yet** after three
  rounds, and what stands in the way.

When the numbers are right, `murdock reach check --save` keeps them as the baseline: from then on
`reach check` fails on a real door lost or a wrong one back. It saves nothing while a door the critic
missed (`MISSING`) is neither found nor said to be a gap (`reach label gap LABEL PATH "WHY" --rev C`), or while
the packs lost sight of something the code still has (`LOST`). `LOST` needs no labels, so it is also the check for later: any
change that renames a helper or moves a path into a constant fails it.

## 4. Hand it over

Tell the person, in a few lines: what Reach now recognises, recall and precision before and
after, the critic's last verdict, and the gaps. The packs, the labels and the baseline stay in
this clone. To share them with the team they move to `.murdock/frameworks/` and
`.murdock/reach/` and are committed; only when the person asks.

For a framework or a language the same goes to Murdock instead: the pack in `frameworks/`, the
labels in `evals/reach/labels/<repo>-<commit8>.toml` (with `repo =`), the repository pinned in
`corpus.toml`, and `evals/reach/run.py --check` passing, landed as a local PR.

## Mistakes this loop is built against

- **Grading your own homework.** The critic is new each round and has not seen your fixes; you do
  not label doors you have not read; it answers before it sees the list; two commits stay unseen until the exam.
- **A pack that goes blind and looks better.** Listing less raises precision. Read the counts at the top
  of `reach check` ("35 routes, 31 with a known caller") beside recall, never precision alone.
- **Recall bought with noise.** A query without a receiver filter finds every `.get(...)`. Read
  `intel doors` on a file before trusting a pack, and precision in `reach check` after.
- **Fixing the walk with a pack.** When the critic says `core`, write it down. A pack that lists
  doors the walk cannot show the way to is a guess, and Reach lists no guesses.
- **Labels that never match.** A `missed` door counts only when its label and path are the ones
  Reach would print. Relabel once a pack finds it.
- **A run with no before.** Round 0 is snapped before any fix, or there is nothing to compare;
  `reach check` run after a fix is not a before.
