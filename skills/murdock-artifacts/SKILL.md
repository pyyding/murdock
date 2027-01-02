---
name: murdock-artifacts
description: Add a screenshot, recording or any other file (a CSV, a report) of the change you are building to its pull request in Murdock, one at a time, with `murdock artifact add` — kept locally for good, and with `--describe` sent into the pull request's description (now, or when the pull request is pushed); `murdock artifact publish` puts an HTML or Markdown page on the pull request for its reviewers. Use when the user asks you to take screenshots and add them to the PR, to show what you built in the PR, or when the repository's agent instructions say to add artifacts while building.
---

# Murdock artifacts

An artifact is any file of the change — a picture, a recording, a page, a CSV, something you generated
along the way. `artifact add` files it with its branch the moment you make it. It stays on this computer,
and only a person removes one (`murdock artifact remove N`, or its Remove button). Two ways bring one to
the reviewers: a picture added with `--describe` goes into the pull request's description, and
`artifact publish` puts an HTML or Markdown page on the pull request under a name.

```sh
murdock artifact add shot.png --caption "The empty state after the fix"            # kept locally
murdock artifact add shot.png --caption "Settings › Members, new layout" --describe # also in the description
murdock artifact add timings.csv --caption "Load times before and after"           # any file type
murdock artifact list            # what is on the pull request, then those kept here, numbered, each with where it is used
murdock artifact show 3          # one of them as it reads
murdock artifact remove 3        # take one kept here off the list (the user's call, not yours)
murdock artifact send            # send the queued pictures again, after fixing what stopped them
murdock artifact publish report.html   # put a page on the pull request, once it is on the host
```

## A picture in the middle of the description

`--describe` puts a picture at the description's end. To put a picture or recording where the
words about it are, write it into the description yourself, on a line of its own, by file or by
artifact number, and hand the text to Murdock:

```markdown
The list was slow to filter.

![Filtering 2,000 workspaces, before](shots/before.png)

Now it filters as you type.

![The same list, after](artifact:3)
```

```sh
murdock pr BRANCH description edit --file pr.md   # or: track main --title … --description-file pr.md
```

- A path is read from where you run the command and must lie in the checkout or the temporary
  folder (a temporary file must be yours); `artifact:N` is the number `artifact list` shows. Write a path with spaces in angle brackets:
  `![after](<shots/after one.png>)`. A title after the path is kept.
- Pictures (png, jpg, gif, webp) and recordings (mp4, mov, webm) go in, and the file's bytes must
  be what its name says; any other file is refused. Names inside code are left alone.
- Each named file becomes an artifact of the branch and goes up through the connection's artifact storage where
  it stands: at `murdock push` for a local PR, and for one on the host whose commits are not all pushed; else at once. The command
  prints each file as it goes up, so if one fails part way you know which are on the host already;
  run it again and those are not sent twice. Only the branch's own artifacts are ever sent.
  Only its link changes, and a caption moves to the host's form; every other byte stays as written.
- A name that is no file is refused and nothing is written, so fix it and run again.
- Links already in the description (and GitLab's `/uploads/`) are left as they are.
- **Captions.** A picture's caption shows under it. The quickest way: give the artifact one
  (`artifact add FILE --caption TEXT`) and write `![alt](artifact:N)`; it takes the artifact's caption in the
  form the host draws. To write one yourself, either is taken as written and moved to the
  host's form on the way up:
  - Bitbucket's own: `![alt](FILE){: data-caption='The list, after' }`
  - the line under it, joined by a `\` at the picture's line end: `![alt](FILE)\` then `*The list, after*`
  A title, `![alt](FILE "The list, after")`, is no caption: hosts show it only on hover. Only a
  picture on a line of its own takes a caption.

## A picture in a comment

Write it into a comment, a reply or an edit by its path, `![after](shots/after.png)`: it goes up and the comment carries
the host's address. It must lie in the checkout, the temporary folder or `/tmp`, and outside a `>` quote. If it does not go
up, nothing is sent and the message names the file.

## Notes

- Run from the change's checkout (the branch is the checked-out one), or pass `--branch B`.
- Copy nothing anywhere first: `artifact add` copies the file into the store, so a capture in
  `/tmp` is fine.
- `--describe` takes pictures only (png, jpg, gif, webp); a recording goes in by name in the
  text (above). Any other file is only kept here.
- If the pull request is not on the host yet (a local PR), a `--describe` artifact is **queued** and
  goes up when `murdock push` creates the pull request. Say so to the user; do not push to get it
  there unless they asked you to push.
- GitHub and GitLab take a picture themselves. On Bitbucket it goes to the repository's Downloads. Where the user chose
  an artifact adapter on Bitbucket or GitHub, it goes through that (`murdock artifact storage` says which). If it does not go up, the artifact stays queued: tell the user what
  `murdock artifact storage` says, and do not retry in a loop. Only where `murdock artifact storage` says nothing takes it, leave `--describe` off: the artifact still shows on the change's page,
  and a local PR whose description shows a picture is refused at `murdock push`.
- No pull request is needed, local or on the host: an artifact is filed by branch and shows on the
  change's page (the branch's draft page included) at once, ready to pick up later.
- When the user asks for screenshots or artifacts, add each with `artifact add` as you take it while
  you work.
- Each artifact records the commit the branch was at. Once commits land on top (or the branch is
  rewritten) the page and `artifact list` mark it *possibly out of date*; take a new one when what
  it shows changed, rather than leaving the old one as the only picture.
- Add one artifact per thing worth seeing, each with a caption a reviewer can read without the
  diff. Do not add near-duplicates; the description is read by people.

- Something for the reviewers to read on the host — a report, a page with charts, a before and
  after — is **published**, not put in the description: `murdock artifact publish report.html` (or
  `.md`) once the pull request is on the host. A page carries its scripts, styles and pictures inside it:
  nothing from another site loads unless the reader asks. Publishing the same name again replaces
  it; on Bitbucket and GitLab that asks first (exit 3, then `--yes=CODE`) (`docs/artifacts.md`).

How to take the picture is the repository's business — its own instructions, a headless run of
the app (Murdock's own: `scripts/demo.sh`).
