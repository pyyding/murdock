export function zoomed(from: number, scale: number, { least, most }: { least: number; most: number }): number {
  const to = Math.round(from * scale * 2) / 2;
  return Number.isFinite(to) ? Math.min(most, Math.max(least, to)) : from;
}
