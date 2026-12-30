#!/usr/bin/env python3
"""`cargo test`, with the test programs run side by side.

    just test [--test 'oracle_git_*'] [--lib] [-- NAME]    (scripts/run-tests.py)
    scripts/run-tests.py build FILE CARGO-TEST-ARGUMENTS…, then run FILE
    scripts/run-tests.py run FILE FACTS LAWS, beside a build that writes cargo's JSON lines to FACTS; the
        laws of the files a change touches, which LAWS names (scripts/laws.py), run several times over

Cargo runs one test program at a time, and most of ours are one long test each: minutes of one core
at work. Here cargo builds and says how it would run each program (its folder, its environment),
and they run beside each other, the ones that took longest last time first. A program that took long
has each of its tests run on its own, so that no test waits behind another while cores are free. All of
them run even when one fails; what the failed ones said is printed last.

Always the whole workspace's build: `cargo test -p murdock-core` gives thirty dependencies other
features, and builds them and wasmtime again for minutes.
"""

import contextlib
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
from pathlib import Path

NOTE = "--note"
BUILD = ["--workspace", "--features", "murdock-core/test-packs"]
# The machine's git settings, also for a program without the guard that sets them itself (`core/src/test_guard.rs`).
# GIT_CONFIG_COUNT does not reach the other end of a local push; GIT_CONFIG_SYSTEM does.
GIT_CONFIG = Path(__file__).resolve().parent.parent / "crates/core/tests/support/no-host/gitconfig"
# Every test thread gets the smallest stack the app has anywhere, a Mac's background thread's
# 512 KiB (crates/core/src/work.rs): on a test thread's own 2 MiB a 190-deep recursion passed, and
# took the app down. The test programs alone: rustc and rustdoc overflow on it.
SMALL = {"RUST_MIN_STACK": str(512 * 1024)}
# What a test is given of the caller's environment, beside what cargo gives. Each of its thousands of gits takes
# the whole of it over: 230 variables of an agent's shell were a fifth of all the CPU the tests used.
# Never a screen, which is the person's. Nor a home, theirs or a made-up one: the tests of a program share a
# process, and 41 of them failed over what the others had saved there. One that needs a home makes its own.
GIVEN = re.compile(
    r"PATH|TMPDIR|USER|LOGNAME|SHELL|CI|XDG_RUNTIME_DIR|GIT_CONFIG_SYSTEM|GIT_DEFAULT_REF_FORMAT|GIT_DEFAULT_HASH|GIT_TRACE\w*"
    r"|NAMES_SHOW|(RUST|CARGO|PROPTEST|MURDOCK|PAGE_INLINE|GITLAB_LIVE)\w*"
)
# Seconds a program took last time, past which its tests are run one by one.
LONG = 5
# How often a law of a changed file runs beside its one run: nine times, or as often as fits in these seconds of tests,
# and once at least. Ten runs meet one that fails 13 of 40 times 98 times in 100. Of 97 changes to laws, 64 got all nine.
MORE, SPENT = 9, 400
ENDS = (signal.SIGTERM, signal.SIGINT, signal.SIGHUP)
# Where cargo puts the folders a program was built against, ahead of the caller's own. Ours need none of them, every git
# a test starts would look through all of them, and a program that did need one would not start, which fails the run.
LIBRARIES = "DYLD_FALLBACK_LIBRARY_PATH" if sys.platform == "darwin" else "LD_LIBRARY_PATH"
PAGE = "docs/oracle.md"
# The one program that may be left out, where git cannot make the repositories it is about.
TABLES = "ref_tables"
IGNORED = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. ignored(?:, (.*))?$", re.M)
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored", re.M)


def titles(page):
    """The entries under Open, by title."""
    opened = page.split("\n## Open\n", 1)[1].split("\n## ", 1)[0]
    entries = re.split(r"^- \*\*", opened, flags=re.M)[1:]
    return {" ".join(e.split("**", 1)[0].split()): e.split("**", 1)[1] for e in entries}


def forgotten(program, said, page):
    """The tests `program` says it left out for a reason that names no entry under Open. The program knows,
    however the source spells it. The tests in `*_live.rs` talk to a real host and are run by hand."""
    left = [] if program.endswith("_live") else IGNORED.findall(said)
    if not left:
        return []
    entries = titles(page)
    named = lambda why: PAGE in why and any(t in why for t in entries)
    return [f"{test} is switched off and names no entry under Open in {PAGE}: {why!r}" for test, why in left if not named(why)]


def note(folder, command):
    with tempfile.NamedTemporaryFile("w", dir=folder, suffix=".json", delete=False) as f:
        json.dump({"command": command, "cwd": os.getcwd(), "env": dict(os.environ)}, f)


def name(job):
    return " ".join([re.sub(r"-[0-9a-f]{16}$", "", os.path.basename(job["command"][0])), *job.get("test", [])])


def tests_of(job):
    listed = subprocess.run(
        [*job["command"], "--list", "--format", "terse"],
        cwd=job["cwd"], env=around(job), capture_output=True, text=True,
    )
    return [] if listed.returncode else [t.removesuffix(": test") for t in listed.stdout.splitlines() if t.endswith(": test")]


def one_test(job, test, **more):
    return {**job, "command": [*job["command"], "--exact", test], "test": [test], **more}


def one_by_one(job, took):
    """A job for each test of a long program; the program as it is when somebody named a test."""
    if took.get(name(job), 0) < LONG or len(job["command"]) > 1:
        return [job]
    tests = tests_of(job)
    # Hundreds of short ones gain nothing from a process each.
    if not tests or took[name(job)] / len(tests) < 0.2:
        return [job]
    return [one_test(job, t) for t in tests]


class Changed:
    """The laws of the files a change touches, `{"crates/core/tests/oracle_x.rs": ["law"]}`, and what they take together."""

    def __init__(self, laws, took):
        self.laws, self.left = laws, {(file, law) for file, names in laws.items() for law in names}
        # A new one has no time yet, and is taken for a long one.
        known = {k.rpartition(" ")[2].rpartition("::")[2]: s for k, s in took.items() if " " in k}
        whole = sum(known.get(law, LONG) for _, law in self.left)
        self.more = max(1, min(MORE, int(SPENT / max(whole, 0.1))))

    def again(self, job):
        """The runs that `job`, a whole program, adds for the laws in it."""
        mine, program = {}, name(job)
        for file, names in self.laws.items():
            package, inside, rest = re.match(r"(.*?)/(tests|src)/(.*)\.rs$", file).groups()
            own = rest == program if inside == "tests" else not Path(job["cwd"], "tests", f"{program}.rs").exists()
            if job["cwd"].endswith("/" + package) and own:
                mine.update({law: file for law in names})
        found = [(t, mine[law]) for t in (tests_of(job) if mine else []) if (law := t.rpartition("::")[2]) in mine]
        self.left -= {(file, t.rpartition("::")[2]) for t, file in found}
        return [one_test(job, t, again=True) for t, _ in found for _ in range(self.more)]


def tables_here():
    """Whether this git can keep refs in tables. Those before 2.45 cannot, and many a Mac has 2.39."""
    with tempfile.TemporaryDirectory() as folder:
        made = subprocess.run(["git", "init", "-q", "--ref-format=reftable", folder], capture_output=True)
    # How git says that it does not know an option. Anything else is for the tests to meet.
    return made.returncode != 129


def around(job, ours=()):
    """What a program is started with: what is GIVEN of the caller's own, over it `ours`, and over both cargo's."""
    return {**{k: v for k, v in os.environ.items() if GIVEN.fullmatch(k)}, **dict(ours), **job["env"]}


def build(kept, cargo_args):
    host = re.search(r"^host: (.*)$", subprocess.check_output(["rustc", "-vV"], text=True), re.M)[1]
    with tempfile.TemporaryDirectory() as folder:
        runner = json.dumps([sys.executable, os.path.abspath(__file__), NOTE, folder])
        command = ["cargo", "test", "--config", f"target.{host}.runner={runner}", *BUILD, *cargo_args]
        code = subprocess.run(command).returncode
        if code:
            sys.exit(code)
        jobs = [json.loads(p.read_text()) for p in sorted(Path(folder).iterdir())]
    if not jobs:
        sys.exit("cargo named no test program")
    for job in jobs:
        job["env"] = {k: v for k, v in job["env"].items() if os.environ.get(k) != v and k != LIBRARIES}
    # Whole or not at all: a runner that started early waits for this file (Built).
    kept.with_name(kept.name + ".new").write_text(json.dumps(jobs))
    os.replace(kept.with_name(kept.name + ".new"), kept)


class Running:

    def __init__(self):
        # A second signal may stop it while the first does, on the same thread.
        self.now, self.lock, self.stopped = set(), threading.RLock(), False

    def run(self, job):
        start = time.monotonic()
        with tempfile.TemporaryFile() as out:
            with self.lock:
                if self.stopped:
                    return None
                child = subprocess.Popen(job["command"], cwd=job["cwd"], env=around(job, SMALL), stdin=subprocess.DEVNULL, stdout=out, stderr=out)
                self.now.add(child)
            code = child.wait()
            with self.lock:
                self.now.discard(child)
            out.seek(0)
            return code, time.monotonic() - start, out.read().decode(errors="replace")

    def stop(self):
        with self.lock:
            self.stopped = True
            for child in self.now:
                child.kill()


class Line:
    """Where jobs wait for a free hand, the one that took longest last time first."""

    def __init__(self, took):
        self.took, self.jobs, self.shut, self.change = took, [], False, threading.Condition()

    def put(self, jobs):
        with self.change:
            self.jobs = sorted([*self.jobs, *jobs], key=lambda j: -self.took.get(name(j), float("inf")))
            self.change.notify_all()

    def close(self):
        with self.change:
            self.shut = True
            self.change.notify_all()

    def get(self):
        with self.change:
            self.change.wait_for(lambda: self.jobs or self.shut)
            return self.jobs.pop(0) if self.jobs else None


class Built:
    """A build still going, read from the JSON lines cargo writes to `facts`.

    Cargo says how to start a program only after the last one is built, and the last ones take a third
    of the build. A program it has built is started as cargo started it last time (`kept`, from that
    build); when cargo then says otherwise, the program runs again and only that run counts.
    Tests that start another built program by a path of their own would meet the last build's: none does.
    """

    def __init__(self, kept, facts):
        self.kept, self.facts, self.ok = kept, facts, None
        try:
            self.was = self.stamp()
            self.last = {job["command"][0]: job for job in json.loads(kept.read_text())}
        except (OSError, ValueError):
            self.was, self.last = None, {}

    def stamp(self):
        at = self.kept.stat()
        return at.st_ino, at.st_mtime_ns

    def early(self, stopped):
        with open(self.facts) as said:
            line, scripts = "", {}
            while not stopped():
                line += said.readline()
                if not line.endswith("\n"):
                    time.sleep(0.1)
                    continue
                fact, line = json.loads(line) if line.startswith("{") else {}, ""
                if fact.get("reason") == "build-finished":
                    self.ok = fact["success"]
                    return
                if fact.get("reason") == "build-script-executed":
                    scripts[fact["package_id"]] = dict(fact["env"])
                # One that starts a program of its package waits for the build's end: until cargo has built
                # that program too, the one in its place is the last build's.
                job = self.last.get(fact.get("executable"), {"env": ["CARGO_BIN_EXE_"]})
                if not any(k.startswith("CARGO_BIN_EXE_") for k in job["env"]):
                    # What its package's build script says now: the app's version names the commit.
                    now = scripts.get(fact["package_id"], {})
                    yield {**job, "env": {k: now.get(k, v) for k, v in job["env"].items()}}

    def all(self, stopped):
        """Every program as cargo starts it now, or nothing after a build that failed."""
        while self.ok and not stopped():
            try:
                if self.stamp() != self.was:
                    return json.loads(self.kept.read_text())
            except (OSError, ValueError):
                pass
            time.sleep(0.1)
        return None


def started_as(job):
    return job["command"][0], job["cwd"], json.dumps(job["env"], sort_keys=True)


def run_all(jobs, at_once, took, built=None, laws=None):
    changed, left_out = Changed(laws or {}, took), set()

    def parts(job):
        if name(job).split()[0] == TABLES and not tables_here():
            print(f"LEFT OUT  {TABLES}: this git keeps no refs in tables, which takes 2.45", flush=True)
            left_out.add(job["command"][0])
            return []
        return [*one_by_one(job, took), *changed.again(job)]

    if changed.left:
        print(f"laws of the files this change touches, each {changed.more} more times: {', '.join(sorted(n for _, n in changed.left))}")
    running, line, done, early = Running(), Line(took), [], []
    start = time.monotonic()
    told = []

    def stop(n, _):
        told.append(n)
        running.stop()

    before = {s: signal.signal(s, stop) for s in ENDS}

    def one(job):
        ran = running.run(job)
        if ran is None:
            return job, None, 0, "stopped\n"
        code, seconds, said = ran
        counts = [tuple(map(int, c)) for c in RESULT.findall(said)]
        passed = sum(c[0] for c in counts)
        ok = code == 0 and bool(counts)
        print(f"{'ok    ' if ok else 'FAILED'} {seconds:6.1f}s  {name(job)}, {passed} passed", flush=True)
        if ok:
            took[name(job)] = round(seconds, 1)
        return job, ok, passed, said if counts or code else said + "no test result\n"

    def hand():
        while (job := line.get()) is not None:
            try:
                done.append(one(job))
            except Exception as error:  # a program that could not be started has not passed
                print(f"FAILED    0.0s  {name(job)}, could not be run", flush=True)
                done.append((job, False, 0, f"could not be run: {error!r}\n"))

    hands = [threading.Thread(target=hand) for _ in range(max(1, at_once))]
    for h in hands:
        h.start()
    try:
        if built:
            for job in built.early(lambda: running.stopped):
                early.append(job)
                line.put(parts(job))
            jobs = built.all(lambda: running.stopped)
            if jobs is None:
                running.stop()
                print("the build failed or was stopped, so no test's result counts", flush=True)
                return False
        # Started as last time, and cargo starts it another way now: that run tested something else.
        stale = [job["command"][0] for job in early if job not in jobs]
        for program in stale:
            print(f"again, as cargo starts it now: {os.path.basename(program)}", flush=True)
        started = {job["command"][0] for job in early} - set(stale)
        line.put([one for job in jobs if job["command"][0] not in started for one in parts(job)])
    except BaseException:
        running.stop()
        raise
    finally:
        # Whatever went wrong here, no hand is left waiting for a job.
        line.close()
        for h in hands:
            h.join()
        for s, was in before.items():
            signal.signal(s, was)
        # It was meant for the caller, who would otherwise go on and take the stopped tests for failed ones.
        if told:
            os.kill(os.getpid(), told[0])
    counted = {started_as(job) for job in jobs}
    done = [d for d in done if started_as(d[0]) in counted]
    # A law run over again fails once here, however often it did.
    over = {name(job) for job, *_ in done if "again" in job}
    failed = list({(who if (who := name(job)) in over else n): (who, said) for n, (job, ok, _, said) in enumerate(done) if not ok}.values())
    page = Path(__file__).resolve().parent.parent / PAGE
    for job, _, _, said in done:
        if off := forgotten(name(job).split()[0], said, page.read_text()):
            failed.append((name(job), "\n".join(off) + "\n"))
    for file, law in sorted(changed.left):
        print(f"not run again, as no test program here has it: {law} ({file})")
    for law in sorted(over):
        oks = [ok for job, ok, _, _ in done if name(job) == law]
        if any(oks) and not all(oks):
            # No rate: proptest keeps the case that failed, and the runs that start after that begin with it.
            failed.append((law, f"it holds by chance: {oks.count(True)} of its {len(oks)} runs here passed\n"))
    # The runs over again are the same tests.
    tests = sum(passed for job, _, passed, _ in done if "again" not in job)
    if not tests and not failed and not left_out:
        failed.append(("nothing", "no test has that name\n"))
    # A program is as long as its tests together, however they ran.
    split = [job for job, _, _, _ in done if "test" in job and "again" not in job]
    for program in {name({**job, "test": []}) for job in split}:
        took[program] = round(sum(took.get(name(j), 0) for j in split if name({**j, "test": []}) == program), 1)
    for who, said in failed:
        print(f"\n---- {who} ----\n{said}")
    print(f"{tests} tests passed in {len(jobs) - len(left_out)} programs, {time.monotonic() - start:.0f}s", end="")
    print(f"; FAILED: {', '.join(who for who, _ in failed)}" if failed else "", flush=True)
    return not failed


@contextlib.contextmanager
def memory():
    """git waits for the disk at every commit, and the tests make thousands of repositories."""
    shm = Path("/dev/shm")
    roomy = shm.is_dir() and os.access(shm, os.W_OK) and shutil.disk_usage(shm).free > 4 << 30
    folder = tempfile.mkdtemp(dir=shm if roomy else None, prefix="tests-")
    try:
        yield folder
    finally:
        shutil.rmtree(folder, ignore_errors=True)


def cores():
    """The CPUs this process may use, which `taskset` and PYTHON_CPU_COUNT both narrow."""
    if hasattr(os, "process_cpu_count"):
        return os.process_cpu_count() or 4
    if hasattr(os, "sched_getaffinity"):
        return len(os.sched_getaffinity(0))
    return os.cpu_count() or 4


def run(kept, facts=None, laws=None):
    built = Built(kept, facts) if facts else None
    jobs = [] if built else json.loads(kept.read_text())
    times = kept.with_name("test-times.json")
    try:
        took = json.loads(times.read_text())
    except (OSError, ValueError):
        took = {}

    def end(n, _):  # an exit, so that the folder below goes too; a second signal would cut that off
        for s in ENDS:
            signal.signal(s, signal.SIG_IGN)
        sys.exit(128 + n)

    for s in ENDS:
        signal.signal(s, end)
    with memory() as folder:
        os.environ["TMPDIR"] = folder
        os.environ["GIT_CONFIG_SYSTEM"] = str(GIT_CONFIG)
        # One a core: at two, the longest test waited for its turn and took half as long again.
        ok = run_all(jobs, cores(), took, built, json.loads(Path(laws).read_text()) if laws else None)
    times.write_text(json.dumps(took, indent=0, sort_keys=True))
    sys.exit(0 if ok else 1)


def main(args):
    if args[0] == NOTE:
        note(args[1], args[2:])
    elif args[0] == "build":
        build(Path(args[1]), args[2:])
    elif args[0] == "run":
        run(Path(args[1]), *args[2:])
    else:
        # Not the doc tests, which rustdoc runs itself.
        chosen = {"--lib", "--bin", "--bins", "--test", "--tests"}
        if not chosen & {a.split("=")[0] for a in args[: args.index("--") if "--" in args else None]}:
            args = ["--tests", *args]
        with tempfile.TemporaryDirectory() as folder:
            build(Path(folder, "tests.json"), args)
            run(Path(folder, "tests.json"))


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    main(sys.argv[1:])
