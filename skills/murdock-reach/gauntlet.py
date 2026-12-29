#!/usr/bin/env python3
"""The bookkeeping of a Reach gauntlet: which commits, what Reach said each round, what moved.

    gauntlet.py pick  [--n 40]                     commits worth walking, newest first
    gauntlet.py snap  RUN ROUND COMMIT…            Reach on each commit, kept under RUN/round-ROUND/
    gauntlet.py snap  RUN ROUND                    the same commits as round 0
    gauntlet.py diff  RUN A B                      doors each commit gained and lost from round A to B
    gauntlet.py brief RUN ROUND TARGET             the critic's brief for ROUND's output, filled in
    gauntlet.py apply RUN ROUND [--dry-run]        the critic's verdicts as `reach label` calls
    gauntlet.py relabel LABEL PATH NEW_LABEL NEW_PATH [--commit C]   a door renamed in the labels (a pack names it now)
    gauntlet.py score RUN ROUND                    recall and precision of ROUND's output against the labels now (score.txt)
    gauntlet.py table RUN                          doors, intended, seconds and scores per round

Run it inside the target checkout. RUN is a folder name under this clone's own
`.git/murdock/reach/gauntlet/` (or a path). `--bin` (or $MURDOCK_BIN) is the binary to run;
inside Murdock's own checkout that is `target/debug/murdock`, which reads the shipped packs live.
"""
import argparse, json, os, subprocess, sys, time

SKIP = (".md", ".lock", ".txt", ".svg", ".png", ".jpg", ".snap", ".yml", ".yaml")
SKIP_PARTS = ("/locales/", "/lang/", "/i18n/", "/translations/", "test", "spec", "fixtures",
              "package-lock.json", "pnpm-lock.yaml", "yarn.lock", "Cargo.lock")


def git(*a):
    return subprocess.run(["git", *a], capture_output=True, text=True, check=True).stdout


def own(*parts):
    """A path in this clone's own folder, which no commit has."""
    return os.path.join(git("rev-parse", "--path-format=absolute", "--git-common-dir").strip(), "murdock", *parts)


def run_dir(name):
    return name if os.sep in name else own("reach", "gauntlet", name)


def code_files(commit):
    files = git("diff", "--name-only", f"{commit}^", commit).split()
    return [f for f in files if not f.endswith(SKIP) and not any(p in f for p in SKIP_PARTS)]


def pick(a):
    for line in git("log", "--first-parent", "--format=%H %s", f"-{a.n}").splitlines():
        commit, subject = line.split(" ", 1)
        try:
            files = code_files(commit)
        except subprocess.CalledProcessError:
            print(f"{commit[:12]}  not readable here (a shallow or partial clone): stopping")
            break
        if files:
            print(f"{commit[:12]}  {len(files):3} code files  {subject[:90]}")


def snap(a):
    out = os.path.join(run_dir(a.run), f"round-{a.round}")
    commits = a.commits or open(os.path.join(run_dir(a.run), "round-0", "commits")).read().split()
    os.makedirs(out, exist_ok=True)
    with open(os.path.join(out, "commits"), "w") as f:
        f.write("\n".join(commits) + "\n")
    rows = []
    for c in commits:
        full = git("rev-parse", c).strip()
        short = full[:12]
        t = time.time()
        text = subprocess.run([a.bin, "intel", "entrypoints", f"{full}^..{full}"], capture_output=True, text=True)
        secs = time.time() - t
        js = subprocess.run([a.bin, "intel", "entrypoints", f"{full}^..{full}", "--json"], capture_output=True, text=True)
        label = subprocess.run([a.bin, "reach", "label", full], capture_output=True, text=True)
        for ext, p in (("txt", text), ("json", js), ("label", label)):
            with open(os.path.join(out, f"{short}.{ext}"), "w") as f:
                f.write(p.stdout + (p.stderr if p.returncode else ""))
        try:
            doors = json.loads(js.stdout).get("doors", [])
        except json.JSONDecodeError:
            doors = []
        keys = {(d["path"], d["label"]): d for d in doors}
        row = (short, len(keys), sum(d["intended"] for d in keys.values()), round(secs, 1))
        rows.append(row)
        print("{}  doors {:3}  intended {:3}  {:6.1f}s".format(*row), flush=True)
    with open(os.path.join(out, "summary.json"), "w") as f:
        json.dump(rows, f)


def doors_of(run, rnd, short):
    try:
        with open(os.path.join(run, f"round-{rnd}", f"{short}.json")) as f:
            return {(d["label"], d["path"]) for d in json.load(f).get("doors", [])}
    except (OSError, json.JSONDecodeError):
        return set()


def diff(a):
    run = run_dir(a.run)
    commits = open(os.path.join(run, f"round-{a.b}", "commits")).read().split()
    for c in commits:
        short = git("rev-parse", c).strip()[:12]
        before, after = doors_of(run, a.a, short), doors_of(run, a.b, short)
        if before == after:
            print(f"{short}  same {len(after)} doors")
            continue
        print(f"{short}  {len(before)} → {len(after)} doors")
        for label, path in sorted(after - before):
            print(f"    + {label}  ({path})")
        for label, path in sorted(before - after):
            print(f"    - {label}  ({path})")


def brief(a):
    """critic.md with its blanks filled, written next to the output it judges."""
    here = os.path.dirname(os.path.abspath(__file__))
    text = open(os.path.join(here, "critic.md")).read().split("\n---\n", 1)[1]
    out = os.path.join(run_dir(a.run), f"round-{a.round}")
    for k, v in {"TARGET": a.target, "CHECKOUT": git("rev-parse", "--show-toplevel").strip(),
                 "ROUND_DIR": out, "BIN": a.bin, "ROUND": str(a.round + 1)}.items():
        text = text.replace("{" + k + "}", v)
    path = os.path.join(out, "brief.md")
    with open(path, "w") as f:
        f.write(text.lstrip())
    print(path)


def verdicts(path):
    """The lines of every ```verdicts block in the critic's file."""
    inside, out = False, []
    for line in open(path):
        if line.strip().startswith("```"):
            inside = line.strip() == "```verdicts"
            continue
        if inside and line.strip():
            out.append(line.split())
    return out


def reason(words):
    """The reason as the one word the command takes, or none."""
    return [" ".join(words)] if words else []


def apply(a):
    """`real`, `wrong` and `missed` become labels. `unsure` and `contest` are printed: decide them
    by reading the code, then run the `reach label` line yourself."""
    folder = os.path.join(run_dir(a.run), f"round-{a.round}")
    path = os.path.join(folder, "critic.md")
    left = []
    numbered = {}
    for v in verdicts(path):
        if len(v) < 3:
            left.append(" ".join(v))
            continue
        commit, what, rest = v[0], v[1], v[2:]
        at = next((i for i, w in enumerate(rest) if i and os.path.isfile(w)), None)
        if what == "missed" and at:
            # A label has spaces (`listener add`): it runs up to the first word that is a file here.
            cmd = ["reach", "label", "missed", commit, "--", " ".join(rest[:at]), rest[at], *reason(rest[at + 1:])]
        elif what.isdigit() and rest[0] in ("real", "wrong"):
            # The critic numbered the round's doors; this binary may number them otherwise, or no
            # longer list one: each is found again by its label and path.
            if commit not in numbered:
                numbered[commit] = (round_doors(folder, commit), listing(a.bin, commit))
            theirs, ours = numbered[commit]
            door = theirs.get(int(what))
            n = ours.get(door) if door else None
            if n:
                cmd = ["reach", "label", "mark", commit, "--", str(n), rest[0], *reason(rest[1:])]
            elif door and rest[0] == "real":
                cmd = ["reach", "label", "missed", commit, "--", door[0], door[1], *reason(rest[1:])]
            else:
                why = "not in the round" if not door else "this binary no longer lists it"
                left.append(" ".join(v) + f"   ← {why}")
                continue
        else:
            left.append(" ".join(v))
            continue
        print("$", a.bin, *cmd[:7], "…")
        if not a.dry_run:
            p = subprocess.run([a.bin, *cmd], capture_output=True, text=True)
            if p.returncode:
                left.append(" ".join(v) + "   ← " + p.stderr.strip())
    if left:
        print("\nfor you to decide (read the code, then `reach label` it or leave it):")
        for l in left:
            print("   ", l)


def round_doors(folder, commit):
    """number → (label, path) of the round's doors of `commit`, as its `.label` file shows them."""
    name = next((f for f in os.listdir(folder) if f.endswith(".label") and commit.startswith(f[:-6])), None)
    if not name:
        return {}
    with open(os.path.join(folder, name)) as f:
        return dict(numbered_doors(f.read()))


def listing(bin_, commit):
    """How `bin_` numbers `commit`'s doors now: (label, path) → number."""
    return numbers(subprocess.run([bin_, "reach", "label", commit], capture_output=True, text=True).stdout)


def numbers(text):
    """(label, path) → number, the first where two doors have one label in a file."""
    found = {}
    for n, door in numbered_doors(text):
        found.setdefault(door, n)
    return found


def numbered_doors(text):
    """Each (number, (label, path)) of `reach label`'s listing."""
    import re
    for line in text.splitlines():
        m = re.match(r"\[(\d+)\]\s+\S+\s+\S+\s+(.*)  \((.*):\d+\)$", line)
        if m:
            yield int(m.group(1)), (m.group(2).strip(), m.group(3))


def label_folders():
    """The team's committed labels, then this clone's own, whose verdicts go over theirs."""
    top = git("rev-parse", "--show-toplevel").strip()
    return [os.path.join(top, ".murdock", "reach", "labels"), own("reach", "labels")]


def labels_of(name):
    """What the label files called `name` hold together: (label, path) → real or not. None where there is no file."""
    import tomllib
    paths = [path for folder in label_folders() if os.path.exists(path := os.path.join(folder, name))]
    verdict = {}
    for path in paths:
        with open(path, "rb") as f:
            verdict |= {(d["label"], d["path"]): d["real"] for d in tomllib.load(f).get("door", [])}
    return verdict if paths else None


def relabel(a):
    """A `missed` door a pack now finds under its own label, renamed in every commit's labels
    with `reach label rename C`."""
    names = {name for folder in label_folders() if os.path.isdir(folder) for name in os.listdir(folder)}
    for name in sorted(names):
        if a.commit and not name.startswith(git("rev-parse", a.commit).strip()[:12]):
            continue
        if (a.label, a.path) not in labels_of(name):
            continue
        p = subprocess.run([a.bin, "reach", "label", "rename", name.removesuffix(".toml"), "--", a.label, a.path,
                            a.new_label, a.new_path], capture_output=True, text=True)
        print(f"{name}: " + (p.stdout.strip() or p.stderr.strip()))


def score(a):
    """Recall and precision of a round's kept output against the labels as they are now, counted
    as `reach check` counts them. `reach check` walks the code as it is now, with today's packs:
    it cannot score a round that came before a fix. This reads the round's snapshot, so every
    round is scored against the same answer key."""
    rnd = os.path.join(run_dir(a.run), f"round-{a.round}")
    commits = open(os.path.join(rnd, "commits")).read().split()
    t = dict(real=0, real_listed=0, listed=0, listed_real=0, unlabelled=0)
    lines = []
    for c in commits:
        full = git("rev-parse", c).strip()
        verdict = labels_of(f"{full[:12]}.toml")
        if verdict is None:
            continue
        listed = doors_of(run_dir(a.run), a.round, full[:12])
        one = dict(real=sum(verdict.values()),
                   real_listed=sum(1 for k, v in verdict.items() if v and k in listed),
                   listed=sum(1 for k in listed if k in verdict),
                   listed_real=sum(1 for k in listed if verdict.get(k)),
                   unlabelled=sum(1 for k in listed if k not in verdict))
        for k in t:
            t[k] += one[k]
        lines.append(f"{full[:12]}  real listed {one['real_listed']}/{one['real']}  "
                     f"wrong listed {one['listed'] - one['listed_real']}  no verdict {one['unlabelled']}")
    pct = lambda n, d: f"{100 * n // d}%" if d else "-"
    lines.append(f"recall     {t['real_listed']}/{t['real']} real doors listed ({pct(t['real_listed'], t['real'])})")
    lines.append(f"precision  {t['listed_real']}/{t['listed']} labelled doors listed are real "
                 f"({pct(t['listed_real'], t['listed'])}); {t['unlabelled']} listed with no verdict")
    with open(os.path.join(rnd, "score.txt"), "w") as f:
        f.write("\n".join(lines) + "\n")
    print("\n".join(lines))


def table(a):
    run = run_dir(a.run)
    rounds = sorted(int(d.split("-")[1]) for d in os.listdir(run) if d.startswith("round-")
                    and os.path.exists(os.path.join(run, d, "summary.json")))
    for r in rounds:
        rows = json.load(open(os.path.join(run, f"round-{r}", "summary.json")))
        tot = [sum(x[i] for x in rows) for i in range(1, 4)]
        print(f"round {r}: {len(rows)} commits  doors {tot[0]}  intended {tot[1]}  {tot[2]:.0f}s")
        if os.path.exists(os.path.join(run, f"round-{r}", "score.txt")):
            for line in open(os.path.join(run, f"round-{r}", "score.txt")):
                if line.startswith(("recall", "precision")):
                    print("   ", line.rstrip())


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--bin", default=os.environ.get("MURDOCK_BIN", "murdock"))
    sub = p.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("pick"); s.add_argument("--n", type=int, default=40)
    s = sub.add_parser("snap"); s.add_argument("run"); s.add_argument("round", type=int); s.add_argument("commits", nargs="*")
    s = sub.add_parser("diff"); s.add_argument("run"); s.add_argument("a", type=int); s.add_argument("b", type=int)
    s = sub.add_parser("brief"); s.add_argument("run"); s.add_argument("round", type=int); s.add_argument("target")
    s = sub.add_parser("apply"); s.add_argument("run"); s.add_argument("round", type=int); s.add_argument("--dry-run", action="store_true")
    s = sub.add_parser("relabel")
    for k in ("label", "path", "new_label", "new_path"):
        s.add_argument(k)
    s.add_argument("--commit", help="only this commit's labels")
    s = sub.add_parser("score"); s.add_argument("run"); s.add_argument("round", type=int)
    s = sub.add_parser("table"); s.add_argument("run")
    a = p.parse_args()
    if os.sep in a.bin:
        a.bin = os.path.abspath(a.bin)
    return {"pick": pick, "snap": snap, "diff": diff, "brief": brief, "apply": apply, "relabel": relabel, "score": score, "table": table}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
