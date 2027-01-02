---
title: Use Murdock from a coding agent
nav: Use from an agent
description: "What an agent needs to work with Murdock: the commands that read a change and the ones that ask first."
section: agents
order: 2
covers:
  - crates/desktop/src/cli/safe.rs
  - "docs/cli.md#safety"
---

A coding agent can use the Murdock CLI to read a pull request and its comments, and push a stack. When a command exits with code 3, it has printed a plan and changed nothing.

**On Bitbucket:** [A command line for Bitbucket Cloud pull requests](/docs/bitbucket/cli) shows the output of each.

## Set up your agent

One prompt makes your agent put each finished change up as a draft pull request, or keep it local, and tells it which commands need your yes: [Set up your coding agent](/docs/agent-setup).

## Find and clone a repository

| Question | Command |
|---|---|
| Which repositories are here, and what does each need? | `murdock repos --json` |
| What is it called on the host? | `murdock repos search WORDS --json` |
| Where do I get a clone? | `murdock clone WORKSPACE/REPO` |

If a short name could mean several repositories, Murdock lists them and does nothing. Connecting an account takes a token, so do that part yourself: run `murdock auth add github` (or `bitbucket`, `gitlab`) in a terminal and paste it there.

## Read a change

| Question | Command |
|---|---|
| What changed? | `murdock diff 12 --patch` |
| What does the pull request say? | `murdock pr 12` |
| What did reviewers write? | `murdock comments 12` |
| What does one thread say, with its code? | `murdock comments 12 COMMENT` |
| Why is the build red? | `murdock builds 12 --log --tests` |
| Would the host merge it? | `murdock pr 12 checks` |
| Which link opens it in the app, also a local one? | `murdock link 12`, `murdock link BRANCH` |
| Which link do I post in a chat? | `murdock link 12 --web` |
| Where is this branch in its stack? | `murdock status`, `murdock stack` |

Use the pull request number on Bitbucket Cloud or GitHub. On GitLab, use the merge request number you see in the project, without the `!`. The commands are the same.

A target can also be a branch, a commit, `base..head`, `staged`, `unstaged` or `uncommitted`.

Most commands that read take `--json`. `murdock help --json` lists every command.

## Hunk ids

`murdock diff` gives each hunk an id, and `murdock comments` uses the same ones:

```text
internal/cleat/reed.go:pull-request:142:h2  -16,17 +18,63  +49 -3  func (s State) String() string {
```

An agent uses these ids to say which part of a change it means.

## Which commands ask first

Every command is in one of these groups. `murdock COMMAND --help` says which, under Safety.

| Group | What happens |
|---|---|
| Reads | nothing changes |
| Writes here | only this computer |
| Undoable | branches move here; `murdock undo ID` puts them back, with the ID the command ended with |
| Leased push | may force-push, only where origin is as it was when you asked. It ends with an undo ID, or with what it told the host that no undo takes back |
| Leased, no undo | the same on another computer, where undo from here does not reach: `murdock remote NAME push BRANCH` |
| On the host | others see it at once: a comment, an approval |
| Asks first | asks at a terminal. In a script it prints the plan and exits 3 until you supply its `--yes=CODE` |

When the host does not answer, or refuses the token, a command that only reads prints what it read last and exits 0. It says how old that is on stderr.

## What needs a person

Murdock cannot tell who's typing. It tells an agent to ask you before using these flags.

- `--yes=CODE`, after a plan. A bare `--yes` accepts whatever the plan is now; `murdock setup`, `murdock artifact storage set`, `murdock artifact storage clear` and `murdock push` refuse it. The code is for one plan: if something has changed since, Murdock prints the new plan and does nothing. A merge cannot be undone.
- `--rewrite BRANCH`, which allows a force push to `main` or to a branch others build on.
- `--over BRANCH`, which replaces what a teammate pushed.
- `murdock merge setup edit --on`, which turns on stack merges for a repository.

`murdock undo` by itself shows the newest change, which may be yours. An agent undoes by the ID its own command printed, and `--yes` without an ID is refused.

If a command was killed halfway, the next one names it and the ID that undoes it. It may be another agent's, so undo it only if it is yours. One command changes a repository at a time: a second one waits up to 30 seconds, then stops with nothing changed.

`murdock sync` does its work and leaves two things for your yes: closing a pull request and moving somebody else's. It prints each with a `--yes=CODE` of its own. Your own pull request follows its merged parent without a question, and no undo takes that back. `murdock sync --dry-run` shows all of it first.

When you say “make this one pull request”, the command is `murdock fold`. It puts the branch on top into the one under it.

## Read a review

Your agent can read a thread with `murdock comments 12 COMMENT`, check whether it is right and tell you what it found. Answer the reviewer yourself.

A comment can show a picture by its path on your computer, as in `![after](shots/after.png)`. Murdock uploads the file and puts the host's address in the comment. The file must be in the checkout, the temporary folder or `/tmp`. If it is anywhere else, missing, or inside a quote, nothing is sent. A quoted path that isn't a file on your computer goes out as text.

To name a person in a comment, take their handle from `murdock members`. A typed name notifies nobody.

## Write the description

`murdock pr 12 description edit --file FILE` writes the description. While the branch has commits that aren't pushed, the new text waits and `murdock push` sends it with them. Add `--now` to send it at once. If somebody changed the description on the host meanwhile, both are kept: `murdock pr 12 waiting` shows them, and you pick.

## Save a picture or a file

`murdock artifact add FILE --caption TEXT` keeps a screenshot, a recording or a report with the change. The app shows it there, and it stays on your computer. `murdock artifact add FILE --describe` also puts the picture in the pull request's description. Recordings play in the app, without sound, if `ffmpeg` is installed. Otherwise they open in your system's player.

## Put a report on the pull request

`murdock artifact publish FILE` puts a Markdown or HTML file on the pull request for everyone who reviews it, such as a benchmark, a coverage report or a chart. Publishing a file with the same name again replaces it. On Bitbucket and GitLab the old one is gone for good, so the command shows what it will replace and waits for your yes.

```sh
murdock artifact publish bench.html --name Benchmarks
murdock artifact list
```

On GitHub the file becomes one of the pull request's artifacts. On Bitbucket and GitLab it becomes one comment of yours on the pull request, edited in place, so teammates without Murdock see it too. A teammate's artifact with the same name stays theirs: yours goes beside it. On GitHub one name holds one artifact, so putting yours over a teammate's asks first. An HTML page is uploaded to the repository's Downloads on Bitbucket, to GitLab itself on GitLab, or to [your own place](/docs/artifact-adapters), and the comment says where it is. The comment holds the page's text only if the page could not be uploaded.

The app shows artifacts beside the pull request, with its pictures and recordings. On macOS an HTML page opens inside the app; on Linux it does too if WPE WebKit 2.54 or later is installed, and otherwise it opens in a window of its own or shows as text. **Settings › Artifacts**, or `murdock artifact setup`, says which it is and what to install. It runs its own scripts, and nothing from other sites reaches it. On Linux it has no network at all. On macOS every request it makes goes nowhere and WebRTC is off; a Mac that cannot switch WebRTC off shows the page as text. On macOS 13 only the page's own rules keep other sites out. If parts of a page come from other sites, a line over it says so, and **Load them** opens it again with the network, so it can load scripts, styles, fonts and pictures from those sites. The globe beside its name does the same for any page, for what a script asks for only while it runs. It can never send requests of its own, leave the page or use the camera.

Every flag is in the [reference](/docs/reference/cli).
