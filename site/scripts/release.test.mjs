import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { filesOf } from '../site.config.ts';

const read = path => readFileSync(new URL('../../' + path, import.meta.url), 'utf8');

test('the release workflow reads every documented Actions variable', () => {
  const workflow = read('.github/workflows/release.yml').replace(/#.*$/gm, '');
  const variables = [...read('docs/release.md').matchAll(/^\| `(\w+)` \| variable \|/gm)];
  assert.ok(variables.length);
  for (const [, name] of variables) {
    assert.match(workflow, new RegExp('\\bvars\\.' + name + '\\b'), name);
  }
});

test('the downloads are the files a release makes, where it puts them', () => {
  const folder = read('release/release.toml').match(/^files_url = "(.+)"$/m)[1].replace('{version}', '1.2.3');
  const made = (script, name) => {
    assert.ok(read(script).includes(`"$OUT/${name}"`), `${script} makes no ${name}`);
    return `${folder}/${name.replace('$VERSION', '1.2.3').replace('$ARCH', 'x86_64')}`;
  };
  assert.deepEqual(filesOf('1.2.3'), {
    macos: made('scripts/release-macos.sh', 'Murdock-$VERSION.dmg'),
    linux: made('scripts/release-linux.sh', 'murdock-$VERSION-linux-$ARCH.tar.gz'),
  });
});
