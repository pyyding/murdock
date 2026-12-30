---
title: Pair your iPhone and review pull requests
nav: iPhone app
description: Pair an iPhone with Murdock on your computer over Tailscale, then review, approve and merge from the phone.
section: using
order: 5
draft: true
covers:
  - docs/mobile.md
  - crates/core/src/review/viewed.rs
  - "docs/multi-machine.md#reachability-pairing-revocation-scoped-auth"
---

You can review, approve and merge pull requests on your iPhone through Murdock on your computer. The computer has to be on. Both devices need Tailscale.

![The Review tab: three pull requests are waiting](./media/phone-review.webp)

**On Bitbucket:** [Bitbucket pull requests on an iPhone](/docs/bitbucket/iphone).

## Pair your iPhone

Connect both devices to the same [Tailscale](https://tailscale.com) network. Start the server on your computer.

```sh
murdock serve --tailscale
```

In another terminal, generate a pairing code. Scan it with the iPhone app.

```sh
murdock machines pair --act
```

| | The phone may |
|---|---|
| `murdock machines pair` | read |
| `murdock machines pair --act` | read, comment, approve, push and merge |

The code works once and expires after ten minutes. `murdock serve` listens on your own computer or your tailnet, and refuses any other address.

```prompt Pair my phone
Set up this computer so my iPhone can reach murdock.

1. Check that Tailscale is running here (`tailscale status`). If it is not, tell me and stop.
2. Set up `murdock serve --tailscale` as a user service that keeps running after this session. Show me the setup and wait for my yes before enabling it.
3. Ask whether the phone may approve, merge and push or only read. Run `murdock machines pair --act` for those actions or omit --act for read-only access. Show me the code to scan.
4. Explain how to revoke access with `murdock machines list` and `murdock machines revoke NAME`.
```

## Find a pull request

- **Review**: what others have open, the ones waiting for you first.
- **Mine**: your pull requests, the ones ready to merge on top. A stack is one row, which opens the pull request to act on next.
- **Search**: any pull request, closed ones too, with the same filters as the window. Paste a pull request link to find that one.

A pull request opens on its description, threads and builds, then its files. When reviewing someone else’s work with `--act`, look for **Approve** at the bottom of the pull request and of its last file. Hosts that allow it also offer **Request changes** before your first verdict. Either button opens **Submit review**, which shows your pending comments and takes a summary. Nothing is sent before you press the button there. After you respond, use the bar to merge or to open the next pull request.

When you have read a file, tap the tick at the top. It stays until that file's diff changes.

Tap a line to comment on it. **Post now** sends the comment at once. **Start review** keeps it until you submit the review. Use **Add to review** for the next one.

The phone and desktop app share pending comments. Start a review on one and send it from the other.

## Face ID

The app shows the plan, then asks for Face ID before a merge, push, restack or any other action that moves a branch. The plan of a merge names every branch it retargets, deletes, restacks or pushes, and lets you keep the merged ones.

## Report a problem

Open Settings on the phone and tap **Report a problem** or **Suggest an idea**. A new issue on GitHub opens in the browser, with the app's version filled in. After a crash the app shows you the report and asks whether to open an issue with it. An issue is public, and nothing is posted before you submit it.

## Several computers

Pair the phone with each computer. Use the menu at the top to switch between them.

## Revoke a phone's access

```sh
murdock machines list
murdock machines revoke NAME
```

The next request from that phone is refused.

## When the computer is asleep

The phone says which computer it looked for, and shows what it last read with the time. It cannot approve or merge until the computer answers.

## Limits

- It holds no token for your host.
- It does not resolve conflicts or edit code.
