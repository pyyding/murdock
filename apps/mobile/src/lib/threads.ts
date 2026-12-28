import type { Change, CommentRow, Thread } from '../api/types.ts';
import { count } from './names.ts';

type Said = Pick<Change, 'threads' | 'files'>;
export type Held = { comment: CommentRow; at: Thread['at']; lost: boolean; to: string | null };

export const isOpen = (t: Thread) => t.at !== null && !t.resolved && !!t.comments.length && !t.comments[0].pending;

const announces = (t: Thread) => t.at === null && t.comments.length === 1 && t.comments[0].artifact;

export const openThreads = (ch: Pick<Change, 'threads'>) => ch.threads.filter(isOpen).length;

export function threadsSay(ch: Pick<Change, 'threads'>): { says: string; link: string | null; waits: boolean } | null {
  const all = ch.threads.filter((t) => t.comments.some((k) => !k.pending));
  const said = all.filter((t) => !announces(t));
  if (!said.length) return all.length ? { says: 'None open', link: null, waits: false } : null;
  const open = openThreads(ch);
  if (open) return { says: `${open} open`, link: count(open, 'open thread'), waits: true };
  const left = said.filter((t) => !t.resolved).length;
  if (!left) return { says: 'All resolved', link: null, waits: false };
  return { says: String(said.length), link: count(left, 'thread'), waits: false };
}

// A held comment's id is its number in the review, so it passes to another once one before it goes. Its place and words stay.
export const heldKey = (at: Thread['at'], body: string) => JSON.stringify([at, body]);
export const held = (ch: Pick<Change, 'threads'>, key: string) =>
  ch.threads.flatMap((t) => t.comments.filter((k) => k.pending && heldKey(t.at, k.body) === key))[0] ?? null;

export const heldCount = (ch: Pick<Change, 'threads'>) => ch.threads.reduce((n, t) => n + t.comments.filter((k) => k.pending).length, 0);

export function inOrder(ch: Said): Thread[] {
  const file = new Map(ch.files.map((f, n) => [f.path, n]));
  const key = (t: Thread): [number, number] =>
    t.at ? [file.get(t.at.path) ?? file.size, t.at.new ?? t.at.old ?? 0] : [announces(t) ? file.size + 1 : -1, 0];
  return ch.threads
    .map((t, n) => ({ t, n, k: key(t) }))
    .sort((a, b) => a.k[0] - b.k[0] || a.k[1] - b.k[1] || a.n - b.n)
    .map(({ t }) => t);
}

export const heldOf = (ch: Said): Held[] =>
  inOrder(ch).flatMap((t) =>
    t.comments.filter((k) => k.pending).map((comment) => ({ comment, at: t.at, lost: t.outdated && comment === t.comments[0], to: t.comments[0].pending ? null : t.comments[0].author })),
  );
