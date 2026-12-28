#!/bin/sh
set -eu
WINDOW=0
[ "${1:-}" != --window ] || { WINDOW=1; shift; }
REPO="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO"
WORK="$(mktemp -d)"
SHOTS="${1:-$WORK/shots}"
mkdir -p "$SHOTS" "$WORK/keys" "$WORK/www" "$WORK/home"
PIDS=""
trap '[ -z "$PIDS" ] || kill $PIDS 2>/dev/null || true; rm -rf "$WORK"' EXIT INT TERM

say() { printf '\n== %s\n' "$*"; }
fail() { echo "FAILED: $*" >&2; exit 1; }

# A release's flags differ from a working build's, so it is built apart and neither undoes the other.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$REPO/target/rehearse}"
PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
export MURDOCK_SIGN_PASSWORD="$(python3 -c 'import secrets; print(secrets.token_hex(8))')"
cargo run -q -p murdock-release -- keygen "$WORK/keys" >/dev/null
export MURDOCK_SIGN_KEY_FILE="$WORK/keys/murdock.key"
export MURDOCK_PUBLIC_KEY="$(sed -n 2p "$WORK/keys/murdock.pub")"
export MURDOCK_MANIFEST_URL="http://127.0.0.1:$PORT/manifest.json"
export MURDOCK_FILES_URL="http://127.0.0.1:$PORT"
export MURDOCK_PROFILE="${MURDOCK_PROFILE:-dev}"

OLD=0.0.1
NEW=0.0.3
export MURDOCK_NOTES_DIR="$WORK/notes"
mkdir "$WORK/notes"
cp release/notes/0.1.0.md "$WORK/notes/$OLD.md"
printf '# Murdock 0.0.2\n\n- Stacks merge in one press\n- A branch whose parent moved restacks by itself\n' > "$WORK/notes/0.0.2.md"
printf '# Murdock %s\n\n- Comments are sent while you go on reading, and one the host did not take is kept with the\n  reason beside it\n- The list opens twice as fast\n' "$NEW" > "$WORK/notes/$NEW.md"
for v in $OLD $NEW; do
  say "build $v"
  MURDOCK_VERSION=$v MURDOCK_OUT="$WORK/$v" ./scripts/release.sh build
done
publish() {
  MURDOCK_VERSION=$1 MURDOCK_OUT="$WORK/$1" ./scripts/release.sh manifest
  cp "$WORK/$1"/* "$WORK/www/"
}
(cd "$WORK/www" && exec python3 -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1) &
PIDS="$!"

say "install $OLD in a home of its own"
mkdir "$WORK/opened"
tar -C "$WORK/opened" -xzf "$WORK/$OLD"/*.tar.gz
sandbox() { env -i HOME="$WORK/home" PATH="/usr/bin:/bin" XDG_RUNTIME_DIR="$WORK" MURDOCK_FORGE=fake "$@"; }
sandbox "$WORK/opened/murdock/install.sh"
CLI="$WORK/home/.local/bin/murdock"
cd "$WORK/home"
is() { case "$(sandbox "$CLI" version)" in "murdock $1"*) echo "ok: it is $1" ;; *) fail "it is $(sandbox "$CLI" version), not $1" ;; esac; }
is $OLD

say "no release yet, then one nobody signed, then one cut short"
! sandbox "$CLI" update --check || fail "an update from nowhere"
(cd "$REPO" && publish $NEW)
cp "$WORK/www/manifest.json" "$WORK/good.json"
sed -i 's/Stacks/Stucks/' "$WORK/www/manifest.json"
! cmp -s "$WORK/good.json" "$WORK/www/manifest.json" || fail "nothing was altered"
! sandbox "$CLI" update --yes || fail "an altered manifest was believed"
cp "$WORK/good.json" "$WORK/www/manifest.json"
head -c 1000000 "$WORK/$NEW"/murdock-*.tar.gz > "$(ls "$WORK"/www/murdock-*.tar.gz)"
! sandbox "$CLI" update --yes || fail "a cut archive was believed"
is $OLD
cp "$WORK/$NEW"/murdock-*.tar.gz "$WORK/www/"

say "the real one"
sandbox "$CLI" update --check | tee "$WORK/says"
grep -q "Stacks merge in one press" "$WORK/says" || fail "it is not told of the version it skipped"
! grep -q "The first release\|Your pull requests" "$WORK/says" || fail "it is told of the version it has"
code=0; sandbox "$CLI" update </dev/null || code=$?
[ "$code" = 3 ] || fail "it went ahead without a yes ($code)"
sandbox "$CLI" update --yes
is $NEW
sandbox "$CLI" update --check

say "two starts that end at once, and the third puts $OLD back"
python3 - "$WORK/hangs-up" <<'PY' &
import socket, sys
s = socket.socket(socket.AF_UNIX); s.bind(sys.argv[1]); s.listen()
while True: s.accept()[0].close()
PY
PIDS="$PIDS $!"
sleep 1
dies() { sandbox WAYLAND_DISPLAY=hangs-up timeout 20 "$CLI" >/dev/null 2>&1 || true; }
for _ in 1 2 3; do sandbox WAYLAND_DISPLAY=nowhere timeout 20 "$CLI" >/dev/null 2>&1 || true; done
is $NEW
dies; is $NEW
dies; is $NEW
dies
is $OLD

say "asked for by hand it comes again, and goes back by hand"
sandbox "$CLI" update --yes
is $NEW
sandbox "$CLI" update --back --yes
is $OLD

if [ "$WINDOW" = 1 ]; then
  say "the window"
  rm -rf "$WORK/home/.local/opt/.murdock-update"
  . "$REPO/scripts/own-display.sh"
  start_xvfb 1440x900x24
  PIDS="$PIDS $XVFB_PID"
  N="${DISPLAY#:}"
  ICD="$(ls /usr/share/vulkan/icd.d/lvp_icd*.json | head -1)"
  open_app() { sandbox DISPLAY=":$N" VK_DRIVER_FILES="$ICD" "$CLI" "$@" >>"$WORK/app.log" 2>&1 & PIDS="$PIDS $!"; }
  wid() { DISPLAY=":$N" xdotool search --onlyvisible --class murdock 2>/dev/null | head -1; }
  shot() { ffmpeg -loglevel error -y -f x11grab -window_id "$(wid)" -i ":$N" -frames:v 1 "$SHOTS/$1.png"; }
  CLOSE_BUTTON_X=1079 CLOSE_BUTTON_Y=16
  quit_app() { W="$(wid)"; x mousemove --window "$W" "$CLOSE_BUTTON_X" "$CLOSE_BUTTON_Y"; sleep 0.3; x click 1; }
  x() { DISPLAY=":$N" xdotool "$@"; }
  until_is() { for _ in $(seq 90); do (is "$1") >/dev/null 2>&1 && return 0; sleep 1; done; return 1; }
  R="$WORK/home/billing"
  git init -q -b main "$R"
  g() { git -C "$R" -c user.name=Ada -c user.email=ada@localhost "$@"; }
  g commit -q --allow-empty -m "Start"
  g switch -q -c pay-412-retry
  g commit -q --allow-empty -m "Retry a failed charge once"
  mkdir -p "$WORK/home/.config/murdock"
  cat > "$WORK/home/.config/murdock/config.toml" <<CFG
[[connections]]
name = "work"
provider = "bitbucket"
email = "ada@example.com"

[[repos]]
provider = "bitbucket"
connection = "work"
workspace = "acme"
repo = "billing"
path = "$R"
CFG
  printf '"connection/work" = "fake"\n' > "$WORK/home/.config/murdock/secrets.toml"
  chmod 600 "$WORK/home/.config/murdock/secrets.toml"
  open_app murdock://settings/updates
  sleep 12
  shot 1-settings
  x mousemove --window "$(wid)" 10 400
  for _ in $(seq 60); do [ -d "$WORK/home/.local/opt/.murdock-update/other" ] && break; sleep 1; done
  sleep 3
  shot 2-ready
  x windowfocus "$(wid)"
  x key Escape
  sleep 1
  x mousemove --window "$(wid)" 420 700
  sleep 1
  shot 3-list
  quit_app
  until_is $NEW || { cat "$WORK/app.log"; fail "closing it did not put $NEW in place"; }
  is $NEW
  sleep 2
  open_app
  sleep 5
  shot 4-updated
  quit_app
  sleep 2
  [ ! -e "$WORK/home/.local/opt/.murdock-update/trial.json" ] || fail "$NEW is still on trial"

  say "and by the button, which starts the new one itself"
  sandbox "$CLI" update --back --yes
  rm -rf "$WORK/home/.local/opt/.murdock-update"
  open_app
  for _ in $(seq 60); do [ -d "$WORK/home/.local/opt/.murdock-update/other" ] && break; sleep 1; done
  sleep 3
  x mousemove --window "$(wid)" 420 700
  sleep 0.5
  x click 1
  until_is $NEW || { cat "$WORK/app.log"; fail "the button did not put $NEW in place"; }
  sleep 6
  shot 5-restarted
  sandbox DISPLAY=":$N" "$CLI" open murdock://settings/updates
  sleep 2
  shot 6-whats-new
  [ ! -e "$WORK/home/.local/opt/.murdock-update/trial.json" ] || fail "$NEW did not start itself"
  quit_app
  echo "pictures in $SHOTS"
fi
say "all of it worked"
