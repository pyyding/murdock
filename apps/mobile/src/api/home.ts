import { useEffect, useMemo } from 'react';
import { load, save } from '@/lib/disk';
import { picked, standing, type Pick } from '@/lib/pick';
import { store } from '@/lib/store';
import { machine } from './machine';
import { useRead } from './read';
import type { Home } from './types';

const picks = store<Record<string, Pick>>({});
const KEY = 'picks';

export const loadPicks = () => picks.set(load(KEY, {}));

export function setPick(pick: Pick) {
  const id = machine.get()?.id;
  if (!id) return;
  picks.set({ ...picks.get(), [id]: pick });
  save(KEY, picks.get());
}

export function useHome() {
  const read = useRead<Home>('/v1/home');
  const id = machine.useNow()?.id ?? '';
  const kept = picks.useNow()[id] ?? null;
  const all = read.data;
  const pick = all ? standing(kept, all.repos) : kept;
  const lost = !!all && !read.error && !read.loading && kept !== null && pick === null;
  useEffect(() => {
    if (lost) setPick(null);
  }, [lost]);
  const late = !!all?.repos.some((r) => r.late);
  const { at, reload } = read;
  useEffect(() => {
    if (!late) return;
    const soon = setTimeout(() => reload(), 2000);
    return () => clearTimeout(soon);
  }, [late, at, reload]);
  const data = useMemo(() => all && picked(all, pick), [all, pick]);
  return { ...read, late, data, all, pick };
}
