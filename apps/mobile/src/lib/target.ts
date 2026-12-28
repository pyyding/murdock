import { query } from '../api/wire.ts';

export type Target = { repo: string; pr?: string; branch?: string; commit?: string };

export function targetOf(params: Record<string, string | string[] | undefined>): Target {
  const one = (v: string | string[] | undefined) => (Array.isArray(v) ? v[0] : v) || undefined;
  const commit = one(params.commit);
  const pr = commit ? undefined : one(params.pr);
  return { repo: one(params.repo) ?? '', commit, pr, branch: commit || pr ? undefined : one(params.branch) };
}

export function about(route: string, t: Target, more: Record<string, string | undefined> = {}): string {
  return `/v1/${route}${query({ repo: t.repo, pr: t.pr, branch: t.branch, commit: t.commit, ...more })}`;
}

export const changeOf = (repo: string, { pr, branch }: { pr?: number | string | null; branch: string }) =>
  ({ pathname: '/change' as const, params: pr ? { repo, pr } : { repo, branch } });

export const paramsOf = (t: Target) => JSON.parse(JSON.stringify(t)) as Record<string, string>;
