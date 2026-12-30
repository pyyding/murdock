---
title: "Artifact adapters: where a pull request's files go"
nav: Artifact adapters
description: Upload pull request pictures and artifacts to S3 or anywhere else. Your coding agent sets it up from one prompt, or you write the small program yourself.
section: setup
order: 4
covers:
  - "docs/artifact-adapters.md#the-protocol-version-1"
  - "docs/artifact-adapters.md#choosing-one-by-hand"
  - crates/core/src/artifact_files/protocol.rs
  - skills/murdock-artifact-adapter/SKILL.md
---

Murdock puts pictures, recordings and HTML pages on your pull requests. On Bitbucket they go to the repository's Downloads, with nothing to set up. GitLab takes them itself. On GitHub, pictures stay on your computer until you choose a place.

You can choose your own place instead: S3, another store like it, an image host or your own server. A small program, the artifact adapter, uploads each file and answers with its address. Your coding agent can write it for you.

## The repository's Downloads

Whoever can read the repository can open the pictures and artifacts there, and anyone if it is public. They stay after the pull request closes. To take one back, delete it on Bitbucket, under Downloads.

- **The token** needs `write:repository:bitbucket`. If yours lacks it, make a new one with [all seven scopes](/docs/connect/bitbucket#the-scopes).
- **The Free plan** has no Downloads for files. In such a workspace pictures stay on your computer until you choose your own place.
- **To turn it off**, use the tick in Settings › Artifacts or the command. Pictures then stay on your computer.

```sh
murdock artifact storage downloads work off
```

Your own place, once set, is used instead of Downloads. To send there only what your own place cannot take, turn Downloads on again.

## Have your agent set it up

Copy this prompt into Claude Code, Codex or another agent, with the name of your connection. Settings › Artifacts has it ready for each one.

```prompt Set up my pictures
Set up where Murdock uploads pictures for my connection work. Run `murdock artifact storage setup work` and follow the steps. Show me the plan and wait for my yes.
```

Your agent asks you up to three questions, one at a time:

1. Where should pictures go?
2. Which bucket, or which server?
3. Who may see them?

It then shows you a plan. Nothing changes until you say yes. After that it writes the program, tries it with a small picture and shows you the address.

Ask it later to change where pictures go or to take it away. Pictures already uploaded stay where they are.

### Who can see a picture

A picture shows in a pull request only if your teammate's browser can open its address.

| You choose | What it means |
|---|---|
| Anyone with the address | The picture stays for good. Its name is long and random, but whoever gets the address can open it. |
| For a few days | The bucket stays private and each address is signed. It stops working after 7 days at most, and the pull request then shows a broken picture. |
| Only on your network | It shows for teammates on your company's network or VPN. |

Teammates who use Murdock see the picture there too once their own connection has the same program. Until then, and for signed addresses always, Murdock shows them a link that opens it.

### Your keys

The program uses a sign-in your own tools already have, such as an AWS profile. Keys stay out of the chat, the program and Murdock's settings.

## Set it by hand

```sh
murdock artifact storage set work '~/bin/upload-to-s3'
murdock artifact storage clear work
```

Each shows its plan first. `set` starts the program once and changes nothing if it does not answer. The setting is a line on the connection in `~/.config/murdock/config.toml`:

```toml
[[connections]]
name = "work"
provider = "bitbucket"
artifacts = { run = "~/bin/upload-to-s3" }
```

| Value | Means |
|---|---|
| `{ run = "PROGRAM ARGS" }` | Murdock starts the program for each request |
| `{ socket = "/run/user/1000/up.sock" }` | a program that is already listening on a Unix socket |
| `"none"` | no adapter, and no Downloads |

For `run` or `socket`, add `identity = "ACCOUNT"` to reject replies from other accounts.

## The protocol, version 1

Each request and reply is a single line of JSON. A command reads the request from stdin and writes the reply on the first line of stdout. If there's no reply, Murdock shows stderr.

Every request has `v` and `op`:

```json
{"v":1,"op":"put","scope":{"forge":"bitbucket","workspace":"baltic-marina-guild","repo":"foghorn-sync","pr":139},"name":"after.png","type":"image/png","data":"iVBORw0…"}
```

Every reply has `ok`:

```json
{"ok":true,"href":"https://foghorn-pr-artifacts.s3.amazonaws.com/1797199955-after.png"}
```

| `op` | The request has | The reply has |
|---|---|---|
| `hello` | | `name`; `ops`, what it can do; `serves`, the addresses it can read back, where `*` is one path segment; `forges`, empty for any; `max_bytes` |
| `whoami` | | `identity` with `id`, and `name` if known; `blocked`, sites a person must allow first |
| `put` | `scope`, `name`, `type`, and `data` in base64 | `href`, and `identity` if known |
| `get` | `url` | `type` and `data`, and `identity` if known |
| `attach` | the same as `put`, with `scope.pr` | `href` if the attachment has an address, and `identity` if known |
| `attachments` | `scope` with `pr` | `attachments`, a list of `name` and `mine`; `mine` is `null` if the host does not say who attached it |
| `attachment` | `scope` with `pr`, `name`, and `by` if known, the account that attached it | `type` and `data`, and `identity` if known |
| `detach` | `scope` with `pr`, and `name` | `ok`, also if it was gone already |
| `signin` | | `ok`, after it opened the host's sign-in |
| `allow` | | `ok`, after it opened the place where a person allows what `blocked` names |
| `reload` | | `ok`, after it read its own files again |

`put` is for a file shown inside text, such as a picture in the description. `attach` is for a file that belongs to the pull request, such as an artifact's page; offer it only if the host attaches files to a pull request. If an attachment has no address, leave `href` out and offer `attachments`, `attachment` and `detach` too: Murdock reads it and removes it by the name it sent. `detach` removes only what this account attached. `hello` and `put` are enough. `get` reads a file back, for the addresses in `serves`. Murdock loads no other address by itself: where it has no copy of a picture, it shows a link.

`scope.forge` is `bitbucket`, `github` or `github-enterprise`. `scope.pr` is missing when the pull request does not exist yet.

### Refuse a request

```json
{"ok":false,"kind":"too_big","error":"the limit here is 10 MB"}
```

`error` is shown to a person. For `signed_out`, say in it how to sign in, such as the command to run: the app shows it under **How to sign in** when the program has no `signin`. `kind` is `unreachable`, `signed_out`, `wrong_identity`, `not_allowed`, `unsupported`, `too_big` or `other`.

## A program for S3

Your agent starts from this one. It needs Python 3 and the `aws` command. Fill in the five lines in capitals, save it and make it executable.

```python
#!/usr/bin/env python3
"""Keeps a pull request's pictures in a bucket: puts one up and answers with its address, and reads it back."""
import base64, json, mimetypes, re, secrets, subprocess, sys
from urllib.parse import quote, unquote

AWS = ["aws", "--profile", "default", "--region", "eu-west-1"]
BUCKET = "foghorn-pr-artifacts"
FOLDER = "pull-requests"
ADDRESS = f"https://{BUCKET}.s3.eu-west-1.amazonaws.com"  # "" signs each address instead
SIGNED_DAYS = 7
SIGNED_OUT = r"SSO (session|token)|(session|token) has expired|unable to locate credentials"


def aws(*words, data=None):
    try:
        done = subprocess.run([*AWS, *words], input=data, capture_output=True, timeout=100)
    except FileNotFoundError:
        raise RuntimeError(f"`{AWS[0]}` is not on this computer")
    except subprocess.TimeoutExpired:
        raise RuntimeError("the bucket did not answer in time")
    if done.returncode:
        said = done.stderr.decode(errors="replace").strip().splitlines()
        raise RuntimeError(said[-1] if said else "the bucket did not take it")
    return done.stdout


def put(name, kind, data):
    if not kind.startswith(("image/", "video/")):
        return {"ok": False, "kind": "unsupported", "error": "this adapter takes pictures and recordings only"}
    key = f"{FOLDER}/{secrets.token_urlsafe(16)}/{name.replace('/', '-')}"
    aws("s3", "cp", "-", f"s3://{BUCKET}/{key}", "--content-type", kind, data=data)
    if ADDRESS:
        return {"ok": True, "href": f"{ADDRESS}/{quote(key)}"}
    signed = aws("s3", "presign", f"s3://{BUCKET}/{key}", "--expires-in", str(SIGNED_DAYS * 86400))
    return {"ok": True, "href": signed.decode().strip()}


def get(url):
    key = unquote(url.removeprefix(ADDRESS + "/"))
    data = base64.b64encode(aws("s3", "cp", f"s3://{BUCKET}/{key}", "-")).decode()
    return {"ok": True, "type": mimetypes.guess_type(key)[0] or "application/octet-stream", "data": data}


def answer(ask):
    if ask["op"] == "hello":
        serves = [f"{ADDRESS}/{FOLDER}/*/*"] if ADDRESS else []
        return {"ok": True, "name": "s3", "ops": ["put", "get"], "serves": serves}
    if ask["op"] == "put":
        return put(ask["name"], ask["type"], base64.b64decode(ask["data"]))
    if ask["op"] == "get" and ADDRESS:
        return get(ask["url"])
    return {"ok": False, "kind": "unsupported", "error": f"this adapter does no {ask['op']}"}


try:
    said = answer(json.loads(sys.stdin.readline()))
except RuntimeError as why:
    kind = "signed_out" if re.search(SIGNED_OUT, str(why), re.IGNORECASE) else "other"
    said = {"ok": False, "kind": kind, "error": str(why)}
print(json.dumps(said))
```

A new bucket is private. For an address anyone can open, allow everyone to read that one folder. To keep the bucket private, set `ADDRESS` to `""` and each address is signed for a few days.

## Which files Murdock fetches

- It sends `get` only for an address that matches `serves` and starts with `https://`, and never for one with `..`, `?`, `#` or an encoded dot or slash in it. Anyone who opens a pull request can write an address in its description.
- It keeps a fetched file in `~/.cache/murdock/pictures` and does not ask for it again.
- After an upload, Murdock shows your copy of the file.

## Try it by hand

```sh
murdock artifact storage status --connection work
murdock artifact storage put after.png --connection work
murdock artifact storage fetch URL
murdock artifact storage attachments 1
murdock artifact storage fetch NAME 1
```

Without `--connection`, they use the repository you are in. The last two list what is attached to pull request 1 and read one attachment by its name.

`murdock artifact storage status` says where pictures go, then what the program said in `hello`:

```text
`work`: Your own place: `~/bin/upload-to-s3`.
name     s3
ops      put get
serves   https://foghorn-pr-artifacts.s3.eu-west-1.amazonaws.com/pull-requests/*/*
```
