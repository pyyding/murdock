# Several machines

The rule for `crates/core/src/remote/` and the commands `serve`, `machines`, `remote` and `bring`. What the phone adds is in
`mobile.md`.

Every machine stays the source of truth for its checkouts, its stack data and its credentials. A daemon (`murdock serve`)
answers machines that have **paired** with it, read live through the functions the app uses. **A write happens on the machine
that owns the checkout**, with its credentials. A machine that does not answer is unavailable: nothing of it is guessed.
There is no account, relay or hosted service.

- The machine's id never changes and everything keys on it. Its name is only for people. Pairing the same id again replaces
  its entry.
- A request names a repository by id and a branch, **never a path**. The owner resolves it against its own list, refuses what
  it does not own, and refuses a name that could be two.
- A push takes the same lease as every other, and never carries the yes to rewrite trunk or a base.

## Reachability, pairing, revocation, scoped auth

- **Bind.** Loopback by default, or the tailnet with `--tailscale`. Any other address is refused, `0.0.0.0` too: the daemon is
  never on a LAN or the internet by accident.
- **Pairing.** `machines pair` prints a code that works once and for ten minutes. It is exchanged for a token. Only their
  SHA-256 is kept on the owner, in files of mode 0600. The client keeps the token in the system's secret store.
- **Scopes** are chosen on the owner, and a client cannot ask for more: `read` (the default) and `act`
  (reads, and pushes, merges and answers reviews). They are checked for each route.
- **Revocation** is read on every request, so it needs no restart.
- **Transport.** Plain HTTP inside WireGuard, or on loopback.

| Answer | When |
|---|---|
| 400 | a malformed request |
| 401 | no token, an unknown one, or a code that is wrong, used or expired |
| 403 | a revoked token or the wrong scope |
| 404 | not owned here, no such branch, no such route |
| 409 | refused, with git's words, or what was read has moved |
| 413 | too large |
| 426 | one side is too old (`contract.md`) |

## No credential in an answer

The types that leave the daemon are their own (`remote::api`) and never wrap `Config` or `Connection`, so a new field cannot
carry a credential along. A test searches every answer for one. Bringing a setup over is the one exception.

## Bringing a setup over

A new computer takes accounts with their tokens, repositories and settings from the one in use, over Tailscale
(`remote/bring`, decided 2026-12-29). It is no pairing: neither can read the other afterwards.

**Who can get a token:** a computer signed in to Tailscale as the same person, which asked, after that person pressed
**Send** on the old one. Once, within five minutes, at the address it asked from, with a key only it holds.

- **Its own listener**, port 7458 on the tailnet address, with four routes and none of the daemon's. It opens where an
  account is set up, `sends_setup` is not off and Tailscale answers, and closes with the window.
- **The caller is checked before one byte is read**, on each connection, by `tailscale whois`. Another user, a node shared in
  from another network, a tagged machine, this computer itself or no answer: closed, with nothing said.
- **No web page asks.** A request that a browser marks as a page's is refused.
- **The number** comes from the new computer's random source and is on both screens. It tells which ask this is; who asks is told by
  Tailscale, whose name for the computer is on the card, never what the caller says of itself.
- **One ask at a time.** After three in a row without a yes, none is shown for ten minutes. Enter and Escape do not send.
- **The setup is read after the yes**, given in that answer alone and kept nowhere. Nothing of an ask goes into the log.
- **All of it or nothing** is saved: the tokens in one write of the store, then the file in one. An account and a token that are
  here stay as they are. Without a system store it asks before it keeps them in a file.
- **A command is shown and waits for a yes**, also where nothing is set up: an editor's, a check's, or what pictures go up with,
  each as it is written. Any program on the old computer can answer while the app is closed there. A new setting that runs
  something goes under `runs` in `remote/bring/setup.rs`.
- **What does not go:** folders, code, permissions given to one computer's programs, window sizes, paired phones, and git's own
  sign-in. To push and clone, the new computer needs its own SSH key or credentials.

The program on any of the person's own computers can ask, so the card is what stands between it and the tokens.

## The HTTP reader

Head and body fit in 64 KiB, or 15 MiB for an authorised picture. Only one `Content-Length` frames the body. A worker has ten
seconds for the head, then ten more for the body and one for each 100 kB. A stalled write ends after ten seconds. A file answers
one inclusive byte range, clipped to its last byte, or 416 where the start is past it.

**Dependencies:** none for this. The server is `std::net` and a small reader. An async runtime for it was considered and refused.
