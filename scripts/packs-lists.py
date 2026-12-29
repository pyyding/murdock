#!/usr/bin/env python3
"""Makes language packs from public lists: Helix says which grammar, at which commit, with which queries, reads which files,
and Linguist what a language is called. It publishes nothing.

    scripts/packs-lists.py [NAME…] [--number N]           builds what packs/lists/made.toml says, and has to get its bytes
    scripts/packs-lists.py [NAME…] --bless [--number N]   writes made.toml from the lists, and why a language is left out
    scripts/packs-lists.py --tools                        writes only the languages' own tools a person may have, from Helix's list

Of a grammar only the C its makers checked in is fetched, over anonymous https, and only a compiler reads it, behind a wall
that shows it nothing else. No language is named here: what has to be said of one by hand is a row of packs/lists/rows.toml.
What comes out is packs/inside, the languages that travel in the app, and what a release of packs is made of: docs/packs.md."""

import argparse
import hashlib
import json
import os
import re
import runpy
import shutil
import subprocess
import sys
import threading
import time
import tomllib
import urllib.request
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LISTS = ROOT / "packs/lists"
OURS = runpy.run_path(str(Path(__file__).with_name("packs-ours.py")))
REAL = OURS["REAL"]
WORK = ROOT / "target/packs-lists"
HAND = ROOT / "packs/ours"
INSIDE = ROOT / "packs/inside"
HELIX, LINGUIST = "https://github.com/helix-editor/helix", "https://github.com/github-linguist/linguist"
QUERIES = ["highlights", "injections", "tags"]


class LeftOut(Exception):
    """Why a language gets no pack."""


# ---- git, which runs nothing of a repository's: no hooks, no filters, no links, no submodules.

GIT = {
    "PATH": os.environ["PATH"],
    "HOME": str(WORK / "home"),
    "GIT_CONFIG_GLOBAL": "/dev/null",
    "GIT_CONFIG_NOSYSTEM": "1",
    "GIT_ALLOW_PROTOCOL": "https",
    "GIT_TERMINAL_PROMPT": "0",
    "GIT_ATTR_SOURCE": "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
}


def git(at, *args, stdin=None):
    done = subprocess.run(
        ["git", "-c", "core.hooksPath=/dev/null", "-c", "core.symlinks=false", *args],
        cwd=at, env=GIT, input=stdin, capture_output=True, timeout=300,
    )
    if done.returncode:
        raise LeftOut("git: " + (done.stderr.decode(errors="replace").strip().splitlines() or ["failed"])[-1])
    return done.stdout


class Tree:
    """The files of one commit, read without checking anything out."""

    fetching = {}

    def __init__(self, url, rev, at):
        self.at = at
        with Tree.fetching.setdefault(str(at), threading.Lock()):  # Two languages may be of one repository.
            if not (at / "fetched").is_file():
                shutil.rmtree(at, ignore_errors=True)
                at.mkdir(parents=True)
                git(at, "init", "-q")
                git(at, "remote", "add", "origin", url)
                git(at, "config", "remote.origin.promisor", "true")
                git(at, "config", "remote.origin.partialclonefilter", "blob:none")
                git(at, "fetch", "-q", "--depth=1", "--no-tags", "--filter=blob:none", "origin", rev)
                (at / "fetched").write_text(rev)
        self.files = {}
        for line in git(at, "ls-tree", "-rz", "--full-tree", rev).decode(errors="replace").split("\0"):
            if line:
                (mode, kind, blob), path = line.split("\t")[0].split(), line.split("\t", 1)[1]
                if kind == "blob" and mode != "120000":
                    self.files[path] = blob

    def prefetch(self, paths):
        """What is not here yet, in one request."""
        want = "\n".join(self.files[p] for p in paths if p in self.files).encode()
        git(self.at, "fetch", "-q", "--no-tags", "--no-write-fetch-head", "--filter=blob:none", "--stdin", "origin",
            stdin=want) if want else None

    def read(self, path):
        return git(self.at, "cat-file", "blob", self.files[path])


def linguist(text):
    """languages.yml, the part of it read: names, aliases, endings, file names. It is written one item a line."""
    out, now, field = {}, None, None
    for line in text.splitlines():
        if found := re.match(r'(?:"(.+)"|([^\s#-].*)):$', line):
            now = out.setdefault(found[1] or found[2], {"aliases": [], "extensions": [], "filenames": []})
        elif found := re.match(r"  type: (\w+)$", line):
            now["type"] = found[1]
        elif found := re.match(r"  (\w+):", line):
            field = found[1]
        elif (found := re.match(r'  - "?(.*?)"?$', line)) and now is not None and field in now:
            now[field].append(found[1])
    return out


def plain(name):
    return re.sub(r"[^a-z0-9+#]", "", name.lower())


def called(name, endings, names, said):
    """The entry of Linguist's that is this language: by its name or an alias, else the only one that has its first ending."""
    if said:
        return said
    for entry, of in names.items():
        if plain(name) in [plain(entry), *map(plain, of["aliases"])]:
            return entry
    having = [e for e, of in names.items() if endings and "." + endings[0] in of["extensions"]]
    return having[0] if len(having) == 1 else None


def claims(file_types):
    """What the files' names end in, and whole names, behind a slash. Second, what no claim of ours can say."""
    yes, no = [], []
    for one in file_types:
        if isinstance(one, str):
            yes.append(one)
            continue
        glob = one["glob"]
        if re.fullmatch(r"[^/*?{}\[\]]+\*?", glob):
            yes.append("/" + glob)
        elif found := re.fullmatch(r"\*\.([^/*?{}\[\]]+)", glob):
            yes.append(found[1])
        else:
            no.append(glob)
    return list(dict.fromkeys(yes)), no


ISC = "permission to use copy modify (and or |and )?distribute this software for any purpose with or without fee is hereby granted"
# Words only that licence has, and how long it is with its names in it.
LICENCES = {
    "MIT": ("permission is hereby granted free of charge to any person obtaining a copy.*the above copyright notice and this "
            "permission notice (including the next paragraph )?shall be included", 1500),
    "Apache-2.0": ("apache license version 2 0 january 2004.*terms and conditions for use reproduction and distribution", 12500),
    "ISC": (ISC + " provided that the above copyright notice", 1100),
    "BSD": ("redistribution and use in source and binary forms with or without modification are permitted provided", 2100),
    "0BSD": (ISC + " the software", 750),
    "MIT-0": ("permission is hereby granted free of charge to any person obtaining a copy.*restriction.*sell copies of the software "
              "and to permit persons to whom the software is furnished to do so the software", 1000),
    "CC0-1.0": ("cc0 1 0 universal", 6900),
    "Unlicense": ("this is free and unencumbered software released into the public domain", 1250),
    "WTFPL": ("you just do what the fuck you want to", 500),
    "Zlib": ("this software is provided as is without any express or implied warranty.*misrepresented.*altered source versions", 950),
    "Apache-2.0 WITH LLVM-exception, which it only names": ("apache 2 0 with llvm exception", 0),
    "MPL-2.0": ("mozilla public license", 0),
    "Artistic-2.0": ("the artistic license 2 0", 0),
    "AGPL": ("gnu affero general public license", 0),
    "LGPL": ("gnu lesser general public license", 0),
    "GPL": ("gnu general public license|gplv3 license", 0),
}
# Those that ask for less than MIT does, and how long each is with no name in it: a file that says only what it is called is not it.
FREER = {"0BSD": 580, "MIT-0": 800, "CC0-1.0": 6600, "Unlicense": 1100, "WTFPL": 330, "Zlib": 700}
GO_IN = ["MIT", "Apache-2.0", "ISC", "BSD-2-Clause", "BSD-3-Clause", *FREER]


def licence(text):
    """The licence a file is, and whether nothing else is in it: more than its length has to be read by a person."""
    words = re.sub(r"[^a-z0-9]+", " ", text.lower())
    for name, (has, most) in LICENCES.items():
        # One names another somewhere below: it is what it says at its beginning.
        if times := len(re.findall(has.split(".*")[0], words)):
            if re.search(has, words[:1500]):
                if name in FREER and len(words) < FREER[name]:
                    return f"{name}, which it only names"
                alone = len(words) < most * times and "all advertising materials" not in words
                if name == "BSD":
                    name = "BSD-3-Clause" if "neither the name" in words else "BSD-2-Clause"
                return name if alone or name not in GO_IN else f"{name} and more"
    return "one that is not known here"


def sources(tree, sub):
    """parser.c, the scanner and every file they include, by path."""
    src = f"{sub}/src/" if sub else "src/"
    if f"{src}parser.c" not in tree.files:
        raise LeftOut("its makers check in no parser.c")
    if any(f"{src}scanner.{e}" in tree.files for e in ["cc", "cpp"]) and f"{src}scanner.c" not in tree.files:
        raise LeftOut("its scanner is C++")
    first = [p for p in tree.files if p.startswith(src) and p.endswith((".c", ".h"))]
    licences = [p for p in tree.files if re.fullmatch(r"(?i)(licen[cs]e|copying|unlicense)[^/]*", p.removeprefix(sub or "").lstrip("/"))
                or re.fullmatch(r"(?i)(licen[cs]e|copying|unlicense)[^/]*", p)]
    tree.prefetch(first + licences)
    out, todo = {}, [f"{src}parser.c"] + ([f"{src}scanner.c"] if f"{src}scanner.c" in tree.files else [])
    while todo:
        path = todo.pop()
        if path in out:
            continue
        out[path] = data = tree.read(path)
        for quoted in re.findall(rb'^\s*#\s*include\s*["<]([^">]+)[">]', data[:200_000] if path.endswith("parser.c") else data, re.M):
            quoted = quoted.decode(errors="replace")
            for beside in [Path(path).parent, Path(src)]:
                near = os.path.normpath(beside / quoted)
                if near in tree.files and near not in out:
                    todo.append(near)
    texts = {p: tree.read(p).decode(errors="replace") for p in licences}
    return src, out, texts


# The generated parser has one function of thousands of cases, over which this pass of the compiler takes minutes to find
# nothing: 211 parsers came out the same without it. A scanner needs it.
COMPILE = [f for f in OURS["FLAGS"] if not f.startswith("-Wl,") and f != "-shared"]
LINK = [f for f in OURS["FLAGS"] if f.startswith(("-Wl,", "--target")) or f in ("-shared", "-fPIC", "-Os", "-nostdlib")]
OF_THE_PARSER = ["-mllvm", "-wasm-disable-fix-irreducible-control-flow-pass"]


def compiled(files, src, symbol, at, sdk):
    """The parser, by a compiler that sees the sources and itself, and no network."""
    shutil.rmtree(at, ignore_errors=True)
    for path, data in files.items():
        (at / path).parent.mkdir(parents=True, exist_ok=True)
        (at / path).write_bytes(data)
    walled = [
        "bwrap", "--unshare-all", "--die-with-parent", "--clearenv", "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib",
        "--symlink", "usr/lib64", "/lib64", "--tmpfs", "/tmp", "--proc", "/proc", "--ro-bind", sdk, "/sdk", "--bind", at, "/work",
        "--chdir", f"/work/{src}", "nice", "/sdk/bin/clang",
    ]
    parts = [c for c in ("parser.c", "scanner.c") if src + c in files]
    steps = [[*COMPILE, *(OF_THE_PARSER if c == "parser.c" else []), "-c", "-o", f"/work/{c}.o", c] for c in parts]
    steps.append([*LINK, f"-Wl,--export={symbol}", "-o", "/work/parser.wasm", *[f"/work/{c}.o" for c in parts]])
    for step in steps:
        done = subprocess.run([*walled, *step], capture_output=True, text=True)
        if done.returncode:
            why = [line for line in done.stderr.splitlines() if "error" in line] or done.stderr.splitlines() or ["the compiler failed"]
            raise LeftOut("it does not compile: " + why[0][:160])
    wasm = (at / "parser.wasm").read_bytes()
    shutil.rmtree(at)
    return wasm


def query(helix, lang, kind, seen=()):
    """Helix's query with those it inherits in place, as Helix reads it."""
    path = helix / lang / f"{kind}.scm"
    if not path.is_file() or lang in seen:
        return ""
    return re.sub(
        r";+\s*inherits\s*:?\s*([a-z_,()-]+)\s*",
        lambda m: "".join(f"\n{query(helix, l, kind, (*seen, lang))}\n" for l in m[1].split(",")),
        path.read_text(),
    )


def samples(row, entry, claimed, words, tree, folder, at, more):
    """Up to three files a person wrote, of Linguist's; else the first tests of the grammar's own. All of both go to `more`."""
    def files(of, paths):
        texts = ((Path(p).name, of.read(p)) for p in sorted(p for p in paths if any(claims_it(Path(p).name, c) for c in claimed))[:8])
        return [(name, text) for name, text in texts if 0 < len(text) < 100_000]

    def theirs():
        return files(tree, [p for p in tree.files if not re.search(r"(^|/)(src|queries|bindings|node_modules|\.[^/]*)/", p)])

    def a_name():
        return claimed[0].strip("/*") if claimed[0].startswith("/") else f"sample.{claimed[0]}" if claimed[0].islower() else claimed[0]

    def tests():
        paths = sorted(p for p in tree.files if re.search(r"(^|/)corpus/.*\.txt$|(^|/)tests?/[^/]*\.txt$", p))
        # Those beside the grammar, where one repository has several.
        paths = ([p for p in paths if folder and p.startswith(folder + "/")] or paths)[:5]
        tree.prefetch(paths)
        for path in paths:
            text = tree.read(path).decode(errors="replace").replace("\r\n", "\n")
            if cases := re.findall(r"^=+[^\n]*\n(?:.*\n)+?=+[^\n]*\n((?:.*\n)*?)^---+[^\n]*\n", text, re.M):
                yield a_name(), "\n".join(cases[:10]).encode()

    ways = {"Linguist's": lambda: files(words, [p for p in words.files if p.startswith(f"samples/{entry}/")]), "its makers'": theirs, "its makers' tests": tests}
    if "sample" in row:
        ways = {"ours": lambda: [(a_name(), row["sample"].encode())]}
    said, all_ = None, []
    for who, read in ways.items():
        if taken := list(read()):
            all_ += taken
            said = said or (who, taken if read is tests else taken[:3])
    if not said:
        raise LeftOut("there is no sample to try it on")
    for folder_, taken in [(at, said[1]), (more, all_)]:
        shutil.rmtree(folder_, ignore_errors=True)
        for n, (name, text) in enumerate(taken):
            (folder_ / str(n)).mkdir(parents=True)
            (folder_ / str(n) / name).write_bytes(text)
    return said[0]


def claims_it(file, claim):
    """As the app reads a claim (`intel::lang::best_claim`)."""
    if claim.startswith("/"):
        return file.startswith(claim[1:-1]) if claim.endswith("*") else file == claim[1:]
    return file.endswith("." + claim)


def made_by_hand():
    """What the packs written by hand are: by grammar, and what each claims. They win over a made one."""
    grammars, names, claimed = {}, {}, {}
    for path in [*ROOT.glob("packs/*/pack.toml"), *HAND.glob("*/pack.toml")]:
        of = tomllib.loads(path.read_text())
        grammars[of["grammar"]] = names[plain(of["name"])] = of["name"]
        claimed |= dict.fromkeys(of["extensions"], of["name"])
    for of in tomllib.loads((ROOT / "packs/catalog.toml").read_text())["pack"]:
        if "pack" not in of:
            grammars[of["grammar"]] = names[plain(of["name"])] = of["name"]
            claimed |= dict.fromkeys(of["extensions"], of["name"])
    return grammars, names, claimed


def decided():
    """The languages the app tells apart by what else is in a repository, whoever has their ending."""
    text = (ROOT / "crates/core/src/intel/lang.rs").read_text()
    return set(re.findall(r'\("(\w+)", &\["', text[text.index("pub const AMBIGUOUS"):].split("];")[0]))


def pack_name(name):
    return name.replace(".", "-")


def chosen(helix, names, rows):
    """Every language of Helix's list: a row to build, or `left_out`. An ending belongs to one: ours, else the last listed,
    as in Helix."""
    grammars = {g["name"]: g["source"] for g in helix["grammar"]}
    by_grammar, by_name, by_claim = made_by_hand()
    out, owner, stands_for = {}, {}, {}
    for lang in helix["language"]:
        name, row = lang["name"], rows.get(lang["name"], {})
        grammar = lang.get("grammar", name)
        symbol = grammar.replace("-", "_").replace(".", "_")
        yes, no = claims(lang.get("file-types", []))
        free = [c for c in yes if c not in by_claim and c.removeprefix("/") not in by_claim]
        same = by_grammar.get(symbol) if grammar == name or yes and not free else None
        ours = row.get("ours") or by_name.get(plain(name)) or same
        one = out[name] = {"grammar": symbol, "files": free}
        if no:
            one["not_said"] = no
        if yes and not free:
            one["read_as"] = by_claim.get(yes[0]) or by_claim[yes[0].removeprefix("/")]
        if entry := called(name, [c for c in yes if not c.startswith("/")], names, row.get("linguist")):
            one |= {"linguist": entry, "kind": names[entry]["type"]}
        one["title"] = row.get("title") or entry or name
        if ours:
            stands_for[name] = one["ours"] = ours
            one["left_out"] = "one of ours reads it"
        elif grammar not in grammars:
            one["left_out"] = "the list has no grammar for it"
        else:
            source = grammars[grammar]
            one |= {"git": source["git"].removesuffix(".git"), "rev": source["rev"]}
            if "subpath" in source:
                one["folder"] = source["subpath"]
            for claim in free:
                if claim in owner:
                    out[owner[claim]]["files"].remove(claim)
                    out[owner[claim]].setdefault("lost", []).append(f"{claim} to {name}")
                owner[claim] = name
    # Two that Linguist calls the same: the one of that name keeps it.
    for name, one in out.items():
        alike = [n for n, o in out.items() if o.get("linguist") == one.get("linguist") and "left_out" not in o]
        if "title" not in rows.get(name, {}) and len(alike) > 1 and plain(name) != plain(one["title"]):
            one["title"] = name
        if one["title"] == name:
            one["title"] = name[0].upper() + name[1:].replace("-", " ").replace("_", " ")
    return out, stands_for


def with_names_of_ours(text, stands_for, known):
    """An injection query with the names our packs have, and what our reader says another way."""
    def named(m):
        name = stands_for.get(m[2]) or pack_name(m[2])
        return f'{m[1]}"{name}"'

    text = text.replace("injection.include-unnamed-children", "injection.include-children")
    text = re.sub(r'(injection\.language\s+)"([^"]+)"', named, text)
    # What is fetched with it: Nix names twenty languages that a string may be in, and most files have none of them.
    return text, sorted(handed_on(text)[1] & known)


NOTICE = """; Colours, languages inside and declarations of Helix's (https://github.com/helix-editor/helix, runtime/queries, at {rev}),
; under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Put together and changed by scripts/packs-lists.py.
"""


def quoted(value):
    return json.dumps(value, ensure_ascii=False)


def manifest(name, one, version):
    lines = [
        "format = 1", f"name = {quoted(pack_name(name))}", f"version = {quoted(str(version))}",
        f"grammar = {quoted(one['grammar'])}", f"parser_sha256 = {quoted(one['parser_sha256'])}",
        f"extensions = {quoted(one['files'])}", f"indexed = {quoted(one['indexed'])}",
        *([f"text_nodes = {quoted(one['code_in'])}"] if "code_in" in one else []),
        *(["", "[conventions]", f"family = {quoted(one['family'])}"] if "family" in one else []), "", "[source]", f"title = {quoted(one['title'])}", f"git = {quoted(one['git'])}", f"rev = {quoted(one['rev'])}",
        f"license = {quoted(one['licence'])}",
    ]
    return "\n".join(lines) + "\n"


def digest(files):
    """One sha256 over files and their paths."""
    out = hashlib.sha256()
    for path, data in sorted(files.items()):
        out.update(f"{path}\0{len(data)}\0".encode() + data)
    return out.hexdigest()


def holds_code(one, colours):
    """Whether its files have names that code calls: a programming language's do, and those where functions have a colour."""
    return one.get("kind") == "programming" or bool(re.search(r"@function(?!\.builtin)", colours))


def patterns(query):
    """A query's patterns, each a list of words and of lists."""
    out, open_ = [], []
    here = out
    for word in re.findall(r';.*|"(?:\\.|[^"\\])*"|[()\[\]]|[^\s()\[\]";]+', query):
        if word in "([":
            inner = [word]
            here.append(inner)
            open_.append(here)
            here = inner
        elif word in ")]":
            here = open_.pop()
        elif not word.startswith(";"):
            here.append(word)
    return out


def handed_on(injections):
    """The nodes whose text is code of another language wherever they stand, each with the languages it is handed to.
    Second, every language something is handed to with no condition on what it says."""
    out, not_always, inside = {}, set(), set()

    def every(of):
        yield of
        for inner in of:
            if isinstance(inner, list):
                yield from every(inner)

    for pattern in patterns(injections):
        parts = list(every([pattern]))
        said = [p for p in parts if len(p) > 1 and isinstance(p[1], str) and p[1].startswith("#")]
        to = [p[3].strip('"') for p in said if p[1:3] == ["#set!", "injection.language"] and len(p) > 3]
        nodes = set()
        for part in parts:
            for of, name in zip(part, part[1:]):
                if name == "@injection.content" and isinstance(of, list):
                    nodes |= {p[1] for p in ([of] if of[0] == "(" else of[1:]) if isinstance(p, list) and isinstance(p[1], str)}
        if not to or any(p[1] != "#set!" for p in said):
            not_always |= nodes
            continue
        inside.add(to[0])
        for node in nodes:
            out.setdefault(node, []).append(to[0])
    return {n: to for n, to in out.items() if n not in not_always and re.fullmatch(r"\w+", n) and n != "_"}, inside


# ---- where a name is declared, in the words of `intel::symbols`

# The kinds our reader knows. A name of any other, as of a heading, is a constant to it.
KINDS = set("function method class interface struct trait enum variant impl type module macro field constant member key".split())


def spelled(query):
    """A declaration query as our reader has it: a kind it knows, and the name beside what is declared. Helix marks the name alone."""
    out, depth, start = [], 0, 0
    text = re.sub(r"@definition\.([\w.-]+)", lambda m: m[0] if m[1] in KINDS else "@definition.constant", query)
    text = re.sub(r'(?m)("(?:\\.|[^"\\])*")|;.*$', lambda m: m[1] or "", text)
    ends = []
    for m in re.finditer(r'"(?:\\.|[^"\\])*"|[(\[]|[)\]]', text):
        depth += {"(": 1, "[": 1, ")": -1, "]": -1}.get(m[0], 0)
        if depth == 0 and m[0] in ")]":
            ends.append(m.end())
    for end in ends:
        # What is behind a pattern, up to the next, is captures of the whole of it.
        stop = end + len(re.match(r"(?:\s*(?:@[\w.-]+|[*+?]))*", text[end:])[0])
        one, start = text[start:stop].strip(), stop
        defined = re.findall(r"@definition\.\w+", one)
        if defined and "@name" not in one:
            one = re.sub(r'\(#(?:"(?:\\.|[^"\\])*"|[^()"])*\)', lambda m: re.sub(r"@definition\.\w+", "@name", m[0]), one)
            defined = re.findall(r"@definition\.\w+", one)
            whole = len(defined) == 1 and re.match(r"\(\s*\w", one) and one.endswith(")")
            one = one.replace(defined[0], "@name") + " " + defined[0] if whole else re.sub(r"(@definition\.\w+)", r"@name \1", one)
        out.append(one)
    out = [one for one in out if "@definition." in one]
    return "\n\n".join(out) + "\n" if out else ""


class Maker:
    def __init__(self, helix_rev, sdk, rows, said):
        self.helix_rev, self.sdk = helix_rev, sdk
        self.family = {pack_name(n): r["family"] for n, r in said.items() if "family" in r}
        self.is_code = {n: True for n in made_by_hand()[1].values()} | {
            pack_name(n): said.get(n, {}).get("indexed", holds_code(one, query(LISTS / "helix", n, "highlights"))) for n, one in rows.items() if "left_out" not in one
        }
        for name in made_by_hand()[1].values():
            for at in (ROOT / "packs", HAND):
                if (at / name / "pack.toml").is_file():
                    of = tomllib.loads((at / name / "pack.toml").read_text())
                    self.is_code[name] = of["indexed"]
                    self.family |= {name: f} if (f := of.get("conventions", {}).get("family")) else {}
        self.declares = {n for n in made_by_hand()[1].values() if (ROOT / "packs" / n / "tags.scm").is_file()} | {
            pack_name(n) for n, one in rows.items() if "left_out" not in one and "@definition." in query(LISTS / "helix", n, "tags")
        }
        self.licences = {}

    def make(self, name, one, row, stands_for, known):
        """The pack's files, without its version: what the lists and the grammar's makers say, put together."""
        folder = one["git"].split("://")[1].replace("/", "_") + "@" + one["rev"][:12]
        tree = Tree(one["git"], one["rev"], WORK / "git" / folder)
        src, files, texts = sources(tree, one.get("folder"))
        beside = {p: t for p, t in texts.items() if one.get("folder") and p.startswith(one["folder"] + "/")} or texts
        kinds = {p: row.get("licence") or licence(t) for p, t in beside.items()}
        if not kinds:
            raise LeftOut("its makers check in no licence")
        if other := sorted({k for k in kinds.values() if k not in GO_IN}):
            raise LeftOut(f"its licence is {', '.join(other)}")
        one["licence"] = kinds[min(kinds)]
        self.licences[name] = f"{pack_name(name)}: {one['git']}\n\n" + "\n\n".join(beside[p] for p in sorted(beside))
        sha = digest(files)
        if "sources_sha256" in one and one["sources_sha256"] != sha:
            raise LeftOut("its sources are not those made.toml names")
        one["sources_sha256"] = sha
        # What was built from the same sources the same way is the same bytes, and one grammar takes minutes.
        built = WORK / "built" / (digest({**files, "how": json.dumps([COMPILE, OF_THE_PARSER, LINK, OURS["SDK_VERSION"], one["grammar"]]).encode()}) + ".wasm")
        if not built.is_file():
            wasm = compiled(files, src, f"tree_sitter_{one['grammar']}", WORK / "build" / pack_name(name), self.sdk)
            built.parent.mkdir(exist_ok=True)
            built.with_suffix(f".{os.getpid()}-{pack_name(name)}").write_bytes(wasm)
            built.with_suffix(f".{os.getpid()}-{pack_name(name)}").rename(built)
        wasm = built.read_bytes()
        if one.get("parser_sha256", OURS["sha256"](wasm)) != OURS["sha256"](wasm):
            raise LeftOut("its parser is not the bytes made.toml names")
        one |= {"parser_sha256": OURS["sha256"](wasm), "bytes": len(wasm)}
        text = {k: query(LISTS / "helix", name, k) for k in QUERIES}
        for old, new in row.get("instead", []):
            if not any(old in t for t in text.values()):
                raise LeftOut(f"rows.toml replaces what is not there: {old}")
            text = {k: t.replace(old, new) for k, t in text.items()}
        if not text["highlights"].strip():
            raise LeftOut("Helix has no colours for it")
        text["injections"], inside = with_names_of_ours(text["injections"], stands_for, known)
        text["tags"] = "" if one.get("finds_none") else spelled(text["tags"])
        one["declares"] = bool(text["tags"])
        # Code of another language that is handed on as text: its names are looked for in it.
        code = {n: to for n, to in handed_on(text["injections"])[0].items() if all(map(self.is_code.get, to))}
        if code:
            # A template's family is that of the code inside, first of a language whose names are looked up: Ruby's, not HTML's.
            inner = Counter(sorted(l for to in code.values() for l in to))
            one["code_in"], first = sorted(code), max(inner, key=lambda l: (l in self.declares, inner[l]))
            if one.get("kind") != "programming":
                one["family"] = self.family.get(first, first)
        if "family" in row:
            one["family"] = self.family[pack_name(name)] = row["family"]
        one["indexed"] = row.get("indexed", one["declares"] or bool(code) or holds_code(one, text["highlights"]))
        if inside := [n for n in inside if n != pack_name(name)]:
            one["inside"] = inside
        said = NOTICE.format(rev=self.helix_rev[:12])
        pack = {f"{k}.scm": (said + t.strip() + "\n") for k, t in text.items() if t.strip() and (k != "tags" or one["declares"])}
        return pack, wasm, tree


def tried(home, name, at):
    """How many of the sample's lines with a word in them have a colour, and how many there are."""
    code = home.home / "tried" / pack_name(name)
    shutil.copytree(at, code)

    def run(*args):
        return subprocess.run(args, env=home.env, cwd=code, capture_output=True, text=True, errors="replace").stdout

    run("git", "init", "-q")
    empty = run("git", "commit-tree", "-m", "x", run("git", "write-tree").strip()).strip()
    run("git", "add", "-Af")
    run("git", "commit", "-qm", "sample")
    # Each sample is in a folder, so this is all of them.
    files = REAL["coloured"](run(home.app, "highlight", f"{empty}..HEAD", "/"))
    had = [one for lang, _, lines in files if lang == pack_name(name) for one in lines]
    return len(had), sum(had)


def declared(home, name, at):
    """How many declarations its query finds in all the samples there are."""
    code = home.home / "declared" / pack_name(name)
    shutil.copytree(at, code)
    subprocess.run(["git", "init", "-q"], env=home.env, cwd=code)
    files = [str(f.relative_to(at)) for f in sorted(at.rglob("*")) if f.is_file()]
    said = [subprocess.run([home.app, "intel", "symbols", f], env=home.env, cwd=code, capture_output=True, text=True, errors="replace").stdout for f in files]
    return sum(int(found[1]) for found in map(re.compile(r" · +(\d+) declarations?").search, said) if found)


def install(home, folder):
    done = subprocess.run([home.app, "packs", "install", folder, "--yes"], env=home.env, cwd=home.code, capture_output=True, text=True)
    if done.returncode:
        raise LeftOut("the app cannot read it: " + (done.stderr.strip().splitlines() or ["?"])[-1].removeprefix("Error: ")[:200])


# ---- made.toml, which is written by nobody but this

FIELDS = ["title", "linguist", "kind", "git", "rev", "folder", "grammar", "files", "read_as", "not_said", "lost", "licence", "sources_sha256", "parser_sha256",
          "bytes", "declares", "finds_none", "indexed", "code_in", "family", "inside", "sample", "coloured", "names", "pack_sha256", "release", "ours", "left_out"]


def written(rows, hand_rows, number, helix_rev, linguist_rev):
    out = ["# Written by `scripts/packs-lists.py --bless` from Helix's and Linguist's lists. What is said by hand is in rows.toml.",
           "", f"number = {number}", f'helix = "{helix_rev}"', f'linguist = "{linguist_rev}"']
    for name, one in rows.items():
        out += ["", f"[languages.{quoted(name)}]"]
        out += [f"{f} = {quoted(one[f])}" for f in FIELDS if f in one and one[f] not in ([], None)]
    for name, one in sorted(hand_rows.items()):
        out += ["", f"[ours.{quoted(name)}]", *[f"{f} = {quoted(v)}" for f, v in one.items()]]
    return "\n".join(out) + "\n"


def take(helix, rows):
    """Helix's queries as they are, those they inherit too, with its licence beside them."""
    into = LISTS / "helix"
    shutil.rmtree(into, ignore_errors=True)
    texts, todo = {}, [name for name, one in rows.items() if "left_out" not in one]
    helix.prefetch([p for p in helix.files if p.startswith("runtime/queries/") and p.endswith(tuple(f"/{k}.scm" for k in QUERIES))])
    for name in todo:
        for kind in QUERIES:
            path = f"runtime/queries/{name}/{kind}.scm"
            if path in helix.files and path not in texts:
                texts[path] = helix.read(path).decode()
                for found in re.findall(r";+\s*inherits\s*:?\s*([a-z_,()-]+)", texts[path]):
                    todo += [n for n in found.split(",") if n not in todo]
    for path, text in texts.items():
        at = into / path.removeprefix("runtime/queries/")
        at.parent.mkdir(parents=True, exist_ok=True)
        at.write_text(text)
    (into / "LICENSE").write_bytes(helix.read("LICENSE"))


TOOLS = ROOT / "crates/core/src/intel/exact/listed.toml"
TOLD = """# Written by `scripts/packs-lists.py --tools`, by nobody's hand: the languages' own tools that a person may have, as Helix's
# languages.toml has them (https://github.com/helix-editor/helix, at {rev}), under the Mozilla Public License 2.0:
# https://mozilla.org/MPL/2.0/. Of the tools themselves there is nothing here. One that answers no click, or that fetches
# what it runs, is left out by packs/lists/rows.toml. How a row is used: `listed.rs`.
"""


def over(said, ours):
    """What Helix tells a tool, with what rows.toml says instead."""
    if not isinstance(said, dict) or not isinstance(ours, dict):
        return ours
    return said | {key: over(said.get(key), value) for key, value in ours.items()}


def tools(helix, rows, left_out, told, quiet):
    """For each language of ours the tools of Helix's list, the first that is there being the one that is asked."""
    servers, languages, used = helix["language-server"], {}, {}
    # The one that has the language's own name says what the protocol calls it.
    for lang in sorted(helix["language"], key=lambda l: rows[l["name"]].get("ours", pack_name(l["name"])) != l["name"]):
        name, one = lang["name"], rows[lang["name"]]
        if "left_out" in one and "ours" not in one:
            continue
        its = [s if isinstance(s, str) else s["name"] for s in lang.get("language-servers", [])]
        its = [s for s in its if s in servers and s not in left_out]
        if not its:
            continue
        said = lang.get("language-id", name)
        to = languages.setdefault(one.get("ours", pack_name(name)), {"called": said, "tools": [], "roots": [], "also": {}})
        for key, more in [("tools", its), ("roots", lang.get("roots", []))]:
            to[key] += [m for m in more if m not in to[key]]
        if said != to["called"]:
            to["also"] |= {e: said for e in lang.get("file-types", []) if isinstance(e, str)}
        used |= {s: servers[s] for s in its}
    if unknown := set(left_out) - set(servers) | (set(told) | set(quiet)) - set(used):
        sys.exit(f"rows.toml speaks of tools that the list does not have: {', '.join(sorted(unknown))}")
    out = []
    for name, one in sorted(languages.items()):
        out += ["", f"[languages.{quoted(name)}]", *[f"{k} = {quoted(one[k])}" for k in ["called", "tools", "roots"] if one[k]]]
        out += ["also = { " + ", ".join(f"{quoted(e)} = {quoted(i)}" for e, i in sorted(one["also"].items())) + " }"] if one["also"] else []
    for name, one in sorted(used.items()):
        out += ["", f"[tools.{quoted(name)}]", f"program = {quoted(one['command'])}"]
        out += [f"args = {quoted(one['args'])}"] if one.get("args") else []
        config = over(one.get("config"), told.get(name, one.get("config")))
        out += [f"settings = {quoted(json.dumps(config, separators=(',', ':')))}"] if config is not None else []
        out += [f"settles_secs = {quiet[name]}"] if name in quiet else []
    return "\n".join(out) + "\n", len(languages), len(used)


def take_tools(by_hand, rows):
    helix = Tree(HELIX, by_hand["helix"], WORK / "git" / f"helix@{by_hand['helix'][:12]}")
    text, languages, its = tools(tomllib.loads(helix.read("languages.toml").decode()), rows, by_hand["tools"], by_hand["told"], by_hand["quiet"])
    TOOLS.write_text(TOLD.format(rev=by_hand["helix"][:12]) + text)
    print(f"{its} tools for {languages} languages: {TOOLS.relative_to(ROOT)}")


def built_by_hand(clang):
    """The packs of packs/ours with their parsers, as scripts/packs-ours.py builds them: they are in the list too."""
    recipes = tomllib.loads((HAND / "recipes.toml").read_text())

    def one(name):
        at, work = WORK / "ours" / name, WORK / "build" / f"ours-{name}"
        shutil.rmtree(at, ignore_errors=True)
        shutil.copytree(HAND / name, at, ignore=shutil.ignore_patterns("sample*"))
        want, kept = tomllib.loads((HAND / name / "pack.toml").read_text())["parser_sha256"], WORK / "built" / f"ours-{name}.wasm"
        if not kept.is_file() or OURS["sha256"](kept.read_bytes()) != want:
            shutil.rmtree(work, ignore_errors=True)
            data = OURS["build"](name, recipes[name], clang, work)
            if OURS["sha256"](data) != want:
                sys.exit(f"{name} did not come out as the bytes packs/ours/{name}/pack.toml names")
            kept.write_bytes(data)
        shutil.copy(kept, at / "parser.wasm")
        return {f.name: f.read_bytes() for f in at.iterdir() if f.name != "LICENSE"}

    (WORK / "built").mkdir(exist_ok=True)
    with ThreadPoolExecutor(8) as pool:
        return dict(zip(recipes, pool.map(one, recipes)))


def numbered(files, had, number):
    """The pack at the number it last changed in, which is its version and the release its parser is a file of."""
    bare = {f: re.sub(rb'(?m)^version = .*', b'version = "0"', d) if f == "pack.toml" else d for f, d in files.items()}
    sha = digest(bare)
    release = had["release"] if had.get("pack_sha256") == sha else number
    return {"pack_sha256": sha, "release": release}, bare | {"pack.toml": bare["pack.toml"].replace(b'version = "0"', b'version = "%d"' % release)}


def lay_out(to, number, languages, licences):
    """What is put out: the parsers that changed, the list, and whose work they are."""
    shutil.rmtree(to, ignore_errors=True)
    to.mkdir(parents=True)
    rows, sums, texts = [], "", ""
    for name, (title, inside, release, files) in sorted(languages.items()):
        rows.append({"title": title, "release": release} | ({"inside": inside} if inside else {})
                    | {"pack": {f: d.decode() for f, d in sorted(files.items()) if f != "parser.wasm"}})
        if release == number:
            file = f"tree-sitter-{name}.wasm"
            (to / file).write_bytes(files["parser.wasm"])
            sums += f"{OURS['sha256'](files['parser.wasm'])}  {file}\n"
            texts += licences[name] + "\n\n"
    text = json.dumps({"format": 1, "languages": rows}, ensure_ascii=False, separators=(",", ":"))
    (to / "languages.json").write_text(text)
    (to / "SHA256SUMS").write_text(sums + f"{OURS['sha256'](text.encode())}  languages.json\n")
    (to / "LICENSES.txt").write_text(texts + "The colours of the languages say themselves where they are from.\n")


def from_makers(entry):
    """A language of packs/catalog.toml that has no folder in packs/: what its makers put out, at the pins there."""
    def fetched(url, sha=None):
        with urllib.request.urlopen(url) as r:
            data = r.read()
        if sha and OURS["sha256"](data) != sha:
            sys.exit(f"{url} is not the file packs/catalog.toml names")
        return data

    at, git = f"https://raw.githubusercontent.com/{entry['repo']}/{entry['rev']}/", f"https://github.com/{entry['repo']}"
    files = {f"{kind}.scm": fetched(at + entry[kind], entry[f"{kind}_sha256"]) for kind in QUERIES if kind in entry}
    files["parser.wasm"] = fetched(f"{git}/releases/download/{entry['release']}/{entry['wasm']}", entry["wasm_sha256"])
    said = {k: entry[k] for k in ("name", "version", "grammar")} | {"parser_sha256": entry["wasm_sha256"]}
    said |= {k: entry[k] for k in ("extensions", "indexed", "note")}
    source = {"git": git, "release": entry["release"], "rev": entry["rev"], "license": entry["license"]}
    lines = ["format = 1", *(f"{k} = {quoted(v)}" for k, v in said.items()), "", "[source]", *(f"{k} = {quoted(v)}" for k, v in source.items())]
    return files | {"pack.toml": ("\n".join(lines) + "\n").encode(), "LICENSE": fetched(at + "LICENSE")}


def of_the_app(made, licences, ours):
    """What packs/inside holds, by language: the parser of each, and all of its pack where that has no other folder."""
    out = {name: files | {"LICENSE": licences[name].encode()} for name, files in made.items()}
    out |= {name: {"parser.wasm": files["parser.wasm"]} for name, files in ours.items()}
    out |= {at.parent.name: {"parser.wasm": at.read_bytes()} for at in ROOT.glob("packs/*/parser.wasm")}
    catalog = tomllib.loads((ROOT / "packs/catalog.toml").read_text())["pack"]
    return out | {entry["name"]: from_makers(entry) for entry in catalog if "pack" not in entry}


def differ(files, at):
    """The files of one language's folder that are not as they should be: a parser by what it unpacks to."""
    from compression import zstd  # Of Python 3.14, and only who builds packs needs it.

    def has(file):
        kept = at / (f"{file}.zst" if file == "parser.wasm" else file)
        if not kept.is_file():
            return None
        return zstd.decompress(kept.read_bytes()) if file == "parser.wasm" else kept.read_bytes()

    return [file for file, data in files.items() if has(file) != data]


def put_inside(languages):
    """Writes only what is another one now: whoever changes one parser changes one file of it in git."""
    from compression import zstd

    for gone in {at.name for at in INSIDE.glob("*")} - set(languages):
        shutil.rmtree(INSIDE / gone)

    def one(name):
        at, files = INSIDE / name, languages[name]
        at.mkdir(parents=True, exist_ok=True)
        for file in differ(files, at):
            packed = file == "parser.wasm"
            (at / (f"{file}.zst" if packed else file)).write_bytes(zstd.compress(files[file], 22) if packed else files[file])
        for old in at.iterdir():
            if old.name.removesuffix(".zst") not in files:
                old.unlink()

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(one, languages))


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("name", nargs="*")
    ask.add_argument("--bless", action="store_true")
    ask.add_argument("--number", type=int, help="of the list, one more than the last that was put out")
    ask.add_argument("--tools", action="store_true", help="only write the tools that a person may have (listed.toml)")
    ask.add_argument("--to", type=Path, default=WORK / "release")
    asked = ask.parse_args()
    if asked.tools:
        (WORK / "home").mkdir(parents=True, exist_ok=True)
        return take_tools(tomllib.loads((LISTS / "rows.toml").read_text()), tomllib.loads((LISTS / "made.toml").read_text())["languages"])
    if not shutil.which("bwrap"):
        sys.exit("needs bwrap, the wall around the compiler")
    sdk = OURS["compiler"]().resolve().parent.parent
    (WORK / "home").mkdir(parents=True, exist_ok=True)
    by_hand = tomllib.loads((LISTS / "rows.toml").read_text())
    said = by_hand.get("languages", {})
    had = tomllib.loads((LISTS / "made.toml").read_text()) if (LISTS / "made.toml").is_file() else {}
    before, number = {n: {"files": []} | one for n, one in had.get("languages", {}).items()}, asked.number or had.get("number", 1)
    words = Tree(LINGUIST, by_hand["linguist"], WORK / "git" / f"linguist@{by_hand['linguist'][:12]}")
    if asked.bless:
        helix = Tree(HELIX, by_hand["helix"], WORK / "git" / f"helix@{by_hand['helix'][:12]}")
        names = linguist(words.read("lib/linguist/languages.yml").decode())
        rows, stands_for = chosen(tomllib.loads(helix.read("languages.toml").decode()), names, said)
        if not asked.name:
            take(helix, rows)
    else:
        rows, stands_for = before, {n: one["ours"] for n, one in before.items() if "ours" in one}
    if unknown := set(asked.name) - set(rows):
        sys.exit(f"the list has no {', '.join(sorted(unknown))}")
    todo = [n for n, one in rows.items() if "left_out" not in one and (not asked.name or n in asked.name)]
    hand = set(made_by_hand()[1].values())
    known = hand | {pack_name(n) for n, one in rows.items() if "left_out" not in one}
    maker, packs, trees, wrong = Maker(by_hand["helix"], sdk, rows, said), {}, {}, {}
    ours = {} if asked.name else built_by_hand(OURS["compiler"]())

    def make(name):
        one = rows[name]
        try:
            pack, wasm, trees[name] = maker.make(name, one, said.get(name, {}), stands_for, known)
            at = WORK / "packs" / pack_name(name)
            shutil.rmtree(at, ignore_errors=True)
            at.mkdir(parents=True)
            packs[name] = pack | {"parser.wasm": wasm, "pack.toml": manifest(name, one, "0").encode()}
            packs[name] = {f: d if isinstance(d, bytes) else d.encode() for f, d in packs[name].items()}
            for file, data in packs[name].items():
                (at / file).write_bytes(data)
        except (LeftOut, subprocess.TimeoutExpired) as e:
            wrong[name] = str(e)

    began = time.monotonic()
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(make, todo))
    print(f"built {len(packs)} of {len(todo)} in {time.monotonic() - began:.0f} s")
    shutil.rmtree(WORK / "homes", ignore_errors=True)
    homes = {}
    for name in packs:
        (WORK / "homes" / pack_name(name)).mkdir(parents=True)
    first = next(iter(packs), None)
    if first:
        homes[first] = REAL["Home"](WORK / "homes" / pack_name(first)).by_download()

    def look(name):
        one = rows[name]
        try:
            home = homes[first].another(WORK / "homes" / pack_name(name)) if name != first else homes[first]
            install(home, WORK / "packs" / pack_name(name))
            for inner in one.get("inside", []):
                for at in (WORK / "packs" / inner, ROOT / "packs" / inner, WORK / "ours" / inner):
                    if (at / "parser.wasm").is_file():
                        install(home, at)
            if not one["files"]:
                return  # Seen in the files it is written inside of.
            at, all_ = WORK / "samples" / pack_name(name), WORK / "all-samples" / pack_name(name)
            one["sample"] = samples(said.get(name, {}), one.get("linguist"), one["files"], words, trees[name], one.get("folder"), at, all_)
            (lines, coloured), one["names"] = tried(home, name, at), declared(home, name, all_) if one["declares"] else None
            one["coloured"] = f"{coloured}/{lines}"
            # A card would say "by name" of it, and nothing would ever be found.
            if one["names"] == 0:
                if not asked.bless:
                    raise LeftOut("it says it declares names, and finds none in its samples")
                one["finds_none"], one["names"] = True, None
                make(name)
            # Prose is plain in every editor; code is not.
            if coloured < (lines / 2 if one.get("kind", "programming") == "programming" else 1):
                raise LeftOut(f"it colours {coloured} of the {lines} lines of its sample")
        except LeftOut as e:
            wrong[name] = str(e)

    began = time.monotonic()
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(look, packs))
    print(f"tried in {time.monotonic() - began:.0f} s")
    while True:
        reached = {i for n, one in rows.items() if n in packs and n not in wrong for i in one.get("inside", [])} | decided()
        unreached = [n for n in packs if n not in wrong and not rows[n]["files"] and pack_name(n) not in reached and not asked.name]
        if not unreached:
            break
        for name in unreached:
            others = rows[name].get("read_as")
            wrong[name] = f"its files are read as {others}" if others else "its files are not told by their names alone"
    there = hand | {pack_name(n) for n in packs if n not in wrong}
    for name in todo:
        one = rows[name]
        if "inside" in one:
            one["inside"] = [n for n in one["inside"] if n in there]
        if name in wrong:
            one["left_out"] = wrong[name]
        print(f"{name:<22}{one.get('bytes', 0) / 1e6:6.2f} MB  {one.get('coloured', ''):<10}{one.get('names') or '':<6}{one.get('left_out', '')}")
    good = [n for n in todo if n not in wrong]
    if not asked.name:
        languages, hand_rows, licences = {}, {}, dict(maker.licences)
        for name in good:
            said_now, files = numbered(packs[name], had.get("languages", {}).get(name, {}), number)
            rows[name] |= said_now
            languages[pack_name(name)] = rows[name]["title"], rows[name].get("inside"), said_now["release"], files
            licences[pack_name(name)] = maker.licences[name]
        for name, files in ours.items():
            hand_rows[name], files = numbered(files, had.get("ours", {}).get(name, {}), number)
            title = next((o["title"] for o in rows.values() if o.get("ours") == name), name)
            inside = with_names_of_ours(files.get("injections.scm", b"").decode(), stands_for, known)[1]
            languages[name] = title, inside, hand_rows[name]["release"], files
            licences[name] = f"{name}: {tomllib.loads(files['pack.toml'].decode())['source']['git']}\n\n{(HAND / name / 'LICENSE').read_text()}"
        text = written(rows, hand_rows, number, by_hand["helix"], by_hand["linguist"])
        own = {pack_name(n) for n in good}
        in_app = of_the_app({n: files for n, (*_, files) in languages.items() if n in own}, licences, ours)
        if asked.bless:
            (LISTS / "made.toml").write_text(text)
            take(helix, rows)  # Again, without what was left out.
            put_inside(in_app)
            take_tools(by_hand, rows)
        elif wrong or text != (LISTS / "made.toml").read_text():
            print("it did not come out as made.toml says" + "".join(f"\n  {n}: {w}" for n, w in wrong.items()))
            return 1
        elif other := [f"{n}/{f}" for n, files in in_app.items() for f in differ(files, INSIDE / n)]:
            print(f"packs/inside is not what came out: {', '.join(other)}")
            return 1
        packed = sum(at.stat().st_size for at in INSIDE.glob("*/parser.wasm.zst"))
        print(f"{len(in_app)} languages in the app, {packed / 1e6:.1f} MB of packed parsers: packs/inside")
        lay_out(asked.to, number, languages, licences)
        print(f"{len(languages)} languages, {sum(len(f[3]['parser.wasm']) for f in languages.values()) / 1e6:.0f} MB of parsers, "
              f"{(asked.to / 'languages.json').stat().st_size / 1e6:.1f} MB of list: {asked.to}. Nothing was published: docs/packs.md")
    return bool(asked.name and wrong)


if __name__ == "__main__":
    sys.exit(main())
