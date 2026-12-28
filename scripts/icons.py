#!/usr/bin/env python3
"""Draws every copy of the app's icon again from the drawings in crates/desktop/assets/logo.
Run it after a change to one and commit what it writes. Needs rsvg-convert and magick.
release/dmg/art.py draws the disk image's own.

    python3 scripts/icons.py
"""

import hashlib
import json
import pathlib
import re
import shutil
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
LOGO = ROOT / "crates/desktop/assets/logo"
LAUNCH = "site/src/components/launch/Dog.astro"
# What each picture was drawn from, so a test without the tools can name one that is not current.
DRAWN = ROOT / "brand/drawn.json"
BLACK, RED = 'fill="#0D0D0F"', 'fill="#FF3B1F"'

# Each copy, and the file it is byte for byte.
COPIES = {
    "brand/svg/icon.svg": "crates/desktop/assets/logo/icon-rounded.svg",
    "apps/mobile/assets/icon.png": "crates/desktop/assets/appicon/square.png",
    "apps/mobile/assets/splash.png": "crates/desktop/assets/appicon/rounded.png",
    **{f"site/public/{n}": f"brand/favicon/{n}" for n in
       ["apple-touch-icon.png", "favicon.svg", "favicon.ico", "favicon-16.png", "favicon-32.png", "favicon-48.png"]},
}

# Each picture: the drawing it is of, and its size.
PICTURES = {
    "brand/png/icon.png": ("brand/svg/icon.svg", 1024),
    "brand/png/icon-red.png": ("brand/svg/icon-red.svg", 1024),
    "brand/png/dog.png": ("brand/svg/dog.svg", 1024),
    "brand/favicon/apple-touch-icon.png": ("crates/desktop/assets/logo/icon.svg", 180),
    "brand/favicon/icon-192.png": ("crates/desktop/assets/logo/icon.svg", 192),
    "brand/favicon/icon-512.png": ("crates/desktop/assets/logo/icon.svg", 512),
    **{f"brand/favicon/favicon-{n}.png": ("brand/favicon/favicon.svg", n) for n in [16, 32, 48]},
    "crates/desktop/assets/appicon/rounded.png": ("crates/desktop/assets/logo/icon-rounded.svg", 1024),
    "crates/desktop/assets/appicon/square.png": ("crates/desktop/assets/logo/icon.svg", 1024),
    "crates/desktop/assets/appicon/small.png": ("crates/desktop/assets/logo/icon-small.svg", 1024),
}


def red():
    """The icon on red: its tile is the first thing in the drawing."""
    return (LOGO / "icon-rounded.svg").read_text().replace(BLACK, RED, 1)


def dog():
    """The icon's dog with no tile, so with an outline to be seen on white."""
    head, *parts, end = (LOGO / "icon-rounded.svg").read_text().splitlines()
    assert parts[0].startswith("  <rect") and parts[1].startswith("  <path")
    outline = re.sub(r'fill="[^"]*"', f'{BLACK} stroke="#0D0D0F" stroke-width="36" stroke-linejoin="round"', parts[1])
    drawn = [f"  {line}" for line in [outline, *parts[1:]]]
    place = '  <g transform="translate(512 512) scale(1.1) translate(-522 -513)">'
    return "\n".join([head.replace("0 0 1024 1024", "112 112 800 800"), place, *drawn, "  </g>", end, ""])


def tab():
    """The drawing for the smallest sizes, with the icon's round corners."""
    return (LOGO / "icon-small.svg").read_text().replace(f"{BLACK}/>", f'rx="230" {BLACK}/>', 1)


DRAWINGS = {"brand/svg/icon-red.svg": red, "brand/svg/dog.svg": dog, "brand/favicon/favicon.svg": tab}


def launch(page):
    """The website's page with the dog in it: an <img> could not be styled with the rest."""
    inside = dog().split("\n", 1)[1].rsplit("</svg>", 1)[0]
    return re.sub(r'(<div class="dog">\n  <svg[^>]*>\n).*?(</svg>)', lambda m: m[1] + inside + m[2], page, count=1, flags=re.S)


def digest(path):
    return hashlib.sha256((ROOT / path).read_bytes()).hexdigest()[:16]


def drawn():
    return {out: [digest(svg), digest(out)] for out, (svg, _) in PICTURES.items()}


if __name__ == "__main__":
    shutil.copyfile(LOGO / "icon-rounded.svg", ROOT / "brand/svg/icon.svg")
    for out, draw in DRAWINGS.items():
        (ROOT / out).write_text(draw())
    page = ROOT / LAUNCH
    page.write_text(launch(page.read_text()))
    for out, (svg, size) in PICTURES.items():
        subprocess.run(["rsvg-convert", "-w", str(size), ROOT / svg, "-o", ROOT / out], check=True)
    tabs = [ROOT / f"brand/favicon/favicon-{n}.png" for n in [16, 32, 48]]
    subprocess.run(["magick", *tabs, ROOT / "brand/favicon/favicon.ico"], check=True)
    for copy, of in COPIES.items():
        shutil.copyfile(ROOT / of, ROOT / copy)
    DRAWN.write_text(json.dumps(drawn(), indent=1) + "\n")
