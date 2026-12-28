import { disk, load, save } from './disk.ts';
import { store } from './store.ts';

export type Draft = { text: string; was?: string };

export const leaving = store<ReadonlySet<string>>(new Set());
export function setLeaving(where: string, on: boolean) {
  const next = new Set(leaving.get());
  if (on) next.add(where);
  else next.delete(where);
  leaving.set(next);
}

const KEY = 'drafts';
const drafts = new Map<string, Draft>();

export const placed = (about: string, ...at: (string | number | null | undefined)[]) => `${about}\n${JSON.stringify(at)}`;

export const draft = (where: string): Draft | null => drafts.get(where) ?? null;

export function keepDraft(where: string, text: string, was?: string) {
  drafts.delete(where);
  if (text.trim()) drafts.set(where, { text, was });
  save(KEY, [...drafts]);
}

export const summaryOf = (about: string) => placed(about, 'answer');

const begun = (about: string) =>
  [...drafts].filter(([w, d]) => w.startsWith(`${about}\n`) && w !== summaryOf(about) && !leaving.get().has(w) && d.was === undefined);

export const unsent = (about: string) => begun(about).length;

export function elsewhere(where: string): { where: string; text: string } | null {
  const last = begun(where.split('\n')[0]).filter(([w]) => w !== where).at(-1);
  return last ? { where: last[0], text: last[1].text } : null;
}

export function loadDrafts() {
  for (const [w, d] of load<[string, Draft][]>(KEY, [])) drafts.set(w, d);
}

export function clearDrafts() {
  drafts.clear();
  disk.remove(KEY);
}
