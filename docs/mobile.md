# The phone app

React Native (Expo) with iOS's own controls, in `apps/mobile/`. This page is what it is for and the rules its side of
the daemon keeps. How its screens look is open.

## What it is for

The minutes away from the computer: somebody waits for a review, a stack can be merged, a build went red. **Approving
and merging come first.** Other things are kept basic. Setting up stack merges, resolving conflicts and host credentials
stay on the computer, and a branch that needs one of those says so.

## The computer does the work

The phone talks to one daemon (`serve`, `multi-machine.md`), which reads the host with its own token, runs git in its own
checkouts and colours the code. **No host credential reaches the phone, and no rule about a branch is written twice:** the
states, menus and plans come from the functions the window calls.

- A host or computer that does not answer empties no list. What was last read stays, with its age and what went wrong,
  also when the daemon starts anew. Nothing says that all is answered before all was read.
- What a change's page puts first is what the window does: `offers::first` decides it for both.
- What was just answered or merged is not offered again.
- The token is in the Keychain. Anything that moves a branch shows its plan and asks for Face ID, and so
  does switching that question off. Without `--act` the phone only reads.
- Plain HTTP goes only to a tailnet, private or local address. Anything else must be HTTPS, after a redirect too
  (`mayAsk` in `src/api/wire.ts`). It guards against a planted pairing link and proves nobody's identity.
- A picture keeps no place where it was taken: it is written anew before it leaves the phone.

## The routes

`crates/core/src/remote/phone/`: `routes.rs` says what each carries and `wire.rs` is every type. `GET` needs `Read` and
every `POST` needs `Act`. `just mobile-types` writes the app's copy. Older and newer versions keep working together:
`contract.md`.

### Asking

A query is percent-encoded as `encodeURIComponent` writes it. An error is `{"error": "a sentence to show"}`. **409** means
that what was read has moved, and the phone reads again.

### The diff

Text crosses in coloured pieces that joined are the line, **never as offsets**: Rust counts bytes and JavaScript UTF-16
units. A file that is cut says so, and so does a line: of one longer than the window shows, its start crosses and
`cut` has the window's words for it. The same goes for a log, a looked-up piece of code and an attached file.

### Pictures

The change lists what can be asked for, each with a key, and only those are sent. A description is written by other people,
so a `file://` in one is followed only to the attachments store, by its stored name.
A diagram is a picture too, drawn by the computer for a phone's width, for a light and a dark screen
(`docs/diagrams.md`). Where there is none, its text is shown.

### What was read is what is written on

Agents commit while a phone is in a pocket. So each write names what it was decided on, and the daemon checks that against
now before anything leaves.

- **A comment** names the `rev` of its lines and the host's head. It lands on that line or is refused.
- **A held review** follows its lines to the newest head. Where a line changed, nothing is sent until its
  comment is moved to another line, which is one write, or discarded.
- **A verdict** names the head that was read. Bitbucket takes no commit with it, so the last check is just before sending.
- **Words** are written only over what was read. What somebody changed meanwhile is shown beside mine, and I choose.
  Reviewers are added and removed one by one, so nobody asked meanwhile is dropped.
- **A merge** is planned on the head that was read and shows the message it will write. Somebody else's is merged by its
  number and moves no branch of mine but trunk. A change never opened on this phone has no Merge in a list, and an approval from a
  list says that it was not read. A fork's branch, a base, and one that another pull request goes into are
  kept.
- **A plan** has a `fingerprint` of its words and of every branch here and on origin, and runs only while it is that one.
  A newer plan is offered, never swapped in under a finger. A refresh never moves which commits an answer counts for.
- Only what the branch offers can be planned. A push that would rewrite trunk or a base is refused.
- **A branch** the phone names is never read as a git option. A repository's two names share one turn to write, and a
  write through either makes the same readings stale.

### A write happens once

Every write carries a key the phone made up. Sent again with the same key, it hears the first answer and nothing runs
twice. A new press is a new key. An unanswered press is kept, so saying the same within half an hour is the same press.
Writes to one repository take turns.

## Working on the app

`apps/mobile/AGENTS.md` has the loop. `just phone` runs a simulator and a sandbox computer on the fake host, on Linux too.
On a Mac use `just mobile-demo` and `npx expo start --ios`. It runs in Expo Go, so the camera, gestures and other native
modules cannot be tried there.

- Each checkout has a simulator of its own, on ports of its own. A worktree's is deleted by its `down`, or by the next `up` once the worktree is gone.
- `just phone share` serves the app to a real iPhone over Tailscale. **Real repositories** there can only be read.
- Try the largest text size, dark, and sideways. A control VoiceOver cannot press fails here first.
- `MURDOCK_FAKE_THEIRS="Jonas Berg@branch=Title;…"` adds pull requests that wait for me, and
  `MURDOCK_FAKE_HOST=gitlab MURDOCK_FAKE_RULES=builds just phone reset` shows what one host alone offers.
