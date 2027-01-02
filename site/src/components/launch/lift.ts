/** The chairlift and the skiers, drawn over the picture of the mountain. It repeats after ten seconds. */
const { sin, cos, PI } = Math;
const turn = PI * 2;
const ink = '#06101d';
const black = '#040b14';
const edge = '#92aec7';
const iron = '#15273a';
/** The picture is 1600 by 1000. Nothing moves left of here. */
const LEFT = 700;
const SCALE = 1.5;

const mod = (x: number, y = 1) => x - y * Math.floor(x / y);
const ease = (x: number) => {
  const t = Math.min(1, Math.max(0, x));
  return t * t * (3 - 2 * t);
};
const wire = (x: number) => {
  const f = mod(x - 887, 452) / 452;
  return 233 + .37 * (x - 800) + 48 * f * (1 - f);
};

const outlines = new Map<string, Path2D>();
function outline(d: string) {
  const known = outlines.get(d) ?? new Path2D(d);
  outlines.set(d, known);
  return known;
}

export function draws(c: CanvasRenderingContext2D) {
  let seed = 43;
  const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
  const specks = Array.from({ length: 160 }, () => [random(), random(), random(), random()] as const);

  function path(a: number[], color: string | CanvasGradient, width = 1) {
    c.beginPath();
    c.moveTo(a[0]!, a[1]!);
    for (let i = 2; i < a.length; i += 2) c.lineTo(a[i]!, a[i + 1]!);
    c.strokeStyle = color;
    c.lineWidth = width;
    c.stroke();
  }
  function oval(x: number, y: number, rx: number, ry: number, color: string, angle = 0) {
    c.beginPath();
    c.ellipse(x, y, rx, ry, angle, 0, turn);
    c.fillStyle = color;
    c.fill();
  }
  function shape(d: string, inner: string | CanvasGradient | null, line?: string, width = 1) {
    const p = outline(d);
    if (inner) {
      c.fillStyle = inner;
      c.fill(p);
    }
    if (line) {
      c.lineWidth = width;
      c.strokeStyle = line;
      c.stroke(p);
    }
  }
  function grad(x: number, y: number, u: number, v: number, ...stops: string[]) {
    const g = c.createLinearGradient(x, y, u, v);
    stops.forEach((s, i) => g.addColorStop(i / (stops.length - 1), s));
    return g;
  }
  function tube(p: number[], w: number) {
    path(p, black, w + 2.5);
    path(p, iron, w);
    path(p.map((a, i) => (i % 2 ? a - 1.6 : a + .5)), '#52718b', .98);
  }

  function rider(x: number, y: number, k: number, t: number, near: boolean, solo = false) {
    c.save();
    c.translate(x, y);
    c.scale(k, k);
    const suit = solo ? ['#2d4056', '#728999', '#a7bbbf', '#46586a'] : near ? ['#581d24', '#b43725', '#ed5940', '#702123'] : ['#162636', '#435566', '#7490a4', '#263445'];
    const coat = grad(-25, 0, 24, 0, ...suit);
    const helmet = grad(-12, -38, 14, -4, near ? '#b8cbd3' : '#526886', near ? '#53657b' : '#233549', near ? '#142239' : '#0a111f');
    for (const side of [-1, 1]) {
      c.save();
      c.translate(side * 10, side * 1.6);
      shape('M-11 38 L15 42 Q21 54 12 62 L-15 62 L-15 90 L-34 90 L-38 62 Q-40 48 -32 46Z', grad(-43, 47, 5, 55, '#26374a', '#0d1729', '#050a13'), black, 1.8);
      path([-37, 58, -33, 49, -18, 47], '#6f879c', 1.5);
      path([-34, 67, -23, 64, -28, 68, -19, 73], '#040b16', 1.9);
      c.translate(-25, 91);
      c.rotate(.034 * sin(t * turn * 2 + side + x * .1) + (solo ? .09 : near ? -.065 : .023));
      shape('M-12 -6 L10 -6 L10 12 L-24 10 Q-26 3 -13 1Z', '#0a121e', black, 2);
      path([-11, -5, 9, -3, -9, 0, 3, 2], '#6f899b', 2);
      path([-24, 9, 10, 12], '#9fb5bb', 1.8);
      path([-25, 6, -29, 10, 14, 16, 13, 9], black, 4);
      shape('M-82 0 Q-81 6 -66 8 L67 25 L64 29 L-67 13 Q-83 11 -86 1Z', black, black, 1.3);
      path([-83, 1, -77, 6, -66, 8, 66, 25], side === 1 && near ? '#c7543d' : '#779bb1', 1.7);
      path([-79, 9, -69, 12, -8, 20], '#344958', 1.1);
      c.restore();
    }
    shape('M-17 -12 Q-24 -6 -23 14 L-21 42 Q-18 50 14 49 L24 45 L24 3 Q21 -11 10 -16Z', coat, black, 2);
    shape('M-19 -5 Q-11 5 -11 45 L-22 41Z', '#03102065');
    for (const i of [12, 22, 32, 41]) shape(`M-20 ${i}q14 6 36 2`, null, '#03081359', 1.4);
    path([-13, -6, -10, 5, -12, 25, -10, 44], '#1b2431', 2);
    path([-12, 2, -10, 21], '#ebf2fc59', .8);
    path([-5, 5, 1, 6], edge, 1.3);
    shape('M-19 -9 L-19 -18 Q-3 -13 16 -20 L23 -10 Q13 1 -11 -3Z', iron, black, 2);
    c.save();
    c.translate(-4, -26);
    c.rotate((near ? -.08 : .06) + .038 * sin(turn * t));
    shape('M-16 -5 L-12 12 Q-6 19 3 14 L14 5 L12 -8Z', '#aa7662', black, 1.6);
    shape('M-17 4 L-6 6 L8 0 L10 14 L-9 20 L-17 12Z', '#0c192b', black, 1.5);
    shape('M-17 -6 Q-15 -22 3 -20 Q19 -19 18 2 L13 7 L4 8 L2 -2 L-20 -2Z', helmet, black, 2);
    shape('M-16 -10 Q-10 -22 7 -19', null, '#e1f4ff', 1.7);
    path([5, -15, 11, -11, 13, -6], iron, 2.4);
    path([1, -3, 17, -4], black, 5.6);
    path([3, -4, 16, -5], near ? '#bb4032' : '#637b8f', 2.1);
    shape('M-19 -5 L-2 -6 Q3 -6 3 -2 L1 5 L-13 6 L-19 2 Z', grad(-9, -7, -9, 6, '#ffe7b3', '#e49d48', '#863624', '#221d24'), black, 2.3);
    path([-16, -3, -7, -4], '#fff4cd', 1.5);
    if (solo) {
      shape('M-16 -7 Q-16 -24 0 -25 Q16 -24 17 -8Z', grad(-16, -23, 8, -9, '#b65542', '#973028', '#4f1b1e'), black, 1.2);
      oval(4, -25, 5.6, 5.2, '#96352a');
      path([-17, -9, 16, -10], '#661e18', 6);
      path([-14, -14, 14, -15], '#dccfc0', 1.6);
    }
    oval(9, 4, 4.8, 6, iron);
    oval(10, 4, 2.1, 2.8, black);
    c.restore();
    for (const side of [-1, 1]) {
      const a = side * 16;
      path([a, -1, a - 5, 16, a - 21, 24], black, 17);
      path([a, -1, a - 5, 16, a - 21, 24], coat, 13.8);
      path([a + 4, -5, a + 5, 1, a, 15, a - 16, 23], near && !solo ? '#ff8b6a' : '#93adbd', 1.6);
      path([a - 9, 11, a - 1, 15], '#00102366', 1.4);
      oval(a - 24, 24, 9, 7, '#07111d', -.3);
      path([a - 30, 20, a - 25, 17, a - 21, 19], '#455668', 2.2);
    }
    c.restore();
  }

  function chair(x: number, t: number, solo: boolean) {
    c.save();
    c.globalAlpha = ease((x - 760) / 125);
    c.translate(x, wire(x));
    const size = .155 + .000085 * (x - 875);
    c.scale(size, size);
    path([-19, -4, 19, 4], black, 11);
    path([-18, -8, 17, -1], edge, 1.7);
    path([-10, 0, -10, 10, 4, 11, 6, 3], iron, 6);
    oval(-4, 6, 5, 5, black);
    oval(-4, 6, 2, 2, edge);
    c.rotate(.016 * sin(turn * t + x * .007));
    tube([-4, 8, -2, 31, 16, 53, 18, 104], 7);
    tube([-48, 129, -46, 108, 12, 95, 21, 95, 73, 109, 74, 161, 66, 172, 46, 177], 5);
    shape('M-49 133 L64 141 L61 175 L-57 167Z', '#131e2d', black, 4);
    for (let i = 0; i < 4; i++) path([-45, 136 + i * 7, 60, 144 + i * 7], '#263846', 2);
    shape('M-51 156 L70 165 L52 181 L-75 172Z', '#293845', black, 5);
    path([-73, 174, 52, 183, 68, 170], black, 9);
    path([-74, 170, 54, 180, 69, 166], '#6e8599', 2);
    if (solo) rider(-5, 117, .965, t, true, true);
    else {
      rider(-26, 113, .94, t, false);
      rider(32, 119, 1, t, true);
    }
    tube([-50, 119, -74, 140, -77, 152, -69, 158], 4);
    tube([71, 125, 55, 147, 44, 148, -73, 139], 5.4);
    path([-65, 140, 41, 148], black, 8);
    path([-65, 137, 39, 145], '#3f5a6e', 1.4);
    tube([0, 146, 0, 176, -8, 211, -13, 220], 3.7);
    for (const j of solo ? [-32] : [-54, 3]) {
      oval(j, 141 + (j + 54) * .07, 8, 5.2, black);
      path([j - 5, 139 + (j + 54) * .07, j + 3, 139 + (j + 54) * .07], '#415165', 1.3);
    }
    path([-17, 220, 17, 225], black, 4);
    c.restore();
  }

  function lift(t: number, rope: number) {
    const a: number[] = [];
    for (let x = 704; x < 1615; x += 5) a.push(x, wire(x));
    path(a, grad(704, 0, 960, 0, '#03091400', '#040a13', '#020711'), 2.1);
    path(a.map((p, i) => (i % 2 ? p - .95 : p)), grad(734, 0, 1120, 0, '#49647b00', '#7896a866', '#6c8caa44'), .55);
    for (let i = 9; i >= -2; i--) {
      const x = 711 + (i + rope) * 126 - (i % 2 !== 0 ? 54 : 0);
      if (x > 722 && x < 1660) chair(x, t, Math.abs(i) % 2 === 1);
    }
  }

  const runs = [
    [0, .134, 53, 18, 3.2, '#b53822'], [0, .51, 48, 16, 2.8, '#122942'], [0, .754, 49, 15, 3.45, '#213e4e'],
    [1, .19, 150, 19, 3.6, '#163960'], [1, .554, 146, 21, 3.1, '#c43820'], [1, .776, 141, 19, 3.42, '#112434'],
  ] as const;

  function ski(i: number, t: number) {
    const [lane, start, offset, swing, f, jacket] = runs[i]!;
    const r = mod(t + start);
    const x = 770 + 958 * r;
    if (x > 1650 || x < 784) return;
    const phase = r * f * turn + i * 2.9;
    const dy = swing * sin(phase);
    const vy = .394 + swing * f * turn / 958 * cos(phase);
    const size = .76 + .54 * r + .21 * lane;
    c.save();
    c.globalAlpha = ease((x - 802) / 150);
    c.translate(x, 349 + .394 * (x - 800) + offset + dy);
    c.scale(size, size);
    for (let track = 0; track < 2; track++) {
      const line: number[] = [];
      for (let j = 0; j <= 32; j++) {
        const dx = -j * 2.6;
        line.push(dx, (swing * sin(phase + dx * size * f * turn / 958) - dy) / size + .394 * dx + track * 2);
      }
      path(line, grad(-84, 0, 0, 0, '#427ead00', '#37648d88'), .85);
    }
    oval(8, 3, 17, 1.7, '#102d5370', .29);
    oval(1, .6, 7, 1.2, '#18243f97', .29);
    c.save();
    c.rotate(Math.atan(vy * .87 - .07));
    for (const j of [-1, 1]) path([-12, j, 9, j, 11, j - 1.6], ink, 1.15);
    c.restore();
    const hip = -sin(phase) * 1.5 * 3.2 - 2;
    const shoulder = hip + 3;
    const head = hip + 5;
    for (const j of [-1, 1]) {
      const foot = j * 2.3;
      const hand = shoulder + 3 + j * 4;
      path([foot + 1, foot * .3, foot, foot * .3, 3 + j * 1.8, -4 + j, hip, -8], ink, 2.35);
      path([hand, -10, hand - 12, -1], '#14243e', .86);
      path([shoulder, -14, shoulder + j * 3, -11, hand, -10], ink, 2.05);
    }
    path([hip, -8, shoulder, -14], ink, 6.35);
    path([hip, -8.5, shoulder, -14], jacket, 5.4);
    path([hip - 1.8, -10, shoulder - 1.9, -15], '#d2ebff99', .95);
    oval(head, -17.5, 2.73, 2.88, ink);
    path([head + 1, -18, head + 2.6, -17.8], '#f4b474', .85);
    for (let j = 0; j < 20; j++) {
      const [u, v, w] = specks[j + i * 23]!;
      const life = mod(u + t * 25);
      oval(-life * 24, -life * (v * 7 + vy * 17) + w * 3, .35 + w * .7, .5, `rgba(250,254,255,${.66 * (1 - life)})`);
    }
    c.restore();
  }

  return (seconds: number) => {
    const t = mod(seconds / 10);
    c.setTransform(SCALE, 0, 0, SCALE, -LEFT * SCALE, 0);
    c.clearRect(LEFT, 0, 900, 1000);
    c.lineCap = c.lineJoin = 'round';
    for (let i = 0; i < runs.length; i++) ski(i, t);
    lift(t, mod(seconds * .2, 2));
  };
}

export function drive(canvas: HTMLCanvasElement) {
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  const draw = draws(canvas.getContext('2d')!);
  let frame = 0;
  let seconds = 0;
  let last = 0;
  let seen = false;
  const tick = (now: number) => {
    seconds = mod(seconds + Math.min(.1, (now - last) / 1000), 10);
    last = now;
    draw(seconds);
    frame = requestAnimationFrame(tick);
  };
  const play = () => {
    cancelAnimationFrame(frame);
    if (still.matches) draw(0);
    else if (seen) {
      last = performance.now();
      frame = requestAnimationFrame(tick);
    }
  };
  draw(0);
  new IntersectionObserver(([e]) => {
    seen = e!.isIntersecting;
    play();
  }).observe(canvas);
  still.addEventListener('change', play);
}
