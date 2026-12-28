#!/bin/sh
set -eu
REPO="$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"
# Short: a socket's whole path has 107 bytes, and TMPDIR alone can be longer.
TMP="$(mktemp -d /tmp/murdock-smoke.XXXXXX)"
# Keep the real toolchain: rustup and cargo find theirs through HOME, which is replaced below.
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$TMP/home"
export XDG_CONFIG_HOME="$HOME/.config" GIT_CONFIG_GLOBAL="$HOME/.gitconfig"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_RUNTIME_DIR="$TMP/runtime"
export MURDOCK_INSTANCE="ui-smoke"
export MURDOCK_FORGE=fake
export MURDOCK_HEADLESS_CWD="$TMP"
mkdir -p "$HOME" "$XDG_RUNTIME_DIR"
cleanup() {
  "$REPO/scripts/headless.sh" down || true
  rm -rf "$TMP"
}
trap cleanup EXIT INT TERM

# A long file with changes all the way down, for the drag below.
CODE="$TMP/code"
BIN="${MURDOCK_HEADLESS_BIN:-${CARGO_TARGET_DIR:-$REPO/target}/debug/murdock}"
lines() { seq 900 | sed "$1"; }
git init -q -b main "$CODE"
g() { git -C "$CODE" -c user.name=smoke -c user.email=smoke@example.invalid "$@"; }
lines "" > "$CODE/long.txt"
g add . && g commit -qm "Start"
g checkout -qb edit
lines "s/[05]$/& changed/" > "$CODE/long.txt"
g commit -qam "Change every fifth line"

"$REPO/scripts/headless.sh" up
STATE="$XDG_RUNTIME_DIR/murdock-ui-smoke-headless.env"
[ -r "$STATE" ] || { echo "headless state was not created" >&2; exit 1; }
. "$STATE"
"$REPO/scripts/headless.sh" x key Escape
sleep 0.5

# The scroll thumb over the marks of changes is held and dragged off the bar to the last line.
x() { "$REPO/scripts/headless.sh" x "$@"; }
"$BIN" repos add "$CODE" >/dev/null
LOG="$XDG_DATA_HOME/murdock/murdock-ui-smoke-headless.log"
drag() {
  x key Escape
  "$REPO/scripts/headless.sh" open "$CODE/long.txt:1" >/dev/null
  sleep 1
  x mousemove 2847 150 mousedown 1
  for to in "2847 500" "2847 1100" "2300 1795"; do x mousemove $to; done
  x mouseup 1
  sleep 0.5
  grep 'scroll bar let go' "$LOG" | tail -1 | grep -Eq 'at=([1-9][0-9.]*) max=\1$'
}
# The window may still be reading the repository it was just given.
for try in 1 2 3 4 5; do
  drag && break
  [ "$try" -lt 5 ] || { echo "the editor's scroll thumb was not dragged to the end:" >&2; grep 'scroll bar' "$LOG" >&2; exit 1; }
done
"$REPO/scripts/headless.sh" check-panics
"$REPO/scripts/headless.sh" down
