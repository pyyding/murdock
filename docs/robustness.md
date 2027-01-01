# Robustness and cost

Murdock has no webhooks. Everything it knows it asked for: a git process, a request, a look at `.git`. What it read from a host is a
cache, not a copy to be trusted. The code cites the names below.

## What holds

| Name | Rule |
|---|---|
| **M1** | Every flow a person starts ends in one `murdock::flow` line with its outcome, steps, time and cost. One dropped without an outcome logs `abandoned` |
| **M2** | Git processes and requests are counted into the flow whose thread makes them |
| **M3** | A write past 60 s is logged as stuck, and one past 10 s offers Cancel |
| **M5** | The age of the last read is always there to be seen |
| **P1, P2, P3** | Push, sync and merge return a report of what they did, also when they stop halfway (`flow::Report`). Only a failure to start is an error. The host is asked **before** the store is changed |
| **T2, T3** | Run again, a flow that stopped finishes. `stack_partial.rs` holds it |
| **S1** | One write at a time for each repository, with a deadline and Cancel |
| **S2** | A merge and the sync after it are two flows. A sync that stops is never told as a failed merge |
| **S3** | A run belongs to its change, not to a tab. One of a kind for each change |
| **S4** | A read may be asked again once. **A write never is:** a merge sent again is a second merge. Requests have a timeout |
| **S6** | Rows waiting for a read that never came are read again after 30 s |
| **C1** | Only the repository that moved is read again, with a pause between |
| **C2, C3** | Finding what landed costs a fixed handful of processes whatever the branch's length, and the same conflict is asked once. `git_cost.rs` holds both. A window that reads one thing for several ticks does so in one `git::look`, which starts git once for a question: `stack_merge_cost.rs` |
| **C4** | A failed read is not asked again for 10 s |
| **C5** | A write names what it makes stale. Only ⌘R drops everything |
| **E1** | An outcome is said by the code, never read from a message's words |
| **E2** | A host's error has a kind (`forge::ErrorKind`) |
| **E3** | The history of writes is in `.git/murdock/activity.jsonl` and survives a restart |
| **E4** | A result that has no window to go to is logged, not swallowed |
| **R1** | Every thread is started and sized by `work` or `off`, tests run on a 512 KiB stack, and the recursion ratchet (`crates/ratchet`) fails a recursion that is neither a worklist nor marked with a bound and a deep test. The ratchet reads syntax, a heuristic; a call graph from the compiler (a dylint lint over MIR) is the long-term shape |

An app opened from the Dock starts git with the login shell's `PATH`, and until the shell has answered (5 s at most) a read goes on
while a git that may run a hook, sign or talk to a host waits (`git/start.rs`). A command keeps the terminal's.

## The hourly budget (C7)

Bitbucket allows about 1000 requests an hour for each person, shared by every window, the command line and the daemon. Prioritise what
somebody is looking at, and never make them wait for it.

- A local change does not ask the host: a commit is no news from it, a push or fetch is.
- A stale list, branches and pages are caught up with one question, what changed since. What it cannot vouch for is forgotten, and
  nothing is served ten minutes after the host gave it (`forge/cache.rs`). A catch-up asks from before the oldest answer it
  will re-date. A pull request I wrote to that the answer does not name is read by itself, one request, since a host need not count
  a write as a change (GitLab and Bitbucket do not say whether an approval is one).
- With nobody at the window (`Main::attended`: it is in the background, or was left alone for ten minutes) the host is
  asked nothing by a timer or a change here. The list goes on following the commits made here, over what the host last
  said (`cache::unasked`). Once somebody is back it catches up at once, once. What a person started goes on: a merge, the card that waits for the host before one, a
  sync, `refresh`. So does the look for a new version of the app, and what the phone asks: the daemon has reads of its own.
- What a command here wrote is read at once, whoever is at the window, for the repository it ran in
  (`Main::read_written`): with nobody there a burst is one read at its end, and there is at most one in 30 s.
- The builds of the list's stacks take at most 200 requests an hour together, and none is asked about again within two minutes
  (`stackbuilds.rs`). Who waited longest comes first; a mark may be some minutes old.
- A **429** pauses the whole connection for as long as it says. It expires no token.
- A row that does not say who approved is never taken for an answer that does.

## Reading the log

| Where | File |
|---|---|
| macOS | `~/Library/Logs/murdock/murdock.log` |
| Linux | `~/.local/share/murdock/murdock.log` |
| A worktree's instance | `murdock-<instance>.log` beside it, headless `murdock-<instance>-headless.log` |
| Panics and stray stderr | `stderr.log`, or `stderr-<instance>.log` |

`WARN … (slow)` is anything over 2 s, and `(slow frame)` a frame over 50 ms. `MURDOCK_LOG` sets the level or directives
(`murdock::git=debug,murdock::http=warn`), and the command line then prints the log too. In code:
`tracing::info!(target: "murdock::ui", …)` and `murdock_core::trace::timed("what", || …)`.

A window's log is written by a thread of its own (`core/logfile.rs`). An exit, a panic and a crash wait up to 2 s for it;
a window ended from outside (`kill`) can lose its last lines. With 4 MB waiting the oldest lines go, and the log says how many.

**Memory** (`desktop/src/memory.rs`). Past an eighth of the machine's memory the app lets go of what it can. Past a quarter it writes
why and exits, and the next start says so. `MURDOCK_MEMORY_LIMIT_MB` sets the second.
Before that decoded pictures have a limit of their own, in bytes (`pictures.rs`). What is on the screen never goes. The window
and the daemon both let go of idle grammars every 30 seconds and give freed memory back. `scripts/memory-walk.py` walks a day in a made-up home and says what is held at each stage;
`--speed` says what the same pages cost to draw, `--daemon` walks `serve`.

**Usage** is in `.git/murdock/usage.jsonl`. Nothing sends it anywhere.

## Measuring speed

All run on an invisible display. `MURDOCK_BENCH_BIN=PATH` measures another build.

| Run | Measures |
|---|---|
| `scripts/boot-bench.sh [N] [--real]` | each phase of opening, with its processes and requests: N boots (5) on the fake host, or the real hosts |
| `scripts/flow-bench.sh [N] [STEPS]`, then `flow-timeline.sh` | each interactive step: time, requests, and what waited for what. `MURDOCK_FAKE_LATENCY=MS` sets the round trip. `MURDOCK_BENCH_REAL=1` uses your own config and hosts, and refuses the comment, edit, resolve and delete steps (exit 1) |
| `scripts/frame-bench.sh OUT [BASE HEAD] [STEPS]`, then `frame-analyze.py OUT…` | frames, and any I/O while drawing (there should be none). Paint is lavapipe on the CPU: `build_us` is the measure |
| `scripts/git-callers.sh [LOG] [DEPTH]`, after a run with `MURDOCK_GIT_WHO=1` | git processes by caller. Far more than there are repositories means one could answer for all |
