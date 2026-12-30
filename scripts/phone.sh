#!/usr/bin/env bash
# The phone app on an iPhone simulator on Linux, driven from the shell: no Mac, no Xcode.
# docs/mobile.md, "Working on the app". On a Mac, `npx expo start --ios` is all of this.
#
#   phone.sh setup            once per machine: x86Sim, iOS, Expo Go (about 12 GB)
#   phone.sh up [light|dark]  this checkout's own phone, sandbox computer and bundler, paired and open
#                             (30 s, more when Rust changed, and a new phone's first boot)
#   phone.sh open [PATH]      a screen by its route: `mine`, `change?repo=…&pr=1`
#   phone.sh press WORDS      press what those words are on, as VoiceOver does
#   phone.sh scroll [up|down] one screenful
#   phone.sh turn [side|up]   the phone in the hand
#   phone.sh type TEXT        into the focused field
#   phone.sh see              the screen as text: what is on it, what can be pressed
#   phone.sh audit            what a person using VoiceOver would trip over
#   phone.sh shot FILE.png    a picture of it, at a third of its size (SCALE=100 for all of it)
#   phone.sh shots OUT.png PATH…  several screens side by side
#   phone.sh ask ROUTE        what the sandbox computer answers: `home`, `change?repo=…&pr=1`
#   phone.sh restart          the app from cold; a saved file needs none, it reloads by itself
#   phone.sh reset            a fresh sandbox and pairing, and what a change to the Rust side needs
#   phone.sh logs             errors and warnings of the app, newest last
#   phone.sh share            the app on your own iPhone, through Tailscale and the App Store's Expo Go
#                             (this machine's real repositories too, to read only: Settings, the version pressed five times)
#   phone.sh unshare          stop that
#   phone.sh down             stop all of it; a worktree's phone is deleted too
set -Eeuo pipefail
trap 'echo "phone: line $LINENO failed: $BASH_COMMAND" >&2' ERR
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
. "$ROOT/scripts/instance.sh"
APP="$ROOT/apps/mobile"
HOME_DIR="${MURDOCK_PHONE_DIR:-$HOME/.cache/murdock-phone}"
SIM="${X86SIM:-$HOME_DIR/x86sim.AppImage}"
# x86Sim keeps 24 letters of a name.
NAME="${MURDOCK_PHONE:-${MURDOCK_INSTANCE:-murdock}}" NAME="${NAME:0:24}"
DATA="${X86SIM_ROOT:-$HOME/.local/share/x86sim}"
DEVICE="$DATA/var/device-a64-$NAME"
OWN="$HOME_DIR/phones/$NAME"
DEMO="$OWN/demo"
# Seconds a phone may take to boot.
BOOTS=150
P="phone-$NAME"
mkdir -p "$OWN"
PORT="" METRO=""; [ ! -f "$OWN/ports" ] || read -r PORT METRO <"$OWN/ports"

say() { echo "phone: $*" >&2; }
die() { say "$*"; exit 1; }
# The AppImage mounts itself on every call and leaves the mount behind when stopped; its unpacked copy mounts nothing.
CLI="$DATA/cli/x86sim"
SIMCMD=("$SIM"); [ ! -x "$CLI" ] || SIMCMD=(env X86SIM_ROOT="$DATA" "$CLI")
sim() { "${SIMCMD[@]}" --phone "$NAME" "$@"; }
unit() { systemctl --user is-active -q "murdock-$1"; }
unloaded() { [ "$(systemctl --user show -P LoadState "murdock-$1")" = not-found ]; }
# One at a time: systemctl stops none of them when one is not there.
stop() { local n; for n in "$@"; do systemctl --user stop "murdock-$n" 2>/dev/null || true; done; }
# A service of its own: a phone or bundler started from a shell ends with that shell.
start() {
  local name="$1"; shift
  systemctl --user reset-failed "murdock-$name" 2>/dev/null || true
  # A service just stopped keeps its name a moment longer.
  until_ok 10 unloaded "$name" || true
  # The person's screen is in the user manager's environment, which a service takes over.
  systemd-run --user -q --unit "murdock-$name" --collect -E HOME -E PATH -E DISPLAY= -E WAYLAND_DISPLAY= $(compgen -e | sed -n 's/^MURDOCK_FAKE_/-E &/p') "$@"
}
free() {
  local who; who="$(ss -ltnpH "sport = :$1" | grep -o 'pid=[0-9]*' || true)"
  [ -z "$who" ] || die "port $1 is taken by $who"
}
taken() { ss -ltnH "sport = :$1" | grep -q . || cat "$HOME_DIR"/phones/*/ports 2>/dev/null | grep -qw "$1"; }
pick() {
  { unit "$P-computer" || unit "$P-bundler"; } && [ -n "$METRO" ] && return
  rm -f "$OWN/ports"
  PORT=7470; while taken $PORT; do PORT=$((PORT + 1)); done
  METRO=8090; while taken $METRO; do METRO=$((METRO + 1)); done
  echo "$PORT $METRO" >"$OWN/ports"
}
reap() {
  local own name
  for own in "$HOME_DIR"/phones/*/; do
    [ -f "$own/checkout" ] && [ ! -d "$(cat "$own/checkout")" ] || continue
    name="$(basename "$own")"
    say "$name: its checkout is gone, so its phone is too"
    stop "phone-$name"-{bundler,computer}; halt "$name"
    "${SIMCMD[@]}" device delete "$name" --stop >/dev/null 2>&1 || true
    rm -rf "$own"
  done
}
until_ok() {
  local end=$((SECONDS + $1)); shift
  until "$@" >/dev/null 2>&1; do [ $SECONDS -lt $end ] || return 1; sleep 0.2; done
}
screen() { { sim snapshot 2>/dev/null | grep "^@e\|^app" | grep -v " key \"" | sed 's/^@e[0-9]* //; s/ ([0-9]*,[0-9]*)$//'; } || true; }
awake() { [ -n "$(screen)" ]; }
in_front() { screen | grep -q '^app host.exp.Exponent'; }
bundling() { curl -s "localhost:$METRO/status" | grep -q running; }
answering() { [ -f "$DEMO/bin" ] && curl -sf "localhost:$PORT/v1/machine"; }
moves() { local was="$1" end=$((${EPOCHREALTIME/./} + 700000)); while [ "$(screen)" = "$was" ] && [ ${EPOCHREALTIME/./} -lt $end ]; do sleep 0.05; done; }
settle() {
  local was="" now="" end=$((SECONDS + ${1:-15}))
  while [ $SECONDS -lt $end ]; do
    now="$(screen)"
    [ -n "$now" ] && [ "$now" = "$was" ] && ! grep -q 'Reading .*…\|Loading [0-9.]*%\|Opening project\|Loading project\|^text "Murdock"$' <<<"$now" && return 0
    was="$now"; sleep 0.15
  done
}

setup() {
  local lacks=() tool
  for tool in clang systemd-run magick jq npm python3 curl rustc rsync; do command -v $tool >/dev/null || lacks+=("$tool"); done
  [ ${#lacks[@]} = 0 ] || die "install first: ${lacks[*]}"
  [ -x "$SIM" ] || die "put x86Sim's AppImage at $SIM (https://github.com/x86sim/x86sim/releases), or name it in X86SIM"
  # It calls a machine without Xcode's touch driver not ready; presses here go through VoiceOver.
  "$SIM" check | grep "^FAIL" | grep -v SimulatorHID >&2 || true
  local roots=("$DATA"/runtimes/ios-27*/RuntimeRoot)
  [ -e "${roots[0]}" ] || die "no iOS yet: x86sim runtime list, then x86sim runtime fetch BUILD"
  local go="$HOME_DIR/ExpoGo.app"
  if [ ! -d "$go" ]; then
    local sdk url
    sdk="$(sed -n 's/.*"expo": "[~^]*\([0-9]*\)\..*/\1/p' "$APP/package.json")"
    url="$(curl -sf https://api.expo.dev/v2/versions/latest | jq -r "(.data.sdkVersions // .sdkVersions)[\"$sdk.0.0\"].iosClientUrl")"
    say "fetching Expo Go for SDK $sdk"
    mkdir -p "$go" && curl -sfL "$url" | tar -xz -C "$go"
  fi
  # iOS installs what its Applications folder holds on a phone's first boot, so no installer is needed.
  [ -d "${roots[0]}/Applications/ExpoGo.app" ] || cp -r --reflink=auto "$go" "${roots[0]}/Applications/"
  [ -d "$DEVICE" ] || "$SIM" device create --model "iPhone 17 Pro" "$NAME"
  opener
  say "ready: phone.sh up"
}

opener() {
  local out="$HOME_DIR/opener" src="$ROOT/scripts/phone"
  [ "$out" -nt "$src/opener.c" ] && return
  local ld; ld="$(find "$(rustc --print sysroot)" -name rust-lld | head -1)"
  clang -target arm64-apple-ios17.0-simulator -w -O1 -fno-stack-protector -c "$src/opener.c" -o "$out.o"
  "$ld" -flavor darwin -arch arm64 -platform_version ios-simulator 17.0 27.0 -adhoc_codesign \
    -sectcreate __TEXT __entitlements "$src/entitlements.plist" -o "$out" "$out.o" "$src/libSystem.tbd"
}

# What runs on the phone is in a scope named after the process that booted it. A phone that stands still leaves some of
# it behind, and the next boot took that over.
halt() {
  local by; by="$(systemctl --user show -P MainPID "murdock-phone-$1-sim")"
  stop "phone-$1"-{opener,sim}
  A64_DEVICE="$DATA/var/device-a64-$1" "$SIM" ctl boot --stop >/dev/null 2>&1 || true
  [ "${by:-0}" = 0 ] || systemctl --user stop "x86sim-$by.scope" 2>/dev/null || true
}

# A phone can stand still with its service running: it answers nothing and takes no address, and only a boot helps.
# One that was started a moment ago may still be on its first boot.
boot() {
  local since left="${MURDOCK_PHONE_WAIT:-20}"
  since="$(systemctl --user show --timestamp=unix -P ActiveEnterTimestamp "murdock-$P-sim")"
  since=$((${since#@} + BOOTS - EPOCHSECONDS))
  if unit "$P-sim" && ! until_ok $((since > left ? since : left)) awake; then
    say "the phone answers nothing any more, so it is booted again"
    halt "$NAME"
  fi
  [ -d "$DEVICE" ] || "${SIMCMD[@]}" device create --model "iPhone 17 Pro" "$NAME" >/dev/null
  unit "$P-sim" || rm -f "$OWN/held"
  unit "$P-sim" || start "$P-sim" -E A64_DEVICE="$DEVICE" -E A64_KEEP=1 -E A64_JOBS=std "$SIM" ctl boot
  until_ok $BOOTS awake || die "the phone did not start: journalctl --user -u murdock-$P-sim"
}

# A command spawned on the phone may run two minutes at most, so the opener ends before that and starts again.
opening() {
  opener
  systemctl --user show -P ExecStart "murdock-$P-opener" | grep -qF "${SIMCMD[-1]} --phone" || stop "$P-opener"
  unit "$P-opener" || start "$P-opener" -p Restart=always -p RestartSec=0 -p StartLimitIntervalSec=0 "${SIMCMD[@]}" --phone "$NAME" spawn "$HOME_DIR/opener" "/Volumes/SystemRoot$OWN/open"
}

code() {
  local made in="${1:-$DEMO}" at="${2:-http://127.0.0.1:$PORT}"
  made="$(cd "$in" && env HOME="$in" XDG_CONFIG_HOME="$in/.config" XDG_DATA_HOME="$in/.local/share" \
    XDG_CACHE_HOME="$in/.cache" "$(cat "$in/bin")" machines pair --act --ttl 600 --url "$at")"
  [[ "$made" =~ code\ \([^\)]*\):\ ([A-Za-z0-9_]+) ]] || die "no pairing code in: $made"
  echo "$at#${BASH_REMATCH[1]}"
}

REAL=7469
my_own_repositories_to_read_only() {
  local ip="$1"
  if ! unit share-real; then
    free $REAL
    cp "$(cat "$2/bin")" "$HOME_DIR/real-murdock"
    start share-real --working-directory="$HOME" "$HOME_DIR/real-murdock" serve --bind "$ip" --port $REAL --watch 0
  fi
  until_ok 30 curl -sf "http://$ip:$REAL/v1/machine" || { say "your own repositories are not served: journalctl --user -u murdock-share-real"; return 0; }
  local made; made="$("$HOME_DIR/real-murdock" machines pair --ttl 10080 --url "http://$ip:$REAL")"
  [[ "$made" =~ code\ \([^\)]*\):\ ([A-Za-z0-9_]+) ]] && echo "http://$ip:$REAL#${BASH_REMATCH[1]}"
}

computer() {
  unit "$P-computer" && return
  rm -f "$DEMO/bin"
  free $PORT
  start "$P-computer" -E PORT="$PORT" --working-directory="$ROOT" "$ROOT/scripts/mobile-demo.sh" "$DEMO"
  until_ok 900 answering || die "the sandbox computer did not start: journalctl --user -u murdock-$P-computer"
  local link; link="$(code)"
  curl -sf "localhost:$PORT/v1/pair" -d "{\"code\":\"${link#*#}\",\"client\":{\"id\":\"shell\",\"name\":\"shell\"}}" |
    sed 's/.*"token":"\([^"]*\)".*/\1/' >"$OWN/token"
}

bundler() {
  packages
  local link; link="$(code)"
  printf "EXPO_PUBLIC_PAIR='%s'\nEXPO_PUBLIC_LOOK=%s\n" "$link" "${1:-light}" >"$APP/.env.local"
  stop "$P-bundler"
  free $METRO
  start "$P-bundler" -E EXPO_NO_TELEMETRY=1 --working-directory="$APP" npx expo start --port $METRO --localhost --go
  until_ok 60 bundling || die "the bundler did not start: journalctl --user -u murdock-$P-bundler"
}

share() {
  local ip to="$HOME_DIR/share" link keep=; ip="$(tailscale ip -4 | head -1)"
  packages
  [ -x "$ROOT/target/debug/murdock" ] && [ -z "$(find "$ROOT"/{crates,packs,frameworks,Cargo.toml,Cargo.lock} -type f -newer "$ROOT/target/debug/murdock" -print -quit)" ] ||
    cargo build -q -p murdock
  mkdir -p "$to/page"
  # Metro sees changed files by itself; only new packages or settings need it started again.
  ! unit share-app || ! cmp -s "$APP/package-lock.json" "$to/app/package-lock.json" || ! cmp -s "$APP/app.json" "$to/app/app.json" || keep=1
  stop share-{computer,real}
  rm -f "$to/demo/bin"
  start share-computer -E HOST="$ip" -E PORT=7468 --working-directory="$ROOT" "$ROOT/scripts/mobile-demo.sh" "$to/demo"
  until_ok 900 curl -sf "http://$ip:7468/v1/machine" || die "no sandbox: journalctl --user -u murdock-share-computer"
  local own; own="$(my_own_repositories_to_read_only "$ip" "$to/demo")"
  rsync -a --delete --exclude .env.local --exclude .expo "$APP/" "$to/app/"
  # The share is a release bundle, where __DEV__ is false: its own copy alone reads the link all the same.
  sed -i 's/__DEV__ ? \(pairLink(process\.env\.EXPO_PUBLIC_REAL\)/true ? \1/' "$to/app/src/app/settings.tsx"
  grep -q 'true ? pairLink(process\.env\.EXPO_PUBLIC_REAL' "$to/app/src/app/settings.tsx" || die "settings.tsx reads EXPO_PUBLIC_REAL another way now: see share() here"
  if [ -z "$keep" ]; then
    stop share-app
    printf "EXPO_PUBLIC_REAL='%s'\n" "$own" >"$to/app/.env.local"
    start share-app -E EXPO_NO_TELEMETRY=1 -E REACT_NATIVE_PACKAGER_HOSTNAME="$ip" --working-directory="$to/app" \
      npx expo start --port 8083 --lan --go --no-dev --minify
    until_ok 60 curl -sf "http://$ip:8083/status" || die "no bundler: journalctl --user -u murdock-share-app"
  fi
  local bundle; bundle="$(curl -sf -H 'expo-platform: ios' -H 'accept: application/expo+json,application/json' "http://$ip:8083/" | grep -o '"url":"[^"]*\.bundle[^"]*"' | head -1 | cut -d'"' -f4)"
  [ -z "$bundle" ] || until_ok 60 curl -sf -m 120 -o /dev/null "$bundle" || say "the app does not bundle: journalctl --user -u murdock-share-app"
  link="$(code "$to/demo" "http://$ip:7468")"
  sed "s|APP|exp://$ip:8083|g; s|URL|http%3A%2F%2F$ip%3A7468|g; s|CODE|${link#*#}|g" "$ROOT/scripts/phone/share.html" >"$to/page/index.html"
  unit share-page || start share-page --working-directory="$to/page" python3 -I -m http.server 8084 --bind "$ip"
  echo "http://$ip:8084"
}
# The picture is of the glass, upright; held sideways, what is on it reads the other way.
picture() {
  local held=1; [ ! -f "$OWN/held" ] || held="$(cat "$OWN/held")"
  sim screenshot "$OWN/full.png" >/dev/null
  magick "$OWN/full.png" -rotate "$([ "$held" = 3 ] && echo -90 || echo 0)" -resize "${SCALE:-33}%" "$1"
}
hand() { printf '%s' "$1" >"$OWN/open.new"; mv "$OWN/open.new" "$OWN/open"; }
goto() { hand "exp://127.0.0.1:$METRO/--/$1"; }
restart() {
  ! unit "$P-sim" || boot
  opening
  python3 -I "$ROOT/scripts/phone/quit.py" "$DEVICE"
  sleep 1
  # A phone that has just booted drops the first ones.
  local tries=0
  until goto ""; until_ok 12 in_front; do
    [ ! -e "$OWN/open" ] || die "nothing on the phone opens the app: journalctl --user -u murdock-$P-opener"
    tries=$((tries + 1)); [ $tries -lt 8 ] || die "the app did not open; phone.sh logs"
  done
  settle 40
  # Expo Go on a new phone shows its developer menu once, over the app.
  if screen | grep -q '^text "This is the developer menu'; then sim ax-action activate Continue >/dev/null; settle; fi
}

cmd="${1:-help}"; shift || true
case "$cmd" in
  setup) setup ;;
  up)
    [ -x "$HOME_DIR/opener" ] || die "run phone.sh setup once"
    reap
    echo "$ROOT" >"$OWN/checkout"
    pick
    boot & booting=$!
    computer; bundler "${1:-light}"; wait $booting
    restart; screen ;;
  open) before="$(screen)"; goto "${1:-}"; moves "$before"; settle; screen ;;
  press)
    sim scroll-to "$*" >/dev/null 2>&1 || true
    before="$(screen)"
    # An alert's button may say what the one behind it says; the one on top is listed last.
    at="$(sim snapshot 2>/dev/null | grep -F " button \"$*\"" | tail -1 | cut -d' ' -f1 || true)"
    if sim ax-action activate "${at:-$*}" 2>&1 | grep -i '^x86sim'; then exit 1; fi
    moves "$before"; sleep 0.3; settle; screen ;;
  scroll) sim scroll "${1:-down}" >/dev/null; sleep 0.5; screen ;;
  turn) [ "${1:-}" = up ] && held=1 || held=3
    echo $held >"$OWN/held"; hand "turn $held"; sleep 1.5; settle; screen ;;
  audit) sim ax-audit "$@" ;;
  type) if sim type "$*" 2>&1 | grep -i '^x86sim'; then exit 1; fi; screen ;;
  see) screen ;;
  shot) picture "$1"; echo "$1" ;;
  shots)
    out="$1"; shift; n=0; made=()
    for path in "$@"; do
      n=$((n + 1)); before="$(screen)"; goto "$path"; moves "$before"; settle
      picture "$OWN/s$n.png"; made+=("$OWN/s$n.png")
    done
    magick "${made[@]}" +append "$out"; echo "$out" ;;
  ask) curl -s -H "authorization: Bearer $(cat "$OWN/token")" "localhost:$PORT/v1/$1" ;;
  restart) restart; screen ;;
  reset)
    stop "$P-computer"
    pick
    computer; bundler "${1:-light}"; restart; screen ;;
  logs) journalctl --user -u "murdock-$P-bundler" -o cat --no-pager 2>/dev/null | grep -i -A6 'error\|warn' | tail -40 || true ;;
  share) share ;;
  unshare) stop share-{app,computer,page,real} ;;
  down) stop "$P"-{bundler,computer}; halt "$NAME"
        [ "$NAME" = murdock ] || { "${SIMCMD[@]}" device delete "$NAME" --stop >/dev/null 2>&1 || true; rm -rf "$OWN"; }
        # The phone's AppImage, stopped, leaves its mount behind.
        for m in $(awk '$1 ~ /x86sim/ && $2 ~ /\/\.mount_/ {print $2}' /proc/self/mounts); do
          stat -t "$m" >/dev/null 2>&1 || fusermount3 -uz "$m" 2>/dev/null || true
        done ;;
  *) sed -n '2,/^[^#]/s/^# \{0,1\}//p' "$0" ;;
esac
