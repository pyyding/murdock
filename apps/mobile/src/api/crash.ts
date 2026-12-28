import { disk, load, save } from '@/lib/disk';
import { store } from '@/lib/store';
import { fallen, type Fall } from '@/lib/fall';

export const crash = store<Fall | null>(null);
const KEY = 'crash';

export const loadCrash = () => crash.set(load<Fall | null>(KEY, null));

export function fell(error: unknown) {
  if (crash.get()) return;
  const now = fallen(error);
  crash.set(now);
  save(KEY, now);
}

export function settled() {
  crash.set(null);
  disk.remove(KEY);
}

type Handler = (error: unknown, fatal?: boolean) => void;
const system = (globalThis as { ErrorUtils?: { getGlobalHandler(): Handler; setGlobalHandler(h: Handler): void } }).ErrorUtils;

export function watchForCrashes() {
  const before = system?.getGlobalHandler();
  system?.setGlobalHandler((error, fatal) => {
    if (fatal) fell(error);
    before?.(error, fatal);
  });
}
