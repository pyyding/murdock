"""python3 -m unittest discover -s upkeep (scripts/check.sh runs it). Nothing here uses the network."""

import io
import json
import subprocess
import sys
import tempfile
import unittest
import urllib.error
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path
from unittest import mock

import cve
import models
import upkeep

NOW = datetime(2026, 12, 13, 6, tzinfo=timezone.utc)


def lock(*packages, extra=""):
    return "".join(f'[[package]]\nname = "{n}"\nversion = "{v}"\nsource = "{cve.CRATES_IO}"\n' for n, v in packages) + (
        '[[package]]\nname = "murdock-core"\nversion = "0.1.0"\n' + extra
    )


def advisory(id, name, *events, aliases=(), informational=None, **more):
    return {
        "id": id, "aliases": list(aliases),
        "affected": [{
            "package": {"name": name, "ecosystem": "crates.io"},
            "ranges": [{"type": "SEMVER", "events": list(events)}],
            "database_specific": {"informational": informational},
        }], **more,
    }


class World:
    """OSV and crates.io, answering from what a test says is true."""

    def __init__(self, advisories, published, yanked=()):
        self.advisories = {a["id"]: a for a in advisories}
        self.published, self.yanked, self.asked = published, yanked, []

    def fetch(self, url, body=None):
        if url.endswith("/querybatch"):
            self.asked += [q["package"]["name"] for q in body["queries"]]
            return json.dumps({"results": [self.match(q) for q in body["queries"]]})
        if "/vulns/" in url:
            return json.dumps(self.advisories[url.rsplit("/", 1)[1]])
        name = url.rsplit("/", 1)[1]
        return "\n".join(
            json.dumps({"vers": v, "pubtime": f"{day}T05:00:00Z" if day else None, "yanked": v in self.yanked})
            for v, day in self.published[name].items()
        )

    def match(self, q):
        hit = [
            {"id": a["id"]} for a in self.advisories.values() for e in a["affected"]
            if e["package"]["name"] == q["package"]["name"] and ("version" not in q or cve.affects(e, q["version"]))
        ]
        return {"vulns": hit} if hit else {}

    def tools(self):
        return {"now": NOW, "advisories": cve.Advisories(self.fetch), "index": cve.Index(self.fetch)}


ZERO = {"introduced": "0.0.0-0"}


class Starting(unittest.TestCase):
    def test_an_old_python_is_told_which_one_it_needs(self):
        # 3.9 is a Mac's own, and has no tomllib.
        old = "import runpy, sys; sys.version_info = (3, 9); sys.modules['tomllib'] = None; runpy.run_path(sys.argv[1])"
        ran = subprocess.run([sys.executable, "-c", old, upkeep.__file__], capture_output=True, text=True)
        self.assertEqual(ran.stderr.strip(), "upkeep needs Python 3.11 or later")

    def test_a_host_that_is_busy_is_given_time(self):
        waits, answers = [], [429, 503, 200]

        def answer(request, timeout):
            code = answers.pop(0)
            if code != 200:
                raise urllib.error.HTTPError(request.full_url, code, "busy", {}, io.BytesIO())
            return io.BytesIO(b"here")

        with mock.patch("urllib.request.urlopen", answer), mock.patch("time.sleep", waits.append):
            self.assertEqual(cve.get("https://localhost/x"), "here")
            self.assertEqual(waits, [2, 10])
            for refused, most in (404, 0), (429, 2):
                answers[:], waits[:] = [refused] * 3, []
                with self.assertRaises(urllib.error.HTTPError):
                    cve.get("https://localhost/x")
                self.assertEqual(len(waits), most)


class Versions(unittest.TestCase):
    def test_order(self):
        rising = ["0.0.0-0", "0.1.0", "1.0.0-alpha.2", "1.0.0-alpha.10", "1.0.0-rc.1", "1.0.0", "1.0.9", "1.0.10"]
        self.assertEqual(sorted(reversed(rising), key=cve.order), rising)

    def test_compatible_is_the_caret_rule(self):
        self.assertTrue(cve.compatible("1.0.4", "1.9.0"))
        self.assertTrue(cve.compatible("0.3.1", "0.3.9"))
        for old, new in [("1.0.0", "2.0.0"), ("0.3.1", "0.4.0"), ("0.0.1", "0.0.2"), ("0.9.0", "1.0.0")]:
            self.assertFalse(cve.compatible(old, new), (old, new))

    def test_affects_reads_several_ranges(self):
        a = advisory("A", "x", {"introduced": "1.0.0"}, {"fixed": "1.2.0"}, {"introduced": "2.0.0"}, {"last_affected": "2.1.0"})
        covered = [v for v in ["0.9.0", "1.0.0", "1.1.9", "1.2.0", "2.0.0", "2.1.0", "2.1.1"] if cve.affects(a["affected"][0], v)]
        self.assertEqual(covered, ["1.0.0", "1.1.9", "2.0.0", "2.1.0"])


class Plan(unittest.TestCase):
    def plan(self, world, *packages):
        return cve.plan({"Cargo.lock": lock(*packages)}, 5, **world.tools())

    def test_takes_the_lowest_version_old_enough_that_clears_everything(self):
        w = World(
            [advisory("A", "x", ZERO, {"fixed": "1.0.2"}), advisory("B", "x", ZERO, {"fixed": "1.0.3"})],
            {"x": {"1.0.1": "2026-01-01", "1.0.2": "2026-11-01", "1.0.3": "2026-11-02", "1.0.4": "2026-11-03"}},
        )
        p = self.plan(w, ("x", "1.0.1"))
        self.assertEqual([(m["to"], m["clears"]) for m in p["ready"]], [("1.0.3", ["A", "B"])])
        self.assertEqual(p["young"], [])

    def test_a_fix_exactly_five_days_old_is_old_enough_and_one_day_less_is_not(self):
        fixed = [advisory("A", "x", ZERO, {"fixed": "1.0.2"})]
        for day, ready, young in [("2026-12-08", 1, 0), ("2026-12-09", 0, 1)]:
            p = self.plan(World(fixed, {"x": {"1.0.1": "2026-01-01", "1.0.2": day}}), ("x", "1.0.1"))
            self.assertEqual((len(p["ready"]), len(p["young"])), (ready, young), day)

    def test_a_young_version_that_clears_more_is_asked_about_beside_the_older_fix(self):
        w = World(
            [advisory("A", "x", ZERO, {"fixed": "1.0.2"}), advisory("B", "x", ZERO, {"fixed": "1.0.3"})],
            {"x": {"1.0.1": "2026-01-01", "1.0.2": "2026-11-01", "1.0.3": "2026-12-12"}},
        )
        p = self.plan(w, ("x", "1.0.1"))
        self.assertEqual([(m["to"], m["leaves"]) for m in p["ready"]], [("1.0.2", ["B"])])
        self.assertEqual([(m["to"], m["old_enough_on"]) for m in p["young"]], [("1.0.3", "2026-12-17")])

    def test_a_young_version_that_clears_no_more_is_not_asked_about(self):
        w = World(
            [advisory("A", "x", ZERO, {"fixed": "1.0.2"})],
            {"x": {"1.0.1": "2026-01-01", "1.0.2": "2026-11-01", "1.0.3": "2026-12-12"}},
        )
        self.assertEqual(self.plan(w, ("x", "1.0.1"))["young"], [])

    def test_yanked_and_prerelease_versions_are_not_fixes_and_no_time_counts_as_young(self):
        fixed = [advisory("A", "x", ZERO, {"fixed": "1.0.2-rc.1"})]
        w = World(fixed, {"x": {"1.0.1": "2026-01-01", "1.0.2-rc.1": "2026-10-01", "1.0.2": "2026-10-02"}}, yanked=["1.0.2"])
        self.assertEqual(self.plan(w, ("x", "1.0.1"))["stuck"], [{"lockfile": "Cargo.lock", "name": "x", "version": "1.0.1", "ids": ["A"]}])
        p = self.plan(World(fixed, {"x": {"1.0.1": "2026-01-01", "1.0.2": None}}), ("x", "1.0.1"))
        self.assertEqual((p["ready"], p["young"][0]["old_enough_on"]), ([], None))

    def test_the_same_defect_filed_twice_counts_once_and_a_notice_is_no_vulnerability(self):
        w = World(
            [
                advisory("GHSA-1", "x", ZERO, {"fixed": "1.0.2"}, aliases=["CVE-1"]),
                advisory("RUSTSEC-1", "x", ZERO, {"fixed": "1.0.2"}, aliases=["CVE-1"]),
                advisory("RUSTSEC-2", "y", ZERO, informational="unmaintained"),
                advisory("RUSTSEC-3", "y", ZERO, withdrawn="2026-01-01T00:00:00Z"),
            ],
            {"x": {"1.0.1": "2026-01-01", "1.0.2": "2026-11-01"}},
        )
        p = self.plan(w, ("x", "1.0.1"), ("y", "0.1.0"))
        self.assertEqual(p["ready"][0]["clears"], ["RUSTSEC-1"])
        self.assertEqual([n["id"] for n in p["notices"]], ["RUSTSEC-2"])

    def test_the_workspace_s_own_crates_are_never_sent(self):
        w = World([], {})
        self.plan(w, ("x", "1.0.1"))
        self.assertEqual(w.asked, ["x"])


class Gate(unittest.TestCase):
    MOVE = {"lockfile": "Cargo.lock", "name": "x", "from": "1.0.1", "to": "1.0.2", "clears": ["A"]}

    def world(self, *more):
        return World(
            [advisory("A", "x", ZERO, {"fixed": "1.0.2"}), *more],
            {"x": {"1.0.1": "2026-01-01", "1.0.2": "2026-11-01"}, "y": {"1.0.0": "2026-01-01", "1.0.1": "2026-12-12"}},
        )

    def gate(self, head, world=None, allowed=(), moves=None):
        base = lock(("x", "1.0.1"), ("y", "1.0.0"))
        return cve.gate({"Cargo.lock": base}, {"Cargo.lock": head}, [self.MOVE] if moves is None else moves, set(allowed), 5, **(world or self.world()).tools())

    def test_the_planned_move_passes(self):
        self.assertEqual(self.gate(lock(("x", "1.0.2"), ("y", "1.0.0"))), [])

    def test_a_young_version_pulled_along_is_refused_unless_a_person_said_yes(self):
        head = lock(("x", "1.0.2"), ("y", "1.0.1"))
        self.assertIn("y 1.0.1 was published 2026-12-12", self.gate(head)[0])
        self.assertEqual(self.gate(head, allowed=["y@1.0.1"]), [])

    def test_a_move_not_made_is_said(self):
        self.assertEqual(self.gate(lock(("x", "1.0.1"), ("y", "1.0.0"))), ["A still covers x 1.0.1"])

    def test_a_source_other_than_crates_io_is_refused(self):
        head = lock(("x", "1.0.2"), extra='[[package]]\nname = "y"\nversion = "1.0.0"\nsource = "git+https://example.com/y"\n')
        self.assertEqual(self.gate(head), ["y 1.0.0 comes from git+https://example.com/y, not crates.io"])

    def test_a_new_vulnerability_is_refused(self):
        w = self.world(advisory("B", "y", {"introduced": "1.0.1"}))
        self.assertIn("y 1.0.1 brings in B", self.gate(lock(("x", "1.0.2"), ("y", "1.0.1")), w, allowed=["y@1.0.1"]))


class Npm(unittest.TestCase):
    def lock(self, version, **more):
        tree = {
            "": {"name": "murdock-mobile", "version": "0.1.0"},
            "node_modules/@s/x": {"version": version, "resolved": f"{cve.NPM}/@s/x/-/x-{version}.tgz", "integrity": f"sha512-{version}"},
            "node_modules/a/node_modules/y": {"version": "1.0.0", "resolved": f"{cve.NPM}/y/-/y-1.0.0.tgz", "integrity": "sha512-y"},
        }
        return json.dumps({"lockfileVersion": 3, "packages": tree | more})

    def world(self):
        a = advisory("GHSA-9", "@s/x", ZERO, {"fixed": "2.0.1"})
        a["affected"][0]["package"]["ecosystem"] = "npm"
        # A crate of the same name is another thing.
        w = World([a], {})
        listed = {"versions": {"2.0.0": {}, "2.0.1": {}, "2.0.2": {}}, "time": {"2.0.0": "2026-01-01T00:00:00.000Z", "2.0.1": "2026-11-01T00:00:00.000Z", "2.0.2": "2026-12-12T00:00:00.000Z"}}
        fetch = w.fetch
        w.fetch = lambda url, body=None: json.dumps(listed) if url == f"{cve.NPM}/@s%2Fx" else fetch(url, body)
        return w

    def test_a_package_lock_is_read_with_the_same_rules(self):
        w = self.world()
        p = cve.plan({"apps/mobile/package-lock.json": self.lock("2.0.0")}, 5, **w.tools())
        self.assertEqual([(m["lockfile"], m["name"], m["to"]) for m in p["ready"]], [("apps/mobile/package-lock.json", "@s/x", "2.0.1")])
        self.assertEqual(sorted(set(w.asked)), ["@s/x", "y"])

    def test_the_gate_holds_it_to_age_and_source(self):
        path = "apps/mobile/package-lock.json"
        run = lambda head: cve.gate({path: self.lock("2.0.0")}, {path: head}, [], set(), 5, **self.world().tools())
        self.assertEqual(run(self.lock("2.0.1")), [])
        self.assertIn("published 2026-12-12", run(self.lock("2.0.2"))[0])
        odd = {"node_modules/z": {"version": "1.0.0", "resolved": "https://example.com/z.tgz"}}
        self.assertEqual(run(self.lock("2.0.1", **odd))[0], "z 1.0.0 comes from https://example.com/z.tgz, not npm")


class Models(unittest.TestCase):
    OFFERED = {"claude-opus-5-5": ["low", "high"], "claude-opus-5": ["low"], "claude-haiku-4-5-20251001": [], "claude-opus-4-8": []}

    def moved(self, path, text):
        return models.moved(path, text, models.newest(self.OFFERED), self.OFFERED)

    def test_the_newest_of_each_family(self):
        self.assertEqual(models.newest(self.OFFERED), {"opus": "claude-opus-5-5", "haiku": "claude-haiku-4-5-20251001"})

    def test_moves_within_a_family_and_never_back(self):
        text, moves = self.moved("a.toml", 'm = "claude-opus-5"\nn = "claude-opus-6"\no = "claude-sonnet-5"\np = "claude-opus-5-5"')
        self.assertEqual(text, 'm = "claude-opus-5-5"\nn = "claude-opus-6"\no = "claude-sonnet-5"\np = "claude-opus-5-5"')
        self.assertEqual([(m["line"], m["to"]) for m in moves], [(1, "claude-opus-5-5")])

    def test_an_effort_the_new_model_does_not_take_is_said(self):
        _, moves = self.moved("a.toml", 'model = "claude-opus-5"\neffort = "max"')
        self.assertIn("no effort 'max'", moves[0]["effort"])

    def test_an_already_dated_newest_stays(self):
        self.assertEqual(self.moved("a.toml", "claude-haiku-4-5-20251001")[1], [])


class Candidate(unittest.TestCase):
    def test_two_reviewers_asking_at_once_both_get_the_checkout(self):
        with tempfile.TemporaryDirectory() as at:
            run = lambda *a: subprocess.run(["git", "-C", f"{at}/repo", "-c", "user.name=t", "-c", "user.email=t@localhost", *a], check=True, capture_output=True, text=True).stdout.strip()
            subprocess.run(["git", "init", "-q", f"{at}/repo"], check=True)
            for n in range(300):
                Path(f"{at}/repo/{n}").write_text("x" * 2000)
            run("add", "-A")
            run("commit", "-q", "-m", "one")
            with mock.patch.multiple(upkeep, ROOT=Path(at, "repo"), CACHE=Path(at, "cache")), ThreadPoolExecutor(8) as many:
                trees = list(many.map(lambda _: upkeep.candidate("cve", run("rev-parse", "HEAD")), range(16)))
            self.assertEqual(len(set(trees)), 1)

    def test_a_plain_change_is_committed_without_an_agent(self):
        """Nothing to change is handed on rather than committed."""
        with tempfile.TemporaryDirectory() as at:
            repo = Path(at, "repo")
            repo.mkdir()
            run = lambda *args: subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True, text=True).stdout.strip()
            run("init", "-q", "-b", "main")
            run("config", "user.email", "t@example.com")
            run("config", "user.name", "T")
            (repo / "a.toml").write_text('model = "claude-opus-5"\n')
            run("add", "-A")
            run("commit", "-q", "-m", "one")
            run("remote", "add", "origin", str(repo))

            def update(tree, pins, offered, write):
                (tree / "a.toml").write_text('model = "claude-opus-5-5"\n')
                return [{"from": "claude-opus-5", "to": "claude-opus-5-5"}]

            settings = {"min_age_days": 5, "models": {"pins": ["a.toml"], "catalog_max_age_days": 7}}
            with (
                mock.patch.multiple(upkeep, ROOT=repo, CACHE=Path(at, "cache"), SETTINGS=settings, offered=lambda: []),
                mock.patch.object(upkeep.models, "update", update),
            ):
                made = upkeep.make("models", {"moves": [], "allowed": []})
                self.assertTrue(made["done"], made["note"])
                self.assertEqual(run("rev-parse", made["branch"]), made["commit"])
                self.assertEqual(run("diff", "--name-only", "main", made["commit"]), "a.toml")
                self.assertFalse(upkeep.make("cve", {"moves": [], "allowed": []})["done"])

    def test_an_unfinished_run_keeps_the_file_it_started_on(self):
        with tempfile.TemporaryDirectory() as at:
            to = Path(at, upkeep.WORKFLOW)
            to.write_text("old")
            with (
                mock.patch.multiple(upkeep, workflows_dir=lambda: Path(at), workflow_text=lambda: "new", main_checkout=lambda: at),
                mock.patch("builtins.print"),
            ):
                with mock.patch.object(upkeep, "unfinished", lambda: ["1 waiting murdock-cve"]):
                    upkeep.install()
                self.assertEqual(to.read_text(), "old")
                with mock.patch.object(upkeep, "unfinished", lambda: []):
                    upkeep.install()
                self.assertEqual(to.read_text(), "new")


if __name__ == "__main__":
    unittest.main()
