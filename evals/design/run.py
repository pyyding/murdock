#!/usr/bin/env python3
"""The design eval: pictures of the lab's scenes, a lint over them and over the source, a pack
for a panel of reviewers, and one score a hill climb can keep or reject a change by.

    evals/design/run.py capture OUT [--scene ID…] [--size mbp14|d27…] [--theme ID…]
    evals/design/run.py lint    OUT              # source lint + pixel lint → OUT/lint.json
    evals/design/run.py pack    OUT              # contact sheets + brief → OUT/pack/
    evals/design/run.py score   OUT [BASE]       # lint + OUT/reviews/*.md → OUT/score.json, summary.md;
                                                 # scenes with BASE's pixels keep BASE's verdicts
    evals/design/run.py pair    BASE NEW         # A/B pack of the scenes NEW changed → NEW/pair/
    evals/design/run.py compare BASE NEW [--neutral-ok]   # keep or reject NEW against BASE
    evals/design/run.py diff    BASE NEW         # which pictures changed; exit 1 if any
    evals/design/run.py all     OUT              # capture, lint, pack

See README.md for the loop around it. Needs Python 3.11+, Pillow and NumPy; capture needs what
`scripts/headless.sh` needs (Xvfb, xdotool, ffmpeg, lavapipe).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import signal
import statistics
import subprocess
import sys
import time
import tomllib
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
CASES = tomllib.loads((HERE / "cases.toml").read_text())
SIZES: dict[str, str] = {k: v for k, v in CASES["sizes"].items() if isinstance(v, str)}
THEMES: list[str] = CASES["sizes"]["themes"]
SCENES: list[dict] = CASES["scene"]
MISSING: list[dict] = CASES.get("missing", [])
CHECKLIST = tomllib.loads((HERE / "checklist.toml").read_text())["check"]

WEIGHTS = {"lint": 0.45, "panel": 0.45, "coverage": 0.10}
ANIMATIONS_HELD_AT = "0.7"


def sh(*args: str, env: dict | None = None, check: bool = True) -> str:
    out = subprocess.run(args, cwd=REPO, env={**os.environ, **(env or {})}, capture_output=True, text=True)
    if check and out.returncode != 0:
        sys.exit(f"{' '.join(args)} failed:\n{out.stdout}{out.stderr}")
    return out.stdout


def tall_sizes_are_for_app_scenes_only(scene: dict, size: str) -> bool:
    return not size.endswith("-tall") or "app" in scene


def shots(scenes, sizes, themes):
    for scene in scenes:
        for size in sizes:
            if not tall_sizes_are_for_app_scenes_only(scene, size):
                continue
            for theme in themes:
                yield scene, size, theme, f"{scene['id']}--{size}--{theme}.png"


def stand_in_fonts() -> Path:
    """gpui looks a family up by name, so an alias is not enough."""
    folder = REPO / "target" / "design" / "fonts"
    for style in ["Regular", "Bold"]:
        dest = folder / f"Menlo-{style}.ttf"
        src = Path(f"/usr/share/fonts/noto/NotoSansMono-{style}.ttf")
        if dest.exists() or not src.exists():
            continue
        from fontTools.ttLib import TTFont

        f = TTFont(src)
        for rec in f["name"].names:
            if rec.nameID in (1, 16):
                rec.string = "Menlo"
            elif rec.nameID == 4:
                rec.string = f"Menlo {style}"
            elif rec.nameID == 6:
                rec.string = f"Menlo-{style}"
        folder.mkdir(parents=True, exist_ok=True)
        f.save(dest)
    conf = folder / "fonts.conf"
    conf.write_text((HERE / "fonts.conf").read_text().replace("<!--DIR-->", f"<dir>{folder}</dir>"))
    return conf


def park_the_pointer_where_nothing_hovers(env: dict):
    sh("scripts/headless.sh", "x", "mousemove", "0", "0", env=env, check=False)


def capture(out: Path, scene_ids, size_ids, theme_ids):
    scenes = [s for s in SCENES if not scene_ids or s["id"] in scene_ids or any(s["id"].startswith(p.rstrip("*")) for p in scene_ids if p.endswith("*"))]
    sizes = size_ids or list(SIZES)
    themes = theme_ids or THEMES
    (out / "shots").mkdir(parents=True, exist_ok=True)
    sh("cargo", "build", "-q", "-p", "murdock")
    fonts = stand_in_fonts()
    made = []
    sandbox = pristine = None
    if any("app" in s for s in scenes):
        pristine = REPO / "target" / "design" / "sandbox-pristine"
        sandbox = REPO / "target" / "design" / "sandbox"
        sh("evals/design/sandbox.sh", str(pristine), env={"MURDOCK_BIN": str(REPO / "target" / "debug" / "murdock")})
    for scene, size, theme, name in shots(scenes, sizes, themes):
        env = {
            "MURDOCK_THEME": theme,
            "MURDOCK_HEADLESS_SIZE": SIZES[size],
            "MURDOCK_HEADLESS_SCALE": "1",
            "FONTCONFIG_FILE": str(fonts),
            "MURDOCK_LAB_BARE": "1",
            "MURDOCK_CLOCK": ANIMATIONS_HELD_AT,
            "MURDOCK_NOW": "2026-11-18T20:00:00Z",
        }
        env.update(scene.get("env", {}))
        if "app" in scene:
            subprocess.run(["rm", "-rf", str(sandbox)], check=True)
            subprocess.run(["cp", "-a", str(pristine), str(sandbox)], check=True)
            cfg = sandbox / ".config" / "murdock" / "config.toml"
            cfg.write_text(cfg.read_text().replace(str(pristine), str(sandbox)))
            home = str(Path.home())
            env.update(
                {
                    "HOME": str(sandbox),
                    "XDG_DATA_HOME": str(sandbox / ".local/share"),
                    "XDG_CONFIG_HOME": str(sandbox / ".config"),
                    "XDG_CACHE_HOME": str(sandbox / ".cache"),
                    "CARGO_HOME": os.environ.get("CARGO_HOME", f"{home}/.cargo"),
                    "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", f"{home}/.rustup"),
                    "MURDOCK_FORGE": "fake",
                    "MURDOCK_FAKE_SEED": "showcase",
                }
            )
            for step in scene.get("app", []):
                if step.startswith("checkout "):
                    subprocess.run(["git", "-C", str(sandbox / "code" / "billing-api"), "checkout", "-q", step.split()[1]], check=True)
            sh("scripts/headless.sh", "up", env=env)
        else:
            env["MURDOCK_LAB"] = scene["lab"]
            sh("scripts/headless.sh", "up", "lab", env=env)
        try:
            time.sleep(1.5 if "app" not in scene else 4)
            for step in scene.get("app", []):
                verb, _, arg = step.partition(" ")
                arg = arg.replace("{repo}", str(sandbox / "code" / "billing-api"))
                if verb == "open":
                    sh("scripts/headless.sh", "open", arg, env=env, check=False)
                elif verb == "key":
                    sh("scripts/headless.sh", "x", "key", *arg.split(), env=env, check=False)
                elif verb == "wait":
                    time.sleep(float(arg))
            park_the_pointer_where_nothing_hovers(env)
            time.sleep(0.4)
            sh("scripts/headless.sh", "shot", str(out / "shots" / name), env=env)
        finally:
            sh("scripts/headless.sh", "down", env=env, check=False)
        made.append(name)
        print(out / "shots" / name)
    commit = sh("git", "rev-parse", "--short", "HEAD").strip()
    dirty = bool(sh("git", "status", "--porcelain").strip())
    (out / "run.json").write_text(
        json.dumps({"commit": commit, "dirty": dirty, "shots": made, "at": time.strftime("%FT%T")}, indent=2)
    )


SRC = REPO / "crates" / "desktop" / "src"
SPACING_OK = set(range(0, 9)) | set(range(12, 400, 4))
SPACING_RE = re.compile(r"\.(?:p|px|py|pt|pb|pl|pr|m|mx|my|mt|mb|ml|mr|gap|gap_x|gap_y)\(px\(([0-9.]+)\)\)")
SIZE_LITERAL_RE = re.compile(r"text_size\(px\(([0-9.]+)\)\)")
SIZE_TW_RE = re.compile(r"\.text_(xs|sm|base|lg|xl|2xl|3xl)\(\)")
WEIGHT_RE = re.compile(r"FontWeight::([A-Z_]+)")
WEIGHTS_OK = {"NORMAL", "MEDIUM", "SEMIBOLD"}


def source_lint() -> dict:
    found: list[dict] = []
    for path in sorted(SRC.rglob("*.rs")):
        rel = str(path.relative_to(REPO))
        if "/lab/" in rel:
            continue
        lines = path.read_text().splitlines()
        for n, line in enumerate(lines, 1):
            if line.lstrip().startswith("//"):
                continue
            if any(m in "\n".join(lines[max(0, n - 3) : n]) for m in ("// glyph:", "// grid:")):
                continue
            for m in SIZE_LITERAL_RE.finditer(line):
                found.append({"rule": "type-scale", "at": f"{rel}:{n}", "what": f"text size {m[1]} px is not a FONT_* constant"})
            for m in SIZE_TW_RE.finditer(line):
                found.append({"rule": "type-scale", "at": f"{rel}:{n}", "what": f"text_{m[1]}() is Tailwind's scale, not the app's"})
            for m in WEIGHT_RE.finditer(line):
                if m[1] not in WEIGHTS_OK:
                    found.append({"rule": "type-weight", "at": f"{rel}:{n}", "what": f"FontWeight::{m[1]}"})
            for m in SPACING_RE.finditer(line):
                v = float(m[1])
                if v != int(v) or int(v) not in SPACING_OK:
                    found.append({"rule": "spacing-grid", "at": f"{rel}:{n}", "what": f"{m[0].split('(')[0]} {m[1]} px is off the 4 px grid"})
    return {"findings": found, "by_rule": count_by(found, "rule")}


THEME_RS = SRC / "theme.rs"
THEME_FILES = SRC.parent / "themes"
TEXT_MIN = {"text": 4.5, "text_muted": 4.5, "text_accent": 4.5, "text_placeholder": 3.0}
SURFACES = ["background", "surface", "editor", "elevated"]
OWN_THEMES = {"paper"}


def luminance(hex_: int) -> float:
    def ch(v):
        v /= 255
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4

    r, g, b = (hex_ >> 16) & 255, (hex_ >> 8) & 255, hex_ & 255
    return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)


def contrast(a: int, b: int) -> float:
    la, lb = sorted((luminance(a), luminance(b)), reverse=True)
    return (la + 0.05) / (lb + 0.05)


def palettes() -> dict[str, dict[str, int]]:
    out: dict[str, dict[str, int]] = {}
    for path in sorted(THEME_FILES.glob("*.json")):
        file = json.loads(path.read_text())
        roles = {**file["colors"], "editor": file["canvas"], "accent": file["accent"]}
        out[path.stem] = {role: int(hex_[1:], 16) for role, hex_ in roles.items() if len(hex_) == 7}
    return out


def colour_lint() -> dict:
    found: list[dict] = []
    for name, roles in palettes().items():
        if name not in OWN_THEMES:
            continue
        for role, need in TEXT_MIN.items():
            for surface in SURFACES:
                if role in roles and surface in roles:
                    ratio = contrast(roles[role], roles[surface])
                    if ratio < need:
                        found.append({"rule": "contrast", "at": f"themes/{name}.json", "what": f"{role} on {surface} is {ratio:.2f}:1, under {need}:1"})
        if "text_on_accent" in roles and "accent" in roles and contrast(roles["text_on_accent"], roles["accent"]) < 4.5:
            found.append({"rule": "contrast", "at": f"themes/{name}.json", "what": f"text_on_accent on accent is {contrast(roles['text_on_accent'], roles['accent']):.2f}:1, under 4.5:1"})
    for path in sorted(SRC.rglob("*.rs")):
        rel = str(path.relative_to(REPO))
        if "/lab/" in rel or path == THEME_RS or "/theme/" in rel:
            continue
        lines = path.read_text().splitlines()
        for n, line in enumerate(lines, 1):
            if line.lstrip().startswith("//") or any(m in "\n".join(lines[max(0, n - 3) : n]) for m in ("// glyph:", "// tone:")):
                continue
            for m in re.finditer(r"\.text_color\(([^;]*?)\)(?=\s*(?:\.|$|\)))", line):
                arg = m[1]
                if "hsla(" in arg or "rgb(" in arg or "white()" in arg or "black()" in arg:
                    found.append({"rule": "text-colour", "at": f"{rel}:{n}", "what": f"text in a colour of its own: {arg.strip()[:60]}"})
                elif re.search(r"t\.text\w*\.opacity\(", arg):
                    found.append({"rule": "text-colour", "at": f"{rel}:{n}", "what": f"a text role faded by hand: {arg.strip()[:60]}"})
    return {"findings": found, "by_rule": count_by(found, "rule")}


def count_by(items, key):
    out: dict[str, int] = {}
    for i in items:
        out[i[key]] = out.get(i[key], 0) + 1
    return out


def edges(img: np.ndarray) -> list[tuple[int, int, int]]:
    diff = np.abs(np.diff(img.astype(np.int16), axis=1)).max(axis=2) > 18
    found = []
    for x in np.flatnonzero(diff.any(axis=0)):
        padded = np.concatenate([[0], diff[:, x].astype(np.int8), [0]])
        starts = np.flatnonzero(np.diff(padded) == 1)
        ends = np.flatnonzero(np.diff(padded) == -1)
        for s0, e0 in zip(starts, ends):
            if e0 - s0 >= 24:
                found.append((int(x) + 1, int(s0), int(e0)))
    return found


def features(segs: list[tuple[int, int, int]]) -> list[tuple[int, int, int]]:
    segs = sorted(segs)
    parent = list(range(len(segs)))

    def root(i):
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    for i, (x, s0, e0) in enumerate(segs):
        for j in range(i + 1, len(segs)):
            y, s1, e1 = segs[j]
            if y - x > 1:
                break
            if y != x and min(e0, e1) - max(s0, s1) > 0:
                parent[root(j)] = root(i)
    groups: dict[int, list[tuple[int, int, int]]] = {}
    for i, sgt in enumerate(segs):
        groups.setdefault(root(i), []).append(sgt)
    out = []
    for g in groups.values():
        if len({x for x, _, _ in g}) >= 3:
            continue
        x, _, _ = max(g, key=lambda t: t[2] - t[1])
        out.append((x, min(t[1] for t in g), max(t[2] for t in g)))
    return out


def near_misses(segs: list[tuple[int, int, int]]) -> list[list[int]]:
    out = []
    by_x = sorted(features(segs))
    for i, (x, s0, e0) in enumerate(by_x):
        for (y, s1, e1) in by_x[i + 1 :]:
            if y - x > 3:
                break
            if y == x:
                continue
            gap = max(s0, s1) - min(e0, e1)
            if 0 <= gap <= 32:
                out.append([x, y, min(s0, s1)])
    return out


def pixel_lint(out: Path) -> dict:
    per_shot = {}
    for png in sorted((out / "shots").glob("*.png")):
        img = np.asarray(Image.open(png).convert("RGB"))
        per_shot[png.name] = {"near_miss_x": near_misses(edges(img))}
    return per_shot


def lint(out: Path, force: bool = False):
    if (out / "lint.json").exists() and not force:
        print(f"lint {json.loads((out / 'lint.json').read_text())['score']:.1f} (taken with the pictures)")
        return
    src = source_lint()
    col = colour_lint()
    src["findings"] += col["findings"]
    src["by_rule"].update(col["by_rule"])
    px = pixel_lint(out)
    misses = sum(len(s["near_miss_x"]) for s in px.values())
    def part(n, half):
        return 100 * half / (half + n)
    parts = {
        "type-scale": part(src["by_rule"].get("type-scale", 0), 4),
        "type-weight": part(src["by_rule"].get("type-weight", 0), 2),
        "spacing-grid": part(src["by_rule"].get("spacing-grid", 0), 60),
        "contrast": part(src["by_rule"].get("contrast", 0), 4),
        "text-colour": part(src["by_rule"].get("text-colour", 0), 6),
        "alignment": part(misses / max(1, len(px)), 2),
    }
    score = statistics.fmean(parts.values())
    report = {"score": round(score, 2), "parts": {k: round(v, 2) for k, v in parts.items()}, "source": src, "pixels": px}
    (out / "lint.json").write_text(json.dumps(report, indent=2))
    print(f"lint {score:.1f}  " + "  ".join(f"{k} {v:.0f}" for k, v in parts.items()))
    print(f"  source: {src['by_rule']}  near-miss edges per shot: {misses / max(1, len(px)):.1f}")


def font(size: int):
    for f in ["/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/dejavu/DejaVuSans.ttf"]:
        if Path(f).exists():
            return ImageFont.truetype(f, size)
    return ImageFont.load_default()


def changed_box(a: Path, b: Path, pad: int = 6) -> tuple[int, int, int, int] | None:
    x = np.asarray(Image.open(a).convert("RGB")).astype(np.int16)
    y = np.asarray(Image.open(b).convert("RGB")).astype(np.int16)
    h, w = max(x.shape[0], y.shape[0]), max(x.shape[1], y.shape[1])
    ch, cw = min(x.shape[0], y.shape[0]), min(x.shape[1], y.shape[1])
    differ = np.ones((h, w), bool)
    differ[:ch, :cw] = np.abs(x[:ch, :cw] - y[:ch, :cw]).max(axis=2) > 8
    ys, xs = np.nonzero(differ)
    if not len(xs):
        return None
    return (max(0, xs.min() - pad), max(0, ys.min() - pad), min(w - 1, xs.max() + pad), min(h - 1, ys.max() + pad))


def sheet(tiles: list[tuple[Path, str]], dest: Path, width: int = 2400, mark=None):
    ims = [Image.open(p).convert("RGB") for p, _ in tiles]
    gap, label = 24, 40
    budget = width - gap * (len(ims) + 1)
    h = int(min(1400, budget / sum(i.width / i.height for i in ims)))
    ws = [round(i.width / i.height * h) for i in ims]
    out = Image.new("RGB", (sum(ws) + gap * (len(ims) + 1), h + label + gap * 2), "#1c1c1e")
    d = ImageDraw.Draw(out)
    x = gap
    for im, w, (_, text) in zip(ims, ws, tiles):
        d.text((x, gap), text, fill="#d4d4d4", font=font(22))
        out.paste(im.resize((w, h), Image.LANCZOS), (x, gap + label))
        if mark:
            k = h / im.height
            x0, y0, x1, y1 = (round(min(v, lim) * k) for v, lim in zip(mark, (im.width - 1, im.height - 1) * 2))
            d.rectangle((x + x0, gap + label + y0, x + x1, gap + label + y1), outline="#ff3b6b", width=3)
        x += w + gap
    dest.parent.mkdir(parents=True, exist_ok=True)
    out.save(dest)


def scene_shots(out: Path, sid: str):
    return sorted((out / "shots").glob(f"{sid}--*.png"))


GROUPS = {
    "lab": lambda s: "app" not in s,
    "pages": lambda s: "app" in s and not s["id"].startswith("app-settings"),
    "settings": lambda s: s["id"].startswith("app-settings"),
}


def pack(out: Path):
    for name, member in GROUPS.items():
        scenes = [s for s in SCENES if member(s) and scene_shots(out, s["id"])]
        if scenes:
            pack_group(out, out / "pack" / name, scenes)


def pack_group(out: Path, p: Path, scenes: list[dict]):
    import shutil

    shutil.rmtree(p, ignore_errors=True)
    p.mkdir(parents=True)
    listed = []
    for s in scenes:
        for size in SIZES:
            light = out / "shots" / f"{s['id']}--{size}--{THEMES[0]}.png"
            dark = out / "shots" / f"{s['id']}--{size}--{THEMES[1]}.png"
            if light.exists():
                (p / "full").mkdir(exist_ok=True)
                dest = p / "full" / light.name
                dest.write_bytes(light.read_bytes())
                listed.append(f"- `full/{light.name}`: {s['id']} at {size} ({SIZES[size]}), light")
            if light.exists() and dark.exists():
                sheet([(light, f"{size} · light"), (dark, f"{size} · dark")], p / "themes" / f"{s['id']}--{size}.png")
                listed.append(f"- `themes/{s['id']}--{size}.png`: {s['id']} at {size}, light beside dark")
    scene_list = "\n".join(f"- `{s['id']}`: {s['source']}" for s in scenes)
    checks = "\n".join(f"- `{c['id']}`: {c['ask']}" for c in CHECKLIST)
    example = {
        "checks": {s["id"]: {c["id"]: True for c in CHECKLIST[:2]} for s in scenes[:1]},
        "fixes": ["scene, size, theme: what is wrong (with px where you can measure) → the change you would make"],
    }
    brief = (HERE / "brief.md").read_text()
    brief = brief.replace("{{SCENES}}", scene_list).replace("{{FILES}}", "\n".join(listed))
    brief = brief.replace("{{CHECKS}}", checks).replace("{{DESIGN}}", design_excerpt())
    brief = brief.replace("{{JSON}}", json.dumps(example, indent=2))
    (p / "brief.md").write_text(brief)
    print(p / "brief.md")


def design_excerpt() -> str:
    text = (REPO / "docs" / "design.md").read_text()
    m = re.search(r"^Sizes: .*?(?=\n\n)", text, re.S | re.M)
    return m[0] if m else ""


def parse_review(text: str) -> dict:
    blocks = re.findall(r"```json\s*\n(.*?)```", text, re.S)
    if not blocks:
        raise ValueError("no ```json block")
    return json.loads(blocks[-1])


def score(out: Path, base: Path | None = None):
    lint_report = json.loads((out / "lint.json").read_text())
    reviews = {}
    for f in sorted((out / "reviews").glob("*.md")):
        try:
            reviews[f.stem] = parse_review(f.read_text())
        except Exception as e:
            print(f"{f.name}: {e}", file=sys.stderr)
    holdout = {s["id"] for s in SCENES if s.get("holdout")}
    votes: dict[tuple[str, str], list[bool]] = {}
    for r in reviews.values():
        for sid, checks in r.get("checks", {}).items():
            for cid, ok in checks.items():
                if isinstance(ok, bool):
                    votes.setdefault((sid, cid), []).append(ok)
    passed = {k: sum(v) * 2 > len(v) for k, v in votes.items()}
    if base and (base / "score.json").exists():
        prior = json.loads((base / "score.json").read_text()).get("verdicts", {})
        for s in SCENES:
            if scene_hash(base, s["id"]) == scene_hash(out, s["id"]):
                for c in CHECKLIST:
                    if f"{s['id']}:{c['id']}" in prior:
                        passed[(s["id"], c["id"])] = prior[f"{s['id']}:{c['id']}"]
    def share(keys):
        keys = list(keys)
        return 100 * sum(passed[k] for k in keys) / len(keys) if keys else float("nan")
    panel = share(passed)
    seen = len([s for s in SCENES if scene_shots(out, s["id"])])
    coverage = 100 * seen / (len(SCENES) + len(MISSING))
    parts = {"lint": lint_report["score"], "panel": panel, "coverage": coverage}
    total = sum(WEIGHTS[k] * (v if v == v else 0) for k, v in parts.items())
    result = {
        "total": round(total, 2),
        "parts": {k: round(v, 2) for k, v in parts.items()},
        "lint_parts": lint_report["parts"],
        "panel_visible": round(share(k for k in passed if k[0] not in holdout), 2),
        "panel_holdout": round(share(k for k in passed if k[0] in holdout), 2),
        "failing": sorted(f"{s}:{c}" for (s, c), ok in passed.items() if not ok),
        "reviewers": sorted(reviews),
        "verdicts": {f"{s}:{c}": ok for (s, c), ok in sorted(passed.items())},
    }
    (out / "score.json").write_text(json.dumps(result, indent=2))
    lines = [f"# Design score {result['total']}", "", "| part | score |", "|---|---|"]
    lines += [f"| {k} | {v:.1f} |" for k, v in parts.items()]
    lines += [f"| lint · {k} | {v:.1f} |" for k, v in lint_report["parts"].items()]
    lines += [f"| panel · visible | {result['panel_visible']} |", f"| panel · held out | {result['panel_holdout']} |"]
    lines += ["", "## Failing checks (majority)", ""] + [f"- {f}" for f in result["failing"]]
    lines += ["", "## Top fixes", ""]
    for name, r in reviews.items():
        lines += [f"### {name}", ""] + [f"{i}. {fx}" for i, fx in enumerate(r.get("fixes", []), 1)] + [""]
    (out / "summary.md").write_text("\n".join(lines))
    print(out / "summary.md")
    print(json.dumps(result["parts"]), "total", result["total"])


def scene_hash(out: Path, sid: str) -> str:
    import hashlib

    h = hashlib.sha256()
    for f in scene_shots(out, sid):
        h.update(f.name.encode())
        h.update(f.read_bytes())
    return h.hexdigest()


def changed_scenes(base: Path, new: Path) -> list[str]:
    return [s["id"] for s in SCENES if scene_shots(new, s["id"]) and scene_hash(base, s["id"]) != scene_hash(new, s["id"])]


def pair(base: Path, new: Path):
    import random

    p = new / "pair"
    import shutil

    shutil.rmtree(p, ignore_errors=True)
    p.mkdir(parents=True)
    rng = random.Random(scene_hash(new, "") + str(new))
    order: dict[str, str] = {}
    changed = changed_scenes(base, new)
    side = "A" if rng.random() < 0.5 else "B"
    for sid in changed:
        order[sid] = side
    (new / "pair-order.json").write_text(json.dumps({"base": str(base), "new_is": order}, indent=2))
    checks = "\n".join(f"- `{c['id']}`: {c['ask']}" for c in CHECKLIST)
    for group, member in GROUPS.items():
        ids = [s["id"] for s in SCENES if s["id"] in changed and member(s)]
        listed = []
        q = p / group
        for sid in ids:
            new_is_a = order[sid] == "A"
            for size in SIZES:
                for theme in THEMES:
                    name = f"{sid}--{size}--{theme}.png"
                    a, b = (new, base) if new_is_a else (base, new)
                    if not ((a / "shots" / name).exists() and (b / "shots" / name).exists()):
                        continue
                    box = changed_box(a / "shots" / name, b / "shots" / name)
                    if box is None:
                        continue
                    sheet(
                        [(a / "shots" / name, f"A · {size} · {theme}"), (b / "shots" / name, f"B · {size} · {theme}")],
                        q / name,
                        mark=box,
                    )
                    listed.append(f"- `{name}`: {sid} at {size}, {theme}, A left and B right")
        if not listed:
            continue
        example = {"verdicts": {sid: {c["id"]: "same" for c in CHECKLIST[:2]} | {"overall": "A"} for sid in ids[:1]}}
        brief = (HERE / "pair.md").read_text()
        brief = brief.replace("{{SCENES}}", "\n".join(f"- `{s['id']}`: {s['source']}" for s in SCENES if s["id"] in ids))
        brief = brief.replace("{{FILES}}", "\n".join(listed)).replace("{{CHECKS}}", checks)
        brief = brief.replace("{{DESIGN}}", design_excerpt()).replace("{{JSON}}", json.dumps(example, indent=2))
        (q / "brief.md").write_text(brief)
        print(f"{group}: {len(listed)} pictures → {q / 'brief.md'}")
    print(f"changed: {', '.join(changed) or 'nothing'}")


def compare(base: Path, new: Path, neutral_ok: bool = False):
    lb = json.loads((base / "lint.json").read_text())["score"]
    ln = json.loads((new / "lint.json").read_text())["score"]
    order = json.loads((new / "pair-order.json").read_text())["new_is"]
    votes: dict[tuple[str, str], list[int]] = {}
    for f in sorted((new / "pair-reviews").glob("*.md")):
        try:
            r = parse_review(f.read_text())
        except Exception as e:
            print(f"{f.name}: {e}", file=sys.stderr)
            continue
        for sid, checks in r.get("verdicts", {}).items():
            if sid not in order:
                continue
            for cid, v in checks.items():
                votes.setdefault((sid, cid), []).append(0 if v == "same" else (1 if v == order[sid] else -1))
    majority = {k: (1 if sum(x > 0 for x in v) * 2 > len(v) else -1 if sum(x < 0 for x in v) * 2 > len(v) else 0) for k, v in votes.items()}
    better = sorted(f"{s}:{c}" for (s, c), m in majority.items() if m > 0 and c != "overall")
    worse = sorted(f"{s}:{c}" for (s, c), m in majority.items() if m < 0 and c != "overall")
    lost = sorted(s for (s, c), m in majority.items() if c == "overall" and m < 0)
    won = sorted(s for (s, c), m in majority.items() if c == "overall" and m > 0)
    keep = ln >= lb - 0.01 and not lost and bool(won) and len(better) > len(worse)
    tie = neutral_ok and ln >= lb - 0.01 and not lost and not worse
    keep = keep or tie
    verdict = {"keep": keep, "tie": tie and not won, "lint": [lb, ln], "won": won, "lost": lost, "better": better, "worse": worse}
    print(json.dumps(verdict, indent=2))
    log = REPO / "target" / "design-climb.jsonl"
    log.parent.mkdir(exist_ok=True)
    with log.open("a") as fh:
        fh.write(json.dumps({**verdict, "base": str(base), "new": str(new), "at": time.strftime("%FT%T")}) + "\n")
    sys.exit(0 if keep else 1)


def diff(base: Path, new: Path):
    import shutil

    d = new / "diff"
    shutil.rmtree(d, ignore_errors=True)
    changed = []
    for f in sorted((new / "shots").glob("*.png")):
        b = base / "shots" / f.name
        if not b.exists():
            changed.append(f"{f.name} (new)")
            continue
        box = changed_box(b, f)
        if box is not None:
            sheet([(b, "before"), (f, "after")], d / f.name, mark=box)
            changed.append(f.name)
    pictured = {f.name.split("--")[0] for f in (new / "shots").glob("*.png")}
    for f in sorted((base / "shots").glob("*.png")):
        if f.name.split("--")[0] in pictured and not (new / "shots" / f.name).exists():
            changed.append(f"{f.name} (gone)")
    if changed:
        print(f"{len(changed)} pictures changed (sheets in {d}):")
        print("\n".join(f"  {c}" for c in changed))
        sys.exit(1)
    print("no picture changed")


def main():
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))  # a run that is stopped takes its window down too
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cmd", choices=["capture", "lint", "pack", "score", "pair", "compare", "diff", "all"])
    ap.add_argument("out", type=Path)
    ap.add_argument("new", type=Path, nargs="?")
    ap.add_argument("--scene", nargs="*", default=[])
    ap.add_argument("--size", nargs="*", default=[])
    ap.add_argument("--theme", nargs="*", default=[])
    ap.add_argument("--neutral-ok", action="store_true", help="compare: keep a cleanup the panel calls a tie")
    a = ap.parse_args()
    out = a.out.resolve()
    if a.cmd in ("capture", "all"):
        capture(out, a.scene, a.size, a.theme)
    if a.cmd in ("lint", "all"):
        lint(out, force=a.cmd == "all")
    if a.cmd in ("pack", "all"):
        pack(out)
    if a.cmd == "score":
        score(out, a.new.resolve() if a.new else None)
    if a.cmd == "diff":
        diff(out, a.new.resolve())
    if a.cmd == "pair":
        pair(out, a.new.resolve())
    if a.cmd == "compare":
        compare(out, a.new.resolve(), a.neutral_ok)


if __name__ == "__main__":
    main()
