import os
import re
import shutil
import socket
import struct
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
OWN = "scripts/own-display.sh"
GUARD = REPO / "scripts/guard"


def stubs(folder, **programs):
    """A folder of stand-in programs, each printing its text, to put on PATH before the real ones."""
    for name, text in programs.items():
        (folder / name).write_text(f"#!/bin/sh\nprintf '%s' '{text}'\n")
        (folder / name).chmod(0o755)
    return str(folder)


UNSHARE = ["unshare", "--map-current-user", "--net"]
APART = shutil.which("unshare") and not subprocess.run([*UNSHARE, "true"], capture_output=True).returncode
# `Xvfb :N` or `Xvfb -displayfd` in a shell, `"Xvfb"` as a program to run elsewhere; asking whether it is
# installed starts nothing.
STARTS = re.compile(r"\bXvfb\s+[\"':$-]|[(\[,]\s*[\"']Xvfb[\"']")
ASKS = re.compile(r"which\([\"']Xvfb|need Xvfb ")


class OwnDisplay(unittest.TestCase):
    def test_only_start_xvfb_starts_an_xvfb(self):
        # Xvfb left to pick its own number takes :0, the desktop's, and its exit deletes :0's files.
        files = subprocess.run(["git", "ls-files"], cwd=REPO, capture_output=True, text=True, check=True).stdout
        found = []
        for name in files.splitlines():
            path = REPO / name
            if name in (OWN, "scripts/test_own_display.py") or path.suffix == ".md" or not path.is_file():
                continue
            try:
                text = path.read_text()
            except (UnicodeDecodeError, OSError):
                continue
            for n, line in enumerate(text.splitlines(), 1):
                if STARTS.search(line) and not ASKS.search(line):
                    found.append(f"{name}:{n}: {line.strip()}")
        self.assertTrue(STARTS.search((REPO / OWN).read_text()), "the pattern no longer sees a start")
        self.assertEqual(found, [], f"start the display with start_xvfb ({OWN}), which keeps off the person's screen")

    def test_the_persons_screen_is_taken_away(self):
        # No Xvfb listens, whatever servers this machine runs now.
        with tempfile.TemporaryDirectory() as t:
            path = stubs(Path(t), ss="") + os.pathsep + os.environ["PATH"]
            said = subprocess.run(
                ["sh", "-c", f'. ./{OWN}; keep_off_their_screen; echo "${{DISPLAY-}}|${{WAYLAND_DISPLAY-}}|${{WAYLAND_SOCKET-}}"'],
                cwd=REPO,
                env={"PATH": path, "DISPLAY": ":0", "WAYLAND_DISPLAY": "wayland-1", "WAYLAND_SOCKET": "3"},
                capture_output=True,
                text=True,
                check=True,
            ).stdout
        self.assertEqual(said.strip(), "||")

    def test_the_guard_lets_an_x_server_start_only_on_a_free_number_given(self):
        # Hyprland's second socket for :0 is X0_, which still listens when X0 is gone.
        listening = "u_str LISTEN 0 1 /tmp/.X11-unix/X0_ 1 * 0\nu_str LISTEN 0 1 @/tmp/.X11-unix/X7 2 * 0\n"
        for name in ("Xvfb", "Xwayland"):
            for args, said, code in [
                (["-displayfd", "3"], "give a display number", 2),
                ([":0", "-screen", "0", "8x8x24"], "listens on :0", 2),
                ([":7"], "listens on :7", 2),
                ([":91", "-displayfd", "3"], f"real {name} :91 -displayfd 3", 0),
            ]:
                with self.subTest(name=name, args=args), tempfile.TemporaryDirectory() as t:
                    real = Path(t) / "real"
                    real.mkdir()
                    # Another checkout's guard is on the PATH too.
                    other = Path(t) / "other/scripts/guard"
                    shutil.copytree(GUARD, other, symlinks=True)
                    path = os.pathsep.join([str(GUARD), str(other), stubs(Path(t), ss=listening), str(real), os.environ["PATH"]])
                    (real / name).write_text(f'#!/bin/sh\necho "real {name} $*"\n')
                    (real / name).chmod(0o755)
                    run = subprocess.run([name, *args], env={"PATH": path}, capture_output=True, text=True, timeout=20)
                    self.assertEqual(run.returncode, code, run.stderr)
                    self.assertIn(said, run.stdout + run.stderr)

    @unittest.skipUnless(shutil.which("Xvfb") and APART, "needs Xvfb and unshare")
    def test_two_that_cannot_see_each_other_never_share_a_number(self):
        # Each in a network of its own, as the checks start them: there only the file of a socket says it is taken.
        script = f'. ./{OWN}; start_xvfb 8x8x24; echo "$DISPLAY"; read -r _; kill "$XVFB_PID"; wait'
        servers = [subprocess.Popen([*UNSHARE, "sh", "-c", script], cwd=REPO, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) for _ in range(6)]
        for server in servers:
            self.addCleanup(server.communicate, "\n")
        numbers = [server.stdout.readline().strip() for server in servers]
        self.assertEqual(len(set(numbers) - {""}), len(servers), numbers)

    @unittest.skipUnless(shutil.which("Xvfb"), "needs Xvfb")
    def test_a_client_that_leaves_cuts_off_nobody_who_is_just_connecting(self):
        script = f'. ./{OWN}; start_xvfb 8x8x24; echo "${{DISPLAY#:}}"; read -r _; kill "$XVFB_PID"; wait'
        server = subprocess.Popen(["sh", "-c", script], cwd=REPO, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.addCleanup(server.communicate, "\n")
        at = f"/tmp/.X11-unix/X{server.stdout.readline().strip()}"

        def connect():
            client = socket.socket(socket.AF_UNIX)
            self.addCleanup(client.close)
            client.settimeout(20)
            client.connect(at)
            return client

        def is_let_in(client):
            client.sendall(struct.pack("<BxHHHHxx", ord("l"), 11, 0, 0, 0))
            self.assertEqual(client.recv(1), b"\1")

        slow, quick = connect(), connect()
        is_let_in(quick)
        quick.close()
        # The server shows nothing when it has seen that one go, and it starts over within milliseconds of it.
        time.sleep(0.5)
        is_let_in(slow)


if __name__ == "__main__":
    unittest.main()
