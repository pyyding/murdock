import { createScheduledController } from 'cloudflare:test';
import { describe, expect, it } from 'vitest';
import worker from '../worker';
import { DAILY_CAP, KEPT_DAYS } from '../worker/reports';
import { ask, bound, count, crash, feedback, freshDatabase, limitClock, report } from './help';

freshDatabase();
const KIB = 1024;
const DAY = 86_400_000;

const fill = (n: number, age = 0) =>
  bound.DB.prepare(
    `WITH RECURSIVE i(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM i WHERE x < ?1)
     INSERT INTO reports (id, kind, received_at, at, version, commit_sha, platform, os, arch, message)
     SELECT 'filler-' || ?2 || '-' || x, 'feedback', ?2, '', '', '', 'linux', '', '', '' FROM i`,
  )
    .bind(n, Date.now() - age)
    .run();

describe('a report that is right', () => {
  it('is stored, and answered with its id', async () => {
    const sent = feedback({ email: 'someone@example.com', log: 'INFO started' });
    const answer = await report('feedback', sent);
    expect(answer.status).toBe(202);
    expect(await answer.json()).toEqual({ id: sent.id });
    const row = await bound.DB.prepare('SELECT * FROM reports').first();
    expect(row).toMatchObject({ id: sent.id, kind: 'feedback', status: 'new', commit_sha: 'c31260c1', email: 'someone@example.com', log: 'INFO started', fingerprint: null });
  });

  it('is stored once however often it is sent', async () => {
    const sent = crash();
    for (let i = 0; i < 3; i += 1) expect((await report('crash', sent)).status).toBe(202);
    expect(await count()).toBe(1);
  });

  it('may leave out what is optional, as null or as nothing', async () => {
    expect((await report('feedback', feedback({ email: null, log: null }))).status).toBe(202);
    expect((await report('feedback', feedback({ email: '' }))).status).toBe(202);
  });

  it('is stored without NUL characters or lone surrogates, which the database cannot keep', async () => {
    const sent = feedback({ message: 'a\0b\uD800c' });
    expect((await report('feedback', sent)).status).toBe(202);
    const row = await bound.DB.prepare('SELECT message FROM reports').first();
    expect(row).toEqual({ message: 'ab\uFFFDc' });
  });

  it('may have fields this site does not know yet', async () => {
    expect((await report('feedback', feedback({ theme: 'dark' }))).status).toBe(202);
  });

  it('is taken at the very edge of each limit, counted in characters and in bytes', async () => {
    expect((await report('feedback', feedback({ message: '🐕'.repeat(8000) }))).status).toBe(202);
    expect((await report('crash', crash({ message: 'a'.repeat(2000), backtrace: 'b'.repeat(64 * KIB), log: 'é'.repeat(32 * KIB) }))).status).toBe(202);
  });
});

describe('a report that is wrong', () => {
  const wrong: [string, 'feedback' | 'crash', unknown, RegExp][] = [
    ['not JSON', 'feedback', '{', /not JSON/],
    ['a list', 'feedback', '[]', /JSON object/],
    ['null', 'feedback', 'null', /JSON object/],
    ['no id', 'feedback', feedback({ id: undefined }), /"id" is missing/],
    ['an id that is not a UUID', 'feedback', feedback({ id: '1 OR 1=1' }), /UUID/],
    ['no message', 'feedback', feedback({ message: undefined }), /"message" is missing/],
    ['a message of spaces', 'feedback', feedback({ message: ' \n ' }), /empty/],
    ['a message that is too long', 'feedback', feedback({ message: 'a'.repeat(8001) }), /8000 characters/],
    ['a crash message that is too long', 'crash', crash({ message: 'a'.repeat(2001) }), /2000 characters/],
    ['a backtrace that is too large', 'crash', crash({ backtrace: 'é'.repeat(32 * KIB + 1) }), /64 KiB/],
    ['a log that is too large', 'feedback', feedback({ log: 'a'.repeat(64 * KIB + 1) }), /64 KiB/],
    ['a crash with no backtrace', 'crash', feedback({ thread: 'main' }), /"backtrace" is missing/],
    ['a number for a string', 'feedback', feedback({ version: 1 }), /must be a string/],
    ['a platform there is none of', 'feedback', feedback({ platform: 'windows' }), /"platform"/],
    ['a time that is not one', 'feedback', feedback({ at: 'yesterday' }), /"at"/],
    ['an email that is not one', 'feedback', feedback({ email: 'a@b@c.com' }), /email/],
    ['an email with a header in it', 'feedback', feedback({ email: 'a@b.com\nBcc: all@x.com' }), /email/],
  ];
  it.each(wrong)('%s is refused in words', async (_, kind, body, words) => {
    const answer = await report(kind, body);
    expect(answer.status).toBe(400);
    expect((await answer.json<{ error: string }>()).error).toMatch(words);
    expect(await count()).toBe(0);
  });

  it('over 200 KiB is refused, with or without a length', async () => {
    const body = JSON.stringify(feedback({ extra: 'a'.repeat(200 * KIB) }));
    expect((await report('feedback', body)).status).toBe(413);
    const stream = new Blob([body]).stream();
    const answer = await ask('/api/v1/feedback', { method: 'POST', body: stream, headers: { Authorization: 'Bearer a-key-for-tests' } });
    expect(answer.status).toBe(413);
  });

  it('with no key, a wrong one or half of one is refused', async () => {
    for (const key of ['', 'wrong', 'a-key-for', 'a-key-for-tests-']) expect((await report('feedback', feedback(), { key })).status).toBe(401);
    expect((await ask('/api/v1/feedback', { method: 'POST', body: '{}' })).status).toBe(401);
    expect(await count()).toBe(0);
  });

  it('sent in another way or elsewhere is refused', async () => {
    expect((await ask('/api/v1/feedback')).status).toBe(405);
    expect((await ask('/api/v2/feedback', { method: 'POST' })).status).toBe(404);
  });
});

describe('too many reports', () => {
  it('from one address wait a minute, and others do not', async () => {
    const clock = limitClock('REPORT_LIMIT');
    const send = (from = '10.9.9.9') => report('feedback', feedback(), { from, bindings: clock.bindings });
    for (let i = 0; i < 10; i += 1) expect((await send()).status).toBe(202);
    clock.advance(59);
    const refused = await send();
    expect(refused.status).toBe(429);
    expect(refused.headers.get('Retry-After')).toBe('60');
    expect((await send('10.9.9.8')).status).toBe(202);
    clock.advance(1);
    expect((await send()).status).toBe(202);
  });

  it('from everyone together stop at the daily cap, but one already here is still acknowledged', async () => {
    const early = feedback();
    await report('feedback', early);
    await fill(DAILY_CAP - 2);
    expect((await report('feedback', feedback())).status).toBe(202);
    const late = await report('feedback', feedback());
    expect(late.status).toBe(429);
    expect(late.headers.get('Retry-After')).toBeTruthy();
    expect((await report('feedback', early)).status).toBe(202);
    expect(await count()).toBe(DAILY_CAP);
  });

  it('racing for the last place under the daily cap, only one gets it', async () => {
    await fill(DAILY_CAP - 1);
    const both = await Promise.all([report('feedback', feedback()), report('feedback', feedback())]);
    expect(both.map((r) => r.status).toSorted()).toEqual([202, 429]);
    expect(await count()).toBe(DAILY_CAP);
  });

  it('yesterday do not count', async () => {
    await fill(DAILY_CAP, DAY + 1000);
    expect((await report('feedback', feedback())).status).toBe(202);
  });
});

it('reports are deleted once they are old', async () => {
  const now = Date.now();
  await fill(3, (KEPT_DAYS + 1) * DAY);
  await fill(2, (KEPT_DAYS - 1) * DAY);
  await worker.scheduled(createScheduledController({ scheduledTime: now, cron: '17 3 * * *' }), bound);
  expect(await count()).toBe(2);
});
