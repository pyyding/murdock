#!/usr/bin/env python3
"""Takes what the two machines built to where it is signed and sent from, and only that.

  release/files.py FOLDER

FOLDER is what the workflow's draft job downloaded: a folder for each machine, in it one for the version. A file nobody
expects, one that is missing and one that came twice each stop it before the key is there (docs/release.md, "7. CI").
"""

import sys
from pathlib import Path

import flow


def expected(version):
    return {
        "linux": {f"murdock-{version}-linux-x86_64.tar.gz"},
        "macos": {f"Murdock-{version}.dmg", f"murdock-{version}-macos.tar.gz", f"murdock-{version}-macos.archs"},
    }


def take(given, version, out):
    want = {f"{machine}/{version}/{name}" for machine, names in expected(version).items() for name in names}
    there = {str(p.relative_to(given)) for p in given.rglob("*") if p.is_symlink() or not p.is_dir()}
    wrong = [f"{name} is not one of the files a release has" for name in sorted(there - want)]
    wrong += [f"{name} is missing" for name in sorted(want - there)]
    wrong += [f"{name} is no plain file, or an empty one" for name in sorted(there & want) if (given / name).is_symlink() or not (given / name).stat().st_size]
    if out.exists() and any(out.iterdir()):
        wrong.append(f"{out} has files in it already")
    if wrong:
        raise flow.Refused("\n       ".join(wrong))
    out.mkdir(parents=True, exist_ok=True)
    for name in sorted(want):
        (given / name).rename(out / Path(name).name)
        print(f"  {Path(name).name}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    try:
        version = flow.version_here()
        take(Path(sys.argv[1]), version, Path("target/release-out") / version)
    except flow.Refused as e:
        sys.exit(f"error: {e}")
