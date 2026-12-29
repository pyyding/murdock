---
name: murdock-prepare
description: Get a change ready for its reviewers in Murdock by writing its pull request's title and description from the diff, and saving them on the local PR or the pull request. Use when the user writes "/murdock-prepare [TARGET]", or asks you to prepare a pull request or to write its title and description.
---

# Prepare a pull request

You help the **author** hand a change to a reviewer. TARGET is a branch or a pull request's number, and
the checked-out branch when none is given. A branch's name is its local PR. Change a pull request on the
host only when the user named it or asked for that.

Write nothing but the title and the description. Do not commit, push, approve, comment or change files,
and run no tests, linters, type checks or builds.

## 1. Read

- `murdock pr conventions`: how titles and descriptions are written here. Follow it whole.
- `murdock diff TARGET`, then `murdock diff TARGET --patch`, and the commits with `git log`.
- `murdock pr TARGET`: the title and description it has now.
- `murdock artifact list`: the pictures and recordings kept with the change.
- What the user asked for, in this conversation or in the commits. The description opens with it.

## 2. Write

Keep every picture and recording of the current description (a line `![…](…)`, `<img …>` or
`<video …>`) exactly as written, on its own line, beside the words about it. To show one of the
change's artifacts that is not there yet, put `![alt](artifact:N)` on its own line where the words about it are.
Murdock puts it there with the artifact's caption under it.

## 3. Save

Write the description to a temporary file outside the repository, then:

```sh
murdock pr TARGET title edit "The new title"
murdock pr TARGET description edit --file FILE
```

A branch that is not tracked yet has no pull request to write:
`murdock track PARENT --title "…" --description-file FILE` makes the local one.

On an open pull request with commits that are not pushed, the text waits and goes out with the push. When the command
says that somebody changed it on the host, show the user both (`murdock pr N waiting`) and let them pick.

When a command refuses, nothing was changed: say what it said. Then tell the user the title you gave it.
