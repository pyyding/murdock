import type { FileRow, KindRow } from '../api/types.ts';

export const standingKinds = (kinds: KindRow[], picked: string[]): string[] => picked.filter((k) => kinds.some((x) => x.kind === k));

export function shownKinds(kinds: KindRow[], picked: string[]): KindRow[] {
  const is = standingKinds(kinds, picked);
  return is.length ? kinds.filter((k) => is.includes(k.kind)) : kinds;
}

export function walk(files: FileRow[], kinds: KindRow[], picked: string[], path: string): FileRow[] {
  const is = standingKinds(kinds, picked);
  const some = files.filter((f) => !is.length || is.includes(f.kind));
  return some.some((f) => f.path === path) ? some : files;
}

export function turn(kinds: KindRow[], picked: string[], kind: string): string[] {
  const is = standingKinds(kinds, picked);
  const next = is.includes(kind) ? is.filter((k) => k !== kind) : [...is, kind];
  return next.length === kinds.length ? [] : next;
}
