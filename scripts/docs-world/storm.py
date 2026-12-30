#!/usr/bin/env python3
"""Puts storm.js into the pages that replay it, and writes the test log and what the test wants of it (needs node)."""

import json
import re
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
JS = (HERE / "storm.js").read_text()
PUT = re.compile(r"(// storm\.js begins\n).*?(// storm\.js ends\n)", re.S)
SAYS = """
const s = storm(1027), out = { edges: [], cleats: [] };
CLEATS.forEach((c, i) => {
  let was = -1;
  s.open[i].forEach((o, t) => { if (o !== was) out.edges.push([t, c.berth, o ? "open" : "closed"]); was = o; });
  const runs = []; let run = 0;
  s.open[i].forEach((o) => { if (o) run++; else { if (run) runs.push(run); run = 0; } });
  out.cleats.push({ ...c, raw: changes(s.open[i], 1).length, held: changes(s.open[i], HOLD), runs });
});
out.top = Math.max(...s.swell);
console.log(JSON.stringify(out));
"""

said = json.loads(subprocess.run(["node", "-"], input=JS + SAYS, capture_output=True, text=True, check=True).stdout)
cleat = HERE / "foghorn-sync/142/internal/cleat"
said["edges"].sort()
(cleat / "testdata/storm.csv").write_text("".join(f"{t},{at},{how}\n" for t, at, how in said["edges"]))

NAMES = {3: "casts off at 2:18", 4: "slack for 9 seconds", 5: "comes in at 1:28"}
rows = ""
for c in said["cleats"]:
    want = ", ".join(f"{{{e['t']} * Interval, {'Occupied' if e['taken'] else 'Vacant'}}}" for e in c["held"])
    name = f"{c['boat']} {NAMES.get(c['berth'], 'stays')}"
    rows += f'\t\t{{"{name}", {c["berth"]}, []change{{{want}}}}},\n'
test = (cleat / "reed_test.go").read_text()
test = re.sub(r"(\t\twant  \[\]change\n\t\}\{\n).*?(\t\}\n\tfor)", lambda m: m[1] + rows + m[2], test, count=1, flags=re.S)
(cleat / "reed_test.go").write_text(test)

for page in sorted((HERE / "foghorn-sync").glob("*.html")):
    page.write_text(PUT.sub(lambda m: m[1] + JS + m[2], page.read_text()))
for c in said["cleats"]:
    print(c["berth"], c["boat"], "raw", c["raw"], "held", c["held"], "longest", max(c["runs"], default=0))
print("top of the swell", round(said["top"], 2), "edges", len(said["edges"]))
