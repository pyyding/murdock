import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

const clean = 'export const g = __DEV__ ? process.env.EXPO_PUBLIC_A : __DEV__ && process.env.EXPO_PUBLIC_B; if (__DEV__) void process.env.EXPO_PUBLIC_C; void process.env.HOME;';

const trap: Record<string, string> = {
  'no-bare-use': 'export const a = (s: { use(): number }) => s.use();',
  'no-tap-gesture': "export { onTapGesture as b } from 'x'; import { onTapGesture } from 'x'; onTapGesture();",
  'no-alert-and-leave': "declare const Alert: { alert: (t: string) => void }, leave: () => void; export const m = () => { Alert.alert('a'); leave(); };",
  'no-bare-scroll': "import { ScrollView } from 'react-native'; export const l = ScrollView;",
  'no-raw-fetch': "export const c = () => fetch('/v1/act');",
  'no-back-after-wait': 'export const i = async (router: { back(): void }) => { await null; router.back(); };',
  'no-asserted-reach': 'export function k(x: { y: number } | null) { const l = () => x!.y; return l; }',
  'env-only-in-dev': 'export const n = __DEV__ ? null : process.env.EXPO_PUBLIC_A;',
  'stack-symbol-means-stack': "export const e = 'square.stack.3d.up';",
  'no-system-ink': "export const j = 'borderedProminent';",
  'no-raw-colour': "export const h = '#1C7A3E';",
  'filled-button-colour': 'declare const tint: (c: string) => void, tones: { good: string }; tint(tones.good);',
  'no-em-dash': "export const f = 'one — two';",
};

test('each trap is caught by its own rule, and clean code by none', () => {
  // Not in src: a check that is killed leaves them, and the next one would lint them as the app's own.
  const dir = mkdtempSync(join(tmpdir(), 'murdock-lint-'));
  const config = join(import.meta.dirname, '../.oxlintrc.json');
  try {
    for (const [rule, code] of Object.entries({ ...trap, clean })) writeFileSync(join(dir, `${rule}.tsx`), code);
    let said = '';
    try {
      said = execFileSync('npx', ['oxlint', '-c', config, '-f', 'json', dir], { encoding: 'utf8' });
    } catch (e) {
      said = (e as { stdout: string }).stdout;
    }
    const found = (JSON.parse(said).diagnostics as { code: string; filename: string }[])
      .filter((d) => d.code.startsWith('murdock('))
      .map((d) => [d.filename.split('/').pop()!.replace('.tsx', ''), /\((.*)\)/.exec(d.code)![1]]);
    assert.deepEqual([...new Set(found.map(([f, r]) => `${f}: ${r}`))].sort(), Object.keys(trap).map((r) => `${r}: ${r}`).sort());
  } finally {
    rmSync(dir, { recursive: true });
  }
});
