# Reading a change (command line)

The commands an agent or a person uses to read a change: its files and hunk ids, its comments, a file
at a line, what the repository's own analysers say it introduced, how its code is coloured, and
opening it in the app.

## Sub-features

- `diff`: `diff TARGET [--patch]` for a pull request number, a branch, `base..head`, `staged`, `unstaged`, `uncommitted`.
- `comments`: `comments PR`, general and at a line, with ids.
- `browse`: `browse PR PATH:LINE`, the file as in the change. `browse trunk` and `--search TEXT` are driven in `repository.md`.
- `check`: `check TARGET [--only NAME] [--json]` runs the config's `[checks.NAME]` on base and head.
- `highlight`: `highlight TARGET [PATH]`, coloured lines per file.
- `tags`: `tags [--all]` lists them, `tags TAG [--from OTHER]` says what is different, `tags --pr N` where one went out.
- `open`: `open [PATH[:LINE]] [BASE]` and `open PR|BRANCH` (driven in `change-page.md` through `vm open`).
- `link`: `link [PR|BRANCH …] [--markdown] [--json]` prints the `murdock://pr/…` link of each.

## How to get to it (user POV)

- A terminal in the repository, or an agent following `murdock rules`.

## Driving it with vm

Preconditions: baseline. All in billing-api on pay-412-usage-rate-limits.

| Action | Command | Observe |
|---|---|---|
| Diff | `$V cli cli-reading-diff -- diff 1` | `scope pull-request:1  5 files, +45 -0`, hunk ids `PATH:pull-request:1:h1` |
| Patch | `$V cli cli-reading-diff-patch -- diff 1 --patch` | the lines |
| Unstaged | `$V sh … -- sh -c 'echo "// probe" >> src/limits/plans.rs'`, `$V cli … -- diff unstaged --patch`, then `$V sh … -- git checkout -- src/limits/plans.rs` | one hunk `:unstaged:h1` |
| Comments | `$V cli cli-reading-comments -- comments 1` | [1001] Carla general, [1002] Jonas at rate_limiter.rs line 14 |
| Browse | `$V cli cli-reading-browse -- browse 1 src/limits/plans.rs:1` | numbered lines |
| An analyser | write `$HOME/bin/redis-check` (`grep -Hn Redis "$@"` as `path:line:1: text`) and `[checks.redis-mention] command = "…/redis-check {files}"` into the world's config with `$V sh` | |
| Check | `$V cli cli-reading-check -- check main..pay-412-usage-rate-limits` | `redis-mention · 1 introduced`, rate_limiter.rs line 14 |
| Check a PR | `$V cli cli-reading-check-pr -- check 1` | the same findings, scope `pull-request:1` |
| Highlight | `$V cli cli-reading-highlight -- highlight 1` | five rust files, N/M lines coloured |
| Tags | `$V cli cli-reading-tags -- tags --all`, `$V cli cli-reading-tag -- tags api-v1.4.0-rc1` | the made-up tags, newest first; "tagged by Astrid", what `prod` does not have |

## Gotchas

- With no `[checks]` it exits 1 with an example; that is not a failure.
- A TOML basic string cannot hold `\1`: put the analyser in a script file, not inline.
- `diff` has no `--json`.
