#!/usr/bin/env python3
"""Draws the made-up admin panel of the docs pictures: DIR/before.png, DIR/after.png and DIR/limit.mp4. panel.py DIR [dark]"""
import math
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

W, H = 1080, 720
# The dark colours are those of usage-limits.html.
if sys.argv[2:] == ["dark"]:
    GROUND, SIDE, CARD, TRACK, KNOB = "#131419", "#181920", "#1c1d24", "#1c1d24", "#2c2e38"
    INK, BODY, SOFT, FAINT, LINE = "#ecedf2", "#c3c5d1", "#9a9dae", "#737687", "#2c2e38"
    ACCENT, TINT, FACE, TEAL, GREY, GOLD = "#8f8bf5", "#2a2947", "#2a2947", "#45b8b0", "#9a9dae", "#d8ac42"
    HOT, HOT_INK, HOT_TINT = "#f0834f", "#f7b08c", "#3d261b"
    GOOD, GOOD_TINT, SLOW, SLOW_TINT = "#62cc9f", "#17322a", "#f2897c", "#402320"
else:
    GROUND, SIDE, CARD, TRACK, KNOB = "#fff", "#f6f6f9", "#fff", "#f1f1f5", "#fff"
    INK, BODY, SOFT, FAINT, LINE = "#1b1c22", "#474a58", "#6d7080", "#a3a6b4", "#e9e9ef"
    ACCENT, TINT, FACE, TEAL, GREY, GOLD = "#5a55d2", "#e8e7f8", "#dcdaf5", "#2f9c95", "#8b8fa3", "#c79a2b"
    HOT, HOT_INK, HOT_TINT = "#e2622b", "#a3410f", "#fdebdf"
    GOOD, GOOD_TINT, SLOW, SLOW_TINT = "#17805a", "#e3f4ec", "#b3372b", "#fbe7e4"
FPS, SECONDS = 20, 8
# Left empty under the recording, where a player puts its buttons.
BAR = 60
LEFT, RIGHT, TOP, BOTTOM = 262, 1024, 176, 350
NAMES = ["Fjord", "Borealis", "Cobalt", "Delta", "Ember"]
PLANS = ["Team", "Team", "Free", "Enterprise", "Free"]
LIMITS = [600, 600, 60, 5000, 60]
USUAL = [190, 412, 46, 300, 24]
COLOURS = [HOT, ACCENT, TEAL, GREY, GOLD]
ICONS = {
    "Overview": "M2 2h5v5H2zM9 2h5v5H9zM2 9h5v5H2zM9 9h5v5H9z",
    "Workspaces": "M8 1.5l6 3.2-6 3.2-6-3.2zM2 8.2l6 3.2 6-3.2M2 11.4l6 3.1 6-3.1",
    "Usage": "M2 14V8M6 14V3M10 14V6.5M14 14v-4",
    "Plans": "M2 4h12v9H2zM2 7.2h12",
    "Invoices": "M4 1.5h8v13l-2-1.4-2 1.4-2-1.4-2 1.4zM6 5h4M6 8h4",
    "Settings": "M2 4.5h12M2 11.5h12M6 2.5v4M10.5 9.5v4",
}


def text(x, y, words, size=15, fill=INK, weight=400, anchor="start"):
    return f'<text x="{x:.1f}" y="{y:.1f}" font-size="{size}" fill="{fill}" font-weight="{weight}" text-anchor="{anchor}">{words}</text>'


def box(x, y, w, h, r=0, fill=CARD, stroke="none"):
    return f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" rx="{r}" fill="{fill}" stroke="{stroke}"/>'


def pill(right, y, words, ink, ground):
    w = 22 + 7.6 * len(words)
    return box(right - w, y - 17, w, 25, 12.5, ground) + text(right - w / 2, y, words, 13.5, ink, 600, "middle")


def wobble(k, m):
    return math.sin(m * 0.9 + k * 2.1) * 0.05 + math.sin(m * 0.37 + k) * 0.04


def asked(k, m, limited):
    """Requests a minute of workspace k at minute m of the hour shown."""
    if k:
        usual = USUAL[k] * (1 + wobble(k, m))
        squeezed = 1 - 0.62 / (1 + math.exp(-(m - 36) / 2.5))
        return usual * (1 if limited else squeezed)
    burst = USUAL[0] * (1 + wobble(0, m)) + 1750 / (1 + math.exp(-(m - 34) / 2.6)) * (1 + wobble(3, m * 1.7))
    return min(burst, 600) if limited else burst


def chart(limited, now):
    most = 800 if limited else 2400
    x = lambda m: LEFT + 36 + (RIGHT - LEFT - 44) * m / 60
    y = lambda v: BOTTOM - (BOTTOM - TOP) * v / most
    out = []
    for i in range(5):
        value = most * i // 4
        out.append(f'<path d="M{LEFT + 36} {y(value):.1f}H{RIGHT - 8}" stroke="{LINE}"/>')
        out.append(text(LEFT + 24, y(value) + 4.5, f"{value / 1000:g}k" if value >= 1000 else value, 12.5, FAINT, 400, "end"))
    for m in range(0, 61, 15):
        out.append(text(x(m), BOTTOM + 23, f"09:{m:02d}" if m < 60 else "10:00", 12.5, FAINT, 400, "middle"))
    steps = [m / 2 for m in range(int(now * 2) + 1)] + [now]
    for k in (4, 2, 3, 1, 0):
        line = " ".join(f"{x(m):.1f},{y(asked(k, m, limited)):.1f}" for m in steps)
        if k == 0:
            out.append(f'<polygon points="{x(0):.1f},{BOTTOM} {line} {x(now):.1f},{BOTTOM}" fill="{HOT}" opacity="0.1"/>')
        width, look = (3, 1) if k == 0 else (2, 0.75)
        out.append(f'<polyline points="{line}" fill="none" stroke="{COLOURS[k]}" stroke-width="{width}" stroke-linejoin="round" opacity="{look}"/>')
    if limited:
        out.append(f'<path d="M{LEFT + 36} {y(600):.1f}H{RIGHT - 8}" stroke="{INK}" stroke-width="1.5" stroke-dasharray="5 5"/>')
        out.append(text(LEFT + 44, y(600) - 9, "Team limit, 600 a minute", 13, INK, 600))
    top = asked(0, now, limited)
    out.append(f'<circle cx="{x(now):.1f}" cy="{y(top):.1f}" r="5.5" fill="{HOT}" stroke="{CARD}" stroke-width="2.5"/>')
    return "".join(out)


def table(limited, now, wait):
    rows = 452
    out = [text(262, rows, "Workspace", 13, SOFT, 500), text(410, rows, "Plan", 13, SOFT, 500)]
    out.append(text(604, rows, "Requests/min", 13, SOFT, 500, "end"))
    if limited:
        out.append(text(640, rows, "Limit", 13, SOFT, 500))
    out += [text(872, rows, "p95", 13, SOFT, 500, "end"), text(1024, rows, "Status", 13, SOFT, 500, "end")]
    for k, name in enumerate(NAMES):
        y = rows + 42 + k * 45
        out.append(f'<path d="M262 {y - 27}H1024" stroke="{LINE}"/>')
        out.append(box(262, y - 15, 20, 20, 5.5, COLOURS[k]) + text(272, y - 0.5, name[0], 12, "#fff", 700, "middle"))
        out.append(text(292, y, name, 15.5, INK, 600) + text(410, y, PLANS[k], 15, SOFT))
        full = limited and k == 0 and asked(0, now, True) >= 599.5
        rate = asked(k, now, limited)
        out.append(text(604, y, f"{rate:,.0f}", 15.5, HOT if k == 0 and (full or not limited) else INK, 600, "end"))
        if limited:
            share = min(rate / LIMITS[k], 1)
            out.append(box(640, y - 9, 84, 7, 3.5, LINE) + box(640, y - 9, max(84 * share, 7), 7, 3.5, HOT if full else ACCENT))
            out.append(text(734, y, f"{LIMITS[k]:,}", 14, SOFT))
        slow = ["2.4 s", "1.9 s", "2.1 s", "1.7 s", "2.2 s"][k]
        fast = ["118 ms", "121 ms", "96 ms", "134 ms", "102 ms"][k]
        out.append(text(872, y, fast if limited else slow, 15, INK if limited else SLOW, 400 if limited else 600, "end"))
        if full:
            out.append(pill(1024, y - 0.5, f"Retry in {wait} s", HOT_INK, HOT_TINT))
        elif limited:
            out.append(pill(1024, y - 0.5, "Healthy", GOOD, GOOD_TINT))
        else:
            out.append(pill(1024, y - 0.5, "Slow", SLOW, SLOW_TINT))
    return "".join(out)


def panel(limited, now=60.0, wait=12, tall=H):
    out = [box(0, 0, W, tall, 0, GROUND), box(0, 0, 206, tall, 0, SIDE), f'<path d="M206 0V{tall}" stroke="{LINE}"/>']
    out.append(box(22, 24, 28, 28, 8, ACCENT) + '<path d="M29 43l7-11 7 11" fill="none" stroke="#fff" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>')
    out.append(text(60, 44, "Console", 17, INK, 700))
    for i, (name, icon) in enumerate(ICONS.items()):
        y, here = 96 + i * 40, name == "Usage"
        if here:
            out.append(box(12, y - 21, 182, 34, 8, TINT))
        ink = ACCENT if here else SOFT
        out.append(f'<path transform="translate(24 {y - 12})" d="{icon}" fill="none" stroke="{ink}" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round"/>')
        out.append(text(52, y + 1, name, 15, ink if here else BODY, 600 if here else 500))
    out.append(f'<circle cx="36" cy="{H - 36}" r="14" fill="{FACE}"/>' + text(36, H - 31, "A", 13.5, ACCENT, 700, "middle") + text(60, H - 31, "Astrid", 14.5, BODY, 500))
    out.append(text(262, 58, "Usage", 28, INK, 700) + text(262, 86, "Requests a minute, by workspace", 15, SOFT))
    out.append(box(826, 36, 198, 34, 9, TRACK) + box(829, 39, 66, 28, 7, KNOB, LINE))
    for x, words in ((862, "Hour"), (927, "Day"), (990, "Week")):
        out.append(text(x, 58, words, 14, INK if words == "Hour" else SOFT, 600 if words == "Hour" else 500, "middle"))
    out.append(box(234, 112, 818, 282, 14, CARD, LINE) + text(262, 146, "Requests a minute", 15, INK, 600))
    x = 1024
    for k in (4, 3, 2, 1, 0):
        x -= 8.2 * len(NAMES[k]) + 26
        out.append(f'<circle cx="{x + 8:.1f}" cy="141" r="4.5" fill="{COLOURS[k]}"/>' + text(x + 18, 146, NAMES[k], 13.5, SOFT, 500))
    out += [chart(limited, now), box(234, 416, 818, 282, 14, CARD, LINE), table(limited, now, wait)]
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {tall}" width="{W}" height="{tall}" '
        f'font-family="Adwaita Sans, Inter, sans-serif">{"".join(out)}</svg>'
    )


def drawn(svg, to, width):
    subprocess.run(["rsvg-convert", "-w", str(width), "-o", str(to)], input=svg.encode(), check=True)


def main():
    for tool, package in (("rsvg-convert", "librsvg"), ("ffmpeg", "ffmpeg")):
        if not shutil.which(tool):
            sys.exit(f"missing {tool}: install {package}")
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as frames, ThreadPoolExecutor(os.cpu_count() // 2 or 1) as pool:
        jobs = [
            pool.submit(drawn, panel(False), out / "before.png", W * 2),
            pool.submit(drawn, panel(True), out / "after.png", W * 2),
        ]
        for i in range(FPS * SECONDS):
            t = i / FPS
            now = min(30 + t * 4.4, 60)
            jobs.append(pool.submit(drawn, panel(True, now, max(12 - int(max(t - 2, 0)), 1), H + BAR), Path(frames, f"{i:03}.png"), 1620))
        for job in jobs:
            job.result()
        subprocess.run(
            ["ffmpeg", "-v", "error", "-y", "-framerate", str(FPS), "-i", f"{frames}/%03d.png", "-c:v", "libx264", "-crf", "20",
             "-preset", "slow", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-map_metadata", "-1", str(out / "limit.mp4")],
            check=True, stdin=subprocess.DEVNULL,
        )


main()
