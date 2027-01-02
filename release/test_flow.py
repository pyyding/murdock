"""python3 -m unittest discover -s release (scripts/check.sh runs it): cutting and shipping releases
in a repository made for the test, with an origin on the same disk. Nothing uses the network."""

import json
import os
import re
import subprocess
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path

import flow

HERE = Path(__file__).parent
CARGO = '[workspace]\nmembers = ["a"]\n\n[workspace.package]\nversion = "0.1.0"\nedition = "2024"\n'
LOCK = (
    '[[package]]\nname = "murdock"\nversion = "0.1.0"\ndependencies = [\n "murdock-x",\n]\n\n'
    '[[package]]\nname = "murdock-x"\nversion = "0.1.0"\n\n'
    '[[package]]\nname = "serde"\nversion = "0.1.0"\nsource = "registry"\n'
)


SET = (
    'manifest_url = "https://github.com/o/r/releases/latest/download/manifest.json"\n'
    'files_url = "https://github.com/o/r/releases/download/v{version}"\npublic_key = "k"\nteam_id = "t"\nrepository = ""\n'
)
# GitHub as `gh` shows it: everything set, the Mac online, and one rehearsal of the commit in `rehearsed`.
GH = """#!/usr/bin/env python3
import json, pathlib, sys
home = pathlib.Path(__file__).parent.parent
given = json.loads((home / "github.json").read_text())
at = " ".join(sys.argv[1:3])
if at == "secret list": print(json.dumps([{"name": n} for n in given["secrets"]]))
elif at == "variable list": print(json.dumps([{"name": n, "value": v} for n, v in given["variables"].items()]))
elif at == "variable get": print(given["variables"].get(sys.argv[3], "")) if sys.argv[3] in given["variables"] else sys.exit(1)
elif at == "repo view": print(json.dumps({"visibility": given["visibility"], "isEmpty": False}))
elif at == "run list": print(json.dumps([{"headSha": (home / "rehearsed").read_text().strip()}]))
elif at == "release list" and sys.argv[4] in given["releases"]:
    print(json.dumps([{"tagName": t, "isDraft": not when, "publishedAt": when} for t, when in given["releases"][sys.argv[4]].items()]))
elif at == "release list": sys.exit("no such repository")
elif sys.argv[1] == "api": print(given["online"])
"""


class Release(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.env = {
            **{k: v for k, v in os.environ.items() if not k.startswith("GIT_")},
            "PATH": f"{self.home / 'bin'}:{os.environ['PATH']}",
            "GIT_CONFIG_GLOBAL": str(self.home / "gitconfig"), "GIT_CONFIG_SYSTEM": "/dev/null",
        }
        (self.home / "gitconfig").write_text("[user]\nname = t\nemail = t@localhost\n[init]\ndefaultBranch = main\n")
        with (self.home / "gitconfig").open("a") as f:
            f.write(f'[url "{self.home}/origin"]\ninsteadOf = git@github.com:o/r.git\n')
        (self.home / "bin").mkdir()
        (self.home / "bin/gh").write_text(GH)
        (self.home / "bin/gh").chmod(0o755)
        self.github()
        self.repo = self.home / "repo"
        self.git("init", "-q", "--bare", str(self.home / "origin"), at=self.home)
        self.git("init", "-q", str(self.repo), at=self.home)
        self.git("remote", "add", "origin", "git@github.com:o/r.git")
        self.write("release/release.toml", SET)
        self.write("LICENSE", "MIT\n")
        self.write(".github/workflows/release.yml", "on: push\n")
        self.write("Cargo.toml", CARGO)
        self.write("Cargo.lock", LOCK)
        self.write("apps/mobile/app.json", '{ "expo": { "version": "0.1.0" } }\n')
        self.write("apps/mobile/package.json", '{ "version": "0.1.0", "x": { "version": "9.9.9" } }\n')
        self.write("apps/mobile/package-lock.json", '{ "version": "0.1.0", "packages": { "": { "version": "0.1.0" }, "y": { "version": "9.9.9" } } }\n')
        self.write("testdata/contract/next.json", "{}\n")
        self.write("release/notes/0.1.0.md", "# Murdock 0.1.0\n\n- The first\n")
        # What it says is tried where it is; here it passes, or not while `broken` is there.
        self.write("scripts/check.sh", "#!/bin/sh\necho check.sh >> ../ran\n[ ! -f ../broken ]\n")
        (self.repo / "scripts/check.sh").chmod(0o755)
        self.write("scripts/licences.py", "from pathlib import Path\nprint(Path('../asked').read_text() if Path('../asked').exists() else '')\n")
        self.land("Start")
        self.git("push", "-q", "-u", "origin", "main")
        (self.home / "rehearsed").write_text(self.git("rev-parse", "HEAD"))

    def github(self, **but):
        given = {"secrets": ["MURDOCK_SIGN_KEY", "MURDOCK_SIGN_PASSWORD"], "variables": {"MURDOCK_NOTARY_PROFILE": "p"}}
        (self.home / "github.json").write_text(json.dumps({**given, "visibility": "PUBLIC", "online": "self-hosted macOS", "releases": {"o/r": {}}, **but}))

    def mirror(self):
        """A second address every push goes to, as docs/release.md has it, with `origin`'s main in it."""
        self.git("clone", "-q", "--bare", str(self.home / "origin"), str(self.home / "old"), at=self.home)
        self.git("remote", "set-url", "--add", "--push", "origin", "git@github.com:o/r.git")
        self.git("remote", "set-url", "--add", "--push", "origin", str(self.home / "old"))

    def git(self, *args, at=None):
        done = subprocess.run(["git", *args], cwd=at or self.repo, env=self.env, text=True, capture_output=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout.strip()

    def write(self, path, text):
        (self.repo / path).parent.mkdir(parents=True, exist_ok=True)
        (self.repo / path).write_text(text)

    def land(self, subject, path=None, push=False):
        if path:
            self.write(path, subject)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", subject)
        if push:
            self.git("push", "-q", "origin", "HEAD:main")

    def flow(self, *args, code=0):
        done = subprocess.run(["python3", str(HERE / "flow.py"), *args], cwd=self.repo, env=self.env, text=True, capture_output=True)
        self.assertEqual(done.returncode, code, done.stdout + done.stderr)
        return done.stdout + done.stderr

    def out(self, version):
        """`version` cut, noted and shipped."""
        self.flow("cut", version)
        self.write(f"release/notes/{version}.md", f"# Murdock {version}\n\n- News\n")
        if self.git("status", "--porcelain"):
            self.land("Notes")
        self.flow("ship", "--yes")

    def published(self, hours, tag="v0.2.0", **others):
        """GitHub with `tag` published that many hours ago, beside two drafts and a release that is none of the app."""
        def ago(h):
            return (datetime.now(timezone.utc) - timedelta(hours=h)).strftime("%Y-%m-%dT%H:%M:%SZ")
        self.github(releases={"o/r": {"v0.9.0": None, "rehearsal": None, "packs-1": ago(0), "v0.1.0": ago(900), tag: ago(hours)}}, **others)

    def next_up(self, *cut):
        """0.2.0 is out, main went on, and `cut` made the next one ready to ship."""
        self.out("0.2.0")
        self.git("switch", "-q", "--detach", "origin/main")
        self.land("New work", "crates/new.rs", push=True)
        self.flow("cut", *cut)
        version = self.git("branch", "--show-current").removeprefix("release/")
        self.land(f"# Murdock {version}\n\n- News\n", f"release/notes/{version}.md")
        return version

    def at_origin(self, ref):
        return self.git("rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}", at=self.home / "origin")

    def test_the_first_release_is_the_version_that_is_written(self):
        self.assertIn("nothing was changed", self.flow("cut", "--dry-run"))
        self.assertEqual(self.git("branch", "--show-current"), "main")
        self.assertIn("0.1.0 on release/0.1.0", self.flow("cut"))
        self.assertTrue((self.repo / "testdata/contract/0.1.0.json").exists())
        self.assertIn("- The first", (self.repo / "release/notes/0.1.0.md").read_text())

    def test_a_cut_bumps_ours_alone_and_drafts_what_a_user_could_notice(self):
        self.out("0.1.0")
        self.git("switch", "-q", "main")
        self.git("pull", "-q", "--ff-only", "origin", "main")
        self.land("A thing people see", "crates/a.rs")
        self.land("A page about it", "docs/a.md", push=True)
        self.flow("cut")
        self.assertEqual(self.git("branch", "--show-current"), "release/0.2.0")
        self.assertIn('version = "0.2.0"', (self.repo / "Cargo.toml").read_text())
        lock = (self.repo / "Cargo.lock").read_text()
        self.assertEqual(lock.count("0.2.0"), 2)
        self.assertIn('name = "serde"\nversion = "0.1.0"', lock)
        for path, n in [("app.json", 1), ("package.json", 1), ("package-lock.json", 2)]:
            text = (self.repo / "apps/mobile" / path).read_text()
            self.assertEqual((text.count("0.2.0"), text.count("0.1.0")), (n, 0), path)
        notes = (self.repo / "release/notes/0.2.0.md").read_text()
        self.assertIn("- A thing people see", notes)
        self.assertNotIn("A page about it", notes)
        self.assertNotIn("Start", notes)
        self.assertIn(flow.DRAFT, notes)

    def test_a_cut_again_finishes_and_never_touches_the_notes(self):
        self.flow("cut", "0.2.0")
        # Stopped halfway, with the notes being written.
        self.write("Cargo.toml", CARGO)
        self.write("release/notes/0.2.0.md", "# Mine\n")
        self.flow("cut")
        self.assertEqual((self.repo / "release/notes/0.2.0.md").read_text(), "# Mine\n")
        self.assertIn('version = "0.2.0"', (self.repo / "Cargo.toml").read_text())
        self.assertEqual(self.git("status", "--porcelain"), "")
        head = self.git("rev-parse", "HEAD")
        self.flow("cut")
        self.assertEqual(self.git("rev-parse", "HEAD"), head)
        # A fix on the branch that moved the contract: kept as it is now.
        self.land('{"a":1}\n', "testdata/contract/next.json")
        self.flow("cut")
        self.assertEqual((self.repo / "testdata/contract/0.2.0.json").read_text(), '{"a":1}\n')

    def test_other_work_in_the_checkout_stops_it(self):
        self.write("Cargo.toml", CARGO + "# mine\n")
        self.assertIn("uncommitted changes in Cargo.toml", self.flow("cut", code=1))

    def test_ship_says_first_and_then_tags_and_goes_back_to_main(self):
        self.flow("cut")
        self.assertIn("tags", self.flow("ship", code=3))
        self.assertEqual(self.git("tag"), "")
        self.git("switch", "-q", "--detach", "origin/main")
        self.land("Main went on", "crates/b.rs", push=True)
        self.git("switch", "-q", "release/0.1.0")
        # Main has work the release has not: a merge is checked by whoever makes it.
        main = self.at_origin("main")
        self.assertIn("git merge v0.1.0", self.flow("ship", "--yes"))
        head = self.git("rev-parse", "HEAD")
        self.assertEqual((self.at_origin("v0.1.0"), self.at_origin("main")), (head, main))
        self.git("switch", "-q", "-c", "back", "origin/main")
        self.git("merge", "-q", "--no-edit", "release/0.1.0")
        self.git("push", "-q", "origin", "HEAD:main")
        # The whole check ran once for the one commit, and shipping or cutting again changes nothing.
        self.git("switch", "-q", "release/0.1.0")
        main = self.at_origin("main")
        self.assertIn("main has 0.1.0", self.flow("ship", "--yes"))
        self.assertEqual(self.at_origin("main"), main)
        self.assertIn("nothing to cut", self.flow("cut"))
        self.assertEqual((self.home / "ran").read_text().count("check.sh"), 1)

    def test_a_main_that_waited_takes_the_branch_as_it_is(self):
        self.out("0.2.0")
        self.assertEqual(self.at_origin("main"), self.git("rev-parse", "HEAD"))

    def test_each_thing_that_is_missing_is_named(self):
        self.flow("cut")
        for but, said in [
            ({"secrets": ["MURDOCK_SIGN_KEY"]}, "missing  secret MURDOCK_SIGN_PASSWORD"),
            ({"variables": {}}, "missing  variable MURDOCK_NOTARY_PROFILE"),
            ({"visibility": "PRIVATE"}, "missing  o/r is public"),
            ({"online": "self-hosted Linux"}, "missing  the Mac that builds"),
            # The files go elsewhere, and the address every copy is given for good does not follow.
            ({"variables": {"MURDOCK_NOTARY_PROFILE": "p", "RELEASES_REPO": "o/files"}}, "missing  manifest_url is where"),
        ]:
            self.github(**but)
            self.assertIn(said, self.flow("check", "--ci", code=1))
            self.flow("ship", "--yes", code=1)
        self.github()
        (self.home / "asked").write_text("x, MPL-2.0: why\n")
        self.assertIn("missing  every licence that asks more has the owner's answer", self.flow("check", "--ci", code=1))
        (self.home / "asked").unlink()
        self.assertNotIn("missing", self.flow("check", "--ci"))
        self.land("on: something else", ".github/workflows/release.yml")
        self.assertIn("rehearse it", self.flow("check", "--ci", code=1))

    def test_the_workflow_looks_at_what_it_was_given(self):
        self.flow("cut")
        self.env |= {"GITHUB_REPOSITORY": "o/r", "HAS_MURDOCK_SIGN_KEY": "true", "HAS_MURDOCK_NOTARY_PROFILE": "true", "HAS_MURDOCK_SIGN_PASSWORD": "false"}
        self.assertIn("missing  secret MURDOCK_SIGN_PASSWORD", self.flow("gate", "v0.1.0", code=1))
        self.env["HAS_MURDOCK_SIGN_PASSWORD"] = "true"
        self.flow("gate", "v0.1.0")
        self.flow("gate", "")
        self.assertIn("missing  tag v0.1.1", self.flow("gate", "v0.1.1", code=1))
        self.github(visibility="PRIVATE")
        self.assertIn("missing  o/r is public", self.flow("gate", "v0.1.0", code=1))
        self.assertIn("enough for a rehearsal", self.flow("gate", ""))

    def test_a_fix_that_main_has_not_stops_the_next_release(self):
        self.out("0.2.0")
        self.git("switch", "-q", "--detach", "origin/main")
        self.land("New work", "crates/new.rs", push=True)
        self.flow("cut", "--from", "v0.2.0")
        self.land("The fix", "crates/fix.rs")
        self.write("release/notes/0.2.1.md", "# Murdock 0.2.1\n\n- Fixed\n")
        self.land("Notes")
        self.assertIn("nothing else is cut", self.flow("ship", "--yes"))
        self.assertIn("origin/main does not have 0.2.1", self.flow("cut", "0.3.0", code=1))
        self.git("switch", "-q", "-c", "back", "origin/main")
        self.git("merge", "-q", "--no-edit", "v0.2.1")
        self.git("push", "-q", "origin", "HEAD:main")
        self.flow("cut", "0.3.0")
        # One left lying from before does not go out after it.
        self.write("release/notes/0.3.0.md", "# Murdock 0.3.0\n\n- News\n")
        self.land("Notes")
        self.git("branch", "release/0.2.2", "v0.2.1")
        self.flow("ship", "--yes")
        self.git("switch", "-q", "release/0.2.2")
        self.write("Cargo.toml", CARGO.replace("0.1.0", "0.2.2"))
        self.land("Late")
        self.assertIn("0.2.2 is lower than 0.3.0", self.flow("ship", "--yes", code=1))

    def test_a_second_release_waits_for_a_day_to_pass(self):
        self.next_up()
        self.published(23)
        for args in [[], ["--yes"]]:
            said = self.flow("ship", *args, code=1)
            self.assertIn("v0.2.0 was published less than 24 hours ago", said)
            self.assertIn("cut --from v0.2.0", said)
            when = re.search(r"may go from (\d\d \w{3} \d\d:\d\d)", said)[1]
            next_one = (datetime.now(timezone.utc) + timedelta(hours=1)).astimezone()
            self.assertIn(when, [f"{next_one + timedelta(minutes=m):%d %b %H:%M}" for m in (-1, 0, 1)])
        self.assertNotIn("v0.3.0", self.git("tag"))
        self.published(24)
        self.flow("ship", "--yes")
        # Out today itself, it is still finished by the same command.
        self.published(0, "v0.3.0")
        self.assertIn("main has 0.3.0", self.flow("ship", "--yes"))

    def test_a_release_by_hand_from_main_is_no_fix_whatever_it_is_called(self):
        self.next_up("0.2.1")
        self.published(1)
        said = self.flow("ship", "--yes", code=1)
        self.assertIn("at most one release", said)
        # Its number is taken by this branch, so the way past it names the next.
        self.flow(*re.search(r"release\.sh (cut .*?)`", said)[1].split())
        self.land("# Murdock 0.2.2\n\n- Fixed\n", "release/notes/0.2.2.md")
        self.flow("ship", "--yes")
        self.assertFalse((self.repo / "crates/new.rs").exists())

    def test_the_next_version_is_no_fix_where_main_stood_still(self):
        self.out("0.2.0")
        self.flow("cut", "0.3.0")
        self.land("# Murdock 0.3.0\n\n- News\n", "release/notes/0.3.0.md")
        self.published(1)
        self.assertIn("at most one release", self.flow("ship", "--yes", code=1))

    def test_a_fix_to_a_bad_release_does_not_wait(self):
        self.assertEqual(self.next_up("--from", "v0.2.0"), "0.2.1")
        self.published(1)
        self.flow("ship", "--yes")
        # CI failed: withdrawn, mended and shipped again, with main having the first try by now.
        self.git("switch", "-q", "-c", "back", "origin/main")
        self.git("merge", "-q", "--no-edit", "v0.2.1")
        self.git("push", "-q", "origin", "HEAD:main")
        self.git("push", "-q", "--delete", "origin", "v0.2.1")
        self.git("switch", "-q", "release/0.2.1")
        self.land("Mended", "crates/fix.rs")
        self.flow("cut")
        self.flow("ship", "--yes")
        self.assertEqual(self.at_origin("v0.2.1"), self.git("rev-parse", "HEAD"))

    def test_a_host_that_does_not_say_when_stops_it(self):
        self.flow("cut")
        self.github(releases={})
        self.assertIn("GitHub does not say when", self.flow("ship", "--yes", code=1))
        self.assertEqual(self.git("tag"), "")

    def test_the_day_is_counted_where_the_files_go(self):
        self.next_up()
        self.write("release/release.toml", SET.replace("o/r", "o/files"))
        self.land("Files elsewhere")
        self.git("push", "-q", "origin", "HEAD")
        (self.home / "rehearsed").write_text(self.git("rev-parse", "HEAD"))
        elsewhere = {"MURDOCK_NOTARY_PROFILE": "p", "RELEASES_REPO": "o/files"}
        self.published(1, variables=elsewhere, secrets=["MURDOCK_SIGN_KEY", "MURDOCK_SIGN_PASSWORD", "RELEASES_TOKEN"])
        self.assertIn("the last release at o/files", self.flow("ship", code=1))

    def test_a_version_withdrawn_and_tagged_again_is_taken_by_another_clone(self):
        self.flow("cut")
        self.flow("ship", "--yes")
        self.git("tag", "-f", "v0.1.0", "HEAD~1")
        self.assertIn("nothing to cut", self.flow("cut"))

    def test_a_file_nobody_added_stops_it(self):
        self.flow("cut")
        self.write("crates/new.rs", "")
        self.assertIn("crates/new.rs", self.flow("ship", "--yes", code=1))

    def test_a_tag_that_never_left_is_made_again(self):
        self.flow("cut")
        self.git("tag", "v0.1.0")
        self.land("A fix", "crates/fix.rs")
        self.flow("cut")
        self.flow("ship", "--yes")
        self.assertEqual(self.at_origin("v0.1.0"), self.git("rev-parse", "HEAD"))

    def test_a_second_address_gets_everything_and_is_never_behind_in_silence(self):
        self.mirror()
        self.flow("cut")
        self.flow("ship", "--yes")
        for ref in ["main", "v0.1.0"]:
            self.assertEqual(self.git("rev-parse", f"{ref}^{{commit}}", at=self.home / "old"), self.at_origin(ref))
        self.git("remote", "set-url", "--add", "--push", "origin", str(self.home / "gone"))
        self.assertIn("gone does not answer", self.flow("cut"))
        # A machine that only knows the old address landed something there.
        self.git("switch", "-q", "--detach")
        self.land("Only there", "crates/there.rs")
        self.git("push", "-q", str(self.home / "old"), "HEAD:main")
        self.git("switch", "-q", "main")
        self.assertIn("another machine still pushes there", self.flow("cut", "0.2.0", code=1))

    def test_what_is_not_right_is_not_tagged(self):
        self.flow("cut")
        (self.home / "broken").touch()
        self.flow("ship", "--yes", code=1)
        self.assertEqual(self.git("tag"), "")
        self.git("switch", "-q", "main")
        self.assertIn("not release/0.1.0", self.flow("ship", code=1))

    def test_a_main_that_refuses_says_why(self):
        self.flow("cut", "0.2.0")
        hook = self.home / "origin/hooks/update"
        hook.write_text('#!/bin/sh\n[ "$1" != refs/heads/main ] || { echo "main wants a pull request"; exit 1; }\n')
        hook.chmod(0o755)
        self.write("release/notes/0.2.0.md", "# Murdock 0.2.0\n\n- News\n")
        self.land("Notes")
        self.assertIn("main wants a pull request", self.flow("ship", "--yes", code=1))
        self.assertTrue(self.at_origin("v0.2.0"))

    def test_a_version_never_changes_and_never_goes_down(self):
        self.out("0.2.0")
        self.assertIn("is lower than 0.2.0", self.flow("cut", "0.1.5", code=1))
        self.land("Too late", "crates/c.rs")
        self.assertIn("is out already", self.flow("cut", "0.2.0", code=1))
        self.assertIn("at another commit", self.flow("ship", "--yes", code=1))

    def test_a_fix_to_what_is_out_leaves_mains_new_work_behind(self):
        self.out("0.2.0")
        self.git("switch", "-q", "main")
        self.git("pull", "-q", "--ff-only", "origin", "main")
        self.land("Half done", "crates/half.rs", push=True)
        self.assertIn("release/0.2.1", self.flow("cut", "--from", "v0.2.0"))
        self.assertFalse((self.repo / "crates/half.rs").exists())
        self.assertIn("there is no v9.9.9", self.flow("cut", "--from", "v9.9.9", code=1))


class Versions(unittest.TestCase):
    def test_which_comes_next(self):
        self.assertEqual(flow.pick(None, None, [], "0.1.0"), "0.1.0")
        self.assertEqual(flow.pick(None, None, {"0.9.0": "a", "0.10.3": "b"}, "0.1.0"), "0.11.0")
        self.assertEqual(flow.pick(None, "0.10.3", ["0.10.3"], "0.1.0"), "0.10.4")
        self.assertEqual(flow.pick("v1.0.0", None, ["0.10.3"], "0.1.0"), "1.0.0")
        for bad in ["1.0", "0.2.0-beta", "soon"]:
            with self.assertRaises(flow.Refused):
                flow.pick(bad, None, [], "0.1.0")

    def test_a_github_address(self):
        for url in ["git@github.com:o/r.git", "https://github.com/o/r", "ssh://git@github.com/o/r.git"]:
            self.assertEqual(flow.slug(url), "o/r")
        self.assertIsNone(flow.slug("git@bitbucket.org:o/r.git"))


class Packs(unittest.TestCase):
    def test_a_release_of_language_packs_is_none_of_the_app(self):
        """docs/packs.md: its tag starts no release, and is no version."""
        workflow = (HERE.parent / ".github/workflows/release.yml").read_text()
        tags = re.search(r"^ +tags: (\[.*\])$", workflow, re.M)
        self.assertEqual(json.loads(tags[1]), ["v*"])
        self.assertNotIn("branches:", workflow.split("jobs:")[0])


def unpinned(workflow):
    """The lines that bring in an action or an image, but for an action in the one way that is allowed."""
    allowed = re.compile(r"\s*(- )?uses: [\w./-]+@[0-9a-f]{40} # v\d+\.\d+\.\d+")
    brings = re.compile(r"""\buses\b|\b(container|image)\b["']?\s*:|"[^"]*\\[xuU][^"]*"\s*:""")
    return [line for line in workflow.splitlines() if not line.lstrip().startswith("#") and brings.search(line) and not allowed.fullmatch(line)]


class Workflows(unittest.TestCase):
    def test_every_action_is_pinned_to_a_commit(self):
        """A version tag can be moved to other code by whoever holds the action."""
        for file in sorted((HERE.parent / ".github").rglob("*.y*ml")):
            self.assertEqual(unpinned(file.read_text()), [], file.name)

    def test_it_sees_one_however_it_is_written(self):
        for line in (
            "- uses: a/b@v1", "- {uses: a/b@v1}", '- "uses": a/b@v1', "- 'uses' : a/b@v1", "uses : a/b@v1", "- uses: a/b@" + "0" * 40, "uses: ./mine",
            "uses: >-", "uses: docker://alpine:3", "container: alpine:latest", "  image: alpine", '"container": {image: alpine}', '- "\\x75ses": a/b@v1', "- ? uses",
        ):
            self.assertEqual(len(unpinned(f"steps:\n  {line}\n")), 1, line)
        self.assertEqual(unpinned("  # uses nothing\n  - uses: a/b@" + "0" * 40 + " # v1.2.3\n"), [])
