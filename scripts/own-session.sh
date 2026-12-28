# The person's session is theirs alone, as their screen is (own-display.sh). A made-up run finds its bus, its screen
# reader and its keyring in a runtime folder of its own, where nothing listens but what the run started: one check's
# screen-reader service once took over the person's socket and deleted it as it ended. Sourced by instance.sh,
# sandbox.sh and the verify-murdock tool; scripts/test_own_session.py checks it.

THEIR_RUNTIME="/run/user/$(id -u)"

# No folder, or the person's: the run has none of its own.
runtime_is_theirs() {
  case "$(cd -P "${XDG_RUNTIME_DIR:-/nowhere}" 2>/dev/null && pwd)/" in / | "$THEIR_RUNTIME"/*) return 0 ;; *) return 1 ;; esac
}

# own_runtime LINK: prints the run's own folder, made the first time and named by LINK after that. It is in /tmp, as a
# socket's whole path has 107 bytes and a session's scratch folder alone can be longer. It goes with its link: each
# call sweeps the folders whose link is gone, so deleting a sandbox is enough. Not one made within the hour: its run
# may be about to make the link, or have it where this one cannot look (behind bwrap), and lost its bus that way.
own_runtime() {
  for left in /tmp/murdock-run.*; do
    [ -O "$left" ] && [ -f "$left/of" ] || continue
    [ "$(readlink "$(cat "$left/of")")" = "$left" ] || [ -n "$(find "$left/of" -mmin -60 2>/dev/null)" ] || rm -rf "$left"
  done
  for _ in 1 2 3; do
    at="$(readlink "$1" || true)"
    [ "$(cat "${at:-/nowhere}/of" 2>/dev/null)" != "$1" ] || { echo "$at"; return 0; }
    [ ! -L "$1" ] || rm -f "$1"
    made="$(mktemp -d /tmp/murdock-run.XXXXXX)" && printf '%s\n' "$1" >"$made/of" || return 1
    # Of two first calls at once, one makes the link and the other takes its folder.
    ln -sn "$made" "$1" 2>/dev/null || rm -rf "$made"
  done
  echo "could not make a runtime folder for $1" >&2
  return 1
}

# keep_off_their_session RUNTIME: whatever names a service of the person's goes, and the run looks in RUNTIME. A bus
# already started for this run stays.
keep_off_their_session() {
  [ "${XDG_RUNTIME_DIR:-}" = "$1" ] || unset DBUS_SESSION_BUS_ADDRESS
  for name in $(env | sed -n "s|^\([A-Za-z_][A-Za-z0-9_]*\)=.*$THEIR_RUNTIME/.*|\1|p"); do
    case "$name" in HOME | PATH | TMPDIR | MURDOCK_*) ;; *) unset "$name" ;; esac
  done
  # Left to choose, the screen reader's service takes dbus-broker, which starts its parts through the person's systemd.
  export ATSPI_DBUS_IMPLEMENTATION=dbus-daemon
  export XDG_RUNTIME_DIR="$1" DBUS_SESSION_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS:-unix:path=$1/bus}"
}

# The bus of a window with no bus yet, and BUS_PID. The screen reader's is the one service it starts: no portal, no
# keyring. Without one the window runs as well, and nothing reads its accessibility tree.
start_bus() {
  BUS_PID=
  [ "$DBUS_SESSION_BUS_ADDRESS" = "unix:path=$XDG_RUNTIME_DIR/bus" ] && command -v dbus-daemon >/dev/null || return 0
  mkdir -p "$XDG_RUNTIME_DIR/services"
  cp /usr/share/dbus-1/services/org.a11y.Bus.service "$XDG_RUNTIME_DIR/services/" 2>/dev/null || true
  cat >"$XDG_RUNTIME_DIR/bus.conf" <<CONF
<busconfig>
  <type>session</type>
  <listen>unix:path=$XDG_RUNTIME_DIR/bus</listen>
  <servicedir>$XDG_RUNTIME_DIR/services</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
CONF
  # It answers once it listens.
  BUS_PID="$(dbus-daemon --config-file="$XDG_RUNTIME_DIR/bus.conf" --fork --print-pid 2>/dev/null)" || BUS_PID=
}
