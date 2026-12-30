// The storm of the made-up foghorn-sync, 2400 readings of six cleats. storm.py puts it into the pages and writes
// the test log of the pull request from it, so all of them tell of the same four minutes.
const TICKS = 2400, HOLD = 120;
const CLEATS = [
  { berth: 1, boat: "Luik", taut: 0.92 }, { berth: 2, boat: "Kajakas", taut: 1.0 },
  { berth: 3, boat: "Tormilind", taut: 0.96, leaves: 1384 }, { berth: 4, boat: "Pilvi", taut: 0.82 },
  { berth: 5, boat: "Sõstar", taut: 1.0, comes: 886 }, { berth: 6, boat: "Randi", taut: 1.12 },
];
const FERRIES = [{ at: 260, high: 0.62 }, { at: 790, high: 0.8 }, { at: 1240, high: 0.55 }, { at: 1890, high: 1.0 }];
function storm(seed) {
  const random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  // How high the swell runs, in metres: the wind's own, and each ferry's wake, which comes fast and goes slowly.
  const swell = Array.from({ length: TICKS }, (_, t) => {
    let high = 0.46 + 0.07 * Math.sin(t / 97) + 0.05 * Math.sin(t / 41 + 1);
    for (const f of FERRIES) {
      const d = (t - f.at) / 10;
      if (d > 0) high += f.high * Math.min(1, d / 4) * Math.exp(-Math.max(0, d - 4) / 13);
    }
    return high;
  });
  const water = swell.map((high, t) => high * (0.5 + 0.5 * Math.sin(t / 5.2 + Math.sin(t / 60))));
  const open = CLEATS.map((c) => {
    const row = new Uint8Array(TICKS);
    let t = Math.floor(random() * 20);
    while (t < TICKS) {
      if (swell[t] * c.taut > 0.8) {
        // In the trough the line hangs slack for two or three seconds, longer the higher the swell.
        const slack = Math.round((1.5 + random() * 1.2 + (swell[t] - 0.8) * 1.4) * 10);
        row.fill(1, t, Math.min(TICKS, t + slack));
        t += slack;
      }
      t += 14 + Math.floor(random() * 38);
    }
    // The longest one: Pilvi rides up on her fender after the last ferry.
    if (c.berth === 4) row.fill(1, 2012, 2098);
    if (c.comes) { row.fill(1, 0, c.comes); [0, 1, 1, 0, 1, 0, 0, 1, 0, 0, 0].forEach((v, i) => (row[c.comes + i] = v)); }
    if (c.leaves) { row.fill(0, c.leaves - 30, c.leaves); row.fill(1, c.leaves); row.fill(0, c.leaves + 9, c.leaves + 14); }
    return row;
  });
  return { swell, water, open };
}
// Every change of a berth when an open circuit has to last `hold` readings. With 1 the switch is believed at once.
function changes(row, hold) {
  const out = [];
  let taken = false, slack = 0;
  row.forEach((open, t) => {
    slack = open ? slack + 1 : 0;
    if (!open && !taken) out.push({ t, taken: (taken = true) });
    else if (taken && slack >= hold) out.push({ t, taken: (taken = false) });
  });
  return out;
}
