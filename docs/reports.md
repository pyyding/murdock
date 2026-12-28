# Feedback and crash reports

Both become issues at the public repository. The app never sends anything: it opens the browser at a new issue on
GitHub with the form filled in, and the person reads it and presses Submit there.

| | |
|---|---|
| Where they go | `repository` in `release/release.toml`. A build that lacks it shows none of this |
| The forms | `.github/ISSUE_TEMPLATE/`: a problem and an idea. The app fills fields in by their `id`, and a test holds the two together |
| Feedback | **Report a problem…** and **Suggest an idea…** in the app menu and the palette, **Settings › Feedback**, `murdock feedback [TEXT] [--idea]` |
| Crashes | `[ui] crash_reports`: `ask` (the default) or `never`. **Settings › Feedback** writes it |
| On disk | `<data dir>/reports/crash.json` waits for an answer |
| Code | `core/src/reports/`, `desktop/src/reports.rs`, `desktop/src/app/reports.rs`, the phone's `src/lib/issue.ts` |

## Feedback

Each entry opens its form with the version and the system in it. There is no card of our own. The command prints the
address, and at a terminal opens it. The app's log is never offered: it names people and branches, and an issue is public.

## Crashes

The next start asks once, when nothing else is open and no field is being written in. The card shows the whole report and
says that an issue is public. **Open an issue on GitHub** opens the form with the report in it, **Don't report** deletes it.
Esc answers nothing, and the next start asks again. Two crashes before an answer are one question, about the first.
`never` writes no report, and choosing it deletes what waits. For a window that does not open there is
`murdock feedback --crash`, which prints the report too.

GitHub refuses an address of over 8,192 bytes, and one that passes through its login page is encoded once more. So the form
gets the version, the system, the message and the backtrace from the frame that raised it, cut at a line where they are
longer (`core/tests/oracle_reports_issue.rs`). The whole report goes on the clipboard, which the card says.

| How it ended | What there is |
|---|---|
| A panic, on any thread, caught or not | The message, the thread and the backtrace, written as it happens. What follows within ten seconds is taken for its aftermath |
| A signal: SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP, SIGABRT, a stack that ran out | Its name, made into a report by the next start, or the one after if the system was still writing its core dump. No backtrace: almost nothing may be called then. One that another program sent is no crash, but for SIGABRT |
| Killed (out of memory, a forced quit), a power cut, a hang | Nothing |
| Before the window's first lines, in a command, or with a config that cannot be read | Nothing |

## The phone

The same, straight from the phone in its browser: **Settings** has both entries, and after a crash one sheet asks. No computer
has a part in it.

The app writes down the first JavaScript error that stops it or leaves a page undrawn (`src/api/crash.ts`). When it is open
again, on one of its lists, it asks once. Closing the sheet answers nothing, and the next start asks again. An end in native
code, or one before the app's own first lines, leaves nothing here; Apple has those.

The phone cannot know every private name, so of an error's message it keeps only the engine's and React's own words
(`src/lib/fall.ts`), and of the stack only the functions and where they are in the bundle.

## What is taken out

Before a report is written, and not before it is shown: what is on the disk is what would go. The rule is
in `core/src/reports/scrub.rs` and its law is `core/tests/oracle_reports_scrub.rs`.

| In the text | What is left |
|---|---|
| an address with a scheme, or `user@host:path` | `<url>` |
| an email address | `<email>` |
| a path from `/` or `~`, but for the system's and Murdock's own source | `<path>` |
| a token, by how it starts, by what stands before it, or a long run of letters and digits | `<secret>` |
| a panic's message, but for where it was and the standard library's own words | `<text>` |
| the user's name, and each name the config knows an account, a repository, its workspace or its host by | `<name>` |
| the name of each device this machine keeps one of (itself, a paired machine and the address it is reached at, a phone, a revoked one) and each word of it; the name git commits with and each word of it; what is set as `user.name` | `<name>` |

A word that says only what kind of device it is, such as `iPhone` or `laptop`, stays: the list is `KINDS` in
`scrub.rs`. `Anna's`, `Anna’s` and the `annas` of a host name are all Anna. The names are read when the config
is, and again within two seconds of a device being paired or renamed while a window is open, so a crash
still reads nothing. Where a file of names cannot be read, no text goes at all.

Every kind is looked for in the text as it was written. Where two overlap or touch, all of both goes, as one.

It takes too much rather than too little: a commit's whole sha reads as a token, and a repository called
`app` takes that word with it. It cannot know a teammate, a pull request's title or what a branch is about, and half of a
folder's name with a space in it stays. A panic's own words are left out for that reason, and the person can read all of it first.

## Trying it

A build from a checkout has no repository. It is given one in its environment; any will do, as an address is only opened:

```sh
MURDOCK_REPOSITORY=https://github.com/OWNER/REPO cargo run -p murdock
```
