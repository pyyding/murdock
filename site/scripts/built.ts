import { globSync, existsSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import links from '../app-links.json' with { type: 'json' };
import { known, wrong } from './ships.ts';

const dist = new URL('../dist', import.meta.url).pathname;
const media = new URL('../src/content/docs/media', import.meta.url).pathname;
const pages = new Map(globSync('**/*.html', { cwd: dist }).map((f) => [f, readFileSync(join(dist, f), 'utf8')]));

/** The file an address is served from, the way `html_handling` in wrangler.jsonc finds it. */
const fileOf = (path: string) =>
  [path, `${path}.html`, join(path, 'index.html')]
    .map((p) => p.replace(/^\//, ''))
    .find((p) => p && existsSync(join(dist, p)) && /\.\w+$/.test(p));

const broken = wrong(dist, known());
const appOrigin = (process.env.MURDOCK_SITE_URL?.trim() || links.url).replace(/\/+$/, '');
for (const path of [links.artifacts, links.agents, ...Object.values(links.stacks)]) {
  const url = new URL(path, links.url);
  const target = fileOf(url.pathname);
  if (target && !pages.get(target)?.includes(`<link rel="canonical" href="${appOrigin}${url.pathname}">`)) {
    broken.push(`The built guide and app disagree on the address of ${url.pathname}`);
  }
  const id = url.hash.slice(1);
  if (!path.startsWith('/docs/') || !target || !pages.has(target) || (id && !pages.get(target)?.includes(`<h2 id="${id}"`))) {
    broken.push(`Broken help link ${path}`);
  }
}
const opens = links.open.slice(1);
const page = pages.get(`${opens}.html`) ?? '';
if (!page.includes('<meta name="robots" content="noindex"')) broken.push(`${links.open}: no page, or one that search engines keep`);
if (/<(?:script|img|iframe)[^>]* src=|https?:\/\/[^"]*\.(?:js|css)\b/.test(page)) broken.push(`${links.open}: asks for more than its fonts and icon`);
for (const list of ['sitemap.xml', 'llms.txt', 'llms-full.txt']) {
  if (readFileSync(join(dist, list), 'utf8').split(`${appOrigin}${links.open}`).slice(1).some((after) => !/^[\w-]/.test(after))) broken.push(`${list}: names ${links.open}`);
}
const cards = new Set<string>();
for (const [file, html] of pages) {
  if (file === '404.html' || file.startsWith('demo/')) continue;
  const meta = new Map([...html.matchAll(/<meta (?:name|property)="([^"]+)" content="([^"]*)"/g)].map(([, key, value]) => [key, value]));
  const image = meta.get('og:image');
  if (!image || !URL.canParse(image) || !image.startsWith('https://') || image !== meta.get('twitter:image')) {
    broken.push(`${file}: missing or inconsistent social image URL`);
    continue;
  }
  const path = new URL(image).pathname;
  if (cards.has(path)) broken.push(`${file}: repeated social image ${path}`);
  cards.add(path);
  const png = join(dist, path);
  if (!existsSync(png)) {
    broken.push(`${file}: missing social image ${path}`);
    continue;
  }
  const data = readFileSync(png);
  if (data.length < 24 || data.toString('ascii', 1, 4) !== 'PNG' || data.readUInt32BE(16) !== 1200 || data.readUInt32BE(20) !== 630) {
    broken.push(`${file}: expected a 1200 × 630 PNG`);
  }
  if (!meta.get('og:image:alt') || meta.get('og:image:alt') !== meta.get('twitter:image:alt') ||
      meta.get('twitter:card') !== 'summary_large_image' || !meta.get('description') ||
      meta.get('description') !== meta.get('og:description') || meta.get('description') !== meta.get('twitter:description')) {
    broken.push(`${file}: check the share description, image alt text and card type`);
  }
}

for (const file of ['docs/reference/cli.html', 'docs/reference/cli.md']) {
  if (/(-browser\b|browser install DIR)/.test(readFileSync(join(dist, file), 'utf8'))) {
    broken.push(`${file}: private browser command in the public reference`);
  }
}
for (const [file, html] of pages) {
  const here = `/${file.replace(/(^|\/)index\.html$/, '$1').replace(/\.html$/, '')}`;
  for (const [, raw] of html.matchAll(/\s(?:href|src)="([^"]*)"/g)) {
    const to = new URL(raw!.replaceAll('&amp;', '&'), `https://site${here}`);
    if (to.host !== 'site') continue;
    const target = fileOf(decodeURIComponent(to.pathname));
    const id = decodeURIComponent(to.hash.slice(1));
    if (!target) broken.push(`${file}: ${raw} is not there`);
    else if (id && !pages.get(target)?.includes(` id="${id}"`)) broken.push(`${file}: ${raw} has no such heading`);
  }
}

for (const [file, html] of pages) {
  if (!file.startsWith('docs')) continue;
  for (const [img, width] of html.replaceAll(/<table>.*?<\/table>/gs, '').matchAll(/<img [^>]*\bwidth="(\d+)"[^>]*>/g)) {
    if (Number(width) > 720 && !/ srcset="[^"]* 720w,/.test(img)) broken.push(`${file}: a picture comes only in its full size: ${img}`);
    const widest = img.match(/ srcset="[^"]*?([^ ",]+) \d+w"/)?.[1];
    const taken = widest?.match(/\/_astro\/([\w-]+)\.[\w-]+_\w+\.webp$/)?.[1];
    if (widest && (!taken || statSync(join(dist, widest)).size !== statSync(join(media, `${taken}.webp`)).size)) {
      broken.push(`${file}: the widest picture is made again rather than sent as taken: ${widest}`);
    }
  }
}

const reading = [...pages].filter(([file]) => file.startsWith('docs') || file === 'changelog.html');
const every = reading.map(([file]) => `/${file.replace(/\.html$/, '')}`);
for (const [file, html] of reading) {
  // Not in a closed <details>: only a browser that knows ::details-content can open one from CSS.
  const side = html.replaceAll(/<details.*?<\/details>/gs, '').match(/<div class="pages rail".*?<\/nav>/s)?.[0] ?? '';
  const menu = html.match(/<details class="menu".*?<\/details>/s)?.[0] ?? '';
  for (const [where, tree] of [['sidebar', side], ['menu', menu]]) {
    const missing = every.filter((path) => !tree!.includes(`href="${path}"`));
    if (missing.length) broken.push(`${file}: the ${where} lacks ${missing.join(' ')}`);
    if (tree!.split('aria-current="page"').length !== 2) broken.push(`${file}: the ${where} does not mark the page you are on`);
  }
}

for (const dark of globSync('*-dark.webp', { cwd: media })) {
  const name = dark.replace('-dark.webp', '');
  for (const [file, html] of pages) {
    const shown = (of: string, look: string) => [...html.matchAll(/<img [^>]*>/g)].filter(([img]) => img.includes(`/${of}.`) && img.includes(look) && img.includes('loading="lazy"')).length;
    const lights = html.split(new RegExp(`<img [^>]*/${name}\\.`)).length - 1;
    if (lights !== shown(name, 'if-light') || lights !== shown(`${name}-dark`, 'if-dark')) broken.push(`${file}: ${name} needs its light and its dark picture`);
  }
}

const text = (html: string) =>
  html.replaceAll('&#10;', '\n').replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&quot;', '"').replaceAll('&amp;', '&');
let prompts = 0;
for (const [file, html] of pages) {
  const shown = [...html.matchAll(/<figure class="prompt">.*?<code>([\s\S]*?)<\/code>/g)].map(([, code]) => text(code!));
  const md = join(dist, file.replace(/html$/, 'md'));
  const markdown = existsSync(md) ? readFileSync(md, 'utf8') : '';
  if (/\]\(\//.test(markdown)) broken.push(`${file}: a link in copied Markdown needs the site address`);
  const written = [...markdown.matchAll(/^```prompt.*\n([\s\S]*?)\n```$/gm)].map(([, code]) => code!);
  if (shown.join('\0') !== written.join('\0')) broken.push(`${file}: a prompt differs from the one in the page's .md`);
  prompts += shown.length;
}

if (broken.length) {
  console.error([...new Set(broken)].join('\n'));
  process.exit(1);
}
console.log(`${pages.size} pages, every link between them works, ${prompts} prompts copy what they say`);
