"""What one script writes, another finds: the names two scripts have to agree on."""

import io
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
# Answers each command release-smoke.sh tries with what it looks for there.
PROGRAM = """#!/bin/sh
git -C "$MADE_UP" rev-parse --short=7 HEAD
echo '"commands" src/lib.rs:a:h1 good day rust keyword greet feature'
"""


def program(at, text):
    at.parent.mkdir(parents=True, exist_ok=True)
    at.write_text(text)
    at.chmod(0o755)


class NamesFound(unittest.TestCase):
    def setUp(self):
        made = tempfile.TemporaryDirectory()
        self.addCleanup(made.cleanup)
        self.tmp = Path(made.name).resolve()
        keep = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "MURDOCK_", "XDG_"))}
        self.env = keep | {"HOME": str(self.tmp / "home"), "GIT_CONFIG_GLOBAL": str(self.tmp / "gitconfig"), "GIT_CONFIG_SYSTEM": "/dev/null"}
        (self.tmp / "home").mkdir()
        self.repo = self.tmp / "made-up"
        (self.repo / "scripts").mkdir(parents=True)
        for script in (REPO / "scripts").glob("*.sh"):
            shutil.copy(script, self.repo / "scripts")
        self.run_in(self.repo, "git", "init", "-q", "-b", "main")
        self.run_in(self.repo, "git", "add", "-A")
        self.run_in(self.repo, "git", "-c", "user.name=a", "-c", "user.email=a@localhost", "commit", "-qm", "Start")

    def run_in(self, at, *command, **env):
        return subprocess.run(command, cwd=at, env=self.env | env, capture_output=True, text=True)

    def test_a_mac_release_says_at_once_that_cmake_is_missing(self):
        tools = self.tmp / "tools"
        for tool in ("sh", "bash", "git", "sed", "date", "dirname", "env"):
            tools.mkdir(exist_ok=True)
            (tools / tool).symlink_to(shutil.which(tool))
        program(tools / "uname", "#!/bin/sh\necho Darwin\n")
        shutil.copy(REPO / "Cargo.toml", self.repo)
        shutil.copytree(REPO / "release", self.repo / "release")
        told = self.run_in(self.repo, "scripts/release-macos.sh", "--unsigned", PATH=str(tools))
        self.assertEqual((told.returncode, told.stderr.strip()), (1, "error: the build needs cmake: brew install cmake"))

    def test_the_smoke_test_of_a_mac_release_runs_the_program_in_the_bundle(self):
        makes = re.search(r'^lipo -create \$BINS -output "\$APP/(.*)"$', (REPO / "scripts/release-macos.sh").read_text(), re.M)[1]
        archive = self.tmp / "murdock-1-macos.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            entry = tarfile.TarInfo(f"Murdock.app/{makes}")
            entry.size, entry.mode = len(PROGRAM), 0o755
            tar.addfile(entry, io.BytesIO(PROGRAM.encode()))
        # A Mac has no `timeout`.
        tools = self.tmp / "tools"
        for folder in reversed(os.environ["PATH"].split(os.pathsep)):
            for tool in Path(folder).glob("*") if Path(folder).is_dir() else ():
                if tool.name not in ("timeout", "uname"):
                    tools.mkdir(exist_ok=True)
                    (tools / tool.name).unlink(missing_ok=True)
                    (tools / tool.name).symlink_to(tool)
        program(tools / "uname", "#!/bin/sh\necho Darwin\n")
        left = self.tmp / "out/Murdock.app/Contents/MacOS/left-from-before"
        program(left, "")
        ran = self.run_in(self.repo, "scripts/release-smoke.sh", str(self.tmp / "out"), str(archive), PATH=str(tools), MADE_UP=str(self.repo))
        self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)
        self.assertRegex(ran.stdout, r"ok +murdock history")
        self.assertFalse(left.exists(), "the last run's bundle is mixed into this one")

    def test_the_timeline_reads_the_log_the_flow_bench_keeps(self):
        self.assertIn('KEPT="$FLOW_LOG"', (REPO / "scripts/flow-bench.sh").read_text())
        tree = self.tmp / "work.tree"
        self.run_in(self.repo, "git", "worktree", "add", "-q", str(tree))
        for at, name in (self.repo, "main"), (tree, "work-tree"):
            log = at / f"target/flowbench/murdock-{name}-flowbench.log"
            log.parent.mkdir(parents=True)
            log.write_text("2026-01-01 10:00:00.0 INFO step start step=open x\n")
            ran = self.run_in(at, "scripts/flow-timeline.sh")
            self.assertIn("== open", ran.stdout, f"{name}: {ran.stderr}")
        ran = self.run_in(log.parent, "../../scripts/flow-timeline.sh", log.name)
        self.assertIn("== open", ran.stdout, "a log named from where it is run")

    def test_the_drawing_driver_is_found_whatever_processor_is_in_its_name(self):
        # Mesa installs lvp_icd.json on some systems and lvp_icd.x86_64.json on others.
        files = [f for f in (REPO / "scripts").iterdir() if f.is_file() and f != Path(__file__).resolve()]
        self.assertEqual([f.name for f in files if "lvp_icd.json" in f.read_text(errors="ignore")], [], "look for lvp_icd*.json")


if __name__ == "__main__":
    unittest.main()
