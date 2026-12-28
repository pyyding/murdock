#!/usr/bin/env python3
"""Draws the disk image's window (docs/release.md, "The disk image"): the picture behind the
icons at 1x and 2x, the mounted disk's icon, and a preview of the whole window as Finder will
show it. Run it after a change to the drawing and commit what it writes; a release uses the
files as they are, so the Mac that builds needs none of this. Needs rsvg-convert and Adwaita Sans.

    python3 release/dmg/art.py

Murdock is the dog on the icon, so the icon is on a leash, and the leash's handle lies around
Applications, which is where he is already looking.
"""

import pathlib
import re
import struct
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LOGO = HERE.parent.parent / "crates" / "desktop" / "assets" / "logo"

# settings.py reads these: the window, and where the two icons stand in it.
WIDTH, HEIGHT = 720, 400
# The picture goes on past the window's right and bottom edge, in its plain colour: how much of a
# window's height is its title bar differs between versions of macOS, and white must never show.
CANVAS = (800, 520)
ICON = 128
APP = (176, 208)
FOLDER = (544, 208)

INK, COAT, RED, PAPER = "#121412", "#ECE7DF", "#E5553A", "#F3F1EC"


def scene():
    ax, ay = APP
    fx, fy = FOLDER
    # From the clip at his collar, a slack loop on the floor, and up into the handle.
    sx, sy = ax + 84, ay + 22
    strap = (
        f"M{sx},{sy} C{sx + 34},{sy + 6} {sx + 34},{sy + 74} {sx + 84},{sy + 78} "
        f"C{sx + 150},{sy + 83} {sx + 168},{sy + 4} {sx + 124},{sy - 14} "
        f"C{sx + 88},{sy - 28} {sx + 66},{sy + 18} {sx + 92},{sy + 48} "
        f"C{sx + 122},{sy + 82} {fx - 124},{fy + 78} {fx - 92},{fy + 14}"
    )
    # The handle lies around Applications, not quite square: it was dropped there.
    handle = (
        f"M{fx - 92},{fy + 14} C{fx - 104},{fy - 52} {fx - 92},{fy - 92} {fx - 34},{fy - 94} "
        f"C{fx + 30},{fy - 98} {fx + 92},{fy - 96} {fx + 98},{fy - 34} "
        f"C{fx + 104},{fy + 26} {fx + 106},{fy + 92} {fx + 46},{fy + 106} "
        f"C{fx - 10},{fy + 116} {fx - 82},{fy + 108} {fx - 92},{fy + 14} Z"
    )
    paths = f'<path d="{strap}"/><path d="{handle}"/>'
    line = 'fill="none" stroke-linecap="round" stroke-linejoin="round"'
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {CANVAS[0]} {CANVAS[1]}">
    <rect width="{CANVAS[0]}" height="{CANVAS[1]}" fill="{COAT}"/>
    <path d="{handle}" fill="{PAPER}"/>
    <g {line} stroke="{INK}" stroke-width="12" opacity=".1" transform="translate(0 5)">{paths}</g>
    <g {line} stroke="{INK}" stroke-width="11">{paths}</g>
    <g {line} stroke="{RED}" stroke-width="6.5">{paths}</g>
    <path {line} d="M{fx - 96},{fy + 2} L{fx - 88},{fy + 30}" stroke="{INK}" stroke-width="17"/>
    <path {line} d="M{fx - 95},{fy + 5} L{fx - 89},{fy + 27}" stroke="{COAT}" stroke-width="10"/>
    <g transform="translate({sx} {sy}) rotate(8)">
      <path d="M2,0 H-9" {line} stroke="{INK}" stroke-width="15"/>
      <path d="M1,0 H-8" {line} stroke="{COAT}" stroke-width="8.5"/>
      <rect x="-31" y="-8.5" width="21" height="17" rx="8.5" fill="{COAT}" stroke="{INK}" stroke-width="3.4"/>
    </g>
    <g font-family="Adwaita Sans" text-anchor="middle" fill="{INK}">
      <text x="{WIDTH / 2}" y="56" font-size="22" font-weight="700" letter-spacing="-.3">Walk him to Applications</text>
      <text x="{WIDTH / 2}" y="80" font-size="13.5" opacity=".66">He would go himself, but look at him.</text>
    </g>
    </svg>"""


def render(svg, out, width):
    with tempfile.NamedTemporaryFile("w", suffix=".svg") as f:
        f.write(svg)
        f.flush()
        subprocess.run(["rsvg-convert", "-w", str(width), f.name, "-o", str(out)], check=True)


def icns(svg, small, out):
    """An .icns is a list of PNGs, each under the four letters of its size. Those of 16 and 32
    are the small drawing, as in the app's own (scripts/icon.sh)."""
    kinds = [("icp4", 16), ("icp5", 32), ("ic11", 32), ("ic12", 64), ("ic07", 128),
             ("ic13", 256), ("ic08", 256), ("ic14", 512), ("ic09", 512), ("ic10", 1024)]
    body = b""
    for kind, size in kinds:
        with tempfile.NamedTemporaryFile(suffix=".png") as f:
            render(small if size <= 32 else svg, f.name, size)
            png = pathlib.Path(f.name).read_bytes()
        body += kind.encode() + struct.pack(">I", len(png) + 8) + png
    out.write_bytes(b"icns" + struct.pack(">I", len(body) + 8) + body)


def preview(back):
    """Finder's window around the picture: the bar, the icons where they will stand, and their
    names in the black it always uses over a picture."""
    bar, pad = 38, 44
    ax, ay = APP
    fx, fy = FOLDER
    half = ICON / 2
    app = (LOGO / "icon-rounded.svg").read_text()
    # macOS leaves a tenth of an icon's square empty around its tile.
    art = re.search(r"<svg[^>]*>(.*)</svg>", app, re.S).group(1).replace('id="lid"', 'id="lid2"').replace("#lid)", "#lid2)")
    tile = f'<g transform="translate({ax - half + 12} {ay - half + 12}) scale({(ICON - 24) / 1024})">{art}</g>'
    folder = f"""<g transform="translate({fx - half + 8} {fy - half + 14})">
      <path d="M0,12 a9,9 0 0 1 9,-9 h26 q5,0 8,4 l5,6 h55 a9,9 0 0 1 9,9 v70 a9,9 0 0 1 -9,9 h-94 a9,9 0 0 1 -9,-9 z" fill="#3E9BE8"/>
      <path d="M0,28 a7,7 0 0 1 7,-7 h98 a7,7 0 0 1 7,7 v64 a9,9 0 0 1 -9,9 h-94 a9,9 0 0 1 -9,-9 z" fill="#6DBDF7"/>
      <g fill="none" stroke="#3E9BE8" stroke-width="6" stroke-linecap="round"><path d="M44,80 L60,42 M68,80 L52,42 M36,69 H76"/></g></g>"""
    name = 'font-family="Adwaita Sans" font-size="13" text-anchor="middle" fill="#000"'
    body = re.search(r"<svg[^>]*>(.*)</svg>", back, re.S).group(1)
    w, h = WIDTH + 2 * pad, HEIGHT + bar + 2 * pad
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">
    <defs><filter id="s" x="-20%" y="-20%" width="140%" height="150%"><feDropShadow dx="0" dy="14" stdDeviation="16" flood-opacity=".32"/></filter>
    <clipPath id="w"><rect width="{WIDTH}" height="{HEIGHT + bar}" rx="12"/></clipPath>
    <linearGradient id="d" x2="1" y2="1"><stop stop-color="#8FA3B5"/><stop offset="1" stop-color="#56677A"/></linearGradient></defs>
    <rect width="{w}" height="{h}" fill="url(#d)"/>
    <g transform="translate({pad} {pad})"><rect width="{WIDTH}" height="{HEIGHT + bar}" rx="12" filter="url(#s)"/>
    <g clip-path="url(#w)"><rect width="{WIDTH}" height="{bar}" fill="#F6F6F6"/>
    <circle cx="20" cy="19" r="6" fill="#FF5F57"/><circle cx="40" cy="19" r="6" fill="#FEBC2E"/><circle cx="60" cy="19" r="6" fill="#28C840"/>
    <text x="{WIDTH / 2}" y="24" font-family="Adwaita Sans" font-size="13" font-weight="600" text-anchor="middle" fill="#3a3a3a">Murdock</text>
    <g transform="translate(0 {bar})"><svg width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}">{body}</svg>
    {tile}{folder}
    <text x="{ax}" y="{ay + half + 17}" {name}>Murdock</text>
    <text x="{fx}" y="{fy + half + 17}" {name}>Applications</text></g></g></g></svg>"""


if __name__ == "__main__":
    back = scene()
    render(back, HERE / "background.png", CANVAS[0])
    render(back, HERE / "background@2x.png", CANVAS[0] * 2)
    render(preview(back), HERE / "preview.png", (WIDTH + 88) * 2)
    tile = '<rect width="1024" height="1024"'
    small = (LOGO / "icon-small.svg").read_text().replace(tile, f'{tile} rx="230"', 1)
    icns((LOGO / "icon-rounded.svg").read_text(), small, HERE / "volume.icns")
    print(HERE / "preview.png")
