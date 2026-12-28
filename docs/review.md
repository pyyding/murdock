# Reading a change

## A change page's settings

A repository's `.murdock/review.toml` sets these, and the reader's own `[review]` wins field by field
(`core/review/settings.rs`).

| Key | Values |
|---|---|
| `order` | `"review"`: what is depended on first, tests after their source. `"path"`: the diff's order |
| `contrast` | `"adjust"` moves a colour that does not read until it does. `"warn"` leaves it for `murdock theme check`. `"off"` |

## The repository's own analysers

`murdock check TARGET` runs the tools under `[checks.<name>]` in the config on the head and on the base, and prints only what the
change introduced. The base is checked in a worktree of its own that Murdock removes. `command` is the shell line (`{files}`
becomes the change's files) and `format` is how its output is read (`core/check/`). With `format = "lines"`, a tool that
fails and prints no line it can read is told as failed, so end one that fails when it finds nothing, such as `grep`, with `|| true`.
