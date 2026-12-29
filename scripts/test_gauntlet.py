import contextlib
import io
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

from by_path import load

gauntlet = load("../skills/murdock-reach/gauntlet.py")

LISTED = """[1]  -  strong  route GET /a  (api.ts:1)
[2]  -  strong  route GET /a  (api.ts:9)
[3]  -  strong  route GET /b  (api.ts:12)
[4]  -  strong  route GET /c  (api.ts:20)
"""


class Gauntlet(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(self.tmp.name)
        self.round = Path(self.tmp.name) / "run" / "round-0"
        self.round.mkdir(parents=True)
        self.a = SimpleNamespace(run=str(self.round.parent), round=0, bin="murdock", dry_run=False)

    def test_a_verdict_is_for_the_door_of_its_number(self):
        (self.round / "abc.label").write_text(LISTED)
        (self.round / "critic.md").write_text("```verdicts\nabc 3 real it is\n```\n")
        ran = []

        def run(cmd, **_):
            ran.append(cmd)
            return SimpleNamespace(returncode=0, stdout=LISTED, stderr="")

        with mock.patch.object(gauntlet.subprocess, "run", run), contextlib.redirect_stdout(io.StringIO()):
            gauntlet.apply(self.a)
        self.assertEqual(ran[-1], ["murdock", "reach", "label", "mark", "abc", "--", "3", "real", "it is"])

    def test_the_team_s_verdicts_count_under_this_clone_s(self):
        def git(*args):
            cmd = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args]
            return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.strip()

        git("init", "-q")
        git("commit", "-q", "--allow-empty", "-m", "one")
        git("commit", "-q", "--allow-empty", "-m", "two")
        old, new = git("rev-parse", "HEAD^"), git("rev-parse", "HEAD")
        (self.round / "commits").write_text(f"{old}\n{new}\n")
        doors = [{"label": name, "path": "api.ts"} for name in ("a", "b")]
        labels = lambda **real: "".join(
            f'[[door]]\nlabel = "{name}"\npath = "api.ts"\nreal = {str(is_real).lower()}\n' for name, is_real in real.items())
        team, own = Path(".murdock/reach/labels"), Path(".git/murdock/reach/labels")
        for folder in (team, own):
            folder.mkdir(parents=True)
        for commit in (old, new):
            (self.round / f"{commit[:12]}.json").write_text(json.dumps({"doors": doors}))
            (team / f"{commit[:12]}.toml").write_text(labels(a=True, b=True))
        (own / f"{new[:12]}.toml").write_text(labels(b=False))
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            gauntlet.score(self.a)
        self.assertIn("recall     3/3", said.getvalue())
        self.assertIn("precision  3/4", said.getvalue())


if __name__ == "__main__":
    unittest.main()
