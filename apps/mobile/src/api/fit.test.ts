import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { reader, Unreadable, type Contract } from './fit.ts';
import { contract } from './shapes.ts';
import { ask, paired, Unreachable, type PairSaid } from './wire.ts';

type Kept = Contract & { samples: Record<string, any[]> };
const dir = new URL('../../../../testdata/contract/', import.meta.url);
const kept = readdirSync(dir)
  .filter((f) => f.endsWith('.json'))
  .map((f) => ({ name: f.slice(0, -5), ...(JSON.parse(readFileSync(new URL(f, dir), 'utf8')) as Kept) }));
const copy = <T>(v: T): T => JSON.parse(JSON.stringify(v));

function is(c: Contract, of: string, v: any): boolean {
  if (of.endsWith('+')) return is(c, of.slice(0, -1), v);
  if (of.endsWith('~')) return v === undefined || is(c, of.slice(0, -1), v);
  if (of.endsWith('?')) return v === null || is(c, of.slice(0, -1), v);
  if (of.endsWith('[]')) return Array.isArray(v) && v.every((x) => is(c, of.slice(0, -2), x));
  const shape = c.shapes[of];
  if (!shape) return typeof v === of;
  if (Array.isArray(shape)) return shape.includes(v);
  const fields = Object.values(shape).some((x) => typeof x === 'object') ? shape[v?.type] : shape;
  return !!fields && typeof v === 'object' && Object.entries(fields).every(([k, f]) => is(c, f as string, v[k]));
}

test('every phone reads every computer, older and newer', () => {
  assert.ok(kept.some((k) => k.name === 'next'));
  for (const phone of [...kept, { name: 'this', ...contract }])
    for (const computer of kept)
      for (const [route, of] of Object.entries(computer.answers)) {
        if (!phone.answers[route]) continue;
        for (const sample of computer.samples[of]) {
          const read = reader(phone)(route, copy(sample));
          assert.ok(is(phone, phone.answers[route], read), `${phone.name} reads ${computer.name}'s ${route}: ${JSON.stringify(read)}`);
        }
      }
});

test('what both know comes through as it was said', () => {
  const next = kept.find((k) => k.name === 'next')!;
  for (const [route, of] of Object.entries(next.answers))
    for (const sample of next.samples[of]) assert.deepEqual(reader(contract)(route, copy(sample)), sample);
});

test('a computer of any release can be paired with', () => {
  for (const k of kept)
    for (const said of k.samples[k.answers['/v1/pair']] as PairSaid[])
      assert.deepEqual(paired(said, 'http://x'), { id: said.machine.id, name: said.machine.name, url: 'http://x', token: said.token, canAct: said.scope === 'act' });
});

const small: Contract = {
  asks: {},
  answers: { '/v1/page': 'Page', '/v1/rows': 'Row[]', '/v1/mood': 'Mood' },
  sends: {},
  shapes: {
    Page: { rows: 'Row[]', button: 'Button?', sure: 'Sure?', extra: 'Extra+', count: 'number+', note: 'string?+', dim: 'boolean~' },
    Extra: { names: 'string[]', mood: 'Mood', on: 'boolean', why: 'string?' },
    Row: { mood: 'Mood', piece: 'Piece' },
    Button: { op: 'Op', label: 'string' },
    Mood: ['calm', 'loud'],
    Op: ['push'],
    Sure: ['yes'],
    Piece: { text: { body: 'string' }, other: { says: 'string' } },
  },
  fallback: { Mood: 'loud', Piece: { type: 'other', says: 'newer' } },
  hides: ['Op'],
};
const read = reader(small);
const page = { rows: [], button: null, sure: null };

test('a newer computer: new words and pieces are drawn plainly, a new button is not there', () => {
  const said = read('/v1/page?x=1', {
    ...page,
    rows: [{ mood: 'ecstatic', piece: { type: 'film', url: 'x' }, badge: 3 }, { mood: 'calm', piece: { type: 'text', body: 'b' } }],
    button: { op: 'teleport', label: 'Teleport' },
  }) as any;
  assert.equal(said.rows[0].mood, 'loud');
  assert.deepEqual(said.rows[0].piece, { type: 'other', says: 'newer' });
  assert.equal(said.rows[1].piece.body, 'b');
  assert.equal(said.button, null);
});

test('an older computer: what it does not send is empty, so nothing it cannot do is offered', () => {
  const empty = { names: [], mood: 'loud', on: false, why: null };
  assert.deepEqual(read('/v1/page', { ...page }), { ...page, extra: empty, count: 0, note: null });
});

test('anything else that is off is an error, never a blank that can be pressed on', () => {
  for (const bad of [null, [], 'x', {}, { ...page, rows: {} }, { ...page, rows: [1] }, { ...page, rows: undefined }, { ...page, sure: 'no' },
    { ...page, count: null }, { ...page, button: { op: 'push' } }, { ...page, rows: [{ mood: 1, piece: { type: 'text', body: '' } }] },
    { ...page, rows: [{ mood: 'calm', piece: null }] }, { ...page, dim: null }])
    assert.throws(() => read('/v1/page', bad), Unreadable, JSON.stringify(bad));
  assert.deepEqual(read('/v1/rows', []), []);
  assert.throws(() => read('/v1/rows', {}), Unreadable);
  assert.equal(read('/v1/mood', 'toString'), 'loud');
});

test('a write answered with something unreadable may have happened, so it keeps its key', async () => {
  const says = async () => new Response('{"sad":1}');
  await assert.rejects(ask(says, { url: 'http://x' }, '/v1/comment', {}), Unreachable);
  await assert.rejects(ask(says, { url: 'http://x' }, '/v1/home'), Unreadable);
});

test('what is kept on the phone is what was said, not what this version made of it', async () => {
  let raw = '';
  const body = JSON.stringify({ machine: 'studio', can_act: true, can_report: false, review: [], mine: [], offers: [], repos: [], moons: 2 });
  await ask(async () => new Response(body), { url: 'http://x' }, '/v1/home', undefined, undefined, (said) => (raw = said));
  assert.equal(raw, body);
});
