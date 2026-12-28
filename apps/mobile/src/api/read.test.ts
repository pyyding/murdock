import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { mock, test } from 'node:test';
import type { Change } from './types.ts';

const said = { body: '', away: false, asked: 0 };
let shown: () => () => void;
Object.assign(globalThis, {
  shows: (page: typeof shown) => (shown = page),
  fetch: async () => {
    said.asked += 1;
    if (said.away) throw new Error('no network');
    return { status: 200, url: '', text: async () => said.body };
  },
});
const phone: Record<string, string> = {
  react: 'export const useCallback = (f) => f, useSyncExternalStore = (_, get) => get();',
  'expo-router': 'export const useFocusEffect = (page) => globalThis.shows(page);',
  'react-native': "export const AppState = { currentState: 'active', addEventListener: () => ({ remove() {} }) };",
  '@react-native-async-storage/async-storage': 'export default { getAllKeys: async () => [], multiGet: async () => [], setItem: async () => {}, removeItem: async () => {} };',
  './machine': "const m = { id: 'pc', url: 'https://pc.test' }; export const machine = { get: () => m, useNow: () => m };",
};
registerHooks({
  resolve(name, context, next) {
    if (phone[name]) return { url: `data:text/javascript,${encodeURIComponent(phone[name])}`, shortCircuit: true };
    return next(/^\.\.?\/.*\/?\w+$/.test(name) && !name.endsWith('.ts') ? `${name}.ts` : name, context);
  },
});
const { amend, clearReads, readNow, refresh, useRead } = await import('./read.ts');

// A route the contract does not know is read as it came.
const PAGE = '/v1/made-up?of=1';
const body = (viewed: boolean) => JSON.stringify({ title: 'Totals', files: [{ path: 'a.ts', viewed }] });
const answered = (text: string) => ((said.body = text), readNow<Change>(PAGE));

test('the same answer again is the same object, so nothing is drawn', async () => {
  const first = await answered(body(false));
  assert.equal(await answered(body(false)), first);
  assert.equal(await answered(body(false)), first);
});

test('a changed answer is drawn, and so is the first one when it comes back', async () => {
  const first = await answered(body(false));
  const second = await answered(body(true));
  assert.notEqual(second, first);
  assert.equal(second.files[0].viewed, true);
  assert.equal((await answered(body(false))).files[0].viewed, false);
});

test('what was changed here gives way to the computer, also when that says what it said before', async () => {
  await answered(body(false));
  amend<Change>(PAGE, (ch) => ({ ...ch, files: ch.files.map((f) => ({ ...f, viewed: true })) }));
  const after = await answered(body(false));
  assert.equal(after.files[0].viewed, false);
  assert.equal(await answered(body(false)), after);
});

test('an answer after the phone forgot a computer is drawn', async () => {
  await answered(body(false));
  clearReads('pc');
  await refresh(PAGE);
  assert.equal((await answered(body(false))).title, 'Totals');
});

test('a computer that is back within a minute is asked again at once, and one that stays away is let be', async () => {
  mock.timers.enable({ apis: ['Date', 'setInterval', 'setTimeout'], now: Date.now() });
  const pass = async (seconds: number) => {
    for (let s = 0; s < seconds; s++) {
      mock.timers.tick(1000);
      await new Promise((r) => setImmediate(r));
    }
  };
  said.away = true;
  useRead(`${PAGE}&back=1`);
  const leave = shown();
  await pass(20);
  Object.assign(said, { away: false, body: body(false), asked: 0 });
  await pass(3);
  assert.equal(said.asked, 1, 'it is asked, and once it answered no more');
  await pass(9);
  assert.equal(said.asked, 1);
  leave();

  said.away = true;
  useRead(`${PAGE}&back=0`);
  const away = shown();
  await pass(62);
  said.asked = 0;
  await pass(20);
  assert.equal(said.asked, 0);
  away();
  said.away = false;
  mock.timers.reset();
});
