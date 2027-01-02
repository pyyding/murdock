# Releasing Murdock

A release is a set of files and one small signed file, the **manifest**, that says where they are.
Every installed copy asks one address for the manifest, checks its signature with a key compiled
into it, and fetches what it names. Nothing here depends on which host serves the files.

| | |
|---|---|
| Version | `version` under `[workspace.package]` in `Cargo.toml`, and nowhere else |
| What a build is given | `release/release.toml`: the manifest's address, the files' address, the public key, the Apple team, the public repository, where feedback goes. Nothing in it is secret |
| What is new | `release/notes/<version>.md`, a bullet each: the release page's text, the card on the update button, **Settings › Updates** and the site's changelog |
| The script | `scripts/release.sh cut \| ship \| check \| build \| manifest \| verify`. Only `ship --yes` sends anything anywhere |
| Told to an agent | "let's release": `skills/murdock-release` |
| CI | `.github/workflows/release.yml`: a tag `v<version>` ends in a **draft** release. Publishing the draft is the moment it goes out. Started by hand it is a rehearsal |

## The first time

Only you can do these. They are in the order that unblocks the next one, and
`release/flow.py` names them by number.

### 2. Settle what can never change

- **The bundle id**, `com.getmurdock.desktop` (`BUNDLE_ID` in `crates/core/src/brand.rs`, and
  `AppBundleInfo.plist`). macOS ties the keychain and permissions to it. The phone app's is
  `com.getmurdock.mobile` (`apps/mobile/app.json`). A test holds them together.
- **The licence** is MIT (`LICENSE`), held by "The Murdock authors". Every release carries the file.
- **From the launch on, somebody has data to lose.** Take point 4, "Nobody uses this yet", out of `REVIEW.md`: from then
  a change that breaks an earlier version's settings is a bug.

### 3. Apple

1. Join the Apple Developer Program: <https://developer.apple.com/programs/enroll/>.
2. Your **Team ID** is under <https://developer.apple.com/account> › Membership details. Put it in
   `release/release.toml` as `team_id`.
3. On the Mac that builds: Xcode › Settings › Accounts › your team › **Manage Certificates…** › **+** ›
   **Developer ID Application**. Only the account holder can make one. Check it with
   `security find-identity -v -p codesigning`. Then export it from Keychain Access as a `.p12` and
   keep that file safe.
4. App Store Connect › Users and Access › **Integrations** › App Store Connect API › Team Keys › **+**,
   with the **Developer** role: <https://appstoreconnect.apple.com/access/integrations/api>.
   Download the `.p8` (it can be downloaded once) and note the Key ID and the Issuer ID.
5. Keep it in the Mac's keychain under a name:

   ```sh
   xcrun notarytool store-credentials murdock-notary \
     --key ~/Downloads/AuthKey_XXXXXXXXXX.p8 --key-id XXXXXXXXXX --issuer xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx
   export MURDOCK_NOTARY_PROFILE=murdock-notary
   ```

App Store Connect is used for notarization alone. Murdock is not an App Store app: the store's
sandbox would keep it from your repositories, `git` and your agents.

### 4. The update key

```sh
mkdir -p ~/murdock-keys && cargo run -p murdock-release -- keygen ~/murdock-keys
```

It asks for a password. Put the printed `public_key` line in `release/release.toml`, and put
`murdock.key` and its password in your password manager. **If the key is lost, no installed copy can
ever update itself again**; if it leaks, whoever has it and the download address can update every copy.

### 5. Move the repository

1. **A public one starts with a new history**, of one commit, before anything is pushed or tagged. The old commits were
   never written to be read by others, and what was public once stays so. Nothing in a release counts commits. The old address
   cannot take the new history, so leave out the two `--add --push` lines below. Each checkout of the old history has to be
   cloned again: the button and `just update` say so and change nothing. Never push `refs/murdock/data` or an old branch there
   either: the first holds the title and text of every branch and local pull request there ever was.

   For SHA-256, choose it as you make the empty repository, as it can never be changed. Git moves nothing between the
   two formats, so ours begins in a folder of its own. In the main checkout:

   ```sh
   git init --object-format=sha256 -b main ../murdock-sha256
   git archive main | tar -x -C ../murdock-sha256
   cd ../murdock-sha256
   git add -A -f && git commit -m "Murdock"
   git remote add origin git@github.com:OWNER/murdock.git
   git push -u origin main
   ```

   That takes the place of point 2. Land what is open first: the old checkout and its worktrees are to read from after it.
   CI needs `actions/checkout` 6.0.3 or later. Cargo cannot read such a repository yet, so nobody can
   `cargo install --git` it. The downloads of a release are not touched by that.
2. Make the new one, empty, then in the main checkout:

   ```sh
   OLD=$(git remote get-url origin)
   git remote set-url origin git@github.com:OWNER/murdock.git
   git remote set-url --add --push origin git@github.com:OWNER/murdock.git
   git remote set-url --add --push origin "$OLD"
   git push -u origin main
   ```

   Reads come from the new address and **every push goes to both**, so a checkout on another machine
   that still has the old address keeps updating as before. The old one is a copy to read from: land
   work only from machines that have the new address. `cut` and `ship` refuse when the old address has
   commits the new one lacks, and say how to bring them over.
3. The other machines can take the new address whenever you are at them: `git remote set-url origin …`
   in their main checkout. When the last one has, `git remote set-url --delete --push origin "$OLD"`.

### 6. Where the files live

The manifest's address is compiled into every copy for good, so choose one you can keep.

- **A public GitHub repository** works with no server. While the source is private, make a second,
  public one for the files alone, with a README in it: a private repository's downloads need a login,
  and GitHub publishes no release of an empty one. Then in
  `release/release.toml`:

  ```toml
  manifest_url = "https://github.com/OWNER/murdock-releases/releases/latest/download/manifest.json"
  files_url = "https://github.com/OWNER/murdock-releases/releases/download/v{version}"
  ```
- **A domain of your own** outlives any host: point `manifest_url` at it and redirect or copy the
  one file. Redirects are followed.

### 7. CI

On GitHub, under Settings › Secrets and variables › Actions:

| Name | Kind | What |
|---|---|---|
| `MURDOCK_SITE_URL` | variable | Optional HTTPS origin for documentation links. Set it for both the app and site builds. Both default to `https://getmurdock.com` from `site/app-links.json`, including debug builds. This leaves the update address and the repository alone. |
| `MURDOCK_SIGN_KEY` | secret | the whole text of `murdock.key` |
| `MURDOCK_SIGN_PASSWORD` | secret | its password |
| `RELEASES_TOKEN` | secret | only for a separate files repository: a fine-grained token with **Contents: write** on it |
| `RELEASES_REPO` | variable | that repository, `OWNER/murdock-releases` |
| `MURDOCK_NOTARY_PROFILE` | variable | `murdock-notary` |

On the Mac itself `MURDOCK_SIGN_IDENTITY` picks the certificate ("Developer ID Application: …"; the team's one when left out), and `MURDOCK_NOTARY_KEY_FILE`, `MURDOCK_NOTARY_KEY_ID` and `MURDOCK_NOTARY_ISSUER` stand in for the notary profile with an API key.

The Mac is a self-hosted runner: Settings › Actions › Runners › **New self-hosted runner** › macOS,
then follow its commands, and `./svc.sh install && ./svc.sh start` so it runs in your login session,
where the keychain is open. Put its folder in your home folder: macOS keeps a service out of Downloads. Then take
`SessionCreate` out of `~/Library/LaunchAgents/actions.runner.*.plist` and start it again: with it the runner gets a
session of its own, where the certificate cannot be used (`errSecInternalComponent`). `svc.sh install` writes it back.
The screen has to stay unlocked until the release is done, as a locked one hides the notary profile. It needs `brew install cmake python`, [rustup](https://rustup.rs), and in this
checkout `RUSTUP_TOOLCHAIN="$(./scripts/rust.sh)" rustup target add aarch64-apple-darwin x86_64-apple-darwin`.
**Once the repository is public**, set Settings › Actions › General › *Require approval for all
external contributors*: a runner on your own Mac must never run a stranger's pull request. Ours uses it for
tags and rehearsals, but a pull request can bring a workflow of its own that asks for the Mac, and then only that approval
is in its way. So the runner is off between releases. On, before a rehearsal or `ship`:

```sh
cd ~/actions-runner && ./svc.sh start && ./svc.sh status
```

Off, when the draft is there. The second line keeps it off at the next login too:

```sh
cd ~/actions-runner && ./svc.sh stop
launchctl disable gui/$(id -u)/actions.runner.OWNER-murdock.NAME   # NAME is the runner's own, as `./svc.sh status` says it
```

Every action in the workflows is named by its full commit, with its version behind it. To take a newer one, look up the
commit its version tag is on. The draft job takes the files that `release/files.py` names and stops at any other.

`scripts/release.sh check` reads what is set there with `gh` and says what is missing and where it
goes. The workflow's first job looks again before anything is built, so a forgotten secret costs a
minute and not an hour.

Then **rehearse it**: `gh workflow run release.yml --repo OWNER/murdock --ref main`. It runs while the repository is
private too. Every job runs as it will
for a tag, with the real certificate and keys, and ends in a draft called `rehearsal` that is for
nobody; each one replaces the last. `ship` wants one that went through since the last change to the
workflow or the release scripts, so the first real release is never the first try.

The languages are in the app. Should a list of more be put out one day, it is a release of this repository too, tagged `packs-1` and always a
prerelease (`packs.md`), and each release of the app sets `least` in `intel/listed.rs` to the newest one.

### 8. Murdock's framework packs

They are inside every build. Their signed catalog, which would bring a fix without a release, is not
online: `docs/code-intelligence.md`, "Before a release". It does not stop a release.

## Every release

`main` is where work lands; `release/<version>` is the one version being made ready; the tag
`v<version>` is what went out. The branch goes back into main when it is tagged, so nothing that was
released is ever missing from main.

Before it, run `scripts/exact-real.py`: it fetches the languages' own tools from where their makers keep them, which no
check does, and clicks in projects that are traps. A file that is gone has to be mended first.

1. **`scripts/release.sh cut`** makes `release/<version>` from main: the version in `Cargo.toml`, the
   lockfile and the phone app, the phone contract kept as this release's (`docs/contract.md`), and
   `release/notes/<version>.md` drafted from what landed since the last release. The version is the
   next minor unless you name one; the first is what `Cargo.toml` says. `--dry-run` only says.
2. **Edit the notes**: what a user notices, a bullet each. Commit. Fixes found meanwhile are commits on
   this branch too, and then `cut` again, which brings the rest up to date.
3. **`scripts/release.sh ship`** looks at everything (the settings, GitHub's secrets, the runner,
   `scripts/check.sh`) and says what would happen. With `--yes` it tags, pushes the branch and the
   tag, and takes the branch to main. Where main went on meanwhile that is a merge nobody has checked
   yet, so it prints the commands for it instead, and nothing more is cut or shipped until main has it.
   At most one release goes out a day: within 24 hours of the last published one `ship` refuses and says when the next may go. Only a fix made with `cut --from` does not wait.
4. **CI makes a draft release** with every file on it. Open the download on a Mac and a Linux machine
   that never had Murdock, then press **Publish**, with *Set as the latest release* ticked. From then on every installed copy is offered it.
5. **The site offers it** once its number is in `version` in `site/site.config.ts` and that is on main. Not before Publish:
   a draft's files answer nobody.

Each command run again carries on where it stopped. They work in any checkout, a worktree too.

### Third-party notices

`scripts/release.sh build` puts `THIRD-PARTY-NOTICES.txt` in the archive (`Contents/Resources` on a Mac):
the text of every licence a release carries. **About › Licences** opens it and `murdock version --licences`
prints it. `scripts/licences.py` makes it from `Cargo.lock`, the language packs (a `LICENSE` in the folder of each, in `packs`, `packs/ours` or `packs/inside`) and its own
list of the icons, so there is no file to keep by hand.

`scripts/check.sh` runs it as a check. It fails on a crate or phone package under a licence not in `ALLOWED`, on a
crate with a copyleft text inside whatever it says of itself, and on a picture, font or query nobody named.
Where a licence asks for more than its text, the owner's answer goes in `ASKED`; `ship` waits for every one.

The phone app's npm packages are checked, and no notices are made for it yet: its build does not exist, and the
licences of the iOS code it links come from that build.

### When something is wrong

| What | Do |
|---|---|
| CI failed for a missing setting | mend it, then rerun the failed jobs: the draft is made again |
| CI failed, or the draft is bad, and the code must change | nobody has it yet, so the version can be used again: delete the draft, `git push --delete origin v0.2.0`, commit on `release/0.2.0`, `cut`, `ship` |
| A **published** version is bad | stop it first: `gh release edit v0.1.0 --latest --repo OWNER/murdock-releases` makes the one before the latest again, and copies that have not looked yet are not offered the bad one. Then a higher one, at once: `scripts/release.sh cut --from v0.2.0` makes `release/0.2.1` from what is out, without what main has since. Commit the fix there (`git cherry-pick -x` when main has it already), then notes and `ship`, which takes it to main |
| CI waits at `macos` | the Mac is asleep or its runner is off ("7. CI" has the command); it goes on when the Mac is back |

Installed copies never go to a lower version, whatever the manifest says. A copy that a bad version
stops from starting puts the one before back by itself.

### By hand, without CI

```sh
scripts/release.sh build            # on the Mac, and on Linux
# put both machines' target/release-out/<version>/ in one directory, then on either:
MURDOCK_SIGN_KEY_FILE=~/murdock-keys/murdock.key scripts/release.sh manifest
```

Upload everything in the directory to where `files_url` points, **the manifest last**.

### The first one, on the Mac

Nothing macOS does could be run where this was written, so the first time, in this order:

1. `scripts/release.sh build --unsigned`: needs no account. Open the `.dmg` and look at the window in
   light and dark mode; drag the app out, start it, open a file with colours.
2. `scripts/release.sh build` with the certificate and the notary profile.
3. An update, before anyone else has a copy: install the signed 0.1.0 in Applications, `cut --from v0.1.0`
   for 0.1.1 and publish it the same way. The app should offer it. Take it
   once with the button and once with `murdock update` in a terminal: macOS may ask to let the
   terminal change apps (Privacy & Security › App Management).

### The phone app

Not built yet. It takes the same version from the same `cut`, and joins the same tag as one more job
on the Mac:

1. App Store Connect: an app with the bundle id in `apps/mobile/app.json`, and the API key of step 3
   with the **App Manager** role.
2. The job, after `ready`: `npm ci` and `npx expo prebuild --platform ios` in `apps/mobile`, then
   `xcodebuild archive` and `xcodebuild -exportArchive` with `method: app-store-connect`,
   `destination: upload` and automatic signing by that key. The build number is the minute, as the
   desktop's is (`scripts/release-macos.sh`): Apple wants one that grows for each upload of a version.
3. It reaches **TestFlight** by itself once Apple has looked at it, testers of your own team first. Its
   "What to test" is written there; the desktop's notes are about the desktop.
4. The store is a later step by hand from a TestFlight build. The phone then runs behind or ahead of the
   computer by days, which the kept contract is for (`docs/contract.md`).

**Before it ships it needs a notices file of its own**, for its npm packages and the iOS code it links, and a place in the
app that shows it ("Third-party notices").

It must not hold the desktop back: the `draft` job does not wait for it.

## What an installed copy does

- It looks 15 seconds after its list has shown, then every four hours, and from **Check for Updates…**
  in the app menu, **Settings › Updates** or `murdock update`.
- A later version is fetched beside the installed one, into `.murdock-update/`, checked, and its
  program run once (`version --check`). Until all of that is right nothing is offered.
- Then a restart button shows in the bottom left corner, over History and Settings, its card saying what is new in every version
  between the installed one and that. Pressing it, quitting, or the next start puts the new version
  in. The two copies trade places in one step of the filesystem, so there is no moment without an
  app; a disk that cannot do that is told to install by hand.
- The first start after that offers **What's new** in a toast, which is **Settings › Updates**: every
  copy carries the notes of its own version and of those before.
- The version before stays beside it. A new one that twice ends before its list has shown (or before
  30 seconds) is taken out by the third start, the person is told, and it is not offered again by
  itself. Starts with no display do not count. `murdock update --back` does the same by hand.
- It never goes to a lower version by itself.
- With **Update automatically** off (`[ui] auto_update = false`) it only says that there is one.
- It is off in a build from a checkout, in a worktree's instance, in a copy a package manager
  installed, and on macOS until the app is out of the disk image and in Applications.

The laws are `crates/core/tests/oracle_update_install.rs`. `scripts/release-rehearse.sh [--window]`
goes through a whole release and update on Linux with a key made for the occasion: an altered
manifest, a cut download, the real one, a version that does not start, going back.

## Where updates come from

| The build | Takes updates from | Seen as |
|---|---|---|
| a released copy | releases, always | the version, its notes, a restart |
| the main checkout's build | that checkout's `origin/main`, pulled and built there (`just update`) | the commits, then a restart |
| a worktree's build | nowhere | no button |

`[ui] updates = "releases"`, or the switch in **Settings › Updates**, stops the checkout's button and
its look at `origin`. It changes nothing in a released copy and nothing about `just update`.

### From the checkout to a released copy

Settings, tokens, stacks and reviews are in `~/.config/murdock`, the system's secret store and each
repository's `.git`, not in the app, and both kinds of build use the same ones. So there is nothing to
move. On each machine, once a release is out:

1. Quit Murdock.
2. **Linux:** unpack the archive and run its `install.sh`. The `murdock` command and the launcher's entry
   become the released copy's, and `just run` in the checkout leaves them so.
   **macOS:** delete `~/Applications/Murdock.app`, which was built from the checkout, and drag the new
   one to Applications. Then `ln -sfn /Applications/Murdock.app/Contents/MacOS/Murdock ~/.local/bin/murdock`
   for the command. macOS asks once to let it read the tokens, since another signature kept them
   (["The keychain"](#the-keychain)).
   Do not run `just update` there again: it builds that bundle anew.
3. Open it: **Settings › Updates** has **Check now** and **Update automatically**.
4. The agents' skills stay links into the checkout, so keep it, or copy `skills/` over them.

A checkout that is ahead of the release may have written a setting the release does not know; it is
left alone and works again after the next one.

### Switching off the checkout way

When no machine runs a checkout build any more:

1. Set `updates = "releases"` for a while first, to see that nothing is missed.
2. Delete `crates/desktop/src/update.rs`, what calls it in `app/update.rs` (`source`, `behind`, `built`,
   `newer`), the checkout switch in `settings/updates.rs`, `released::from_checkout` and
   `[ui] updates`. `Off::Dev` then says only that a build from a checkout does not update itself.
3. Keep `scripts/update.sh` for whoever works on Murdock, or delete it with its recipe and this section.

One address serves one track of versions. A second track (a nightly, say) would be builds given
another `manifest_url`; nothing else knows about tracks.

## What an installed copy trusts

- The manifest is read only if its exact bytes are signed by the key compiled into the copy
  (`core/update/manifest.rs`, law `oracle_update_manifest`).
- An archive is opened only if it has the size and sha256 the manifest gives it.
- On macOS the new app must be signed as this bundle id by this Apple team, and run on this macOS.
- An archive with a link in it, or a path that leaves its folder, is refused.
- Both addresses must be `https`; `http://127.0.0.1` is allowed, for a rehearsal.

## The macOS signature

The app runs with the hardened runtime and two entitlements (`release/Murdock.entitlements`). Language
packs are WebAssembly that wasmtime turns into machine code at run time. `allow-jit` covers memory
mapped with `MAP_JIT`, which wasmtime does not use, so `allow-unsigned-executable-memory` is there
too: with the first alone, the first file with colours would end the app. The script runs the signed
copy's `version --check`, which compiles a pack, before it sends anything to Apple.

`scripts/release.sh build --unsigned` goes through everything but Apple, signed ad hoc.

## The keychain

Every token is in **one** keychain item: service `murdock`, account `tokens`, a map from what each
token signs in to (`connection/NAME`, `connection/NAME/tracker`, `remote/ID`) to the token
(`core/secrets.rs`). macOS asks for the login password once for each item a program with a new
signature reads, so there is one question, never one per connection. Each process reads the item
once and keeps it. The first read takes a lock beside `secrets.stamp`, so the app, `serve` and a
command started together ask once between them. A save takes the same lock, reads the item again,
writes it back whole and writes a new stamp (the time to the nanosecond and the process), which
tells the other processes to read it again. A refused read is remembered for a minute, or until
the stamp moves, a token is saved or `murdock refresh` runs. The app, `serve` and the command are
one program: on macOS the command is a link to the app's own copy (`scripts/bundle.sh`, `link_cli`
in `scripts/instance.sh`), so they are one signature too. On macOS an error from the Keychain is
said where a token is read and never puts the tokens in `secrets.toml`; only
`MURDOCK_SECRETS=file` does that. Linux's Secret Service holds the same one item, and a Linux
machine with none uses the file. A token written in `config.toml` or `remotes.json` is not read.

What a Mac should show:

| When | Asked |
|---|---|
| A released copy's first start, or the first after a checkout build kept the tokens | once: macOS asks for the login password to let Murdock use the item `murdock`. Type it and press **Always Allow** |
| An update of a released copy | never: every release is signed as `com.getmurdock.desktop` by the same team, and `release-macos.sh` refuses one that is not |
| `just run` and `just update`, with an Apple Development or Developer ID certificate in the keychain | once, then never: `sign_bundle` in `scripts/instance.sh` signs each build with it |
| `just run` and `just update` with no certificate | once after each build: an ad hoc signature is known by the build's hash |
| After **Allow** rather than **Always Allow** | once more at the next start |
| After **Deny** | again a minute later. Meanwhile every connection reads as signed out and Settings says why; a token saved in **Settings › Connections**, `murdock refresh` or a restart asks at once |
| The first `sign_bundle` with a certificate | once more, from `codesign` rather than Murdock: let it use the certificate's key, **Always Allow** |
| `cargo run -p murdock`, and a worktree's build (`just run` there) | once after each build: they run their own binary in `target/`, signed ad hoc |

To check it:

1. `security find-generic-password -s murdock -a tokens` finds the item, and
   `security dump-keychain | grep -c '"svce"<blob>="murdock"'` says `1`.
2. `codesign -d -r- /Applications/Murdock.app` prints `identifier "com.getmurdock.desktop" and anchor
   apple generic …` ending in `certificate leaf[subject.OU] = TEAM_ID`. Two releases print the same.
3. Update, open the app and run `murdock secrets`: nothing asks.

`crates/desktop/tests/keychain_once.rs` holds the rest on any machine: it runs the command and
`serve` against a made-up keychain (`MURDOCK_SECRETS=fake`, honoured in a home made for the run)
that writes down every question, and finds one item, one read per process, and one question for a
Deny. The laws of reading and saving are the tests in `core/secrets.rs`.

## The disk image

What a person downloads on macOS is `Murdock-<version>.dmg`. Murdock is the dog on the icon, so in
its window the icon is on a red leash, and the leash's handle lies around Applications.

![The window](../release/dmg/preview.png)

`release/dmg/art.py` draws it: the picture behind the icons at 1x and 2x, the mounted disk's own
icon, and the preview above, which is drawn on any machine and is not a photograph of Finder. Where
the icons stand is written there once and `release/dmg/settings.py` reads it. `dmgbuild`, pinned by
hash, writes the window's settings into the image, so nothing drives Finder and a runner with no
screen can build it; it needs macOS 14 and Python 3.11. Over a picture Finder always writes names in black, dark mode or not, which is
why the picture is light. It goes on past the window's edges, since the height of a title bar
differs between versions of macOS.

## Linux

A binary needs the glibc it was built with or a later one, so CI builds on Ubuntu 22.04 (2.35). The
script prints what a build needs. The archive is one folder: `install.sh` puts it in
`~/.local/opt/murdock` and links `~/.local/bin/murdock`.

`bin/murdock-page-inline` beside the program draws an HTML artifact's page for the panel, and
`bin/murdock-page` runs it in a window of its own where the first cannot (`docs/artifacts.md`). Both need
bubblewrap. The first looks for WPE WebKit 2.54 when it starts and links nothing of it, so it is built
without it; the second needs webkit2gtk-4.1. With neither, pages show as text, and Settings
says so. The build and `scripts/release-smoke.sh` check that both start. A Mac has
no such program: there a page runs inside the app, in the system's WKWebView.

A package (AUR, Homebrew) adds `"packaged_by": "pacman"` to `release.json` beside the program, which
leaves updating to it.
