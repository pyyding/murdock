---
title: "Bitbucket pull requests on an iPhone: review and merge"
nav: On an iPhone
description: Atlassian has no Bitbucket Cloud phone app. Murdock's iPhone app reads diffs, approves and merges through your own computer.
section: bitbucket
order: 4
draft: true
covers:
  - "docs/mobile.md#what-it-is-for"
  - "docs/mobile.md#the-computer-does-the-work"
---

You can read diffs, check builds, approve and merge Bitbucket Cloud pull requests on your iPhone. The app connects to Murdock on your computer over Tailscale. The computer has to be on.

| Waiting for you | The diff | Your answer |
|---|---|---|
| ![The Review tab with three pull requests waiting](../media/phone-review.webp) | ![A file's diff with a teammate's comment under a line](../media/phone-code.webp) | ![The sheet that shows a review before it is sent](../media/phone-approve.webp) |

## Bitbucket in a phone browser

Atlassian has no app for Bitbucket Cloud. The [request for one](https://jira.atlassian.com/browse/BCLOUD-24217) is open and gathering interest. Bitbucket's website has a [pull request page for a phone's browser](https://jira.atlassian.com/browse/BCLOUD-16914). Checked 14 December 2026.

## What you can do

- See which pull requests need your review and check your own.
- Read a diff and comment on a line, or on several.
- Approve or request changes, with a comment if you like.
- Merge, push, restack, and rebase onto the newest `main`. Each shows its plan first.
- Open a red build and read its log.

## What you need

- Murdock on a Mac or Linux computer, with [Bitbucket connected](/docs/connect/bitbucket).
- [Tailscale](https://tailscale.com) on that computer and on the iPhone, signed in to the same network.

## Pair your iPhone

On the computer:

```sh
murdock serve --tailscale
```

In a second terminal:

```sh
murdock machines pair --act
```

Scan the pairing code with the iPhone app. The code works once and expires after ten minutes. Without `--act` the phone can only read.

```prompt Pair my phone
Set up this computer so my iPhone can reach murdock.

1. Check that Tailscale is running here (`tailscale status`). If it is not, tell me and stop.
2. Set up `murdock serve --tailscale` as a user service that keeps running after this session. Show me the setup and wait for my yes before enabling it.
3. Ask whether the phone may approve, merge and push or only read. Run `murdock machines pair --act` for those actions or omit --act for read-only access. Show me the code to scan.
4. Explain how to revoke access with `murdock machines list` and `murdock machines revoke NAME`.
```

## What stays on the computer

The phone never gets your Bitbucket token. It holds a pairing token in its Keychain, and the computer talks to Bitbucket. The app asks for Face ID before a merge, push or any other action that moves a branch.

When the computer is off, the phone shows what it last read and says when that was.

## Limits

- It does not resolve conflicts or edit code.
- It does not set up connections or repositories.
- There is no Android app.

[The iPhone app](/docs/phone) has the details. [All your pull requests in one list](/docs/bitbucket/all-pull-requests) is the same list on the computer.
