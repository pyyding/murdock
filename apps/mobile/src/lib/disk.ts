import AsyncStorage from '@react-native-async-storage/async-storage';
import { parsed, type Disk } from './kept.ts';

const now = new Map<string, string>();
// Every key the phone has, also of a value that could not be read, and those whose newest value it did not take.
const names = new Set<string>();
const untaken = new Set<string>();

/** All of it is in memory once `ready`. A write is handed to the phone before `set` returns. */
export const disk: Disk = {
  get: (key) => now.get(key) ?? null,
  set(key, value) {
    if (now.get(key) === value && !untaken.has(key)) return;
    now.set(key, value);
    names.add(key);
    untaken.delete(key);
    AsyncStorage.setItem(key, value).catch(() => now.get(key) === value && untaken.add(key));
  },
  remove(key) {
    now.delete(key);
    names.delete(key);
    untaken.delete(key);
    AsyncStorage.removeItem(key).catch(() => {});
  },
  keys: () => [...names],
};

// One value that cannot be read fails all it was asked with, and a draft that looks missing is written over.
async function fill(keys: readonly string[]): Promise<void> {
  try {
    for (const [key, value] of await AsyncStorage.multiGet(keys)) if (value !== null && !now.has(key)) now.set(key, value);
  } catch {
    if (keys.length > 1) await Promise.all(keys.map((key) => fill([key])));
  }
}

export const ready = AsyncStorage.getAllKeys().then((keys) => {
  for (const key of keys) names.add(key);
  return fill(keys);
}).catch(() => {});

export const load = <T>(key: string, none: T): T => parsed(disk.get(key), none);

export const save = (key: string, value: unknown) => disk.set(key, JSON.stringify(value));
