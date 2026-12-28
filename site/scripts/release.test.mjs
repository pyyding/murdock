import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

test('the release workflow reads every documented Actions variable', () => {
  const read = path => readFileSync(new URL('../../' + path, import.meta.url), 'utf8');
  const workflow = read('.github/workflows/release.yml').replace(/#.*$/gm, '');
  const variables = [...read('docs/release.md').matchAll(/^\| `(\w+)` \| variable \|/gm)];
  assert.ok(variables.length);
  for (const [, name] of variables) {
    assert.match(workflow, new RegExp('\\bvars\\.' + name + '\\b'), name);
  }
});
