import { useCallback } from 'react';
import { Alert } from 'react-native';
import { without } from '@/lib/stacks';
import { about, type Target } from '@/lib/target';
import { useWriteHere } from './here';
import { useHome } from './home';
import { amend, touched } from './read';
import type { Change, Home, VerdictKind } from './types';

export function answered(repo: string, pr: number, verdict: VerdictKind | null) {
  amend<Change>(about('change', { repo, pr: String(pr) }), (ch) => ({ ...ch, verdict, reviewers: ch.reviewers.map((r) => (r.is_me ? { ...r, verdict } : r)) }));
  amend<Home>('/v1/home', (h) => ({ ...h, review: h.review.map((r) => (r.repo === repo && r.pr === pr ? { ...r, verdict, waiting: verdict === null && !r.draft } : r)) }));
}

export function merged(repo: string, branch: string, pr: number | null) {
  for (const t of [{ repo, branch }, ...(pr ? [{ repo, pr: String(pr) }] : [])])
    amend<Change>(about('change', t), (ch) => (pr && ch.pr !== pr ? ch : { ...ch, state: 'merged', says: null, op: null, more: [], gates: [] }));
  amend<Home>('/v1/home', (h) => ({ ...h, review: h.review.filter((r) => !(r.repo === repo && r.pr === pr)), mine: without(h.mine, repo, branch, pr) }));
}

export const mayAnswer = (ch: Change, canAct: boolean) =>
  canAct && !ch.mine && ch.state === 'open' && (ch.can.approve || ch.can.request_changes);

const tookBack = ({ repo, pr }: { repo: string; pr: number }, done: boolean) => {
  if (done) answered(repo, pr, null);
  touched(['/v1/home'], [about('change', { repo, pr: String(pr) })]);
};

export function useWithdraw() {
  const { press } = useWriteHere('/v1/verdict', tookBack);
  return useCallback((t: Target, verdict: VerdictKind) => {
    const says = verdict === 'approved' ? 'Withdraw approval' : 'Withdraw request';
    Alert.alert(`${says}?`, 'It waits for your review again.', [
      { text: 'Cancel', style: 'cancel' },
      { text: says, style: 'destructive', onPress: () => void press({ repo: t.repo, pr: Number(t.pr), verdict: null, head: null, body: null, held: null }) },
    ]);
  }, [press]);
}

export function useNext(ch: Change | null | undefined) {
  const rows = (useHome().data?.review ?? []).filter((r) => r.waiting && !(r.repo === ch?.repo && r.pr === ch.pr));
  return rows.length ? { params: { repo: rows[0].repo, pr: String(rows[0].pr) } } : null;
}
