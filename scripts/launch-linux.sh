#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
URL="${1:-}"

if command -v systemd-run >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
  set -- "--setenv=PATH=$PATH" "--setenv=MURDOCK_INSTANCE=$MURDOCK_INSTANCE"
  [ -z "${WAYLAND_DISPLAY:-}" ] || set -- "$@" "--setenv=WAYLAND_DISPLAY=$WAYLAND_DISPLAY"
  [ -z "${DISPLAY:-}" ] || set -- "$@" "--setenv=DISPLAY=$DISPLAY"
  [ -z "${MURDOCK_FORGE:-}" ] || set -- "$@" "--setenv=MURDOCK_FORGE=$MURDOCK_FORGE"
  [ -z "${MURDOCK_LOG:-}" ] || set -- "$@" "--setenv=MURDOCK_LOG=$MURDOCK_LOG"
  systemd-run --user --quiet --collect --same-dir \
    --property="StandardOutput=append:$STDERR_FILE" \
    --property="StandardError=append:$STDERR_FILE" \
    "$@" "$BIN" ${URL:+"$URL"}
else
  (nohup "$BIN" ${URL:+"$URL"} >>"$STDERR_FILE" 2>&1 &)
fi
