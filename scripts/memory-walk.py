#!/usr/bin/env python3
"""What the app holds over a day's use: a made-up home on the fake host, unseen, walked the same way each round.

    scripts/memory-walk.py [--runs N] [--idle SECONDS] [--rounds N] [--bin PATH] [--json FILE]
    scripts/memory-walk.py --texts    pages with ten long text files each, in a small world of its own

The runs go side by side, each in a copy of the world, and the table shows the middle one and how far apart they are.
MB of private memory (Anonymous of smaps_rollup). lavapipe keeps the graphics card's textures in the window's shared
memory, so those are a column of their own. `--bin` measures another build.
The windows together never take more than 1.5 GB: past that the walk ends there and says so.
"""
import argparse, fcntl, json, os, random, re, shutil, signal, socket, statistics, subprocess, tempfile, time, urllib.parse, urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "target" / "memory-walk"
WORLD = OUT / "world"
VERSION = "4"
FILES, PRS, HUGE = 30000, 24, 25
WORDS = "account balance cache client config count cursor driver entry event filter handler index invoice ledger limit order page parser plan policy queue record region report request result route schedule session shard stream tenant token usage value window worker".split()


def word(i):
    return WORDS[i % len(WORDS)]


def env_of(home):
    """Every place a program looks for the person's own things, moved into `home`."""
    keep = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "TMPDIR", "USER", "LOGNAME", "SHELL")}
    run = Path(tempfile.mkdtemp(prefix="murdock-mem.", dir="/tmp"))
    return keep | {
        "HOME": str(home), "XDG_CONFIG_HOME": f"{home}/.config", "XDG_DATA_HOME": f"{home}/.local/share",
        "XDG_CACHE_HOME": f"{home}/.cache", "XDG_STATE_HOME": f"{home}/.local/state", "XDG_RUNTIME_DIR": str(run),
        "DBUS_SESSION_BUS_ADDRESS": f"unix:path={run}/bus", "GIT_CONFIG_GLOBAL": f"{home}/.gitconfig",
        "GIT_ALLOW_PROTOCOL": "file", "MURDOCK_FORGE": "fake", "MURDOCK_SECRETS": "file",
        "MURDOCK_FAKE_SEED": f"{home}/seed.json", "MURDOCK_FAKE_ORIGIN": f"{home}/origin.git",
        "MURDOCK_FAKE_KEEP": f"{home}/fake-host.json",
    }


def code(rng, ext, lines):
    """Something that reads and colours like code: the grammars, the index and the diff all work for it."""
    out, n = [], 0
    while len(out) < lines:
        a, b, c, d = (rng.choice(WORDS) for _ in range(4))
        n += 1
        if ext == "rs":
            out += [f"/// The {a} of a {b}, by its {c}.", f"pub fn {a}_{b}_{n}({c}: &str, {d}: usize) -> Result<Option<{a.title()}>, Error> {{",
                    f"    let {b} = {c}.trim().split('/').nth({d} % {n + 1}).unwrap_or(\"{d}\");",
                    f"    if {b}.len() > {n * 7} {{", f"        tracing::warn!(%{b}, \"{a} {c} is too long\");", "        return Ok(None);", "    }",
                    f"    Ok(Some({a.title()} {{ {b}: {b}.to_string(), {d} }}))", "}", ""]
        elif ext == "json":
            out += [f'  "{a}_{b}_{n}": {{ "{c}": {n * 3}, "{d}": ["{a}", "{b}", true] }},']
        else:
            out += [f"// The {a} of a {b}, by its {c}.", f"export async function {a}{b.title()}{n}({c}: string, {d} = {n}): Promise<{a.title()} | null> {{",
                    f"  const {b} = await fetch(`/api/{a}/${{{c}}}?{d}=${{{d}}}`, {{ method: \"GET\" }});",
                    f"  if (!{b}.ok) throw new Error(\"{a} {c}: \" + {b}.status);", f"  return ({b}.json() as Promise<{a.title()}>);", "}", ""]
    out = out[:lines]
    if ext == "json":
        out = ["{", *out, f'  "end": {n}', "}"]
    return "\n".join(out) + "\n"


def made(part, make):
    """Makes a part of the world once: each has its own mark, so an edit here makes only that part again."""
    mark = OUT / f"{part}-{VERSION}"
    if not mark.exists():
        make()
        mark.touch()


def make_code(home, env, rng):
    for old in ("code", "origin.git", ".config"):
        shutil.rmtree(home / old, ignore_errors=True)
    work = home / "code" / "ledger"
    work.mkdir(parents=True)

    def git(*args, cwd=work, **kw):
        return subprocess.run(["git", *args], cwd=cwd, env=env | {"GIT_AUTHOR_DATE": "2026-11-01T10:00:00Z", "GIT_COMMITTER_DATE": "2026-11-01T10:00:00Z"},
                              check=True, capture_output=True, text=True, **kw).stdout
    (home / ".gitconfig").write_text("[user]\n\tname = Astrid\n\temail = astrid@example.invalid\n[init]\n\tdefaultBranch = main\n[gc]\n\tauto = 0\n[core]\n\tcheckStat = minimal\n\ttrustctime = false\n")
    paths = []
    for i in range(FILES):
        ext = ("rs", "ts", "tsx", "ts", "rs", "json")[i % 6]
        p = f"{('crates', 'web', 'services', 'libs')[i % 4]}/{word(i % 41)}/{word(i // 41)}/{word(i % 37)}_{i}.{ext}"
        paths.append(p)
        f = work / p
        f.parent.mkdir(parents=True, exist_ok=True)
        # Most are short, and the first hundreds, which the pull requests change, as long as files people change.
        f.write_text(code(rng, ext, rng.randint(300, 900) if i < 700 else rng.randint(12, 70)))
    git("init", "-q")
    git("add", ".")
    git("commit", "-qm", "Start")
    prs, comments, branch = [], [], "main"
    for n in range(1, PRS + 2):
        into = "main" if n % 4 == 1 or n == HUGE else branch
        git("checkout", "-q", into)
        branch = f"pay-{400 + n}-{WORDS[n]}-{WORDS[n + 9]}"
        git("checkout", "-qb", branch)
        for part in range(3):
            touched = paths[:420][part::3] if n == HUGE else rng.sample(paths[:600], 7)
            for p in touched:
                f = work / p
                lines = f.read_text().splitlines()
                for _ in range(12 if n == HUGE else 5):
                    at = rng.randrange(3, max(4, len(lines) - 12))
                    lines[at:at + rng.randint(0, 6)] = code(rng, p.rsplit(".", 1)[1], rng.randint(1, 9)).splitlines()
                f.write_text("\n".join(lines) + "\n")
            git("commit", "-qam", f"{WORDS[n].title()} part {part + 1}")
        text = "\n\n".join(f"## {rng.choice(WORDS).title()}\n\n" + " ".join(rng.choice(WORDS) for _ in range(60)) + ".\n\n- `" + rng.choice(WORDS) + "` first\n- then **" + rng.choice(WORDS) + "**" for _ in range(4))
        prs.append({"branch": branch, "into": into, "title": f"PAY-{400 + n} {WORDS[n].title()} for every {WORDS[n + 9]}", "description": text,
                    "author": None if n % 2 else "Carla Mendes", "at": f"2026-11-{1 + n % 28:02}T09:00:00+00:00",
                    "reviewers": [{"id": "me", "name": "Astrid", "approved": False, "changes_requested": False, "asked_again": False, "is_me": True, "avatar": None}] if n % 2 == 0 else [],
                    "builds": [{"links": [], "name": b, "state": "Passed", "url": f"https://ci.example/{b}", "description": None, "updated_on": "2026-11-18T09:00:00Z"} for b in ("lint", "unit", "e2e")]})
        for k in range(10):
            comments.append({"branch": branch, "author": "Jonas Berg" if k % 2 else None, "at": "2026-11-18T10:00:00+00:00", "body": " ".join(rng.choice(WORDS) for _ in range(40)) + ".",
                             "reply_to": k if k % 3 == 2 else None, "resolved": k == 9})
    git("checkout", "-q", "main")
    git("clone", "-q", "--bare", str(work), str(home / "origin.git"), cwd=home)
    git("remote", "add", "origin", str(home / "origin.git"))
    git("fetch", "-q")
    for other in ("payments", "console"):
        git("clone", "-q", str(home / "origin.git"), str(home / "code" / other), cwd=home)
        git("sparse-checkout", "set", "--no-cone", "/crates/account/", "/web/balance/", cwd=home / "code" / other)
    (home / "seed.json").write_text(json.dumps({"alone": True, "prs": prs, "comments": comments}))
    repos = "".join(f'[[repos]]\nprovider = "bitbucket"\nworkspace = "acme"\nrepo = "{r}"\npath = "{home}/code/{r}"\n' for r in ("ledger", "payments", "console"))
    (home / ".config/murdock").mkdir(parents=True)
    (home / ".config/murdock/config.toml").write_text(repos)


def make_media(home, env):
    kept = home / "kept"
    kept.mkdir(exist_ok=True)

    # Pictures as people paste them: a screenshot of a Retina window, and one of a phone.
    def shot(i):
        size = "2880x1800" if i % 3 else "1290x2796"
        subprocess.run(["magick", "-size", size, "-seed", str(i), f"plasma:hsl({i * 30},40%,60%)-hsl({i * 50 % 360},30%,30%)", "-colors", "64", f"{kept}/shot-{i}.png"], check=True, env=env)
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(shot, range(12)))
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=1920x1080:rate=30:duration=20", "-pix_fmt", "yuv420p", f"{kept}/walk.mp4"], check=True, env=env)
    (kept / "build.log").write_text("".join(f"2026-11-18T10:{i // 60 % 60:02}:{i % 60:02}Z [{word(i % 41)}] step {i}: {word(i % 37)} {word(i % 29)} finished in {i % 977} ms\n" for i in range(120000)))
    rows = "".join(f"<tr><td>{word(i % 41)}</td><td>{i * 7 % 991}</td><td>{i * 13 % 877}</td></tr>" for i in range(1500))
    (kept / "report.html").write_text(f"<!doctype html><title>Latency</title><style>td{{padding:4px 12px}}</style><h1>Latency</h1><canvas id=c width=900 height=300></canvas><table>{rows}</table><script>const x=c.getContext('2d');for(let i=0;i<900;i++)x.fillRect(i,150+90*Math.sin(i/30),2,2)</script>")


def make_assets(home, env, binary):
    prs = json.loads((home / "seed.json").read_text())["prs"]
    for n in range(1, 7):
        for name in (f"shot-{2 * n - 2}.png", f"shot-{2 * n - 1}.png", *(("walk.mp4", "build.log", "report.html") if n == 1 else ())):
            subprocess.run([binary, "artifact", "add", f"{home}/kept/{name}", "--branch", prs[n - 1]["branch"], "--caption", f"The {name}"], cwd=home / "code/ledger", check=True, env=env, capture_output=True)


def make_world(binary, texts):
    WORLD.mkdir(parents=True, exist_ok=True)
    env = env_of(WORLD)
    with ThreadPoolExecutor(2) as pool:
        parts = [pool.submit(made, "code", lambda: make_code(WORLD, env, random.Random(7)))]
        if not texts:
            parts.append(pool.submit(made, "media", lambda: make_media(WORLD, env)))
        for part in parts:
            part.result()
    for repo in (WORLD / "code/ledger", WORLD / "origin.git"):
        made(f"packed-{repo.stem}", lambda: subprocess.run(["git", "-c", "pack.threads=4", "gc", "-q", "--prune=now"], cwd=repo, env=env, check=True))
    made("assets", lambda: (make_texts if texts else make_assets)(WORLD, env, binary))
    shutil.rmtree(env["XDG_RUNTIME_DIR"], ignore_errors=True)


def walk(rounds, idle):
    """The day, as steps of the bench inside the app (`app/bench.rs`)."""
    look = "files,scroll:16"
    steps = ["mark:just started", f"idle:{idle}", "mark:idle", "all", "scroll:16", "mark:list read"]
    for r in range(1, rounds + 1):
        steps += ["pr:0/2", look, "home", f"mark:{r} one page"]
        steps += [s for n in range(1, 21) for s in (f"pr:{n % 3}/{n}", look, "home")] + [f"mark:{r} 20 pages"]
        steps += [f"pr:0/{HUGE}", "files", "scroll:40", "idle:3", f"mark:{r} huge diff"]
        steps += ["browse", "peek:account_balance_1", f"mark:{r} big repository's files"]
        steps += ["home", *[f"{p},idle:0.4" for n in range(1, 7) for p in (f"pr:0/{n}", *(f"artifact:{a}" for a in range(5 if n == 1 else 2)))], f"mark:{r} artifacts"]
        steps += ["home", f"idle:{idle}", f"mark:{r} back at the list"]
    return ",".join(steps)


TEXTS = {"small logs": 7, "logs": 8, "tables": 9, "documents": 10}


def make_texts(home, env, binary):
    """Ten files of one kind on one change, each just under the 8 MB that are shown."""
    prs = json.loads((home / "seed.json").read_text())["prs"]
    line = {"small logs": lambda i, k: f"10:{i // 60 % 60:02}:{i % 60:02} [{word(i % 41)}] step {i} of {k}: {word(i % 37)} finished in {i % 977} ms\n",
            "tables": lambda i, k: f"{word(i % 41)},{i},{word(i % 37)},{i * 7 % 991},{k}\n", "documents": lambda i, k: f"- step {i} of {k}: **{word(i % 37)}** finished in {i % 977} ms\n"}
    line["logs"] = line["small logs"]
    for kind, n in TEXTS.items():
        for k in range(10):
            f = home / f"{kind.replace(' ', '-')}-{k}.{ {'tables': 'csv', 'documents': 'md'}.get(kind, 'log')}"
            text = "".join(line[kind](i, k) for i in range(100 if kind == "small logs" else 200000))[:(8 << 20) - 100]
            f.write_text(text[:text.rindex("\n") + 1])
            subprocess.run([binary, "artifact", "add", str(f), "--branch", prs[n - 1]["branch"], "--caption", f"{kind} {k}"], cwd=home / "code/ledger", check=True, env=env, capture_output=True)
            f.unlink()


def texts_walk():
    """Each page with nothing shown large, then two of its logs one after the other."""
    steps = ["idle:1", "mark:the list"]
    for kind, n in TEXTS.items():
        steps += [f"pr:0/{n}", "idle:1.5", f"mark:{kind}: page"]
        if kind == "logs":
            steps += ["artifact:0", "idle:1", "mark:logs: one open", "type:a", "mark:logs: closed", "artifact:1", "idle:1", "mark:logs: another open", "type:a"]
        steps += ["home", f"mark:{kind}: left"]
    return ",".join(steps)


def opened(trace):
    """Of each file shown large: when its first frame stood and when the last one did, in ms from the press."""
    of = {}
    for line in open(trace):
        f = json.loads(line)
        if "total_us" in f and f["phase"].startswith("artifact:"):
            of.setdefault(f["phase"], []).append((f["t"], round(f["total_us"] / 1000, 1)))
    for phase, frames in of.items():
        print(f"{phase}: frames at {[t - frames[0][0] for t, _ in frames]} ms, each {[ms for _, ms in frames]} ms")


def speed_walk():
    """What the person feels: a change opened, gone back to, stepped through as a stack, and read."""
    stack = [f"pr:0/{n}" for n in range(1, 5)]
    away = [f"pr:0/{n}" for n in range(5, 13)]
    steps = ["idle:1", *stack, *stack * 3, *away, *stack, "home"] + ["pr:0/2", "home"] * 5
    return ",".join([*steps, f"pr:0/{HUGE}", "files", "scroll:80", "home", f"pr:0/{HUGE}", "home", *["pr:0/1", *(f"artifact:{a}" for a in range(5)), "home"] * 3])


def speed(traces):
    """Each kind of step: from the press to the last frame, and what its frames cost."""
    seen, of = {}, {}
    for trace in traces:
        been = set()
        last = None
        for line in open(trace):
            f = json.loads(line)
            if "total_us" not in f or "child" in f or f.get("n") is None and "phase" not in f:
                continue
            phase = f.get("phase") or "start"
            if phase != last:
                kind = phase.split(":")[0]
                if kind in ("pr", "artifact"):
                    kind += " again" if phase in been else " first"
                been.add(phase)
                last = phase
                seen.setdefault(kind, []).append([])
                of[kind] = phase
            seen[kind][-1].append(f["total_us"] / 1000)
    print(f"{'step':18} {'times':>5} {'work ms':>8} {'worst frame':>12} {'median frame':>13}")
    for kind, all_ in seen.items():
        every = [ms for one in all_ for ms in one]
        print(f"{kind:18} {len(all_):5} {statistics.median(sum(o) for o in all_):8.1f} {statistics.median(max(o) for o in all_):12.1f} {statistics.median(every):13.2f}")


def memory(pid):
    """(private anonymous, textures, private dirty), in MB. The rollup is taken under one lock: a heap that moves is not counted twice."""
    try:
        roll = dict(re.findall(r"^(\w+): +(\d+) kB", Path(f"/proc/{pid}/smaps_rollup").read_text(), re.M))
    except OSError:
        return None
    return int(roll["Anonymous"]) / 1024, int(roll["Pss_Shmem"]) / 1024, int(roll["Private_Dirty"]) / 1024


def n_over(pid, most):
    try:
        said = re.search(r"RssAnon:\s+(\d+)", Path(f"/proc/{pid}/status").read_text())
    except OSError:
        return False
    return said is not None and int(said[1]) / 1024 > most


def children(pid):
    out = []
    for task in Path(f"/proc/{pid}/task").glob("*/children"):
        try:
            for c in task.read_text().split():
                out += [int(c), *children(int(c))]
        except OSError:
            pass
    return out


def home_of(name):
    """A copy of the world for one run at a time. Its 30,000 checked-out files stay from run to run, as no walk writes them;
    all the rest is taken anew: git's own folders, the config, the caches, the log."""
    home = OUT / f"home-{name}"
    home.mkdir(exist_ok=True)
    lock = open(OUT / f"home-{name}.lock", "w")
    fcntl.flock(lock, fcntl.LOCK_EX)
    cp = ["cp", "-a", "--reflink=auto"]
    if not (home / f"made-{VERSION}").exists():
        shutil.rmtree(home / "code", ignore_errors=True)
        subprocess.run([*cp, str(WORLD / "code"), str(home)], check=True)
        (home / f"made-{VERSION}").touch()
    for old in home.iterdir():
        if old.name != "code" and not old.name.startswith("made-"):
            shutil.rmtree(old) if old.is_dir() else old.unlink()
    for new in WORLD.iterdir():
        if new.name != "code":
            subprocess.run([*cp, str(new), str(home)], check=True)
    for repo in (WORLD / "code").iterdir():
        shutil.rmtree(home / "code" / repo.name / ".git", ignore_errors=True)
        subprocess.run([*cp, str(repo / ".git"), str(home / "code" / repo.name)], check=True)
    for f in [home / ".config/murdock/config.toml", *home.glob("code/*/.git/config"), *home.glob(".local/share/murdock/**/*.json"), *home.glob("code/*/.git/murdock/**/*.json*")]:
        if f.is_file():
            f.write_text(f.read_text().replace(str(WORLD), str(home)))
    return home, lock


def one_run(n, args):
    home, lock = home_of(n)
    env, rows, procs = env_of(home), [], []
    try:
        shell = f'. "{ROOT}/scripts/own-display.sh"; start_xvfb 1920x1200x24; echo "$DISPLAY $XVFB_PID"; wait "$XVFB_PID"'
        x = subprocess.Popen(["sh", "-c", shell], env=env, stdout=subprocess.PIPE, text=True, start_new_session=True)
        procs.append(x)
        display, xvfb = x.stdout.readline().split()
        env |= {"DISPLAY": display, "MURDOCK_BENCH": speed_walk() if args.speed else texts_walk() if args.texts else walk(args.rounds, args.idle), "MURDOCK_INSTANCE": "memory",
                "MURDOCK_FAKE_LATENCY": "20",
                "VK_DRIVER_FILES": str(max(Path("/usr/share/vulkan/icd.d").glob("lvp_icd*.json"), default="/nowhere")), "LP_NUM_THREADS": "2"} | dict(a.split("=", 1) for a in args.env)
        log = home / ".local/share/murdock/murdock-memory.log"
        if args.speed or args.texts:
            env["MURDOCK_FRAME_TRACE"] = str(home / "frames")
        app = subprocess.Popen([args.bin], env=env, cwd=home / "code/ledger", stdout=subprocess.DEVNULL, stderr=open(home / "stderr", "w"))
        procs.append(app)
        at, high, steps = 0, 0.0, {}
        while app.poll() is None:
            time.sleep(0.05)
            if n_over(app.pid, args.most / args.runs):
                rows.append({"stage": f"(ended: past {args.most // args.runs} MB)", "held": 0, "textures": 0, "dirty": 0, "peak": 0, "helpers": {}})
                app.kill()
                break
            if log.exists():
                with open(log, errors="replace") as f:
                    f.seek(at)
                    new = f.read()
                    at = f.tell()
                for s, ok, ms in re.findall(r"murdock::bench: step step=\"?(.+?)\"? ok=(\w+) ms=(\d+)", re.sub(r"\x1b\[[0-9;]*m", "", new)):
                    steps.setdefault(s.split(":")[0], []).append((ok == "true", int(ms)))
                for label in re.findall(r'step start step="?mark:([^"\n]+?)"?$|step="?mark:([^"\n]+?)"? step start', new, re.M):
                    label = (label[0] or label[1]).strip()
                    time.sleep(2.5)
                    got = memory(app.pid)
                    if not got:
                        break
                    peak = int(re.search(r"VmHWM:\s+(\d+)", Path(f"/proc/{app.pid}/status").read_text())[1]) / 1024
                    help_ = {}
                    for c in children(app.pid):
                        m = memory(c)
                        if m:
                            try:
                                name = Path(f"/proc/{c}/comm").read_text().strip()
                            except OSError:
                                continue
                            help_[name] = help_.get(name, 0) + m[0]
                    rows.append({"stage": label, "held": got[0], "textures": got[1], "dirty": got[2], "peak": peak, "helpers": help_})
                    try:
                        Path(f"/proc/{app.pid}/clear_refs").write_text("5")
                    except OSError:
                        pass
                    if args.snap:
                        os.kill(app.pid, signal.SIGUSR2)
        text = log.read_text(errors="replace")
        return {"rows": rows, "steps": steps, "exit": app.returncode, "warn": [l for l in text.splitlines() if "memory high" in l or "no step" in l or "panicked" in l][:5], "home": str(home)}
    finally:
        for p in procs:
            if p.poll() is None:
                os.killpg(p.pid, signal.SIGTERM) if p is not procs[-1] or len(procs) == 1 else p.terminate()
        shutil.rmtree(env["XDG_RUNTIME_DIR"], ignore_errors=True)
        lock.close()


def daemon(args):
    """The same day as the phone asks for it: the list, 20 changes with a few files each, a name in the big repository."""
    home, lock = home_of("daemon")
    env = env_of(home)
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    d = subprocess.Popen([args.bin, "serve", "--port", str(port)], env=env, cwd=home / "code/ledger", stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def ask(at, body=None, token=None, **query):
        url = f"http://127.0.0.1:{port}{at}?" + urllib.parse.urlencode(query)
        r = urllib.request.Request(url, data=body and json.dumps(body).encode(), headers={"Content-Type": "application/json"} | ({"Authorization": f"Bearer {token}"} if token else {}))
        return json.load(urllib.request.urlopen(r, timeout=60))

    def say(stage):
        time.sleep(2.5)
        m = memory(d.pid)
        peak = int(re.search(r"VmHWM:\s+(\d+)", Path(f"/proc/{d.pid}/status").read_text())[1]) / 1024
        print(f"{'daemon: ' + stage:32} {m[0]:8.0f} {'':7} {'':9} {peak:6.0f}")
    try:
        for _ in range(100):
            try:
                ask("/v1/machine")
                break
            except OSError:
                time.sleep(0.1)
        say("just started")
        said = subprocess.run([args.bin, "machines", "pair"], env=env, cwd=home, check=True, capture_output=True, text=True).stdout
        token = ask("/v1/pair", {"code": re.search(r"code \(.*?\): (\S+)", said)[1], "client": {"id": "walk", "name": "walk"}})["token"]
        ask("/v1/home", token=token)
        say("list")
        for n in range(1, 21):
            c = ask("/v1/change", token=token, repo="acme/ledger", pr=n)
            for f in c["files"][:4]:
                ask("/v1/file", token=token, repo="acme/ledger", pr=n, path=f["path"], rev=c["rev"])
        say("20 changes")
        ask("/v1/peek", token=token, repo="acme/ledger", pr=1, name="account_balance_1", **{"from": ""})
        say("a name looked up")
        time.sleep(args.idle)
        say(f"{args.idle} s idle")
    finally:
        d.terminate()
        d.wait()
        shutil.rmtree(env["XDG_RUNTIME_DIR"], ignore_errors=True)
        lock.close()


def main():
    global OUT, WORLD, FILES
    a = argparse.ArgumentParser()
    a.add_argument("--runs", type=int, default=1)
    a.add_argument("--rounds", type=int, default=1)
    a.add_argument("--idle", type=int, default=3)
    a.add_argument("--bin", default=str(ROOT / "target/release/murdock"))
    a.add_argument("--most", type=int, default=1500, help="MB the windows may hold together")
    a.add_argument("--json")
    a.add_argument("--snap", action="store_true", help="send SIGUSR2 at each stage, for a preloaded heap profiler")
    a.add_argument("--daemon", action="store_true", help="walk the daemon and not the window")
    a.add_argument("--speed", action="store_true", help="measure what the person feels and not the memory")
    a.add_argument("--texts", action="store_true", help="walk pages with ten long text files each")
    a.add_argument("--env", action="append", default=[], metavar="NAME=VALUE")
    args = a.parse_args()
    if args.texts:
        OUT = ROOT / "target" / "texts-walk"
        WORLD, FILES = OUT / "world", 900
    OUT.mkdir(parents=True, exist_ok=True)
    make_world(args.bin, args.texts)
    if args.daemon:
        return daemon(args)
    started = time.time()
    with ThreadPoolExecutor(args.runs) as pool:
        runs = list(pool.map(lambda n: one_run(n, args), range(args.runs)))
    if args.json:
        Path(args.json).write_text(json.dumps(runs))
    if args.speed:
        speed([Path(r["home"]) / "frames" for r in runs])
    if args.texts:
        opened(Path(runs[0]["home"]) / "frames")
    print(f"{args.runs} runs side by side, {time.time() - started:.0f} s, load {os.getloadavg()[0]:.0f}\n")
    print(f"{'stage':32} {'held MB':>8} {'spread':>7} {'textures':>9} {'peak':>6}  helpers")
    for i, row in enumerate(runs[0]["rows"]):
        same = [r["rows"][i] for r in runs if len(r["rows"]) > i]
        held = [r["held"] for r in same]
        mid = lambda k: statistics.median(r[k] for r in same)
        print(f"{row['stage']:32} {statistics.median(held):8.0f} {max(held) - min(held):7.0f} {mid('textures'):9.0f} {mid('peak'):6.0f}  " + ", ".join(f"{k} {v:.0f}" for k, v in sorted(row["helpers"].items())))
    for n, r in enumerate(runs):
        bad = {s: sum(not ok for ok, _ in all_) for s, all_ in r["steps"].items() if not all(ok for ok, _ in all_)}
        if r["exit"] or r["warn"] or bad:
            print(f"run {n}: exit {r['exit']}, failed steps {bad}", *r["warn"], sep="\n  ")


if __name__ == "__main__":
    main()
