# Daily upkeep

Two jobs run once a day on one machine, as T3 Code workflows. Everything they are is in this
repository; the machine holds an installed copy of one file and a cache that can be deleted.

| | `murdock-cve` | `murdock-models` |
|---|---|---|
| Looks at | every `Cargo.lock` and `package-lock.json` against OSV (RustSec and GitHub advisories) | the model ids in `[models] pins` against Claude Code's own list |
| Changes | those lockfiles, the `Cargo.toml` or `package.json` beside them, and code a new version needs | those ids, each to the newest of its own family |
| Reviewed by | `security` and `smoke` | the smoke test alone |
| Threads, most days | one, for the review | none |
| Nothing to do | the run ends as skipped, and lists leave it out | the same |

## Decisions (2026-12-13)

1. **Five days.** No version published less than `min_age_days` ago enters a lockfile, the ones a fix
   pulls along included. The publish time is crates.io's or npm's own. A lockfile of a kind nothing
   here reads is named in the result.
2. **A younger fix is a question.** When only a younger version fixes something, the older fixes
   land first and then the run asks: take it now, or wait. "Wait" is remembered until that version
   is old enough, when it lands without asking. No answer asks again the next day.
3. **Agents only where code is not enough.** `make` does the plain move itself (`cargo update --precise`,
   a model's name). A thread that writes code starts only when that fails or does not pass. One more
   thread reviews, as every reviewer in turn, at the low effort under `[agents.review]`, and the same one does
   the second round. Threads settle themselves.
4. **An agent proposes, code decides.** `upkeep/upkeep.py`, run from a
   checkout of `origin/main`, says whether it is only what the job may do, builds it in a checkout of
   its own, and pushes it. A fix cannot change `upkeep/`, `scripts/`, `release/` or
   CI, which judge it, nor what builds, signs and updates a release, what agents are told, what puts the site up, nor the `scripts` of a
   `package.json`: `JUDGES` in `upkeep.py` is the list. In a lockfile, a package that is another file at the same version is refused.
5. **Every change is tried as a release.** `scripts/release-smoke.sh` makes the release build,
   installs it into an empty home, runs its commands and opens its window, and bundles the phone app. Then the `smoke` reviewer
   (`upkeep/reviewers/smoke.md`) looks, for the cve job, at what came out and tries what the change could have broken.
6. **Two review rounds.** The first round's findings (not its nits) are fixed and the change is
   reviewed once more. A blocker or major finding after that is a question: land it, or leave the
   branch. Minor ones land.
7. **Landing takes a minute, proving it takes longer.** `main` moves more often than a full check
   takes: the first runs (2026-12-13) were verified twice over and never landed. So when `main` moved,
   `land` rebases the verified commit itself, holds it to the job's rules again, compiles it and
   pushes, never by force. Then `prove` checks and smoke-tests what landed; when that fails, the run
   asks. Only a conflict goes back to the agent.
8. **Unmaintained and unsound notices are listed, not acted on.** `just upkeep cve` prints them.
9. **A spent usage limit is waited out.** An agent cut short is asked to go on an hour later, for up
   to seven hours. Settling a run's thread does not stop the run: `t3 workflow cancel RUN` does.
10. **What could not be fixed rests for a week**, or until a newer version is out.

## A run

`prepare` (checkout of `origin/main`) → `scan` or `look` → `make` (else an agent in a T3
worktree) → `verify`: gate, `scripts/check.sh`, release smoke test (three tries, the agent mending) →
local PR → review → fix → `verify` → review → `land` → `prove`.

Questions wait under **Needs you** on T3 Code's Workflows page. A step that fails pauses the run with
the reason and tries again by itself; an agent that gave up waits for `t3 workflow resume RUN`.

| Where | What |
|---|---|
| `upkeep/upkeep.toml` | the age, the models the agents run, the files whose model ids move |
| `upkeep/workflows/murdock-upkeep.ts` | the two workflows |
| `upkeep/reviewers/` | what the reviewing thread is told |
| `upkeep/upkeep.py`, `cve.py`, `models.py` | every command they call; `upkeep.py --help` lists them |
| `skills/murdock-upkeep/SKILL.md` | what their agents follow |
| `~/.cache/murdock-upkeep/` | checkouts, the release build's cache, `logs/`, `evidence/<commit>/` |

## Moving it to another machine

1. The machine needs T3 Code with **Settings › Labs › Workflows** on and left running, Claude Code
   signed in, `git push` to origin working, and what building a release needs (`docs/release.md`).
   For the window's checks: Xvfb, xdotool, ffmpeg and lavapipe (`scripts/headless.sh` says the
   packages); without them they are said as skipped. Python 3.11 or later.
2. Clone the repository, add it to T3 Code as a project, and run `just upkeep install` there.
3. `just upkeep uninstall` on the old machine. Two machines would do the same work twice.

The first run is a day after installing; `just upkeep-run cve` starts one now. A machine that was
off runs once when it is back. `just update` brings an installed copy up to date, but leaves it alone while a run is unfinished.

To change the workflows, give your agent T3 Code's own guide first: copy `skills/t3-workflows` from
[its repository](https://github.com/pingdotgg/t3code/tree/main/skills/t3-workflows) to
`~/.agents/skills/` or `~/.claude/skills/`.

Taking the fixes without T3 Code: `just upkeep cve` prints the plan, and `skills/murdock-upkeep`
works in any agent.
