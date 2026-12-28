REPO="$(git -C "$(dirname "$0")/.." rev-parse --show-toplevel 2>/dev/null || git rev-parse --show-toplevel)"
cd "$REPO"
# The main checkout is the one that owns the common .git directory.
MAIN_REPO="$(cd "$(git rev-parse --git-common-dir)/.." && pwd)"
if [ -z "${MURDOCK_INSTANCE+x}" ]; then
  if [ "$REPO" = "$MAIN_REPO" ]; then MURDOCK_INSTANCE=""; else MURDOCK_INSTANCE="$(basename "$REPO")"; fi
fi
as_the_app_names_it() { printf %s "$1" | tr -c 'A-Za-z0-9_-' '-' | sed 's/^-*//; s/-*$//'; }
MURDOCK_INSTANCE="$(as_the_app_names_it "$MURDOCK_INSTANCE")"
export MURDOCK_INSTANCE

home_is_not_the_users_own() { [ "$(cd -P "$HOME" && pwd)" != "$(eval "cd -P ~$(id -un)" && pwd)" ]; }
if home_is_not_the_users_own; then
  case "${XDG_DATA_HOME:-}" in "$HOME"/*) ;; *) unset XDG_DATA_HOME ;; esac
fi

BIN="$REPO/target/debug/murdock"
case "$(uname -s)" in
  Darwin) LOG_DIR="$HOME/Library/Logs/murdock" ;;
  *) LOG_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/murdock" ;;
esac
if [ -n "$MURDOCK_INSTANCE" ]; then SUFFIX="-$MURDOCK_INSTANCE"; else SUFFIX=""; fi
LOG_FILE="$LOG_DIR/murdock$SUFFIX.log"
STDERR_FILE="$LOG_DIR/stderr$SUFFIX.log"
mkdir -p "$LOG_DIR"
# What flow-bench.sh keeps of its last run, for flow-timeline.sh.
FLOW_LOG="$REPO/target/flowbench/murdock-${MURDOCK_INSTANCE:-main}-flowbench.log"

. "$REPO/scripts/own-display.sh"
. "$REPO/scripts/own-session.sh"
. "$REPO/scripts/own-process.sh"

# The keychain knows an ad hoc signature by its hash alone, so macOS asks again after every unsigned build.
sign_bundle() {
  id="${MURDOCK_SIGN_IDENTITY:-$(security find-identity -v -p codesigning 2>/dev/null |
    sed -nE 's/^ *[0-9]+\) ([0-9A-F]{40}) "(Apple Development|Developer ID Application): .*/\1/p' | head -1)}"
  if [ -z "$id" ]; then
    echo "no signing certificate: macOS asks once for the keychain after each build (docs/release.md)"
    return 0
  fi
  # The first time, macOS may ask to let codesign use the certificate's key: Always Allow.
  if ! said="$(codesign --force --sign "$id" "$1" 2>&1)"; then
    echo "signing $1 failed, so macOS asks once for the keychain after this build: $said"
  fi
}

link_cli() {
  link="$HOME/.local/bin/murdock"
  case "$(readlink "$link" 2>/dev/null)" in
    "$REPO"/target/*)
      ln -sfn "$1/Contents/MacOS/Murdock" "$link"
      echo "murdock on PATH -> $1/Contents/MacOS/Murdock"
      ;;
  esac
}

# cargo builds a workspace crate built in another directory again, so a clone of target/ saves only dependencies.
seed_target() {
  [ "$REPO" != "$MAIN_REPO" ] || return 0
  [ ! -e "$REPO/target" ] || return 0
  from="$MAIN_REPO/target/seed"
  [ -d "$from/debug" ] || from="$MAIN_REPO/target"
  [ -d "$from/debug" ] || return 0
  echo "seeding target/ from $from (copy-on-write)"
  mkdir -p "$REPO/target"
  case "$(uname -s)" in
    Darwin) cp -Rc "$from/debug" "$REPO/target/" 2>/dev/null ;;
    # A check that is changing the seed holds this lock (keep_for_worktrees in scripts/check.py).
    *) flock -s "$MAIN_REPO/target/seed.lock" cp -a --reflink=always "$from/debug" "$REPO/target/" 2>/dev/null ;;
  esac || { rm -rf "$REPO/target"; echo "no copy-on-write here; building from scratch"; return 0; }
  cp -a "$from/.rustc_info.json" "$REPO/target/" 2>/dev/null || true
}

packages() {
  app="$REPO/apps/mobile"
  stamp="$app/node_modules/.lock"
  cmp -s "$app/package-lock.json" "$stamp" && return 0
  theirs="$MAIN_REPO/apps/mobile/node_modules"
  if [ ! -e "$app/node_modules" ] && cmp -s "$app/package-lock.json" "$theirs/.lock" &&
    rm -rf "$app/node_modules.new" && cp -a --reflink=always "$theirs" "$app/node_modules.new" 2>/dev/null; then
    mv "$app/node_modules.new" "$app/node_modules" && return 0
  fi
  rm -rf "$app/node_modules.new"
  (cd "$app" && npm ci --silent) && cp "$app/package-lock.json" "$stamp"
}

window_pids() {
  case "$(uname -s)" in
    Linux)
      for p in /proc/[0-9]*; do
        exe="$(readlink "$p/exe" 2>/dev/null)" || continue
        case "$exe" in "$BIN" | "$BIN (deleted)") ;; *) continue ;; esac
        arg1="$(tr '\0' '\n' < "$p/cmdline" 2>/dev/null | sed -n 2p)"
        case "$arg1" in ""|murdock://*) echo "${p#/proc/}" ;; esac
      done
      ;;
    *)
      pgrep -f "^$BIN( [a-z]*://.*)?\$" || true
      ;;
  esac
}

stop_window() {
  pids="$(window_pids)"
  [ -n "$pids" ] || return 0
  kill $pids 2>/dev/null || true
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    [ -n "$(window_pids)" ] || return 0
    sleep 0.2
  done
  kill -9 $(window_pids) 2>/dev/null || true
}
