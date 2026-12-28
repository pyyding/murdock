import type { Change, Edit } from '../api/types.ts';

type Of = Pick<Change, 'pr' | 'draft'> & { reviewers: Pick<Change['reviewers'][number], 'id' | 'name' | 'unasked'>[] };

export const waiting = (ch: Of) => (ch.pr ? ch.reviewers.filter((r) => r.unasked) : []);

export async function markReady(ch: Of, press: (edit: Edit) => Promise<unknown>) {
  if (ch.draft && !(await press({ type: 'draft', on: false }))) return;
  const waits = waiting(ch);
  if (waits.length) await press({ type: 'reviewers', add: waits.flatMap((r) => r.id ?? []), remove: [] });
}

export async function readyFromRow<C extends Of>(ch: C, may: (names: string) => Promise<boolean>, mark: (ch: C) => Promise<void>) {
  const names = waiting(ch).map((r) => r.name).join(', ');
  if (!names || (await may(names))) await mark(ch);
}
