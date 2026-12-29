---
name: verify-murdock
description: "Drive this checkout's Murdock the way a person does and keep proof: the desktop window (unseen, on Xvfb), the murdock command line, the daemon and pairing, and the phone app, all in a made-up home on the fake host. Use to prove a change works or changed no behaviour, to reproduce a bug, or before handing work back; the feature map in features/ lists every journey."
---

# Verify Murdock

Everything here runs in a **world**: a made-up home (`scripts/sandbox.sh`) holding the fake host's
showcase team and repository `billing-api`, plus two repositories of local pull requests,
`web-console` and `ledger` (`scripts/docs-world.sh`). Nothing reaches the person's
`~/.config/murdock`, their repositories, their keyring or a real host. Never run `murdock`,
`just up` or `scripts/headless.sh` outside `vm`: even `murdock version` takes a lock in the home it
runs in.

One helper does all of it: `.claude/skills/verify-murdock/scripts/vm` (below, `vm`). Run it from
anywhere in the checkout. `vm` with no arguments prints its usage.

## Launch

```sh
V=.claude/skills/verify-murdock/scripts/vm
$V launch [RUN]        # build target/debug/murdock, make the world, make RUN the current run
$V up                  # the window, unseen, 1440x900 points at 2 pixels a point
```

- `launch` is ready when it prints `run RUN: evidence …, world …` (about 2 s after a warm build;
  a cold build of a fresh worktree takes minutes). It starts from nothing each time: a new world, a
  new evidence folder. It refuses a RUN name that exists.
- `up` is ready when it prints `up on :N as instance verify-RUN-headless` and returns; it waits
  for the first frame and fails if the window panicked. The window has no repository open: open one
  with `vm open` (see Drive).
- The CLI needs no `up`: every `vm cli` is its own process in the world.
- Instances are isolated by name: the window is `verify-RUN-headless` with its own display, runtime
  folder and log, so it runs beside the person's app, `just up` and other runs. A run belongs to
  its checkout, so two checkouts may use one name; one run's window is driven by one agent at a time.
- Teardown is `vm cleanup` (see Cleanup).

## Doctor

```sh
$V doctor     # reads only; exit 0 means worth driving
```

It checks the world exists and is the HOME every command gets, the host is the fake one, the build
is this checkout's HEAD, the world's config names no real folder, `murdock repos` lists the three
repositories, and, when the window is up, that its process, display and window id are alive and it
has not panicked. It warns when files in the real `~/.config/murdock` changed since launch: the
person's own app also writes there, so read the names before blaming the run. Run it before the first
drive, after anything surprising, and after every failed drive.

## Drive

Window, in order of preference:

1. **Links** (`docs/ui-flow.md`, "A link opens a change"): `vm open PATH[:LINE]` opens the change
   of the branch checked out at PATH and prints its `murdock://diff/…` link; append `#overview`,
   `#artifact=N` or `#artifact=NAME` to that link and `vm open` it.
   `vm open murdock://settings/NAME` opens a Settings section. A link never writes anything.
2. **Keys** (`crates/desktop/src/keys.rs`, the sheet on `?`): `vm key ctrl+shift+o`, `vm key
   question`, `vm key bracketright`, `vm key n`, `vm key ctrl+f`, `vm key ctrl+r`, `vm key Escape`.
   `vm type TEXT` types into what has the keyboard. Bare letters work only while no text field has
   the keyboard.
3. **Names**: `vm press NAME` clicks what a screen reader calls NAME, or what begins with it, and waits for it up
   to 10 s; `vm names` lists them. A recipe holds no coordinates, since those move with the layout. What has no
   name gets one in the app (`.role(…).aria_label(…)`): a person who does not see it needs it as well.
   `vm click X Y` is for trying out, in points of the 1440x900 window.

Which branch a repository has checked out decides what `vm open` shows. Change it in the world:
`vm sh NAME --in billing-api -- git checkout -q chart-tooltip-dates`.

The command line: `vm cli NAME [--in REPO] [--world W] -- ARGS…` runs `murdock ARGS` in the world's
REPO (`billing-api` unless named) and keeps the command, stdout, stderr and exit code as
`NAME.cmd/.out/.err/.exit`. `vm sh` does the same for any other command (git, curl). Exit codes are
`docs/cli.md`'s: 3 means a plan was printed and nothing changed; pass the printed `--yes=CODE` to
carry it out. In a world this changes only made-up repositories and the fake host.

The daemon: `vm serve NAME --world W -- --port N` starts `murdock serve` in the background in world W;
`vm cleanup` stops it. A second world (`--world client`) is a second made-up computer.

The phone: `features/phone-app.md`.

The fake host can be made to misbehave or talk (`docs/ui-flow.md`, "Trying it on the fake host"):
set `MURDOCK_FAKE_FAIL`, `MURDOCK_FAKE_SAYS` or `MURDOCK_FAKE_SEED` on `vm up` or `vm cli`.
A write to the fake host stays in the world (`fake-host.json` in its home): the next `vm cli` and the open
window read it. What CI ran, merges that wait and stacks linked on the host last one process.
A journey that needs the seed untouched after another one merged (#1 open, say) runs in a second
home: `VM_WORLD=says vm up` and `vm cli NAME --world says -- …`.

## Evidence

Everything goes to `target/verify-murdock/RUN/` in this checkout (ignored by git). It survives
`vm cleanup`.

- `vm shot NAME` keeps `NAME.png` of the window (2880x1800). Read it: a screenshot nobody looked at
  proves nothing.
- `vm record NAME` … `vm stop-record` keeps `NAME.mp4`, for a journey whose motion matters.
- `vm log NAME` keeps the window's log and stderr.
- `vm cli` and `vm sh` keep each command with its output and exit code.
- `vm result FEATURE pass|fail|unreachable NOTE` appends to `results.tsv`, the run's verdicts.

Proof standards:

- Drive the path a person takes: a link, a key or a click in the window; the documented command on
  the command line. No test-only setters.
- Keep the action and the state after it: a shot before and after, or the command and its output.
- Prove side effects with a second, read-only view: after `vm cli … track`, `vm cli … stack`; after a
  verdict in the window, the page re-read with `vm key ctrl+r`, or `vm cli … pr`.
- A `--dry-run` is proved by what did not change: `git rev-parse` of the branches and origin before
  and after, kept with `vm sh`.
- The world is made up and the host is fake. That is the only mock; say so when reporting. What it
  stands in for stays unproved by any run here: signing in and onboarding's Connect, tokens in the
  keyring, real host requests (rate limits, permissions, merge rules, CI logs), pushes to a remote that
  is not a local folder, and other computers on a real network.
- A feature is `pass` only when every sub-feature in its file was driven. Report what was skipped and
  why; never count a different entry point as the one asked for.

## Cleanup

```sh
$V cleanup
```

It takes the window and display down, stops what `vm serve` started (by the pids it recorded, never
by name), deletes the run's worlds, and prints how many evidence files are kept and where. It never
touches `target/verify-murdock/RUN/`. Run it after every run, failed ones included. `vm down` takes
only the window down, to start it again with other settings. A phone started by
`features/phone-app.md` has its own `down`.

## Helpers

`scripts/vm` is the only one. Its usage is the comment at its top (`vm` with no arguments). To
compare a cleanup or refactor against the code before it, run the same journeys on both builds into
two runs and compare `results.tsv` and the `.out` files (`features/README.md`, "Proving nothing
changed").

## Feature map

`features/README.md` is the index and the conventions. Each feature file says what the feature is,
how a person reaches it, how to drive it with `vm`, and its gotchas. Keep it honest with
`/maintain-verification-skill`.
