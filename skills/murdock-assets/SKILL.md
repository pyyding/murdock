---
name: murdock-assets
description: Add a screenshot, recording or any other file (a CSV, a report) of the change you are building to its pull request in Murdock, one at a time, with `murdock asset add` — kept locally for good, and with `--describe` sent into the pull request's description (now, or when the pull request is pushed). Use when the user asks you to take screenshots and add them to the PR, to show what you built in the PR, or when the repository's agent instructions say to add description assets while building.
---

# Murdock assets

An asset is any file of the change — a picture, a recording, a CSV, something you generated
along the way — filed with its branch the moment you make it. Assets are local, and only a person
removes one (`murdock asset remove N`, or its Remove button). A picture added with `--describe` is
also for the reviewers: it goes up to the host and into the pull request's description as an
inline picture.

```sh
murdock asset add shot.png --caption "The empty state after the fix"            # kept locally
murdock asset add shot.png --caption "Settings › Members, new layout" --describe # also in the description
murdock asset add timings.csv --caption "Load times before and after"           # any file type
murdock asset list            # this branch's assets, numbered, each with where it is used
murdock asset remove 3        # take one off the list (the user's call, not yours)
murdock asset publish         # send the queued ones again, after fixing what stopped them
```

## A picture in the middle of the description

`--describe` puts a picture at the description's end. To put a picture or recording where the
words about it are, write it into the description yourself, on a line of its own, by file or by
asset number, and hand the text to Murdock:

```markdown
The list was slow to filter.

![Filtering 2,000 workspaces, before](shots/before.png)

Now it filters as you type.

![The same list, after](asset:3)
```

```sh
murdock pr BRANCH description edit --file pr.md   # or: track main --title … --description-file pr.md
```

- A path is read from where you run the command and must lie in the checkout or the temporary
  folder (a temporary file must be yours); `asset:N` is the number `asset list` shows. Write a path with spaces in angle brackets:
  `![after](<shots/after one.png>)`. A title after the path is kept.
- Pictures (png, jpg, gif, webp) and recordings (mp4, mov, webm) go in, and the file's bytes must
  be what its name says; any other file is refused. Names inside code are left alone.
- Each named file becomes an asset of the branch and goes up through the connection's artifact storage where
  it stands: at `murdock push` for a local PR, and for one on the host whose commits are not all pushed; else at once. The command
  prints each file as it goes up, so if one fails part way you know which are on the host already;
  run it again and those are not sent twice. Only the branch's own assets are ever sent.
  Only its link changes, and a caption moves to the host's form; every other byte stays as written.
- A name that is no file is refused and nothing is written, so fix it and run again.
- Links already in the description (and GitLab's `/uploads/`) are left as they are.
- **Captions.** A picture's caption shows under it. The quickest way: give the asset one
  (`asset add FILE --caption TEXT`) and write `![alt](asset:N)`; it takes the asset's caption in the
  form the host draws. To write one yourself, either is taken as written and moved to the
  host's form on the way up:
  - Bitbucket's own: `![alt](FILE){: data-caption='The list, after' }`
  - the line under it, joined by a `\` at the picture's line end: `![alt](FILE)\` then `*The list, after*`
  A title, `![alt](FILE "The list, after")`, is no caption: hosts show it only on hover. Only a
  picture on a line of its own takes a caption.

## Notes

- Run from the change's checkout (the branch is the checked-out one), or pass `--branch B`.
- Copy nothing anywhere first: `asset add` copies the file into the store, so a capture in
  `/tmp` is fine.
- `--describe` takes pictures only (png, jpg, gif, webp); a recording goes in by name in the
  text (above). Any other file stays a plain asset.
- If the pull request is not on the host yet (a local PR), a `--describe` asset is **queued** and
  goes up when `murdock push` creates the pull request. Say so to the user; do not push to get it
  there unless they asked you to push.
- On Bitbucket a picture goes to the repository's Downloads, or through the artifact adapter the user chose, as
  on GitHub (`murdock artifact storage` says which). If it does not go up, the asset stays queued: tell the user what
  `murdock artifact storage` says, and do not retry in a loop. Only where `murdock artifact storage` says nothing takes it, leave `--describe` off: the asset still shows on the change's page,
  and a local PR whose description shows a picture is refused at `murdock push`.
- No pull request is needed, local or on the host: an asset is filed by branch and shows on the
  change's page (the branch's draft page included) at once, ready to pick up later.
- When the user asks for screenshots or assets, add each with `asset add` as you take it while
  you work.
- Each asset records the commit the branch was at. Once commits land on top (or the branch is
  rewritten) the page and `asset list` mark it *possibly out of date*; take a new one when what
  it shows changed, rather than leaving the old one as the only picture.
- Add one asset per thing worth seeing, each with a caption a reviewer can read without the
  diff. Do not add near-duplicates; the description is read by people.

- Something for the reviewers to read on the host — a report, a page with charts, a before and
  after — is an **artifact**, not a description picture: `murdock artifact add report.html` (or
  `.md`) once the pull request is on the host. A page carries its scripts, styles and pictures inside it:
  nothing from another site loads unless the reader asks. Publishing the same name again replaces
  it; on Bitbucket and GitLab that asks first (exit 3, then `--yes=CODE`) (`docs/artifacts.md`).

How to take the picture is the repository's business — its own instructions, a headless run of
the app (Murdock's own: `scripts/demo.sh`).
