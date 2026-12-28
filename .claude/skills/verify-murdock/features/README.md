# Murdock verification map

This directory is the maintained source for verifying what a person can do with Murdock. Read this
index before driving, then use the matching feature file as the recipe. `V` below is
`.claude/skills/verify-murdock/scripts/vm`.

## Baseline preconditions

- `$V launch RUN` made a fresh world for this run: the fake host's showcase team (`acme/billing-api`,
  pull requests #1 to #4, Astrid is `me`), and local pull requests in `web-console`
  (`icon-components`, `keyboard-filter`) and `ledger` (`month-end-lock`), with two
  pictures filed (`scripts/docs-world.sh`). #1 shows four artifacts: a page, two pictures and a recording.
- `billing-api` has `pay-412-usage-rate-limits` (#1) checked out; `web-console` has `keyboard-filter`.
- `$V doctor` exits 0.
- Never drive a window or daemon this run did not start, and never run `murdock` outside `vm`.

## Driving conventions

- Start every recipe from the baseline unless its preconditions say otherwise. A recipe that writes
  (a branch, a verdict, a merge) changes the world for the recipes after it. Run the window features
  first, in the order below, then the command line, then the daemon and the phone; or `$V cleanup` and
  `$V launch` a new run between groups. Two writes in particular: a CLI merge or land moves origin under
  the window's fake host, which then cannot read that pull request; `stack.md` merges #1, which
  `toasts.md` reads, so it uses a second home.
- Window: links first, keys second, names last (SKILL.md, "Drive"). Wait for the window with the
  pause `vm open` takes (3 s, `VM_PAUSE`), not with sleeps of your own, except where a file says so.
- Name each evidence file `<feature>-<step>`, so `results.tsv` and the files sort together.
- Treat every command as literal.

## Proof and skip reporting

- Read every screenshot you keep. A shot proves the state it shows, nothing else.
- CLI proof is the kept command, stdout, stderr and exit code, plus a read-only second view for a
  write.
- Record one `$V result FEATURE pass|fail|unreachable NOTE` per feature. `fail` and `unreachable`
  name the step, the command and the reason; the reason also goes in that file's Gotchas.
- Never weaken a journey to make it pass, and never report a skipped entry point as verified through
  another one.

## Proving nothing changed

For a change that must not change behaviour (a cleanup, a refactor):

1. Check out the base, `$V launch base-RUN`, drive the features the change could reach, `$V cleanup`.
2. Check out the change, `$V launch change-RUN`, drive the same features, `$V cleanup`.
3. Compare the verdicts: `diff <(cut -f1-3 …/base-RUN/results.tsv) <(cut -f1-3 …/change-RUN/results.tsv)`.
4. Compare what the commands said: the `.out`, `.err` and `.exit` files of the same names, after the run's
   name is taken out of the paths, and the run ids and clock times with it:

   ```sh
   norm() { sed -E 's#verify-murdock-[^/ ]+#verify-murdock-RUN#g; s#[0-9]{8}-[0-9]{6}-[0-9a-f]{6}#RUNID#g; s#[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z#TIME#g' "$1"; }
   for f in target/verify-murdock/base-RUN/*.out; do diff <(norm "$f") <(norm "${f/base-RUN/change-RUN}") >/dev/null || echo "differs: $f"; done
   ```

   Commit hashes of commits a recipe makes differ too (the time is in them); read such a diff before
   calling it a change.
5. Compare the screenshots by eye, or with `magick compare -metric AE A.png B.png null:`; the times in
   History, "read just now" and "2m" ages differ between runs.

The command line is the cheap, exact half: its recipes are a few minutes and diff cleanly. A cleanup that
touches only the window needs the window recipes of the area it touches, and judgement on the pictures.
`./scripts/check.sh` is still the first proof; this is the part it does not cover.

## Timing

A full pass over every feature, reading each screenshot, took about 20 minutes on 2026-12-15 (two runs of
about ten minutes each). `launch` takes 2 s on a warm build, `up` 6 s, each `vm cli` well under a second.
The CLI features alone take about 5 minutes; one window feature takes 1–2 minutes.

## Feature entry contract

Each feature file starts with an H1 title and one paragraph describing what a person sees or does.
It then uses exactly four H2 sections in this order:

1. `Sub-features` lists short IDs with one line each.
2. `How to get to it (user POV)` lists every entry point a person has.
3. `Driving it with vm` starts with `Preconditions:` and pairs each action with an exact command and
   what must be observed.
4. `Gotchas` lists what wastes or invalidates a run, and findings: journeys that failed, with why.

## Features

Window:

- [Pull request list](./list.md): every repository's changes in flight, filters, row states.
- [Reading a change](./change-page.md): the page of a pull request, its files and diff, keys, find.
- [Name search](./palette.md): Ctrl+Shift+O over repositories, pull requests, branches and files.
- [A repository's page](./repository.md): its files, README and pull requests, as trunk is on origin.
- [Threads at a line](./threads.md): teammates' comments on code.
- [Comment and verdict](./comment-verdict.md): writing a comment and approving in the window.
- [Stack and its primary action](./stack.md): the stack card, Merge, landing a stack in one go.
- [Settings](./settings.md): every section a `murdock://settings/` link names.
- [Where pictures go](./artifact-adapter.md): Settings › Artifacts, `artifact storage setup`, `set` and `clear`, against a local S3 stand-in.
- [First run](./first-run.md): the window with no configuration.
- [Pictures and files of a change](./assets.md): a description's pictures and the asset viewer.
- [Failures as toasts](./toasts.md): what a host refusal looks like.
- [Component lab](./lab.md): the app's components on sample data.

Command line:

- [Reading a change](./cli-reading.md): `diff`, `comments`, `browse`, `check`, `highlight`, `open`.
- [Building a stack](./cli-stack.md): `status` to `history`: create, move, track, restack, fold,
  delete, clean-up, undo.
- [Pushing and merging](./cli-push-merge.md): `push`, `sync`, `merge`, `land`, `decline`.
- [Pull requests on the host](./cli-host.md): `prs`, `pr`, `threads`, `builds`, `issues`, `members`.
- [Artifacts and agents](./cli-agents.md): `artifact`, `asset`, `t3`, `rules`, `setup`.
- [What a change reaches](./cli-intel.md): `intel`, `reach`, `frameworks`, `packs`.
- [Setup and this machine](./cli-machine.md): `doctor`, `auth`, `secrets`, `repos`, `clone`, `theme`,
  `browser`, `usage`, `refresh`, `lab`, `completions`, `update`, `feedback`, `version`,
  `help`.

Other machines:

- [Daemon and pairing](./daemon-pairing.md): `serve`, `machines`, `remote`, the `/v1` API.
- [Phone app](./phone-app.md): the iPhone app on a simulator, paired with a made-up computer.
