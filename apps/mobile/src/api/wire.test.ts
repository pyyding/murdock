import assert from 'node:assert/strict';
import { test } from 'node:test';
import { address, ask, mayAsk, request, pairLink, query, Refused, Unreachable } from './wire.ts';
import { settles, press, send } from './press.ts';

test('a pairing code holds an address and a secret, and nothing else is one', () => {
  assert.deepEqual(pairLink('http://100.64.0.2:7457#ggp_0123456789'), { url: 'http://100.64.0.2:7457', code: 'ggp_0123456789' });
  assert.deepEqual(pairLink(' https://studio.tail.ts.net/#ggp_0123456789\n')?.url, 'https://studio.tail.ts.net');
  for (const no of ['https://example.com', 'http://a#x', 'WIFI:S:home;;', 'http://a/b#ggp_0123456789', 'murdock://pair#ggp_0123456789'])
    assert.equal(pairLink(no), null, no);
});

test('an address is taken as typed', () => {
  assert.equal(address('studio'), 'http://studio:7457');
  assert.equal(address('100.64.0.2:9000 '), 'http://100.64.0.2:9000');
  assert.equal(address('https://studio.ts.net/'), 'https://studio.ts.net');
  assert.equal(address('studio/x'), null);
  assert.equal(address(''), null);
});

test('plain HTTP goes to the tailnet, the same network and nowhere else', async () => {
  const near = ['studio:7457', 'studio', 'studio.tail1.ts.net:7457', 'mac.local', '127.0.0.1:7467', '100.64.0.2:7457', '100.127.255.255', '10.0.0.4', '172.16.0.1', '192.168.1.9:7457', '[fd7a:115c:a1e0::1]:7457', '[::1]'];
  const far = ['example.com', '8.8.8.8', '100.63.0.1', '100.128.0.1', '172.32.0.1', '192.169.0.1', '134744072', '0x08080808', '010.0.0.1', '10.0.0.256', '100.64.0.2.evil.com', 'ts.net.evil.com', 'me@evil', '100.64.0.2:80@evil.com', '[2001:db8::1]', ''];
  for (const host of near) assert.ok(mayAsk(`http://${host}`), host);
  for (const host of far) {
    assert.ok(!mayAsk(`http://${host}`), host);
    assert.ok(mayAsk(`https://${host}`));
  }
  let asked = 0;
  await assert.rejects(ask(async () => (asked++, new Response('{}')), { url: 'http://example.com', token: 't' } as never, '/v1/home'), /HTTPS/);
  assert.equal(asked, 0);
});

test('a query survives every byte a branch can have', () => {
  const branch = 'feat/a&b=c+d #é🐕 %20';
  assert.equal(new URLSearchParams(query({ branch, pr: null, n: 0 }).slice(1)).get('branch'), branch);
  assert.equal(query({ pr: undefined }), '');
});

const answers = (status: number, body: string) => async () => new Response(body, { status });

test('a refusal is told apart from silence', async () => {
  const m = { url: 'http://x' };
  await assert.rejects(ask(answers(409, '{"error":"It moved."}'), m, '/'), (e: Refused) => e.moved && e.message === 'It moved.');
  await assert.rejects(ask(answers(401, ''), m, '/'), (e: Refused) => e.unpaired);
  await assert.rejects(ask(answers(502, '<html>'), m, '/'), Unreachable);
  await assert.rejects(ask(answers(200, '<html>captive portal'), m, '/'), Unreachable);
  await assert.rejects(ask(async () => { throw new TypeError(); }, m, '/'), Unreachable);
  await assert.rejects(ask(async () => ({ url: 'http://example.com/', status: 200, text: async () => '{}' }) as never, m, '/'), Unreachable);
  assert.equal(request({ url: 'http://example.com', token: 't' }, '/v1/picture'), null);
});

test('a press that was not heard keeps its key, whatever else is pressed gets its own', async () => {
  let n = 0;
  const key = () => `k${++n}`;
  const first = press({ op: 'merge', fingerprint: 'a' }, key, null);
  assert.equal(press({ op: 'merge', fingerprint: 'a' }, key, first).key, 'k1');
  assert.equal(press({ op: 'merge', fingerprint: 'b' }, key, first).key, 'k2');

  const keys: string[] = [];
  const said = await send(first, async (b) => {
    keys.push(b.key);
    if (keys.length < 3) throw new Unreachable();
    return 'done';
  }, async () => {});
  assert.equal(said, 'done');
  assert.deepEqual(keys, ['k1', 'k1', 'k1']);
});

test('a refusal is never asked again', async () => {
  let n = 0;
  await assert.rejects(send(press({}, () => 'k', null), async () => { n++; throw new Refused(409, 'no'); }, async () => {}), Refused);
  assert.equal(n, 1);
});

test('an unheard answer is settled by a later one, an unheard comment by nothing', () => {
  const at = (path: string, body: object = {}) => ({ path, body: { repo: 'r', ...body } });
  const approve = at('/v1/verdict', { verdict: 'approved' });
  assert.ok(settles(at('/v1/verdict', { verdict: null }), approve));
  assert.ok(!settles(at('/v1/verdict'), at('/v1/comment')));
  assert.ok(!settles(at('/v1/comment'), approve));
  assert.ok(!settles(at('/v1/viewed'), at('/v1/review/add')));
  assert.ok(!settles({ path: '/v1/verdict', body: { repo: 'other' } }, approve));
  for (const more of [{ body: 'Why' }, { held: 2 }]) {
    const said = at('/v1/verdict', { pr: 1, ...more });
    assert.ok(!settles(at('/v1/viewed', { pr: 1 }), said) && !settles(at('/v1/verdict', { pr: 2 }), said));
    assert.ok(settles(at('/v1/verdict', { pr: 1, verdict: null }), said));
  }
});

test('an unheard answer is pressed again as it was, though what it took along has gone', () => {
  const was = { repo: 'r', pr: 1, verdict: 'approved', head: 'a', body: 'Why', held: 2 as number | null };
  const first = press(was, () => 'k1', null);
  assert.equal(press({ ...was, held: null }, () => 'k2', first), first);
  assert.equal(press({ ...was, body: 'Why not' }, () => 'k2', first).key, 'k2');
});
