import assert from 'node:assert/strict';
import { test } from 'node:test';
import { current, joined, none, parted, readMachines, type Machine } from './machines.ts';

const m = (id: string, token = id): Machine => ({ id, name: id, url: `http://${id}`, token, canAct: true });

test('what cannot be read as computers is none', () => {
  for (const odd of [null, 'null', '{', '{}', '[]', '3']) assert.deepEqual(readMachines(odd), none);
});

test('pairing again replaces the token and moves nothing, and a computer let go leaves the others', () => {
  const walk = (was: ReturnType<typeof readMachines>, held: string[], deep: number) => {
    assert.deepEqual(was.of.map((x) => x.id), held);
    assert.deepEqual(readMachines(JSON.stringify(was)), was);
    assert.equal(current(was) === null, held.length === 0);
    if (!deep) return;
    for (const id of ['a', 'b', 'c']) {
      const on = joined(was, m(id, `${deep}`));
      assert.equal(current(on)?.token, `${deep}`);
      walk(on, held.includes(id) ? held : [...held, id], deep - 1);
      const off = parted(was, id);
      if (current(was)?.id !== id) assert.equal(current(off)?.id, current(was)?.id);
      walk(off, held.filter((h) => h !== id), deep - 1);
    }
  };
  walk(none, [], 4);
});

test('a computer set up anew at the same address takes the place of what it was', () => {
  const was = joined(joined(none, m('a')), m('b'));
  const now = joined(was, { ...m('c'), url: 'http://a' });
  assert.deepEqual(now.of.map((x) => x.id), ['c', 'b']);
  assert.equal(current(now)?.id, 'c');
});
