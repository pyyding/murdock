#!/usr/bin/env python3
"""Builds the language packs of our own (packs/ours) and tries each in the app. scripts/packs-lists.py puts them in the
list that is served.

    scripts/packs-ours.py [NAME…] [--bless]

What a grammar's makers checked in is fetched at its pinned commit, and a file that hashes differently is refused. Only
a C compiler sees it: none of their scripts is run. The parser has to come out as the bytes `pack.toml` names, whoever
builds it; `--bless` writes them there instead, after a new commit or compiler. Then the app reads each pack in a
made-up home, and has to colour its sample."""

import argparse
import hashlib
import os
import re
import runpy
import shutil
import subprocess
import sys
import tempfile
import tomllib
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OURS = ROOT / "packs/ours"
REAL = runpy.run_path(str(Path(__file__).with_name("packs-real.py")))
SDK_VERSION = "29.0"
SDK_FROM = "https://github.com/WebAssembly/wasi-sdk/releases/tag/wasi-sdk-29"
FLAGS = (
    "--target=wasm32-unknown-wasip1 -fPIC -shared -Os -nostdlib -fno-exceptions -fvisibility=hidden -Wno-everything "
    "-Wl,--allow-undefined -Wl,--no-entry -Wl,--strip-all -I ."
).split()


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def compiler():
    # The tree-sitter command keeps one there.
    sdk = Path(os.environ.get("WASI_SDK_PATH", Path.home() / ".cache/tree-sitter/wasi-sdk"))
    version = (sdk / "VERSION").read_text().splitlines()[0] if (sdk / "VERSION").is_file() else "none"
    if version != SDK_VERSION:
        sys.exit(f"needs wasi-sdk {SDK_VERSION}, {sdk} has {version}: {SDK_FROM}, then WASI_SDK_PATH=its folder")
    return sdk / "bin/clang"


def build(name, recipe, clang, work):
    pack = tomllib.loads((OURS / name / "pack.toml").read_text())
    source = pack["source"]["git"].replace("https://github.com/", "https://raw.githubusercontent.com/")
    for path, pin in recipe["files"].items():
        with urllib.request.urlopen(f"{source}/{pack['source']['rev']}/{path}") as r:
            data = r.read()
        if sha256(data) != pin:
            raise ValueError(f"{path} hashes to {sha256(data)}, not its pin")
        (work / path).parent.mkdir(parents=True, exist_ok=True)
        (work / path).write_bytes(data)
    sources = [Path(path).name for path in recipe["files"] if path.endswith(".c")]
    out = work / "parser.wasm"
    done = subprocess.run(
        [clang, *FLAGS, f"-Wl,--export=tree_sitter_{pack['grammar']}", "-o", out, *sources],
        cwd=work / "src",
        capture_output=True,
        text=True,
    )
    if done.returncode:
        raise ValueError(done.stderr)
    return out.read_bytes()


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("name", nargs="*")
    ask.add_argument("--bless", action="store_true")
    asked = ask.parse_args()
    recipes = tomllib.loads((OURS / "recipes.toml").read_text())
    if unknown := set(asked.name) - set(recipes):
        sys.exit(f"packs/ours has no {', '.join(sorted(unknown))}")
    names = asked.name or list(recipes)
    clang = compiler()
    failed = 0
    with tempfile.TemporaryDirectory(prefix="packs-ours.") as folder, ThreadPoolExecutor(4) as pool:
        folder = Path(folder)
        built = {name: pool.submit(build, name, recipes[name], clang, folder / name) for name in names}
        (folder / "home").mkdir()
        home = REAL["Home"](folder / "home")
        home.commit(sample for name in names for sample in (OURS / name).glob("sample*"))
        wasm, wrong = {}, {}
        for name in names:
            try:
                wasm[name] = built[name].result()
            except (OSError, ValueError) as e:
                wrong[name] = str(e)
                continue
            manifest = OURS / name / "pack.toml"
            text, sha = manifest.read_text(), sha256(wasm[name])
            if asked.bless:
                text = re.sub(r'(?m)^parser_sha256 = .*', f'parser_sha256 = "{sha}"', text)
                manifest.write_text(text)
            elif tomllib.loads(text)["parser_sha256"] != sha:
                wrong[name] = f"it came out as {sha}, not the bytes pack.toml names"
                continue
            pack = folder / name / "pack"
            shutil.copytree(OURS / name, pack, ignore=shutil.ignore_patterns("sample*"))
            (pack / "parser.wasm").write_bytes(wasm[name])
            home.run(home.app, "packs", "install", pack, "--yes", check=True)
        plain = home.plain()
        for name in names:
            why = wrong.get(name) or plain.get(name, "it does not read its sample")
            failed += REAL["said"](name, why) if why else 0
            if not why:
                print(f"ok     {name:<12}{len(wasm[name]) / 1e6:.2f} MB")
    print("some failed" if failed else "all are built")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
