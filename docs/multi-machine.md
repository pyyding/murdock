# Several machines

The rule for `crates/core/src/remote/` and the commands `serve`, `machines` and `remote`. What the phone adds is in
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
carry a credential along. A test searches every answer for one.

## The HTTP reader

Head and body fit in 64 KiB, or 15 MiB for an authorised picture. Only one `Content-Length` frames the body. A worker has ten
seconds for the head, then ten more for the body and one for each 100 kB. A stalled write ends after ten seconds. A file answers
one inclusive byte range, clipped to its last byte, or 416 where the start is past it.

**Dependencies:** none for this. The server is `std::net` and a small reader. An async runtime for it was considered and refused.
