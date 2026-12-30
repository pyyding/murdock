---
title: Add screenshots to a Bitbucket pull request from a script
nav: Images in a pull request
description: Bitbucket Cloud has no API for pictures in a pull request. How Murdock puts them in the repository's Downloads, or in a place of your own.
section: bitbucket
order: 7
covers:
  - "docs/artifact-adapters.md#the-protocol-version-1"
  - crates/core/src/artifact_files/protocol.rs
---

Bitbucket Cloud has no API for uploading a picture to a pull request. Murdock puts the picture in the repository's Downloads, which has one, and adds its URL to the pull request description. You can choose your own place instead, such as S3.

![A pull request with a picture from before the change beside its description, and one from after it](../media/pictures.webp)

## What the Bitbucket API accepts

In the browser you can paste or drop a picture into a description or a comment. A script cannot:

- [Bitbucket's API description](https://api.bitbucket.org/swagger.json) has no endpoint for a pull request's pictures or attachments.
- A picture pasted in the browser cannot be read back with a token either. The [request for that](https://jira.atlassian.com/browse/BCLOUD-18906) is closed as Won't Fix.
- [Text attachments through the API](https://jira.atlassian.com/browse/BCLOUD-10419) is still an open request.

Checked 14 December 2026. The API accepts Markdown, so you can embed a picture hosted elsewhere.

## Put a picture in a pull request

You need Murdock [installed](/docs/start) and [Bitbucket connected](/docs/connect/bitbucket).

```sh
murdock pr 139 attach after.png "One row is drawn again"
```

This uploads the file and adds it to the description. Before the pull request exists, `murdock artifact add after.png --describe` keeps the picture with the branch, and `murdock push` sends it up with the rest. The same goes for an open pull request with commits you haven't pushed yet.

Whoever can read the repository can open the picture, and anyone if it is public. It stays in Downloads after the pull request closes. To take it back, delete it on Bitbucket, under Downloads.

## Have your agent set up your own place

A workspace on Bitbucket's Free plan has no Downloads for files, and you may want to keep pictures somewhere else. Copy this prompt into Claude Code, Codex or another agent, with the name of your connection. Settings › Artifacts has it ready for each one.

```prompt Set up my pictures
Set up where Murdock uploads pictures for my connection work. Run `murdock artifact storage setup work` and follow the steps. Show me the plan and wait for my yes.
```

Your agent asks where pictures should go and who may see them, shows you a plan and waits for your yes. Then it writes the adapter, tries it with a small picture and shows you the address. It uses a sign-in your own tools already have, so no key goes in the chat.

A picture shows in the pull request only if your teammate's browser can open its address. Keep screenshots with customer data somewhere your reviewers have to sign in.

To write the program yourself, start from the one for S3 in [Artifact adapters](/docs/artifact-adapters#a-program-for-s3).

## Check the adapter

```sh
murdock artifact storage status --connection work
murdock artifact storage put after.png --connection work
```

```text
`work`: Your own place: `~/.config/murdock/artifacts/work`.
name     s3
ops      put get
serves   https://foghorn-pr-artifacts.s3.eu-west-1.amazonaws.com/pull-requests/*/*
https://foghorn-pr-artifacts.s3.eu-west-1.amazonaws.com/pull-requests/Vq3nXh0Jm2cT8sLwYb1KdA/after.png
```

## Limits

- Murdock has no storage of its own. With Downloads off or on the Free plan, and no place of your own, pictures stay with the branch on your computer.
- `attach` writes to the description, not to a comment.

GitLab accepts uploads through its API, so it needs no adapter. [Artifact adapters](/docs/artifact-adapters) has the whole protocol, and [the command line guide](/docs/bitbucket/cli) the other commands.
