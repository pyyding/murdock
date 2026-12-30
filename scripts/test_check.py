import contextlib
import io
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import unittest.mock
from pathlib import Path


sys.path.insert(0, str(Path(__file__).resolve().parent))


from by_path import load

check, tests = load("check.py"), load("run-tests.py")
PASSED = "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured"


class Folder(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.at = Path(temp.name).resolve()


class Tests(Folder):
    def program(self, name, script):
        path = self.at / f"{name}-0123456789abcdef"
        path.write_text(f"#!/bin/sh\n{script}\n")
        path.chmod(0o755)
        return {"command": [str(path)], "cwd": str(self.at), "env": {"GIVEN": name}}

    def run_all(self, *jobs, took=None, laws=None):
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            ok = tests.run_all(list(jobs), 4, {} if took is None else took, laws=laws)
        return ok, said.getvalue()

    def beside_a_build(self, last, now, built=True, script=False):
        """The tests run beside a build that names `now` only after the program in `last` has started."""
        kept, facts = self.at / "tests.json", self.at / "facts.json"
        kept.write_text(json.dumps(last))
        said = [{"reason": "build-script-executed", "package_id": "ours", "env": [[k, v] for j in now for k, v in j["env"].items()]}]
        said += [{"reason": "compiler-artifact", "package_id": "ours" if script else "", "executable": j["command"][0]} for j in now]
        facts.write_text("".join(json.dumps(fact) + "\n" for fact in said))

        def build():
            for _ in range(300):
                if (self.at / "started").exists():
                    break
                time.sleep(0.1)
            if built:
                (self.at / "built").touch()
                (self.at / "new").write_text(json.dumps(now))
                os.replace(self.at / "new", kept)
            with open(facts, "a") as f:
                f.write(json.dumps({"reason": "build-finished", "success": built}) + "\n")

        builder = threading.Thread(target=build)
        builder.start()
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            ok = tests.run_all([], 4, {}, tests.Built(kept, facts))
        builder.join()
        return ok, said.getvalue()

    def test_a_built_program_starts_before_the_build_ends_and_runs_once(self):
        ready = self.program("ready", f"touch started; echo run >> ran; echo '{PASSED}'")
        late = self.program("late", f"echo '{PASSED}'")
        ok, said = self.beside_a_build([ready], [ready, late])
        self.assertTrue(ok, said)
        self.assertEqual((self.at / "ran").read_text(), "run\n")
        self.assertIn("4 tests passed in 2 programs", said)

    def test_a_program_cargo_starts_another_way_now_runs_again_and_only_that_counts(self):
        script = f"touch started; echo $GIVEN >> ran; [ $GIVEN = new ] && echo '{PASSED}'"
        old = self.program("moved", script)
        ok, said = self.beside_a_build([old], [{**old, "env": {"GIVEN": "new"}}])
        self.assertTrue(ok, said)
        self.assertEqual((self.at / "ran").read_text(), "moved\nnew\n")
        self.assertIn("again, as cargo starts it now: moved", said)
        self.assertIn("2 tests passed in 1 programs", said)

    def test_a_program_starts_with_what_its_build_script_says_now(self):
        old = self.program("app", f"touch started; echo $GIVEN >> ran; echo '{PASSED}'")
        ok, said = self.beside_a_build([old], [{**old, "env": {"GIVEN": "new"}}], script=True)
        self.assertTrue(ok, said)
        self.assertEqual((self.at / "ran").read_text(), "new\n")

    def test_a_program_that_starts_its_packages_program_waits_for_the_build(self):
        app = {**self.program("cli", f"[ -e built ] && echo '{PASSED}'"), "env": {"CARGO_BIN_EXE_app": "app"}}
        ready = self.program("ready", f"touch started; echo '{PASSED}'")
        ok, said = self.beside_a_build([app, ready], [app, ready], built="built")
        self.assertTrue(ok, said)

    def test_tests_of_refs_in_tables_are_left_out_aloud_where_git_has_none(self):
        for knows, says in ((129, "LEFT OUT  ref_tables"), (128, "2 tests passed in 1 programs"), (0, "2 tests passed in 1 programs")):
            job = self.program("ref_tables", f"echo '{PASSED}'")
            old = self.at / f"old-{knows}"
            old.mkdir()
            Path(self.program("git", f"exit {knows}")["command"][0]).rename(old / "git")
            with self.subTest(knows=knows), unittest.mock.patch.dict(os.environ, PATH=f"{old}:{os.environ['PATH']}"):
                ok, said = self.run_all(job)
                self.assertTrue(ok, said)
                self.assertIn(says, said)

    def test_no_result_counts_after_a_build_that_failed(self):
        ready = self.program("ready", f"touch started; echo '{PASSED}'")
        ok, said = self.beside_a_build([ready], [ready], built=False)
        self.assertFalse(ok, said)
        self.assertIn("the build failed", said)

    def test_a_run_that_is_told_to_end_ends_and_says_nothing_of_its_tests(self):
        # check.sh ends the tests when their build fails. They took the signal for their own and went on, one test failed.
        told = self.program("told", "touch started; exec sleep 60")
        caller = self.at / "caller.py"
        caller.write_text(
            "import os, runpy, signal, sys, threading, time\n"
            f"run_all = runpy.run_path({str(Path(__file__).with_name('run-tests.py'))!r})['run_all']\n"
            "def end():\n"
            "    while not os.path.exists('started'): time.sleep(0.01)\n"
            "    os.kill(os.getpid(), signal.SIGTERM)\n"
            "threading.Thread(target=end).start()\n"
            f"print('it went on:', run_all([{told!r}], 1, {{}}))\n"
        )
        ran = subprocess.run([sys.executable, caller], cwd=self.at, capture_output=True, text=True, timeout=50)
        self.assertEqual((ran.returncode, ran.stdout.count("it went on")), (-signal.SIGTERM, 0), ran.stdout + ran.stderr)

    def test_a_run_told_to_end_twice_ends(self):
        # `kill -- -GROUP` tells it, and so does `just`: the second came while the first held the lock, and it hung.
        running, killed = tests.Running(), []

        class Child:
            def kill(self):
                killed.append(1)
                if len(killed) == 1:
                    running.stop()

        running.now.add(Child())
        told = threading.Thread(target=running.stop, daemon=True)
        told.start()
        told.join(5)
        self.assertFalse(told.is_alive(), "it waits for itself")

    def test_a_run_told_to_end_again_while_it_cleans_up_leaves_no_folder(self):
        caller = self.at / "caller.py"
        caller.write_text(
            "import os, pathlib, runpy, shutil, signal, sys\n"
            f"run = runpy.run_path({str(Path(__file__).with_name('run-tests.py'))!r})['run']\n"
            "told = lambda *_, **__: os.kill(os.getpid(), signal.SIGTERM)\n"
            "remove = shutil.rmtree\n"
            "shutil.rmtree = lambda folder, **how: (print(folder), told(), remove(folder, **how))\n"
            "run.__globals__['run_all'] = told\n"
            "run(pathlib.Path('jobs.json'))\n"
        )
        (self.at / "jobs.json").write_text("[]")
        ran = subprocess.run([sys.executable, "-u", caller], cwd=self.at, capture_output=True, text=True, timeout=50)
        folder = Path(ran.stdout.strip())
        self.addCleanup(shutil.rmtree, folder, ignore_errors=True)
        self.assertEqual((ran.returncode, folder.name[:6], folder.exists()), (128 + signal.SIGTERM, "tests-", False), ran.stderr)

    def test_a_test_that_is_switched_off_and_forgotten_fails_the_run(self):
        ok, said = self.run_all(self.program("off", f"echo 'test a ... ignored, slow'; echo '{PASSED}'"))
        self.assertFalse(ok, said)
        self.assertIn("a is switched off and names no entry", said)

    def test_a_program_that_cannot_be_started_fails_the_run(self):
        gone = {**self.program("gone", f"echo '{PASSED}'"), "cwd": str(self.at / "no-such-folder")}
        ok, said = self.run_all(self.program("good", f"echo '{PASSED}'"), gone)
        self.assertFalse(ok, said)
        self.assertIn("FAILED: gone", said)

    def test_no_room_for_what_a_program_says_fails_the_run_and_the_rest_still_run(self):
        real, made = tests.tempfile.TemporaryFile, []

        def no_room(*a, **k):
            made.append(1)
            if len(made) > 3:
                raise OSError(28, "No space left on device")
            return real(*a, **k)

        tests.tempfile.TemporaryFile = no_room
        self.addCleanup(setattr, tests.tempfile, "TemporaryFile", real)
        jobs = [self.program(f"good{n}", f"echo '{PASSED}'") for n in range(3)]
        jobs += [self.program(f"bad{n}", "exit 1") for n in range(6)]
        ok, said = self.run_all(*jobs)
        self.assertFalse(ok, said)
        self.assertEqual(len(made), 9, said)
        self.assertIn("6 tests passed in 9 programs", said)

    def test_an_error_while_reading_the_build_leaves_no_thread_waiting(self):
        class Broken:
            def early(self, stopped):
                raise RuntimeError("cut off")
                yield

        before = threading.active_count()
        with self.assertRaises(RuntimeError), contextlib.redirect_stdout(io.StringIO()):
            tests.run_all([], 4, {}, Broken())
        self.assertEqual(threading.active_count(), before)

    def test_a_test_is_given_what_is_listed_and_what_cargo_says_and_no_more(self):
        callers = {"A_TOKEN_OF_THE_CALLERS": "x", "HOME": "/home/x", "DISPLAY": ":0", "LANG": "de_DE.UTF-8", tests.LIBRARIES: "/x", "PROPTEST_CASES": "5"}
        before = dict(os.environ)
        self.addCleanup(lambda: (os.environ.clear(), os.environ.update(before)))
        os.environ.update(callers)
        ok, said = self.run_all(self.program("p", f"env > given; echo '{PASSED}'"))
        self.assertTrue(ok, said)
        given = dict(line.split("=", 1) for line in (self.at / "given").read_text().splitlines() if "=" in line)
        self.assertEqual(callers.keys() & given.keys(), {"PROPTEST_CASES"})
        self.assertEqual((given["PATH"], given["GIVEN"]), (os.environ["PATH"], "p"))

    def test_what_a_test_can_be_asked_by_the_environment_is_given_to_it(self):
        # Left out of the list, `NAME=1 just test` would do nothing and not say so.
        asked = re.compile(r'env::var(?:_os)?\("(\w+)"\)')
        crates = Path(__file__).resolve().parent.parent / "crates"
        names = {n for at in crates.glob("**/tests/**/*.rs") for n in asked.findall(at.read_text())}
        self.assertIn("PROPTEST_CASES", names)
        # What a test says to a copy of itself, and what no test may have.
        its_own = {"OFF", "LOGS", "HOW", "HOME", "XDG_CONFIG_HOME", "OUT_DIR"}
        self.assertEqual([n for n in sorted(names - its_own) if not tests.GIVEN.fullmatch(n)], [], "add it to GIVEN in run-tests.py")

    def test_all_pass_side_by_side(self):
        # Each passes only once all four have started: a wall clock fails on a busy machine.
        together = f"touch started-$GIVEN; for _ in $(seq 300); do [ $(ls started-* | wc -l) = 4 ] && exec echo '{PASSED}'; sleep 0.1; done; exit 1"
        took = {}
        jobs = [self.program(f"t{n}", together) for n in range(4)]
        ok, said = self.run_all(*jobs, took=took)
        self.assertTrue(ok, said)
        self.assertIn("8 tests passed in 4 programs", said)
        self.assertEqual(set(took), {"t0", "t1", "t2", "t3"})

    def test_a_long_programs_tests_each_run_once_on_their_own(self):
        script = (
            'case "$*" in "--list --format terse") printf "a: test\\nm::b: test\\n"; exit;; esac\n'
            "echo \"$*\" >> ran; echo 'test result: ok. 1 passed; 0 failed; 0 ignored'"
        )
        took = {"long": 60}
        ok, said = self.run_all(self.program("long", script), took=took)
        self.assertTrue(ok, said)
        self.assertEqual(sorted((self.at / "ran").read_text().splitlines()), ["--exact a", "--exact m::b"])
        self.assertIn("2 tests passed in 1 programs", said)
        self.assertEqual(set(took), {"long", "long a", "long m::b"})

    def laws(self, holds, laws, took=None):
        """A program with the laws `m::new` and `m::old`; `holds` says in shell if a run of `m::new` does."""
        script = (
            'case "$*" in "--list --format terse") printf "m::new: test\\nm::old: test\\n"; exit;; esac\n'
            f'n=$(mktemp run-XXXXXX); echo "$*" > "$n"\ncase "$*" in *new*) {holds} || {{ echo "test result: FAILED. 0 passed; 1 failed; 0 ignored"; exit 101; }};; esac\n'
            f"echo '{PASSED}'"
        )
        job = {**self.program("oracle_x", script), "cwd": str(self.at / "crates/core")}
        Path(job["cwd"]).mkdir(parents=True)
        ok, said = self.run_all(job, laws=laws, took=took)
        return ok, said, sorted(p.read_text().strip() for p in Path(job["cwd"]).glob("run-*"))

    def test_a_changed_law_runs_ten_times_and_no_other_does(self):
        ok, said, ran = self.laws("true", {"crates/core/tests/oracle_x.rs": ["new"]})
        self.assertTrue(ok, said)
        self.assertEqual(ran, ["", *["--exact m::new"] * 9])
        self.assertIn("2 tests passed in 1 programs", said, "a run over again is no other test")

    def test_a_law_that_holds_by_chance_fails_the_run(self):
        # Only the first to make the folder fails.
        ok, said, _ = self.laws('! mkdir first 2>/dev/null', {"crates/core/tests/oracle_x.rs": ["new"]}, took={"oracle_x": 60})
        self.assertFalse(ok, said)
        self.assertIn("it holds by chance: 9 of its 10 runs here passed", said)

    def test_a_law_that_never_holds_is_told_once(self):
        ok, said, ran = self.laws("false", {"crates/core/tests/oracle_x.rs": ["new"]}, took={"oracle_x": 60})
        self.assertEqual((ok, ran.count("--exact m::new"), said.count("---- oracle_x m::new")), (False, 10, 1), said)
        self.assertNotIn("by chance", said)

    def test_a_law_too_fast_to_have_a_time_runs_ten_times(self):
        ok, said, ran = self.laws("true", {"crates/core/tests/oracle_x.rs": ["new"]}, took={"oracle_x": 0.1, "oracle_x m::new": 0.0})
        self.assertEqual((ok, ran.count("--exact m::new")), (True, 9), said)

    def test_long_laws_run_again_less_often(self):
        took = {"oracle_x": 200, "oracle_x m::new": 150}
        ok, said, ran = self.laws("true", {"crates/core/tests/oracle_x.rs": ["new"]}, took=took)
        self.assertEqual((ok, ran.count("--exact m::new"), took["oracle_x"] < 5), (True, 1 + 2, True), said)

    def test_a_law_in_the_source_is_looked_for_there_and_one_nobody_has_is_said(self):
        laws = {"crates/core/src/x.rs": ["new"], "crates/core/tests/oracle_y.rs": ["old"]}
        ok, said, ran = self.laws("true", laws)
        self.assertEqual((ok, ran.count("--exact m::new"), ran.count("--exact m::old")), (True, 9, 0), said)
        self.assertIn("not run again, as no test program here has it: old (crates/core/tests/oracle_y.rs)", said)

    def test_one_failure_fails_and_is_told_last(self):
        bad = self.program("bad", "echo it broke in $GIVEN; echo 'test result: FAILED. 0 passed; 1 failed; 0 ignored'; exit 101")
        ok, said = self.run_all(bad, self.program("good", f"echo '{PASSED}'"))
        self.assertFalse(ok)
        self.assertIn("it broke in bad", said[said.index("---- bad ----") :])
        self.assertTrue(said.rstrip().endswith("FAILED: bad"), said)

    def test_a_test_program_runs_on_the_smallest_stack(self):
        ok, said = self.run_all(self.program("small", f'[ "$RUST_MIN_STACK" = 524288 ] && echo \'{PASSED}\''))
        self.assertTrue(ok, said)

    def test_a_program_that_leaves_before_its_result_fails(self):
        self.assertFalse(self.run_all(self.program("quits", "exit 0"))[0])
        self.assertFalse(self.run_all(self.program("dies", f"echo '{PASSED}'; kill -9 $$"))[0])

    def test_a_name_no_test_has_is_no_pass(self):
        self.assertFalse(self.run_all(self.program("empty", "echo 'test result: ok. 0 passed; 0 failed; 0 ignored'"))[0])


class Files(Folder):
    def setUp(self):
        super().setUp()
        self.repo = self.at / "repo"
        self.repo.mkdir()
        self.git("init", "-q")
        self.write("same", "1")
        self.write("other", "1")
        self.git("add", "-A")
        self.git("-c", "user.name=n", "-c", "user.email=e@localhost", "commit", "-qm", "one")
        self.was, check.HERE = check.HERE, self.repo
        self.addCleanup(lambda: setattr(check, "HERE", self.was))

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.repo, check=True, capture_output=True)

    def write(self, name, text):
        (self.repo / name).write_text(text)

    def test_the_name_of_the_files_is_of_the_files_as_they_are(self):
        first = check.files_tree()
        self.write("new", "not added")
        untracked = check.files_tree()
        self.write("other", "2")
        self.assertEqual(len({first, untracked, check.files_tree()}), 3)
        (self.repo / "new").unlink()
        self.write("other", "1")
        self.assertEqual(check.files_tree(), first)

    def test_only_what_the_rust_half_has_no_part_in_is_quick(self):
        for apart in ("scripts/log.sh", "scripts/test_check.py", "evals/design/run.py", ".claude/PSTACK.md", "AGENTS.md",
                      "crates/desktop/AGENTS.md", "docs/oracle.md", "apps/mobile/src/ui/theme.ts"):
            self.assertFalse(check.part_of_the_rust_half(apart, "../docs/cli.md"), apart)
        for part in ("scripts/check.py", "scripts/own-display.sh", "scripts/guard/Xvfb", "docs/cli.md", "crates/core/src/lib.rs",
                     "Cargo.lock", "justfile", "packs/rust/README.md", "testdata/README.md", "apps/mobile/src/api/types.ts", "new.sh"):
            self.assertTrue(check.part_of_the_rust_half(part, "../docs/cli.md"), part)

    def test_what_the_rust_half_runs_is_never_quick(self):
        said = Path(check.__file__).read_text()
        half = said[said.index("def with_rust(") : said.index("def bring_back(")]
        scripts = set(re.findall(r"\./(scripts/[\w.-]+)", half))
        self.assertGreater(len(scripts), 5)
        for script in scripts:
            self.assertTrue(check.part_of_the_rust_half(script, ""), script)

    def test_one_file_of_the_rust_half_makes_it_the_full_check(self):
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")
        self.assertFalse(check.quick_is_enough())
        self.write("AGENTS.md", "1")
        self.assertTrue(check.quick_is_enough())
        self.write("other", "2")
        self.assertFalse(check.quick_is_enough())

    def test_only_what_differs_is_written(self):
        tree = self.at / "tree"
        check.put(check.files_tree(), tree)
        was = {n: (tree / n).stat().st_mtime_ns for n in ("same", "other")}
        (tree / "left").write_text("by a test")
        self.write("other", "2")
        self.write("new", "n")
        check.put(check.files_tree(), tree)
        self.assertEqual((tree / "same").stat().st_mtime_ns, was["same"])
        # An older content coming back is a change too: cargo goes by dates.
        self.assertGreater((tree / "other").stat().st_mtime_ns, was["other"])
        self.assertEqual(sorted(p.name for p in tree.iterdir()), [".git", "new", "other", "same"])

    def test_a_failing_cases_seed_comes_back(self):
        tree = self.at / "tree"
        check.put(check.files_tree(), tree)
        (tree / "law.proptest-regressions").write_text("cc 1")
        (tree / "junk").write_text("")
        with contextlib.redirect_stdout(io.StringIO()):
            check.bring_back(tree)
        self.assertEqual((self.repo / "law.proptest-regressions").read_text(), "cc 1")
        self.assertFalse((self.repo / "junk").exists())

    def test_a_broken_folder_is_made_again(self):
        tree = self.at / "tree"
        tree.mkdir()
        (tree / "junk").write_text("")
        check.put(check.files_tree(), tree)
        self.assertFalse((tree / "junk").exists())


class Prune(Folder):
    def test_what_a_check_used_stays(self):
        build = self.at / "debug/build"

        def unit(path, age=0):
            (build / path / "out").mkdir(parents=True)
            (build / path / "out/it").write_text(path)
            os.utime(build / path, (time.time() - age,) * 2)
            return str(build / path / "out/it")

        used = unit("murdock-core/used", 9e5)
        program = unit("murdock/program")
        unit("murdock-core/stale")
        unit("serde/today")
        unit("serde/old", 2e5)
        script = str(Path(unit("serde/script", 2e5)).parent)
        shown = self.at / "debug/murdock"
        os.link(program, shown)
        facts = self.at / "facts"
        lines = [{"filenames": [used]}, {"filenames": [str(shown)]}, {"out_dir": script}, {"success": True}]
        facts.write_text("running 0 tests\n" + "\n".join(map(json.dumps, lines)))
        with contextlib.redirect_stdout(io.StringIO()):
            check.prune(self.at, [facts])
        left = sorted(f"{p.parent.name}/{p.name}" for p in build.glob("*/*"))
        self.assertEqual(left, ["murdock-core/used", "murdock/program", "serde/script", "serde/today"])

    def test_a_build_that_said_nothing_removes_nothing(self):
        (self.at / "debug/build/murdock/unit").mkdir(parents=True)
        (self.at / "facts").write_text("")
        with self.assertRaises(SystemExit):
            check.prune(self.at, [self.at / "facts"])
        self.assertTrue((self.at / "debug/build/murdock/unit").exists())


class Steps(Folder):
    """check.sh with each step a line of shell; `bad` are the ones that fail."""

    def setUp(self):
        super().setUp()
        self.step = check.Step
        self.addCleanup(setattr, check.Step, "steps", check.Step.steps)

    def run_check(self, *bad, first=()):
        """`first` names for a step what has to be there before it goes on, such as `clippy.began`."""
        self.step.steps = []
        test, order = self, []

        class Step(self.step):
            def __init__(self, name, command, at, env=None, facts=None):
                order.append((name, sorted(s.name for s in check.Step.running)))
                wait = f"for _ in $(seq 300); do [ -e '{dict(first).get(name, '.')}' ] && break; sleep 0.1; done"
                own = f": >'{name}.began'; {wait}; echo said by {name}; : >'{name}.ended'"
                super().__init__(name, ["sh", "-c", f"{own}; {'exit 3' if name in bad else ':'}"], test.at)

        def stand_in(name, value):
            self.addCleanup(setattr, check, name, getattr(check, name))
            setattr(check, name, value)

        self.brought_back = []
        stand_in("Step", Step)
        stand_in("against", lambda tree: ("", ""))
        stand_in("bring_back", self.brought_back.append)
        stand_in("CI", False)  # GitHub sets it, and there the check takes no "passed" from before.
        stand_in("has_display", lambda: True)
        stand_in("can_lint_for_mac", lambda: True)
        for name in ("prune", "keep_for_worktrees"):
            stand_in(name, lambda *_: None)
        self.seeded = []
        stand_in("start_from_seed", lambda out: self.seeded.append((out, order[:])))
        stand_in("git", lambda *_, **__: "")
        stand_in("files_tree", lambda: "")
        stand_in("quick_is_enough", lambda: False)
        stand_in("without_rust", lambda: [Step(n, [], None) for n in ("docs due", "scripts tests")])
        stand_in("target", lambda: self.at)
        stand_in("put", lambda files, tree: tree.mkdir())
        self.addCleanup(setattr, check.laws, "of_change", check.laws.of_change)
        check.laws.of_change = lambda *_: {}
        (self.at / "app/debug").mkdir(parents=True, exist_ok=True)
        (self.at / "app/debug/murdock").touch()
        said, ended = io.StringIO(), None
        with contextlib.redirect_stdout(said):
            try:
                check.check()
            except SystemExit as end:
                ended = str(end)
            check.Step.tell()
        passed = (self.at / "passed").exists()
        return ended, said.getvalue(), order, passed

    def test_a_check_with_nothing_wrong_is_kept_as_passed(self):
        ended, said, _, passed = self.run_check(first={"docs due": "scripts tests.began"})
        self.assertEqual((ended, passed), (None, True), said)
        self.assertEqual(self.seeded, [(self.at, [("docs due", []), ("scripts tests", ["docs due"])])])

    def test_files_that_passed_are_searched_for_private_names_again(self):
        self.run_check()
        ended, said, order, _ = self.run_check("private names")
        self.assertEqual((ended, [name for name, _ in order]), ("check failed: private names", ["private names"]), said)

    def test_the_quick_steps_all_end_and_the_tests_do_not_when_one_failed(self):
        bad = ["clippy", "docs due", "recursion ratchet"]
        ended, said, order, passed = self.run_check(*bad, first={"docs due": "clippy.began", "build tests": "never", "tests": "never"})
        failed, not_run = ended.split("\n")
        self.assertEqual(failed, "check failed: docs due, clippy, recursion ratchet", said)
        self.assertTrue(not_run.startswith("NOT RUN: the tests, "), not_run)
        self.assertIn("`just test`", not_run)
        self.assertNotIn("said by tests", said)
        self.assertEqual({"build app", "doc tests"} & {name for name, _ in order}, set())
        self.assertFalse(passed)

    def test_what_fails_after_the_quick_steps_is_told_together(self):
        bad = ["doc tests", "mac clippy", "page check", "tests", "UI smoke"]
        ended, said, _, passed = self.run_check(*bad, first={"tests": "page check.ended"})
        self.assertEqual(sorted(ended.removeprefix("check failed: ").split(", ")), sorted(bad), said)
        self.assertFalse(passed)
        self.assertEqual(len(self.brought_back), 1)
        # Together and last, as the tests that passed are a hundred KB.
        last = said[said.index("\n---- ") :]
        for name in bad:
            self.assertIn(f"---- {name} ----\nsaid by {name}\n", last)
        self.assertNotIn("build app", last)

    def test_a_failure_counts_when_nobody_reads_what_is_said(self):
        class Gone(io.StringIO):
            def write(self, _):
                raise BrokenPipeError

        self.addCleanup(setattr, threading, "excepthook", threading.excepthook)
        threading.excepthook = lambda _: None
        check.Step.steps = []
        with contextlib.redirect_stdout(Gone()):
            bad = check.Step("bad", ["sh", "-c", "echo why; exit 3"], self.at)
            check.Step.all_end([bad])
        with self.assertRaises(SystemExit) as ended:
            check.Step.verdict()
        self.assertEqual((str(ended.exception), bad.said), ("check failed: bad", "why"))

    def test_no_more_runs_at_once_when_a_step_fails(self):
        heavy = ("clippy", "build tests", "recursion ratchet", "doc tests", "build app")
        for bad in ([], ["doc tests"], ["tests"]):
            with self.subTest(bad):
                self.at = Path(tempfile.mkdtemp(dir=self.at))
                _, said, order, _ = self.run_check(*bad, first={"build tests": "recursion ratchet.began", "doc tests": "build app.began"})
                beside = {name: [r for r in running if r in heavy] for name, running in order if name in heavy}
                self.assertEqual(beside["recursion ratchet"], ["build tests"], said)
                self.assertEqual((beside["doc tests"], beside["build app"]), ([], ["doc tests"]), said)

    def test_what_does_not_compile_stops_the_tests_and_builds_no_more(self):
        start = time.monotonic()
        ended, said, order, passed = self.run_check("build tests", "docs due", first={"tests": "never", "docs due": "build tests.ended"})
        self.assertLess(time.monotonic() - start, 20)
        failed, not_run = ended.split("\n")
        self.assertEqual(failed, "check failed: docs due, build tests", said)
        self.assertNotIn("just test", not_run)
        self.assertIn("tests: stopped", said)
        self.assertEqual({"build app", "doc tests"} & {name for name, _ in order}, set())
        self.assertFalse(passed)

    def test_tests_that_end_by_themselves_with_their_build_are_not_named(self):
        ended, said, *_ = self.run_check("build tests", "tests", first={"build tests": "tests.ended"})
        self.assertEqual(ended.split("\n")[0], "check failed: build tests", said)

    @unittest.skipUnless(shutil.which("cargo"), "needs cargo")
    def test_this_cargo_can_refuse_warnings(self):
        # One too old for it would take the setting for nothing, and every warning of clippy's would pass.
        (self.at / "src").mkdir()
        (self.at / "src/lib.rs").write_text("fn nobody_calls_it() {}\n")
        (self.at / "Cargo.toml").write_text('[package]\nname = "a"\nedition = "2021"\n[workspace]\n')
        refuse = re.search(r'refuse = "(.*)"', Path(check.__file__).read_text())[1]
        said = subprocess.run(["cargo", "check", *refuse.split()], cwd=self.at, capture_output=True, text=True, env={**os.environ, "CARGO_TARGET_DIR": str(self.at / "target")})
        self.assertNotEqual(said.returncode, 0, said.stderr)
        self.assertIn("nobody_calls_it", said.stderr)

    def test_an_app_that_does_not_build_is_not_started(self):
        ended, said, order, _ = self.run_check("build app", "doc tests")
        failed, not_run = ended.split("\n")
        self.assertEqual(sorted(failed.removeprefix("check failed: ").split(", ")), ["build app", "doc tests"], said)
        self.assertIn("NOT RUN: the window checks", not_run)
        self.assertNotIn("UI smoke", [name for name, _ in order])


class ScriptTests(Folder):
    @unittest.skipUnless(sys.version_info >= (3, 11), "the check runs them from Python 3.11 on")
    def test_a_new_test_file_is_run_with_nothing_added_by_hand(self):
        def stand_in(name, value):
            self.addCleanup(setattr, check, name, getattr(check, name))
            setattr(check, name, value)

        (self.at / "scripts").mkdir()
        (self.at / "scripts/test_fine.py").touch()
        (self.at / "scripts/test_new.py").write_text(
            "import unittest\nclass T(unittest.TestCase):\n    def test_it(self): self.fail('seen')\n"
        )
        stand_in("HERE", self.at)
        stand_in("Step", lambda name, command, at: (name, command))
        with contextlib.redirect_stdout(io.StringIO()):
            steps = dict(check.without_rust())
        self.assertLessEqual({"upkeep tests", "release tests", "scripts/test_fine.py"}, steps.keys())
        ran = subprocess.run(steps["scripts/test_new.py"], cwd=self.at, capture_output=True, text=True)
        self.assertEqual((ran.returncode, "seen" in ran.stderr), (1, True), ran.stderr)


class Stop(Folder):
    def check(self, name="check.py"):
        script = self.at / name
        script.write_text("import time\nprint(flush=True)\ntime.sleep(30)\n")
        child = subprocess.Popen([sys.executable, str(script)], stdout=subprocess.PIPE)
        self.addCleanup(lambda: (child.kill(), child.wait(), child.stdout.close()))
        child.stdout.readline()
        return child

    def stop(self, path):
        with contextlib.redirect_stdout(io.StringIO()) as said:
            check.stop(path, wait=5)
        return said.getvalue()

    def names(self, child):
        (self.at / "check.pid").write_text(f"{child.pid} {check.started(child.pid)}")

    def test_stop_ends_only_the_check_its_checkout_names(self):
        mine, other = self.check(), self.check()
        self.names(mine)
        self.assertIn(f"stopped this checkout's check (process {mine.pid})", self.stop(self.at / "check.pid"))
        mine.wait(5)
        self.assertIsNone(other.poll())

    def test_a_pid_that_is_no_check_is_left_alone(self):
        gone = subprocess.Popen(["true"])
        ended = f"{gone.pid} {check.started(gone.pid)}"
        gone.wait()
        # Another checkout's check with the number this one's had: its name says check.py too.
        stranger = self.check()
        for kept in (ended, str(gone.pid), f"{stranger.pid} {check.started(os.getpid())}", str(stranger.pid), "junk", ""):
            (self.at / "check.pid").write_text(kept)
            self.assertIn("no check runs in this checkout", self.stop(self.at / "check.pid"))
        self.assertIsNone(stranger.poll())

    def test_a_second_check_in_one_checkout_is_refused(self):
        running = self.check()
        self.names(running)
        with self.assertRaises(SystemExit) as refused:
            check.claim(self.at / "check.pid")
        self.assertIn("--stop", str(refused.exception))
        running.kill()
        running.wait()
        check.claim(self.at / "check.pid")
        self.assertEqual(check.running(self.at / "check.pid"), os.getpid())
        check.release(self.at / "check.pid")
        self.assertFalse((self.at / "check.pid").exists())


class Seed(Folder):
    def unit(self, part, name, text="built"):
        at = self.at / "check" / part / "debug/build" / name
        at.mkdir(parents=True)
        (at / "out").write_text(text)

    def seed(self):
        return {str(f.relative_to(self.at / "seed")): f.read_text() for f in (self.at / "seed").rglob("out")}

    @unittest.skipUnless(sys.platform.startswith("linux"), "the seed is copy-on-write, on Linux")
    def test_only_what_differs_is_written_and_what_left_is_gone(self):
        check.CLONE = ["cp", "-a"]
        self.addCleanup(setattr, check, "CLONE", ["cp", "-a", "--reflink=always"])
        self.unit("", "serde/aaaa")
        self.unit("", "serde/bbbb")
        self.unit("lint", "arc-swap/eeee", "needs the rustversion clippy's folder has")
        self.unit("", "murdock-core/cccc")
        with contextlib.redirect_stdout(io.StringIO()):
            check.keep_for_worktrees(self.at / "check")
        self.assertEqual(self.seed(), {"debug/build/serde/aaaa/out": "built", "debug/build/serde/bbbb/out": "built"})
        # A kept unit is left as it is: its name says all that went into it.
        (self.at / "seed/debug/build/serde/aaaa/out").write_text("kept")
        shutil.rmtree(self.at / "check/debug/build/serde/bbbb")
        self.unit("", "syn/dddd")
        with contextlib.redirect_stdout(io.StringIO()) as said:
            check.keep_for_worktrees(self.at / "check")
        self.assertEqual(self.seed(), {"debug/build/serde/aaaa/out": "kept", "debug/build/syn/dddd/out": "built"})
        self.assertIn("1 of them new and 1 gone", said.getvalue())


    def wiped(self, clone=("cp", "-a")):
        """What a check with no build of its own starts from."""
        check.CLONE = list(clone)
        self.addCleanup(setattr, check, "CLONE", ["cp", "-a", "--reflink=always"])
        with contextlib.redirect_stdout(io.StringIO()):
            check.start_from_seed(self.at / "check")
        self.assertFalse((self.at / "check/seeding").exists())
        return {str(f.relative_to(self.at / "check")): f.read_text() for f in (self.at / "check").rglob("out")}

    @unittest.skipUnless(shutil.which("flock"), "the seed is made on Linux only")
    def test_a_wiped_check_starts_from_the_seed_and_one_that_was_not_keeps_its_own(self):
        self.unit("../seed", "serde/aaaa", "seed")
        # What a copy that was stopped halfway left.
        (self.at / "check/seeding/serde/half").mkdir(parents=True)
        self.assertEqual(self.wiped(), {"debug/build/serde/aaaa/out": "seed"})
        (self.at / "check/debug/build/serde/aaaa/out").write_text("own")
        self.unit("../seed", "syn/bbbb", "seed")
        self.assertEqual(self.wiped(), {"debug/build/serde/aaaa/out": "own"})

    def test_a_check_with_no_seed_or_no_copy_of_it_starts_from_nothing(self):
        (self.at / "check").mkdir()
        self.assertEqual(self.wiped(), {})
        self.unit("../seed", "serde/aaaa", "seed")
        self.assertEqual(self.wiped(clone=["false"]), {})
        self.assertFalse((self.at / "check/debug").exists())


class StopFile(Files):
    def test_each_worktree_has_its_own(self):
        self.git("worktree", "add", "-q", "--detach", str(self.at / "wt"))
        here = check.pid_file()
        check.HERE = self.at / "wt"
        self.assertNotEqual(here.resolve(), check.pid_file().resolve())


if __name__ == "__main__":
    unittest.main()
