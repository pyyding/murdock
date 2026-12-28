# Reach against hand-labelled front doors

`murdock intel entrypoints` (Reach) answers *which front doors does this change reach?* Before/after
runs over real repositories show what a change to the walk moved; they cannot say whether the
walk is right. This eval can: commits of real repositories, each with the doors a reviewer
should be shown for it (`real = true`) and the ones it should not (`real = false`), written by
reading the change and each door's code.

    evals/reach/run.py                    # score target/debug/murdock
    evals/reach/run.py --bin PATH         # another build
    evals/reach/run.py --only twenty      # one repository
    evals/reach/run.py --check            # fail on a real door lost or a wrong one back
    evals/reach/run.py --save-baseline    # after a change that should move the numbers

It prints, per commit, what was listed, the real doors it lost and the wrong ones it listed,
then:

- **recall** — real doors listed, of all real ones;
- **precision** — listed doors that are real, of the labelled ones listed;
- every listed door that has **no verdict yet**: a walk that changes finds doors nobody has
  judged. Label them, or the numbers drift.

Use a debug build (`cargo build -p murdock`): a release build reads no framework packs of Murdock's
own (`docs/code-intelligence.md` §12).

## The corpus

`corpus.toml` pins nine repositories — Java (Fineract, JAX-RS; spring-petclinic-rest, Spring
with an OpenAPI spec), TypeScript (twenty, NestJS GraphQL; ghostfolio, NestJS and Angular;
insomnia, Electron), JavaScript (uptime-kuma, Express), React Native (social-app), Kotlin
(nowinandroid, Jetpack Navigation) and Swift (IceCubesApp, SwiftUI) — at the revision they were
checked out at when labelled. Reach indexes the checkout, not the commit under test, so the
checkout is part of the answer; `run.py` clones each into `--corpus`
(`$MURDOCK_REACH_CORPUS`, default `~/.cache/murdock-reach-eval/corpus`) and checks that revision out.
twenty and Fineract take minutes a commit.

## Labels

`labels/<repo>-<commit>.toml`, one door a `[[door]]` with `label` and `path` as `--json` prints
them, `real`, and `why`. A door is judged as a door — would a reviewer of this change want to
open it — not by the chain that found it: a right door on a wrong chain is real, and a door
neither build lists but should is written down too (`why` starting `missed by both:`), so recall
counts it. A door nobody can decide from the code is left out rather than guessed.

The first labels (2026-11-28) are 34 commits and 187 doors, drafted from the union of what the
walk before `068aa04f` and the walk of 2026-11-28 listed; neither build's own judgement went
into a verdict. They are one reader's: a second read of the `why`s is worth more than more
commits.

| 2026-11-28 | recall | precision | strong precision |
|---|---|---|---|
| before `068aa04f` | 60/97 (62%) | 60/149 (40%) | 40/43 (93%) |
| `fba56b38`…`31146172` | 84/97 (87%) | 84/101 (83%) | 72/75 (96%) |

The same day the labels grew by 22 doors that a deeper walk listed and a reading found real
(a screen rendering a changed view through a toolbar and a stack), and tests named
`NiaAppStateTest.kt` stopped counting as code:

| 2026-11-28, 119 real doors | recall | precision | strong precision |
|---|---|---|---|
| 5 hops | 84/119 (71%) | 84/98 (86%) | 80/80 (100%) |
| 7 hops (kept) | 105/119 (88%) | 105/124 (85%) | 95/95 (100%) |

Then calls that only match by name stopped being followed — the right doors they reached were
one commit's, by luck — and a React Router pack (written by an agent from the framework skill)
added nine route and page doors to insomnia's labels:

| 2026-11-28, 128 real doors | recall | precision | strong precision |
|---|---|---|---|
| no name-only calls, React Router | 104/128 (81%) | 104/104 (100%) | 104/104 (100%) |
