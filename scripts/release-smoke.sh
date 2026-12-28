#!/usr/bin/env bash
# The release build, made the way a release is and used the way a person does: installed into an
# empty home, its commands run on a small repository, its window opened on an invisible display.
# `check.sh` tests the code; this tests what would be downloaded. Nothing of this machine's is
# read (config, tokens, repositories) and no host is reached (`MURDOCK_FORGE=fake`).
#
#   scripts/release-smoke.sh OUT_DIR [ARCHIVE]
#
# With no ARCHIVE it builds one first (`scripts/release.sh build`). OUT_DIR keeps what a reviewer
# looks at: `murdock/` (`Murdock.app` on macOS) the unpacked build, `cli/*.txt` what each command
# printed, `shots/*.png` the window, `app/` its logs, `summary.txt` a line per check. Exits 1 when
# any check failed.
# The window needs what `just up` needs; without it, or on macOS, those checks say `skipped`.
set -uo pipefail
REPO="$(git -C "$(dirname "$0")/.." rev-parse --show-toplevel)"
cd "$REPO" || exit 1
[ -n "${1:-}" ] || { sed -n '2,/^[^#]/s/^# \{0,1\}//p' "$0"; exit 2; }
mkdir -p "$1"
OUT="$(cd "$1" && pwd)"
ARCHIVE="${2:-}"
rm -rf "$OUT/murdock" "$OUT/Murdock.app" "$OUT/cli" "$OUT/shots" "$OUT/app" "$OUT/archive" "$OUT/phone" "$OUT/summary.txt"
mkdir -p "$OUT/cli" "$OUT/shots" "$OUT/app"

if [ -z "$ARCHIVE" ]; then
  UNSIGNED=""
  [ "$(uname -s)" != Darwin ] || UNSIGNED=--unsigned
  MURDOCK_OUT="$OUT/archive" ./scripts/release.sh build $UNSIGNED || { echo "the release build failed" >&2; exit 1; }
  ARCHIVE="$(ls "$OUT"/archive/murdock-*.tar.gz)"
fi

FAILED=0
passed() { echo "ok       $*" | tee -a "$OUT/summary.txt"; }
failed() { echo "FAILED   $*" | tee -a "$OUT/summary.txt"; FAILED=1; }
skipped() { echo "skipped  $*" | tee -a "$OUT/summary.txt"; }

if [ -f apps/mobile/package.json ]; then
  if ! command -v npm >/dev/null; then
    skipped "the phone app (needs npm)"
  elif (
    . ./scripts/instance.sh && packages && cd apps/mobile &&
      CI=1 EXPO_NO_TELEMETRY=1 npx expo export --platform ios --output-dir "$OUT/phone"
  ) > "$OUT/cli/phone.txt" 2>&1 && [ -n "$(find "$OUT/phone/_expo" -name '*.hbc' -size +500k)" ]; then
    passed "the phone app bundles"
  else
    failed "the phone app does not bundle (cli/phone.txt)"
  fi
fi

SANDBOX="$(mktemp -d)"
. ./scripts/own-session.sh
keep_off_their_session "$(own_runtime "$SANDBOX/runtime")"
for name in $(env | sed -n 's/^\(MURDOCK_[A-Z_]*\)=.*/\1/p'); do unset "$name"; done
export HOME="$SANDBOX/home" XDG_CONFIG_HOME="$SANDBOX/home/.config" XDG_DATA_HOME="$SANDBOX/home/.local/share"
export XDG_CACHE_HOME="$SANDBOX/home/.cache"
export MURDOCK_FORGE=fake MURDOCK_SECRETS=file MURDOCK_INSTANCE="smoke-$$"
export GIT_CONFIG_GLOBAL="$SANDBOX/gitconfig" GIT_CONFIG_SYSTEM=/dev/null
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
finish() {
  MURDOCK_HEADLESS_BIN="${APP:-}" "$REPO/scripts/headless.sh" down >/dev/null 2>&1
  cp "$XDG_DATA_HOME"/murdock/*.log "$HOME"/Library/Logs/murdock/*.log "$OUT/app/" 2>/dev/null
  rm -rf "$XDG_RUNTIME_DIR" "$SANDBOX"
}
trap finish EXIT
trap 'exit 1' INT TERM

mkdir -p "$SANDBOX/unpacked"
tar -C "$SANDBOX/unpacked" -xzf "$ARCHIVE" || { failed "the archive does not unpack"; exit 1; }
if [ "$(uname -s)" = Darwin ]; then
  cp -R "$SANDBOX/unpacked/"* "$OUT/"
  APP="$(find "$OUT" -path '*/Contents/MacOS/Murdock' | head -1)"
else
  cp -R "$SANDBOX/unpacked/murdock" "$OUT/murdock"
  if "$SANDBOX/unpacked/murdock/install.sh" > "$OUT/cli/install.txt" 2>&1; then passed "installs"; else failed "install.sh"; fi
  APP="$HOME/.local/bin/murdock"
fi
[ -x "$APP" ] || { failed "there is no program to run"; exit 1; }
# On Linux the programs an HTML artifact runs in sit beside the app, which looks for them there. On
# macOS the page runs inside the app.
if [ "$(uname -s)" != Darwin ]; then
  PAGE="$(dirname "$(readlink -f "$APP")")/murdock-page"
  if [ -x "$PAGE" ] && "$PAGE" --check > "$OUT/cli/page.txt" 2>&1; then
    passed "the page program is beside the app and loads"
  else
    failed "the page program is missing or does not load (cli/page.txt)"
  fi
  if "$PAGE-inline" --check > "$OUT/cli/page-inline.txt" 2>&1; then
    passed "the program that draws a page is beside the app: $(cat "$OUT/cli/page-inline.txt")"
  else
    failed "the program that draws a page is missing or does not start (cli/page-inline.txt)"
  fi
fi

SAMPLE="$SANDBOX/sample"
git config --global user.name smoke
git config --global user.email smoke@localhost
git init -q -b main "$SAMPLE"
cd "$SAMPLE" || exit 1
mkdir -p src web
printf 'pub fn greet(name: &str) -> String {\n    format!("hello {name}")\n}\n' > src/lib.rs
printf 'export function total(rows: number[]): number {\n  return rows.length;\n}\n' > web/total.ts
printf '# Sample\n' > README.md
git add -A && git commit -q -m "Start"
git checkout -q -b feature
printf '/// Greets by name.\npub fn greet(name: &str) -> String {\n    format!("good day {name}")\n}\n\npub fn part() -> u32 {\n    7\n}\n' > src/lib.rs
printf 'export function total(rows: number[]): number {\n  return rows.reduce((a, b) => a + b, 0);\n}\n' > web/total.ts
git commit -q -am "Greet properly and add up"

# macOS has no `timeout`.
at_most() { if command -v timeout >/dev/null; then timeout "$@"; else perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; fi; }
probe() {
  local name="$1" want="$2" file="$OUT/cli/$1.txt"
  shift 2
  at_most 120 "$APP" "$@" > "$file" 2>&1
  local code=$?
  if [ "$code" -ne 0 ]; then failed "murdock $* exited $code"
  elif ! grep -qE -- "$want" "$file"; then failed "murdock $* did not print $want"
  elif grep -qE "panicked at" "$file"; then failed "murdock $* panicked"
  else passed "murdock $*"; fi
}
probe version "$(git -C "$REPO" rev-parse --short=7 HEAD)" --version
probe packs "." version --check
probe help '"commands"|"name"' help --json
probe diff "src/lib.rs:.*:h1" diff main...feature
probe patch "good day" diff main...feature --patch
probe highlight "rust" highlight main...feature
probe colours "keyword|function|string" highlight main...feature src/lib.rs
probe symbols "greet" intel symbols src/lib.rs
probe impact "greet|part" intel impact main...feature
probe track "feature" track main --title "Greet properly"
probe history "." history

if [ "$(uname -s)" = Darwin ] || ! command -v Xvfb >/dev/null || ! command -v xdotool >/dev/null || ! command -v ffmpeg >/dev/null; then
  skipped "the window (needs Linux with Xvfb, xdotool and ffmpeg)"
else
  cat > "$XDG_CONFIG_HOME/murdock-smoke.toml" <<EOF
[[repos]]
workspace = "$SAMPLE/.git"
repo = "sample"
provider = "local"
path = "$SAMPLE"
EOF
  mkdir -p "$XDG_CONFIG_HOME/murdock"
  mv "$XDG_CONFIG_HOME/murdock-smoke.toml" "$XDG_CONFIG_HOME/murdock/config.toml"
  export MURDOCK_HEADLESS_BIN="$APP" MURDOCK_HEADLESS_CWD="$SAMPLE"
  headless() { "$REPO/scripts/headless.sh" "$@" >> "$OUT/app/headless.txt" 2>&1; }
  shot() {
    sleep 3
    if ! headless shot "$OUT/shots/$1.png"; then failed "the window: $2"; return; fi
    local detail
    detail="$(ffmpeg -loglevel info -i "$OUT/shots/$1.png" -vf "edgedetect,signalstats,metadata=print:key=lavfi.signalstats.YAVG" -f null - 2>&1 | sed -n 's/.*YAVG=//p' | head -1)"
    if awk -v d="${detail:-0}" 'BEGIN { exit !(d > 0.2) }'; then passed "the window: $2"; else failed "the window is blank: $2 (detail ${detail:-none})"; fi
  }
  if headless up; then
    shot list "the list"
    headless open "murdock://diff$SAMPLE" || failed "a murdock:// link"
    shot change "a change"
    headless open "murdock://settings/languages" || failed "the settings link"
    shot settings "settings"
    if headless check-panics; then passed "no panic"; else failed "the window panicked"; fi
    if headless down; then passed "the window closes"; else failed "the window did not close cleanly"; fi
  else
    failed "the window does not open (app/headless.txt)"
  fi
fi
exit "$FAILED"
