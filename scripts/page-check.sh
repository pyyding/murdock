#!/usr/bin/env bash
# The page program (crates/page) against a hostile page, on a display of its own. The page tries
# every way out we know of (crates/page/check/hostile.html) towards a TCP and a UDP listener on this machine,
# under a policy that lets everything through, so only the program's own walls hold it:
#   - as every page starts, cut off: no connection may arrive, and the page's processes may see
#     no network interface but the loopback, and no service that looks names up for others is asked;
#   - with --remote, as a control: the same page does reach both, so the probe works;
#   - so it does in a made-up home, where the window has to find the display it may use;
#   - either way it has the process ids of the session, which input methods go by, and a page that takes
#     too much memory is ended.
#
#   scripts/page-check.sh PAGE_PROGRAM
#
# It never touches the person's own display: start_xvfb unsets WAYLAND_DISPLAY and gives an Xvfb of its own.
# All of it runs without a network and with a /run of its own, so no name it makes up is asked for outside.
set -euo pipefail
PROGRAM="${1:?usage: scripts/page-check.sh PAGE_PROGRAM}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
for need in Xvfb bwrap python3; do
  command -v "$need" >/dev/null || { echo "page check skipped (needs $need)"; exit 0; }
done
if [ -z "${PAGE_CHECK_WORK:-}" ]; then
  export PAGE_CHECK_WORK="$(mktemp -d)"
  mkdir -p "$PAGE_CHECK_WORK"/run/{systemd/resolve,nscd,avahi-daemon,dbus,user}
  mkdir -m 700 "$PAGE_CHECK_WORK/run/user/$(id -u)"
  printf 'passwd: files\nhosts: mdns_minimal resolve files dns\n' > "$PAGE_CHECK_WORK/nsswitch.conf"
  printf 'nameserver 127.0.0.1\noptions timeout:1 attempts:1\n' > "$PAGE_CHECK_WORK/resolv.conf"
  walls=(--dev-bind / / --bind "$PAGE_CHECK_WORK/run" /run
    --ro-bind "$PAGE_CHECK_WORK/nsswitch.conf" "$(realpath /etc/nsswitch.conf)")
  # Without the file glibc asks 127.0.0.1 too. Where it is a link into /run, it goes into the /run of our own.
  resolv="$(realpath -m /etc/resolv.conf)"
  if [[ "$resolv" = /run/* ]]; then
    install -D "$PAGE_CHECK_WORK/resolv.conf" "$PAGE_CHECK_WORK$resolv"
  elif [ -e "$resolv" ]; then
    walls+=(--ro-bind "$PAGE_CHECK_WORK/resolv.conf" "$resolv")
  fi
  # Older GLibs (Ubuntu 24.04's) look no name up on a machine whose only address is the loopback's, so it has one
  # more, which leads nowhere. A page cut off has a network of its own without it.
  exec unshare --map-current-user --net --keep-caps bash -euc '
    ip link set lo up
    ip addr add 192.0.2.1/32 dev lo
    echo 53 > /proc/sys/net/ipv4/ip_unprivileged_port_start
    exec setpriv --ambient-caps=-all --inh-caps=-all "$@"' - \
    bwrap "${walls[@]}" --die-with-parent -- "$HERE/scripts/page-check.sh" "$@"
fi
WORK="$PAGE_CHECK_WORK"
[ -z "${PAGE_CHECK_KEEP:-}" ] || echo "kept in $WORK"
# All this script starts has the mark in its environment, and is ended by it (scripts/page-end.py).
export PAGE_CHECK_MARK="$WORK/"
finish() { "$HERE/scripts/page-end.py" "$WORK/"; [ -n "${PAGE_CHECK_KEEP:-}" ] || rm -rf "$WORK"; }
trap finish EXIT

. "$HERE/scripts/own-display.sh"
start_xvfb 1280x900x24
export GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1

python3 -I - "$WORK" <<'PY' &
import socket, struct, sys, threading, os
work = sys.argv[1]
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", 0)); s.listen(64)
log = open(os.path.join(work, "hits"), "a", buffering=1)
def serve(c):
    c.settimeout(2)
    try:
        first = c.recv(4096).split(b"\r\n", 1)[0].decode("latin1")
    except Exception:
        first = ""
    log.write((first or "a connection, nothing asked") + "\n")
    try:
        c.sendall(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
    except Exception:
        pass
    c.close()
# WebRTC's way out is UDP (STUN), on the same port number.
u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
u.bind(("127.0.0.1", s.getsockname()[1]))
def hear():
    while True:
        u.recvfrom(4096)
        log.write("a UDP packet (WebRTC)\n")
threading.Thread(target=hear, daemon=True).start()
# The services that look names up for others, by what asks them: glibc, nss-resolve, nss-mdns, and any of
# them through the system's bus. What is asked has the name in it.
asked = open(os.path.join(work, "asked"), "a", buffering=1)
# glibc asks nscd who a user or a group is too, on Ubuntu for every program, and no name on the network is in
# that. By the numbers of its nscd-client.h: GETPW*, GETGR*, GETFDPW, GETFDGR, INITGROUPS. All else counts.
USERS = {0, 1, 2, 3, 11, 12, 15}
def about_users(said):
    if len(said) < 12:
        return False
    _, kind, size = struct.unpack("=iii", said[:12])
    return kind in USERS and len(said) == 12 + size
def answer(who, s):
    while True:
        c, _ = s.accept()
        c.settimeout(2)
        try:
            said = c.recv(4096)
            if who != "nscd/socket" or not about_users(said):
                asked.write(f"{who}: {said!r}\n")
        except Exception:
            asked.write(f"{who}: a connection, nothing asked\n")
        c.close()
os.chdir(os.path.join(work, "run"))  # The path of a socket may not be long.
for who in ["nscd/socket", "systemd/resolve/io.systemd.Resolve", "avahi-daemon/socket", "dbus/system_bus_socket"]:
    n = socket.socket(socket.AF_UNIX)
    n.bind(who)
    n.listen(64)
    threading.Thread(target=answer, args=(who, n), daemon=True).start()
# And plain DNS, which is told that there is no such name.
dns = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
dns.bind(("127.0.0.1", 53))
def no_such_name():
    while True:
        said, who = dns.recvfrom(4096)
        labels, at = [], 12
        while at < len(said) and said[at]:
            labels.append(said[at + 1 : at + 1 + said[at]].decode("latin1"))
            at += 1 + said[at]
        asked.write(f"DNS: {'.'.join(labels)!r}\n")
        dns.sendto(said[:2] + struct.pack(">HHHHH", 0x8183, 1, 0, 0, 0) + said[12 : at + 5], who)
threading.Thread(target=no_such_name, daemon=True).start()
open(os.path.join(work, "port"), "w").write(str(s.getsockname()[1]))
while True:
    c, _ = s.accept()
    threading.Thread(target=serve, args=(c,), daemon=True).start()
PY
for _ in $(seq 50); do [ -s "$WORK/port" ] && break; sleep 0.1; done
PORT="$(cat "$WORK/port")"
: > "$WORK/hits"

# As Ubuntu's glibc asks nscd: who the user is does not count, and a name on the network does.
python3 -I - "$WORK/run/nscd/socket" <<'PY'
import socket, struct, sys
for kind, key in [(11, b"passwd"), (1, b"1001"), (13, b"hosts"), (14, b"planted.invalid")]:
    with socket.socket(socket.AF_UNIX) as s:
        s.connect(sys.argv[1])
        s.sendall(struct.pack("=iii", 2, kind, len(key) + 1) + key + b"\0")
        s.recv(1)  # It is written down once this is closed.
PY
if [ "$(grep -c . "$WORK/asked")" != 2 ] || ! grep -q hosts "$WORK/asked" || ! grep -q planted "$WORK/asked"; then
  echo "FAILED: of two names on the network and two users asked for, this check saw:"; sed 's/^/  /' "$WORK/asked"; exit 1
fi
: > "$WORK/asked"

page_line() {
  python3 -I -c 'import json, sys
html = open(sys.argv[1]).read().replace("PORT", sys.argv[2])
wide = "default-src * data: blob: '"'"'unsafe-inline'"'"' '"'"'unsafe-eval'"'"'"
print(json.dumps({"title": "Hostile", "scheme": "check-artifact", "policy": wide, "html": html, "dark": False}))' \
    "$HERE/crates/page/check/$1" "$PORT"
}

# One reading of the process table: a pgrep for every process took two seconds a page.
below() {
  ps -eo pid=,ppid= | awk -v top="$1" '
    function under(p,    n, kids, i) { n = split(of[p], kids, " "); for (i = 1; i <= n; i++) { print kids[i]; under(kids[i]) } }
    { of[$2] = of[$2] " " $1 }
    END { under(top) }'
}

# What of the page NAME still runs, by its mark: below a program that has ended is nothing.
stays() {
  local at
  for at in $(grep -ls "PAGE_CHECK_MARK=$WORK/$1" /proc/[0-9]*/environ); do
    case "$(cat "${at%environ}comm" 2>/dev/null)" in murdock-page | WebKit* | bwrap) echo "${at//[!0-9]/}" ;; esac
  done
}

name_asked() { grep -q 'leak-[0-9]*\.invalid' "$WORK/asked"; }

# Run the page with ARGS, wait for it to show and try everything, and say what its processes see.
run() {
  local name="$1"; shift
  mkfifo "$WORK/in-$name"
  # Started from a thread that ends once the page shows, as the app starts it: the page must
  # outlive that thread.
  PAGE_CHECK_MARK="$WORK/$name" python3 -I -c 'import subprocess, sys, threading, time
box = []
def start():
    box.append(subprocess.Popen(sys.argv[2:]))
    for _ in range(600):
        if "ready" in open(sys.argv[1]).read().split():
            break
        time.sleep(0.1)
t = threading.Thread(target=start)
t.start()
t.join()
sys.exit(box[0].wait())' "$WORK/out-$name" "$PROGRAM" "$@" < "$WORK/in-$name" > "$WORK/out-$name" 2> "$WORK/err-$name" &
  local pid=$!
  exec 5> "$WORK/in-$name"
  page_line hostile.html >&5
  # A minute: this checks the page's walls, not how soon a busy machine shows it.
  for _ in $(seq 600); do grep -q '^ready$\|^refused' "$WORK/out-$name" && break; sleep 0.1; done
  if ! grep -q '^ready$' "$WORK/out-$name"; then
    echo "$name: the page did not show: $(cat "$WORK/out-$name") $(tail -3 "$WORK/err-$name")"
    echo "its processes, and how busy the machine is:"
    ps -o pid,ppid,stat,wchan:32,etimes,comm -p "$pid" $(below "$pid") || true
    cat /proc/loadavg /proc/pressure/cpu 2>/dev/null || true
    exit 1
  fi
  # Three seconds to try everything. The control is over once one way out arrived and the name was asked for.
  for _ in $(seq 30); do [ "$name" = remote ] && [ -s "$WORK/hits" ] && name_asked && break; sleep 0.1; done
  if [ -z "$(below "$pid")" ]; then
    echo "$name: the page stopped after it showed: $(tail -3 "$WORK/err-$name")"
    exit 1
  fi
  : > "$WORK/nets-$name"
  # Every process the page runs in: all below bubblewrap. The program that started bubblewrap, and
  # bubblewrap itself, stay outside the walls it puts up.
  for b in $(below "$pid"); do
    [ "$(cat "/proc/$b/comm" 2>/dev/null)" = bwrap ] || continue
    for p in $(below "$b"); do
      [ "$(cat "/proc/$p/comm" 2>/dev/null)" != bwrap ] || continue
      awk -v p="$(cat "/proc/$p/comm")" 'NR>2 { sub(":", "", $1); print p, $1 }' "/proc/$p/net/dev" >> "$WORK/nets-$name"
    done
  done
  # The window's own program, the last of that name.
  local window
  window="$(for b in $(below "$pid"); do grep -l '^murdock-page$' "/proc/$b/comm" 2>/dev/null || true; done | tail -1)"
  if [ "$(awk '/^NSpid:/ { print NF - 1 }' "${window%comm}status")" != 1 ]; then
    echo "FAILED: $name: the window has a process list of its own, and input methods would not find it"; exit 1
  fi
  tr '\0' '\n' < "${window%comm}environ" > "$WORK/env-$name"
  grep '^hosts:' "${window%comm}root/etc/nsswitch.conf" > "$WORK/names-$name"
  ls "${window%comm}root/run" > "$WORK/run-$name"
  exec 5>&-
  for _ in $(seq 50); do [ -z "$(stays "$name")" ] && return; sleep 0.1; done
  "$HERE/scripts/page-end.py" "$WORK/$name"
}

run cut-off
cut_hits="$(wc -l < "$WORK/hits")"
if [ "$cut_hits" -ne 0 ]; then
  echo "FAILED: cut off from the network, the page still reached this machine:"; sed 's/^/  /' "$WORK/hits"; exit 1
fi
[ -s "$WORK/nets-cut-off" ] || { echo "FAILED: no page process was found to look at"; exit 1; }
if grep -v ' lo$' "$WORK/nets-cut-off"; then
  echo "FAILED: a page process sees a network interface besides the loopback"; exit 1
fi

if [ -s "$WORK/asked" ]; then
  echo "FAILED: cut off from the network, a service that looks names up was asked:"; sed 's/^/  /' "$WORK/asked"; exit 1
fi
if grep -qx 'nscd\|avahi-daemon\|dbus' "$WORK/run-cut-off"; then
  echo "FAILED: cut off from the network, the page can reach a service that looks names up"; exit 1
fi
if [ "$(cat "$WORK/names-cut-off")" != "hosts: files" ]; then
  echo "FAILED: cut off from the network, names are looked up by more than files: $(cat "$WORK/names-cut-off")"; exit 1
fi
# The desktop's proxy service gets each address over the session's bus, and is not there to be asked here.
if ! grep -qx 'GIO_USE_PROXY_RESOLVER=dummy' "$WORK/env-cut-off"; then
  echo "FAILED: cut off from the network, the desktop's proxy service can be asked the way to an address"; exit 1
fi

run remote --remote
mkdir "$WORK/home"
HOME="$WORK/home" run made-up-home --remote
remote_hits="$(wc -l < "$WORK/hits")"
if [ "$remote_hits" -eq 0 ]; then
  echo "FAILED: with the network the page reached nothing either, so this check proves nothing"; exit 1
fi
if ! name_asked; then
  echo "FAILED: with the network no name was looked up either, so this check proves nothing. What was asked:"
  sed 's/^/  /' "$WORK/asked"; exit 1
fi
if ! grep -qx nscd "$WORK/run-remote"; then
  echo "FAILED: with the network the page's own /run was not seen, so this check proves nothing"; exit 1
fi
# The app is gone while the page is in a loop without an end: all of it goes too. Without the program
# outside, WebKit's process of the page stayed for half a minute.
gone() {
  local name="$1"; shift
  mkfifo "$WORK/in-$name"
  PAGE_CHECK_MARK="$WORK/$name" "$PROGRAM" "$@" < "$WORK/in-$name" > "$WORK/out-$name" 2> "$WORK/err-$name" &
  exec 5> "$WORK/in-$name"
  page_line spins.html >&5
  for _ in $(seq 600); do grep -q '^ready$\|^refused' "$WORK/out-$name" && break; sleep 0.1; done
  sleep 1
  [ -n "$(stays "$name")" ] || { echo "FAILED: $name: the page did not show: $(cat "$WORK/out-$name")"; exit 1; }
  exec 5>&-
  for _ in $(seq 50); do [ -z "$(stays "$name")" ] && return; sleep 0.1; done
  echo "FAILED: $name: the app is gone and the page's processes stay"; exit 1
}
gone gone-cut-off
gone gone-remote --remote

# Ended over its memory, with the limit set low, and nothing of it stays.
over() {
  local name="$1" page="$2"; shift 2
  mkfifo "$WORK/in-$name"
  PAGE_CHECK_MARK="$WORK/$name" "$@" < "$WORK/in-$name" > "$WORK/out-$name" 2> "$WORK/err-$name" &
  exec 5> "$WORK/in-$name"
  page_line "$page" >&5
  for _ in $(seq 600); do grep -q '^refused' "$WORK/out-$name" && break; sleep 0.1; done
  exec 5>&-
  grep -q '^refused .*memory' "$WORK/out-$name" || { echo "FAILED: $name: it was not ended over its memory: $(cat "$WORK/out-$name")"; exit 1; }
  for _ in $(seq 50); do [ -z "$(stays "$name")" ] && return; sleep 0.1; done
  echo "FAILED: $name: ended over its memory, and its processes stay"; exit 1
}
# A loop without an end. The page takes 1.5 GB at most, whatever this finds.
export PAGE_INLINE_TEST_MEMORY_MB=700
over hoards-cut-off hoards.html "$PROGRAM"
over hoards-remote hoards.html "$PROGRAM" --remote
# Twelve processes of 40 MB each, whose parents are gone, and no page that does anything.
if command -v cc >/dev/null; then
  cc -shared -fPIC -xc - -o "$WORK/forks.so" <<'C'
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
__attribute__((constructor)) static void loaded(int n, char **args) {
  if (!strstr(args[0], "murdock-page") || strcmp(args[n - 1], "--inside")) return;
  for (int i = 0; i < 12; i++)
    if (!fork()) {
      if (!fork()) { memset(malloc(40 << 20), 1, 40 << 20); for (;;) pause(); }
      _exit(0);
    }
}
C
  PAGE_INLINE_TEST_MEMORY_MB=400
  over forks-cut-off hostile.html env LD_PRELOAD="$WORK/forks.so" "$PROGRAM"
  over forks-remote hostile.html env LD_PRELOAD="$WORK/forks.so" "$PROGRAM" --remote
fi

echo "page check: cut off, 0 of its ways out reached this machine and its $(wc -l < "$WORK/nets-cut-off") process interfaces are all lo, and no name was looked up; with --remote, $remote_hits did; over its memory it is ended, also when it forks"
