import type { MineRow } from '../api/types.ts';

export type Stack = { repo: string; rows: MineRow[] };

export function stacks(rows: MineRow[]): Stack[] {
  const out: Stack[] = [];
  for (const r of rows) {
    const last = out[out.length - 1];
    if (r.depth > 0 && last?.repo === r.repo) last.rows.push(r);
    else out.push({ repo: r.repo, rows: [r] });
  }
  const at = new Map(out.map((s) => [s, asRow(s).updated]));
  return out.sort((a, b) => at.get(b)!.localeCompare(at.get(a)!));
}

export function mineLists(mine: MineRow[], offers: MineRow[], branches: boolean) {
  const groups = stacks(mine);
  return {
    offers: branches ? offers : [],
    ready: groups.filter(isReady),
    moving: groups.filter((g) => !isReady(g)),
  };
}

export function without(rows: MineRow[], repo: string, branch: string, pr: number | null): MineRow[] {
  const at = rows.findIndex((r) => r.repo === repo && r.branch === branch && (!pr || r.pr === pr));
  if (at < 0) return rows;
  const on = rows.slice(at + 1);
  const end = on.findIndex((r) => r.depth <= rows[at].depth || r.repo !== repo);
  return [...rows.slice(0, at), ...on.map((r, n) => (end < 0 || n < end ? { ...r, depth: r.depth - 1 } : r))];
}

export function isReady(g: Stack) {
  const { next } = asRow(g);
  return next.op?.op === 'merge' && !next.asked_for_changes;
}

export function nextReady(rows: MineRow[], merged: { repo: string; branch: string }) {
  for (const g of stacks(rows).filter(isReady)) {
    const { next } = asRow(g);
    if (next.pr !== null && !(next.repo === merged.repo && next.branch === merged.branch)) return next;
  }
  return null;
}

export function approvedOf(rows: Pick<MineRow, 'approved'>[]): [number, number] {
  const live = rows.filter((r) => r.approved !== null);
  return [live.filter((r) => r.approved).length, live.length];
}

export function asRow({ rows }: Stack) {
  const next = rows.find((r) => r.op) ?? rows.find((r) => r.asked_for_changes) ?? rows[0];
  const to = rows.filter((r) => r.asked_for_changes);
  const [n, of] = approvedOf(rows);
  const given = rows.filter((r) => r.approvals).map((r) => r.approvals);
  const whose = to.length === 1 && to[0] === next ? '' : to.length > 2 ? `${to.length} PRs` : to.map((r) => `#${r.pr}`).join(', ');
  return {
    next,
    asked: to.length ? (whose ? `${whose} changes requested` : 'Changes requested') : undefined,
    approvals: n === of && given.length ? Math.min(...given) : 0,
    part: n && n < of ? `${n} of ${of} approved` : undefined,
    size: rows.length > 1 ? `${rows.length} ${rows.every((r) => r.pr !== null) ? 'PRs' : 'branches'}` : undefined,
    updated: rows.reduce((at, r) => (r.updated > at ? r.updated : at), ''),
  };
}
