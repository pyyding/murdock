import type { Change, Home, MineRow, ReviewRow } from '../api/types';

export function related(home: Home | null, ch: Pick<Change, 'repo' | 'keys'>): (MineRow | ReviewRow)[] {
  if (!home) return [];
  return [...home.mine, ...home.review].filter((r) => r.repo !== ch.repo && r.keys.some((k) => ch.keys.includes(k)));
}
