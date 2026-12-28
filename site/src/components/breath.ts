import { Attention } from './attention';

export function breathe(canvas: HTMLCanvasElement, button: HTMLAnchorElement, blink: () => void) {
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  const { width, height } = canvas;
  const frame = ctx.createImageData(width, height);
  let density = new Float32Array(width * height);
  let next = density.slice();
  for (let i = 0; i < frame.data.length; i += 4) {
    frame.data.set([218, 231, 240], i);
  }
  let end = 0;
  let nextBreath = 0;
  let last = 0;
  let duration = 0;
  let strength = 0;
  let phase = 0;
  let request = 0;
  let blinkAt = Infinity;
  let breathsUntilBlink = 2;
  let attention = new Attention();
  const hover = matchMedia('(hover: hover)');
  const afterPause = () => performance.now() + 5000 + Math.random() * 2000;

  const draw = (now: number) => {
    request = requestAnimationFrame(draw);
    if (now - last < 1000 / 40) return;
    const dt = Math.min((now - last) / 1000, .05);
    const previous = last;
    last = now;
    const watching = attention.watching(now);
    if (watching !== button.hasAttribute('data-watched')) {
      button.toggleAttribute('data-watched', watching);
      if (watching) {
        end = Math.min(end, now);
        nextBreath = blinkAt = Infinity;
      } else if (nextBreath === Infinity) {
        nextBreath = now + 1000;
      }
    }
    if (now >= nextBreath) {
      density.fill(0);
      next.fill(0);
      duration = 1.35 + Math.random() * .55;
      strength = .85 + Math.random() * .3;
      phase = Math.random() * Math.PI * 2;
      end = now + duration * 1000;
      nextBreath = now + (duration + 6.7 + Math.random() * 2.4) * 1000;
      if (--breathsUntilBlink === 0) {
        blinkAt = end + 700 + Math.random() * 600;
        breathsUntilBlink = Math.random() < .5 ? 3 : 4;
      }
    }
    if (now >= blinkAt) {
      blinkAt = Infinity;
      blink();
    }
    const fadeEnd = end + 4000;
    if (now >= fadeEnd) {
      if (previous < fadeEnd) ctx.clearRect(0, 0, width, height);
      return;
    }
    const fade = Math.max(0, (now - end - 1000) / 3000);
    const opacity = 1 - fade * fade * (3 - 2 * fade);
    const decay = 1 - .6 * Math.max(0, Math.min(1, (now - end) / 1500));
    const t = now / 1000;
    const progress = Math.max(0, 1 - (end - now) / (duration * 1000));
    const pressure = Math.exp(-3.8 * progress);
    const breadth = 54 + 20 * Math.sin(phase);
    if (progress < 1) {
      const flow = Math.sin(Math.PI * progress ** .48) ** 2.8;
      for (let y = 76; y < 106; y++) {
        const d = y - 90 - Math.sin(t * 4 + phase);
        density.fill(flow * .72 * Math.exp(-d * d / breadth), y * width + 1, y * width + 13);
      }
    }
    for (let x = 1; x < width - 1; x++) {
      const distance = Math.max(0, x - 12);
      const spread = 1 - Math.exp(-distance / 50);
      const speed = 23 + 175 * strength * Math.exp(-distance / 69) * Math.max(pressure, Math.min(1, distance / 65) * .44);
      const wave = x - 36 * t;
      const drift = (65 * pressure + 8) * Math.exp(-distance / 44) - 24 * spread;
      const expansion = Math.exp(-distance / 65) * (.5 + pressure);
      const mix = Math.min(.65, dt * (5 + 13 * spread));
      for (let y = 1; y < height - 1; y++) {
        const i = y * width + x;
        const curl = Math.sin(wave * .092 + y * .065 + phase) + .55 * Math.sin(wave * .21 - y * .16);
        const u = speed + spread * (14 * Math.sin(y * .14 + t * 2) + 6 * curl);
        const v = drift + Math.max(-35, Math.min(35, (y - 94) * 2.6)) * expansion
          + spread * (14 * curl + 6 * Math.cos(x * .2 + y * .23 - t * 5));
        const sx = Math.min(width - 1.01, Math.max(0, x - u * dt));
        const sy = Math.max(0, Math.min(height - 1.01, y - v * dt));
        const j = Math.floor(sy) * width + Math.floor(sx);
        const fx = sx % 1;
        const fy = sy % 1;
        const top = density[j]! * (1 - fx) + density[j + 1]! * fx;
        const bottom = density[j + width]! * (1 - fx) + density[j + width + 1]! * fx;
        let value = top * (1 - fy) + bottom * fy;
        if (sx > 3 && sx < width - 4 && sy > 3 && sy < height - 4) {
          const neighbors = density[j - 3]! + density[j + 3]! + density[j - 3 * width]! + density[j + 3 * width]!;
          value += mix * (neighbors / 4 - value);
        }
        value *= 1 - dt * (.36 + distance * .005) * decay;
        next[i] = value;
        frame.data[4 * i + 3] = 255 * opacity * value * Math.min(1, (distance / 44) ** 1.4, (width - x) / 45);
      }
    }
    [density, next] = [next, density];
    ctx.putImageData(frame, 0, 0);
  };

  function reset() {
    end = -Infinity;
    cancelAnimationFrame(request);
    ctx!.clearRect(0, 0, width, height);
    attention = new Attention();
    button.removeAttribute('data-watched');
    if (still.matches || document.hidden) return;
    if (hover.matches && button.matches(':hover')) attention.enter(performance.now());
    blinkAt = Infinity;
    nextBreath = performance.now() + 800 + Math.random() * 400;
    breathsUntilBlink = 2;
    request = requestAnimationFrame(draw);
  }
  button.addEventListener('pointerenter', (event) => {
    if (still.matches || !hover.matches || event.pointerType === 'touch') return;
    attention.enter(performance.now());
  });
  function lookAway(event: PointerEvent) {
    if (event.pointerType === 'touch') return;
    attention.leave(performance.now());
    if (button.hasAttribute('data-watched')) nextBreath = afterPause();
  }
  button.addEventListener('pointerleave', lookAway);
  button.addEventListener('pointercancel', lookAway);
  hover.addEventListener('change', reset);
  still.addEventListener('change', reset);
  document.addEventListener('visibilitychange', reset);
  reset();
}
