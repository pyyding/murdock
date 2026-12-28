import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { test } from 'node:test';
import { keeper } from './kept.ts';

const phone = { on: new Map<string, string>(), torn: '', full: false };
Object.assign(globalThis, { phone });
const STORAGE = `
  const torn = (keys) => { if (keys.includes(phone.torn)) throw new Error('unreadable'); };
  export default {
    getAllKeys: async () => [...phone.on.keys()],
    multiGet: async (keys) => (torn(keys), keys.map((k) => [k, phone.on.get(k) ?? null])),
    setItem: (k, v) => (phone.full ? Promise.reject(new Error('full')) : (phone.on.set(k, v), Promise.resolve())),
    removeItem: async (k) => void phone.on.delete(k),
  };`;
registerHooks({
  resolve(name, context, next) {
    if (name.startsWith('@react-native-async')) return { url: `data:text/javascript,${encodeURIComponent(STORAGE)}`, shortCircuit: true };
    const found = next(name, context);
    const start = context.parentURL && new URL(context.parentURL).search;
    return start && name === './disk.ts' ? { ...found, url: found.url + start } : found;
  },
});

let starts = 0;
async function started() {
  const n = ++starts;
  const { disk, ready, load }: typeof import('./disk.ts') = await import(`./disk.ts?start=${n}`);
  const drafts: typeof import('./drafts.ts') = await import(`./drafts.ts?start=${n}`);
  await ready;
  drafts.loadDrafts();
  return { ...drafts, disk, load, pages: keeper(disk, 80) };
}

test('a draft is handed to the phone before the next letter can be typed', async () => {
  const { keepDraft } = await started();
  for (const text of ['L', 'Lo', 'Look here']) {
    keepDraft('change\n[1]', text);
    assert.equal(JSON.parse(phone.on.get('drafts')!)[0][1].text, text);
  }
  keepDraft('change\n[2]', 'Another', 'What stood there');
  const after = await started();
  assert.equal(after.draft('change\n[1]')?.text, 'Look here');
  assert.deepEqual(after.draft('change\n[2]'), { text: 'Another', was: 'What stood there' });
  after.keepDraft('change\n[1]', '');
  assert.equal((await started()).draft('change\n[1]'), null);
});

test('what a phone kept before all of it was read at once is still there', async () => {
  phone.on = new Map([
    ['drafts', '[["change\\n[1]",{"text":"Mine"}]]'],
    ['prefs', '{"faceId":false}'],
    ['read:pc:/v1/home', '{"at":7,"data":{"repos":[]}}'],
    ['reads', '["read:pc:/v1/home"]'],
  ]);
  const { draft, load, pages } = await started();
  assert.equal(draft('change\n[1]')?.text, 'Mine');
  assert.deepEqual(load('prefs', {}), { faceId: false });
  assert.deepEqual(pages.get('pc:/v1/home'), { at: 7, data: { repos: [] } });
});

test('a page that cannot be read takes no draft with it', async () => {
  phone.torn = 'read:pc:/v1/home';
  const { draft, pages } = await started();
  phone.torn = '';
  assert.equal(draft('change\n[1]')?.text, 'Mine');
  assert.equal(pages.get('pc:/v1/home'), null);
});

test('an answer there was no room for is written when it comes again, and the old one keeps its time', async () => {
  const { pages } = await started();
  phone.full = true;
  pages.keep('pc:/v1/home', '"new"', 8);
  await new Promise((r) => setTimeout(r));
  assert.deepEqual((await started()).pages.get('pc:/v1/home'), { at: 7, data: { repos: [] } });
  phone.full = false;
  pages.keep('pc:/v1/home', '"new"', 9);
  assert.deepEqual((await started()).pages.get('pc:/v1/home'), { at: 9, data: 'new' });
});

test('a full phone loses no place on the list, and unpairing leaves nothing behind', async () => {
  phone.on = new Map([['read:pc:torn', '{"at":1,"data":1}']]);
  phone.torn = 'read:pc:torn';
  const { pages } = await started();
  phone.torn = '';
  pages.keep('pc:a', '"a"', 1);
  phone.full = true;
  pages.keep('pc:a', '"newer"', 2);
  pages.keep('pc:b', '"b"', 2);
  await new Promise((r) => setTimeout(r));
  phone.full = false;
  pages.keep('pc:c', '"c"', 3);
  assert.deepEqual(JSON.parse(phone.on.get('reads')!), ['read:pc:c', 'read:pc:b', 'read:pc:a']);
  pages.drop((page) => page.startsWith('pc:'));
  assert.deepEqual([...phone.on.keys()].filter((key) => key.startsWith('read:')), []);
});
