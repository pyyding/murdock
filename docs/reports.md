# Feedback and crash reports

A person can write to the people who make Murdock from inside it, and a crash leaves a report they can
send. Both go to one address, the site's (`site/README.md`, "Reports"). Nothing is sent that the person
did not say yes to, and nothing waits for the network.

| | |
|---|---|
| Where they go | `reports_url` in `release/release.toml` and `MURDOCK_REPORTS_KEY` in the build's environment (`docs/release.md`, 7). A build that lacks either shows none of this |
| Feedback | **Send Feedback…** in the app menu, `Send feedback` in the palette, **Settings › Feedback**, `murdock feedback TEXT` |
| Crashes | `[ui] crash_reports`: `ask` (the default), `always` or `never`. **Settings › Feedback** writes it |
| On disk | `<data dir>/reports/`: `crash.json` waits for an answer, `outbox/` for a network |
| Sent to | `POST /api/v1/feedback` and `/api/v1/crash` on the site (`site/worker/reports.ts`). A 400 or 413 is a report's last answer; any other answer, or no network, keeps it to send again |
| Code | `core/src/reports/`, `desktop/src/reports.rs`, `desktop/src/app/reports.rs` |

## Feedback

A card with a message, an email and a tick for the recent log. The email is optional and filled in
with the one git commits with, or else a host account's. **See it** shows the log as it would go. The
message is sent as it is written. The log is the end of this machine's, with the same taken out of it as
of a crash report, the people this computer has heard of, and no words that were given to a command. It
still says what a branch is about, which is why it is only ever added by hand.

## Crashes

The next start asks once, when nothing else is open and no field is being written in. The card shows the
whole report. **Don't send** deletes it, **Send** sends it, **Always send** sends it and those to come.
Esc answers nothing, and the next start asks again. Two crashes before an answer are one question, about
the first. `never` writes no report, and choosing it deletes what waits.
With `always` the next start sends it before it opens anything, so a window that stops on its way up is
heard of too; with `ask` there is `murdock feedback --crash`.

| How it ended | What there is |
|---|---|
| A panic, on any thread, caught or not | The message, the thread and the backtrace, written as it happens. What follows within ten seconds is taken for its aftermath |
| A signal: SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP, SIGABRT, a stack that ran out | Its name, made into a report by the next start, or the one after if the system was still writing its core dump. No backtrace: almost nothing may be called then. One that another program sent is no crash, but for SIGABRT |
| Killed (out of memory, a forced quit), a power cut, a hang | Nothing |
| Before the window's first lines, in a command, or with a config that cannot be read | Nothing |

A crash report has no log. The log is every window's and every command's, and what cannot be known to be
safe stays out of something that may go unread.

## The phone

It has no key and no address, so it hands both to the computer it is paired with (`POST /v1/report`), which
takes out what may not leave, puts them in its own outbox and sends them, with no window open too
(`reports::keep_sending`). `platform` is `ios` or `android` and the version is the app's.

`[ui] crash_reports` is about the computer's own crashes. The phone asks each time, whatever it says.

The app writes down the first JavaScript error that stops it or leaves a page undrawn (`src/api/crash.ts`).
When it is open again, on one of its lists, it asks once: **Send** or **Don’t send**, with the whole text under **Report details**. Closing the sheet
answers nothing, and the next start asks again. An end in native code, or one before the app's own first
lines, leaves nothing here; Apple has those.

## What is taken out

Before a report is written, and not before it is sent: what is on the disk is what would go. The rule is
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
| in a log: everyone a host named as a person (below), as `Anna Berg`, each word of it, `anna.berg`, `annaberg`, `aberg`, `annab` and their handle, also in a branch | `<name>` |

A word that says only what kind of device it is, such as `iPhone` or `laptop`, stays: the list is `KINDS` in
`scrub.rs`. `Anna's`, `Anna’s` and the `annas` of a host name are all Anna. The names are read when the config
is, and again within two seconds of a device being paired or renamed while a window is open, so a crash
still reads nothing. Where a file of names cannot be read, no text goes at all.

Every kind is looked for in the text as it was written. Where two overlap or touch, all of both goes, as one.

It takes too much rather than too little: a commit's whole sha reads as a token, and a repository called
`app` takes that word with it. It cannot know a pull request's title or what a branch is about, and half of a
folder's name with a space in it stays. That is why the person can read all of it first.

### A teammate

Nothing in a line says that a word is a name, so the rule is whom a host named as a person, not how a name looks
(`core/src/people.rs`). Every answer of a host passes one function, `Cached::host`, and its type must say whom it
names (`Names`): authors, reviewers, members, who commented, who filed an artifact. A new kind of answer does not
compile before it says. Two things teach no name:

- **A branch.** Its words may be anything: `dependabot/npm_and_yarn/lodash`. `anna` goes from `anna/fix` once a
  host has named the account `anna`.
- **A bot**: an account with the word `bot` in its name, or one GitLab makes for a token.

The names are in `people.json` beside the host's other answers, by connection, since the log is every window's and
command's. A name is dropped 30 days after its host last said it, at the next start at the latest, and all of a
connection's go with the connection.

The words of a log are looked up one after the other, so 4,000 people take 10 ms for 60 KiB and no log is
withheld for its size. A crash report, and a report from the phone, has no log, so neither needs this. Where
`people.json` cannot be read, no log goes.

What still gets through:

- somebody no host named in 30 days: the author of a commit, a Jira assignee, a person of a connection that was
  removed since;
- a nickname, or a name written without its accents, that nobody is known by, such as `feature/annie-login`;
- a part of a handle: `annab` goes, `anna` goes only if it is somebody's name;
- a name of one or two letters, and one that is a word of the log's own, such as `Main` (`LOG_WORDS`).

A team with a Mark, a Will and a Grant loses those words from every line, and so does a team with a bot that does
not say it is one.

## Sending

`POST {reports_url}/api/v1/feedback` and `/api/v1/crash`, as JSON with the key as a bearer token. The body
is the file in the outbox, byte for byte, and at most 200 KiB. The window looks there after its start,
after something is put in, and every 15 minutes. The site stores an id once, so two windows may send
the same file. A `400` or `413` is about the report itself, so it is dropped and logged. With any other no,
or no answer, the file waits, `Retry-After` is kept to, and 14 days after it was put in the outbox it is thrown away.

A build from a checkout is tried with the address and key in its environment:

```sh
MURDOCK_REPORTS_URL=http://127.0.0.1:8787 MURDOCK_REPORTS_KEY=… cargo run -p murdock
```
