import test from 'node:test';
import assert from 'node:assert/strict';
import { Attention } from '../src/components/attention.ts';

test('a steady pointer gets one look, then normal idle motion', () => {
  const gaze = new Attention();
  gaze.enter(0);
  assert.equal(gaze.watching(4999), true);
  assert.equal(gaze.watching(5000), false);
  assert.equal(gaze.watching(20000), false);
  gaze.leave(20100);
  gaze.enter(21000);
  assert.equal(gaze.watching(21000), true);
});

test('two measured returns cause a rest even through more entries', () => {
  const gaze = new Attention();
  for (const t of [0, 900, 1800, 2700, 3600]) {
    gaze.enter(t);
    assert.equal(gaze.watching(t), t < 1800);
    gaze.leave(t + 300);
  }
  gaze.enter(8000);
  assert.equal(gaze.watching(8000), true);
});

test('rapid passes cannot extend a stare forever, settling gets one more look', () => {
  const gaze = new Attention();
  for (let t = 0; t <= 12000; t += 200) {
    gaze.enter(t);
    assert.equal(gaze.watching(t), t < 5000);
    if (t < 12000) gaze.leave(t + 100);
  }
  assert.equal(gaze.watching(13800), true);
  assert.equal(gaze.watching(18800), false);
  assert.equal(gaze.watching(30000), false);
});

test('a brief exit keeps the gaze down and a return extends the hold', () => {
  const gaze = new Attention();
  gaze.enter(0);
  gaze.leave(100);
  assert.equal(gaze.watching(1049), true);
  gaze.enter(1049);
  gaze.leave(1100);
  assert.equal(gaze.watching(3099), true);
  assert.equal(gaze.watching(3100), false);
});
