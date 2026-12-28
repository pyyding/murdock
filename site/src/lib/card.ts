import { resolve } from 'node:path';
import sharp from 'sharp';
import { site } from '../../site.config';

const fontfile = resolve('src/assets/fonts/space-grotesk-bold.ttf');
const svg = (body: string) => Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630">${body}</svg>`);

async function background() {
  const mask = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="560" height="560">
    <radialGradient id="fade"><stop offset="70%" stop-color="white"/><stop offset="100%" stop-color="white" stop-opacity="0"/></radialGradient>
    <rect width="560" height="560" fill="url(#fade)"/></svg>`);
  const dog = await sharp('src/assets/dog.jpg').resize(560).modulate({ saturation: 1.2 })
    .linear([.94, 1.02, 1.1], [-13, -13, -13]).composite([{ input: mask, blend: 'dest-in' }]).png().toBuffer();
  return sharp(svg(`<radialGradient id="sky" cx="25%" cy="50%" r="75%">
    <stop stop-color="#203446"/><stop offset="1" stop-color="#060b10"/>
  </radialGradient><rect width="1200" height="630" fill="url(#sky)"/>`))
    .composite([{ input: dog, top: 24, left: -12, blend: 'screen' }]).png().toBuffer();
}

const backdrop = background();
function label(value: string, size: number, color = '#edf3f8') {
  const escaped = value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll("'", '’');
  return sharp({ text: { text: `<span foreground="${color}">${escaped}</span>`, font: `Space Grotesk Bold ${size}`, fontfile, rgba: true } });
}

async function headline(title: string, size: number) {
  const words = title.replace(/\b(pull requests?|access token)\b/gi, phrase => phrase.replace(' ', '\u00a0')).split(' ');
  const widths = await Promise.all(words.map(async word => (await label(word, size).metadata()).width));
  function wrap(limit: number) {
    const lines: string[] = [];
    let line = '';
    let used = 0;
    for (const [i, word] of words.entries()) {
      const width = widths[i]!;
      if (line && used + width > limit) {
        lines.push(line);
        line = '';
        used = 0;
      }
      line += (line ? ' ' : '') + word;
      used += width + size * .29;
    }
    return [...lines, line];
  }
  let lines = wrap(595);
  for (let limit = 585; limit > 250; limit -= 10) {
    const narrower = wrap(limit);
    if (narrower.length > lines.length) break;
    lines = narrower;
  }
  return label(lines.join('\n'), size).png().toBuffer({ resolveWithObject: true });
}

export async function card(title?: string, section = 'Docs') {
  const heading = title ?? site.name;
  let size = title ? 70 : 124;
  let type = await headline(heading, size);
  while (type.info.width > 606 || type.info.height > 370) {
    size -= 4;
    if (size < 32) throw new Error(`Share title does not fit: ${heading}`);
    type = await headline(heading, size);
  }
  const eyebrow = title ? `${site.name}   /   ${section}` : site.tagline;
  const tag = await label(eyebrow, title ? 32 : 46, '#b9cddd').png().toBuffer();
  const top = Math.round((630 - type.info.height) / 2);
  const layers = [
    { input: type.data, left: 520, top: title ? top + 32 : top - 48 },
    { input: tag, left: 522, top: title ? top - 42 : top + 75 },
  ];
  if (!title) {
    const hosts = await label('Bitbucket Cloud   ·   GitHub   ·   GitLab', 28, '#a3b8c9').png().toBuffer();
    layers.push({ input: hosts, left: 522, top: top + 165 });
  }
  const png = await sharp(await backdrop).composite(layers).removeAlpha().png().toBuffer();
  return new Response(new Uint8Array(png), { headers: { 'Content-Type': 'image/png' } });
}
