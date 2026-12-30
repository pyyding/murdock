---
name: murdock-artifact-adapter
description: Set up, change or take away where Murdock uploads the pictures of a person's pull requests, on Amazon S3, a store like it (Cloudflare R2), an image host or a server of their own. Works on one connection at a time. It asks a few questions, shows a plan, then writes a small program, sets it in Murdock and tries it with a picture. Use when the user pastes the prompt from Murdock's Settings › Artifacts, asks for pictures to show in their pull requests, or says where Murdock should upload them.
---

# Where pull request pictures go

Murdock gives each picture to a small program, an artifact adapter. The program uploads it and answers with
its address, and Murdock writes the address into the pull request. You ask this person a few questions,
write the program, and try it. Change nothing before they say yes to your plan.

Start with `murdock artifact storage setup CONNECTION`. It prints what the connection uses now, where the program
goes, and these steps. If it says there is nothing to set up, say so and stop.

## 1. Look

- See which tools and sign-ins are here: `command -v aws`, then the names alone, `grep '^\[' ~/.aws/config`, or the
  tool of the store they name. The program uses one of these sign-ins.
- **Keys never go in this chat, the program, Murdock's settings or a repository.** Never ask for one and never
  print one. If no sign-in works, the person signs in themselves, in their own terminal (`aws configure sso`,
  `aws login` or `aws configure`), and tells you when it is done.
- If the connection already has an adapter, ask first: keep it, change it, or take it away?

## 2. Ask

One question at a time, in plain words, with your suggestion first. Skip what they already told you.

1. **Where should pictures go?** Amazon S3 (suggest it where `aws` is here), a store like it such as
   Cloudflare R2, an image host, a server of their own, or something else.
2. **Which bucket?** Offer the ones their sign-in lists (`aws s3api list-buckets`). For another place, ask for
   what it needs: the folder on the server, or the host's name.
3. **Who may see them?** Say this first: a picture shows in a pull request only if the teammate's browser can
   open its address.
   - **Anyone who has the address**, for as long as the file is there. The names are long and random, so
     nobody guesses one, but an address that is passed on opens for anyone. Suggest this, unless their
     pictures show customers' data or secrets.
   - **For a few days.** The bucket stays private and each address is signed. It stops after 7 days at most,
     sooner if the sign-in itself ends sooner (a company sign-in often ends within hours). After that the
     pull request shows a broken picture.
   - **Only on your network**, where the bucket or server opens only there, such as on the company's VPN.

## 3. Show the plan

Run this. It prints what it would change, changes nothing and exits with 3:

    murdock artifact storage set CONNECTION 'PROGRAM'

Then show the plan on one screen, without the `--yes` line: where pictures go, who can see them and for how
long, which sign-in is used, the program's path, the line in Murdock's settings, and that you will upload one
small picture to try it. Wait for a yes. If the plan changes, show it again.

## 4. Do it

1. Write the program to PROGRAM and make it executable (`chmod 700`). Start from the one below.
2. Run the command of step 3 with the `--yes=CODE` it printed. It starts the program once, and sets nothing if
   the program does not answer.
3. Try it with a real picture, a small PNG: one they name, or one you make.

       murdock artifact storage put FILE --connection CONNECTION

4. Open the address it printed the way a teammate would, with no sign-in:

       curl -s -o /dev/null -w '%{http_code} %{content_type}\n' 'ADDRESS'

   It must say `200` and a picture type, and the address must start with `https://`: Murdock shows any other as a link.
   Then show the person the address and ask whether they see the picture.

If your sandbox blocks a write or the network, ask to run that same command outside it.

## 5. Finish

In a few lines: what is set; that `murdock pr PR attach FILE "CAPTION"` puts a picture in a pull request; that teammates
see it on the host's page, and in Murdock too once their own connection has this program (until then, and for signed
addresses always, Murdock shows them a link); and that they can ask you to change this or take it away.

## The program, for S3

Fill in the five lines in capitals. It needs Python 3 and the `aws` command.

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

- **AWS:** their profile and the bucket's region. The app does not see what a terminal exports, so name the profile
  here, and write the whole path of `aws` (`command -v aws`).
- **A store like S3:** add `"--endpoint-url", "https://…"` to AWS, and make ADDRESS the store's public address.
- **Another place:** keep `answer` and write `put` and `get` anew. `put` gets a file's name, type and bytes and answers
  with its address; `get` reads one back. `signed_out` as the kind of a failure has Murdock say so over its list. A key, if they need one, comes from the system's secret store as they run.
- The whole protocol is at https://getmurdock.com/docs/artifact-adapters.md.

## When it does not work

Say what happened in plain words and ask. Never work around it by yourself.

- **`aws` is missing:** offer to install it (https://aws.amazon.com/cli), or another place. Install nothing without a yes.
- **The bucket is not there, or the name is wrong:** ask again. Make a bucket only after a yes of its own.
- **Not allowed to upload:** their sign-in lacks `s3:PutObject` on that folder. Say exactly that: whoever looks
  after the account can allow it.
- **The address answers 403:** the bucket is private, as every new one is. Either that one folder is opened to
  everyone (show the bucket policy and the public access setting, and get a yes of its own), or addresses are signed.
- **It works in your terminal and not in the app:** the program leans on your shell's `PATH` or exports. Try it bare:
  `echo '{"v":1,"op":"hello"}' | env -i HOME="$HOME" PATH=/usr/bin:/bin PROGRAM`

## Change it or take it away

- **Change:** show what would differ, get a yes, edit the program, and try it again as in step 4. If the settings name
  a program that is not at PROGRAM, somebody wrote it themselves: leave that file alone and write a new one.
- **Take away:** `murdock artifact storage clear CONNECTION` prints its plan and changes nothing. Show it, and after a yes run it
  with its `--yes=CODE`. Pictures already uploaded stay where they are, and pull requests keep their addresses.
