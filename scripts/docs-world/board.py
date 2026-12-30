#!/usr/bin/env python3
"""Draws the shed's e-ink board for foghorn-sync's pull request #139: OUT/before.png, OUT/after.png, OUT/wake.mp4.

Main draws the whole panel for each change and #139 one row. The storm is the one of the pages (storm.js).
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from html import escape
from pathlib import Path

REST = [("Vesihiis", 1), ("Marikell", 1), ("Kadri II", 1), ("Nurme", 0), ("Hõbekala", 1), ("Tuuletar", 1)]
WALL, INK, SOFT, EDGE = "#e9e4dc", "#2d2823", "#71675d", "#d2c9bd"
PAPER, BLACK, BUSY = "#e2e4de", "#2c2e28", "#c4441c"
# Eight seconds in the wake of the first ferry, and how long a redraw takes, in tenths of a second.
FROM, TO, FPS, WHOLE, ROW = 276, 356, 20, 19, 3
READ = """
const S = storm(1027), all = CLEATS.flatMap((c, i) => changes(S.open[i], 1).map((e) => ({ ...e, i })));
console.log(JSON.stringify({ boats: CLEATS.map((c) => c.boat), changes: all.sort((a, b) => a.t - b.t) }));
"""


def text(x, y, words, size, ink=INK, weight=600, anchor="start"):
    return f'<text x="{x}" y="{y}" font-size="{size}" fill="{ink}" font-weight="{weight}" text-anchor="{anchor}">{escape(str(words))}</text>'


def box(x, y, w, h, ink, r=0, more=""):
    return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{ink}" {more}/>'


def drawings(changes, takes):
    """What the panel shows from FROM on, and when each redraw goes: one waits for the one before it."""
    there, out, free = [False] * 6, [], 0
    for c in changes:
        if c["t"] < FROM:
            there[c["i"]] = c["taken"]
            continue
        start = max(c["t"], free)
        free = start + takes
        out.append({"from": start, "to": free, "row": c["i"], "taken": c["taken"]})
    return there, out


def seen(storm, takes, now):
    """The berths as they stand on the panel, and the row that is being drawn."""
    there, redraws = drawings(storm["changes"], takes)
    there, busy = list(there), None
    for r in redraws:
        if r["from"] + takes / 2 <= now:
            there[r["row"]] = r["taken"]
        if r["from"] <= now < r["to"]:
            busy = r["row"]
    return there, busy


def board(boats, there, x, y, scale, whole=False, row=None):
    """The 800 × 480 pixels of the panel in its wooden frame."""
    paper, ink = (BLACK, PAPER) if whole else (PAPER, BLACK)
    berths = list(zip(boats, there)) + REST
    free = sum(not t for _, t in berths)
    out = [box(-24, -24, 848, 528, "#b98d59", 8), box(0, 0, 800, 480, paper, 2)]
    out += [text(28, 50, "Kivinuki harbor", 30, ink, 700), text(772, 49, f"{free} {'berth' if free == 1 else 'berths'} free", 22, ink, 500, "end")]
    out.append(box(28, 66, 744, 3, ink))
    for k, (boat, here) in enumerate(berths):
        bx, by = 28 + k // 6 * 384, 82 + k % 6 * 65
        front, back = (paper, ink) if k == row else (ink, paper)
        if k == row:
            out.append(box(bx - 6, by - 5, 372, 62, back))
        if here:
            out.append(box(bx, by, 56, 52, front) + text(bx + 74, by + 38, boat, 33, front, 700))
        else:
            out.append(box(bx + 1, by + 1, 54, 50, "none", 0, f'stroke="{front}" stroke-width="2"') + text(bx + 74, by + 36, "vacant", 27, front, 400))
        out.append(text(bx + 28, by + 37, k + 1, 31, back if here else front, 700, "middle"))
        if k % 6 < 5:
            out.append(box(bx + 74, by + 58, 286, 1, ink))
    return f'<g transform="translate({x} {y}) scale({scale})">{"".join(out)}</g>'


def sheet(w, h, *parts):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" '
        f'font-family="Adwaita Sans, Inter, sans-serif">{box(0, 0, w, h, WALL)}{"".join(parts)}</svg>'
    )


def frame(storm, now):
    x = lambda t: 60 + (min(t, TO) - FROM) * 1480 / (TO - FROM)
    out = [text(60, 76, "A ferry's wake, 8 seconds", 36, INK, 700), text(1540, 76, f"{(now - FROM) / 10:.1f} s", 36, INK, 700, "end")]
    for left, name, takes, y in ((60, "main draws the whole panel", WHOLE, 704), (830, "This branch draws one row", ROW, 804)):
        there, busy = seen(storm, takes, now)
        out.append(text(left, 136, name, 26, INK, 650))
        out.append(board(storm["boats"], there, left + 20, 178, 0.8375, takes == WHOLE and busy is not None, busy if takes == ROW else None))
        out.append(text(60, y - 12, "main is drawing" if takes == WHOLE else "This branch is drawing", 22, SOFT, 500) + box(60, y, 1480, 34, EDGE, 4))
        for r in drawings(storm["changes"], takes)[1]:
            if r["from"] < TO:
                out.append(box(f"{x(r['from']):.1f}", y, f"{x(r['to']) - x(r['from']) - 3:.1f}", 34, BUSY if r["from"] <= now < r["to"] else SOFT))
    out.append(box(x(now) - 2, 694, 4, 154, INK, 2))
    return sheet(1600, 890, *out)


def drawn(svg, to, width):
    subprocess.run(["rsvg-convert", "-w", str(width), "-o", str(to)], input=svg.encode(), check=True)


def main():
    for tool, package in (("rsvg-convert", "librsvg"), ("ffmpeg", "ffmpeg"), ("node", "nodejs")):
        if not shutil.which(tool):
            sys.exit(f"missing {tool}: install {package}")
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    source = Path(__file__).with_name("storm.js").read_text() + READ
    storm = json.loads(subprocess.run(["node", "-"], input=source, text=True, capture_output=True, check=True).stdout)
    first = drawings(storm["changes"], ROW)[1][0]["from"] + 1
    with tempfile.TemporaryDirectory(dir=out) as frames, ThreadPoolExecutor(os.cpu_count() // 2 or 1) as pool:
        jobs = []
        for name, takes in (("before", WHOLE), ("after", ROW)):
            there, busy = seen(storm, takes, first)
            still = board(storm["boats"], there, 80, 80, 1, takes == WHOLE, busy if takes == ROW else None)
            jobs.append(pool.submit(drawn, sheet(960, 640, still), out / f"{name}.png", 1920))
        for i in range((TO - FROM) * FPS // 10):
            jobs.append(pool.submit(drawn, frame(storm, FROM + i * 10 / FPS), Path(frames, f"{i:03}.png"), 1600))
        for job in jobs:
            job.result()
        subprocess.run(
            ["ffmpeg", "-v", "error", "-y", "-framerate", str(FPS), "-i", f"{frames}/%03d.png", "-c:v", "libx264", "-crf", "20",
             "-preset", "slow", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-map_metadata", "-1", str(out / "wake.mp4")],
            check=True, stdin=subprocess.DEVNULL,
        )


main()
