import { useSyncExternalStore } from 'react';
import { ago } from './names';

const heard = new Set<() => void>();
let ticks: ReturnType<typeof setInterval> | undefined;

function listen(f: () => void) {
  heard.add(f);
  ticks ??= setInterval(() => heard.forEach((h) => h()), 30_000);
  return () => {
    heard.delete(f);
    if (heard.size) return;
    clearInterval(ticks);
    ticks = undefined;
  };
}

/** An age that moves by itself, and draws only where its words change. */
export function useAgo(iso: string): string {
  const now = () => ago(iso);
  return useSyncExternalStore(listen, now, now);
}
