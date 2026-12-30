---
title: Review a large pull request on Bitbucket Cloud
nav: Large pull requests
description: Review Bitbucket Cloud pull requests past 8,000 lines or 200 files. Filter the diff by file type and step through it with the keyboard.
section: bitbucket
order: 5
covers:
  - crates/core/src/review/kinds.rs
  - "docs/ui-flow.md#shortcuts"
---

Bitbucket Cloud loads files one at a time once a pull request passes 8,000 changed lines or 200 files. Murdock computes the whole diff with git on your computer, so you can filter the files by kind.

![A pull request of 207 files with its lines split by kind: code, tests, docs, config and generated](../media/kinds.webp)

## Bitbucket Cloud diff limits

These are [Bitbucket's limits](https://support.atlassian.com/bitbucket-cloud/docs/limits-for-viewing-content-and-diffs/), checked 14 December 2026:

| | Limit |
|---|---|
| Changed lines in the pull request | 8,000 |
| Files in the pull request | 200 |
| Changed lines in one file | 2,000 |
| Size of one file's diff | 100 KB |

Exceed either of the first two limits and you have to load files one at a time. The [request to raise them](https://jira.atlassian.com/browse/BCLOUD-21868) is open. Bitbucket also marks files as viewed.

## How Murdock gets the whole diff

Murdock does not ask Bitbucket for the diff. It runs git in your clone, from the commit where the branch left its target. Without a clone it fetches the pull request's commits into a store of its own and reads them there.

## Filter by file kind

With Murdock [installed](/docs/start) and [Bitbucket connected](/docs/connect/bitbucket), open the pull request.

**Code**, beside the description, shows how many lines changed in code, tests, evals, docs, config and generated files. Click a kind to see only those files.

In the picture above, one generated file accounts for more than half of the 5,304 lines.

Murdock knows the usual layouts. If yours differs, say so in `.murdock/kinds.toml` and commit it:

```toml
tests = ["e2e/**"]
generated = ["src/api/client.ts"]
```

## Move through the files

| Key | Goes to |
|---|---|
| `]` `[` | the next or previous file |
| `l` `h` | the same, where a bracket takes two keys |
| `n` `p` | the next or previous change in the file |
| `↓` `↑` | the next or previous line |
| `shift-n` `shift-p` | the next or previous open thread, in any file |
| `e` `shift-e` | more lines below or above |
| `shift-x` | the whole file |
| `i` | [stack merge help](/docs/stacks#merge) when **Set up** is available |
| `?` | every key |

## From a terminal

```sh
murdock diff 142
```

```text
kinds  code +54 -3 (2 files)  ·  tests +228 -0 (2 files)
head 2ad64ccc35e726549662c531c5c3a9a249523f01
scope pull-request:142  4 files, +282 -3
Modified cmd/foghornd/main.go
  cmd/foghornd/main.go:pull-request:142:h1  -52,6 +52,9  +3 -0  func run(receiver, panel, path string) error {
```

`--kind code` leaves out the rest, and `--patch` prints the lines.

## Limits

- Without a clone, the first pull request you open has to wait for Git to fetch the commits.
- Filtering changes what you see. To split the work into smaller pull requests, the author can [make a stack](/docs/bitbucket/stacked-pull-requests).

[Read and review a pull request](/docs/review) describes the whole page.
