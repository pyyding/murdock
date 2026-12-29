#!/usr/bin/env python3
"""Fetches every language of packs/catalog.toml from its real address into a made-up home, as an app without packs/inside
does, and colours a sample of each. Says what failed. By hand: it needs the network."""

import copy
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SAMPLES = [ROOT / "testdata/lang", ROOT / "testdata/lang/catalog"]


def cli():
    return re.search(r'macro_rules! cli.*?"(\w+)"', (ROOT / "crates/core/src/brand.rs").read_text(), re.S)[1]


def coloured(said):
    """What `highlight` says of each file: its language, its path, and of each line with a word in it whether that has a
    colour."""
    files, words = [], None
    for line in said.splitlines():
        if found := re.match(r" *\d+  (\S+) +(.+?)  — (?:\d+/\d+ lines coloured|no grammar|\d+ bytes)", line):
            files.append((found[1], found[2], []))
            words = None
        elif found := re.match(r" *\d+  (.*)", line):
            words = found[1]
        elif words is not None:
            if re.search(r"\w", words):
                files[-1][2].append(line.strip() != "— plain")
            words = None
    return files


class Home:
    """A made-up home with one repository in it, and the app's command line there. Nothing of the person's is in it:
    not their settings, their git, their screen or a token."""

    def __init__(self, folder):
        self.home = Path(folder).resolve()
        self.code = self.home / "code"
        self.code.mkdir()
        self.env = {
            "PATH": os.environ["PATH"],
            "HOME": str(self.home),
            "GIT_CONFIG_GLOBAL": str(self.home / ".gitconfig"),
            "GIT_TERMINAL_PROMPT": "0",
            f"{cli().upper()}_SECRETS": "file",
        }
        (self.home / ".gitconfig").write_text("[user]\n\tname = Lab\n\temail = lab@example.invalid\n")
        subprocess.run(["cargo", "build", "-q", "-p", cli()], cwd=ROOT, check=True)
        self.app = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "debug" / cli()

    def by_download(self):
        """As the app without packs/inside."""
        self.env[f"{cli().upper()}_PACKS_BY_DOWNLOAD"] = "1"
        return self

    def another(self, folder):
        """One more, with nothing in it."""
        other = copy.copy(self)
        other.home, other.code = Path(folder).resolve(), Path(folder).resolve() / "code"
        other.code.mkdir()
        other.env = self.env | {"HOME": str(other.home), "GIT_CONFIG_GLOBAL": str(other.home / ".gitconfig")}
        shutil.copy(self.home / ".gitconfig", other.home)
        return other

    def run(self, *args, check=False):
        done = subprocess.run(args, env=self.env, cwd=self.code, capture_output=True, text=True)
        if check and done.returncode:
            sys.exit(f"{' '.join(map(str, args))}: {done.stderr or done.stdout}")
        return done.stdout.strip()

    def commit(self, samples):
        (self.code / "samples").mkdir()
        for sample in samples:
            shutil.copy(sample, self.code / "samples")
        self.run("git", "init", "-q", check=True)
        self.empty = self.run("git", "commit-tree", "-m", "x", self.run("git", "write-tree"))
        self.run("git", "add", "-A", check=True)
        self.run("git", "commit", "-qm", "samples", check=True)

    def plain(self):
        """By language and file, what is wrong with the colours: a line with a word in it that has none. One in ten is let
        off, for what makers leave plain on purpose."""
        wrong = {}
        for lang, path, had in coloured(self.run(self.app, "highlight", f"{self.empty}..HEAD", "samples/")):
            of = wrong.setdefault(lang, [])
            if had.count(True) < 0.9 * max(1, len(had)):
                of.append(f"{path} is plain in {had.count(False)} of {len(had)} lines")
        return {lang: "; ".join(of) for lang, of in wrong.items()}


def said(name, wrong):
    print(f"{'FAILED' if wrong else 'ok':<7}{name:<12}{wrong}")
    return bool(wrong)


def main():
    with tempfile.TemporaryDirectory(prefix="packs-real.") as folder:
        home = Home(folder).by_download()
        home.commit(f for folder in SAMPLES for f in folder.iterdir() if f.is_file())
        began = time.monotonic()
        home.run(home.app, "repos", "add", home.code, check=True)
        states = json.loads(home.run(home.app, "packs", "fetch", "--json"))["languages"]
        took = time.monotonic() - began
        plain = home.plain()
    states = {l["name"]: l for l in states}
    failed = 0
    for entry in tomllib.loads((ROOT / "packs/catalog.toml").read_text())["pack"]:
        name = entry["name"]
        state = states.get(name)
        if state is None:
            wrong = "no sample in testdata/lang is read by it"
        elif state["state"] != "here":
            wrong = state.get("why", state["state"])
        else:
            wrong = plain.get(name, "it was fetched and does not read its sample")
        failed += said(name, wrong)
    print(f"{'some failed' if failed else 'all are fetched and colour their sample'}, {took:.0f} s of fetching")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
