#!/usr/bin/env python3
"""Run a command that may not reach the network, and fail if it tried.

    scripts/no-network.py COMMAND…

The command runs in a network of its own (Linux namespaces, no root needed) with only this machine
in it. Every address there leads back here, where a name server and the usual ports listen: what is
asked for is written down with the process that asked, and refused. A test that shrugs a failed
request off still fails the run. Servers the tests start on 127.0.0.1 work as ever, and so do the
names kept for examples (`.invalid`, `.test`, `.example`, `localhost`).

macOS has no such thing: there the command just runs, and says so. On Linux a machine that refuses
is an error, unless MURDOCK_NETWORK_OPEN=1 says to run anyway.
"""

import os
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading

INNER = "--in-its-own-network"
PORTS = [22, 80, 443, 9418]
RESERVED = {"invalid", "test", "example", "localhost"}
# Where glibc would ask the machine's own resolver over a socket file, past any namespace.
RESOLVERS = ["/run/systemd/resolve", "/run/avahi-daemon", "/run/nscd"]
UNSHARE = ["unshare", "--map-current-user", "--net", "--mount", "--keep-caps"]


def outer(command):
    os.environ["MURDOCK_UNDER_TEST"] = "1"
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"):  # what it shows goes to an Xvfb of its own
        os.environ.pop(name, None)
    tools = all(shutil.which(t) for t in ["unshare", "setpriv", "ip", "mount"])
    if not tools or subprocess.run([*UNSHARE, "ip", "link", "set", "lo", "up"], capture_output=True).returncode:
        why = "no-network: cannot make a network of its own here"
        if sys.platform == "linux" and os.environ.get("MURDOCK_NETWORK_OPEN") != "1":
            sys.exit(f"{why} (it needs unshare, setpriv, ip, mount and unprivileged user namespaces;"
                     " on Ubuntu: sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0)."
                     " MURDOCK_NETWORK_OPEN=1 runs the tests unguarded.")
        print(f"{why}; running unguarded", file=sys.stderr)
        os.execvp(command[0], command)
    os.execvp("unshare", [*UNSHARE, sys.executable, os.path.abspath(__file__), INNER, *command])


def settle():
    run = lambda *a: subprocess.run(a, check=True)
    run("ip", "link", "set", "lo", "up")
    run("ip", "route", "add", "local", "default", "dev", "lo")
    subprocess.run(["ip", "-6", "route", "add", "local", "default", "dev", "lo"], capture_output=True)
    with tempfile.NamedTemporaryFile("w", delete=False) as f:
        f.write("nameserver 127.0.0.1\noptions timeout:1 attempts:1\n")
    os.chmod(f.name, 0o644)
    for d in filter(os.path.isdir, RESOLVERS):
        run("mount", "-t", "tmpfs", "none", d)
    conf = os.path.realpath("/etc/resolv.conf")
    if not os.path.exists(conf):
        os.makedirs(os.path.dirname(conf), exist_ok=True)
        open(conf, "w").close()
    run("mount", "--bind", f.name, conf)
    # ssh will not read a configuration whose owner is nobody in here, and stops before it asks for a host.
    if os.path.exists("/etc/ssh/ssh_config"):
        with tempfile.NamedTemporaryFile(delete=False) as empty:
            os.chmod(empty.name, 0o644)
        run("mount", "--bind", empty.name, "/etc/ssh/ssh_config")
        os.unlink(empty.name)
    os.unlink(f.name)


def who(proto, port):
    inode = None
    for table in (proto, proto + "6"):
        for line in open(f"/proc/net/{table}").readlines()[1:]:
            at = line.split()
            if int(at[1].rsplit(":", 1)[1], 16) == port and at[9] != "0":
                inode = at[9]
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            holds = any(
                os.readlink(f"/proc/{pid}/fd/{fd}") == f"socket:[{inode}]" for fd in os.listdir(f"/proc/{pid}/fd")
            )
        except OSError:
            continue
        if holds:
            return lineage(int(pid))
    return "a process that is gone"


def lineage(pid):
    out = []
    while pid > 1 and pid != os.getpid() and len(out) < 5:
        try:
            words = open(f"/proc/{pid}/cmdline").read().split("\0")[:-1]
            # A test's thread is named after it.
            threads = {open(f"/proc/{pid}/task/{t}/comm").read().strip() for t in os.listdir(f"/proc/{pid}/task")}
            named = sorted(t for t in threads if "::" in t)
            out.append(" ".join(words)[:200] + (f" [running {', '.join(named)}]" if named else ""))
            pid = int(open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()[1])
        except OSError:
            break
    return "\n      from ".join(out) or "a process that is gone"


tried = {}


def note(what, proto, port):
    if what not in tried:
        tried[what] = who(proto, port)
        print(f"\nno-network: {what} was asked for by\n      {tried[what]}\n", file=sys.stderr, flush=True)


def question(packet):
    labels, at = [], 12
    while packet[at]:
        labels.append(packet[at + 1 : at + 1 + packet[at]].decode("ascii", "replace"))
        at += 1 + packet[at]
    return ".".join(labels), at + 5


def names(server):
    while True:
        packet, asker = server.recvfrom(4096)
        try:
            name, end = question(packet)
        except IndexError:
            continue
        if "." in name and name.rsplit(".", 1)[1].lower() not in RESERVED:
            note(name, "udp", asker[1])
        server.sendto(packet[:2] + struct.pack(">HHHHH", 0x8183, 1, 0, 0, 0) + packet[12:end], asker)


def port(server):
    while True:
        conn, asker = server.accept()
        to = conn.getsockname()
        if not to[0].startswith("127."):
            note(f"{to[0]}:{to[1]}", "tcp", asker[1])
        conn.close()


def inner(command):
    settle()
    dns = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    dns.bind(("127.0.0.1", 53))
    threading.Thread(target=names, args=(dns,), daemon=True).start()
    for p in PORTS:
        s = socket.create_server(("", p), backlog=64)
        threading.Thread(target=port, args=(s,), daemon=True).start()
    code = subprocess.run(["setpriv", "--ambient-caps=-all", "--inh-caps=-all", *command]).returncode
    if tried:
        print("no-network: the network was asked for, which no test may do:", file=sys.stderr)
        for what, asker in tried.items():
            print(f"  {what}\n      {asker}", file=sys.stderr)
        sys.exit(code or 1)
    sys.exit(code if code >= 0 else 128 - code)


if __name__ == "__main__":
    args = sys.argv[1:]
    if not args:
        sys.exit(__doc__)
    inner(args[1:]) if args[0] == INNER else outer(args)
