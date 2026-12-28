#!/bin/sh
# This checkout's app on a display nobody sees, for an agent to drive, screenshot and record. Each checkout gets
# its own X server and its own instance (`<instance>-headless`), so any number run beside the
# main app and each other.
#
#   scripts/headless.sh up [URL]      build, start Xvfb and the app (fake host unless MURDOCK_FORGE is set);
#                                     they run until the app ends or `down`, whatever becomes of the shell that ran it
#   scripts/headless.sh open ARGS…    `murdock open ARGS…` into this window (a path, path:line, base)
#   scripts/headless.sh x ARGS…       xdotool on this display: `x key ctrl+k`, `x mousemove 400 300 click 1`
#   scripts/headless.sh names         what can be pressed, by the name a screen reader says, and where its middle is
#   scripts/headless.sh press NAME    click the middle of what has that name; it waits for it up to 10 s
#   scripts/headless.sh point NAME    the same without the click
#   scripts/headless.sh shot FILE     one PNG of the screen, without the pointer
#   scripts/headless.sh record FILE   start recording (mp4/webm); `stop-record` finishes the file
#   scripts/headless.sh env           `export …` of its display and its session bus, for your own tools
#   scripts/headless.sh down          stop the recording, the app and the display
#
# MURDOCK_HEADLESS_SIZE (1440x900) is the window in points; MURDOCK_HEADLESS_SCALE (2) is pixels
# per point, so shots are as sharp as a Retina screen's. Coordinates for `x` are pixels, as in a shot.
#
# Needs Xvfb, xdotool and ffmpeg, and a Vulkan driver that works without a GPU (lavapipe):
# on Arch, `pacman -S xorg-server-xvfb xdotool ffmpeg vulkan-swrast`. `names`, `press` and `point` also need
# `python-gobject at-spi2-core`.
set -e
. "$(dirname "$0")/instance.sh"
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
  BIN="$CARGO_TARGET_DIR/debug/murdock"
fi
if [ -n "${MURDOCK_HEADLESS_BIN:-}" ]; then
  BIN="$MURDOCK_HEADLESS_BIN"
fi
HEADLESS="${MURDOCK_INSTANCE:-main}-headless"
LOG_FILE="$LOG_DIR/murdock-$HEADLESS.log"
STDERR_FILE="$LOG_DIR/stderr-$HEADLESS.log"
SCALE="${MURDOCK_HEADLESS_SCALE:-2}"
case "$SCALE" in [1-9]) ;; *) echo "MURDOCK_HEADLESS_SCALE must be a whole number 1-9" >&2; exit 1 ;; esac
SIZE="${MURDOCK_HEADLESS_SIZE:-1440x900}"
W=$(( ${SIZE%x*} * SCALE )); H=$(( ${SIZE#*x} * SCALE ))
GEOM="${W}x${H}"
STATE="${XDG_RUNTIME_DIR:-/tmp}/murdock-$HEADLESS.env"
# Called in the window's own session (`env`): its folder says which file named it.
NAMED="$(cat "${XDG_RUNTIME_DIR:-/nowhere}/of" 2>/dev/null || true)"
case "$NAMED" in */"murdock-$HEADLESS.env.runtime") STATE="${NAMED%.runtime}" ;; esac

need() { command -v "$1" >/dev/null 2>&1 || { echo "missing $1 — $2" >&2; exit 1; }; }
load() {
  [ -r "$STATE" ] || { echo "not up — run scripts/headless.sh up" >&2; exit 1; }
  . "$STATE"; export DISPLAY
  [ -z "${RUNTIME:-}" ] || keep_off_their_session "$RUNTIME"
}
# A made-up run, on the fake host or in a home of its own, has a session of its own too. With the person's home and a
# real host it needs their keyring.
made_up() { [ "${MURDOCK_FORGE:-fake}" = fake ] || home_is_not_the_users_own; }
check_panics() {
  if [ -f "$STDERR_FILE" ] && grep -Ein 'thread .* panicked|panicked at|panicked\b' "$STDERR_FILE"; then
    echo "the headless app panicked; see $STDERR_FILE" >&2
    return 1
  fi
}
named() {
  [ -n "${RUNTIME:-}" ] || { echo "only a made-up run has a screen reader's bus of its own" >&2; return 1; }
  python3 -I "$REPO/scripts/window-names.py" "$APP_PID" "$GEOM" "$@"
}
# gpui draws into a 32-bit visual, and a grab of the root with no compositor running comes out black.
grab_args() { if [ -n "${WID:-}" ]; then echo "-window_id $WID"; else echo "-video_size $GEOM"; fi; }
set_recorder() {
  sed -i.bak "/^REC_/d" "$STATE" && rm -f "$STATE.bak"
  printf 'REC_PID=%s\nREC_STARTED=%s\n' "$1" "$(started_at "$1")" >> "$STATE"
}
# Bit 2 of the signals the process has a handler for. Where /proc does not say, it is taken to.
hears_int() { [ ! -r /proc/self/status ] || grep -q '^SigCgt:.*[2367abef]$' "/proc/$1/status" 2>/dev/null; }
# SIGINT is how ffmpeg finishes the file rather than leaving it unplayable.
stop_recorder() { end_ours INT "$REC_PID" "${REC_STARTED:-}"; }

case "${1:-}" in
  up)
    need Xvfb "pacman -S xorg-server-xvfb"
    if [ -r "$STATE" ]; then . "$STATE"; still_ours "$APP_PID" "${APP_STARTED:-}" && { echo "already up on $DISPLAY"; exit 0; }; "$REPO/scripts/headless.sh" down; fi
    if [ -z "${MURDOCK_HEADLESS_BIN:-}" ]; then
      [ -n "${CARGO_TARGET_DIR:-}" ] || seed_target
      cargo build -p murdock -p murdock-page -p murdock-page-inline
    fi
    : > "$STDERR_FILE"
    setsid "$REPO/scripts/headless.sh" keep "${2:-}" </dev/null >>"$STDERR_FILE" 2>&1 &
    KEEPER=$! KEEPER_STARTED="$(started_at "$!")"
    trap 'end_ours TERM "$KEEPER" "$KEEPER_STARTED"; exit 1' INT TERM HUP
    until grep -q '^WID=' "$STATE" 2>/dev/null; do
      still_ours "$KEEPER" "$KEEPER_STARTED" || break
      sleep 0.1
    done
    [ -r "$STATE" ] || { cat "$STDERR_FILE" >&2; exit 1; }
    . "$STATE"
    still_ours "$APP_PID" "$APP_STARTED" || {
      # Said here and not only named: a made-up home is deleted with the file in it.
      echo "the app exited; what it said, from $STDERR_FILE:" >&2
      tail -n 40 "$STDERR_FILE" >&2
      "$REPO/scripts/headless.sh" down >/dev/null || true
      exit 1
    }
    echo "up on $DISPLAY as instance $HEADLESS (log: $LOG_FILE)"
    ;;
  keep)
    # What `up` starts, for as long as the app runs, in a session of its own: whoever ran `up` may end its whole
    # process group with it, as an agent's shell does.
    APP_PID= BUS_PID= XVFB_PID=
    end_all() {
      end_ours TERM "$APP_PID" "${APP_STARTED:-}" || true
      end_ours TERM "$BUS_PID" "${BUS_STARTED:-}" || true
      end_ours TERM "$XVFB_PID" "$(started_at "$XVFB_PID")" || true
    }
    trap end_all EXIT
    trap 'exit 1' TERM HUP
    start_xvfb "${GEOM}x24"
    RUNTIME=
    if made_up; then
      RUNTIME="$XDG_RUNTIME_DIR"
      if runtime_is_theirs; then RUNTIME="$(own_runtime "$STATE.runtime")"; fi
      keep_off_their_session "$RUNTIME"
      start_bus
      BUS_STARTED="$(started_at "$BUS_PID")"
    fi
    software_drawing
    [ -n "${VK_DRIVER_FILES:-}" ] || echo "no lavapipe (vulkan-swrast); the window may not draw" >&2
    if home_is_not_the_users_own; then export GIT_ALLOW_PROTOCOL="${GIT_ALLOW_PROTOCOL:-file}"; fi
    cd "${MURDOCK_HEADLESS_CWD:-$REPO}"
    env GPUI_X11_SCALE_FACTOR="$SCALE" MURDOCK_INSTANCE="$HEADLESS" MURDOCK_FORGE="${MURDOCK_FORGE:-fake}" \
      "$BIN" ${2:+"$2"} &
    APP_PID=$!
    APP_STARTED="$(started_at "$APP_PID")"
    printf 'DISPLAY=%s\nGEOM=%s\nRUNTIME=%s\nXVFB_PID=%s\nXVFB_STARTED=%s\nBUS_PID=%s\nBUS_STARTED=%s\nAPP_PID=%s\nAPP_STARTED=%s\nREC_PID=\nREC_STARTED=\n' \
      "$DISPLAY" "$GEOM" "$RUNTIME" "$XVFB_PID" "$(started_at "$XVFB_PID")" "$BUS_PID" "${BUS_STARTED:-}" "$APP_PID" "$APP_STARTED" > "$STATE"
    WID=
    if command -v xdotool >/dev/null 2>&1; then
      # gpui names its window's pid before it makes the renderer and maps it, and an unmapped window
      # cannot take focus (X BadMatch): wait for the mapped one.
      for _ in $(seq 100); do
        WID="$(xdotool search --onlyvisible --pid "$APP_PID" 2>/dev/null | head -1)" && [ -n "$WID" ] && break
        still_ours "$APP_PID" "$APP_STARTED" || break
        sleep 0.2
      done
      if [ -n "$WID" ]; then
        xdotool windowmove "$WID" 0 0 windowsize "$WID" "$W" "$H"
        # With no window manager, gpui shows nothing until a resize after its first frame.
        sleep 1
        xdotool windowsize "$WID" $((W - 1)) $((H - 1))
        sleep 0.3
        xdotool windowsize "$WID" "$W" "$H"
        # No window manager gives it the focus, and gpui draws one without it at most 21 times a second.
        xdotool windowfocus "$WID"
      fi
    fi
    # `up` waits for this line.
    echo "WID=$WID" >> "$STATE"
    wait "$APP_PID" || true
    ;;
  open)
    shift; load; check_panics
    MURDOCK_INSTANCE="$HEADLESS" "$BIN" open "$@"
    check_panics
    ;;
  x)
    shift; load; check_panics; need xdotool "pacman -S xdotool"
    xdotool "$@"
    # GPUI dispatches the event asynchronously after xdotool returns.
    sleep 0.2
    check_panics
    ;;
  names)
    load; check_panics
    named
    ;;
  press|point)
    [ -n "${2:-}" ] || { echo "usage: headless.sh $1 NAME" >&2; exit 1; }
    load; check_panics; need xdotool "pacman -S xdotool"
    at="$(named "$2")"
    xdotool windowfocus --sync "$WID" mousemove $at
    [ "$1" = point ] || xdotool click 1
    sleep 0.2
    check_panics
    ;;
  shot)
    [ -n "${2:-}" ] || { echo "usage: headless.sh shot FILE.png" >&2; exit 1; }
    load; check_panics; need ffmpeg "pacman -S ffmpeg"
    ffmpeg -loglevel error -y -f x11grab -draw_mouse 0 $(grab_args) -i "$DISPLAY" -frames:v 1 "$2"
    check_panics
    echo "$2"
    ;;
  record)
    [ -n "${2:-}" ] || { echo "usage: headless.sh record FILE.mp4" >&2; exit 1; }
    load; need ffmpeg "pacman -S ffmpeg"
    still_ours "$REC_PID" "${REC_STARTED:-}" && { echo "already recording" >&2; exit 1; }
    # The caller's own output ends with this call: a recorder that held it would keep `record FILE | tail` waiting.
    # And it outlives the caller's process group, as the window does.
    setsid ffmpeg -loglevel error -y -f x11grab -framerate 30 $(grab_args) -i "$DISPLAY" \
      -pix_fmt yuv420p "$2" </dev/null >"$STDERR_FILE.recorder" 2>&1 &
    REC_PID=$! REC_STARTED="$(started_at "$!")"
    set_recorder "$REC_PID"
    # A shell starts it with SIGINT ignored, so a `stop-record` before it listens for that was lost, and it ran on.
    until hears_int "$REC_PID" || ! still_ours "$REC_PID" "$REC_STARTED"; do sleep 0.05; done
    echo "recording $2"
    ;;
  stop-record)
    load
    stop_recorder
    set_recorder ""
    cat "$STDERR_FILE.recorder" >&2
    ;;
  env)
    load
    echo "export DISPLAY=$DISPLAY"
    [ -z "${RUNTIME:-}" ] ||
      for v in XDG_RUNTIME_DIR DBUS_SESSION_BUS_ADDRESS ATSPI_DBUS_IMPLEMENTATION; do eval "echo \"export $v=\$$v\""; done
    ;;
  check-panics)
    load
    check_panics
    ;;
  down)
    [ -r "$STATE" ] || exit 0
    . "$STATE"
    PANIC=0
    check_panics || PANIC=1
    LEFT=0
    stop_recorder || LEFT=1
    end_ours TERM "$APP_PID" "${APP_STARTED:-}" || LEFT=1
    end_ours TERM "${BUS_PID:-}" "${BUS_STARTED:-}" || LEFT=1
    end_ours TERM "$XVFB_PID" "${XVFB_STARTED:-}" || LEFT=1
    [ "$LEFT" -eq 0 ] || { echo "not down: see to what is left, then delete $STATE" >&2; exit 1; }
    rm -f "$STATE"
    if [ -L "$STATE.runtime" ]; then rm -rf "$(readlink "$STATE.runtime")" "$STATE.runtime"; fi
    echo "down"
    [ "$PANIC" -eq 0 ] || exit 1
    ;;
  *)
    sed -n '2,/^[^#]/s/^# \{0,1\}//p' "$REPO/scripts/headless.sh"
    exit 1
    ;;
esac
