import { describe, expect, it } from 'vitest';
import type { Env } from '../worker/env';
import { sender, sessionCookie } from '../worker/guard';
import { ask, bound, count, crash, feedback, freshDatabase, limitClock, report, SITE } from './help';

freshDatabase();
const SECRET = 'a-secret-for-the-tests-only';

const post = (path: string, fields: Record<string, string>, headers: Record<string, string> = {}, from?: string, bindings?: Env) => {
  const body = new URLSearchParams(fields).toString();
  return ask(
    path,
    { method: 'POST', body, headers: { Origin: SITE, 'Content-Type': 'application/x-www-form-urlencoded', 'Content-Length': String(body.length), ...headers } },
    from,
    bindings,
  );
};
const login = async () => {
  const answer = await post('/backoffice/login', { secret: SECRET });
  return { Cookie: answer.headers.get('Set-Cookie')!.split(';')[0]! };
};

describe('getting in', () => {
  it('shows strangers the form and nothing else', async () => {
    await report('feedback', feedback({ message: 'hidden words' }));
    for (const path of ['/backoffice', '/backoffice/', '/backoffice/crashes', '/backoffice/report/x']) {
      const answer = await ask(path);
      const text = await answer.text();
      expect(text).toContain('type="password"');
      expect(text).not.toContain('hidden words');
      expect(answer.headers.get('X-Robots-Tag')).toContain('noindex');
      expect(answer.headers.get('Cache-Control')).toBe('no-store');
    }
  });

  it('gives a cookie no script or other site can use', async () => {
    const answer = await post('/backoffice/login', { secret: SECRET });
    expect(answer.status).toBe(303);
    expect(answer.headers.get('Set-Cookie')).toMatch(/^__Host-.*Path=\/; Secure; HttpOnly; SameSite=Strict$/);
    const inside = await ask('/backoffice', { headers: await login() });
    expect(await inside.text()).not.toContain('type="password"');
  });

  it('refuses a wrong secret, then stops listening', async () => {
    const clock = limitClock('LOGIN_LIMIT');
    const attempt = () => post('/backoffice/login', { secret: `${SECRET}x` }, {}, '10.8.8.8', clock.bindings);
    for (let i = 0; i < 5; i += 1) expect((await attempt()).status).toBe(401);
    clock.advance(59);
    expect((await attempt()).status).toBe(429);
    clock.advance(1);
    expect((await attempt()).status).toBe(401);
  });

  it('refuses a session that ended, was altered, or was signed with another secret', async () => {
    const now = Date.now();
    const good = (await sessionCookie(SECRET, now)).split(';')[0]!;
    const cookies = [
      (await sessionCookie(SECRET, now - 15 * 86_400_000)).split(';')[0]!,
      (await sessionCookie('another-secret-altogether', now)).split(';')[0]!,
      good.replace(/=\d/, '=9'),
      good.slice(0, -1),
      '__Host-backoffice=',
    ];
    for (const Cookie of cookies) expect(await (await ask('/backoffice', { headers: { Cookie } })).text()).toContain('type="password"');
  });

  it('takes a form from its own pages alone, and only with a session', async () => {
    const sent = feedback();
    await report('feedback', sent);
    const session = await login();
    expect((await post('/backoffice/delete', { id: sent.id }, { ...session, Origin: 'https://evil.test' })).status).toBe(403);
    expect((await post('/backoffice/delete', { id: sent.id })).status).toBe(401);
    expect(await count()).toBe(1);
  });
});

describe('reading', () => {
  it('escapes everything a stranger wrote', async () => {
    const nasty = '"><script>alert(1)</script><img src=x onerror=\'alert(2)\'>';
    const one = crash({ message: nasty, backtrace: nasty, thread: nasty, log: nasty, version: '<b>1</b>', os: nasty, arch: '<i>', commit: '<i>' });
    const other = feedback({ message: nasty, email: `o'<b>"&@example.com`.replace(/[<>"]/g, '') });
    await report('crash', one);
    await report('feedback', other);
    const headers = await login();
    const groups = await (await ask('/backoffice/crashes', { headers })).text();
    const group = /\/backoffice\/crashes\/[0-9a-f]{16}/.exec(groups)![0];
    for (const path of ['/backoffice', '/backoffice/crashes', group, `/backoffice/report/${one.id}`, `/backoffice/report/${other.id}`]) {
      const answer = await ask(path, { headers });
      const text = await answer.text();
      expect(text).toContain('&lt;script&gt;');
      expect(text).not.toMatch(/<script|<img|<b>1|<i>/);
      expect(answer.headers.get('Content-Security-Policy')).toContain("default-src 'none'");
    }
  });

  it('puts one crash from many copies in one line, with its count and versions', async () => {
    await report('crash', crash());
    await report('crash', crash({ version: '0.2.0', message: 'index out of bounds: the len is 12 but the index is 40' }));
    await report('crash', crash({ message: 'something else' }));
    const text = await (await ask('/backoffice/crashes', { headers: await login() })).text();
    expect(text.match(/<li>/g)).toHaveLength(2);
    expect(text).toContain('2×');
    expect(text).toMatch(/0\.1\.0, 0\.2\.0|0\.2\.0, 0\.1\.0/);
  });

  it('moves a report from new to seen to done, and deletes it', async () => {
    const sent = feedback();
    await report('feedback', sent);
    const headers = await login();
    const status = () => bound.DB.prepare('SELECT status FROM reports').first<string>('status');
    await ask(`/backoffice/report/${sent.id}`, { headers });
    expect(await status()).toBe('seen');
    expect((await post('/backoffice/status', { id: sent.id, status: 'done' }, headers)).status).toBe(303);
    expect(await status()).toBe('done');
    expect((await post('/backoffice/status', { id: sent.id, status: 'gone' }, headers)).status).toBe(404);
    expect(await (await ask('/backoffice?status=new', { headers })).text()).toContain('Nothing here.');
    await post('/backoffice/delete', { id: sent.id }, headers);
    expect(await count()).toBe(0);
  });

  it('deletes every report of one crash and no other', async () => {
    const one = crash();
    await report('crash', one);
    await report('crash', crash());
    await report('crash', crash({ message: 'other' }));
    const fingerprint = await bound.DB.prepare('SELECT fingerprint FROM reports WHERE id = ?').bind(one.id).first<string>('fingerprint');
    await post('/backoffice/delete', { fingerprint: fingerprint! }, await login());
    expect(await count()).toBe(1);
  });
});

it('counts an IPv6 customer as one sender', () => {
  const from = (ip: string) => sender(new Request(SITE, { headers: { 'CF-Connecting-IP': ip } }));
  expect(from('2001:db8:1:2:aaaa::1')).toBe(from('2001:db8:1:2:bbbb:1:2:3'));
  expect(from('2001:db8::1')).toBe('2001:db8:0:0');
  expect(from('2001:db8:1:2::')).not.toBe(from('2001:db8:1:3::'));
  expect(from('192.0.2.7')).toBe('192.0.2.7');
});
