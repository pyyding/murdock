import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { pixelsOf, pointsOf } from './pictures.mjs';

const media = new URL('../src/content/docs/media/', import.meta.url);
// The two with a page open beside the pull request need the room.
const WIDER = { wide: 1720, window: 1600 };
const pictures = readdirSync(media).filter((f) => f.endsWith('.webp'));

test('every docs picture is taken at twice the pixels, at one of the set sizes', () => {
  assert.ok(pictures.length > 0);
  for (const name of pictures) {
    const { width, height } = pointsOf(readFileSync(new URL(name, media)), name);
    if (name.startsWith('phone-')) assert.deepEqual([width, height], [402, 874], name);
    else assert.ok(width <= (WIDER[name.replace(/(-dark)?\.webp$/, '')] ?? 1280), `${name} is ${width} points wide`);
  }
});

test('a dark picture is the size of its light one, so a change of theme moves nothing', () => {
  for (const name of pictures.filter((f) => f.endsWith('-dark.webp'))) {
    const size = (file) => pointsOf(readFileSync(new URL(file, media)), file);
    assert.deepEqual(size(name), size(name.replace('-dark.webp', '.webp')), name);
  }
});

test('what is no picture has no size, and an odd one is refused', () => {
  assert.equal(pixelsOf(Buffer.from('not a picture')), null);
  assert.throws(() => pointsOf(Buffer.from('RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f\x02\0\0\0'), 'odd.webp'), /twice the pixels/);
});
