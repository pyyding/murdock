#!/usr/bin/env -S python3 -I
"""The program that draws a page inside the window (crates/page-inline) against the hostile page of
scripts/page-check.sh, with no display at all. This script plays the app.

  - as every page starts, cut off: nothing it tries reaches a TCP and a UDP listener on this machine,
    and its processes see no network interface but the loopback;
  - its processes have no home, no runtime folder, no environment of the person's (bubblewrap's own
    process included, which the page's can read), no device, no open file of the app's, and cannot see
    what this machine and its network cards are called; with --card also the same with the graphics card,
    and its nodes alone;
  - it is drawn dark in a dark window and light in a light one, with no white before, and follows a change in place;
  - when the app is gone it all ends, also when the program inside hangs;
  - a page that takes too much memory is ended with the reason, also in a loop without an end and also when
    many processes that nobody waits for have a little each; what they share counts once;
  - with --remote, as a control: the same page does reach the listener, so the probe works;
  - without WPE WebKit it says so and ends, and with one that crashes it ends without `Ready`: either
    way the app opens a window instead.

  scripts/page-inline-check.py PROGRAM [--card]

A debug build of the program also takes PAGE_INLINE_TEST_USR=FOLDER, a `usr` with WPE WebKit in it laid
over the system's. Where there is none either way, only the last two points are checked, the first of them with a stand-in
that needs bubblewrap 0.11; Ubuntu 24.04 has 0.9, and there it says that it skipped it.
"""

import json
import mmap
import os
import select
import signal
import socket
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
BYTES = 8192 * 4320 * 4
WIDE = "default-src * data: blob: 'unsafe-inline' 'unsafe-eval'"
MARK = "page-inline-check-mark"
hits, pages = [], []


def listen():
    tcp = socket.socket()
    tcp.bind(("127.0.0.1", 0))
    tcp.listen(64)
    udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    udp.bind(tcp.getsockname())

    def serve(c):
        c.settimeout(2)
        try:
            hits.append(c.recv(4096).split(b"\r\n", 1)[0].decode("latin1") or "a connection, nothing asked")
            c.sendall(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
        except OSError:
            hits.append("a connection, nothing asked")
        c.close()

    def accept():
        while True:
            threading.Thread(target=serve, args=(tcp.accept()[0],), daemon=True).start()

    def hear():
        while True:
            udp.recvfrom(4096)
            hits.append("a UDP packet (WebRTC)")

    for each in (accept, hear):
        threading.Thread(target=each, daemon=True).start()
    return tcp.getsockname()[1]


class Page:
    """One run of the program, as the app runs it: what it said, and how many frames it drew."""

    def __init__(self, html, *args, dark=False, **env):
        memory = os.memfd_create("frames", os.MFD_ALLOW_SEALING)
        os.ftruncate(memory, BYTES)
        self.pixels = mmap.mmap(memory, BYTES)
        # A file of the app's that the program must not hand on, at a number far from the others.
        mine = os.open("/dev/null", os.O_RDONLY)
        os.dup2(mine, 77)
        self.said, self.frames, self.changed = [], 0, threading.Condition()
        self.colours = []
        self.run = subprocess.Popen(
            [PROGRAM, *args],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            env={k: v for k, v in {**os.environ, "MARK": MARK, **env}.items() if v is not None},
            pass_fds=(3, 77),
            preexec_fn=lambda: os.dup2(memory, 3),
        )
        pages.append(self)
        size = {"w": 900, "h": 700, "scale": 1.0}
        self.ask({"scheme": "check-artifact", "policy": WIDE, "html": html, "size": size, "dark": dark})
        self.left = False
        self.reads = threading.Thread(target=self.read, daemon=True)
        self.reads.start()

    def ask(self, what):
        try:
            self.run.stdin.write(json.dumps(what).encode() + b"\n")
            self.run.stdin.flush()
        except BrokenPipeError:
            pass

    def lines(self):
        out, kept = self.run.stdout.fileno(), b""
        while not self.left:
            if select.select([out], [], [], 0.1)[0]:
                got = os.read(out, 1 << 16)
                if not got:
                    return
                *whole, kept = (kept + got).split(b"\n")
                yield from whole

    def leave(self):
        """What a killed app leaves: the ends of its pipes closed, and no word."""
        self.left = True
        self.reads.join()
        self.run.stdin.close()
        self.run.stdout.close()

    def read(self):
        for said in map(json.loads, self.lines()):
            with self.changed:
                if isinstance(said, dict) and "Frame" in said:
                    w, h = said["Frame"]["w"], said["Frame"]["h"]
                    middle = (h // 2 * w + w // 2) * 4
                    colour = self.pixels[middle : middle + 3][::-1].hex()
                    self.colours += [colour] if self.colours[-1:] != [colour] else []
                    self.frames += 1
                    self.ask("Took")
                else:
                    self.said.append(said)
                self.changed.notify_all()
        with self.changed:
            self.said.append("over")
            self.changed.notify_all()

    def says(self, word, within=60):
        found = lambda: next((s for s in self.said if s == word or isinstance(s, dict) and word in s), None)
        with self.changed:
            self.changed.wait_for(lambda: found() or "over" in self.said, within)
        return found()

    def drew(self, within=60):
        with self.changed:
            return self.changed.wait_for(lambda: self.frames or "over" in self.said, within) and self.frames

    def turns(self, colour, within=10):
        """Whether its middle has this colour, now or soon."""
        with self.changed:
            return self.changed.wait_for(lambda: self.colours[-1:] == [colour], within)

    def inside(self):
        """Every process below the program the app started: its name, its id, and whether it is inside the
        first sandbox and not one of bubblewrap's own."""
        out, todo, entered = [], [(self.run.pid, False)], False
        while todo:
            pid, entered = todo.pop()
            name = (Path("/proc") / str(pid) / "comm").read_text().strip()
            if pid != self.run.pid:
                out.append((name, pid, entered and name != "bwrap"))
            for task in (Path("/proc") / str(pid) / "task").iterdir():
                kids = (task / "children").read_text().split()
                todo += [(int(k), entered or name == "bwrap") for k in kids]
        return out

    def end(self):
        self.run.stdin.close()
        self.ends()

    def ends(self):
        try:
            self.run.wait(5)
        except subprocess.TimeoutExpired:
            bad("the program does not end with the app's side of its pipe")

    def kill(self):
        """Whatever this check found, nothing it started may stay."""
        if self.run.poll() is None:
            all_of_it = [self.held(pid) for _, pid, _ in self.inside()]
            self.run.kill()
            self.run.wait()
            for held in filter(None, all_of_it):
                tell(held, signal.SIGKILL)

    def held(self, pid):
        """A process of the page itself and not its number, which goes to another once it has ended."""
        try:
            held = os.pidfd_open(pid)
        except ProcessLookupError:
            return None
        # Asked again now that it is held: is it one of the page's?
        return held if any(each == pid for _, each, _ in self.inside()) else None


def tell(held, what):
    try:
        signal.pidfd_send_signal(held, what)
    except ProcessLookupError:
        pass


def bad(why):
    print(f"FAILED: {why}")
    for hit in hits[:20]:
        print(f"  {hit}")
    sys.exit(1)


def look(name, pid, nodes):
    """What one of the page's processes can see of the machine."""
    at = Path("/proc") / str(pid)
    nets = [l.split(":")[0].strip() for l in (at / "net/dev").read_text().splitlines()[2:]]
    if nets != ["lo"]:
        bad(f"{name} sees the network interfaces {nets}")
    root = at / "root"
    if list((root / "sys/class").glob("net/*")) + list((root / "etc").glob("hosts")):
        bad(f"{name} sees this machine's network cards or names")
    for gone in (Path.home(), Path(os.environ.get("XDG_RUNTIME_DIR", "/run/user")), Path("/tmp/.X11-unix"), HERE):
        if (root / gone.relative_to("/")).exists():
            bad(f"{name} sees {gone}")
    for mount in (at / "mountinfo").read_text().splitlines():
        mine, whole = mount.split(" - ")
        where, how = mine.split()[4:6]
        # What it can write to is its own: its devices, its processes and empty folders in memory.
        writes = "rw" in how.split(",") and "rw" in whole.split()[2].split(",")
        if writes and whole.split()[0] not in ("tmpfs", "devtmpfs", "devpts", "proc", "mqueue"):
            if where not in nodes and where not in ("/dev/null", "/dev/zero", "/dev/full", "/dev/random", "/dev/urandom", "/dev/tty"):
                bad(f"{name} may write to {where}: {mount}")
    for fd in (at / "fd").iterdir():
        try:
            to = os.readlink(fd)
        except OSError:
            continue
        device = to.startswith("/dev/") and to not in ("/dev/null", "/dev/zero", "/dev/random", "/dev/urandom")
        if device and not to.startswith("/dev/shm/") and to not in nodes:
            bad(f"{name} has {to} open")
        if fd.name == "77":
            bad(f"{name} was handed a file of the app's: {to}")


def no_environment(page):
    marked = lambda pid: MARK.encode() in Path(f"/proc/{pid}/environ").read_bytes()
    if not marked(page.run.pid):
        bad("the probe's own mark is not there to be missed")
    for who, pid, _ in page.inside():
        if marked(pid):
            bad(f"{who} has the app's environment")


def hostile(port):
    html = (HERE / "crates/page/check/hostile.html").read_text().replace("PORT", str(port))
    # Something to draw at the end: the page is still there after all it tried.
    return html + "<script>setTimeout(() => { document.body.style.background = 'green'; }, 2500);</script>"


def cut_off(name, port, *args, **env):
    page = Page(hostile(port), *args, **env)
    if not page.says("Ready") or not page.drew():
        bad(f"{name}: the page did not show: {page.said}")
    drawn = page.says("Ready")["Ready"]
    nodes = []
    if "--card" in args:
        nodes = [str(n) for n in Path("/dev/dri").glob("renderD*")] + [str(n) for n in Path("/dev").glob("nvidia*")]
    no_environment(page)
    for who, pid, inside in page.inside():
        if inside:
            look(f"{name}: {who}", pid, nodes)
    seen = {who for who, _, inside in page.inside() if inside}
    if not any("WebPro" in who for who in seen):
        bad(f"{name}: no web process was found to look at, only {seen}")
    before = page.frames
    time.sleep(3)
    if "over" in page.said or page.frames == before:
        bad(f"{name}: the page stopped after it showed: {page.said}")
    page.end()
    if hits:
        bad(f"{name}: cut off from the network, the page still reached this machine")
    return drawn, len(seen)


def looks(*args):
    """A page is told whether the window is dark, from its first frame on, and hears it change where it is read."""
    page = """<style>:root { color-scheme: light dark } body { margin: 0 } div { height: 1000px; background: #ddeeff }
      div + div { height: 3000px; background: #eeffdd }
      @media (prefers-color-scheme: dark) { div { background: #112233 } div + div { background: #223311 } }</style>
      <div></div><div></div>"""
    for dark, first, read, other in ((False, "ddeeff", "eeffdd", "223311"), (True, "112233", "223311", "eeffdd")):
        run = Page(page, *args, dark=dark)
        if not run.turns(first):
            bad(f"a page in a window with dark {dark} is drawn {run.colours}, {run.said}")
        white = [c for c in run.colours if dark and int(c[:2], 16) > 0x60]
        if white:
            bad(f"a dark page came with a flash: {run.colours}")
        run.ask({"Scroll": {"n": 1, "x": 9, "y": 9, "dx": 0, "dy": -1500, "wheel": True, "ended": False, "mods": 0}})
        if not run.turns(read):
            bad(f"the page does not scroll: {run.colours}")
        run.ask({"Dark": not dark})
        if not run.turns(other):
            bad(f"the page did not follow the window, or lost its place: {run.colours}")
        run.end()
    # One that names no colour is black on white, as its author saw it.
    run = Page("<p>hi", *args, dark=True)
    if not run.turns("ffffff"):
        bad(f"a page without dark colours was given some: {run.colours}")
    run.end()


def orphan(port):
    """The app is killed while the program inside stands still: nothing of the page may stay."""
    page = Page(hostile(port))
    if not page.drew():
        bad(f"the page did not show: {page.said}")
    all_of_it = [pid for _, pid, _ in page.inside()]
    tell(page.held(next(pid for who, pid, _ in page.inside() if who == "page")), signal.SIGSTOP)
    page.leave()
    for _ in range(100):
        if not any(Path(f"/proc/{pid}").exists() for pid in all_of_it):
            break
        time.sleep(0.1)
    else:
        bad("the app is gone and the page's processes stay")
    page.ends()


def loading(code, **env):
    """The program with a WPE WebKit that runs `code` as it is loaded, or None without a C compiler."""
    cc = shutil.which("cc")
    if not cc:
        return None
    with tempfile.TemporaryDirectory() as usr:
        made = Path(usr) / "lib/libWPEWebKit-2.0.so.1"
        made.parent.mkdir()
        head = "#include <stdlib.h>\n#include <string.h>\n#include <unistd.h>\n"
        code = f"{head}__attribute__((constructor)) static void loaded(void) {{ {code} }}"
        subprocess.run([cc, "-shared", "-fPIC", "-xc", "-", "-o", made], input=code.encode(), check=True)
        page = Page("<p>hi", PAGE_INLINE_TEST_USR=usr, **env)
        page.says("over", 2)
        return page


def stand_ins():
    """What needs no WPE WebKit: an engine that crashes, and how a tree of processes is measured."""
    if not shutil.which("bwrap"):
        bad("bubblewrap (bwrap), which keeps a page cut off, is not installed")
    if "--overlay-src" not in subprocess.run(["bwrap", "--help"], capture_output=True, text=True).stdout:
        return ["SKIPPED, as it needs bubblewrap 0.11: an engine that crashes, and a tree of processes over its memory"]
    # As it ends a crash would, but without a core dump, which a desktop tells the person about.
    page = loading("_exit(139);")
    if not page:
        return ["no C compiler"]
    if page.says("Ready", 0) or page.frames:
        bad("an engine that crashes said it works")
    page.end()
    low = {"PAGE_INLINE_TEST_MEMORY_MB": "300"}
    # Twelve with 40 MB each, whose parents are gone: 480 MB, and none has much.
    orphans = "if (!fork()) { if (!fork()) { memset(malloc(40 << 20), 1, 40 << 20); for (;;) pause(); } _exit(0); }"
    page = loading(f"for (int i = 0; i < 12; i++) {orphans} for (;;) pause();", **low)
    over = page.says("Refused", 10)
    if not over or "memory" not in over["Refused"]:
        bad(f"a page that forks was not ended over its memory: {page.said}")
    page.end()
    # Twelve that share 100 MB with their parent: 1300 MB by what each has, 100 in truth.
    page = loading("memset(malloc(100 << 20), 1, 100 << 20); for (int i = 0; i < 12 && fork(); i++); for (;;) pause();", **low)
    if page.said or len(page.inside()) < 12:
        bad(f"memory that twelve processes share was counted more than once: {page.said}")
    no_environment(page)
    page.leave()
    page.ends()
    return ["one that crashes never says it works", "a tree that forks is ended over its memory, and shared memory counts once"]


def main():
    port = listen()
    stood_in = "; ".join(stand_ins())
    none = Page(hostile(port), PAGE_INLINE_TEST_USR=None) if os.environ.get("PAGE_INLINE_TEST_USR") else None
    if none and not none.says("Missing"):
        bad(f"without WPE WebKit it said {none.said}")
    page = Page(hostile(port))
    page.says("Ready")
    missing = page.says("Missing", 0) or page.says("TooOld", 0)
    page.end()
    if missing:
        if page.frames or hits:
            bad("it says WPE WebKit is missing, and ran the page")
        print(f"page inline check: no WPE WebKit it can use here, and it says so ({missing}); "
              f"{stood_in}; the rest is skipped")
        return
    drawn, seen = cut_off("cut off", port)
    said = [f"drawn with {drawn}: 0 ways out of {seen} kinds of process", stood_in]
    looks()
    said.append("it has the window's look, and follows it")
    if "--card" in sys.argv:
        looks("--card")
        drawn, seen = cut_off("cut off, on the card", port, "--card")
        said.append(f"with {drawn}: 0 of {seen}")
        page = Page(hostile(port), "--card", PAGE_INLINE_TEST_NO_IMPORT="1")
        if not page.says("NoCard") or page.says("Ready", 0) or page.frames:
            bad(f"with a card that fails it said {page.said}")
        page.end()
        said.append("a card that fails is said")
    orphan(port)
    said.append("gone with the app, also when it hangs")
    # A loop without an end, which WebKit's own limit never sees. It takes 1.5 GB at most, whatever this finds.
    page = Page((HERE / "crates/page/check/hoards.html").read_text(), PAGE_INLINE_TEST_MEMORY_MB="700")
    over = page.says("Refused", 20)
    if not page.says("Ready", 0) or not over or "memory" not in over["Refused"]:
        bad(f"a page that takes memory without an end was not ended: {page.said}")
    page.end()
    said.append("a loop that takes memory is ended")
    page = Page(hostile(port), "--remote")
    page.says("Ready")
    time.sleep(3)
    page.end()
    if not hits:
        bad("with the network the page reached nothing either, so this check proves nothing")
    control = len(hits)
    # Behind a proxy a page that has the network goes through it. The other host is nowhere.
    proxy = {"https_proxy": f"http://127.0.0.1:{port}"}
    page = Page("<script src='https://nowhere.invalid/'></script>", "--remote", **proxy)
    page.says("Ready")
    for _ in range(50):
        if any("CONNECT nowhere.invalid" in hit for hit in hits):
            break
        time.sleep(0.1)
    else:
        bad("a page with the network does not go through the proxy")
    page.end()
    print(f"page inline check: {'; '.join(said)}; with --remote, {control} did, through a proxy where there is one")


PROGRAM = sys.argv[1] if len(sys.argv) > 1 else sys.exit(__doc__)
try:
    main()
finally:
    for each in pages:
        each.kill()
