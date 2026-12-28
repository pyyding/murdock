#!/bin/sh
# A recursive function or type that does not say what bounds it fails the check (crates/ratchet).
# A stack overflow cannot be caught: it takes the whole app down, as Reach's mount walk did on a
# Mac's 512 KiB background thread (2026-12-16). Threads nobody sized are clippy's to refuse
# (clippy.toml). `--list` prints every recursion and its bound.
set -e
cd "$(git -C "$(dirname "$0")/.." rev-parse --show-toplevel)"
exec cargo run -q -p murdock-ratchet -- "$@"
