import type { RepoNote } from '../api/types.ts';
import { repoName } from './names.ts';

export type Pick = { repo: string } | { connection: string } | null;

type Row = { repo: string };
type Repo = { repo: string; connection: string | null };
const accountOf = (r: Repo) => r.connection ?? '';
export const accountName = (connection: string) => connection || 'Local';

export function accounts(repos: Repo[]): { connection: string; repos: string[] }[] {
  const out: { connection: string; repos: string[] }[] = [];
  for (const r of repos) {
    const at = out.find((a) => a.connection === accountOf(r));
    if (at) at.repos.push(r.repo);
    else out.push({ connection: accountOf(r), repos: [r.repo] });
  }
  return out;
}

export function standing(pick: Pick, repos: Repo[]): Pick {
  if (!pick) return null;
  return repos.some((r) => ('repo' in pick ? r.repo === pick.repo : accountOf(r) === pick.connection)) ? pick : null;
}

export const pickName = (pick: Pick) => (!pick ? 'All repositories' : 'repo' in pick ? repoName(pick.repo) : accountName(pick.connection));

export function within(pick: Pick, repos: Repo[]): (repo: string) => boolean {
  if (!pick) return () => true;
  if ('repo' in pick) return (repo) => repo === pick.repo;
  const of = new Set(repos.filter((r) => accountOf(r) === pick.connection).map((r) => r.repo));
  return (repo) => of.has(repo);
}

export function picked<T extends { repos: RepoNote[]; review: Row[]; mine: Row[]; offers: Row[] }>(all: T, pick: Pick): T {
  const is = within(pick, all.repos);
  const only = <R extends Row>(rows: R[]) => rows.filter((r) => is(r.repo));
  return { ...all, repos: only(all.repos), review: only(all.review), mine: only(all.mine), offers: only(all.offers) };
}
