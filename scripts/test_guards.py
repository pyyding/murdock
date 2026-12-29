"""What an agent here is stopped from, and the ordinary work that must pass. The commands marked "seen" are ones
agents ran here between September and December 2026: a guard that refuses one of them stalls somebody for hours."""

import json
import os
import re
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
GUARD = REPO / "scripts/guard"
HOOK = REPO / "scripts/hooks/pre-push"
AGENTS = ({"CLAUDE_CODE_CHILD_SESSION": "1"}, {"CODEX_THREAD_ID": "t"})
# What a terminal the person types into has: T3 and editors mark theirs too.
PERSON = {"T3CODE_THREAD_ID": "t", "CLAUDECODE": "1"}


def env(*more, **extra):
    marks = ("CLAUDECODE", "CLAUDE_CODE_CHILD_SESSION", "CODEX_THREAD_ID", "T3CODE_THREAD_ID", "CLAUDE_ENV_FILE", "BASH_ENV")
    out = {k: v for k, v in os.environ.items() if k not in marks and not k.startswith("GIT_")}
    for m in more:
        out |= m
    return out | extra


def run(*command, **how):
    return subprocess.run(command, capture_output=True, text=True, timeout=60, **how)


class ByName(unittest.TestCase):
    def setUp(self):
        """Stand-ins that say what they were given: nothing here signals anything."""
        self.dir = Path(self.enterContext(tempfile.TemporaryDirectory()))
        real = self.dir / "real"
        real.mkdir()
        for name in ("pkill", "killall"):
            (real / name).write_text(f'#!/bin/sh\necho "real {name} $*"\n')
            (real / name).chmod(0o755)
        self.rest = f"{real}{os.pathsep}{os.environ['PATH']}"
        self.path = f"{GUARD}{os.pathsep}{self.rest}"

    def test_an_agent_ends_nothing_by_name(self):
        for command in (
            "pkill murdock",
            'pkill -f "dx serve --hot-patch"',  # seen
            "pkill -x dx",  # seen
            "pkill -9 -f 'astro.*--port 4391'",  # seen
            'pkill -TERM -f "$PWD/target/debug/murdock$"',  # seen
            "pkill -STOP -f rustc",
            'pkill -f "cargo run -q -p murdock -- pr --help"',  # seen
            "pkill -SIGKILL rustc",
            "pkill -u me rustc",
            "bash -c 'pkill -f rustc'",
            "printf 'pkill -f rustc' | sh",
            "echo rustc | xargs pkill -f",
            "python3 -c 'import subprocess,sys; sys.exit(subprocess.run([\"pkill\", \"-f\", \"rustc\"]).returncode)'",
            "killall rustc",
            "killall -9 rustc",
            "killall -g rustc",  # its -g and -s are no pid's: the group of a name, and a signal
            "killall -s TERM rustc",
        ):
            for agent in AGENTS:
                with self.subTest(command=command, agent=agent):
                    said = run("sh", "-c", command, env=env(agent, PATH=self.path))
                    self.assertIn("refused: a name also fits", said.stderr)
                    self.assertIn('kill "$P"', said.stderr)
                    self.assertNotIn("real", said.stdout)
                    self.assertNotEqual(said.returncode, 0)

    def test_what_is_bound_to_a_pid_passes(self):
        for command in (
            "pkill -P 81249",  # seen
            "pkill -9 -P 81249",  # seen
            "pkill -P81249 sleep",
            "pkill --parent 81249",
            "pkill -g 81249",
            "pkill -s 81249",
            "pkill -TERM -s 81249",
            "pkill -F app.pid",
            "pkill -V",
            "killall -l",
        ):
            with self.subTest(command=command):
                said = run("sh", "-c", command, env=env(AGENTS[0], PATH=self.path))
                self.assertEqual((said.returncode, said.stdout.strip(), said.stderr), (0, f"real {command}", ""))

    def test_a_kill_by_pid_and_a_look_by_name_pass(self):
        script = """set -e
sleep 60 & P=$!; kill -0 "$P"; kill -STOP $P; kill -CONT $P; pgrep -P $$ >/dev/null; kill $P
sleep 60 & echo $! >"$1/x.pid"; kill $(cat "$1/x.pid")
setsid sleep 60 & P=$!; sleep 0.3; kill -- -$(ps -o pgid= -p $P | tr -d ' ')
pgrep -xc no-such-program || true
echo all"""
        for agent in AGENTS:
            said = run("bash", "-c", script, "bash", str(self.dir), env=env(agent, PATH=self.path))
            self.assertEqual((said.returncode, said.stdout.split()[-1]), (0, "all"), said.stderr)

    def test_the_person_is_not_refused(self):
        for who in ({}, PERSON):
            for command in ("pkill -f rustc", "killall rustc"):
                said = run("sh", "-c", command, env=env(who, PATH=self.path))
                self.assertEqual((said.returncode, said.stdout.strip()), (0, f"real {command}"), said.stderr)

    def test_codex_shells_have_the_guard_though_codex_sets_its_own_path(self):
        setting = tomllib.loads((REPO / ".codex/config.toml").read_text())["shell_environment_policy"]["set"]
        codex = env(AGENTS[1], setting, PATH=self.rest)
        (self.dir / "k.sh").write_text("#!/bin/bash\npkill -f rustc\n")
        for command in ("pkill -f rustc", "cd /; pkill rustc", "killall rustc", "bash -c 'pkill rustc'", f"bash {self.dir}/k.sh"):
            for at in (REPO, REPO / "scripts"):
                with self.subTest(command=command, at=at):
                    said = run("bash", "-c", command, env=codex, cwd=at)
                    self.assertIn("refused: a name also fits", said.stderr)
        said = run("bash", "-c", "pkill -P 81249; echo ${BASH_ENV-unset}", env=codex, cwd=REPO)
        self.assertEqual((said.stdout, said.stderr), ("real pkill -P 81249\nunset\n", ""))
        # Where there is no checkout, its shell works as ever.
        said = run("bash", "-c", "echo fine; pkill -f rustc", env=codex | {"GIT_CEILING_DIRECTORIES": str(self.dir.parent)}, cwd=self.dir)
        self.assertEqual((said.returncode, said.stdout), (0, "fine\nreal pkill -f rustc\n"), said.stderr)

    def test_no_script_of_ours_meets_the_guard(self):
        files = run("git", "ls-files", "scripts", "evals", "justfile", "crates", ".claude/skills/verify-murdock", cwd=REPO).stdout
        found = []
        for name in files.splitlines():
            path = REPO / name
            if name.startswith(("scripts/guard/", "scripts/hooks/", "scripts/test_guards.py")) or path.suffix == ".md" or not path.is_file():
                continue
            for n, line in enumerate(path.read_text(errors="replace").splitlines(), 1):
                if re.search(r"(^|[\s;&|(\"'])(pkill|killall)[\s\"']", line) and not line.lstrip().startswith("#"):
                    found.append(f"{name}:{n}: {line.strip()}")
        self.assertEqual(found, [], "end a process by its pid (scripts/own-process.sh)")


class Global(unittest.TestCase):
    """The person's git settings, in a made-up home that stands for theirs."""

    FILE = '[user]\n\tname = The \\"Real\\" One\n\temail = theirs@example.invalid\n[alias]\n\tst = status\n'

    def setUp(self):
        self.dir = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.home, self.made_up = self.dir / "theirs", self.dir / "made-up"
        self.file = self.home / ".config/git/config"
        self.file.parent.mkdir(parents=True)
        self.made_up.mkdir()
        self.file.write_text(self.FILE)
        # Every program of the person's desktop has XDG_CONFIG_HOME.
        self.theirs = env(HOME=str(self.home), XDG_CONFIG_HOME=str(self.home / ".config"), XDG_RUNTIME_DIR=str(self.dir))
        self.addCleanup(lambda: [os.chmod(p, 0o700) for p in (self.dir / "murdock-agents").glob("*/*")])
        self.agents = {"claude": self.session(), "codex": self.codex()}

    def session(self):
        """What a Claude session is given as it starts, by all that worktree-setup.sh writes for it."""
        given = self.dir / "env"
        given.write_text("")
        for _ in range(2):  # and again as it is resumed
            own = f'. {REPO}/scripts/instance.sh; seed_target() {{ :; }}; . /dev/stdin'
            setup = (REPO / "scripts/worktree-setup.sh").read_text().replace('. "$(dirname "$0")/instance.sh"', "").split("# Every worktree")[0]
            said = run("sh", "-c", f'. "{given}"; {own}', input=setup, cwd=REPO, env=self.theirs | {"CLAUDE_ENV_FILE": str(given)})
            self.assertEqual((said.returncode, said.stderr), (0, ""))
        return ["bash", "-c", f'. "{given}"; eval "$1"', "bash"], self.theirs

    def codex(self):
        setting = tomllib.loads((REPO / ".codex/config.toml").read_text())["shell_environment_policy"]["set"]
        return ["bash", "-c", 'cd "$2"; eval "$1"', "bash"], self.theirs | setting

    def sh(self, agent, command):
        shell, at = self.agents[agent]
        # Codex's shell starts in the checkout, where it finds its file.
        return run(*shell, command, str(self.dir), cwd=REPO if agent == "codex" else self.dir, env=at)

    def test_an_agent_never_writes_them(self):
        elsewhere = f"export HOME={self.made_up}"
        (self.dir / "s.sh").write_text(f"#!/bin/bash\n{elsewhere}\ngit config --global user.name t\n")
        run("git", "init", "-q", str(self.dir / "r"), env=self.theirs)
        run("git", "-C", str(self.dir / "r"), "commit", "-q", "--allow-empty", "-m", "one", env=self.theirs)
        for command in (
            "git config --global user.name t",
            f"{elsewhere}; git config --global user.name t",  # seen
            f"bash {self.dir}/s.sh",  # seen
            "git config --global --add user.name t",
            "git config --global --replace-all user.name t",
            "git config --global --unset user.name",
            "git config --global --remove-section user",
            "git config set --global user.name t",
            "GIT_EDITOR='echo x >>' git config --global --edit",
            f"git -C r rebase --abort 2>/dev/null; git -C r rebase -q --root --exec 'bash {self.dir}/s.sh'",
            "git -c alias.x='!git config --global user.name t' x",
            "git -C r maintenance register",
            "python3 -c 'import subprocess, sys; sys.exit(subprocess.run([\"git\", \"config\", \"--global\", \"user.name\", \"t\"]).returncode)'",
        ):
            for agent in self.agents:
                with self.subTest(command=command, agent=agent):
                    said = self.sh(agent, command)
                    self.assertNotEqual(said.returncode, 0)
                    self.assertIn("REFUSED-these-are-the-persons-git-settings", said.stderr)
                    self.assertIn("set-HOME,-XDG_CONFIG_HOME-and-GIT_CONFIG_GLOBAL-to-a-made-up-home", said.stderr)
                    self.assertEqual(self.file.read_text(), self.FILE)
                    self.assertFalse((self.home / ".gitconfig").exists())
                    self.assertEqual(self.sh(agent, "git config user.name").stdout, 'The "Real" One\n', "nor what stands for them")

    def test_an_agent_reads_them_and_writes_its_own(self):
        for agent in self.agents:
            for command, says in (
                ("git config user.name", 'The "Real" One'),
                ("git config alias.st", "status"),
                ("git config --global user.name", 'The "Real" One'),
                ("git config --global --get user.email", "theirs@example.invalid"),
                (f"D={self.made_up}; export HOME=$D XDG_CONFIG_HOME=$D/.config GIT_CONFIG_GLOBAL=$D/.gitconfig; git config --global user.name t; git config user.name", "t"),
                (f"git init -q r{agent}; git -C r{agent} config user.name t; git -C r{agent} config user.name", "t"),
            ):
                with self.subTest(command=command, agent=agent):
                    said = self.sh(agent, command)
                    self.assertEqual((said.returncode, said.stdout.strip(), said.stderr), (0, says, ""))
        # With no address of theirs, too.
        self.file.write_text("[user]\n\tname = New\n")
        self.agents["claude"] = self.session()
        self.assertEqual([self.sh(a, "git config --global user.name").stdout for a in self.agents], ["New\n"] * 2, "as it is by now")

    def test_an_agent_in_another_home_leaves_the_others_theirs(self):
        there = self.made_up / ".config/git/config"
        there.parent.mkdir(parents=True)
        there.write_text("[user]\n\tname = Made up\n")
        setting = self.agents["codex"][1]
        moved = setting | {"HOME": str(self.made_up), "XDG_CONFIG_HOME": str(self.made_up / ".config")}
        said = run(*self.agents["codex"][0], "git config user.name", str(self.dir), cwd=REPO, env=moved)
        self.assertEqual(said.stdout, "Made up\n")
        self.assertEqual(self.sh("claude", "git config user.name").stdout, 'The "Real" One\n')

    def test_the_person_writes_their_own(self):
        said = run("sh", "-c", "git config --global user.name Theirs", env=self.theirs | PERSON)
        self.assertEqual((said.returncode, said.stderr), (0, ""))
        self.assertIn("name = Theirs", self.file.read_text())


class Push(unittest.TestCase):
    def setUp(self):
        self.dir = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.env = env(HOME=str(self.dir), GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        self.git("init", "-q", "--bare", "-b", "main", "host.git", at=self.dir)
        main = self.dir / "main"
        (main / "scripts/hooks").mkdir(parents=True)
        shutil.copy(REPO / "scripts/worktree-setup.sh", main / "scripts")
        for name in ("instance.sh", "own-display.sh", "own-session.sh", "own-process.sh"):
            shutil.copy(REPO / "scripts" / name, main / "scripts")
        shutil.copy(HOOK, main / "scripts/hooks")
        self.git("init", "-q", "-b", "main", at=main)
        self.git("config", "user.email", "a@example.invalid", at=main)
        self.git("config", "user.name", "A", at=main)
        self.git("add", ".", at=main)
        self.commit("one", main)
        self.git("remote", "add", "origin", "../host.git", at=main)
        self.git("push", "-q", "origin", "main", at=main)
        self.main, self.work = main, self.dir / "work"
        self.git("worktree", "add", "-q", "-b", "task", str(self.work), at=main)
        # git finds ../host.git from the folder it is run in.
        self.git("remote", "set-url", "origin", str(self.dir / "host.git"), at=main)

    def git(self, *args, at=None, who=None, ok=True):
        said = run("git", *args, cwd=at or self.work, env=self.env | (who or {}))
        if ok:
            self.assertEqual(said.returncode, 0, said.stderr)
        return said

    def commit(self, text, at=None, *more):
        self.git("commit", "-q", "--allow-empty", "-m", text, *more, at=at)

    def setup_worktree(self, at=None):
        said = run("./scripts/worktree-setup.sh", cwd=at or self.work, env=self.env)
        self.assertEqual(said.returncode, 0, said.stderr)
        return self.main / ".git/hooks/pre-push"

    def host(self, branch="main"):
        return self.git("ls-remote", "origin", f"refs/heads/{branch}").stdout.split("\t")[0]

    def test_no_agent_rewrites_or_deletes_main(self):
        self.setup_worktree()
        # Somebody else's commit, fetched, and one this clone has never seen: both would be lost.
        for seen in (True, False):
            self.git("clone", "-q", "host.git", f"other{seen}", at=self.dir)
            other = self.dir / f"other{seen}"
            self.git("config", "user.email", "b@example.invalid", at=other)
            self.git("config", "user.name", "B", at=other)
            self.commit(f"theirs {seen}", other)
            self.git("push", "-q", "origin", "main", at=other)
            if seen:
                self.git("fetch", "-q")
            at_host = self.host()
            self.git("config", "alias.pf", "push --force")
            for command in (
                "git push --force origin HEAD:main",
                "git push -f origin HEAD:main",
                "git push --force-with-lease=main:" + at_host + " origin HEAD:main",
                "git push origin +HEAD:main",
                "git push origin +HEAD:refs/heads/main",
                "git pf origin HEAD:main",
                "git -c remote.origin.push=+HEAD:main push origin",
                "git push --mirror origin",
                "git push origin :main",
                "git push --delete origin main",
                "bash -c 'git push -f origin HEAD:main'",
                "python3 -c 'import subprocess; subprocess.run([\"git\", \"push\", \"-f\", \"origin\", \"HEAD:main\"], check=True)'",
            ):
                for agent in AGENTS:
                    with self.subTest(command=command, seen=seen, agent=agent):
                        said = run("sh", "-c", command, cwd=self.work, env=self.env | agent)
                        self.assertNotEqual(said.returncode, 0)
                        self.assertIn("refused: this push would", said.stderr)
                        self.assertIn("rebase your work on origin/main", said.stderr)
                        self.assertNotIn("verify", said.stderr)
                        self.assertEqual(self.host(), at_host)

    def test_ordinary_pushes_pass(self):
        self.setup_worktree()
        agent = AGENTS[0]
        self.commit("two")
        self.git("push", "-q", "origin", "HEAD:main", who=agent)  # seen
        self.git("merge", "-q", "--ff-only", "task", at=self.main)
        self.commit("three", self.main)
        self.git("-C", str(self.main), "push", "-q", "origin", "main", who=agent)  # seen
        self.assertEqual(self.host(), self.git("rev-parse", "HEAD", at=self.main).stdout.strip())
        self.git("push", "-q", "origin", "main", at=self.main, who=agent)  # nothing new
        self.git("push", "-q", "-u", "origin", "task", who=agent)  # seen
        was = self.host("task")
        self.commit("mine", None, "--amend")
        # As the app sends a restacked branch (crates/core/src/git/mod.rs).
        self.git("push", "--porcelain", "--set-upstream", "origin", f"--force-with-lease=task:{was}", "task", who=agent)
        self.assertEqual(self.host("task"), self.git("rev-parse", "task").stdout.strip())
        self.git("push", "-q", "origin", "--delete", "task", who=agent)  # seen
        self.git("tag", "v1")
        self.git("push", "-q", "origin", "v1", who=agent)

    def test_the_persons_own_push_is_never_refused(self):
        self.setup_worktree()
        for who in ({}, PERSON):
            self.commit(f"theirs, over main {who}", None, "--amend")
            self.git("push", "-q", "--force", "origin", "HEAD:main", who=who)
            self.assertEqual(self.host(), self.git("rev-parse", "HEAD").stdout.strip())

    def test_the_hook_is_put_only_where_there_is_none(self):
        hook = self.setup_worktree()
        self.assertTrue(os.access(hook, os.X_OK))
        self.assertEqual([p.name for p in hook.parent.glob("pre-push*") if p.suffix != ".sample"], ["pre-push"])
        hook.write_text("#!/bin/sh\necho theirs\n")
        self.setup_worktree(self.main)
        self.assertIn("theirs", hook.read_text())
        hook.unlink()
        hook.symlink_to("gone")
        self.setup_worktree()
        self.assertTrue(hook.is_symlink())
        hook.unlink()
        own = self.dir / "own-hooks"
        own.mkdir()
        self.git("config", "core.hooksPath", str(own))
        self.setup_worktree()
        self.assertEqual((hook.exists(), list(own.iterdir())), (False, []))

    def test_a_main_checkout_without_the_hook_pushes_as_ever(self):
        self.setup_worktree()
        (self.main / "scripts/hooks/pre-push").unlink()
        self.commit("two")
        self.git("push", "-q", "origin", "HEAD:main", who=AGENTS[0])


def before(tool):
    """The command that .claude/settings.json runs before `tool`."""
    hooks = json.loads((REPO / ".claude/settings.json").read_text())["hooks"]["PreToolUse"]
    [command] = [h["command"] for m in hooks if tool in m["matcher"].split("|") for h in m["hooks"]]
    return command


class Settings(unittest.TestCase):
    """The command of .claude/settings.json, given what Claude gives it."""

    def setUp(self):
        self.dir = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.home, self.sandbox = self.dir / "home", self.dir / "sandbox"
        for home in (self.home, self.sandbox):
            (home / ".claude/skills").mkdir(parents=True)
        (self.home / ".claude/skills/linked").symlink_to(REPO / "skills")
        (self.dir / "way-in").symlink_to(self.home / ".claude")
        hooks = json.loads((REPO / ".claude/settings.json").read_text())["hooks"]["PreToolUse"]
        self.assertEqual([h["matcher"] for h in hooks], ["Edit|Write|NotebookEdit", "Bash"])
        self.command = before("Write")
        self.assertEqual({before("Edit"), before("NotebookEdit")}, {self.command})

    def ask(self, path, field="file_path", project=REPO):
        given = json.dumps({"tool_name": "Write", "tool_input": {field: str(path), "content": "x"}})
        return run("sh", "-c", self.command, input=given, env=env(HOME=str(self.home), CLAUDE_PROJECT_DIR=str(project)))

    def test_the_persons_settings_are_refused(self):
        for name in (
            ".config/murdock/config.toml", ".config/murdock/machine/remotes.json", ".claude/settings.json", ".claude/CLAUDE.md",
            ".claude/skills/new/SKILL.md", ".claude/skills/linked/murdock-artifacts/SKILL.md", ".claude/agents/a.md",
            ".claude/plugins/a.json", ".codex/config.toml", ".codex/AGENTS.md", ".codex/rules/default.rules",
        ):
            for path in (self.home / name, f"~/{name}", f"{self.home}/code/../{name}"):
                with self.subTest(path=path):
                    said = self.ask(path)
                    self.assertEqual(said.returncode, 2)
                    self.assertIn("is the person's own", said.stderr)
                    self.assertIn("scripts/sandbox.sh", said.stderr)
        self.assertEqual(self.ask(self.dir / "way-in/settings.json").returncode, 2)
        self.assertEqual(self.ask(self.home / ".claude/skills/a.ipynb", "notebook_path").returncode, 2)

    def test_ordinary_files_pass(self):
        for path in (
            self.home / ".claude/projects/-a-project/memory/MEMORY.md",  # seen
            self.home / ".claude/projects/-a-project/memory/reach-scope.md",  # seen
            self.home / ".claude/settings.json.md",
            self.home / ".config/murdock-notes/a.md",
            self.home / ".cache/murdock-reach/a.md",  # seen
            # A made-up home has the same folders.
            self.sandbox / ".config/murdock/config.toml",
            self.sandbox / ".claude/CLAUDE.md",
            self.sandbox / ".codex/AGENTS.md",
            REPO / ".claude/settings.json",
            REPO / ".claude/skills/verify-murdock/SKILL.md",
            REPO / "skills/murdock-artifacts/SKILL.md",
        ):
            with self.subTest(path=path):
                said = self.ask(path)
                self.assertEqual((said.returncode, said.stderr), (0, ""))

    def test_a_branch_without_the_script_edits_as_ever(self):
        # python3 ends with 2 on a missing file, which is how a hook refuses.
        self.assertEqual(self.ask(self.home / ".claude/settings.json", project=self.dir).returncode, 0)


class Screen(unittest.TestCase):
    """Which commands open the app's window on the person's screen. Only their text is given: none is ever run."""

    OPENS = (
        "target/debug/murdock",  # seen
        "./target/debug/murdock &",
        "/home/me/wt/target/release/murdock 2>&1 | head",
        "target/x86_64-unknown-linux-gnu/debug/murdock >/dev/null 2>&1",
        '"$PWD/target/debug/murdock"',
        "cd target/debug && ./murdock",
        "murdock",
        "BIN=target/debug/murdock; $BIN",
        'B="$PWD/target"; "${B}/debug/murdock" & sleep 2; kill $!',
        "MURDOCK_FORGE=fake HOME=/tmp/h target/debug/murdock",
        "export HOME=/tmp/h; target/debug/murdock",
        "env -u DISPLAY -i HOME=/tmp/h target/debug/murdock",
        "timeout 5 target/debug/murdock",
        "timeout -k 1 5 nohup setsid target/debug/murdock &",
        "RUST_BACKTRACE=1 exec target/debug/murdock",
        "cargo build -q -p murdock && target/debug/murdock",
        "cargo build\ntarget/debug/murdock\n",
        "cargo build \\\n  -q; \\\n target/debug/murdock",
        "ls # a look\ntarget/debug/murdock",
        "if true; then target/debug/murdock; fi",
        "(cd /tmp; target/debug/murdock)",
        "out=$(target/debug/murdock 2>&1)",
        'echo "said: $(timeout 3 target/debug/murdock)"',
        "echo `target/debug/murdock`",
        "bash -c 'target/debug/murdock'",
        'sh -ec "sleep 1; target/debug/murdock"',
        "bash <<'EOF'\ntarget/debug/murdock\nEOF",
        "cat <<EOF >a.txt\nmurdock pr\nEOF\ntarget/debug/murdock",
        "eval target/debug/murdock",
        "target/debug/murdock murdock://pr/1",
        "target/debug/murdock lab",
        "target/debug/murdock open src/a.rs:3",
        "cargo run -p murdock",
        "cargo run -q -p murdock --",
        "cargo run --release --bin=murdock -- lab",
        "cargo run -q --package murdock --features x -- murdock://pr/1",
        "cargo -q run -p murdock",
        "cd crates/desktop && cargo run",
        "cargo run --manifest-path crates/desktop/Cargo.toml",
        "R='cargo run -q -p murdock --'; $R",
        "timeout --signal KILL 5 target/debug/murdock",
        "target/debug/murdock > >(tee /tmp/log) 2>&1",
        "case $x in a) echo;; b) target/debug/murdock;; esac",
        "case $x in a) echo;; esac; target/debug/murdock",
        "xdg-open murdock://pr/1",
    )
    PASSES = (
        # The command line.
        "target/debug/murdock pr conventions",
        "cargo run -q -p murdock -- track main --title 'A page' --description-file d.md",
        "cargo run -q -p murdock -- diff",
        "cargo run -q -p murdock version",
        "cargo run -q -p murdock-release -- plan",
        "target/debug/murdock --version",
        "target/debug/murdock open --help",  # seen
        "BIN=target/debug/murdock; for c in pr diff; do $BIN $c; done",
        'target/debug/murdock "$@"',
        "murdock comments 2>/dev/null | head",
        # The ways to see the window unseen.
        "scripts/sandbox.sh /tmp/d target/debug/murdock",
        "MURDOCK_BIN=target/debug/murdock scripts/sandbox.sh /tmp/d sh -c 'target/debug/murdock'",
        "/repo/.git/murdock-programme/clean-home.sh /tmp/d target/debug/murdock version",
        "/repo/.git/murdock-programme/clean-home.sh /tmp/d target/debug/murdock",
        "just up",
        "just up lab",
        "just open src/a.rs:3",
        "just run",
        "scripts/headless.sh up murdock://pr/1",
        "MURDOCK_HEADLESS_BIN=$PWD/target/debug/murdock .claude/skills/verify-murdock/scripts/vm launch",
        ".claude/skills/verify-murdock/scripts/vm sh x -- target/debug/murdock",
        # Its name in the words of another command.
        "cargo build -q -p murdock",
        "just test --bin murdock -- worktree_page",
        "ls -l target/debug/murdock; file target/debug/murdock",
        "[ -x target/debug/murdock ] && echo there",
        "pgrep -af target/debug/murdock",
        "command -v murdock || which murdock",
        "cp target/debug/murdock /tmp/before",
        "grep -rn 'x; target/debug/murdock' scripts",
        "echo done # then target/debug/murdock",
        "git commit -m \"$(cat <<'EOF'\nIt opens\n\nmurdock\nEOF\n)\"",
        "cat > note.md <<'EOF'\ntarget/debug/murdock\nEOF",
        "python3 - <<'EOF'\nimport os\nmurdock\nEOF",
        "case $x in murdock) echo app ;; esac",
        "case $x in a) echo;; murdock|b) echo;; esac",
        "apps=(murdock); echo ${apps[0]}",
        "cd apps/thing && cargo run",
        "cd crates/desktop && cargo run -p murdock -- pr",
        "R='target/debug/murdock pr'; $R",
        "xdg-open https://example.com",
        "setsid bash -c 'murdock absorb > '$S'/out 2>&1; echo $? >> '$S'/out' &",  # seen
        "murdock() { cargo run -q -p murdock -- \"$@\"; }; murdock pr",
        "",
        "echo 'never closed",
        "echo $(",
    )

    def ask(self, command, project=REPO):
        given = json.dumps({"tool_name": "Bash", "tool_input": {"command": command}})
        return run("sh", "-c", before("Bash"), input=given, env=env(CLAUDE_PROJECT_DIR=str(project)))

    def test_the_window_is_never_opened_on_the_persons_screen(self):
        for command in self.OPENS:
            with self.subTest(command=command):
                said = self.ask(command)
                self.assertEqual(said.returncode, 2, said.stderr)
                for instead in ("verify-murdock/scripts/vm launch", " DIR just up", "cargo run -q -p murdock -- COMMAND"):
                    self.assertIn(instead, said.stderr)

    def test_everything_else_goes_on(self):
        for command in self.PASSES:
            with self.subTest(command=command):
                said = self.ask(command)
                self.assertEqual((said.returncode, said.stderr), (0, ""))
        self.assertEqual(self.ask(self.OPENS[0], project=Path("/nowhere")).returncode, 0)

    def test_every_argument_that_opens_a_window_is_known(self):
        main = (REPO / "crates/desktop/src/main.rs").read_text()
        self.assertEqual(len(re.findall(r"\b(?:run_window|run_lab)\(", main)), 4, "a new way to open a window: OPENS in own-screen.py")


if __name__ == "__main__":
    unittest.main()
