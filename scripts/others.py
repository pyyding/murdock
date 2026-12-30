#!/usr/bin/env python3
"""What other people and old clutter do around a clean-up, drawn for longer than the check does.

    just others 10m [keep] [LAW…]    (scripts/others.py)

Each law that takes the cast (`crates/core/tests/world/`) runs beside the others, on six threads together. What they
find is counted by kind, with the seed line of the first of each, and stands in full in `target/others/`. `keep` puts
those lines into the laws' `.proptest-regressions`, so that every check replays them from then on.
"""

import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = ROOT / "crates/core/tests"
THREADS = 6
UNITS = {"s": 1, "m": 60, "h": 3600}


def seconds(said):
    found = re.fullmatch(r"(\d+)([smh])", said)
    if not found:
        sys.exit(f"{said}: a time is 90s, 10m or 1h")
    return int(found[1]) * UNITS[found[2]]


def laws():
    """The test files with a campaign of their own."""
    return sorted(f.stem for f in TESTS.glob("oracle_*.rs") if "campaign(" in f.read_text())


def kinds(said):
    """Each kind of a law's file: how often, what, and its seed line."""
    return re.findall(r"^ *(\d+)  (.+)\n(cc [0-9a-f]{64})$", said, re.M)


def keep(law, found):
    at = TESTS / f"{law}.proptest-regressions"
    has = at.read_text() if at.exists() else ""
    new = [f"{seed} # {kind}\n" for _, kind, seed in found if seed not in has]
    at.write_text(has + "".join(new))


def main(args):
    if not args:
        sys.exit(__doc__)
    time, keeps = seconds(args[0]), "keep" in args[1:]
    asked = [a for a in args[1:] if a != "keep"] or laws()
    if unknown := set(asked) - set(laws()):
        sys.exit(f"{', '.join(sorted(unknown))}: the laws are {', '.join(laws())}")
    out = ROOT / "target/others"
    out.mkdir(parents=True, exist_ok=True)
    for law in asked:
        (out / f"{law}.txt").unlink(missing_ok=True)
    threads = max(1, THREADS // len(asked))
    ran = subprocess.run(
        [ROOT / "scripts/run-tests.py", *(a for law in asked for a in ("--test", law)), "--", "others_around"],
        cwd=ROOT,
        env={**os.environ, "MURDOCK_OTHERS": f"{time} {threads} {out}"},
    )
    if ran.returncode:
        sys.exit(ran.returncode)
    hit = False
    for law in asked:
        said = (out / f"{law}.txt").read_text()
        found = kinds(said)
        hit |= bool(found)
        print(f"\n{law}: {said.splitlines()[0]}")
        for n, kind, seed in found:
            print(f"{n:>5}  {kind}\n       {seed}")
        if keeps and found:
            keep(law, found)
    print(f"\nEach first case in full: {out.relative_to(ROOT)}/")
    sys.exit(hit)


if __name__ == "__main__":
    main(sys.argv[1:])
