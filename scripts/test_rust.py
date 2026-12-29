"""Which Rust scripts/rust.sh names, with a made-up rustup that has the versions a test gives it."""

import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
RUSTUP = """#!/bin/sh
at="$(dirname "$0")/../rusts"
case "$1" in
  run)
    [ -d "$at/$2" ] || exit 1
    case "$3 $4" in
      "rustc -V") echo "rustc $(cat "$at/$2/version") (0 2026-01-01)" ;;
      "rustc --print") echo "$at/$2" ;;
      *) [ -e "$at/$2/$3" ] ;;
    esac ;;
  *) echo "$*" >>"$at/asked" ;;
esac
"""


class Rust(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.at = Path(temp.name)
        for folder in ("bin", "rusts", "scripts"):
            (self.at / folder).mkdir()
        shutil.copy2(REPO / "scripts/rust.sh", self.at / "scripts")
        (self.at / "rust-toolchain.toml").write_text('# not channel = "9.9.9"\n[toolchain]\nchannel = "1.50.0"\n')
        (self.at / "bin/rustup").write_text(RUSTUP)
        (self.at / "bin/rustup").chmod(0o755)

    def rust(self, name, version, without=None):
        at = self.at / "rusts" / name
        (at / "lib/rustlib/aarch64-apple-darwin").mkdir(parents=True)
        (at / "version").write_text(version)
        for tool in {"cargo-clippy", "rustfmt"} - {without}:
            (at / tool).touch()

    def named(self, in_use=None):
        env = {"PATH": f"{self.at / 'bin'}{os.pathsep}{os.environ['PATH']}"} | ({"RUSTUP_TOOLCHAIN": in_use} if in_use else {})
        said = subprocess.run([self.at / "scripts/rust.sh"], env=env, capture_output=True, text=True)
        self.assertEqual(said.returncode, 0, said.stderr)
        asked = self.at / "rusts/asked"
        return said.stdout.strip(), asked.read_text() if asked.exists() else None

    def test_one_of_that_version_is_taken_and_nothing_is_fetched(self):
        self.rust("stable", "1.50.0")
        self.assertEqual(self.named(), ("stable", None))
        self.rust("mine", "1.50.0")
        self.assertEqual(self.named("mine"), ("mine", None))

    def test_a_newer_stable_is_passed_over(self):
        self.rust("stable", "1.51.0")
        self.rust("1.50.0", "1.50.0")
        self.assertEqual(self.named("stable"), ("1.50.0", None))

    def test_one_that_is_missing_or_lacks_a_part_is_fetched_beside_the_others(self):
        self.rust("stable", "1.51.0")
        self.rust("1.50.0", "1.50.0", without="cargo-clippy")
        name, asked = self.named("stable")
        self.assertEqual(name, "1.50.0")
        self.assertRegex(asked, r"^toolchain install 1\.50\.0 .*\n$")

    def test_the_file_names_a_version_and_no_workflow_picks_its_own(self):
        self.assertRegex((REPO / "rust-toolchain.toml").read_text(), re.compile(r'^channel = "\d+\.\d+\.\d+"$', re.M))
        for file in (REPO / ".github/workflows").glob("*.yml"):
            self.assertNotIn("rustup", file.read_text(), f"{file.name}: ./scripts/rust.sh picks the Rust")
