import { disk, load, save } from './disk';
import { store } from './store';

export const readUpTo = store<Record<string, string>>({});

const KEY = 'visits';
const MOST = 300;
const visits = new Map<string, string>();
export const before = store<Record<string, string | null>>({});

export function visited(change: string, head: string) {
  if (!(change in before.get())) before.set({ ...before.get(), [change]: visits.get(change) ?? null });
  if (visits.get(change) === head) return;
  visits.delete(change);
  visits.set(change, head);
  for (const old of [...visits.keys()].slice(0, -MOST)) visits.delete(old);
  save(KEY, [...visits]);
}

export function loadVisits() {
  for (const [change, head] of load<[string, string][]>(KEY, [])) visits.set(change, head);
}

export function clearVisits() {
  visits.clear();
  before.set({});
  disk.remove(KEY);
}
