---
title: A command line for Bitbucket Cloud pull requests
nav: Command line
description: List, read, comment on, approve and merge Bitbucket Cloud pull requests from a terminal or an agent, with JSON output.
section: bitbucket
order: 9
---

Use `murdock` to list, review and merge Bitbucket Cloud pull requests from a terminal. You can read the diff and comments, check a failed build and approve the change.

It is the same program as the app, and needs [the same token](/docs/connect/bitbucket). Commands about a pull request run inside a clone.

## Set up from the terminal

```sh
murdock auth add bitbucket --email ada@example.com
murdock repos search foghorn
murdock clone baltic-marina-guild/foghorn-sync
```

The first command prints where to create the token and asks for it without showing what you paste. For a script, put the token in a file and add `--token-file FILE`.

`murdock repos` lists your repositories and what each one still needs, with the command for it. `murdock repos add PATH` adds a clone you already have. `murdock repos hide NAME` takes one off the list and leaves its folder alone.

## Atlassian's CLI

Atlassian's [Teamwork Graph CLI](https://github.com/atlassian/twg-cli), `twg`, covers Jira, Confluence and Bitbucket, and is made for coding agents. Checked 14 December 2026.

Murdock works from your clone. It tracks stacks, gives each hunk an id for comments and filters build logs down to the failures.

## Inspect a pull request

**What is open**

```sh
murdock prs
murdock prs review-requested:@me --json
```

**One pull request, and its diff**

```sh
murdock pr 142
murdock diff 142
```

```text
kinds  code +54 -3 (2 files)  ·  tests +228 -0 (2 files)
head 2ad64ccc35e726549662c531c5c3a9a249523f01
scope pull-request:142  4 files, +282 -3
Modified cmd/foghornd/main.go
  cmd/foghornd/main.go:pull-request:142:h1  -52,6 +52,9  +3 -0  func run(receiver, panel, path string) error {
```

`--patch` prints the lines.

**Comments alongside the code**

```sh
murdock comments 142
```

```text
internal/cleat/reed.go:pull-request:142:h2  line 34
  + 	ring  [8]uint64 // a bit per reading, set where the circuit was open
  [142501] Märt Kask 2026-11-18: Two words would hold the 12 seconds. Why eight?
```

**Why the build is red**

```sh
murdock builds 144 --log --tests
```

```text
── 1 failed test
  ✗ test · TestPayload/small_hex_digits  (internal/ais/sentence_test.go:22)
      got "", want "13u?etPv2;0n:dDPwUM1U1Cb06BD"
```

**Which merge checks are still open**

```sh
murdock pr 142 checks
```

```text
#142 into main
✓ Open
… Needs 2 approvals, has 1
✓ Required builds passed
✗ Open threads have to be resolved
Blocked: the host would refuse it now
```

## Comment, approve and merge

```sh
murdock pr 142 comment add "Why not 9 s?" --at internal/cleat/reed.go:24 --commit 2ad64ccc35e726549662c531c5c3a9a249523f01
murdock threads reply 142 142501 "Yes, changed in the next push"
murdock pr 142 approve
murdock merge 142 --dry-run
```

Replace the last argument to `comment add` with the `head` from your own diff. It is refused when somebody has pushed since. Comments and approvals are on Bitbucket as soon as the command returns. The last command previews the merge of #142 and any pull requests below it. Leave out `--dry-run` to merge after confirmation. Without a number, `murdock merge` starts from the checked-out branch. [Merge a stack](/docs/bitbucket/merge-a-stack) has the details. If you have comments held back, `approve` shows them first and sends them along once you add the `--yes=CODE` it printed.

## When the CLI asks for confirmation

Commands such as opening or merging a pull request print a plan first. In a terminal they wait for your yes. In a script they exit with code 3 and change nothing. They also print a code for that plan. Running the command again with `--yes=CODE` carries it out. If something has changed since, such as a new commit, it prints the new plan with a new code and changes nothing. A push that only opens drafts does not wait where [agent setup](/docs/agent-setup) says finished changes go up as drafts.

```text
nothing was changed. If that is what you want, run it again with --yes=3f9a1c07
```

## For a coding agent

```prompt Teach my agent murdock
Run `murdock help`. Add a section on murdock to this repository's AGENTS.md (or CLAUDE.md). Use only listed commands. Make a table covering:

- reading a change: `murdock diff TARGET`, `murdock comments PR`, `murdock builds PR --log`
- what the host requires before a merge: `murdock pr PR checks`
- stack work: `murdock create`, `murdock push --dry-run`, `murdock sync --dry-run`, `murdock undo`

Include these rules. Exit code 3 means nothing changed. Show the plan and ask, then run the command again with the --yes=CODE it printed. If the plan changes, ask again. Always ask before using --rewrite, --over or turning on stack merges. Keep the section under 30 lines.
```

[Use Murdock from a coding agent](/docs/agents) says what each rule is for.

## Limits

- It does not create repositories or change their settings.
- Commands about a pull request or a branch have no argument for another repository: they work on the one you are in.

Every command and flag is in the [reference](/docs/reference/cli). For stacks, start with [stacked pull requests on Bitbucket](/docs/bitbucket/stacked-pull-requests).
