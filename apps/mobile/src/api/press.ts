import { Unreachable } from './wire.ts';

export type Press<B> = { key: string; body: B };

const SAME = 30 * 60_000;
export const stillUnheard = (at: number, now: number) => now - at < SAME;

const adds = (path: string) => path === '/v1/comment' || path === '/v1/review/add' || path === '/v1/artifact/add';

export function settles(answered: { path: string; body: any }, old: { path: string; body: any }): boolean {
  if (adds(answered.path) || adds(old.path) || answered.body.repo !== old.body.repo) return false;
  const words = old.path === '/v1/verdict' && (old.body.body || old.body.held);
  return !words || (answered.path === old.path && answered.body.pr === old.body.pr);
}

export const chosen = (body: object) => JSON.stringify({ ...body, held: undefined });

export function press<B extends object>(body: B, newKey: () => string, unheard: Press<B> | null): Press<B> {
  if (unheard && chosen(unheard.body) === chosen(body)) return unheard;
  return { key: newKey(), body };
}

export async function send<B, T>(
  p: Press<B>,
  post: (body: B & { key: string }) => Promise<T>,
  wait: (ms: number) => Promise<void>,
): Promise<T> {
  for (let n = 1; ; n++) {
    try {
      return await post({ ...p.body, key: p.key });
    } catch (e) {
      if (!(e instanceof Unreachable) || n >= 3) throw e;
      await wait(700 * n);
    }
  }
}
