#!/usr/bin/env python3
"""The daily upkeep jobs' code (docs/upkeep.md): what the T3 Code workflow and its agents call.

  upkeep.py install [--if-there]         put the workflow on this machine's T3 Code server
  upkeep.py uninstall                    take it off again
  upkeep.py status                       is it installed, and is it the copy in this checkout
  upkeep.py settings                     upkeep.toml as the workflow reads it
  upkeep.py cve                          what is vulnerable in this checkout and what fixes it
  upkeep.py models [--write]             model ids that are behind; --write moves them
  upkeep.py gate KIND COMMIT [--plan F]  is this commit only what the job may do
  upkeep.py make KIND [--plan F]         the change itself, committed, where that takes no thought
  upkeep.py track KIND COMMIT BRANCH     the commit as a local PR, named by its message
  upkeep.py verify KIND COMMIT [--plan F]  gate, scripts/check.sh and the release build's smoke test
  upkeep.py reviewer NAME KIND COMMIT    a reviewer's prompt for a verified commit
  upkeep.py land KIND COMMIT [--plan F]  push a verified commit to origin's main, rebased where main moved
  upkeep.py prove KIND COMMIT            check and smoke-test what landed, where that is a new commit
  upkeep.py tidy [BRANCH COMMIT [REPLACED]]    let go of build files nobody needs any more

KIND is `cve` or `models`. Every command but install, uninstall and status prints one JSON value
on its last line; what it ran goes to ~/.cache/murdock-upkeep/logs/.
"""

import argparse
import contextlib
import fcntl
import json
import os
import re
import shutil
import subprocess
import sys
from datetime import datetime, timedelta, timezone
from fnmatch import fnmatch
from pathlib import Path

if sys.version_info < (3, 11):
    sys.exit("upkeep needs Python 3.11 or later")

import tomllib

import cve
import models

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
CACHE = Path.home() / ".cache" / "murdock-upkeep"
SETTINGS = tomllib.loads((HERE / "upkeep.toml").read_text())
KINDS = ("cve", "models")
SHA = re.compile(r"^[0-9a-f]{40}$")
BRANCH = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._/-]{0,200}$")
WORKFLOW = "murdock-upkeep.ts"
# What decides whether a fix is good, and what puts the site up, is not a fix's to change.
JUDGES = ("upkeep/*", ".murdock/*", ".github/*", "scripts/*", "release/*", "skills/*", "AGENTS.md", "justfile", "t3.json",
          "site/scripts/*", "site/wrangler*", "site/.*", "site/public/_headers", "site/site.config.ts",
          ".claude/*", "CLAUDE.md", "*/CLAUDE.md", "*/AGENTS.md", "REVIEW.md", ".cargo/*", "*/.cargo/*", "rust-toolchain*",
          "build.rs", "*/build.rs", "*/build_release.rs", "crates/release/*", "crates/core/src/update/*")


def clean_env(**more):
    """This process's environment without what T3 Code's server adds for itself: an AppImage's
    libraries in a compiler's way, or a MURDOCK_ setting meant for another process."""
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("MURDOCK_", "ELECTRON_", "APPIMAGE", "APPDIR", "CARGO_TARGET"))
        and k not in ("LD_LIBRARY_PATH", "LD_PRELOAD", "NODE_OPTIONS", "ARGV0")
    }
    cargo = str(Path(env.get("CARGO_HOME", Path.home() / ".cargo")) / "bin")
    if cargo not in env.get("PATH", "").split(":"):
        env["PATH"] = f"{cargo}:{env.get('PATH', '/usr/bin:/bin')}"
    return env | more


def git(*args, at=None):
    ran = subprocess.run(["git", "-C", str(at or ROOT), *args], capture_output=True, text=True, env=clean_env())
    if ran.returncode:
        raise SystemExit(f"git {' '.join(args)}: {ran.stderr.strip()}")
    return ran.stdout.strip()


def paths(*args):
    """The names `git` lists. Without -z it writes one with an accent or a quote in it in another way, which no rule here knows."""
    return [name for name in git(args[0], "-z", *args[1:]).split("\0") if name]


def holds(old, new):
    return subprocess.run(["git", "-C", str(ROOT), "merge-base", "--is-ancestor", old, new]).returncode == 0


def main_checkout():
    return Path(git("rev-parse", "--path-format=absolute", "--git-common-dir")).parent


def known(kind, commit):
    if kind not in KINDS or not SHA.match(commit):
        raise SystemExit(f"not a job and a full commit: {kind!r} {commit!r}")


def evidence(commit):
    return CACHE / "evidence" / commit


@contextlib.contextmanager
def alone(name):
    """One at a time: a run that T3 Code started again must not build beside its first try."""
    CACHE.mkdir(parents=True, exist_ok=True)
    with open(CACHE / f"{name}.lock", "w") as file:
        fcntl.flock(file, fcntl.LOCK_EX)
        yield


def candidate(kind, commit):
    """The commit in a checkout of its own, so what is checked is what was committed."""
    tree = CACHE / f"candidate-{kind}"
    # Two reviewers of one commit ask at the same moment, and git refuses the second.
    with alone(f"tree-{kind}"):
        if (tree / ".git").exists():
            git("checkout", "-q", "-f", "--detach", commit, at=tree)
            git("clean", "-q", "-fd", at=tree)
        else:
            git("worktree", "prune")
            git("worktree", "add", "-q", "-f", "--detach", str(tree), commit)
    return tree


def read_plan(file):
    if not file:
        return {"moves": [], "allowed": []}
    plan = json.loads(sys.stdin.read() if file == "-" else Path(file).read_text())
    return {"moves": plan.get("moves", []), "allowed": plan.get("allowed", [])}


def locks(commit):
    """Every lockfile of `commit` that can be read: its text by its path."""
    files = paths("ls-tree", "-r", "--name-only", commit)
    return {f: git("show", f"{commit}:{f}") for f in files if f.rsplit("/", 1)[-1] in cve.ECOSYSTEMS}


def unread(commit):
    return [f for f in paths("ls-tree", "-r", "--name-only", commit) if f.rsplit("/", 1)[-1] in cve.UNREAD]


def offered():
    return models.catalog(
        os.environ.get("CLAUDE_MODEL_CATALOG", "~/.claude/cache/model-catalog"), SETTINGS["models"]["catalog_max_age_days"]
    )


def commands(commit, path):
    """The `scripts` of a package.json. Those of one that is not there are none."""
    if not git("ls-tree", commit, "--", path):
        return {}
    return json.loads(git("show", f"{commit}:{path}")).get("scripts", {})


def job_gate(kind, commit, plan):
    """Whether `commit` is only what its job may do, as sentences."""
    known(kind, commit)
    base = git("merge-base", "origin/main", commit)
    changed = paths("diff", "--name-only", "--no-renames", base, commit)
    if not changed:
        return ["the commit changes nothing"]
    if kind == "models":
        pins = SETTINGS["models"]["pins"]
        return [f"{path} is not a file this job may change" for path in changed if not any(fnmatch(path, p) for p in pins)]
    wrong = [f"{path} is not a file this job may change" for path in changed if any(fnmatch(path, p) for p in JUDGES)]
    wrong += [f"{path}: this job may not change what its `scripts` run" for path in changed if Path(path).name == "package.json" and commands(base, path) != commands(commit, path)]
    return wrong + cve.gate(locks(base), locks(commit), plan["moves"], set(plan["allowed"]), SETTINGS["min_age_days"])


def make(kind, plan):
    """The change made by code: most fixes are one `cargo update --precise`, and a model's name is a
    word. `done` false says what did not work, and an agent takes it from there."""
    git("fetch", "-q", "origin", "main")
    tree = candidate(kind, git("rev-parse", "origin/main"))

    def run(*command, at=tree):
        ran = subprocess.run(command, cwd=at, capture_output=True, text=True, env=clean_env(CARGO_TARGET_DIR=str(CACHE / "target")))
        return None if ran.returncode == 0 else f"{' '.join(command)}: {(ran.stderr or ran.stdout).strip()[-800:]}"

    wrong = []
    if kind == "models":
        moves = models.update(tree, SETTINGS["models"]["pins"], offered(), True)
        names = sorted({f"{m['from']} to {m['to']}" for m in moves})
        title, body = "The models named here are the newest of their family", names
        wrong = [m["effort"] for m in moves if "effort" in m]
    else:
        moves = plan["moves"]
        old_enough = cve.day(datetime.now(timezone.utc) - timedelta(days=SETTINGS["min_age_days"]))
        for m in moves:
            if cve.ecosystem(m["lockfile"]) == "npm":
                said = run("npm", "update", m["name"], "--package-lock-only", "--ignore-scripts", f"--before={old_enough}", at=(tree / m["lockfile"]).parent)
            else:
                said = run("cargo", "update", "-p", f"{m['name']}@{m['from']}", "--precise", m["to"], at=(tree / m["lockfile"]).parent)
            wrong += [said] if said else []
        names = sorted({m["name"] for m in moves})
        count = len({i for m in moves for i in m["clears"]})
        title = f"{' and '.join(names) if len(names) < 3 else f'{len(names)} packages'}: {count} known {'vulnerability' if count == 1 else 'vulnerabilities'} fixed"
        body = [f"{m['name']} {m['from']} to {m['to']} ({m['lockfile']}): {', '.join(m['clears'])}" for m in moves]
    if not git("status", "--porcelain", at=tree):
        return {"done": False, "commit": "", "branch": "", "summary": "", "note": "; ".join(wrong) or "nothing changed"}
    git("add", "-u", at=tree)
    git("commit", "-q", "-m", title, "-m", "\n".join(f"- {b}" for b in body), "-m", "Made by the daily upkeep job (docs/upkeep.md).", at=tree)
    commit = git("rev-parse", "HEAD", at=tree)
    branch = f"upkeep/{kind}-{commit[:9]}"
    git("branch", "-f", branch, commit)
    wrong += job_gate(kind, commit, plan)
    return {"done": not wrong, "commit": commit, "branch": branch, "summary": "; ".join(body)[:1500], "note": "; ".join(wrong)[:4000]}


def track(kind, commit, branch):
    """The local PR every change here lands through, its title and description the commit's own."""
    if not BRANCH.match(branch):
        raise SystemExit(f"not a branch: {branch!r}")
    tree = candidate(kind, commit)
    title, _, body = git("log", "-1", "--format=%B", commit).partition("\n")
    file = evidence(commit) / "description.md"
    file.write_text(body.strip() + "\n")
    where = git("for-each-ref", "--format=%(worktreepath)", f"refs/heads/{branch}")
    if not where:
        git("checkout", "-q", branch, at=tree)
    ran = subprocess.run(
        [binary(commit), "track", "main", "--title", title, "--description-file", str(file)],
        cwd=where or tree, env=clean_env(), capture_output=True, text=True,
    )
    if not where:
        git("checkout", "-q", "--detach", at=tree)
    return {"tracked": ran.returncode == 0, "said": (ran.stdout + ran.stderr).strip()[-500:]}


def logged(name, commit, command, tree, **env):
    """Run `command` in `tree`, its output in a log; the end of the log when it failed."""
    logs = CACHE / "logs"
    logs.mkdir(parents=True, exist_ok=True)
    log = logs / f"{datetime.now():%Y%m%d-%H%M%S}-{name}-{commit[:9]}.log"
    with open(log, "w") as out:
        ran = subprocess.run(command, cwd=tree, env=clean_env(**env), stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
    if ran.returncode == 0:
        return None
    return {"stage": name, "log": str(log), "detail": "\n".join(log.read_text(errors="replace").splitlines()[-60:])}


def verify(kind, commit, plan, landed=False):
    """`landed`: it is on main already, so there is no change left to hold against the job's rules."""
    known(kind, commit)
    out = evidence(commit)
    passed = out / "verified.json"
    with alone("verify"):
        # Always asked again, unlike the builds: what is vulnerable can change by the hour.
        wrong = [] if landed else job_gate(kind, commit, plan)
        if wrong:
            return {"ok": False, "failures": [{"stage": "gate", "log": "", "detail": "\n".join(wrong)}], "evidence": str(out)}
        if passed.exists():
            return json.loads(passed.read_text())
        tree = candidate(kind, commit)
        failed = logged("check", commit, ["./scripts/check.sh"], tree)
        if not failed:
            shutil.rmtree(out, ignore_errors=True)
            failed = logged(
                "smoke", commit, ["./scripts/release-smoke.sh", str(out)], tree,
                CARGO_TARGET_DIR=str(CACHE / "target"),
            )
        result = {"ok": not failed, "failures": [failed] if failed else [], "evidence": str(out)}
        if not failed:
            passed.write_text(json.dumps(result))
        return result


def binary(commit):
    found = evidence(commit) / "murdock" / "bin" / "murdock"
    if not found.exists():
        raise SystemExit(f"{commit} has no smoke-tested build; verify it first")
    return found


def reviewer(name, kind, commit):
    """The prompt as it stands on main: a fix cannot rewrite it."""
    known(kind, commit)
    target = f"{git('merge-base', 'origin/main', commit)}...{commit}"
    prompt = git("show", f"origin/main:upkeep/reviewers/{name}.md").replace("{target}", target)
    return {"prompt": prompt, "tree": str(candidate(kind, commit)), "murdock": str(binary(commit)), "evidence": str(evidence(commit))}


def land(kind, commit, plan):
    """Push a verified commit to main, never by force. Main moves more often than a full check takes,
    so a commit that fell behind is rebased here, held against the job's rules again and compiled,
    which takes a minute; `prove` then tests what landed. Only a conflict goes back to the agent."""
    known(kind, commit)
    if not (evidence(commit) / "verified.json").exists():
        raise SystemExit(f"{commit} was not verified, so it does not land")
    with alone("land"), alone("verify"):
        tip, why = commit, ""
        for _ in range(6):
            git("fetch", "-q", "origin", "main")
            if holds(tip, "origin/main"):
                return {"state": "landed", "commit": tip, "note": follow()}
            if not holds("origin/main", tip):
                tree = candidate(kind, commit)
                ran = subprocess.run(["git", "-C", str(tree), "rebase", "-q", "origin/main"], capture_output=True, text=True, env=clean_env())
                if ran.returncode:
                    subprocess.run(["git", "-C", str(tree), "rebase", "--abort"], capture_output=True, env=clean_env())
                    return {"state": "conflict", "commit": commit, "note": (ran.stdout + ran.stderr).strip()[-1500:]}
                tip = git("rev-parse", "HEAD", at=tree)
                if holds(tip, "origin/main"):
                    return {"state": "landed", "commit": tip, "note": "main has the same change already"}
                wrong = job_gate(kind, tip, plan)
                failed = None if wrong else logged("compile", tip, ["cargo", "check", "--workspace", "--locked"], tree, CARGO_TARGET_DIR=str(CACHE / "target"))
                if wrong or failed:
                    return {"state": "conflict", "commit": commit, "note": "on the newer main: " + ("; ".join(wrong) or failed["detail"][-1500:])}
            pushed = subprocess.run(
                ["git", "-C", str(ROOT), "push", "-q", "origin", f"{tip}:refs/heads/main"], capture_output=True, text=True, env=clean_env()
            )
            why = pushed.stderr.strip()[-500:]
        raise SystemExit(f"could not push to main: {why}")


def follow():
    """Bring the main checkout along where nothing of the user's is in the way."""
    main = main_checkout()
    if subprocess.run(["git", "-C", str(main), "symbolic-ref", "-q", "--short", "HEAD"], capture_output=True, text=True).stdout.strip() != "main":
        return f"{main} is on another branch; its main was left where it is"
    ran = subprocess.run(["git", "-C", str(main), "merge", "-q", "--ff-only", "origin/main"], capture_output=True, text=True, env=clean_env())
    return "" if ran.returncode == 0 else f"{main} was not brought along: {ran.stderr.strip()[:300]}"


def tidy(branch, landed, replaced=""):
    """The agent's branch put on the commit that landed, its worktree's build files, and the
    evidence of all but the last few commits. The worktree and its thread stay: they are T3 Code's."""
    freed = []
    if replaced.startswith("upkeep/") and replaced != branch:
        # The first try, which an agent went on from on a branch of its own.
        subprocess.run(["git", "-C", str(ROOT), "branch", "-D", replaced], capture_output=True, env=clean_env())
        freed.append(replaced)
    if branch:
        tree = None
        if landed and not git("for-each-ref", "--format=%(worktreepath)", f"refs/heads/{branch}"):
            git("branch", "-f", branch, landed)
        for line in git("worktree", "list", "--porcelain").splitlines():
            if line.startswith("worktree "):
                tree = Path(line.removeprefix("worktree "))
            elif line == f"branch refs/heads/{branch}" and tree != main_checkout():
                # So Murdock sees the local PR as merged though a rebase gave it another commit.
                if landed and not git("status", "--porcelain", at=tree):
                    git("reset", "-q", "--hard", landed, at=tree)
                if (tree / "target").is_dir():
                    shutil.rmtree(tree / "target", ignore_errors=True)
                    freed.append(str(tree / "target"))
    for parent, keep in ((CACHE / "evidence", 6), (CACHE / "logs", 40)):
        old = sorted(parent.glob("*"), key=lambda p: p.stat().st_mtime, reverse=True)[keep:]
        for path in old:
            shutil.rmtree(path) if path.is_dir() else path.unlink()
            freed.append(str(path))
    return {"freed": freed}


def workflows_dir():
    home = Path(os.environ.get("T3CODE_HOME", Path.home() / ".t3"))
    return Path(os.environ.get("T3CODE_WORKFLOWS", home / "workflows"))


def workflow_text():
    """The committed workflow told where this machine keeps the repository. A copy, not a link:
    the main checkout can be on any branch, and T3 Code does not see a linked file change."""
    text = (HERE / "workflows" / WORKFLOW).read_text()
    line = 'const REPO = "";'
    assert text.count(line) == 1
    return text.replace(line, f"const REPO = {json.dumps(str(main_checkout()))};")


def unfinished():
    """Runs of these jobs that still need the installed file: T3 Code refuses one that drops the
    version they started on, and would then go on with the old one without a word here."""
    t3 = os.environ.get("T3CODE_CLI_PATH") or str(Path.home() / ".t3/bin/t3")
    found = []
    for status in ("running", "waiting", "paused"):
        try:
            ran = subprocess.run([t3, "workflow", "list", "--status", status], capture_output=True, text=True, timeout=60)
        except (OSError, subprocess.TimeoutExpired):
            return None
        if ran.returncode:
            return None
        found += [line for line in ran.stdout.splitlines() if re.search(r"\bmurdock-(cve|models)\b", line)]
    return found


def install(only_if_there=False):
    to = workflows_dir() / WORKFLOW
    if only_if_there and not to.exists():
        return
    if to.exists() and to.read_text() == workflow_text():
        print(f"{to} is up to date")
        return
    waiting = unfinished() if to.exists() else []
    if waiting:
        print(f"{to} was left as it is until these runs end; then: just upkeep install")
        print("\n".join(f"  {line}" for line in waiting))
        return
    if waiting is None:
        print("T3 Code did not say whether a run is unfinished; if one is, it keeps the old file until you install again")
    to.parent.mkdir(parents=True, exist_ok=True)
    new = to.with_name(f".{WORKFLOW}.new")
    new.write_text(workflow_text())
    new.replace(to)
    print(f"{to} installed, for {main_checkout()}")
    print("Each job runs a day after its last run. Now: just upkeep-run cve")


def status():
    to = workflows_dir() / WORKFLOW
    if not to.exists():
        print(f"not installed: {to} is not there (just upkeep install)")
    else:
        same = to.read_text() == workflow_text()
        print(f"installed: {to}" + ("" if same else ", and this checkout's copy differs (just upkeep install)"))


def main():
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        print(__doc__.strip())
        return
    ask = argparse.ArgumentParser()
    sub = ask.add_subparsers(dest="do", required=True)
    sub.add_parser("install").add_argument("--if-there", action="store_true")
    for name in ("uninstall", "status", "cve", "settings"):
        sub.add_parser(name)
    sub.add_parser("models").add_argument("--write", action="store_true")
    for name in ("gate", "verify", "land"):
        p = sub.add_parser(name)
        p.add_argument("kind")
        p.add_argument("commit")
        p.add_argument("--plan")
    p = sub.add_parser("reviewer")
    for a in ("name", "kind", "commit"):
        p.add_argument(a)
    p = sub.add_parser("make")
    p.add_argument("kind", choices=KINDS)
    p.add_argument("--plan")
    p = sub.add_parser("track")
    for a in ("kind", "commit", "branch"):
        p.add_argument(a)
    p = sub.add_parser("prove")
    p.add_argument("kind")
    p.add_argument("commit")
    p = sub.add_parser("tidy")
    p.add_argument("branch", nargs="?")
    p.add_argument("commit", nargs="?")
    p.add_argument("replaced", nargs="?", default="")
    a = ask.parse_args()
    if a.do == "install":
        return install(a.if_there)
    if a.do == "uninstall":
        (workflows_dir() / WORKFLOW).unlink(missing_ok=True)
        return print("uninstalled")
    if a.do == "status":
        return status()
    if a.do == "cve":
        said = cve.plan(locks("HEAD"), SETTINGS["min_age_days"])
        said["unread"] = unread("HEAD")
        said["today"] = cve.day(datetime.now(timezone.utc))
    elif a.do == "models":
        said = {"moves": models.update(ROOT, SETTINGS["models"]["pins"], offered(), a.write)}
    elif a.do == "settings":
        said = SETTINGS
    elif a.do == "gate":
        said = {"wrong": job_gate(a.kind, a.commit, read_plan(a.plan))}
    elif a.do == "verify":
        said = verify(a.kind, a.commit, read_plan(a.plan))
    elif a.do == "reviewer":
        said = reviewer(a.name, a.kind, a.commit)
    elif a.do == "land":
        said = land(a.kind, a.commit, read_plan(a.plan))
    elif a.do == "make":
        said = make(a.kind, read_plan(a.plan))
    elif a.do == "track":
        known(a.kind, a.commit)
        said = track(a.kind, a.commit, a.branch)
    elif a.do == "prove":
        said = verify(a.kind, a.commit, read_plan(None), landed=True)
    else:
        said = tidy(a.branch, a.commit, a.replaced)
    print(json.dumps(said))


if __name__ == "__main__":
    main()
