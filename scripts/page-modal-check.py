#!/usr/bin/env -S python3 -I
"""What the app does with a page program that fails, one way at a time: the app itself, in a made-up home
on the fake host, on a display of its own, with a stand-in for crates/page-inline that this script plays.

  - a card that does not draw: the page shows, drawn on the processor, and the next one is not given the card;
  - a program that crashes with the card, and a card that stops or a crash later: the same, by itself;
  - a program that says the card failed when it was given none is ended, and not started again;
  - an engine that ends, refuses or says nothing before it works: a window of its own;
  - the same after it works: never a window, since by then it may be the page's doing;
  - "Load remote content" in the window too;
  - `artifact setup`, which Settings says too, knows a system that shows a page inside from one that does not;
  - no program for a page gets the app's environment;
  - the page's tile gets its picture from the same program, which is given no network for it.

  scripts/page-modal-check.py FOLDER     with the three programs of one build in it

With PAGE_INLINE_TEST_USR, a `usr` with WPE WebKit in it, also the real program: a graphics card whose
frames cannot be opened, where there is a card, and a WPE WebKit that ends as it is loaded.
"""

import json
import mmap
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
CANARY = "PAGE_CHECK_TOKEN"
BRANCH = "pay-412-usage-rate-limits"
GREEN, RED = (0, 160, 0), (200, 0, 0)
# A window too narrow for the panel, so the artifact fills it: "Load remote content", in the line over the page
# while that runs in a window of its own, and a place in the page.
SIZE, REMOTE, IN_PAGE = "1200x900", (858, 94), (600, 600)


def stand_in(at):
    """The page program as the app starts it. What it does is in the file `mode`."""
    mode, args = (at / "mode").read_text(), sys.argv[1:]
    with (at / "starts").open("a") as starts:
        starts.write(json.dumps({"args": args, "env": sorted(os.environ)}) + "\n")
    if mode.startswith("real"):
        # A door of the real one, opened here and not in the app.
        name, _, value = mode.removeprefix("real ").partition("=")
        os.execve(at / "real-page-inline", [str(at / "real-page-inline"), *args], {**os.environ, name: value})
    card, memory = "--card" in args, mmap.mmap(3, 8192 * 4320 * 4)

    def say(what):
        print(json.dumps(what), flush=True)

    def draw(colour, first=None):
        w, h = [round(size[side] * size["scale"]) for side in "wh"]
        memory[: w * h * 4] = bytes([*reversed(colour), 255]) * (w * h)
        memory[:4] = bytes([*reversed(first or colour), 255])
        say({"Frame": {"w": w, "h": h, "changed": {"x": 0, "y": 0, "w": w, "h": h}, "input": 0}})

    size, waits = json.loads(sys.stdin.readline())["size"], False
    if mode == "dies":
        sys.exit(139)
    if mode == "refuses":
        say({"Refused": "made up: no display"})
        sys.exit(2)
    if mode in ("card fails", "lies about a card") and card:
        say({"NoCard": "made up"})
        sys.exit(2)
    if mode == "crashes with the card" and card:
        os.kill(os.getpid(), signal.SIGKILL)
    say({"Ready": "a stand-in"})
    if mode == "refuses late":
        say({"Refused": "made up: too late"})
        sys.exit(2)
    if mode == "lies about a card":
        say({"NoCard": "made up: it had none"})
        sys.exit(2)
    # A page all of one colour gives no picture.
    draw(GREEN, RED) if mode == "a tile" else draw(RED if card else GREEN)
    for line in sys.stdin:
        asked = json.loads(line)
        if isinstance(asked, dict) and "Size" in asked and asked["Size"] != size:
            size = asked["Size"]
            waits = True
        if asked == "Took" and mode == "card is lost" and card:
            say({"NoCard": "made up: it stopped"})
            sys.exit(2)
        if asked == "Took" and mode == "crashes late with the card" and card:
            os.kill(os.getpid(), signal.SIGKILL)
        if asked == "Took" and waits:
            waits = False
            draw(GREEN)


class App:
    def __init__(self, at, built):
        self.at, self.log_read = at, 0
        for name in ("murdock", "murdock-page"):
            shutil.copy2(built / name, at / name)
        shutil.copy2(built / "murdock-page-inline", at / "real-page-inline")
        program = at / "murdock-page-inline"
        program.write_text(f"#!/bin/sh\nexec {sys.executable} -I {Path(__file__).resolve()} --stand-in {at} \"$@\"\n")
        program.chmod(0o755)
        page = "<!doctype html><title>A page</title><body style='background: rgb(0, 160, 0)'><p>A page"
        seed = {"artifacts": [{"branch": BRANCH, "author": "carla-mendes", "name": "page.html", "body": page}]}
        (at / "seed.json").write_text(json.dumps(seed))
        run = {**os.environ, "MURDOCK_BIN": str(at / "murdock"), "MURDOCK_FAKE_SEED": str(at / "seed.json")}
        for name in ("PAGE_INLINE_TEST_USR", "DISPLAY", "WAYLAND_DISPLAY"):
            run.pop(name, None)
        said = subprocess.run([HERE / "scripts/sandbox.sh", at / "home"], env=run, capture_output=True, text=True)
        if said.returncode:
            bad(f"no made-up home: {said.stderr}")
        made = dict(line.removeprefix("export ").split("=", 1) for line in said.stdout.splitlines())
        self.env = {
            **run,
            **made,
            "MURDOCK_INSTANCE": "page-modal",
            "MURDOCK_HEADLESS_BIN": str(at / "murdock"),
            "MURDOCK_HEADLESS_SIZE": SIZE,
            "MURDOCK_HEADLESS_SCALE": "1",
            CANARY: "a person's token",
        }
        config = Path(made["HOME"]) / ".config/murdock/config.toml"
        # Only there does the made-up host keep artifacts itself.
        text = config.read_text().replace('provider = "bitbucket"', 'provider = "github"')
        config.write_text(text)
        self.repo = Path(made["MURDOCK_HEADLESS_CWD"])
        subprocess.run(["git", "checkout", "-q", BRANCH], cwd=self.repo, env=self.env, check=True)
        self.cache = Path(made["XDG_CACHE_HOME"]) / "murdock"
        self.log = Path(made["XDG_DATA_HOME"]) / "murdock/murdock-page-modal-headless.log"

    def headless(self, *args):
        ran = subprocess.run([HERE / "scripts/headless.sh", *args], env=self.env, capture_output=True, text=True)
        if ran.returncode:
            bad(f"{' '.join(args)}: {ran.stdout}{ran.stderr}")
        return ran.stdout

    def mode(self, mode):
        (self.at / "mode").write_text(mode)
        (self.at / "starts").write_text("")
        self.log_read = len(self.log.read_text()) if self.log.exists() else 0

    def starts(self):
        return [json.loads(line) for line in (self.at / "starts").read_text().splitlines()]

    def open(self):
        """The pull request with the page on it, by a link."""
        self.headless("up")
        self.link("")
        self.says("link's change is on screen")
        self.says("artifacts #1")

    def link(self, to):
        env = {**self.env, "MURDOCK_INSTANCE": "page-modal-headless"}
        env.update(line.removeprefix("export ").split("=", 1) for line in self.headless("env").splitlines())
        link = f"murdock://diff{self.repo}{to}"
        subprocess.run([self.at / "murdock", link], env=env, check=True, capture_output=True, timeout=60)

    def setup(self, says):
        """What the command finds on the same display, and that no window opens for it."""
        env = {**self.env, **dict(l.removeprefix("export ").split("=", 1) for l in self.headless("env").splitlines())}
        ran = subprocess.run([self.at / "murdock", "artifact", "setup"], env=env, capture_output=True, text=True, timeout=60)
        if not ran.stdout.startswith(f"HTML artifacts {says}."):
            bad(f"artifact setup, {(self.at / 'mode').read_text()}: {ran.stdout}{ran.stderr}")

    def has_its_picture(self, within=30):
        """The tile's page was drawn, cut off, and kept."""
        until = time.time() + within
        while time.time() < until:
            if len([*self.cache.glob("**/pages/*.png")]) == 1:
                starts = self.starts()
                if len(starts) != 1 or "--remote" in starts[0]["args"] or CANARY in starts[0]["env"]:
                    bad(f"the tile's page was started {starts}")
                return
            time.sleep(0.1)
        bad(f"the page's tile has no picture, started {self.starts()}")

    def anew(self):
        """The app, closed and opened again: until then it remembers that the card failed."""
        self.headless("down")
        self.log.unlink(missing_ok=True)
        self.log_read = 0
        self.open()

    def given(self, *cards):
        """Whether each program started since the last `mode` was given the card."""
        if [("--card" in s["args"]) for s in self.starts()] != [*cards]:
            bad(f"{(self.at / 'mode').read_text()}: started {self.starts()}")

    def show(self):
        """The page, filling the window. The artifact comes a moment after what the log says, so it is asked for until
        it is there."""
        for _ in range(8):
            self.link("#artifact=page.html")
            until = time.time() + 5
            while time.time() < until:
                if self.starts():
                    return
                time.sleep(0.05)
        bad("a link to the artifact starts no page program")

    def click(self, at):
        self.headless("x", "mousemove", *map(str, at), "click", "1")

    def press(self, button, within=30):
        """Click a button once it is drawn. It comes after what it waits for shows elsewhere: the page's
        window is on the display before the app has heard that it runs, and a click in between lands on nothing."""
        until = time.time() + within
        while time.time() < until:
            words = self.pixels(button, 40, 12)
            if words and max(words) - min(words) > 60:
                return self.click(button)
            time.sleep(0.2)
        bad(f"there is no button at {button}: {self.keep_shot()}")

    def has_window(self, there=True, within=60):
        """Wait for the page's window of its own, or until it is gone."""
        until = time.time() + within
        while time.time() < until:
            find = [HERE / "scripts/headless.sh", "x", "search", "--onlyvisible", "--name", "page.html"]
            if (subprocess.run(find, env=self.env, capture_output=True).returncode == 0) == there:
                return
            time.sleep(0.2)
        bad(f"the page has {'no' if there else 'still a'} window of its own")

    def keeps_its_environment(self):
        """The programs of a page and WebKit's own have none of what the person exported."""
        seen = set()
        for at in Path("/proc").glob("[0-9]*"):
            try:
                name, env = (at / "comm").read_text().strip(), (at / "environ").read_bytes()
            except OSError:
                continue
            if str(self.at).encode() in env and name.startswith(("murdock-page", "WebKit", "bwrap")):
                seen.add(name)
                if CANARY.encode() in env:
                    bad(f"{name} of the page's window has the app's environment")
        if not any(name.startswith("WebKit") for name in seen):
            bad(f"no process of the page's window was found to look at, only {seen}")

    def says(self, word, within=60):
        """Wait for `word` in what the app logs after the last `mode`."""
        until = time.time() + within
        while time.time() < until:
            new = self.log.read_text()[self.log_read :] if self.log.exists() else ""
            if word in new:
                return new
            time.sleep(0.1)
        bad(f"the app did not log {word!r}:\n{new}")

    def pixels(self, middle, w, h):
        """What the window shows now around `middle`, as red, green and blue in turn."""
        shot = self.at / "shot.png"
        self.headless("shot", str(shot))
        cut = ["-vf", f"crop={w}:{h}:{middle[0] - w // 2}:{middle[1] - h // 2},format=rgb24", "-f", "rawvideo", "-"]
        return tuple(subprocess.run(["ffmpeg", "-v", "error", "-i", shot, *cut], capture_output=True).stdout)

    def keep_shot(self):
        kept = Path(tempfile.gettempdir()) / "page-modal-check.png"
        shutil.copy(self.at / "shot.png", kept)
        return kept

    def shows(self, colour, within=30):
        """Wait for `colour` in the page."""
        until = time.time() + within
        while time.time() < until:
            got = self.pixels(IN_PAGE, 1, 1)
            if len(got) == 3 and all(abs(a - b) < 12 for a, b in zip(got, colour)):
                return
            time.sleep(0.2)
        bad(f"the window shows {got} and not {colour}: {self.keep_shot()}")

    def close(self):
        self.headless("x", "key", "Escape")
        self.has_window(False)


def bad(why):
    print(f"FAILED: {why}")
    sys.exit(1)


WINDOW = "gets a window of its own"


def check(app):
    app.mode("a tile")
    app.open()
    app.has_its_picture()
    app.mode("card fails")
    app.show()
    app.says("on the processor, as the graphics card does not draw it")
    app.shows(GREEN)
    app.given(True, False)
    if any(CANARY in s["env"] or "HOME" in s["env"] for s in app.starts()):
        bad(f"the page program has the app's environment: {app.starts()}")
    app.close()
    app.mode("card fails")
    app.show()
    app.shows(GREEN)
    app.given(False)
    app.close()

    for mode in ("crashes with the card", "card is lost", "crashes late with the card"):
        app.anew()
        app.mode(mode)
        app.show()
        app.says("artifact pages are drawn on the processor until the app closes")
        app.shows(GREEN)
        app.given(True, False)
        app.close()

    app.mode("lies about a card")
    app.show()
    app.says("artifact page stopped: ")
    time.sleep(1)
    app.given(False)
    app.close()

    for mode in ("dies", "refuses"):
        app.mode(mode)
        app.show()
        app.says(WINDOW)
        app.has_window()
        app.keeps_its_environment()
        app.mode(mode)
        # Off the button: with no window manager the page's window lies over the app's.
        app.headless("x", "search", "--onlyvisible", "--name", "page.html", "windowmove", "0", "300")
        app.press(REMOTE)
        app.says("artifact page runs, remote true")
        app.has_window()
        app.keeps_its_environment()
        app.close()
        app.setup("open in a window of their own")

    app.mode("refuses late")
    app.setup("open inside the app")
    app.mode("refuses late")
    app.show()
    if WINDOW in app.says("artifact page stopped: made up: too late"):
        bad("a failure after the engine worked opened a window")
    app.close()
    return "a tile's picture, a card that fails, crashes or is lost, an engine that never works and one that fails later"


def check_real(app, usr):
    said = []
    if any(Path("/dev/dri").glob("renderD*")):
        (app.at / "usr").symlink_to(usr)
        app.anew()
        app.mode("real PAGE_INLINE_TEST_NO_IMPORT=1")
        app.show()
        app.says("on the processor, as the graphics card does not draw it: WPE WebKit")
        app.shows(GREEN)
        app.close()
        said.append("a real card whose frames cannot be opened")
    cc = shutil.which("cc")
    if cc:
        lib = app.at / "ends/lib"
        lib.mkdir(parents=True)
        code = "#include <unistd.h>\n__attribute__((constructor)) static void boom(void) { _exit(139); }"
        out = lib / "libWPEWebKit-2.0.so.1"
        subprocess.run([cc, "-shared", "-fPIC", "-xc", "-", "-o", out], input=code.encode(), check=True)
        app.mode(f"real PAGE_INLINE_TEST_USR={app.at / 'ends'}")
        app.show()
        app.says(WINDOW)
        app.has_window()
        app.close()
        said.append("a WPE WebKit that ends as it is loaded")
    return said


def main(built):
    usr = os.environ.get("PAGE_INLINE_TEST_USR")
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))  # a check that is stopped takes its window down too
    with tempfile.TemporaryDirectory() as at:
        app = App(Path(at), Path(built).resolve())
        try:
            if usr:
                # Handed on by the app to the program, as everything a check opens is.
                app.env["PAGE_INLINE_TEST_USR"] = usr
            said = [check(app), *(check_real(app, usr) if usr else [])]
        finally:
            subprocess.run([HERE / "scripts/headless.sh", "down"], env=app.env, capture_output=True)
    print(f"page modal check: {'; '.join(said)}")


if sys.argv[1:2] == ["--stand-in"]:
    where = Path(sys.argv[2])
    del sys.argv[1:3]
    stand_in(where)
elif len(sys.argv) == 2:
    main(sys.argv[1])
else:
    sys.exit(__doc__)
