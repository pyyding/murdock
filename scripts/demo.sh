#!/bin/sh
# Murdock's own capture surface, for showing a change to Murdock running: this checkout's build
# on the fake host, in an instance of its own (`<instance>-demo`). File what it takes with
# `murdock artifact add`.
#
#   scripts/demo.sh up              build and start it
#   scripts/demo.sh open ARGS…      `murdock open ARGS…` into its window — how a demo moves
#   scripts/demo.sh shot FILE       one PNG of its window
#   scripts/demo.sh record FILE     start recording; `stop-record` finishes the file
#   scripts/demo.sh down            stop it
#
# Linux runs it on an invisible display (scripts/headless.sh), where `headless.sh x` drives it
# too. macOS has no such display: the window opens beside the others and is moved only by
# links, a recording is scripts/winrec.swift, and capturing it needs the Screen Recording
# permission for whatever runs this (System Settings › Privacy & Security › Screen Recording).
set -e
. "$(dirname "$0")/instance.sh"

[ "$(uname -s)" = Darwin ] || exec "$REPO/scripts/headless.sh" "$@"

DEMO="${MURDOCK_INSTANCE:-main}-demo"
STATE="${TMPDIR:-/tmp}/murdock-$DEMO.env"
WINID="$REPO/target/demo-winid"
WINREC="$REPO/target/demo-winrec"

app_up() { still_ours "$APP_PID" "${APP_STARTED:-}"; }
load() { [ -r "$STATE" ] || { echo "not up — run scripts/demo.sh up" >&2; exit 1; }; . "$STATE"; }
set_recorder() {
  sed -i '' "/^REC_/d" "$STATE"
  printf 'REC_PID=%s\nREC_STARTED=%s\n' "$1" "$(started_at "$1")" >> "$STATE"
}
grab() {
  screencapture -x -o -l "$WID" "$1" 2>/dev/null || {
    echo "macOS would not capture the window: give Screen Recording to the app this runs in" \
      "(System Settings › Privacy & Security › Screen Recording)" >&2
    return 1
  }
}

case "${1:-}" in
  up)
    if [ -r "$STATE" ]; then . "$STATE"; app_up && { echo "already up"; exit 0; }; "$REPO/scripts/demo.sh" down; fi
    cargo build -p murdock
    for tool in winid winrec; do
      if [ ! -x "$REPO/target/demo-$tool" ] || [ "$REPO/scripts/$tool.swift" -nt "$REPO/target/demo-$tool" ]; then
        swiftc -O "$REPO/scripts/$tool.swift" -o "$REPO/target/demo-$tool"
      fi
    done
    env MURDOCK_INSTANCE="$DEMO" MURDOCK_FORGE="${MURDOCK_FORGE:-fake}" "$BIN" >>"$LOG_DIR/stderr-$DEMO.log" 2>&1 &
    APP_PID=$!; APP_STARTED="$(started_at "$APP_PID")"
    WID=
    for _ in $(seq 100); do
      WID="$("$WINID" "$APP_PID")" && [ -n "$WID" ] && break
      app_up || break
      sleep 0.2
    done
    app_up || { echo "the app exited; see $LOG_DIR/stderr-$DEMO.log" >&2; exit 1; }
    [ -n "$WID" ] || { kill "$APP_PID"; echo "its window never appeared" >&2; exit 1; }
    printf 'APP_PID=%s\nAPP_STARTED=%s\nWID=%s\nREC_PID=\nREC_STARTED=\n' "$APP_PID" "$APP_STARTED" "$WID" > "$STATE"
    sleep 2
    echo "up as instance $DEMO (window $WID)"
    ;;
  open)
    shift; load
    LOG="$LOG_DIR/murdock-$DEMO.log"
    SEEN="$(grep -c "link's change is on screen" "$LOG" 2>/dev/null || true)"
    MURDOCK_INSTANCE="$DEMO" "$BIN" open "$@"
    for _ in $(seq 150); do
      [ "$(grep -c "link's change is on screen" "$LOG" 2>/dev/null || true)" -gt "${SEEN:-0}" ] && break
      sleep 0.1
    done
    sleep 0.5
    ;;
  shot)
    [ -n "${2:-}" ] || { echo "usage: demo.sh shot FILE.png" >&2; exit 1; }
    load; grab "$2"
    ;;
  record)
    [ -n "${2:-}" ] || { echo "usage: demo.sh record FILE.mp4" >&2; exit 1; }
    load
    still_ours "$REC_PID" "${REC_STARTED:-}" && { echo "already recording" >&2; exit 1; }
    "$WINREC" "$WID" "$2" 30 >>"$LOG_DIR/stderr-$DEMO.log" 2>&1 &
    REC_PID=$!; REC_STARTED="$(started_at "$REC_PID")"
    set_recorder "$REC_PID"
    sleep 0.5
    still_ours "$REC_PID" "$REC_STARTED" || { echo "the recorder exited; see $LOG_DIR/stderr-$DEMO.log" >&2; exit 1; }
    echo "recording $2"
    ;;
  stop-record)
    load
    end_ours INT "$REC_PID" "${REC_STARTED:-}"
    set_recorder ""
    ;;
  down)
    [ -r "$STATE" ] || exit 0
    . "$STATE"
    LEFT=0
    end_ours TERM "$REC_PID" "${REC_STARTED:-}" || LEFT=1
    end_ours TERM "$APP_PID" "${APP_STARTED:-}" || LEFT=1
    [ "$LEFT" -eq 0 ] || { echo "not down: see to what is left, then delete $STATE" >&2; exit 1; }
    rm -f "$STATE"
    echo "down"
    ;;
  *)
    sed -n '2,/^[^#]/s/^# \{0,1\}//p' "$REPO/scripts/demo.sh"
    exit 1
    ;;
esac
