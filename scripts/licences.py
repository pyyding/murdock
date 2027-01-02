#!/usr/bin/env python3
"""Whose work a release carries, and under what licence (docs/release.md, "Third-party notices").

    scripts/licences.py               fails on a licence nobody allowed and on an asset nobody named; reaches no network
    scripts/licences.py undecided     what ships and still needs the owner's yes
    scripts/licences.py write FILE    the notices for a release built on this machine
"""

import fnmatch
import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STANDARD = ROOT / "release/licences"

# Licences that let an MIT app carry the work as long as its text comes along.
ALLOWED = set("""
    0BSD Apache-2.0 BlueOak-1.0.0 BSD-2-Clause BSD-3-Clause BSL-1.0 CC0-1.0 CDLA-Permissive-2.0 ISC MIT MIT-0
    Python-2.0 Unicode-3.0 Unlicense WTFPL Zlib
""".split()) | {"Apache-2.0 WITH LLVM-exception"}

# Of these no text has to come along. It does all the same, with a line that nobody asked for it.
ASKS_NOTHING = {"0BSD", "CC0-1.0", "MIT-0", "Unlicense", "WTFPL"}
GRAMMAR = "tree-sitter grammar and queries"

# Ships now under a licence that asks more: what it is, why it is a question, what the notices say of it, and the
# owner's answer ("" until there is one).
ASKED = {
    "option-ext": ("MPL-2.0", "a crate `dirs` needs. Its own files stay under the MPL, with their source offered",
        "Copyright Simon Ochsenreither, used unchanged. The source: https://github.com/soc/option-ext", "yes, 2026-12-18"),
    "wayland-protocols-plasma": ("LGPL-2.1-or-later", "the crate says MIT, and KDE's `blur.xml` it compiles into the Linux app is LGPL",
        "MIT but for KDE's blur.xml, used unchanged: Copyright 2015 Martin Gräßlin, 2015 Marco Martin, LGPL-2.1-or-later. "
        "The source: plasma-wayland-protocols/src/protocols/blur.xml in the crate, and https://invent.kde.org/libraries/plasma-wayland-protocols", "yes, 2026-12-18, as the app's own source is public"),
    "Helix's queries": ("MPL-2.0", "the colours of 221 languages in the app, and the languages inside them. The files stay under the MPL",
        "Copyright Blaž Hrastnik and the Helix contributors, put together and changed by scripts/packs-lists.py of this app's source, "
        "where the changed files are too. The ones they are made of: runtime/queries at the commit each file names", "yes, 2026-12-28"),
    "Helix's list of language tools": ("MPL-2.0", "one file of data in the app, made from Helix's languages.toml: which program answers for which language",
        "", "yes, 2026-12-28"),
}

# npm packages that build the phone app and are not in it, though the lock file counts them as its own.
PHONE_TOOLS = {"lightningcss": "MPL-2.0", "caniuse-lite": "CC-BY-4.0"}

ICONS = "crates/desktop/assets/icons"
NVIM = "packs/kotlin/highlights.scm packs/markdown/highlights.scm"
# It states a licence for some marks that is not its own CC0, in its data/simple-icons.json: look there first.
SIMPLE = """bitbucket bitbucket-color github gitlab gitlab-color intellijidea
    jira jira-color webstorm zedindustries zedindustries-color"""
LUCIDE = """arrow-down-to-line arrow-left arrow-up-from-line at-sign check chevron-down chevron-left
    chevron-right chevron-up chevrons-up-down circle-check circle-dashed circle-question-mark circle-slash circle-x
    cloud-alert code copy corner-down-left delete ellipsis-vertical external-link eye folder-open git-branch
    git-fork git-merge git-pull-request git-pull-request-closed git-pull-request-create git-pull-request-draft globe history
    image info laptop layers maximize-2 message-square minimize-2 pause play plus refresh-cw
    rotate-ccw search settings skip-back square-pen tag terminal trash triangle-alert unfold-vertical x"""


def icons(names, prefix=""):
    return [f"{ICONS}/{prefix}{name}.svg" for name in names.split()]


# Name, licence, where it came from, its text (a file here, or the copyright line of a standard one), its files.
ASSETS = [
    ("Lucide icons", "ISC AND MIT", "https://lucide.dev", f"{ICONS}/LICENSE", icons(LUCIDE)),
    ("Simple Icons", "CC0-1.0", "https://simpleicons.org", "", icons(SIMPLE, "brand-")),
    ("Cursor's mark, from Lobe Icons", "MIT", "https://github.com/lobehub/lobe-icons", "Copyright (c) 2023 LobeHub", icons("cursor", "brand-")),
    ("VS Code's mark, from vscode-icons", "MIT", "https://github.com/vscode-icons/vscode-icons", "Copyright The vscode-icons Contributors", icons("vscode", "brand-")),
    ("T3's mark", "MIT", "https://github.com/pingdotgg/t3code", "Copyright (c) 2026 T3 Tools Inc.", icons("t3")),
    ("Helix's list of language tools", "MPL-2.0", "https://github.com/helix-editor/helix", "packs/lists/helix/LICENSE", ["crates/core/src/intel/exact/listed.toml"]),
    ("Linguist's names of languages", "MIT", "https://github.com/github-linguist/linguist", "packs/lists/linguist/LICENSE", ["packs/lists/made.toml"]),
    ("nvim-treesitter's queries", "Apache-2.0", "https://github.com/nvim-treesitter/nvim-treesitter", "", NVIM.split()),
    ("Helix's queries", "MPL-2.0", "https://github.com/helix-editor/helix", "packs/lists/helix/LICENSE", ["packs/lists/helix/*"]),
]
OURS = [
    *icons("bang caret-down caret-right tick"), "crates/desktop/assets/appicon/*", "crates/desktop/assets/logo/*",
    "apps/mobile/assets/*", "apps/mobile/withAndroid.js", "frameworks/*", "release/dmg/*",
]
ASSET = re.compile(r"\.(svg|png|jpe?g|gif|webp|ico|icns|ttf|otf|woff2?|wasm|zst|scm|js|css|html|metal|wgsl|mp[34]|wav)$|/exact/listed\.toml$|^packs/lists/made\.toml$")
IN_A_TEST = re.compile(r"(^|/)(tests?|testdata|check|examples?|bench(es)?|fuzz)(/|$)")

LINUX = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"]
MAC = ["aarch64-apple-darwin", "x86_64-apple-darwin"]
PROGRAMS = {"linux": (["murdock", "murdock-page", "murdock-page-inline"], LINUX), "darwin": (["murdock"], MAC)}

TEXT = re.compile(r"((un)?licen[cs]e|copying|copyright|notice|ftl\.txt$)", re.I)
NOT_TEXT = re.compile(r"\.(rs|[ch]|py|js|ts|json|toml|ya?ml|html|svg|hbs)$", re.I)
COPYLEFT = re.compile(r"^\W*(GNU (LESSER |AFFERO |LIBRARY )?GENERAL PUBLIC LICENSE|Mozilla Public License)\b", re.M)


def allowed(expression, names=ALLOWED):
    """Whether an SPDX expression can be met with `names` alone. Cargo's old `A/B` is `A OR B`."""
    tokens = re.findall(r"[()]|[^()\s]+", re.sub(r"\s+WITH\s+", "+WITH+", (expression or "").replace("/", " OR ")))

    def one():
        token = tokens.pop(0) if tokens else ""
        if token != "(":
            return token.replace("+WITH+", " WITH ") in names
        inner = any_of()
        return bool(tokens) and tokens.pop(0) == ")" and inner

    def joined(word, part, both):
        value = part()
        while tokens and tokens[0] == word:
            tokens.pop(0)
            value = both(value, part())
        return value

    def any_of():
        return joined("OR", lambda: joined("AND", one, lambda a, b: a and b), lambda a, b: a or b)

    return any_of() and not tokens


def cargo(*args):
    made = subprocess.run(["cargo", *args, "--locked"], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if made.returncode:
        hint = "\nSome crate is not on this machine: `cargo fetch --locked`" if "--offline" in args else ""
        sys.exit(f"{made.stderr.strip()}{hint}")
    return made.stdout


def crates(platforms, *flags):
    """Every crate of others in the programs, by what cargo would build: (shipped, all the lock file holds)."""
    every = json.loads(cargo("metadata", "--format-version=1", *flags))["packages"]
    shipped = set()
    for programs, targets in (PROGRAMS[p] for p in platforms):
        chosen = [a for name in programs for a in ("-p", name)] + [a for t in targets for a in ("--target", t)]
        tree = cargo("tree", "-e", "normal", "--prefix", "none", "-f", "{p}", *chosen, *flags)
        shipped |= {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    return [p for p in every if (p["name"], f"v{p['version']}") in shipped and not p["name"].startswith("murdock")], every


def home(package):
    return Path(package["manifest_path"]).parent


def texts(folder):
    """The licence files a package carries, its vendored parts' too."""
    found = []
    for at, folders, files in os.walk(folder):
        folders[:] = sorted(f for f in folders if not IN_A_TEST.search(f))
        kept = Path(at).name == "LICENSES"
        found += [Path(at, f) for f in sorted(files) if (kept or TEXT.match(f)) and not NOT_TEXT.search(f)]
    return [f.read_text(errors="replace") for f in found]


def standard(expression, copyright):
    if allowed(expression, {"Apache-2.0"}):
        return [(STANDARD / "Apache-2.0.txt").read_text()]
    if allowed(expression, {"CC0-1.0"}):
        return [(STANDARD / "CC0-1.0.txt").read_text()]
    if allowed(expression, {"MIT"}) and copyright:
        return [(STANDARD / "MIT.txt").read_text().replace("{copyright}", copyright)]
    return []


def root_of(package):
    return re.sub(r"(\.git|/tree/.*|/)$", "", package["repository"] or "")


def related(one, other):
    if one["repository"]:
        return root_of(one) == root_of(other)
    return one["version"] == other["version"] and one["name"].split("-")[0] == other["name"].split("-")[0]


def crate_texts(package, every):
    """Its own, or another crate's of the same repository, or the standard one with its authors' names."""
    if own := texts(home(package)):
        # Of `Apache-2.0 OR GPL-2.0-only` the GPL is the half not taken.
        return [t for t in own if not COPYLEFT.search(t)] if " OR " in (package["license"] or "") else own
    for other in every:
        if other["license"] == package["license"] and related(package, other):
            if theirs := texts(home(other)):
                return theirs
    authors = ", ".join(a.split("<")[0].strip() for a in package["authors"]) or f"The {package['name']} authors"
    return standard(package["license"], f"Copyright (c) {authors}")


def pack_assets():
    """Each language says its own licence and where it is from, and holds the text. One that has a folder of its own has
    only its parser in packs/inside."""
    out = []
    for manifest in sorted([*ROOT.glob("packs/*/pack.toml"), *ROOT.glob("packs/ours/*/pack.toml"), *ROOT.glob("packs/inside/*/pack.toml")]):
        said = dict(re.findall(r'^(license|git|crate)\s*=\s*"(.*)"', manifest.read_text(), re.M))
        source = said.get("git") or f"https://crates.io/crates/{said.get('crate')}"
        name, folder = manifest.parent.name, manifest.parent.relative_to(ROOT)
        files = {f"{folder}/*", f"packs/inside/{name}/*"}
        out.append((f"{GRAMMAR}: {name}", said.get("license"), source, f"{folder}/LICENSE", sorted(files)))
    return out


def asset_texts(asset):
    name, licence, _, text, _ = asset
    if (ROOT / text).is_file():
        return [(ROOT / text).read_text()]
    return standard(licence, text if text.startswith("Copyright") else "")


def not_allowed(name, licence):
    if allowed(licence) or ASKED.get(name, [None])[0] == (licence or ""):
        return []
    return [f"{name} is under {licence or 'no licence it names'}, which scripts/licences.py does not allow: do without it, or ask the owner"]


def asset_problems(files, assets):
    bad = []
    for name, licence, *_ in assets:
        bad += not_allowed(name, licence)
    for asset in assets:
        if asset[0] not in ASKED and not asset_texts(asset):
            bad.append(f"{asset[0]} has no licence text: put its own at {asset[3]}")
        if not any(fnmatch.fnmatch(f, g) for f in files for g in asset[4]):
            bad.append(f"{asset[0]} names files that are gone: take it out of ASSETS in scripts/licences.py")
    named = [g for a in assets for g in a[4]] + OURS
    for f in files:
        if not any(fnmatch.fnmatch(f, g) for g in named):
            bad.append(f"{f}: nobody says whose it is. Name it in ASSETS (scripts/licences.py) with its licence, or in OURS")
    return bad


def phone_problems(lock):
    bad = []
    for path, package in lock["packages"].items():
        name = path.rpartition("node_modules/")[2]
        tool = any(name.startswith(t) and package.get("license") == licence for t, licence in PHONE_TOOLS.items())
        if name and not package.get("dev") and not tool:
            bad += not_allowed(f"{name} (npm)", package.get("license"))
    return bad


def crate_problems(shipped, every):
    bad = []
    for p in shipped:
        bad += not_allowed(p["name"], p["license"])
        its = crate_texts(p, every)
        if p["name"] not in ASKED and any(COPYLEFT.search(t) for t in its):
            bad.append(f"{p['name']} says {p['license']}, and a licence file in it is copyleft: see what of it ships, and ask the owner")
        if not its:
            bad.append(f"{p['name']} {p['version']} ({p['license']}) carries no licence text, and no crate beside it does")
    return bad


def shipped_assets():
    said = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", "crates", "apps", "packs", "frameworks", "release"], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout
    return [f for f in said.splitlines() if ASSET.search(f) and not IN_A_TEST.search(f) and (ROOT / f).exists()]


def check():
    assets = [*ASSETS, *pack_assets()]
    shipped, every = crates(PROGRAMS, "--offline")
    bad = crate_problems(shipped, every) + asset_problems(shipped_assets(), assets)
    bad += phone_problems(json.loads((ROOT / "apps/mobile/package-lock.json").read_text()))
    here = {p["name"] for p in shipped} | {a[0] for a in assets}
    return bad + [f"{name} ships no more: take it out of ASKED in scripts/licences.py" for name in ASKED if name not in here]


def notices(shipped, every, assets):
    """Every text once, under the names of all it covers."""
    entries = [("The Rust standard library", "MIT OR Apache-2.0", "https://www.rust-lang.org", standard("MIT", "Copyright (c) The Rust Project Contributors"))]

    def more(name):
        return f"\n    {ASKED[name][2]}" if name in ASKED else ""

    def free(name, licence):
        if licence not in ASKS_NOTHING:
            return ""
        # The queries beside a grammar are Helix's.
        its = name.startswith(GRAMMAR)
        return "\n    The grammar asks for no notice, its queries are under the MPL-2.0" if its else "\n    It asks for no notice"

    entries += [(name, licence, url + free(name, licence) + more(name), asset_texts(a)) for a in assets for name, licence, url, *_ in [a]]
    for p in sorted(shipped, key=lambda p: (p["name"], p["version"])):
        url = f"https://crates.io/crates/{p['name']}/{p['version']}"
        entries.append((f"{p['name']} {p['version']}", p["license"], url + free(p["name"], p["license"]) + more(p["name"]), crate_texts(p, every)))
    groups = {}
    for name, licence, url, its in entries:
        for text in its or [""]:
            group = groups.setdefault(" ".join(text.split()), (text.strip(), []))
            if (line := f"  {name}, {licence}, {url}") not in group[1]:
                group[1].append(line)
    rule = "\n\n" + "=" * 100 + "\n\n"
    head = "Murdock carries the work of others. Each name below is followed by its licence and where its source is,\nand each licence's text stands under the names it covers."
    return rule.join([head, *("\n".join(names) + ("\n\n" + text if text else "") for text, names in groups.values())]) + "\n"


def main(args):
    if args[:1] == ["write"] and len(args) == 2:
        text = notices(*crates([sys.platform]), [*ASSETS, *pack_assets()])
        Path(args[1]).write_text(text)
        print(f"{args[1]} ({len(text) // 1024} KB)")
    elif args == ["undecided"]:
        print(*(f"{name}, {licence}: {why}" for name, (licence, why, _, answer) in ASKED.items() if not answer), sep="\n")
    elif not args:
        bad = check()
        print(*bad, sep="\n", end="\n" if bad else "", file=sys.stderr)
        return bool(bad)
    else:
        sys.exit(__doc__)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
