import { useFocusEffect } from 'expo-router';
import { useCallback } from 'react';
import { AppState } from 'react-native';
import { disk } from '../lib/disk';
import { keeper } from '../lib/kept';
import { store, type Store } from '../lib/store';
import { machine } from './machine';
import type { Machine } from './machines';
import { ask, fit, Refused } from './wire';

export type Reading<T> = { data: T | null; at: number | null; error: Error | null; loading: boolean };

const EMPTY: Reading<any> = { data: null, at: null, error: null, loading: false };
const onDisk = keeper(disk, 80);
const STALE = 15_000;
const SOON = 3_000;
const SOON_FOR = 60_000;

// A page may come through the computer's browser, which has a minute to answer.
const patience = (path: string) => (path.startsWith('/v1/artifact') ? 90_000 : undefined);

const readings = new Map<string, Store<Reading<any>>>();
const asking = new Map<string, { run: Promise<void>; of: Machine }>();

const keyOf = (of: Machine | null, path: string) => `${of?.id ?? ''}:${path}`;
const here = (path: string) => keyOf(machine.get(), path);

// What is shown exactly as it is kept. One that was amended here is another object, and the next answer takes its place.
const asKept = new WeakSet<object>();
const remember = (data: unknown) => void (typeof data === 'object' && data && asKept.add(data));

function fromDisk(key: string, path: string): Reading<any> {
  const kept = onDisk.get(key);
  if (!kept) return EMPTY;
  try {
    const data = fit(path, kept.data);
    remember(data);
    return { ...EMPTY, at: kept.at, data };
  } catch {
    return EMPTY;
  }
}

function reading(of: Machine | null, path: string): Store<Reading<any>> {
  const key = keyOf(of, path);
  let r = readings.get(key);
  if (!r) readings.set(key, (r = store(fromDisk(key, path))));
  return r;
}

// Of an artifact's page, which may be 8 MB and is of use only beside its change.
const MOST_KEPT = 1_000_000;

function keep(key: string, path: string, said: string, at: number): boolean {
  if (!path.startsWith('/v1/artifact') || said.length <= MOST_KEPT) return onDisk.keep(key, said, at);
  onDisk.drop((page) => page === key);
  return false;
}

export function refresh(path: string, how: { fresh?: boolean; anew?: boolean } = {}): Promise<void> {
  const m = machine.get();
  if (!m) return Promise.resolve();
  const key = keyOf(m, path);
  const going = asking.get(key);
  if (going && going.of === m && !how.fresh && !how.anew) return going.run;
  const at = reading(m, path);
  at.set({ ...at.get(), loading: true });
  const asked = `${path}${how.fresh ? `${path.includes('?') ? '&' : '?'}fresh=1` : ''}`;
  const current = () => asking.get(key)?.run === run;
  let said = '';
  const run: Promise<void> = ask<unknown>(fetch, m, asked, undefined, patience(path), (text) => (said = text))
    .then((data) => {
      if (!current()) return;
      const now = Date.now();
      const was = at.get().data;
      const same = keep(key, path, said, now) && asKept.has(was);
      if (!same) remember(data);
      // The same object, so nothing is drawn again.
      at.set({ data: same ? was : data, at: now, error: null, loading: false });
    })
    .catch((error: Error) => {
      if (current()) at.set({ ...at.get(), error, loading: false });
    })
    .finally(() => {
      if (asking.get(key)?.run === run) asking.delete(key);
    });
  asking.set(key, { run, of: m });
  return run;
}

let ahead = Promise.resolve();
export function readAhead(pages: { path: string; changed: string }[]) {
  const m = machine.get();
  ahead = ahead.then(async () => {
    for (const { path, changed } of pages) {
      if (!m || machine.get() !== m || AppState.currentState !== 'active') return;
      const { at } = reading(m, path).get();
      if (at !== null && at >= Date.parse(changed)) continue;
      await refresh(path);
      if (reading(m, path).get().error) return;
    }
  });
}

const EVERY = [['/v1/change', 30_000], ['/v1/home', 60_000], ['/v1/build', 30_000]] as const;
const every = (path: string) => EVERY.find(([p]) => path.split('?')[0] === p)?.[1];

export function useRead<T>(path: string | null): Reading<T> & { reload: (fresh?: boolean) => Promise<void> } {
  const paired = machine.useNow();
  const at = reading(paired, path ?? '').useNow() as Reading<T>;

  useFocusEffect(
    useCallback(() => {
      if (!path || !paired) return;
      const look = () => {
        const now = reading(paired, path).get();
        if (now.error || now.at === null || Date.now() - now.at > STALE) refresh(path);
      };
      let from = Date.now();
      look();
      const sub = AppState.addEventListener('change', (s) => {
        if (s !== 'active') return;
        from = Date.now();
        look();
      });
      const again = every(path);
      const timer = again ? setInterval(() => AppState.currentState === 'active' && look(), again) : undefined;
      // The network, or the way to the computer, may be back in a moment: no waiting for the next turn.
      const soon = setInterval(() => {
        const now = reading(paired, path).get();
        const away = now.error?.name === 'Unreachable' && !now.loading;
        if (away && AppState.currentState === 'active' && Date.now() - from < SOON_FOR) refresh(path);
      }, SOON);
      return () => {
        sub.remove();
        clearInterval(timer);
        clearInterval(soon);
      };
    }, [path, paired]),
  );

  const reload = useCallback(
    (fresh?: boolean) => (path ? refresh(path, { fresh }) : Promise.resolve()),
    [path],
  );
  return { ...at, reload };
}

export async function readNow<T>(path: string): Promise<T> {
  const key = here(path);
  await refresh(path);
  // One that was replaced by a newer read ends with nothing.
  for (let newer = asking.get(key); newer; newer = asking.get(key)) await newer.run;
  const { data, error } = readings.get(key)?.get() ?? EMPTY;
  if (error || data === null) throw error ?? new Error('It could not be read');
  return data;
}

export function amend<T>(path: string, change: (now: T) => T) {
  const r = readings.get(here(path));
  if (r && r.get().data !== null) r.set({ ...r.get(), data: change(r.get().data) });
}

// The daemon knows what its own writes made old. `fresh` is for what somebody else did.
export function touched(now: string[], ifRead: string[] = [], fresh = false) {
  for (const [, r] of readings) if (r.get().at !== null) r.set({ ...r.get(), at: r.get().at! - STALE });
  const again = ifRead.filter((p) => readings.get(here(p))?.get().data);
  return Promise.all([...now, ...again].map((p) => refresh(p, { fresh: fresh && p === '/v1/home', anew: true })));
}

export function clearReads(id: string) {
  const its = (key: string) => key.startsWith(`${id}:`);
  for (const [key, r] of readings) if (its(key)) r.set(EMPTY);
  for (const key of asking.keys()) if (its(key)) asking.delete(key);
  onDisk.drop(its);
}

export const gone = (e: Error | null) => e instanceof Refused && e.unpaired;
