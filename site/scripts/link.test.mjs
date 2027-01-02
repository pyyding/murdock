import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { read, shown } from '../src/lib/link.ts';

// The app's own reader is held to the same file (crates/core/tests/oracle_link_pr.rs).
const cases = JSON.parse(readFileSync(new URL('../link-cases.json', import.meta.url), 'utf8'));

test('what the app opens, the page hands over as the app would write it', () => {
  // `shown`: what stands in the headline where that is not the repository's own name.
  for (const { link, as = link, repository, shown: headline = repository, which, host } of cases.opens) {
    assert.deepEqual(read(`pr/${link}`), { url: `${cases.scheme}pr/${as}`, host, repository: headline, which });
  }
});

test('what the app refuses, the page refuses', () => {
  for (const link of [...cases.refused, `github.com/acme/webapp:${'a'.repeat(9000)}`]) assert.equal(read(`pr/${link}`), null, link);
});

test('nothing but a pull request is let through', () => {
  for (const link of [
    '', 'pr', '/pr/github.com/a/b/1', ' pr/github.com/a/b/1', 'PR/github.com/a/b/1', '%70r/github.com/a/b/1',
    'sync/all', 'settings/agents', 'diff/home/ada/app', 'trunk/home/ada/app', 'pair#ggp_1',
    'murdock://pr/github.com/a/b/1', 'javascript:alert(1)', 'https://example.com', '//example.com', 'data:text/html,x',
  ]) assert.equal(read(link), null, link);
});

test('no name makes a sentence with spaces, or hides a part of itself', () => {
  for (const blank of [' ', '\u00a0', '\u2003', '\u3000', '\u2800', '\u3164', '\uffa0', '\u115f', '\u200b', '\u202e', '\u{1d159}']) {
    assert.equal(shown(`a${blank}b`), 'a\ufffdb', blank.codePointAt(0).toString(16));
  }
  assert.equal(shown('feat/ü-é_名#1'), 'feat/ü-é_名#1');
});
