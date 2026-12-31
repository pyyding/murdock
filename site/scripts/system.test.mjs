import test from 'node:test';
import assert from 'node:assert/strict';
import { systemOf } from '../src/components/system.ts';

test('a download is offered only to a computer it runs on', () => {
  for (const [expected, platform, userAgent, maxTouchPoints] of [
    ['mac', 'MacIntel', 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', 0],
    ['linux', 'Linux x86_64', 'Mozilla/5.0 (X11; Linux x86_64)', 0],
    ['linux', 'Linux x86_64', 'Mozilla/5.0 (X11; Linux x86_64)', 10],
    ['', 'MacIntel', 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', 5],
    ['', 'iPhone', 'Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X)', 5],
    ['', 'Win32', 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)', 0],
    ['', 'Linux armv81', 'Mozilla/5.0 (X11; Linux x86_64)', 5],
    ['', 'Linux x86_64', 'Mozilla/5.0 (Linux; Android 16; K)', 5],
    ['', 'Linux x86_64', 'Mozilla/5.0 (X11; CrOS x86_64 14541.0.0)', 0],
    ['', 'Linux aarch64', 'Mozilla/5.0 (X11; Linux aarch64)', 0],
  ]) {
    assert.equal(systemOf({ platform, userAgent, maxTouchPoints }), expected, `${platform}, ${userAgent}`);
  }
});
