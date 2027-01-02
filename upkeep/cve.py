"""Known vulnerabilities in the lockfiles: what fixes them, and how old each fix is.

Reads every Cargo.lock and package-lock.json against OSV (which carries the RustSec and GitHub
advisories), and crates.io's and npm's own lists of versions. Only names and versions of published
packages are sent; what this repository builds itself is not.
"""

import json
import re
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timedelta, timezone

OSV = "https://api.osv.dev/v1"
INDEX = "https://index.crates.io"
NPM = "https://registry.npmjs.org"
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
CRATE = re.compile(r"^[A-Za-z0-9_-]{1,64}$")
PACKAGE = re.compile(r"^(@[a-z0-9._~-]{1,100}/)?[A-Za-z0-9._~-]{1,200}$")
# The lockfiles read, by file name, and what OSV calls the place their packages come from.
ECOSYSTEMS = {"Cargo.lock": "crates.io", "package-lock.json": "npm"}
# Lockfiles of a kind nothing here reads: said, so that one is never mistaken for clean.
UNREAD = {"pnpm-lock.yaml", "yarn.lock", "bun.lock", "bun.lockb", "Podfile.lock", "Package.resolved", "Gemfile.lock", "uv.lock", "poetry.lock", "go.sum"}
VERSION = re.compile(r"^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$")
ADVISORY = re.compile(r"^[A-Za-z0-9-]{1,64}$")


def get(url, body=None):
    request = urllib.request.Request(
        url,
        data=None if body is None else json.dumps(body).encode(),
        headers={"Content-Type": "application/json", "User-Agent": "cargo-lock-audit"},
    )
    for attempt in range(3):
        try:
            with urllib.request.urlopen(request, timeout=60) as answer:
                return answer.read().decode()
        except urllib.error.HTTPError as e:
            if e.code < 500 and e.code != 429 or attempt == 2:
                raise
        except (urllib.error.URLError, TimeoutError):
            if attempt == 2:
                raise
        time.sleep((2, 10)[attempt])


def order(version):
    """A key that sorts versions the way semver does."""
    if version == "0":
        version = "0.0.0-0"
    found = VERSION.match(version)
    if not found:
        raise ValueError(f"not a version: {version!r}")
    major, minor, patch, pre = found.groups()
    # A release sorts after its pre-releases, and a number before a word.
    tail = (1,) if pre is None else (0, tuple((0, int(p), "") if p.isdigit() else (1, 0, p) for p in pre.split(".")))
    return (int(major), int(minor), int(patch), tail)


def compatible(old, new):
    """Whether cargo takes `new` where `old` was asked for with a caret."""
    a, b = order(old), order(new)
    if a[0] or b[0]:
        return a[0] == b[0]
    if a[1] or b[1]:
        return a[1] == b[1]
    return a[2] == b[2]


def affects(entry, version):
    """Whether one `affected` entry of an advisory covers `version`."""
    at = order(version)
    if version in entry.get("versions", []):
        return True
    for spread in entry.get("ranges", []):
        if spread.get("type") not in ("SEMVER", "ECOSYSTEM"):
            continue
        inside = False
        events = [(order(v), kind) for event in spread["events"] for kind, v in event.items() if kind != "limit"]
        for where, kind in sorted(events, key=lambda e: e[0]):
            if kind == "introduced" and at >= where:
                inside = True
            elif kind == "fixed" and at >= where:
                inside = False
            elif kind == "last_affected" and at > where:
                inside = False
        if inside:
            return True
    return False


def ecosystem(path):
    return ECOSYSTEMS[path.rsplit("/", 1)[-1]]


def packages(path, lock):
    """{(name, version)} from the public registry, and every other source a lockfile names."""
    ours, other = set(), set()
    if not lock:
        return ours, other
    if ecosystem(path) == "npm":
        told = json.loads(lock)
        if told.get("lockfileVersion", 0) < 2:
            raise ValueError(f"{path} is an npm lockfile from before version 2")
        for where, p in told["packages"].items():
            if "node_modules/" not in where or p.get("link"):
                continue
            name, source = p.get("name") or where.rsplit("node_modules/", 1)[1], p.get("resolved")
            # One bundled inside another package has no address of its own.
            if source is None or source.startswith(f"{NPM}/"):
                ours.add((name, p["version"]))
            else:
                other.add((name, p.get("version", "?"), source))
        return ours, other
    for p in tomllib.loads(lock).get("package", []):
        source = p.get("source")
        if source == CRATES_IO:
            ours.add((p["name"], p["version"]))
        elif source:
            other.add((p["name"], p["version"], source))
    return ours, other


def origins(path, lock):
    """Each package of a lockfile with what it is fetched by: by its place in the tree for npm, by name and version for
    cargo. None where npm would not take it from the package's own address, or could not tell if it was changed."""
    if not lock:
        return {}
    if ecosystem(path) != "npm":
        return {(p["name"], p["version"], p.get("source")): p.get("checksum") for p in tomllib.loads(lock).get("package", [])}
    out = {}
    for where, p in json.loads(lock)["packages"].items():
        if "node_modules/" not in where:
            continue
        name, version = where.rsplit("node_modules/", 1)[1], p.get("version")
        own = p.get("name", name) == name and p.get("resolved") == f"{NPM}/{name}/-/{name.rsplit('/', 1)[-1]}-{version}.tgz" and not p.get("link")
        out[where, name, version] = p["integrity"] if own and p.get("integrity") else None
    return out


def question(eco, name, version=None):
    return {"package": {"name": name, "ecosystem": eco}} | ({"version": version} if version else {})


class Advisories:
    """The advisories on a set of packages, each fetched once."""

    def __init__(self, fetch=get):
        self.fetch = fetch
        self.by_id = {}

    def ids(self, queries):
        """OSV's ids per query, every page of each."""
        out = [set() for _ in queries]
        todo = [(i, q) for i, q in enumerate(queries)]
        while todo:
            batch, todo = todo[:500], todo[500:]
            answer = json.loads(self.fetch(f"{OSV}/querybatch", {"queries": [q for _, q in batch]}))["results"]
            if len(answer) != len(batch):
                raise RuntimeError("OSV answered a different number of questions than it was asked")
            for (i, q), result in zip(batch, answer):
                out[i] |= {v["id"] for v in result.get("vulns", [])}
                if result.get("next_page_token"):
                    todo.append((i, {**q, "page_token": result["next_page_token"]}))
        return out

    def read(self, id):
        if id not in self.by_id:
            if not ADVISORY.match(id):
                raise ValueError(f"not an advisory id: {id!r}")
            self.by_id[id] = json.loads(self.fetch(f"{OSV}/vulns/{urllib.parse.quote(id)}"))
        return self.by_id[id]

    def on(self, eco, name):
        """Every advisory on the package `name`, at any version."""
        (ids,) = self.ids([question(eco, name)])
        return [self.read(id) for id in sorted(ids)]


def merged(advisories, eco, name, version):
    """The advisories covering one version, one per defect: the same one is filed with RustSec and
    with GitHub. Returns (vulnerabilities, notices); a notice (unmaintained, unsound) has no fix to
    wait for and breaks nothing by itself."""
    groups = []
    for a in advisories:
        if a.get("withdrawn"):
            continue
        entries = [
            e
            for e in a.get("affected", [])
            if e["package"]["name"] == name and e["package"]["ecosystem"] == eco and affects(e, version)
        ]
        if not entries:
            continue
        names = {a["id"], *a.get("aliases", [])}
        notice = next((e["database_specific"]["informational"] for e in entries if (e.get("database_specific") or {}).get("informational")), None)
        same = [g for g in groups if g["names"] & names]
        group = {"names": set(names), "notice": notice, "filed": {a["id"]}}
        for g in same:
            groups.remove(g)
            group["names"] |= g["names"]
            group["filed"] |= g["filed"]
            group["notice"] = group["notice"] or g["notice"]
        groups.append(group)
    found, notices = [], []
    for g in groups:
        id = sorted(g["filed"], key=lambda i: (not i.startswith("RUSTSEC"), i))[0]
        (notices if g["notice"] else found).append((id, g["notice"]))
    return sorted(i for i, _ in found), sorted(notices)


class Index:
    """crates.io's index and npm's registry: each version of a package, when it was published and
    whether it stands. A version npm took down is simply not listed."""

    def __init__(self, fetch=get):
        self.fetch = fetch
        self.known = {}

    def versions(self, eco, name):
        if (eco, name) not in self.known:
            if not (PACKAGE if eco == "npm" else CRATE).match(name):
                raise ValueError(f"not a package name: {name!r}")
            read = self.npm if eco == "npm" else self.crate
            self.known[eco, name] = {v: at for v, at in read(name) if VERSION.match(v)}
        return self.known[eco, name]

    def crate(self, name):
        low = name.lower()
        where = {1: f"1/{low}", 2: f"2/{low}", 3: f"3/{low[0]}/{low}"}.get(len(low), f"{low[:2]}/{low[2:4]}/{low}")
        for line in self.fetch(f"{INDEX}/{where}").splitlines():
            if line:
                v = json.loads(line)
                yield v["vers"], {"published": when(v.get("pubtime")), "yanked": v["yanked"]}

    def npm(self, name):
        told = json.loads(self.fetch(f"{NPM}/{urllib.parse.quote(name, safe='@')}"))
        for v in told["versions"]:
            yield v, {"published": when(told.get("time", {}).get(v)), "yanked": False}


def when(text):
    return datetime.fromisoformat(text.replace("Z", "+00:00")) if text else None


def day(at):
    return at.date().isoformat()


def plan(locks, min_age_days, now=None, advisories=None, index=None):
    """What to do about every known vulnerability in `locks`, a lockfile's text by its path.

    `ready`: a version old enough fixes it. `young`: a version too young fixes what no older one
    does, so a person decides. `stuck`: nothing published fixes it. A package can be in both `ready`
    and `young` when an older version fixes only part.
    """
    now = now or datetime.now(timezone.utc)
    advisories, index = advisories or Advisories(), index or Index()
    ours = sorted((path, n, v) for path, lock in locks.items() for n, v in packages(path, lock)[0])
    hit = advisories.ids([question(ecosystem(path), n, v) for path, n, v in ours])
    out = {"ready": [], "young": [], "stuck": [], "notices": [], "checked": len(ours)}
    for (path, name, version), ids in zip(ours, hit):
        if not ids:
            continue
        eco = ecosystem(path)
        every = advisories.on(eco, name)
        found, notices = merged(every, eco, name, version)
        out["notices"] += [{"lockfile": path, "name": name, "version": version, "id": i, "kind": k} for i, k in notices]
        if not found:
            continue
        old_enough, too_young = [], []
        for to, at in index.versions(eco, name).items():
            if at["yanked"] or order(to) <= order(version) or (order(to)[3] != (1,) and order(version)[3] == (1,)):
                continue
            left, _ = merged(every, eco, name, to)
            cleared = [i for i in found if i not in left]
            if not cleared:
                continue
            move = {"lockfile": path, "name": name, "from": version, "to": to, "clears": cleared, "leaves": left, "compatible": compatible(version, to)}
            rank = (len(left), not move["compatible"], order(to))
            # A version the index gives no time for is treated as new: its age is not known.
            published = at["published"]
            move["published"] = day(published) if published else None
            move["old_enough_on"] = day(published + timedelta(days=min_age_days)) if published else None
            aged = published is not None and now - published >= timedelta(days=min_age_days)
            (old_enough if aged else too_young).append((rank, move))
        best = min(old_enough, key=lambda m: m[0], default=None)
        newer = min(too_young, key=lambda m: m[0], default=None)
        if best:
            out["ready"].append(best[1])
        if newer and (best is None or newer[0][0] < best[0][0]):
            out["young"].append(newer[1])
        if not best and not newer:
            out["stuck"].append({"lockfile": path, "name": name, "version": version, "ids": found})
    return out


def gate(base, head, moves, allowed, min_age_days, now=None, advisories=None, index=None):
    """What is wrong with moving the lockfiles from `base` to `head`, as sentences; both are a
    lockfile's text by its path. `allowed` are the `name@version` a person said yes to."""
    now = now or datetime.now(timezone.utc)
    advisories, index = advisories or Advisories(), index or Index()
    wrong = []
    for path in sorted({*base, *head}):
        eco = ecosystem(path)
        (was, was_other), (now_has, other) = packages(path, base.get(path)), packages(path, head.get(path))
        wrong += [f"{n} {v} comes from {s}, not {eco}" for n, v, s in sorted(other - was_other)]
        had, has = origins(path, base.get(path)), origins(path, head.get(path))
        kept = {(key[-2:] if eco == "npm" else key): told for key, told in had.items()}
        for key, told in has.items():
            (name, version), same = (key[-2:] if eco == "npm" else key[:2]), key[-2:] if eco == "npm" else key
            if eco == "npm" and told is None:
                wrong.append(f"{name} {version} in {path} is not fetched from its own address on npm, with a hash")
            elif same in kept and told != kept[same]:
                wrong.append(f"{name} {version} in {path} is another file than before, and its version is the same")
        for name, version in sorted(now_has - was):
            at = index.versions(eco, name).get(version)
            if at is None:
                wrong.append(f"{name} {version} is not on {eco}")
                continue
            if at["yanked"]:
                wrong.append(f"{name} {version} is yanked")
            if f"{name}@{version}" in allowed:
                continue
            if at["published"] is None:
                wrong.append(f"{name} {version} has no publish time, so its age is not known")
            elif now - at["published"] < timedelta(days=min_age_days):
                wrong.append(f"{name} {version} was published {day(at['published'])}, less than {min_age_days} days ago: pin an older one")

        def vulnerabilities(pkgs):
            pkgs = sorted(pkgs)
            hit = advisories.ids([question(eco, n, v) for n, v in pkgs])
            return {
                (n, v, i)
                for (n, v), ids in zip(pkgs, hit)
                if ids
                for i in merged([advisories.read(x) for x in sorted(ids)], eco, n, v)[0]
            }

        before = {(n, i) for n, _, i in vulnerabilities(was)}
        after = vulnerabilities(now_has)
        wrong += [f"{n} {v} brings in {i}" for n, v, i in sorted(after) if (n, i) not in before]
        for m in (m for m in moves if m["lockfile"] == path):
            for n, v, i in sorted(after):
                if n == m["name"] and i in m["clears"] and (v == m["from"] or compatible(m["from"], v)):
                    wrong.append(f"{i} still covers {n} {v}")
    return wrong
