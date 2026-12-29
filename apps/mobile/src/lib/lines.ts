import type { At, FileView, HunkView, LineView, Thread } from '../api/types.ts';

export type DiffRow =
  | { type: 'hunk'; key: string; hunk: HunkView }
  | { type: 'line'; key: string; line: LineView; at: At }
  | { type: 'thread'; key: string; thread: Thread };

export function atOf(path: string, line: LineView): At {
  return line.side === 'removed'
    ? { path, new: null, old: line.old, start: null }
    : { path, new: line.new, old: line.side === 'same' ? line.old : null, start: null };
}

export function spanOf(file: FileView, a: LineView, b: LineView): { at: At; lines: LineView[] } | null {
  const hunk = file.hunks.find((h) => h.lines.includes(a) && h.lines.includes(b));
  if (!hunk) return null;
  const [from, to] = [hunk.lines.indexOf(a), hunk.lines.indexOf(b)].sort((x, y) => x - y);
  const last = hunk.lines[to];
  const side = last.side === 'removed' ? 'old' : 'new';
  const lines = hunk.lines.slice(from, to + 1).filter((l) => l[side] !== null);
  const start = lines[0][side];
  return { at: { ...atOf(file.path, last), start: lines.length > 1 ? start : null }, lines };
}

export function linesAt(file: FileView, at: At): { first: LineView; last: LineView } | null {
  const all = file.hunks.flatMap((h) => h.lines);
  const last = all.find((l) => sits(at, file.path, l));
  if (!last) return null;
  const side = at.new !== null ? 'new' : 'old';
  return { first: all.find((l) => at.start !== null && l[side] === at.start) ?? last, last };
}

export const textOf = (line: LineView) => line.runs.map((r) => r.t).join('');

export function namesIn(line: LineView): string[] {
  const not = ['keyword', 'string', 'comment', 'number', 'operator', 'punctuation'];
  const rank = (token?: string) => (token === 'function' || token === 'type' ? 0 : token === 'property' || token === 'constant' ? 1 : 2);
  // Of a line that is cut, the last name may be the start of a longer one.
  const runs = line.cut ? line.runs.map((r, n) => (n === line.runs.length - 1 ? { ...r, t: r.t.replace(/[\p{L}\p{N}_$]+$/u, '') } : r)) : line.runs;
  const found = runs
    .filter((r) => !not.includes(r.c ?? ''))
    .flatMap((r) => (r.t.match(/[\p{L}_$][\p{L}\p{N}_$]{2,}/gu) ?? []).map((name) => ({ name, rank: rank(r.c) })))
    .sort((a, b) => a.rank - b.rank);
  return [...new Set(found.map((f) => f.name))].slice(0, 4);
}

export function placeOf(at: At): string {
  const n = at.new ?? at.old;
  const lines = n === null ? '' : `:${at.start !== null && at.start !== n ? `${at.start}–${n}` : n}`;
  return `${at.new === null && n !== null ? 'Old ' : ''}${at.path}${lines}`;
}

export function around(file: FileView, span: { lines: LineView[] }): { line: LineView; on: boolean }[] {
  const { lines } = span;
  const hunk = file.hunks.find((h) => h.lines.includes(lines[0]))?.lines ?? lines;
  const [from, to] = [hunk.indexOf(lines[0]), hunk.indexOf(lines[lines.length - 1])];
  return hunk.slice(Math.max(0, from - 1), to + 2).map((line) => ({ line, on: lines.includes(line) })).filter((l) => l.on || textOf(l.line).trim());
}

export function sits(at: At | null, path: string, line: LineView): boolean {
  if (!at || at.path !== path) return false;
  if (at.new !== null) return line.side !== 'removed' && line.new === at.new;
  return at.old !== null && line.side === 'removed' && line.old === at.old;
}

export function rows(file: FileView, threads: Thread[]): { rows: DiffRow[]; loose: DiffRow[] } {
  const here = threads.filter((t) => t.at?.path === file.path);
  const placed = new Set<string>();
  const out: DiffRow[] = [];
  for (const hunk of file.hunks) {
    out.push({ type: 'hunk', key: `h${hunk.id}`, hunk });
    hunk.lines.forEach((line, n) => {
      out.push({ type: 'line', key: `${hunk.id}:${n}`, line, at: atOf(file.path, line) });
      for (const t of here) {
        const key = `t${t.id}`;
        if (!placed.has(key) && sits(t.at, file.path, line)) {
          placed.add(key);
          out.push({ type: 'thread', key, thread: t });
        }
      }
    });
  }
  const loose = here.map((thread): DiffRow => ({ type: 'thread', key: `t${thread.id}`, thread })).filter((r) => !placed.has(r.key));
  return { rows: out, loose };
}
