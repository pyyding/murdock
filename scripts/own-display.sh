# The person's screen is theirs alone: what a script starts unseen gets an Xvfb of its own and
# nothing else. Sourced by instance.sh and sandbox.sh; the app holds the same line itself
# (crates/core/src/screen.rs), and scripts/test_own_display.py fails a script that starts Xvfb anywhere else.

# Unsets the compositor's variables, and DISPLAY unless an Xvfb listens for it. Lock files say
# nothing: an Xvfb that exits leaves its own behind.
keep_off_their_screen() {
  unset WAYLAND_DISPLAY WAYLAND_SOCKET
  [ -n "${DISPLAY:-}" ] || return 0
  n="${DISPLAY#unix}"; n="${n#:}"; n="${n%%.*}"
  case "$DISPLAY" in :* | unix:*) ;; *) unset DISPLAY; return 0 ;; esac
  ss -xlp 2>/dev/null | awk -v n="$n" '$5 == "/tmp/.X11-unix/X" n && /"Xvfb"/ { found = 1 } END { exit !found }' ||
    unset DISPLAY
}

# Exports DISPLAY and sets XVFB_PID. A free-looking number can be taken at the same moment by another
# checkout, or still be held by a server that is exiting after its files are gone: then this Xvfb is not
# started or exits, and -displayfd closes unsaid. Xvfb never picks the number itself: it starts at :0, the desktop's own.
# The number is ours by a lock the server holds as long as it lives. With -displayfd it writes no lock file, and
# from a network of its own (no-network.py, page-check.sh) it does not see another's: six at once took :90, each the
# socket from the one before, and all of their windows lost the display when the last of them ended.
# -noreset: without it, the server starts over whenever its last client leaves, and cuts off whoever is just
# connecting: one `xdotool` that looks for a window made the app exit.
start_xvfb() {
  keep_off_their_screen
  n=90
  fifo="$(mktemp -u)"
  while [ "$n" -lt 200 ]; do
    while [ -e "/tmp/.X$n-lock" ] || [ -e "/tmp/.X11-unix/X$n" ]; do n=$((n + 1)); done
    mkfifo "$fifo"
    (flock -n 9 && exec Xvfb ":$n" -displayfd 3 -screen 0 "$1" -noreset -nolisten tcp) \
      >/dev/null 2>&1 3>"$fifo" 9>>"/tmp/.X$n-unseen" &
    XVFB_PID=$!
    read -r ready <"$fifo" || ready=
    rm -f "$fifo"
    [ -z "$ready" ] || { export DISPLAY=":$n"; return 0; }
    n=$((n + 1))
  done
  echo "Xvfb did not start" >&2
  return 1
}

# An Xvfb has no card: the app draws on it with lavapipe, where that is installed.
software_drawing() {
  for icd in /usr/share/vulkan/icd.d/lvp_icd*.json; do
    if [ -e "$icd" ]; then export VK_DRIVER_FILES="$icd"; fi
  done
}
