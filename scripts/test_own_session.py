import contextlib
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

import test_guards

REPO = Path(__file__).resolve().parent.parent
THEIRS = f"/run/user/{os.getuid()}"
ASK = "dbus-send --session --print-reply=literal --dest=org.a11y.Bus /org/a11y/bus org.a11y.Bus.GetAddress"
# The service a screen reader reads a window's tree from, on the bus ASK names.
READ = "dbus-send --print-reply --bus=\"$reader\" --dest=org.a11y.atspi.Registry /org/a11y/atspi/accessible/root org.freedesktop.DBus.Peer.Ping"
PROGRAMS = {
    # The app: a window that asks for the screen reader's bus, as the real one does. Any command just works.
    "app": f'#!/bin/sh\n[ $# -eq 0 ] || exit 0\nenv >"$AT/app-env"\n{ASK} >"$AT/app-reader" 2>&1\ntouch "$AT/asked"\nexec sleep 300\n',
    # Its window is there at once, when it has asked.
    "xdotool": '#!/bin/sh\nwhile [ ! -e "$AT/asked" ]; do sleep 0.05; done\necho 1\n',
    # It is slow to start, and until it listens for the signal that ends it, that signal is lost: a shell starts what
    # runs behind it with the signal ignored.
    "ffmpeg": f"#!{sys.executable}\nimport signal, time\ntime.sleep(1)\nprint('said', flush=True)\n"
    "signal.signal(signal.SIGINT, lambda *_: exit())\nwhile True:\n    time.sleep(0.1)\n",
}


def has(*programs):
    return all(map(shutil.which, programs)) and Path("/usr/share/dbus-1/services/org.a11y.Bus.service").exists()


def walled():
    return has("bwrap") and not subprocess.run(["bwrap", "--dev-bind", "/", "/", "true"], capture_output=True).returncode


class Apart(unittest.TestCase):
    """What a test runs has a /tmp and X display numbers of its own. The machine's are shared: another checkout's run,
    on an older branch, swept a test's live runtime folder away."""

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.at = Path(temp.name).resolve()
        self.tmp = self.at / "tmp"
        (self.tmp / ".X11-unix").mkdir(parents=True)
        (self.tmp / ".X11-unix").chmod(0o1777)

    def wall(self, *more):
        # An X server also listens on an abstract socket, which is the network's and in no folder.
        wall = ["bwrap", "--dev-bind", "/", "/", "--bind", self.tmp, "/tmp", "--unshare-net", "--die-with-parent"]
        for seen in (self.at, REPO):
            if seen.is_relative_to("/tmp"):
                wall += ["--bind", seen, seen]
        return [*wall, *more, "--"]

    def seen_here(self, path):
        """Where a path under the wall's /tmp is on this side of it."""
        return self.tmp / Path(path).relative_to("/tmp")


@unittest.skipUnless(walled(), "needs bwrap, to put a made-up person's session in the real one's place")
class OwnSession(Apart):
    """A run sees a person's runtime folder where theirs is: made up, with a listener behind each socket."""

    def setUp(self):
        super().setUp()
        self.theirs, self.reached = self.at / "theirs", []
        for name in ("bus", "wayland-1", "at-spi/bus_0", "keyring/ssh"):
            self.listen(name)
        (self.at / "bin").mkdir()
        for name, text in PROGRAMS.items():
            (self.at / "bin" / name).write_text(text)
            (self.at / "bin" / name).chmod(0o755)
        (self.at / "home").mkdir()
        path = os.pathsep.join(p for p in os.environ["PATH"].split(os.pathsep) if not p.endswith("/scripts/guard"))
        app = str(self.at / "bin/app")
        self.env = {
            "AT": str(self.at), "PATH": f"{self.at / 'bin'}{os.pathsep}{path}", "HOME": str(self.at / "home"), "LANG": "C.UTF-8",
            "XDG_RUNTIME_DIR": THEIRS, "DBUS_SESSION_BUS_ADDRESS": f"unix:path={THEIRS}/bus", "WAYLAND_DISPLAY": "wayland-1",
            "AT_SPI_BUS_ADDRESS": f"unix:path={THEIRS}/at-spi/bus_0", "SSH_AUTH_SOCK": f"{THEIRS}/keyring/ssh",
            "MURDOCK_BIN": app, "MURDOCK_HEADLESS_BIN": app, "MURDOCK_INSTANCE": "session",
        }

    def listen(self, name):
        (self.theirs / name).parent.mkdir(parents=True, exist_ok=True)
        # By a short way in: the path of a socket may not be long.
        way = os.open((self.theirs / name).parent, os.O_PATH)
        self.addCleanup(os.close, way)
        one = socket.socket(socket.AF_UNIX)
        one.bind(f"/proc/self/fd/{way}/{Path(name).name}")
        one.listen()
        self.addCleanup(one.close)

        def hear():
            try:
                while True:
                    one.accept()[0].close()
                    self.reached.append(name)
            except OSError:
                pass

        self.addCleanup(lambda: one.shutdown(socket.SHUT_RDWR))
        threading.Thread(target=hear, daemon=True).start()

    def look(self):
        return sorted((str(p.relative_to(self.theirs)), p.lstat().st_ino) for p in self.theirs.rglob("*"))

    def run_sh(self, script, **env):
        wall = self.wall("--bind", self.theirs, THEIRS)
        ran = subprocess.run([*wall, "sh", "-euc", script], cwd=REPO, env={**self.env, **env}, capture_output=True, text=True, timeout=90)
        self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)
        return ran.stdout

    def untouched(self, script, **env):
        before = self.look()
        said = self.run_sh(script, **env)
        self.assertEqual(self.reached, [], "the run reached these services of the person's")
        self.assertEqual(self.look(), before, "the run changed the person's runtime folder")
        return said

    def left(self, runtime):
        """The processes of that runtime folder that still run, once they have had the time to end."""
        mine, end = f"XDG_RUNTIME_DIR={runtime}".encode(), time.monotonic() + 20
        while True:
            found = []
            for at in Path("/proc").glob("[0-9]*"):
                with contextlib.suppress(OSError):
                    if mine in (at / "environ").read_bytes().split(b"\0"):
                        found.append((at / "cmdline").read_bytes().replace(b"\0", b" ").decode())
            if not found or time.monotonic() > end:
                return found
            time.sleep(0.1)

    @unittest.skipUnless(has("dbus-run-session", "dbus-send"), "needs dbus and at-spi2-core")
    def test_the_wall_would_show_a_run_that_reaches_them(self):
        before = self.look()
        # What a check once did: a bus of its own, and the person's runtime folder.
        self.run_sh(f"unset AT_SPI_BUS_ADDRESS; dbus-run-session -- {ASK}")
        self.assertNotEqual(self.look(), before)

    @unittest.skipUnless(has("dbus-run-session", "dbus-send"), "needs dbus and at-spi2-core")
    def test_a_screen_readers_bus_in_a_sandbox_is_the_sandboxs(self):
        said = self.untouched(f"scripts/sandbox.sh $AT/w dbus-run-session -- {ASK}")
        self.assertIn(f"unix:path={os.readlink(self.at / 'w/.runtime')}/at-spi/", said)

    @unittest.skipUnless(shutil.which("Xvfb") and has("dbus-daemon", "dbus-send"), "needs Xvfb, dbus and at-spi2-core")
    def test_a_window_has_a_session_of_its_own_until_it_is_down(self):
        for home, up in {"a sandbox": "scripts/sandbox.sh $AT/w scripts/headless.sh", "another home": "scripts/headless.sh"}.items():
            with self.subTest(home):
                (self.at / "asked").unlink(missing_ok=True)
                said = self.untouched(
                    f"trap '{up} down >&2' EXIT; {up} up >&2; eval \"$({up} env)\"; echo $XDG_RUNTIME_DIR; "
                    f"reader=\"$({ASK} | tr -d ' ')\"; echo \"$reader\"; {READ} >&2"
                )
                runtime, reader, *_ = said.splitlines()
                self.assertTrue(runtime.startswith("/tmp/murdock-run."), said)
                self.assertIn(f"unix:path={runtime}/at-spi/", reader)
                self.assertEqual((self.at / "app-reader").read_text().split(), reader.split(), "the window's is the same one")
                self.assertNotIn(THEIRS, (self.at / "app-env").read_text())
                self.assertNotIn("WAYLAND", (self.at / "app-env").read_text())
                self.assertEqual(self.left(runtime), [], "what its bus started ends with it")

    @unittest.skipUnless(shutil.which("Xvfb"), "needs Xvfb")
    def test_a_display_lives_as_long_as_its_window(self):
        sh = (
            "H=scripts/headless.sh STATE=$XDG_RUNTIME_DIR/murdock-session-headless.env; trap '$H down >&2' EXIT; "
            "ended() { for _ in $(seq 100); do kill -0 $1 2>/dev/null || return 0; sleep 0.1; done; echo \"$2 is left\"; }; "
        )
        # Whoever runs a command for an agent ends all it started with it.
        outlives = "setsid sh -c \"$H up >&2; $H record $AT/a.mp4; kill -9 0\" || true; . $STATE; kill -0 $APP_PID $XVFB_PID $REC_PID; "
        for end in ("kill $APP_PID; ended $XVFB_PID display; ended ${BUS_PID:-x} bus; $H down", "$H down; ended $XVFB_PID display; ended ${BUS_PID:-x} bus"):
            with self.subTest(end):
                (self.at / "asked").unlink(missing_ok=True)
                said = self.run_sh(sh + outlives + end)
                self.assertEqual(said.splitlines(), [f"recording {self.at}/a.mp4", "down"])
        # One stopped halfway leaves nothing: its caller has no window to end.
        (self.at / "bin/xdotool").write_text("#!/bin/sh\n")
        half = "setsid $H up >&2 & UP=$!; until grep -q REC_STARTED $STATE 2>/dev/null; do sleep 0.02; done; . $STATE; kill -- -$UP; "
        self.assertEqual(self.run_sh(sh + half + "ended $APP_PID window; ended $XVFB_PID display; ended ${BUS_PID:-x} bus"), "")

    def test_a_recorder_lets_its_caller_go(self):
        # `| cat` ends only once nobody holds the pipe any more.
        said = self.run_sh(
            "H=scripts/headless.sh; trap '$H down' EXIT; $H up >&2; $H record $AT/a.mp4 2>&1 | cat; echo back; $H stop-record 2>&1"
        )
        self.assertEqual(said.splitlines(), [f"recording {self.at}/a.mp4", "back", "said", "down"])

    def test_the_folder_goes_with_its_link_and_a_socket_fits_in_it(self):
        own = f". {REPO}/scripts/own-session.sh; own_runtime"
        long = self.at / ("long" * 40)
        long.mkdir()
        first = self.run_sh(f"{own} $AT/{long.name}/r").strip()
        self.assertLess(len(f"{first}/murdock-{'i' * 64}.sock"), 107)
        self.assertEqual(self.run_sh(f"{own} $AT/{long.name}/r").strip(), first)
        # A copy of a sandbox is a run of its own.
        shutil.copytree(long, self.at / "copy", symlinks=True)
        self.assertNotEqual(self.run_sh(f"{own} $AT/copy/r").strip(), first)
        shutil.rmtree(long)
        other = self.run_sh(f"{own} $AT/other").strip()
        self.assertTrue(self.seen_here(first).exists(), "a run whose link this one cannot see may have just begun in it")
        an_hour_ago = time.time() - 3700
        os.utime(self.seen_here(first) / "of", (an_hour_ago, an_hour_ago))
        self.assertEqual(self.run_sh(f"{own} $AT/other").strip(), other)
        self.assertFalse(self.seen_here(first).exists())
        self.assertTrue(self.seen_here(other).exists())


class Everywhere(unittest.TestCase):
    # The one has a /run of its own, the other starts each program with an empty environment.
    APART = {"scripts/own-display.sh", "scripts/page-check.sh", "scripts/release-rehearse.sh"}

    def test_what_starts_a_display_starts_no_program_in_the_persons_session(self):
        starts = subprocess.run(["git", "grep", "-l", "^ *start_xvfb", "--", "scripts"], cwd=REPO, capture_output=True, text=True).stdout.split()
        self.assertIn("scripts/headless.sh", starts)
        bare = [name for name in starts if name not in self.APART and "keep_off_their_session" not in (REPO / name).read_text()]
        self.assertEqual(bare, [], "give the run a runtime folder of its own (scripts/own-session.sh)")

    def test_a_test_that_starts_a_window_or_a_sandbox_has_a_place_of_its_own(self):
        starts = re.compile(r'own_runtime|sandbox\.sh(?!", said)|headless\.sh"?,? "?up\b')
        found = []
        for p in (REPO / "scripts").glob("test_*.py"):
            text = p.read_text()
            for only_text in test_guards.Screen.PASSES:  # No command of these is run.
                text = text.replace(f'"{only_text}"', "")
            if starts.search(text):
                found.append(p)
        self.assertEqual([p.name for p in found], [Path(__file__).name], "put the test in a class like Apart, in this file")

    def test_what_takes_a_window_up_takes_it_down_when_it_is_stopped(self):
        # `up` leaves it in a session of its own, which the end of the caller's process group does not reach.
        ups = r'headless(\.sh)?"?,? "?up\b|headless\("up"'
        found = subprocess.run(["git", "grep", "-lE", ups, "--", "scripts", "evals"], cwd=REPO, capture_output=True, text=True).stdout.split()
        # The two are `up` itself, for a person or an agent who says `down`.
        callers = [n for n in found if n not in {"scripts/headless.sh", "scripts/demo.sh"} and not n.endswith(".md") and "/test_" not in n]
        self.assertIn("scripts/ui-smoke.sh", callers)
        self.assertIn("scripts/page-modal-check.py", callers)
        self.assertIn("evals/design/run.py", callers)
        left = [n for n in callers if not re.search(r"^ *(trap .* TERM|signal\.signal\(signal\.SIGTERM)", (REPO / n).read_text(), re.M)]
        self.assertEqual(left, [], "take the window down on TERM as well (scripts/ui-smoke.sh)")

    def test_the_guard_starts_a_bus_only_in_a_runtime_folder_of_its_own(self):
        guard = REPO / "scripts/guard"
        with tempfile.TemporaryDirectory() as t:
            real = Path(t, "dbus-run-session")
            real.write_text("#!/bin/sh\necho real $*\n")
            real.chmod(0o755)
            path = os.pathsep.join([str(guard), t, os.environ["PATH"]])
            for folder, said, code in ((None, "scripts/sandbox.sh", 2), (THEIRS, "scripts/sandbox.sh", 2), (t, "real -- true", 0)):
                if folder == THEIRS and not Path(THEIRS).is_dir():
                    continue
                env = {"PATH": path, **({"XDG_RUNTIME_DIR": folder} if folder else {})}
                ran = subprocess.run(["dbus-run-session", "--", "true"], env=env, capture_output=True, text=True)
                self.assertEqual(ran.returncode, code, ran.stderr)
                self.assertIn(said, ran.stdout + ran.stderr)


class Sandbox(Apart):
    def made(self, kind, at):
        env = {**os.environ, "TMPDIR": "/tmp", "MURDOCK_BIN": "/bin/true", "MURDOCK_SANDBOX": kind}
        look = 'pwd; cat .made-by-sandbox ../../.made-by-sandbox 2>/dev/null; git branch -a 2>/dev/null; cat "$MURDOCK_FAKE_SEED"'
        script = [REPO / "scripts/sandbox.sh", at, "sh", "-c", look + ' 2>/dev/null; cat "$HOME/.config/murdock/config.toml"']
        return subprocess.run([*(self.wall() if walled() else []), *script], env=env, capture_output=True, text=True)

    def test_a_home_can_start_empty(self):
        at = self.at
        (at / "way").symlink_to(at)
        none, no_prs = self.made("no-repository", at / "none"), self.made("no-prs", at / "way/no-prs")
        self.assertEqual(none.stdout.splitlines(), [str(at / "none"), "no-repository"], none.stderr)
        clone = at / "no-prs/code/billing-api"
        where, kind, *rest = no_prs.stdout.splitlines()
        self.assertEqual((where, kind), (str(clone), "no-prs"), no_prs.stderr)
        self.assertEqual([b.strip() for b in rest[:3]], ["* main", "remotes/origin/HEAD -> origin/main", "remotes/origin/main"])
        self.assertEqual(rest[3], '{"alone": true}')
        self.assertIn(f'path = "{clone}"', rest, "the real path, whatever way it was named")
        self.assertEqual(self.made("", at / "none").returncode, 0)
        self.assertIn("was made no-repository", self.made("no-prs", at / "none").stderr)


if __name__ == "__main__":
    unittest.main()
