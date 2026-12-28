import { applyD1Migrations, type D1Migration } from 'cloudflare:test';
import { env, exports } from 'cloudflare:workers';
import { beforeAll, beforeEach } from 'vitest';
import worker from '../worker';
import type { Env } from '../worker/env';

type Limit = 'REPORT_LIMIT' | 'LOGIN_LIMIT';
export const bound = env as Env & {
  MIGRATIONS: D1Migration[];
  LIMITS: Record<Limit, { limit: number; period: number }>;
};
export const SITE = 'https://site.test';

const startOnce = async () => {
  await applyD1Migrations(bound.DB, bound.MIGRATIONS);
  await report('feedback', feedback());
  await bound.LOGIN_LIMIT.limit({ key: 'startup' });
};

export const freshDatabase = () => {
  beforeAll(startOnce, 30_000);
  beforeEach(async () => {
    await bound.DB.prepare('DELETE FROM reports').run();
  });
};

// Miniflare counts in a separate isolate. Changing Date.now here cannot freeze its minute.
export function limitClock(name: Limit) {
  const { limit, period } = bound.LIMITS[name];
  const counts = new Map<string, number>();
  let seconds = 0;
  const limiter: RateLimit = {
    async limit({ key, delta = 1 }) {
      const bucket = Math.floor(seconds / period) + ':' + key;
      const used = counts.get(bucket) ?? 0;
      if (used >= limit) return { success: false };
      counts.set(bucket, used + delta);
      return { success: true };
    },
  };
  return {
    bindings: { ...bound, [name]: limiter },
    advance(by: number) { seconds += by; },
  };
}

let hosts = 0;
export const newAddress = () => `10.0.${(hosts += 1) >> 8}.${hosts & 255}`;

export const ask = (path: string, init: RequestInit = {}, from = newAddress(), bindings?: Env): Promise<Response> => {
  const headers = new Headers(init.headers);
  headers.set('CF-Connecting-IP', from);
  if (bindings) return worker.fetch(new Request(SITE + path, { ...init, headers }) as Request<unknown, IncomingRequestCfProperties>, bindings);
  return (exports as unknown as { default: Fetcher }).default.fetch(`${SITE}${path}`, { redirect: 'manual', ...init, headers });
};

const common = () => ({
  id: crypto.randomUUID(),
  at: '2026-12-14T09:30:00+02:00',
  version: '0.1.0',
  commit: 'c31260c1',
  platform: 'linux',
  os: '7.2',
  arch: 'x86_64',
});
export const feedback = (more: object = {}) => ({ ...common(), message: 'The list is quick.', ...more });

const BACKTRACE = `   0: std::panicking::begin_panic_handler
             at /rustc/abc/library/std/src/panicking.rs:697:5
   1: core::panicking::panic_fmt
   2: murdock::list::row::h0123456789abcdef
             at ./crates/desktop/src/list.rs:42:9
   3: murdock::list::render
   4: main`;
export const crash = (more: object = {}) => ({
  ...common(),
  message: 'index out of bounds: the len is 3 but the index is 7',
  thread: 'main',
  backtrace: BACKTRACE,
  ...more,
});

export const report = (kind: 'feedback' | 'crash', body: unknown, { key = 'a-key-for-tests', from, bindings }: { key?: string; from?: string; bindings?: Env } = {}) =>
  ask(
    `/api/v1/${kind}`,
    { method: 'POST', body: typeof body === 'string' ? body : JSON.stringify(body), headers: { Authorization: `Bearer ${key}` } },
    from,
    bindings,
  );

export const count = async () => bound.DB.prepare('SELECT count(*) AS n FROM reports').first<number>('n');
