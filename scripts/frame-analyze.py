#!/usr/bin/env python3
import json, sys, collections

def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(p / 100 * (len(xs) - 1))))] if xs else 0

frames = collections.defaultdict(list)
children = collections.defaultdict(list)
between = collections.defaultdict(list)
order = []
for path in sys.argv[1:]:
    for line in open(path):
        try:
            f = json.loads(line)
        except ValueError:
            continue
        ph = f.get("phase") or "(boot)"
        if ph not in order:
            order.append(ph)
        if "between" in f:
            between[ph].append(f)
            continue
        (children if "child" in f else frames)[ph].append(f)

for ph in order:
    fs = frames[ph]
    ch = children[ph]
    print(f"== {ph}: {len(fs)} window frames, {len(ch)} child renders")
    if fs:
        b = [f["build_us"] for f in fs]
        t = [f["total_us"] for f in fs]
        span = (fs[-1]["t"] - fs[0]["t"]) / 1000 or 1
        print(f"   {len(fs) / span:5.1f} frames/s   build us p50 {pct(b, 50)} p95 {pct(b, 95)} max {max(b)}"
              f"   frame us p50 {pct(t, 50)} p95 {pct(t, 95)} max {max(t)}")
        regions = collections.Counter()
        for f in fs:
            regions.update(f["regions"])
        top = ", ".join(f"{k} {v // len(fs)}" for k, v in regions.most_common(5))
        named = sum(regions.values()) // len(fs)
        print(f"   build by region (mean us): {top}; outside the regions {sum(b) // len(fs) - named}")
        asked = collections.Counter()
        unasked = 0
        for f in fs:
            if f["asked"]:
                asked.update(set(f["asked"]))
            else:
                unasked += 1
        print(f"   frames nobody notified for (input, hover, animation, a child): {unasked}")
        for site, n in asked.most_common(6):
            print(f"   {n:5d} frames asked by {site}")
    io = collections.Counter(x for f in fs for x in f.get("io", []))
    if io:
        print(f"   ON THE WINDOW'S THREAD WHILE DRAWING: {sum(io.values())} — " + ", ".join(f"{k} ×{v}" for k, v in io.most_common(8)))
    bio = collections.Counter(x for f in between[ph] for x in f["between"])
    if bio:
        print(f"   on the window's thread between frames (handlers): {sum(bio.values())} — " + ", ".join(f"{k} ×{v}" for k, v in bio.most_common(8)))
    if ch:
        us = [c["us"] for c in ch]
        names = collections.Counter(c["child"] for c in ch)
        print(f"   child renders: {dict(names)}  us p50 {pct(us, 50)} max {max(us)}")
