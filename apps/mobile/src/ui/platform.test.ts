import assert from 'node:assert/strict';
import { existsSync, readdirSync } from 'node:fs';
import { test } from 'node:test';

test('Metro cannot pick a shared .ts file before the Android .tsx implementation', () => {
  const ui = new URL('./', import.meta.url);
  for (const file of readdirSync(ui).filter(name => name.endsWith('.android.tsx'))) {
    const earlier = file.replace('.android.tsx', '.ts');
    assert.equal(existsSync(new URL(earlier, ui)), false, `Rename ${earlier} to .tsx so Android loads ${file}`);
  }
});
