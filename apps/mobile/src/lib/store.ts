import { useSyncExternalStore } from 'react';

export type Store<T> = { get(): T; set(next: T): void; useNow(): T };

export function store<T>(first: T): Store<T> {
  let now = first;
  const heard = new Set<() => void>();
  const listen = (f: () => void) => {
    heard.add(f);
    return () => void heard.delete(f);
  };
  const get = () => now;
  return {
    get,
    set(next) {
      now = next;
      heard.forEach((f) => f());
    },
    useNow: () => useSyncExternalStore(listen, get, get),
  };
}
