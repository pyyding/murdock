import os
import re
import shutil
import subprocess
import tempfile
import threading
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
OWN = REPO / "scripts/own-process.sh"
# They signal a process an earlier call started, whose number they read from a file.
REMEMBER = ["scripts/headless.sh", "scripts/demo.sh", ".claude/skills/verify-murdock/scripts/vm"]

linux = unittest.skipUnless(os.path.isdir("/proc/self"), "headless.sh is for Linux")


def sh(script, *args, **env):
    return subprocess.run(["sh", "-c", script, "sh", *map(str, args)], env=os.environ | env, capture_output=True, text=True, timeout=30)


class OwnProcess(unittest.TestCase):
    def sleeper(self):
        child = subprocess.Popen(["sleep", "60"])
        self.addCleanup(lambda: (child.kill(), child.wait()))
        return child

    def started(self, pid):
        return sh(f'. "{OWN}"; started_at "$1"', pid).stdout.strip()

    def end(self, pid, started):
        return sh(f'set -e; . "{OWN}"; end_ours TERM "$1" "$2"', pid, started)

    def test_a_process_is_told_by_when_it_began(self):
        mine = self.sleeper()
        started = self.started(mine.pid)
        threading.Thread(target=mine.wait).start()
        told = self.end(mine.pid, started)
        self.assertEqual((told.returncode, told.stderr), (0, ""))
        self.assertEqual(mine.wait(5), -15)
        self.assertEqual(self.started(mine.pid), "")

    def test_a_stranger_with_the_remembered_number_is_left_alone(self):
        stranger = self.sleeper()
        for started in (self.started(os.getpid()), self.started(stranger.pid).split("@")[0] + "@another-boot", ""):
            told = self.end(stranger.pid, started)
            self.assertEqual((told.returncode, told.stderr), (0, ""))
        for pid in ("", "0", "-1", "junk"):
            self.assertEqual(self.started(pid), "")
            self.assertEqual(self.end(pid, "").returncode, 0)
        self.assertIsNone(stranger.poll())

    def one_that_will_not_end(self):
        one = subprocess.Popen(["sh", "-c", "trap '' TERM; echo; exec sleep 60"], stdout=subprocess.PIPE)
        self.addCleanup(lambda: (one.kill(), one.wait(), one.stdout.close()))
        one.stdout.readline()
        return one

    def test_one_that_will_not_end_is_said(self):
        one = self.one_that_will_not_end()
        told = sh(f'. "{OWN}"; seq() {{ echo 1; }}; end_ours TERM "$1" "$2"', one.pid, self.started(one.pid))
        self.assertNotEqual(told.returncode, 0)
        self.assertIn("still runs", told.stderr)

    def test_an_ended_process_nobody_has_waited_for_has_ended(self):
        child = subprocess.Popen(["true"])
        os.waitid(os.P_PID, child.pid, os.WEXITED | os.WNOWAIT)
        self.assertEqual(self.started(child.pid), "")
        child.wait()

    def headless(self, command, at, state):
        (Path(at, "murdock-t-headless.env")).write_text(state)
        run = sh(f'"$1" {command}', REPO / "scripts/headless.sh", XDG_RUNTIME_DIR=at, MURDOCK_INSTANCE="t", HOME=at,
                 MURDOCK_HEADLESS_BIN="/bin/false")
        return run, Path(at, "murdock-t-headless.env")

    @linux
    def test_down_leaves_a_stranger_alone(self):
        stranger = self.sleeper()
        state = "DISPLAY=:9999\n" + "".join(f"{n}_PID={stranger.pid}\n{n}_STARTED=1@gone\n" for n in ("XVFB", "APP", "REC"))
        with tempfile.TemporaryDirectory() as at:
            down, kept = self.headless("down", at, state)
            self.assertEqual((down.returncode, down.stdout), (0, "down\n"), down.stderr)
            self.assertFalse(kept.exists())
        self.assertIsNone(stranger.poll())

    def vm(self, at):
        """A copy of the vm in a checkout of its own, with the run `r` made: the script, its evidence, its worlds."""
        shutil.copytree(REPO / "scripts", Path(at, "scripts"))
        vm = Path(at, ".claude/skills/verify-murdock/scripts/vm")
        vm.parent.mkdir(parents=True)
        shutil.copy(REPO / ".claude/skills/verify-murdock/scripts/vm", vm)
        subprocess.run(["git", "init", "-q", at], check=True)
        evidence, root = Path(at, "target/verify-murdock/r"), Path(at, "verify-murdock-r")
        evidence.mkdir(parents=True)
        (root / "runtime").mkdir(parents=True)
        (evidence.parent / "current").write_text("r\n")
        (evidence / "root").write_text(f"{root}\n")
        return vm, evidence, root

    @linux
    def test_the_vm_drives_the_build_it_is_given(self):
        with tempfile.TemporaryDirectory() as at:
            at = os.path.realpath(at)
            vm, evidence, root = self.vm(at)
            (root / "world/code/billing-api").mkdir(parents=True)
            (root / "world/.made-by-sandbox").touch()
            for name in ("launched", "now"):
                Path(at, name).write_text(f"#!/bin/sh\necho {name} $MURDOCK_HEADLESS_BIN\n")
                Path(at, name).chmod(0o755)
            (evidence / "bin").write_text(f"{at}/launched\n")
            for given, name in ((os.path.relpath(f"{at}/now"), "now"), ("", "launched")):
                run = sh('"$1" cli said -- version', vm, MURDOCK_HEADLESS_BIN=given)
                self.assertEqual(run.stdout, f"{name} {at}/{name}\n", run.stderr)
            run = sh('"$1" cli said -- version', vm, MURDOCK_HEADLESS_BIN=f"{at}/gone")
            self.assertIn("is no program", run.stderr)
            self.assertNotEqual(run.returncode, 0)

    @linux
    def test_two_checkouts_with_a_run_of_one_name_each_have_their_own_world(self):
        with tempfile.TemporaryDirectory() as at:
            worlds = {}
            for name in ("one", "two"):
                Path(at, name).mkdir()
                vm, evidence, _ = self.vm(Path(at, name))
                shutil.rmtree(evidence.parent)
                stand_in = '#!/bin/sh\nmkdir -p "$1/code/billing-api" && : >"$1/.made-by-sandbox"\n'
                Path(at, name, "scripts/docs-world.sh").write_text(stand_in)
                run = sh('"$1" launch after', vm, MURDOCK_HEADLESS_BIN="/bin/true", VERIFY_MURDOCK_TMP=f"{at}/worlds")
                self.assertEqual(run.returncode, 0, run.stderr)
                worlds[name] = vm, Path((evidence.parent / "after/root").read_text().strip())
            (vm, one), (_, two) = worlds.values()
            self.assertNotEqual(one, two)
            run = sh('"$1" cleanup', vm)
            self.assertEqual((run.returncode, one.exists(), two.exists()), (0, False, True), run.stderr)

    @linux
    def test_cleanup_keeps_a_world_something_still_runs_in(self):
        one, window = self.one_that_will_not_end(), self.one_that_will_not_end()
        with tempfile.TemporaryDirectory() as at:
            vm, evidence, root = self.vm(at)
            # It is waited for once, not a hundred times.
            Path(at, "seq").write_text("#!/bin/sh\necho 1\n")
            Path(at, "seq").chmod(0o755)
            shown = f"XVFB_PID={window.pid}\nXVFB_STARTED={self.started(window.pid)}\n"
            pids, state = evidence / ".pids", root / "runtime/murdock-verify-r-headless.env"
            for left, named in ((pids, f"{one.pid} {self.started(one.pid)}\n"), (state, f"DISPLAY=:9997\n{shown}APP_PID=\nREC_PID=\n")):
                left.write_text(named)
                run = sh('"$1" cleanup', vm, PATH=f"{at}:{os.environ['PATH']}")
                self.assertNotEqual(run.returncode, 0, run.stdout)
                self.assertIn("not cleaned up", run.stderr)
                self.assertEqual(left.read_text().split(), named.split())
                self.assertTrue(root.is_dir())
                left.unlink()
        self.assertIsNone(one.poll())
        self.assertIsNone(window.poll())

    def test_they_signal_through_end_ours_alone(self):
        bare = re.compile(r"\bkill\s+[-\"$]")
        for name in REMEMBER:
            found = [line.strip() for line in (REPO / name).read_text().splitlines() if bare.search(line)]
            # A window that never appeared is the same call's own child.
            found = [line for line in found if "its window never appeared" not in line and "kill -0 $!" not in line]
            self.assertEqual(found, [], f"{name}: signal a remembered process with end_ours")


if __name__ == "__main__":
    unittest.main()
