#!/usr/bin/env python3
"""Score `murdock intel entrypoints` against hand-labelled front doors.

    evals/reach/run.py [--bin BIN] [--corpus DIR] [--only REPO] [--save-baseline] [--check]

Each `labels/<repo>-<commit>.toml` names a commit of a corpus repository (`corpus.toml`) and the
doors a reviewer should or should not be shown for it:

    [[door]]
    label = "GET /owners"
    path  = "src/main/java/.../OwnerController.java"
    real  = true                      # false: a door the walk should not list
    why   = "listOwners calls clinic.findOwners, which the change edits"

A door the build lists that no label covers is printed as needing a verdict: labels grow with
the walk. `--check` compares against `baseline.json` and fails when a real door is lost or a
wrong one appears; `--save-baseline` writes it.
"""
import argparse, json, os, subprocess, sys, tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))


def args():
    p = argparse.ArgumentParser()
    p.add_argument("--bin", default=os.path.join(ROOT, "target", "debug", "murdock"))
    p.add_argument("--corpus", default=os.environ.get("MURDOCK_REACH_CORPUS", os.path.expanduser("~/.cache/murdock-reach-eval/corpus")))
    p.add_argument("--only")
    p.add_argument("--save-baseline", action="store_true")
    p.add_argument("--check", action="store_true")
    return p.parse_args()


def corpus(dir_, only=None):
    """Each repository at its pinned revision, cloned into DIR on first use (only ONLY's with
    --only). The walk indexes the checkout, not the commit under test, so the checkout is part of
    the answer."""
    with open(os.path.join(HERE, "corpus.toml"), "rb") as f:
        repos = tomllib.load(f)["repo"]
    out = {}
    for r in repos:
        if only and r["name"] != only:
            continue
        path = os.path.join(dir_, r["name"])
        if not os.path.isdir(path):
            os.makedirs(dir_, exist_ok=True)
            subprocess.run(["git", "clone", "-q", r["url"], path], check=True)
        head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=path, capture_output=True, text=True).stdout.strip()
        if head != r["rev"]:
            subprocess.run(["git", "fetch", "-q", "origin", r["rev"]], cwd=path)
            subprocess.run(["git", "checkout", "-q", "--detach", r["rev"]], cwd=path, check=True)
        out[r["name"]] = path
    return out


def labels(only):
    out = []
    for name in sorted(os.listdir(os.path.join(HERE, "labels"))):
        if not name.endswith(".toml"):
            continue
        with open(os.path.join(HERE, "labels", name), "rb") as f:
            l = tomllib.load(f)
        if only and l["repo"] != only:
            continue
        out.append(l)
    return out


def walk(binary, repo, commit):
    p = subprocess.run([binary, "intel", "entrypoints", f"{commit}^..{commit}", "--json"],
                       cwd=repo, capture_output=True, text=True, timeout=1800)
    return {(d["path"], d["label"]) for d in json.loads(p.stdout)["doors"]}


def main():
    a = args()
    a.bin = os.path.abspath(a.bin)
    paths = corpus(a.corpus, a.only)
    found_all, tally, unlabelled = {}, {"real": 0, "real_found": 0, "listed": 0,
                                        "listed_real": 0, "wrong_listed": 0}, []
    for l in labels(a.only):
        doors = walk(a.bin, paths[l["repo"]], l["commit"])
        key = f'{l["repo"]}-{l["commit"][:8]}'
        found_all[key] = [f"{p}  {lab}" for p, lab in sorted(doors)]
        verdict = {(d["path"], d["label"]): d["real"] for d in l.get("door", [])}
        for k, real in verdict.items():
            if real:
                tally["real"] += 1
                if k in doors:
                    tally["real_found"] += 1
        for k in sorted(doors):
            if k not in verdict:
                unlabelled.append((key, k))
                continue
            tally["listed"] += 1
            tally["listed_real"] += verdict[k]
            tally["wrong_listed"] += not verdict[k]
        lost = [k[1] for k, real in verdict.items() if real and k not in doors]
        wrong = [k[1] for k, real in verdict.items() if not real and k in doors]
        print(f"{key:28} listed {len(doors):3}  real lost {len(lost):2}  wrong listed {len(wrong):2}"
              + (f"   lost: {', '.join(lost[:3])}" if lost else ""), flush=True)
    t = tally
    pct = lambda n, d: f"{100 * n / d:.0f}%" if d else "-"
    print(f"\nrecall      {t['real_found']}/{t['real']} real doors listed ({pct(t['real_found'], t['real'])})")
    print(f"precision   {t['listed_real']}/{t['listed']} labelled doors listed are real ({pct(t['listed_real'], t['listed'])})")
    if unlabelled:
        print(f"\n{len(unlabelled)} listed doors have no verdict yet:")
        for key, (p, lab) in unlabelled[:40]:
            print(f"  {key}  {lab}  ({p})")
    base = os.path.join(HERE, "baseline.json")
    if a.save_baseline:
        with open(base, "w") as f:
            json.dump({"tally": t, "found": found_all}, f, indent=1, sort_keys=True)
        print(f"\nbaseline written: {base}")
    if a.check:
        with open(base) as f:
            before = json.load(f)
        bad = []
        for l in labels(a.only):
            key = f'{l["repo"]}-{l["commit"][:8]}'
            then, now = before["found"].get(key, []), found_all.get(key, [])
            for d in l.get("door", []):
                k = f'{d["path"]}  {d["label"]}'
                if d["real"] and k in then and k not in now:
                    bad.append(f"{key}: lost real door {d['label']}")
                if not d["real"] and k not in then and k in now:
                    bad.append(f"{key}: wrong door {d['label']} listed again")
        print("\n" + ("\n".join(bad) if bad else "no real door lost, no wrong door back, against the baseline"))
        sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
