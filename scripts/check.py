#!/usr/bin/env python3
"""Cargo takes a file for changed by its date and its path, so every checkout builds in one folder.

check.sh [--again]   check these files; --again even when they passed before
check.sh --quick     only the part that builds nothing, or exit 3 when this change needs the rest
check.sh --stop      stop this checkout's check, and no other checkout's
"""

import contextlib
import fcntl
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

import laws

HERE = Path(__file__).resolve().parent.parent
START = time.monotonic()
CI = bool(os.environ.get("CI"))


def cores():
    """The CPUs this process may use, which `taskset` and PYTHON_CPU_COUNT both narrow."""
    if hasattr(os, "process_cpu_count"):
        return os.process_cpu_count() or 4
    if hasattr(os, "sched_getaffinity"):
        return len(os.sched_getaffinity(0))
    return os.cpu_count() or 4


CORES = cores()
# The app's programs carry their debug info: many linking at once stall an encrypted btrfs disk.
HALF = str(max(1, CORES // 2))
# Nine tenths of a test program was line tables, written again at every link: 10 GB a check. A panic says its
# file and line without them, and a backtrace keeps its function names.
LIGHT = {"CARGO_PROFILE_DEV_DEBUG": "0", "CARGO_PROFILE_DEV_STRIP": "debuginfo", "CARGO_INCREMENTAL": "0"}
# What the full check builds nothing for (owner, 2026-12-23), unless Rust reads it or its steps run it.
APART = re.compile(r"(scripts|evals|upkeep|skills|docs|site|apps/mobile|\.claude)/.*|(.*/)?(AGENTS|CLAUDE|CONTEXT|README|REVIEW)\.md")
RUST_HALF = re.compile(
    r"scripts/(check|run-tests|laws|no-network|own-[a-z]+|instance|headless|sandbox|ui-smoke|window-names|recursion-ratchet|mac-clippy|rust"
    r"|page-[a-z-]+)\.(sh|py)|scripts/guard/.*|(testdata|packs|frameworks)/.*"
    r"|apps/mobile/(src/api/(types|shapes)\.ts|package(-lock)?\.json|assets/.*)"
)
MAC = "aarch64-apple-darwin"
OWN = re.compile(r"murdock(-|$)")
# Copy-on-write or nothing: a real copy of every dependency is no gain to a new worktree.
CLONE = ["cp", "-a", "--reflink=always"]


def git(*args, at=None, **more):
    return subprocess.run(["git", *args], cwd=at or HERE, check=True, capture_output=True, text=True, **more).stdout.strip()


def say(text):
    print(f"[{time.monotonic() - START:4.0f}s] {text}", flush=True)


class Step:

    running, steps, turn = set(), [], ()
    lock = threading.Lock()

    def __init__(self, name, command, at, env=None, facts=None):
        self.name, self.start, self.stopped, self.said = name, time.monotonic(), False, ""
        self.out = tempfile.TemporaryFile()
        self.child = subprocess.Popen(
            command, cwd=at, env={**os.environ, **(env or {})}, stdin=subprocess.DEVNULL,
            stdout=open(facts, "w") if facts else self.out, stderr=self.out, start_new_session=True,
            # Children inherit the flock, so a build that outlives a killed check keeps the turn.
            pass_fds=self.turn,
        )
        with self.lock:
            self.running.add(self)
        self.waiter = threading.Thread(target=self.wait, daemon=True)
        self.steps.append(self)
        self.waiter.start()

    def wait(self):
        self.child.wait()
        with self.lock:
            self.running.discard(self)
        with self.out:
            self.out.seek(0)
            self.said = self.out.read().decode(errors="replace").rstrip()
        with self.lock:
            how = "ok" if self.ok() else "stopped" if self.stopped else "FAILED"
            say(f"{self.name}: {how}, {time.monotonic() - self.start:.0f}s")
            # What a failed one said is told at the end. Of a stopped one nothing: the tests it was at look failed.
            if self.said and how == "ok":
                print(self.said, flush=True)

    def ok(self):
        return self.child.returncode == 0

    @classmethod
    def all_end(cls, steps, quick=(), long=()):
        """Waits for `steps`, also when one fails. The first of `quick` that fails stops `long`. True when all passed."""
        while left := [s for s in steps if s.waiter.is_alive()]:
            left[0].waiter.join(0.1)
            if any(not s.waiter.is_alive() and not s.ok() for s in quick):
                cls.stop([s for s in long if s.waiter.is_alive()])
                long = ()
        return all(s.ok() for s in steps)

    @classmethod
    def failed(cls):
        return [s for s in cls.steps if not s.ok() and not s.stopped]

    @classmethod
    def verdict(cls, not_run=""):
        if cls.failed():
            sys.exit(f"check failed: {', '.join(s.name for s in cls.failed())}{not_run and chr(10) + not_run}")

    @classmethod
    def tell(cls):
        # The longest first: a tail of it all shows the short ones, and each says its own failures last.
        for step in sorted(cls.failed(), key=lambda s: -len(s.said)):
            print(f"\n---- {step.name} ----\n{step.said}", flush=True)

    @classmethod
    def stop(cls, steps=None):
        """Stops every step that runs, or `steps`, whose results do not count then."""
        with cls.lock:
            for step in [*cls.running] if steps is None else steps:
                step.stopped = True
                if step not in cls.running:
                    continue
                try:
                    os.killpg(step.child.pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
        for step in steps or cls.steps:
            step.waiter.join(10)


def target():
    given = os.environ.get("CARGO_TARGET_DIR")
    common = (HERE / git("rev-parse", "--git-common-dir")).resolve()
    return (HERE / given).resolve() if given else common.parent / "target/check"


def files_tree():
    with tempfile.TemporaryDirectory() as folder:
        index = Path(folder, "index")
        mine = HERE / git("rev-parse", "--git-path", "index")
        if mine.exists():
            shutil.copy2(mine, index)
        env = {**os.environ, "GIT_INDEX_FILE": str(index)}
        git("add", "-A", env=env)
        return git("write-tree", env=env)


def put(tree, at):
    try:
        own = git("rev-parse", "--show-toplevel", at=at) == str(at)
    except (OSError, subprocess.CalledProcessError):
        own = False
    if not own:
        shutil.rmtree(at, ignore_errors=True)
        git("worktree", "prune")
        git("worktree", "add", "--detach", "--no-checkout", str(at), "HEAD")
    git("read-tree", "--reset", "-u", tree, at=at)
    git("clean", "-fdq", at=at)


def take_turn(folder, meanwhile):
    folder.mkdir(parents=True, exist_ok=True)
    turn = open(folder / ".check-lock", "a")
    try:
        fcntl.flock(turn, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        Step.all_end(meanwhile)
        say("waiting for another checkout's check")
        fcntl.flock(turn, fcntl.LOCK_EX)
        say("its turn")
    return turn


def without_rust():
    steps = []

    def step(name, *command):
        steps.append(Step(name, list(command), HERE))

    if shutil.which("npm"):
        step("phone app", "sh", "-c", ". ./scripts/instance.sh && packages && cd apps/mobile && npm run -s check")
    else:
        say("phone app skipped (needs npm)")
    if shutil.which("node"):
        step("docs due", "node", "site/scripts/covers.ts", "check")
    else:
        say("docs check skipped (needs node)")
    step("format", "cargo", "fmt", "--all", "--", "--check")
    step("design ratchet", "./scripts/design-ratchet.sh")
    step("thread crates", sys.executable, "scripts/thread-crates.py")
    step("licences", sys.executable, "scripts/licences.py")
    step("no web engine in the app", "./scripts/no-web-engine.sh")
    if sys.version_info >= (3, 11):
        for folder in ("upkeep", "release"):
            step(f"{folder} tests", sys.executable, "-m", "unittest", "discover", "-s", folder)
        # Side by side they take as long as the longest file.
        for file in sorted((HERE / "scripts").glob("test_*.py")):
            step(f"scripts/{file.name}", sys.executable, "-m", "unittest", "discover", "-s", "scripts", "-p", file.name)
    else:
        say("upkeep, release and scripts tests skipped (requires Python 3.11)")
    return steps


def has_display():
    return bool(
        shutil.which("Xvfb") and shutil.which("xdotool") and list(Path("/usr/share/vulkan/icd.d").glob("lvp_icd*.json"))
    )


def can_lint_for_mac():
    """Whether scripts/mac-clippy.sh has what it needs here. A Mac's own check needs no stand-in."""
    if sys.platform != "linux":
        return False
    root = subprocess.run(["rustc", "--print", "sysroot"], cwd=HERE, capture_output=True, text=True).stdout.strip()
    if shutil.which("clang") and shutil.which("llvm-ar") and (Path(root) / "lib/rustlib" / MAC).is_dir():
        return True
    say(f"mac clippy skipped (needs clang, llvm and `rustup target add {MAC}`)")
    return False


def part_of_the_rust_half(file, crates):
    """Whether a change to this file can change what the Rust half says: anything that is not known to be apart is."""
    if RUST_HALF.fullmatch(file) or f"../{file}" in crates:
        return True
    return not APART.fullmatch(file)


def quick_is_enough():
    base, files = against(HERE)
    changed = git("diff", "--name-only", "--no-renames", base, files).splitlines()
    rust = git("ls-files", "crates/*.rs").splitlines()
    crates = "\n".join((HERE / f).read_text() for f in rust if (HERE / f).is_file())
    return bool(changed) and not any(part_of_the_rust_half(f, crates) for f in changed)


def with_rust(tree, out, meanwhile):
    env = {"CARGO_TARGET_DIR": str(out)}
    small = {**env, **LIGHT}
    jobs = out / "tests.json"
    built = [out / f"built-{n}.json" for n in ("clippy", "tests", "app", "mac")]
    facts = "--message-format=json-render-diagnostics"

    # A folder of its own: in one folder cargo makes clippy and the test build wait for each other.
    linted = {"CARGO_TARGET_DIR": str(out / "lint")}
    # Cargo refuses the warnings and not clippy (`-D warnings`): a crate it refuses is not built, and what stands on it
    # was not linted before the next run.
    refuse = "--keep-going --config build.warnings='deny'"
    lint = f"cargo clippy {facts} {refuse} --workspace --all-targets --features murdock-core/test-packs"
    tests = ["./scripts/run-tests.py", "build", str(jobs), "--tests", facts, "-j", str(CORES)]
    build = Step("build tests", tests, tree, small, built[1])
    offline = {**small, "CARGO_NET_OFFLINE": "true"}
    # Beside the build, from what cargo says of it: the oracles are built a third of the build before its end.
    changed = out / "laws.json"
    changed.write_text(json.dumps(laws.of_change(HERE, *against(tree))))
    tests = ["./scripts/no-network.py", "./scripts/run-tests.py", "run", str(jobs), str(built[1]), str(changed)]
    tested = Step("tests", tests, tree, offline)
    # The quick steps all end, so one run says what each of them has to say. The tests do not when one failed: replayed
    # over five days of failed checks, they took 4.4 hours more of the machine and saved 24 runs of 184.
    clippy = Step("clippy", lint.split(), tree, linted, built[0])
    Step.all_end([clippy], [clippy, build, *meanwhile], [build, tested])
    recursion = Step("recursion ratchet", ["./scripts/recursion-ratchet.sh"], tree, linted)
    quick = [clippy, recursion, build, *meanwhile]
    if not Step.all_end(quick, quick, [build, tested]):
        alone = "" if build in Step.failed() else " `just test` runs the tests alone."
        # They end by themselves with a build that failed, and count as little.
        if not build.ok() or tested.waiter.is_alive():
            Step.stop([tested])
        Step.verdict(f"NOT RUN: the tests, the app's build and the window checks. More may be wrong there.{alone}")
    docs = ["cargo", "test", "--doc", "--workspace", "--features", "murdock-core/test-packs"]
    last = [tested, Step("doc tests", ["./scripts/no-network.py", *docs], tree, offline)]
    mac = can_lint_for_mac()
    if mac:
        # A crate only the Linux build listed left main unable to compile on a Mac for a day (2026-12-24).
        lint = ["./scripts/mac-clippy.sh", "-p", "murdock", "-p", "murdock-page", "--all-targets", facts, "-j", HALF]
        last.append(Step("mac clippy", lint, tree, {**LIGHT, "MURDOCK_MAC_TARGET": str(out / "mac")}, built[3]))
    try:
        programs(tree, out, env, built[2], last)
    finally:
        bring_back(tree)
    Step.verdict()
    if has_display() and not os.environ.get("CARGO_TARGET_DIR"):
        prune(out, built[1:3])
        prune(out / "lint", built[:1])
        if mac:
            prune(out / "mac" / MAC, built[3:])
        keep_for_worktrees(out)
        (out / "murdock.files").unlink(missing_ok=True)
        shutil.copy2(out / "app/debug/murdock", out / "murdock.new")
        os.replace(out / "murdock.new", out / "murdock")
        (out / "murdock.files").write_text(git("write-tree", at=tree))


def against(tree):
    """What this change is compared with, main as this checkout knows it, and the files checked."""
    files = files_tree() if tree == HERE else git("write-tree", at=tree)
    try:
        return git("merge-base", "HEAD", "origin/main"), files
    except subprocess.CalledProcessError:
        say("no origin/main here, so which laws this change touches is not known, and each runs once")
        return files, files


def programs(tree, out, env, facts, last):
    # The app and its page programs in one build, as scripts/bundle.sh ships them: built apart, each gives the
    # crates they share other features, and all of those are compiled again.
    app = {"CARGO_TARGET_DIR": str(out / "app"), "CARGO_BUILD_BUILD_DIR": str(out)}
    build = ["cargo", "build", "--message-format=json-render-diagnostics", "-p", "murdock", "-p", "murdock-page", "-p", "murdock-page-inline", "-j", HALF]
    if not Step.all_end([Step("build app", build, tree, app, facts)]):
        Step.all_end(last)
        Step.verdict("NOT RUN: the window checks. More may be wrong there.")
    made = out / "app/debug"
    # Beside each other, and beside the tests: each has a display of its own (own-display.sh).
    if has_display():
        smoke = {**app, "MURDOCK_HEADLESS_BIN": str(made / "murdock")}
        last = [*last, Step("UI smoke", ["./scripts/no-network.py", "./scripts/ui-smoke.sh"], tree, smoke)]
        # Without the guard, as the page checks below: the page's own sandboxes need what it takes away.
        last = [*last, Step("page modal check", ["./scripts/page-modal-check.py", str(made)], tree, env)]
    else:
        say("UI smoke and page modal check skipped (require Xvfb, xdotool and lavapipe)")
    # A hostile page against the page program's walls, on a display of its own (skipped without Xvfb).
    last = [*last, Step("page check", ["./scripts/page-check.sh", str(made / "murdock-page")], tree, env)]
    if sys.platform == "linux":
        inline = ["./scripts/page-inline-check.py", str(made / "murdock-page-inline")]
        last = [*last, Step("page inline check", inline, tree, env)]
    Step.all_end(last)


def bring_back(tree):
    if tree == HERE:
        return
    new = git("ls-files", "-mo", "--exclude-standard", at=tree).splitlines()
    for seed in (f for f in new if "proptest-regressions" in f and (tree / f).is_file()):
        (HERE / seed).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(tree / seed, HERE / seed)
        say(f"kept the failing case: {seed}")


def prune(out, built):
    """Cargo never removes a unit, and names each after its features and dependencies."""
    units, files = set(), set()
    # Cargo says a line of JSON for each; a doc test says its own words between them.
    facts = [[json.loads(line) for line in b.read_text().splitlines() if line.startswith("{")] for b in built]
    if not all(any(f.get("success") for f in each) for each in facts):
        sys.exit("a build said nothing of what it made, so what nobody uses is unknown")
    for fact in (f for each in facts for f in each):
        for path in [*fact.get("filenames", []), fact.get("out_dir")]:
            if path:
                units.add(unit(path))
                if os.path.isfile(path):
                    files.add(os.stat(path).st_ino)
    old = time.time() - 86400
    freed = 0
    for folder in (out / "debug/build").glob("*/*"):
        # A program is reported where it is put for the person, as a second name of the unit's file.
        used = folder.name in units or any(f.stat().st_ino in files for f in folder.glob("out/*") if f.is_file())
        if used:
            os.utime(folder)
        elif OWN.match(folder.parent.name) or folder.stat().st_mtime < old:
            shutil.rmtree(folder, ignore_errors=True)
            freed += 1
    for folder in (out / "debug/incremental").glob("*"):
        if folder.stat().st_mtime < old:
            shutil.rmtree(folder, ignore_errors=True)
    if freed:
        say(f"removed {freed} units nothing uses")


def keep_for_worktrees(out):
    """The dependencies as built here, for a new worktree to start from (seed_target in scripts/instance.sh)."""
    if not sys.platform.startswith("linux"):
        return
    seed = out.with_name("seed")
    # Not clippy's folder too: a crate that reads its build script's folder comes out different in each, so clippy's
    # units do not fit on this one's, and rustc said "can't find crate for `rustversion`". Clippy checks them anew.
    made = list((out / "debug/build").glob("*/*"))
    units = {f"{f.parent.name}/{f.name}": f for f in made if not OWN.match(f.parent.name)}
    kept = {f"{f.parent.name}/{f.name}": f for f in (seed / "debug/build").glob("*/*")}
    gone, missing = kept.keys() - units.keys(), units.keys() - kept.keys()
    if not gone and not missing:
        return
    # Only what differs is written: all of it anew was 18 GB and 80 s for one changed dependency.
    # A worktree copying the seed holds the same lock, so no unit leaves under it.
    with open(out.with_name("seed.lock"), "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        for key in gone:
            shutil.rmtree(kept[key])
        by_crate = {}
        for key in missing:
            by_crate.setdefault(units[key].parent.name, []).append(str(units[key]))
        for crate, folders in by_crate.items():
            to = seed / "debug/build" / crate
            to.mkdir(parents=True, exist_ok=True)
            if subprocess.run([*CLONE, *folders, str(to)], capture_output=True).returncode:
                shutil.rmtree(seed, ignore_errors=True)
                return
        if (out / ".rustc_info.json").exists():
            shutil.copy2(out / ".rustc_info.json", seed)
    say(f"kept {len(units)} units for new worktrees, {len(missing)} of them new and {len(gone)} gone")


def start_from_seed(out):
    """A wiped check takes the dependencies back from the seed: built again they are a second copy, 5.6 GB of it."""
    seed, build, new = out.with_name("seed") / "debug/build", out / "debug/build", out / "seeding"
    if build.exists() or not seed.is_dir():
        return
    shutil.rmtree(new, ignore_errors=True)
    copied = subprocess.run(["flock", "-s", str(out.with_name("seed.lock")), *CLONE, str(seed), str(new)], capture_output=True)
    if copied.returncode:
        return shutil.rmtree(new, ignore_errors=True)
    # Whole or not at all: cargo would trust the half of a unit that a stopped copy left.
    build.parent.mkdir(exist_ok=True)
    new.rename(build)
    say("the build was wiped, so it starts from the seed's dependencies")


def unit(path):
    at = re.search(r"/debug/build/[^/]+/([^/]+)/", path + "/")
    return at and at[1]


def pid_file():
    return HERE / git("rev-parse", "--git-path", "check.pid")


def started(pid):
    """When that process began: a number alone is another's after a crash or a reboot."""
    own = Path(__file__).resolve().with_name("own-process.sh")
    ask = ["sh", "-c", '. "$0"; started_at "$1"', own, str(pid)]
    return subprocess.run(ask, capture_output=True, text=True).stdout.strip()


def running(path):
    """The process the file names, while it runs, if it began when the one that was written down did."""
    try:
        pid, began = path.read_text().split()
        return int(pid) if began == started(int(pid)) else None
    except (OSError, ValueError):
        return None


def claim(path):
    pid = running(path)
    if pid and pid != os.getpid():
        sys.exit(f"this checkout's check runs already (process {pid}); ./scripts/check.sh --stop ends it")
    began = started(os.getpid()) or sys.exit("own-process.sh cannot say when this check began")
    path.write_text(f"{os.getpid()} {began}")


def release(path):
    if running(path) == os.getpid():
        path.unlink()


def stop(path, wait=30):
    pid = running(path)
    if not pid:
        print("no check runs in this checkout")
        return
    os.kill(pid, signal.SIGTERM)
    end = time.monotonic() + wait
    while running(path) == pid and time.monotonic() < end:
        time.sleep(0.1)
    if running(path) == pid:
        sys.exit(f"the check (process {pid}) is still stopping its steps")
    print(f"stopped this checkout's check (process {pid})")


def main():
    if "--stop" in sys.argv[1:]:
        return stop(pid_file())
    mine = pid_file()
    claim(mine)
    try:
        if rust := subprocess.run([HERE / "scripts/rust.sh"], check=True, stdout=subprocess.PIPE, text=True).stdout.strip():
            os.environ["RUSTUP_TOOLCHAIN"] = rust
        check()
    finally:
        release(mine)


def check():
    again = "--again" in sys.argv[1:]
    out = target()
    files = files_tree()
    compiler = re.sub(r"\W+", "-", subprocess.check_output(["rustc", "-V"], text=True).strip())
    passed = out / "passed" / f"{files}-{compiler}"
    if passed.exists() and not again and not CI:
        # Their list and the commit messages can change while the files do not.
        names = [sys.executable, "-m", "unittest", "discover", "-s", "scripts", "-p", "test_private_names.py"]
        Step.all_end([Step("private names", names, HERE)])
        Step.verdict()
        print(f"these files passed on {time.strftime('%d %b at %H:%M', time.localtime(passed.stat().st_mtime))}")
        return
    quick = not CI and not again and quick_is_enough()
    if "--quick" in sys.argv[1:] and not quick:
        print("this change needs the full check")
        sys.exit(3)
    say("checking; ./scripts/check.sh --stop stops it")
    meanwhile = without_rust()
    if quick:
        say("only scripts, notes or pages changed, so nothing is built (--again checks it all)")
        Step.all_end(meanwhile)
        Step.verdict()
        return done(files, passed)
    with take_turn(out, meanwhile) as turn:
        Step.turn = (turn.fileno(),)
        start_from_seed(out)
        tree = HERE if CI else out / "tree"
        if tree != HERE:
            put(files, tree)
        try:
            with_rust(tree, out, meanwhile)
        finally:
            Step.stop()
    done(files, passed)


def done(files, passed):
    if files_tree() == files:
        passed.parent.mkdir(exist_ok=True)
        passed.touch()
    say("passed")


if __name__ == "__main__":
    for s in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, lambda *_: sys.exit("check stopped"))
    try:
        main()
    finally:
        Step.stop()
        Step.tell()
