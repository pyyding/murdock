import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { shownKinds, turn, walk } from './kinds.ts';
import { fallen } from './fall.ts';
import { crashIssue, encoded, LONGEST, newIssue, REPOSITORY } from './issue.ts';
import { fitting, mentioning, withName } from './mention.ts';
import type { FileRow, FileView, LineView, MineRow, Thread } from '../api/types.ts';
import { closed, sending } from './review.ts';
import { around, atOf, linesAt, namesIn, placeOf, rows, sits, spanOf } from './lines.ts';
import { chartOf } from './chart.ts';
import { blocks, cut, picturesNamed, plain, spans } from './markdown.ts';
import { ago, parted, pathParts, placed, repoName, reposSay, since, unread } from './names.ts';
import { standing as stands } from './standing.ts';
import { accounts, picked, standing, within, type Pick } from './pick.ts';
import { approvedOf, asRow, mineLists, nextReady, stacks, without } from './stacks.ts';
import { held, heldKey, heldCount, heldOf, inOrder, openThreads, threadsSay } from './threads.ts';
import { keeper, type Disk } from './kept.ts';
import { markReady, readyFromRow } from './ready.ts';
import { drawsDark, oldBecause, staysIn } from './page.ts';
import { zoomed } from './zoom.ts';
import { reEncodesWithoutLocation } from './photo.ts';

const sizes = { least: 7, most: 18 };

const line = (side: LineView['side'], old: number | null, now: number | null): LineView => ({ side, old, new: now, runs: [{ t: 'x' }] });
const file: FileView = {
  path: 'a.rs', rev: 'r', note: null,
  hunks: [{ id: '1', context: '', lines: [line('same', 4, 4), line('removed', 5, null), line('added', null, 5), line('same', 6, 6)] }],
};
const thread = (id: number, at: Thread['at']): Thread => ({ id, at, outdated: false, resolved: false, comments: [] });

test('a comment written on a line is found on that line and no other', () => {
  const lines = file.hunks[0].lines;
  for (const a of lines) for (const b of lines) assert.equal(sits(atOf('a.rs', a), 'a.rs', b), a === b);
});

test('every thread of a file is shown once, under its line or above the file', () => {
  const all = [thread(1, { path: 'a.rs', new: 5, old: null, start: null }), thread(2, { path: 'a.rs', new: null, old: 5, start: null }), thread(3, { path: 'a.rs', new: 99, old: null, start: null }), thread(4, { path: 'b.rs', new: 5, old: null, start: null }), thread(5, null)];
  const { rows: r, loose } = rows(file, all);
  const order = r.map((x) => (x.type === 'thread' ? `t${x.thread.id}` : x.type === 'line' ? x.line.side : x.type));
  assert.deepEqual(order, ['hunk', 'same', 'removed', 't2', 'added', 't1', 'same']);
  assert.deepEqual(loose.map((x) => x.key), ['t3']);
});

test('several lines hang on the lower one, counted on its side', () => {
  const [a, gone, added, z] = file.hunks[0].lines;
  for (const [x, y] of [[a, z], [z, a]]) {
    const span = spanOf(file, x, y)!;
    assert.deepEqual(span.at, { path: 'a.rs', new: 6, old: 6, start: 4 });
    assert.deepEqual(span.lines, [a, added, z]);
  }
  assert.deepEqual(spanOf(file, a, gone)!.at, { path: 'a.rs', new: null, old: 5, start: 4 });
  assert.equal(spanOf(file, added, gone)!.at.start, null);
  for (const x of file.hunks[0].lines) for (const y of file.hunks[0].lines) {
    const { at, lines } = spanOf(file, x, y)!;
    assert.deepEqual(linesAt(file, at), { first: lines[0], last: lines.at(-1) });
  }
  assert.equal(placeOf({ path: 'a/b.rs', new: 6, old: null, start: 4 }), 'a/b.rs:4–6');
  assert.equal(placeOf({ path: 'b.rs', new: 5, old: null, start: 5 }), 'b.rs:5');
  assert.equal(placeOf({ path: 'b.rs', new: null, old: 6, start: 5 }), 'Old b.rs:5–6');
  assert.equal(placeOf({ path: 'b.rs', new: null, old: 5, start: null }), 'Old b.rs:5');
});

test('a comment shows its own lines, marked, between what is around them', () => {
  const [a, gone, added, z] = file.hunks[0].lines;
  for (const x of file.hunks[0].lines) for (const y of file.hunks[0].lines) {
    const span = spanOf(file, x, y)!;
    const all = around(file, span);
    assert.deepEqual(all.filter((l) => l.on).map((l) => l.line), span.lines);
  }
  assert.deepEqual(around(file, spanOf(file, added, added)!).map((l) => l.line), [gone, added, z]);
  assert.deepEqual(around(file, spanOf(file, a, a)!).map((l) => l.on), [true, false]);
});

test('threads are read down the change, each once, and only what waits for somebody is open', () => {
  const on = (path: string, n: number) => ({ path, new: n, old: null, start: null });
  const said = (pending = false) => [{ id: 1, author: 'Ann', face: null, mine: pending, body: 'x', created: '', pending }];
  const all: Thread[] = [
    { ...thread(1, on('b.rs', 9)), comments: said() }, { ...thread(2, on('b.rs', 2)), comments: said(true), outdated: true },
    { ...thread(3, null), comments: said() }, { ...thread(4, on('a.rs', 5)), comments: [...said(), ...said(true)], resolved: true, outdated: true },
    { ...thread(5, on('gone.rs', 1)), comments: said(), outdated: true },
  ];
  const ch = { threads: all, files: ['a.rs', 'b.rs'].map((path) => ({ path }) as FileRow) };
  assert.deepEqual(inOrder(ch).map((t) => t.id), [3, 4, 2, 1, 5]);
  assert.equal(openThreads(ch), 2, 'not resolved, not mine alone, and on a line');
  assert.deepEqual(threadsSay(ch), { says: '2 open', link: '2 open threads', waits: true });
  const only = (of: (t: Thread) => boolean) => threadsSay({ threads: ch.threads.filter(of) });
  assert.deepEqual(only((t) => t.resolved), { says: 'All resolved', link: null, waits: false });
  assert.deepEqual(only((t) => t.at === null), { says: '1', link: '1 thread', waits: false }, 'on the whole change');
  assert.equal(only(() => false), null);
  assert.equal(heldCount(ch), heldOf(ch).length);
  assert.deepEqual(heldOf(ch).map((h) => [h.to, h.lost]), [['Ann', false], [null, true]], 'a reply goes wherever its thread stands');
});

test('a held comment is found by its place and words, whatever number it has by now', () => {
  const k = (id: number, pending: boolean) => ({ id, author: 'Ann', face: null, mine: true, body: `no ${id}`, created: '', pending });
  const at = (line: number) => ({ path: 'a.rs', new: line, old: null, start: null });
  const same = (id: number) => ({ ...k(id, true), body: 'Same here' });
  const before = [{ ...thread(1, at(1)), comments: [k(1, false), k(2, true)] }, { ...thread(2, at(5)), comments: [same(3)] }, { ...thread(3, at(9)), comments: [same(4)] }];
  const after = [{ ...thread(3, at(9)), comments: [same(3)] }];
  for (const t of before) for (const x of t.comments.filter((x) => x.pending)) assert.equal(held({ threads: before }, heldKey(t.at, x.body)), x);
  assert.equal(held({ threads: before }, heldKey(at(1), 'no 1')), null, 'one that was sent is not held');
  assert.equal(held({ threads: after }, heldKey(at(5), 'Same here')), null, 'its number went to another');
  assert.equal(held({ threads: after }, heldKey(at(9), 'Same here'))?.id, 3);
});

test('an answer that is not offered any more always says why', () => {
  for (const choice of ['approved', 'changes_requested', 'comment', null] as const) {
    assert.match(closed(choice, { state: 'declined', verdict: null }) ?? '', /declined/);
    assert.match(closed(choice, { state: 'merged', verdict: null }) ?? '', /merged/);
    if (choice) for (const verdict of ['approved', 'changes_requested', null] as const) assert.ok(closed(choice, { state: 'open', verdict }));
  }
  assert.equal(closed(null, { state: 'open', verdict: null }), null, 'nothing is picked yet');
  assert.match(closed('approved', { state: 'open', verdict: 'approved' }) ?? '', /already/);
});

test('repositories one token cannot read are said once, and no problem is dropped', () => {
  const all = [['a/x', 'expired', '2026-12-23T10:00:00Z'], ['a/y', null, '2026-12-23T08:00:00Z'], ['b/z', 'gone', null], ['a/w', 'expired', '2026-12-23T09:00:00Z'], ['b/q', 'gone', '2026-12-23T09:00:00Z']]
    .map(([repo, problem, read]) => ({ repo: repo!, problem, read }));
  assert.deepEqual(unread(all), [{ problem: 'expired', repos: ['a/x', 'a/w'], read: '2026-12-23T09:00:00Z' }, { problem: 'gone', repos: ['b/z', 'b/q'], read: null }]);
  assert.deepEqual(unread([]), []);
  assert.deepEqual([['a/x'], ['a/x', 'a/y'], ['a/x', 'a/y', 'a/z']].map(reposSay), ['x', 'x and y', '3 repositories']);
});

test('a review is sent only when it says something, and its button counts all that goes', () => {
  assert.equal(sending('approved', 0, false).says, 'Approve');
  assert.equal(sending('approved', 1, false).says, 'Approve and send 1 comment');
  assert.equal(sending('approved', 1, true).says, 'Approve and send summary + 1 comment');
  assert.equal(sending('changes_requested', 0, true).says, 'Request changes and send summary');
  assert.equal(sending('changes_requested', 2, true).says, 'Request changes and send summary + 2 comments');
  assert.equal(sending('comment', 2, false).says, 'Send 2 comments');
  assert.equal(sending('comment', 1, true).says, 'Send summary + 1 comment');
  assert.equal(sending('comment', 0, true).says, 'Send summary');
  for (const held of [0, 2]) for (const words of [true, false]) {
    assert.equal(sending('approved', held, words).needs, null);
    for (const c of ['changes_requested', 'comment'] as const) assert.equal(sending(c, held, words).needs === null, held > 0 || words);
    assert.ok(sending(null, held, words).needs);
    assert.equal(sending('changes_requested', held, words, 0, true).needs, null, 'its words went before it');
  }
  for (const c of ['approved', 'changes_requested', 'comment'] as const) assert.match(sending(c, 2, true, 1).needs ?? '', /changed/, 'it goes whole or not at all');
});

test('names to look up are what a line calls and uses, never its words', () => {
  const l: LineView = { side: 'same', old: 1, new: 1, runs: [{ t: 'return', c: 'keyword' }, { t: ' this.total + ' }, { t: 'add', c: 'function' }, { t: '(a, "', c: 'punctuation' }, { t: 'not me', c: 'string' }, { t: 'add', c: 'function' }] };
  assert.deepEqual(namesIn(l), ['add', 'this', 'total']);
  assert.deepEqual(namesIn({ ...l, runs: [] }), []);
});

test('of a line that is cut, the name at the cut is not looked up: it may go on', () => {
  const l: LineView = { side: 'same', old: 1, new: 1, runs: [{ t: 'whole', c: 'function' }, { t: '(' }, { t: 'half', c: 'function' }] };
  assert.deepEqual(namesIn(l), ['whole', 'half']);
  assert.deepEqual(namesIn({ ...l, cut: 'First 10,000 characters of 15.0 MB' }), ['whole']);
});

test('markdown reads the shapes a pull request has', () => {
  const b = blocks('## Why\n\nIt *was* **slow** in `a_b_c`, see https://x.dev/a.\n\n- [x] done\n  more\n  - under\n1. one\n\n```rs\nfn a() {}\n- no\n```\n> said\n> twice\n\n| a | b |\n|---|---|\n| 1 | `2` |\n![shot](https://x/y.png)\n---');
  assert.deepEqual(b.map((x) => x.type), ['heading', 'text', 'item', 'item', 'item', 'code', 'quote', 'table', 'image', 'rule']);
  assert.deepEqual(b[2], { type: 'item', depth: 0, mark: '•', done: true, spans: [{ t: 'done more' }] });
  assert.equal((b[5] as { text: string }).text, 'fn a() {}\n- no');
  assert.deepEqual(spans('see https://x.dev/a.').slice(1), [{ href: 'https://x.dev/a', t: 'https://x.dev/a' }, { t: '.' }]);
});

test('a picture reads its caption in every host\'s form', () => {
  const gh = blocks('![after](https://h/a.png)\\\n*The list, after*\n\nWords.');
  assert.deepEqual(gh[0], { type: 'image', alt: 'after', href: 'https://h/a.png', caption: 'The list, after' });
  assert.deepEqual(gh.map((b) => b.type), ['image', 'text']);
  const gl = blocks('![image](https://h/b.png){width=600 height=338}\\\n_a user\\_name \\*x\\*_');
  assert.deepEqual(gl[0], { type: 'image', alt: 'image', href: 'https://h/b.png', caption: 'a user_name *x*' });
  const bb = blocks("![a](<https://h/c d.png>){: data-width='50' data-caption='Fig&#46; 1 **bold** &amp; snake&#95;case &#42;' }");
  assert.deepEqual(bb[0], { type: 'image', alt: 'a', href: 'https://h/c d.png', caption: 'Fig. 1 bold & snake_case *' });
  assert.deepEqual(blocks('![a](https://h/a.png)\n*not joined*').map((b) => b.type), ['image', 'text']);
  assert.deepEqual(blocks('![a](https://h/a.png "A title")')[0], { type: 'image', alt: 'a', href: 'https://h/a.png' });
});

test('three backticks closed on their own line open no block of code', () => {
  assert.deepEqual(blocks('```npm install```\nThen run it.').map((b) => b.type), ['text']);
  assert.deepEqual(blocks('~~~a`b\nx\n~~~').map((b) => b.type), ['code']);
});

test('a key with its own page in brackets behind it reads as the key', () => {
  const page = 'https://acme.example/browse/PAY-34';
  for (const src of [`PAY-34 (${page}): why`, `PAY-34 (<${page}>): why`, `[PAY-34](${page}) (${page}): why`])
    assert.deepEqual(spans(src), [{ t: 'PAY-34', href: page }, { t: ': why' }], src);
  assert.deepEqual(spans(`**PAY-34** (${page}), PAY-34 (${page})`), [{ t: 'PAY-34', b: true, href: page }, { t: ', ' }, { t: 'PAY-34', href: page }]);
  for (const src of [`\`PAY-34\` (${page})`, `PAY-34 (\`${page}\`)`, 'PAY-34 (https://acme.example/browse/PAY-35)', `[PAY-34](https://x.example/a) (${page})`, `PAY-34 (https://acme.example/?to=/PAY-34)`, 'PAY-34 (https://PAY-34)', `our plan (${page})`])
    assert.ok(spans(src).map((s) => s.t).join('').includes(' (https://'), src);
});

test('only the page of the very key goes, whatever stands around it', () => {
  const [page, other] = ['https://x.example/PAY-34', 'https://x.example/AB-1'];
  const parts: [string, string, string[]][] = [
    [`PAY-34 (${page})`, 'PAY-34', [`PAY-34>${page}`]], [`**AB-1 (${other})**`, 'AB-1', [`AB-1>${other}`]],
    [`[Fix PAY-34](${page}) (${page})`, 'Fix PAY-34', [`Fix PAY-34>${page}`]], [`PAY-3 (${page})`, `PAY-3 (${page})`, [`${page}>${page}`]],
    [`\`PAY-34 (${page})\``, `PAY-34 (${page})`, []], ['PAY-34', 'PAY-34', []], ['(PAY-34)', '(PAY-34)', []], ['*é word*,', 'é word,', []],
  ];
  for (const a of parts) for (const b of parts) for (const c of parts) {
    const all = [a, b, c];
    const read = spans(all.map((p) => p[0]).join(' '));
    assert.equal(read.map((s) => s.t).join(''), all.map((p) => p[1]).join(' '));
    const links: string[] = [];
    read.forEach((s, i) => {
      if (!s.href) return;
      if (read[i - 1]?.href === s.href) links.push(links.pop()!.replace('>', `${s.t}>`));
      else links.push(`${s.t}>${s.href}`);
    });
    assert.deepEqual(links, all.flatMap((p) => p[2]));
  }
});

test('markdown never loses a word or hangs', () => {
  for (const s of ['snake_case_name and *', '**open', '`', '``` \nunclosed', '[a](', '* * *x', '2 * 3 * 4', '_', '****', '[](x)', '|', '- ', '🐕 _é_']) {
    const words = (of: unknown): string => (typeof of === 'string' ? of : Object.entries(of ?? {}).map(([k, v]) => (k === 'type' ? '' : words(v))).join(' '));
    for (const word of s.match(/[\p{L}\d]+/gu) ?? []) assert.ok(words(blocks(s)).includes(word), s);
  }
  assert.equal(spans('snake_case_name').length, 1);
  assert.equal(spans('2 * 3 * 4').length, 1);
  assert.equal(plain('# T\n\nFirst `x`\nline\n\n- two'), 'First x line two');
});

test('names', () => {
  assert.equal(repoName('/home/me/code/app'), 'app');
  assert.equal(repoName('acme/billing'), 'billing');
  assert.deepEqual(pathParts('a/b/c.rs'), { name: 'c.rs', folder: 'a/b' });
  assert.equal(ago(new Date(0).toISOString(), 3 * 3600_000), '3h');
  assert.equal(ago('nonsense'), '');
});

test('an @ asks who, and what is picked stands whole where it was typed', () => {
  const names = ['Carla Mendes', 'Jonas Berg', 'Carl', 'Sam Lee', 'Sam Lee'];
  assert.equal(mentioning('mail a@b', 8), null);
  assert.equal(mentioning('@Carla\nthen', 11), null);
  assert.deepEqual(mentioning('ask @ca', 7), { from: 4, find: 'ca' });
  assert.deepEqual(fitting(names, 'ca'), ['Carla Mendes', 'Carl']);
  assert.deepEqual(fitting(names, 'berg'), ['Jonas Berg']);
  assert.deepEqual(fitting(names, 'sam'), [], 'two of one name');
  for (const before of ['', 'ask ', 'ask\n', '(']) {
    for (const after of ['', ' now', '\nnow', 'now']) {
      for (const typed of ['', 'j', 'Jonas B']) {
        const text = `${before}@${typed}${after}`;
        const at = mentioning(text, text.length - after.length)!;
        const done = withName(text, text.length - after.length, at.from, 'Jonas Berg');
        assert.equal(done.text, `${before}@Jonas Berg${/^\s/.test(after) ? '' : ' '}${after}`);
        const next = mentioning(done.text, done.caret);
        assert.deepEqual(next ? fitting(names, next.find) : [], [], 'it asks no more');
      }
    }
  }
});

test('a title keeps every letter when its task keys are set apart', () => {
  for (const [title, keys] of [['PAY-412 Rate limits', ['PAY-412']], ['Fix pay-4 and PAY-41', ['PAY-41', 'PAY-4']], ['No key', []], ['', ['A-1']]] as [string, string[]][]) {
    const parts = parted(title, keys);
    assert.equal(parts.map((p) => p.t).join(''), title);
    assert.deepEqual(parts.filter((p) => p.key).map((p) => p.t.toUpperCase()).sort(), keys.filter((k) => title.toUpperCase().includes(k)).sort());
  }
});

test('when it was last read is said in words', () => {
  const m = 60_000;
  assert.deepEqual([0, 8 * m, 90 * m, 25 * 60 * m, 50 * 60 * m].map((before) => since(1e12 - before, 1e12)), ['just now', '8 min ago', '1 h ago', '1 day ago', '2 days ago']);
});

test('a description is cut only where something of it is left out', () => {
  assert.equal(cut('Dates are local.'), false);
  for (const more of ['a\n\nb', '- one', '![p](x.png)', 'see [this](https://x.dev)', 'word '.repeat(40)]) assert.equal(cut(more), true, more);
});

test('a row says how a branch stands only where nothing beside it does', () => {
  const row = { chip: 'approved', says: 'approved', tone: 'good' as const, approvals: 0 };
  assert.equal(stands({ ...row, approvals: 1 }, 'studio'), null);
  assert.equal(stands(row, 'studio')?.says, 'Approved');
  assert.equal(stands({ ...row, chip: 'open' }, 'studio'), null);
  assert.equal(stands({ ...row, chip: 'local' }, 'studio')?.says, 'Studio');
  assert.equal(stands({ ...row, chip: 'draft · outdated' }, 'studio')?.says, 'Draft · outdated');
});

test('a stack counts what the daemon says of each branch, and one approved in part says so', () => {
  const of = (...approved: (boolean | null)[]) => approvedOf(approved.map((a) => ({ approved: a })));
  assert.deepEqual(of(true), [1, 1]);
  assert.deepEqual(of(true, false, false, false), [1, 4], 'one of four');
  assert.deepEqual(of(null, true), [1, 1], 'a merged one says nothing');
  assert.deepEqual(of(null), [0, 0]);
  const row = { chip: 'approved', says: 'approved', tone: 'good' as const, approvals: 0 };
  assert.deepEqual(stands({ ...row, part: '1 of 4 approved' }, 'studio'), { says: '1 of 4 approved', state: '', tone: 'quiet' });
  assert.equal(stands({ ...row, chip: 'conflict', part: '1 of 4 approved' }, 'studio')?.says, 'Conflict');
});

test('a pinch stays between the sizes and comes back to where it began', () => {
  for (let from = 7; from <= 18; from += 0.5) {
    assert.equal(zoomed(from, 1, sizes), from);
    let last = 0;
    for (const scale of [0.01, 0.5, 0.9, 1.1, 2, 50]) {
      const to = zoomed(from, scale, sizes);
      assert.ok(to >= last && to >= 7 && to <= 18 && Number.isInteger(to * 2));
      last = to;
    }
  }
  assert.equal(zoomed(9, NaN, sizes), 9);
});

test('a stack is one row: its bottom names it and the first that asks for something says how it stands', () => {
  const row = (branch: string, more: Partial<MineRow>): MineRow => ({ repo: 'r', branch, parent: null, pr: 1, title: branch, depth: 0, chip: null, says: '', tone: 'quiet', op: null, updated: '2026-01-01', approvals: 1, comments: 2, asked_for_changes: false, approved: true, keys: [], url: null, more: [], draft: false, open: true, ...more });
  const [both, alone] = stacks([row('a', {}), row('b', { depth: 1, op: { op: 'restack', label: 'Restack' }, updated: '2026-02-01', approvals: 0, asked_for_changes: true, approved: false }), row('c', { pr: null })]);
  const of = asRow(both);
  assert.deepEqual([of.next.branch, of.size, of.updated, of.asked, of.approvals], ['b', '2 PRs', '2026-02-01', 'Changes requested', 0]);
  assert.equal(asRow(alone).size, undefined);
  assert.equal(asRow({ repo: 'r', rows: [row('declined', { approved: null, approvals: 0 })] }).approvals, 0);
  assert.equal(asRow({ repo: 'r', rows: [row('low', {}), row('high', { depth: 1, asked_for_changes: true })] }).next.branch, 'high');
  const merge = { op: { op: 'merge' as const, label: 'Merge' } };
  const rows = [row('asked', { ...merge, asked_for_changes: true, updated: '2026-09-01' }), row('new', { ...merge, updated: '2026-03-01' }), row('old', merge), row('restack', { op: { op: 'restack', label: 'Restack' } })];
  assert.equal(nextReady(rows, { repo: 'r', branch: 'old' })?.branch, 'new');
  assert.equal(nextReady(rows, { repo: 'r', branch: 'new' })?.branch, 'old');
  assert.equal(nextReady(rows, { repo: 'elsewhere', branch: 'new' })?.branch, 'new');
  assert.equal(nextReady([rows[0], rows[3]], { repo: 'r', branch: 'x' }), null);
  const above = [row('low', merge), row('high', { depth: 1, asked_for_changes: true })];
  assert.equal(nextReady(above, { repo: 'r', branch: 'x' })?.branch, 'low');
  const asked = (...prs: (number | null)[]) => asRow({ repo: 'r', rows: [row('low', { ...merge, pr: 1 }), ...prs.map((pr) => row('up', { depth: 1, pr, asked_for_changes: true }))] }).asked;
  assert.deepEqual([asked(), asked(2), asked(2, 3), asked(2, 3, 4)], [undefined, '#2 changes requested', '#2, #3 changes requested', '3 PRs changes requested']);
  const left = without([row('first', {}), row('merged', {}), row('on', { depth: 1 }), row('top', { depth: 2 }), row('last', {})], 'r', 'merged', 1);
  assert.deepEqual(left.map((r) => [r.branch, r.depth]), [['first', 0], ['on', 0], ['top', 1], ['last', 0]]);
  const mine = [row('same-name', { pr: 5 })];
  assert.deepEqual(without(mine, 'r', 'same-name', 6), mine);
  assert.deepEqual(without(mine, 'r', 'same-name', null), []);
  const order = stacks([row('old', { updated: '2026-01-01' }), row('low', { updated: '2025-01-01' }), row('new', { depth: 1, updated: '2026-03-01' })]);
  assert.deepEqual(order.map((s) => s.rows.map((r) => r.branch)), [['low', 'new'], ['old']]);
});

test('a local pull request is in flight whether or not branches are listed, and only offers wait on the switch', () => {
  const row = (branch: string, more: Partial<MineRow>): MineRow => ({ repo: 'r', branch, parent: 'main', pr: 1, title: branch, depth: 0, chip: null, says: '', tone: 'quiet', op: null, updated: '2026-01-01', approvals: 0, comments: 0, asked_for_changes: false, approved: false, keys: [], url: null, more: [], draft: false, open: true, ...more });
  const local = row('local', { pr: null, chip: 'local', open: false, approved: null, op: { op: 'push', label: 'Push & create PR' } });
  const stackOfLocals = [row('base', { pr: null, chip: 'local', open: false }), row('top', { pr: null, chip: 'local', open: false, depth: 1 })];
  const offer = row('new-work', { pr: null, parent: null, open: false });
  for (const branches of [false, true]) {
    const { offers, ready, moving } = mineLists([local, row('open', {}), ...stackOfLocals], [offer], branches);
    assert.deepEqual(moving.map((g) => g.rows.map((r) => r.branch)).sort(), [['base', 'top'], ['local'], ['open']], `branches ${branches}`);
    assert.equal(ready.length, 0);
    assert.deepEqual(offers.map((r) => r.branch), branches ? ['new-work'] : []);
  }
});

test('a pick shows its own rows, the picks of one account make up that account, and one that is gone is everything', () => {
  const repos = [['w/a', 'work'], ['w/b', 'work'], ['h/a', 'home'], ['/x/.git', null]].map(([repo, connection]) => ({ repo: repo!, connection, problem: null, read: null, late: false }));
  const all = { repos, review: repos, mine: repos, offers: repos };
  const of = (pick: Pick) => {
    const { review, mine, offers } = picked(all, pick);
    assert.deepEqual([mine, offers], [review, review]);
    return review.map((r) => r.repo);
  };
  assert.deepEqual(of(null), repos.map((r) => r.repo));
  assert.deepEqual(accounts(repos).flatMap((a) => a.repos).sort(), of(null).sort());
  for (const a of accounts(repos)) {
    assert.deepEqual(of({ connection: a.connection }), a.repos);
    assert.deepEqual(a.repos.flatMap((repo) => of({ repo })), a.repos);
  }
  for (const pick of [{ repo: 'w/gone' }, { connection: 'gone' }]) assert.equal(standing(pick, repos), null);
  for (const r of repos) assert.deepEqual(standing({ repo: r.repo }, repos), { repo: r.repo });
  assert.ok(!within({ connection: 'home' }, repos)('w/a'));
});

test('a change that is on one computer names it, and no other word is touched', () => {
  assert.equal(placed('local', 'studio'), 'studio');
  assert.equal(placed('local · 2 commits', '$& mac'), '$& mac · 2 commits');
  assert.equal(placed('local', undefined), 'local');
  for (const says of ['localised', 'open', 'needs restack', 'not local']) assert.equal(placed(says, 'studio'), says);
});

test('narrowing to kinds loses no file, never shows an empty change, and the arrows stay in it', () => {
  const file = (path: string, kind: string): FileRow => ({ path, old_path: null, status: 'modified', added: 2, removed: 1, kind, viewed: false });
  const files = [file('x.md', 'Docs'), file('a.rs', 'Code'), file('t.rs', 'Tests'), file('b.rs', 'Code')];
  const rows = ['Code', 'Tests', 'Docs'].map((kind) => ({ kind, files: files.filter((f) => f.kind === kind).length, added: 0, removed: 0 }));
  const kinds = rows.map((k) => k.kind);
  const names = (picked: string[]) => shownKinds(rows, picked).map((k) => k.kind);
  for (const pick of [[], ['Gone'], kinds]) assert.deepEqual(names(pick), kinds);
  assert.deepEqual(names(['Docs', 'Code']), ['Code', 'Docs']);
  for (const a of kinds) for (const b of kinds) {
    const once = turn(rows, [], a);
    assert.deepEqual(turn(rows, once, a), []);
    assert.ok(names(turn(rows, once, b)).length);
  }
  assert.deepEqual(kinds.reduce((now, k) => turn(rows, now, k), [] as string[]), []);
  for (const f of files) for (const pick of kinds) assert.ok(walk(files, rows, [pick], f.path).includes(f));
  assert.deepEqual(walk(files, rows, ['Code'], 'a.rs').map((f) => f.path), ['a.rs', 'b.rs']);
});

test('a crash keeps the words of the engine and where it was, and nobody else’s', () => {
  for (const e of [new TypeError('x'.repeat(9000)), 'text', null, undefined, { a: 1 }]) assert.match(fallen(e).message, /^\w+: <text>$/);
  const e = new TypeError("Cannot read property 'acme/web' of undefined");
  e.stack = `TypeError: ${e.message}\n    at Report (address at /var/containers/Bundle/Application/9F/Murdock.app/main.jsbundle:1:88123)\n    at go (http://127.0.0.1:8081/src/app/report.bundle//&platform=ios&dev=true:67:26)\n    at map (native)\n    at x (/Users/ann/a.js:1:2)`;
  assert.deepEqual(fallen(e), { message: 'TypeError: Cannot read property <text>', backtrace: 'at Report (main.jsbundle:1:88123)\nat go (report.bundle:67:26)\nat map (native)\nat x (<path>)' });
  e.message = 'no acme/web here';
  assert.ok(!JSON.stringify(fallen(e)).includes('acme'), 'a stack written before the message changed');
});

const root = (path: string) => readFileSync(new URL(`../../../../${path}`, import.meta.url), 'utf8');

test('an issue goes to the released repository, on a form that has each field', () => {
  assert.ok(root('release/release.toml').includes(`\nrepository = "${REPOSITORY}"\n`));
  const app = { version: '0.1.0', system: 'iOS 27.0' };
  for (const url of [newIssue('bug', app), newIssue('idea', app), crashIssue({ message: 'a', backtrace: 'b' }, app)]) {
    const { template, title: _, ...fields } = Object.fromEntries(new URL(url).searchParams);
    for (const id of Object.keys(fields)) assert.ok(root(`.github/ISSUE_TEMPLATE/${template}`).includes(`id: ${id}\n`), `${template} has no ${id}`);
  }
});

test('a long crash is cut at a line, so that its address is taken', () => {
  const app = { version: '0.1.0', system: 'iOS 27.0' };
  const report = (backtrace: string) => {
    const url = crashIssue({ message: 'a', backtrace }, app);
    assert.ok(encoded(url).length <= LONGEST, String(encoded(url).length));
    return new URL(url).searchParams.get('report')!;
  };
  assert.equal(encoded("a (b)'!*"), 'a%20%28b%29%27%21%2A');
  assert.equal(report('at b'), 'a\n\nat b');
  const lines = Array.from({ length: 900 }, (_, i) => `at f${i} (main.jsbundle:1:${i})`);
  const [kept, cut] = report(lines.join('\n')).split('\n(cut');
  assert.ok(cut && `a\n\n${lines.join('\n')}`.startsWith(`${kept}\n`) && kept!.length > 2000);
  assert.ok(report('x'.repeat(60_000)).startsWith('a\n'));
});

test('a picture on the computer is named by its caption, one with an address is left', () => {
  assert.equal(picturesNamed('A\n\n![The page](file:///home/a/b.png) and ![](<file:///a b.png>)'), 'A\n\n[Picture: The page] and [Picture: no caption]');
  assert.equal(picturesNamed('![x](https://a.b/c.png)'), '![x](https://a.b/c.png)');
});

test('a picked photo is re-encoded, which leaves where it was taken on the phone', () => {
  assert.deepEqual(reEncodesWithoutLocation.mediaTypes, ['images']);
  assert.equal(reEncodesWithoutLocation.base64, true);
  assert.ok(reEncodesWithoutLocation.quality < 1, 'at quality 1 the Android picker hands over the original bytes, location and all');
});

function memory(on = new Map<string, string>()) {
  const writes: string[] = [];
  const disk: Disk = {
    get: (key) => on.get(key) ?? null,
    set: (key, value) => void (on.get(key) !== value && (writes.push(key), on.set(key, value))),
    remove: (key) => void on.delete(key),
    keys: () => [...on.keys()],
  };
  return { on, writes, pages: keeper(disk, 2) };
}

test('the oldest pages go once there are too many, and what is dropped is gone from the disk', () => {
  const { on, pages } = memory();
  ['a:1', 'a:2', 'b:1'].forEach((page, n) => pages.keep(page, `"${page}"`, n));
  assert.deepEqual(pages.get('b:1'), { data: 'b:1', at: 2 });
  assert.equal(pages.get('a:1'), null);
  on.set('read:a:9', 'one whose place on the list was never written');
  pages.drop((page) => page.startsWith('a:'));
  assert.deepEqual([...on.keys()].filter((k) => k.startsWith('read:')), ['read:b:1']);
  assert.equal(on.get('reads'), '["read:b:1"]');
});

test('the same answer again is not written again, only its time, and a new one brings its own', () => {
  const { writes, pages } = memory();
  pages.keep('a', '[1]', 1);
  writes.length = 0;
  pages.keep('a', '[1]', 2);
  assert.deepEqual(writes, ['reads-again']);
  assert.deepEqual(pages.get('a'), { data: [1], at: 2 });
  pages.keep('a', '[2]', 3);
  assert.deepEqual(pages.get('a'), { data: [2], at: 3 });
});

test('ready for review from a row asks the ones who wait too, and only once they were named', async () => {
  const ada = { id: '1', name: 'Ada', unasked: true }, bob = { id: '2', name: 'Bob', unasked: false };
  const go = async (reviewers: (typeof ada)[], yes: boolean, takes = true) => {
    const did: unknown[] = [];
    const send = async (e: { type: string }) => (did.push(e.type), takes);
    await readyFromRow({ pr: 1, draft: true, reviewers }, async (names) => (did.push(names), yes), (ch) => markReady(ch, send));
    return did;
  };
  assert.deepEqual(await go([bob], true), ['draft']);
  assert.deepEqual(await go([ada, bob], true), ['Ada', 'draft', 'reviewers']);
  assert.deepEqual(await go([ada], false), ['Ada']);
  assert.deepEqual(await go([ada], true, false), ['Ada', 'draft']);
});

test('every reader finds the same caption: the corpus core and the desktop read too', () => {
  const corpus = JSON.parse(readFileSync(new URL('../../../../testdata/captions/corpus.json', import.meta.url), 'utf8')) as { says: string; text: string; caption: string | null }[];
  for (const { says, text, caption } of corpus) {
    const picture = blocks(text).find((b) => b.type === 'image');
    assert.equal(picture && picture.type === 'image' ? (picture.caption ?? null) : undefined, caption, `${says}: ${JSON.stringify(text)}`);
  }
});

test('a chart is found by its text, also in a list, and one the computer drew no picture of is not', () => {
  const row = { href: 'mermaid:flowchart TD\n  A --> B', key: 'k', width: 10, height: 10, dark: null };
  const other = { ...row, href: 'https://a.b/c.png', key: 'o' };
  assert.equal(chartOf([other, row], 'flowchart TD\n  A --> B'), row);
  assert.equal(chartOf([other, row], '  flowchart TD\n    A --> B'), row);
  assert.equal(chartOf([other, row], 'flowchart TD\n  A --> C'), undefined);
  assert.equal(chartOf([other], 'https://a.b/c.png'), undefined);
});

test('a page is dark behind its words only when it says it draws itself dark', () => {
  for (const html of ['<style>:root { color-scheme: light dark; }</style>', '<html style="color-scheme:dark">', "<meta content='dark light' name='color-scheme'>"])
    assert.ok(drawsDark(html), html);
  for (const html of ['<p>black words</p>', '<style>:root{color-scheme:light}</style>dark', '<style>@media (prefers-color-scheme: dark) { p { color: #eee } }</style>', '<meta name="color-scheme" content="light"><p>dark</p>'])
    assert.ok(!drawsDark(html), html);
});

test('what was read before says why it may be old', () => {
  const away = Object.assign(new Error('timeout'), { name: 'Unreachable' });
  assert.equal(oldBecause(away, 'studio'), 'studio is not answering. This is what was read before.');
  assert.equal(oldBecause(new Error('It was removed.')), 'It was removed.');
});

test('a page goes only to places in itself', () => {
  for (const url of ['about:blank', 'about:blank#top']) assert.ok(staysIn(url), url);
  for (const url of ['https://a.test', 'about:blankx', 'about:srcdoc', 'tel:1', 'murdock://pair', 'javascript:1', 'x:about:blank', 'file:///a', ''])
    assert.ok(!staysIn(url), url);
});
