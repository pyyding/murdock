---
name: murdock-release
description: Release a new version of Murdock from its own repository — cut the release branch, write what is new, check it, tag it, watch the build and hand over the draft — or send out a fix to a version that is out. Use when the user says "let's release", "cut a release", "ship 0.2.0", asks what a release still needs, or says a release is bad.
---

# Releasing Murdock

`docs/release.md` is the page behind this; read "Every release" and "When something is wrong".
Everything is `scripts/release.sh`: each command says what is missing in words, and run again it
carries on where it stopped. Work in a worktree or the main checkout, with nothing uncommitted.

1. **What is missing.** `scripts/release.sh check --ci`. The user has the keys and the accounts, so
   hand them what only they can do as a short list, each with where it goes (docs/release.md, "The
   first time"). Never ask for a key or a password in the chat, and never print one. What you can
   do, such as putting a public key or an address in `release/release.toml`, you do, and land on main.
   When it asks for a rehearsal, start it with the command it prints and wait for it.
2. **Cut.** `scripts/release.sh cut` (the next minor), `cut 0.2.0`, or for a fix to what is out,
   without what main has since, `cut --from v0.2.0`. Say which version you chose and why.
3. **The notes.** Rewrite the draft in `release/notes/<version>.md`: it is the release page, the
   update button's card and the site's changelog. Read the commits behind a line when the line does
   not say what changed for a user. Five bullets or so, the one people will care about first, each
   what they can now do or what no longer goes wrong, in plain words: no module names, no pull
   request numbers, nothing only a developer of Murdock would notice. Delete the draft's comment,
   commit, and show the user the notes.
4. **Try it.** `just release-smoke`, then look at its pictures. A fix goes on this branch: commit,
   `scripts/release.sh cut` again.
5. **Ship.** `scripts/release.sh ship` runs the whole check and prints what would happen, with exit
   code 3. Show that to the user and wait for a yes, unless they already said to release. Then
   `ship --yes`. If it ends with a merge to make, make it, check it and push it: that is part of the
   release.
6. **The draft.** Watch the workflow (`gh run watch`). When it fails, its first red step says what
   is missing; after a setting is mended, `gh run rerun --failed` is enough. When the code has to
   change, nobody has the version yet: "When something is wrong" in docs/release.md.
7. **Publish** is the user's press: give them the draft's address and ask them to open the download
   on a machine first. Publish it yourself only when they say so in as many words. Then
   `murdock update --check` on an installed copy should say the new version.

A published version never changes. A bad one is stopped (`gh release edit v<the one before> --latest`,
with the user's yes) and answered with a higher one, at once, by `cut --from`.
