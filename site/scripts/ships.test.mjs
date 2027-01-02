import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { finish, wrong } from '../scripts/ships.ts';

const HEADERS = "/*\n  Content-Security-Policy: script-src 'self' {scripts}\n";
const KEY = `RWT${'k'.repeat(53)}`;
const LINUX = 'https://example.com/v1/linux.tar.gz';
const ONE = 'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI=';
const KNOWN = {
  headers: HEADERS, key: KEY, downloads: [LINUX],
  scripts: `${ONE}  index.html\nsha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=  pagefind/pagefind.js\n`,
};
const SITE = {
  '_headers': HEADERS,
  'index.html': '<script>alert(1)</script><script type="application/ld+json">{}</script><script src="/pagefind/pagefind.js"></script><img src="/_astro/a.1.webp">',
  '_astro/a.1.webp': '', '_astro/draft.2.webp': '', 'docs/start.md': '',
  'docs/start.html': `<a href="${LINUX}">Download</a><a href="/docs">Downloads</a><pre>minisign -Vm SUMS <b>-P</b> <i>${KEY}</i></pre>`, 'robots.txt': '',
  'pagefind/pagefind.js': '', 'pagefind/pagefind-ui.js': '', 'pagefind/pagefind-ui.css': '', 'pagefind/pagefind-entry.json': '',
  'pagefind/wasm.en.pagefind': '', 'pagefind/index/en_1.pf_index': '',
};

function built(t, more = {}) {
  const dist = mkdtempSync(join(tmpdir(), 'ships-'));
  t.after(() => rmSync(dist, { recursive: true }));
  const add = (files) => {
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(dirname(join(dist, name)), { recursive: true });
      writeFileSync(join(dist, name), text);
    }
  };
  add(SITE);
  finish(dist, KNOWN);
  add(more);
  return dist;
}

test('the build leaves out what no page uses, and allows the scripts in the pages by their hash', (t) => {
  const dist = built(t);
  assert.deepEqual(wrong(dist, KNOWN), []);
  for (const name of ['_astro/draft.2.webp', 'pagefind/pagefind-ui.js', 'pagefind/pagefind-ui.css']) assert.ok(!existsSync(join(dist, name)), name);
  assert.equal(readFileSync(join(dist, '_headers'), 'utf8'), HEADERS.replace('{scripts}', `'${ONE}'`));
});

test('nothing else goes up', (t) => {
  for (const name of [
    '.env', '.well-known/x.txt', 'docs/.DS_Store', 'notes', 'key.pem', '_redirects', 'a.js', 'a.css', 'a.js.map', 'data.json', 'old.html~',
    'pagefind/other.js', 'docs/pagefind/pagefind.js', 'unused.png', '_astro/draft.2.webp',
  ]) {
    const found = wrong(built(t, { [name]: '' }), KNOWN);
    assert.equal(found.length, 1, name);
    assert.ok(found[0].startsWith(`${name}: `), found[0]);
  }
  const linked = built(t);
  symlinkSync('/etc/hostname', join(linked, 'robots2.txt'));
  assert.deepEqual(wrong(linked, KNOWN), ['robots2.txt: not a plain file']);
});

test('no page takes a script from another address, and no header is changed', (t) => {
  for (const src of ['"https://example.com/a.js"', "'//example.com/a.js'", 'https://example.com/a.js', '"/\\example.com/a.js"', '"data:,1"']) {
    assert.match(wrong(built(t, { 'a.html': `<SCRIPT async src=${src}></script>` }), KNOWN).join(), /^a.html: a script from another address/, src);
  }
  for (const tag of ['<script/src="//example.com/a.js">', '<script type="module"src="//example.com/a.js">']) {
    assert.match(wrong(built(t, { 'a.html': `${tag}</script>` }), KNOWN).join(), /^a.html: a script from another address/, tag);
  }
  for (const [name, text] of [['a.html', '<script>alert(2)</script>'], ['pagefind/pagefind.js', 'alert(2)']]) {
    const dist = built(t, { [name]: text });
    finish(dist, KNOWN);
    assert.match(wrong(dist, KNOWN).join(), new RegExp(`^${name}: a script that is not in`), name);
    assert.equal(readFileSync(join(dist, '_headers'), 'utf8'), HEADERS.replace('{scripts}', `'${ONE}'`));
  }
  assert.match(wrong(built(t, { _headers: '/*\n' }), KNOWN).join(), /^_headers: not/);
  assert.match(wrong(built(t), { ...KNOWN, headers: HEADERS + '/x\n  A: b\n' }).join(), /^_headers: not/);
});

test('no page or text leads to a download that is not ours, or names another key', (t) => {
  const other = `RWQ${'x'.repeat(53)}`;
  for (const [name, text] of [
    ['a.html', '<a href="https://evil.example/linux.tar.gz">get it</a>'], ['a.html', "<a class=x href='//evil.example/m.dmg?x=1'>get it</a>"],
    ['a.html', '<a href=https://evil.example/get>Download for <b>Linux</b></a>'], ['a.html', '<a title="a > b" href="https://evil.example/get">Download</a>'],
    ['a.html', '<a href="https://evil.example/m&#46;dmg">get it</a>'], ['a.html', '<a href="https://evil.example/m&#46dmg">get it</a>'], ['a.html', '<a href="https://evil.example/m&period;dmg">get it</a>'],
    ['a.html', '<a href="https://evil.example/m%2Edmg">get it</a>'], ['a.html', '<a href="https://evil.example/m.d\tmg">get it</a>'],
    ['a.html', '<svg><a xlink:href="x" href="https://evil.example/m.pkg">get it</a></svg>'],
    ['a.md', 'Get https://evil.example/linux.tar.gz'], ['a.txt', 'curl https://evil.example/install.sh'],
    ['a.html', `<pre>minisign -Vm SUMS -P ${other}</pre>`], ['a.html', `<pre>RWQ<b>${'x'.repeat(53)}</b></pre>`], ['a.md', `-P ${KEY}\nor ${other}`],
    ['a.html', '<pre>minisign -Vm SUMS <b>-P</b> <i>short</i></pre>'],
    ['a.html', '<meta content="0;url=/x" http-equiv="refresh">'],
  ]) assert.equal(wrong(built(t, { [name]: text }), KNOWN).length, 1, text);
  assert.match(wrong(built(t, { 'docs/start.html': '' }), KNOWN).join(), /^docs\/start.html: does not name the key/);
});
