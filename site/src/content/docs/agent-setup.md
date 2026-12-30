---
title: Set up your coding agent to make pull requests
nav: Set up your agent
description: "Copy one prompt to Claude Code, Codex or another agent. Each finished change goes up as a draft pull request, or stays local. Clear it in one step."
section: agents
order: 1
covers:
  - docs/agent-setup.md
  - crates/core/src/setup/rules.rs
---

Copy one prompt to your coding agent. From then on, each change it finishes gets a title and a description, and goes up as a draft pull request. Or keep it local until you say so: one choice in the plan.

```prompt Set up my agent
Set up Murdock for the repositories I picked. Run `murdock setup` and follow the steps. Show me the plan and wait for my yes.
```

Paste it in any folder. The same prompt is under your list the first time, where **See what it does** opens Settings › Agents. That page has the prompt too, and says in short what is on this one. It works with Claude Code, Codex and any agent that can run a command and has an instruction file of its own.

One setup covers the repositories you pick across all your connections, including any you add later.

## What happens

Your agent reads your instructions and shows you a plan. It names the files it read, explains when it will commit and push, and shows how to clear the setup. Nothing changes until you agree.

- **Yolo** sets it up as shown.
- **Keep it local** is the same, but nothing is pushed until you ask.
- **Make choices** walks you through one question at a time. You see the revised plan before you agree.

| | Default | You can pick |
|---|---|---|
| Local pull requests | each finished change is committed on its own branch without asking, and gets one | none |
| Titles and descriptions | Murdock's rules | your own rules or template, or the commit messages |
| Pushing | a draft pull request, without asking again | nothing until you ask, a pull request, or just the branch |

Say it in your own words: "keep it local" is enough. For a single change, say "keep this one local": it gets its local pull request, and is not pushed until you ask.

### What a draft push covers

Your yes to the plan lets the agent push each branch as it finishes it, and open a draft for it. Everyone who can read the repository can see a draft, and nobody is asked to review it until you mark it ready. The agent still shows you a plan first when the branch stands on one you kept local, and when opening a draft would also rewrite a pushed branch. It does so too when a push would point a pull request elsewhere, add to somebody else's, bring back what somebody removed, open a closed pull request again, or touch a branch others build on. If your host refuses a draft, the push stops and says what went up. Once a pull request is open, the agent can force-push your own branch without asking, as long as nobody else has pushed to it. That ends with an undo ID.

After a push the agent can read the comments and find out why CI failed. It tells you what is true and fixes what you agree to. You answer the people who wrote.

## What it changes on your computer

Setup changes only your own files. Your repositories stay untouched.

- Your agent's own instruction file gets three sentences that say to run `murdock rules` before it changes files. Your text stays as it was.
- Your answers go in Murdock's settings.

Murdock's rules are not copied into your files, so updating Murdock updates them. To read what your agent is told, in one of your clones:

```sh
murdock rules
```

```text
Murdock rules for seed-drawer (yours)

Local pull requests
- Work on a task branch, never on main. On main, run `murdock create NAME` before you edit.
- When a change is finished, commit it without asking, then read `murdock pr conventions`, write the
  title and description that way, then run `murdock track PARENT --title TEXT --description-file FILE`.
```

Your repository's own instructions still hold where they say otherwise, with one exception: a rule not to commit without asking no longer covers a task branch. A local pull request needs the commit. The plan says so before you agree.

## Change or clear it

Tell your agent what to change, or do it yourself. Each command shows its plan first.

```sh
murdock setup apply push=ask
murdock setup clear
```

`murdock setup clear` takes out every line and file the setup wrote. What you wrote yourself stays. Asking your agent to "clear Murdock out" runs it, and so does **Clear** in Settings › Agents. A setup shared with a team stays in its repository, and the plan names it before you agree.

## Give it to your team

When you like how it works, run this in a clone. It saves your setup in that repository:

```sh
murdock setup share
```

The three sentences go in the repository's `AGENTS.md` or `CLAUDE.md`, and the answers in `.murdock/workflow.toml`. Teammates get both when you commit and merge them. Pushing stays each person's own choice. `murdock setup unshare` takes it out again.
