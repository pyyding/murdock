#!/bin/sh
set -e
# MURDOCK_SANDBOX, for a home not made yet: `no-repository` has none, `no-prs` has one with no pull request.
DIR="${1:?usage: [MURDOCK_SANDBOX=no-repository|no-prs] scripts/sandbox.sh DIR [COMMAND…]}"; shift
REPO="$(cd "$(dirname "$0")/.." && pwd)"
. "$REPO/scripts/own-display.sh"
. "$REPO/scripts/own-session.sh"
keep_off_their_screen
MARK=".made-by-sandbox"
mkdir -p "$DIR"
# Without symlinks: git names a repository by its real path, and the config must name the same one.
DIR="$(cd -P "$DIR" && pwd)"
case "${MURDOCK_SANDBOX:=}" in "" | no-repository | no-prs) ;; *) echo "MURDOCK_SANDBOX is no-repository or no-prs, not $MURDOCK_SANDBOX" >&2; exit 1 ;; esac
mine() { [ -f "$DIR/$MARK" ]; }
if ! mine; then
  if [ -n "$(ls -A "$DIR")" ]; then
    echo "$DIR is not empty and was not made by this script; name a new folder" >&2
    exit 1
  fi
  BIN="${MURDOCK_BIN:-${CARGO_TARGET_DIR:-$REPO/target}/debug/murdock}"
  [ -x "$BIN" ] || (cd "$REPO" && . ./scripts/instance.sh && seed_target && cargo build -q -p murdock) >&2
  (keep_off_their_session "$DIR/.runtime" && MURDOCK_BIN="$BIN" "$REPO/evals/design/sandbox.sh" "$DIR" >/dev/null)
  case "$MURDOCK_SANDBOX" in
    no-repository) rm -rf "$DIR/code" "$DIR/origin.git"; : >"$DIR/.config/murdock/config.toml" ;;
    no-prs)
      git -C "$DIR/origin.git" for-each-ref --format='delete %(refname)' | grep -v ' refs/heads/main$' |
        git -C "$DIR/origin.git" update-ref --stdin
      rm -rf "$DIR/code/billing-api"
      git clone -q "$DIR/origin.git" "$DIR/code/billing-api"
      git -C "$DIR/code/billing-api" config user.email astrid@example.invalid
      git -C "$DIR/code/billing-api" config user.name Astrid
      echo '{"alone": true}' >"$DIR/no-prs.json" ;;
  esac
  echo "$MURDOCK_SANDBOX" >"$DIR/$MARK"
fi
KIND="$(cat "$DIR/$MARK")"
[ -z "$MURDOCK_SANDBOX" ] || [ "$MURDOCK_SANDBOX" = "$KIND" ] ||
  { echo "$DIR was made ${KIND:-with pull requests}; name a new folder" >&2; exit 1; }
SEED=showcase START="$DIR/code/billing-api"
[ "$KIND" != no-prs ] || SEED="$DIR/no-prs.json"
[ "$KIND" != no-repository ] || START="$DIR"
# Several homes of one caller share the folder it made for them (the verify-murdock tool's worlds).
case "${XDG_RUNTIME_DIR:-}" in /tmp/murdock-run.*) RUNTIME="$XDG_RUNTIME_DIR" ;; *) RUNTIME="$(own_runtime "$DIR/.runtime")" ;; esac
keep_off_their_session "$RUNTIME"
# The toolchain is found through HOME unless it is named: name it before HOME moves.
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$DIR" XDG_CONFIG_HOME="$DIR/.config" XDG_DATA_HOME="$DIR/.local/share" \
  XDG_CACHE_HOME="$DIR/.cache" XDG_STATE_HOME="$DIR/.local/state" GIT_CONFIG_GLOBAL="$DIR/.gitconfig" \
  GIT_ALLOW_PROTOCOL=file MURDOCK_FORGE=fake MURDOCK_FAKE_SEED="${MURDOCK_FAKE_SEED:-$SEED}" \
  MURDOCK_SECRETS=file MURDOCK_FAKE_ORIGIN="$DIR/origin.git" \
  MURDOCK_FAKE_KEEP="${MURDOCK_FAKE_KEEP:-$DIR/fake-host.json}" MURDOCK_HEADLESS_CWD="$START"
if [ $# -eq 0 ]; then
  for v in RUSTUP_HOME CARGO_HOME HOME XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME XDG_STATE_HOME \
    GIT_CONFIG_GLOBAL GIT_ALLOW_PROTOCOL MURDOCK_FORGE MURDOCK_FAKE_SEED MURDOCK_SECRETS \
    MURDOCK_FAKE_ORIGIN MURDOCK_FAKE_KEEP MURDOCK_HEADLESS_CWD XDG_RUNTIME_DIR \
    DBUS_SESSION_BUS_ADDRESS ATSPI_DBUS_IMPLEMENTATION; do
    eval "printf 'export %s=%s\n' $v \"\$$v\""
  done
  exit 0
fi
cmd="$1"; shift
case "$cmd" in
  just) set -- just --justfile "$REPO/justfile" --working-directory "$REPO" "$@" ;;
  cargo) sub="$1"; shift; set -- cargo "$sub" --manifest-path "$REPO/Cargo.toml" "$@" ;;
  scripts/* | evals/*) set -- "$REPO/$cmd" "$@" ;;
  *) set -- "$cmd" "$@" ;;
esac
cd "$MURDOCK_HEADLESS_CWD"
exec "$@"
