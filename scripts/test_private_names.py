"""No name that has to stay private is written here: a company, a person, a workspace, a machine.

The names are in `.git/private-names`, one a line, in any case. Git never sends that file, and without it, as in CI,
nothing is looked for. What is found is told by its place and not said: a log can be public too."""

import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
# Set by a hook or a rebase, they lead git to another repository than the one it stands in.
ENV = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


def git(at, *args, fine=(0,)):
    ran = subprocess.run(["git", *args], cwd=at, env=ENV, capture_output=True, text=True, errors="replace")
    if ran.returncode not in fine:
        raise RuntimeError(ran.stderr)
    return ran.stdout


def listed(at):
    file = Path(at, git(at, "rev-parse", "--git-common-dir").strip(), "private-names")
    return [n for line in file.read_text().splitlines() if (n := line.strip())] if file.is_file() else []


def places(at, names):
    """Where any of `names` is, as a part of a word too: in a file's text or path, or in the message of a commit that
    `origin/main` lacks. A new file counts, an ignored one does not."""
    name = re.compile("|".join(map(re.escape, names)), re.I)
    each = [part for n in names for part in ("-e", n)]
    # 1 is git's word for nothing found.
    lines = git(at, "grep", "--untracked", "-IinzF", *each, fine=(0, 1)).split("\n")
    found = [":".join(line.split("\0")[:2]) for line in lines if "\0" in line]
    files = git(at, "ls-files", "-z", "--cached", "--others", "--exclude-standard").split("\0")
    found += [f"the path of {f}" for f in files if name.search(f)]
    # 128: there is no origin/main here.
    commits = git(at, "log", "-z", "--format=%h%n%B", "origin/main..HEAD", fine=(0, 128)).split("\0")
    found += [f"the message of {c.split()[0]}" for c in commits if name.search(c)]
    return [name.sub("***", f) for f in found]


class PrivateNames(unittest.TestCase):
    def test_no_private_name_is_in_a_file_or_a_message(self):
        names = listed(REPO)
        if not names:
            self.skipTest("no .git/private-names here")
        self.assertEqual(places(REPO, names), [], "a name from .git/private-names: write a made-up one")

    def test_a_name_is_found_wherever_it_is_and_not_said(self):
        with tempfile.TemporaryDirectory() as at:
            commit = ("-c", "user.name=a", "-c", "user.email=a@localhost", "commit", "-q", "--allow-empty", "-m")
            git(at, "init", "-q")
            self.assertEqual(listed(at), [])
            Path(at, ".git/private-names").write_text("\nzorblatt\n qux-1 \n")
            Path(at, ".gitignore").write_text("kept.txt\n")
            Path(at, "kept.txt").write_text("zorblatt\n")
            Path(at, "a.txt").write_text("fine\nhttps://host/ZorBlatt/x\n")
            Path(at, "my-zorblatts.txt").write_text("fine\n")
            Path(at, "fed.txt").write_bytes(b"a\x0czorblatt\r b\n")
            git(at, "add", "a.txt", ".gitignore")
            git(at, *commit, "For Zorblatt, which is there already")
            git(at, "update-ref", "refs/remotes/origin/main", "HEAD")
            Path(at, "new.txt").write_text("xQUX-12\n")
            texts = ["a.txt:2", "fed.txt:1", "new.txt:1", "the path of my-***s.txt"]
            self.assertEqual(sorted(places(at, listed(at))), texts)
            git(at, *commit, "Fix the list for Zorblatt")
            message = f"the message of {git(at, 'rev-parse', '--short', 'HEAD').strip()}"
            self.assertEqual(sorted(places(at, listed(at))), sorted([*texts, message]))


if __name__ == "__main__":
    unittest.main()
