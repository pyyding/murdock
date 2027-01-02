/** What may go up. The build finishes `dist` with `finish`, `npm run check` looks at it, and site.yml looks again
 *  beside the deploy token, so this asks for no package. `node scripts/ships.ts [finish | allow]` */
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { site } from '../site.config.ts';

const PICTURES = /\.(png|jpg|webp|avif|svg|ico)$/;
const KINDS = /\.(html|md|txt|xml|png|jpg|webp|avif|svg|ico|woff2|mp4)$/;
const SEARCH = /^pagefind\/(pagefind(-worker)?\.js|pagefind-entry\.json|[\w.-]+\.(pagefind|pf_meta)|(fragment|index)\/[\w.-]+\.pf_(fragment|index))$/;

/** What this checkout knows, so that a build is not believed for saying it itself. */
export interface Known {
  headers: string;
  /** A line for each script: its hash, and the first page or the file it was seen in. */
  scripts: string;
  downloads: string[];
  key: string;
}

const SRC = /[\s/"']src\s*=\s*["']?([^"'\s>]*)/i;

const files = (dist: string) =>
  readdirSync(dist, { recursive: true, withFileTypes: true })
    .filter((f) => !f.isDirectory())
    .map((f) => ({ name: relative(dist, join(f.parentPath, f.name)), plain: f.isFile() }));

const pagesOf = (dist: string) =>
  files(dist).filter((f) => f.plain && f.name.endsWith('.html')).map((f) => ({ name: f.name, html: readFileSync(join(dist, f.name), 'utf8') }));

const unnamed = (dist: string, html: string) =>
  files(dist).map((f) => f.name).filter((name) => PICTURES.test(name) && !html.includes(`/${name}`));

const scripts = (html: string) => [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\s*>/gi)].map(([, tag, body]) => ({ tag: tag!, body: body! }));

const hash = (body: string) => `sha256-${createHash('sha256').update(body).digest('base64')}`;

/** Every script of the built site by its hash, and where it was seen first. */
function seen(dist: string) {
  const found = new Map<string, string>();
  for (const { name, html } of pagesOf(dist).toSorted((a, b) => (a.name < b.name ? -1 : 1))) {
    for (const { tag, body } of scripts(html)) {
      if (!SRC.test(tag) && !/application\/ld\+json/.test(tag) && !found.has(hash(body))) found.set(hash(body), name);
    }
  }
  for (const { name, plain } of files(dist)) if (plain && name.endsWith('.js')) found.set(hash(readFileSync(join(dist, name), 'utf8')), name);
  return found;
}

const listed = (known: Known) => new Map(known.scripts.split('\n').filter(Boolean).map((line) => line.split('  ') as [string, string]));

/** `_headers` as it goes up: the scripts in the pages that the checkout knows are allowed by their hash, and no others. */
const headers = (known: Known) =>
  known.headers.replace('{scripts}', [...listed(known)].filter(([, where]) => where.endsWith('.html')).map(([of]) => `'${of}'`).toSorted().join(' '));

const LOADS = /\.(dmg|pkg|zip|tar(\.\w+)?|tgz|gz|xz|bz2|zst|7z|appimage|deb|rpm|exe|msi|iso|sh)([?#]|$)/i;
const decoded = (text: string) => text.replace(/&#(?:x([\da-f]+)|(\d+));?/gi, (_, hex, n) => String.fromCodePoint(hex ? parseInt(hex, 16) : Number(n))).replaceAll('&amp;', '&');
const address = (link: string) => decoded(link).replace(/[\t\n\r]/g, '').trim().replace(/%([2-7][\da-f])/gi, (_, n) => String.fromCharCode(parseInt(n, 16)));

/** What a person is sent to fetch, and the key they are told to check it with. */
function fetched(name: string, text: string, known: Known) {
  const found: string[] = [];
  const away = (link: string) => /^(\w+:)?[/\\]{2}/.test(link) && !known.downloads.includes(link);
  const links = [...text.matchAll(/[\s/"']href\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi)].map(([, link]) => link!.replace(/^["']|["']$/g, ''));
  for (const link of links) if (/&(?!amp;|#)/.test(link)) found.push(`${name}: a link written so that it does not read as what it is: ${link}`);
  const written = [...text.matchAll(/(?:https?:)?\/\/[^\s"'<>()`]+/gi)].map(([link]) => link);
  const told = [...text.matchAll(/<a\b((?:"[^"]*"|'[^']*'|[^>"'])*)>([\s\S]*?)<\/a\s*>/gi)]
    .filter(([, , words]) => /download/i.test(decoded(words!.replace(/<[^>]*>/g, ''))))
    .map(([, tag]) => tag!.match(/href\s*=\s*["']?([^"'\s>]*)/i)?.[1] ?? '');
  for (const link of new Set([...[...links, ...written].map(address).filter((l) => LOADS.test(l)), ...told.map(address)])) {
    if (away(link)) found.push(`${name}: a download that is none of this release's (site.config.ts): ${link}`);
  }
  const words = decoded(text.replace(/<[^>]*>/g, ''));
  const keys = [...words.matchAll(/RW[QRST][\w+/]{53}/g), ...words.matchAll(/minisign\b[^\n]*?\s-P\s*(\S+)/g)].map((m) => m[1] ?? m[0]);
  for (const key of new Set(keys)) if (key !== known.key) found.push(`${name}: a key that is not the one in release/release.toml: ${key}`);
  if (/http-equiv\s*=\s*["']?\s*refresh/i.test(decoded(text))) found.push(`${name}: sends its reader on to another page by itself`);
  return found;
}

export function finish(dist: string, known: Known) {
  for (const { name } of files(dist)) if (name.startsWith('pagefind/') && !SEARCH.test(name)) rmSync(join(dist, name));
  const html = pagesOf(dist).map((p) => p.html).join('\n');
  // Astro leaves the picture each smaller one was made from, a draft page's too.
  for (const name of unnamed(dist, html)) if (name.startsWith('_astro/')) rmSync(join(dist, name));
  writeFileSync(join(dist, '_headers'), headers(known));
}

export function wrong(dist: string, known: Known): string[] {
  const pages = pagesOf(dist);
  const html = pages.map((p) => p.html).join('\n');
  const found: string[] = [];
  for (const { name, plain } of files(dist)) {
    if (!plain) found.push(`${name}: not a plain file`);
    else if (/(^|\/)\./.test(name)) found.push(`${name}: a name that starts with a dot does not go up`);
    else if (name !== '_headers' && !KINDS.test(name) && !SEARCH.test(name)) found.push(`${name}: not a kind of file the site has (KINDS in scripts/ships.ts)`);
  }
  for (const name of unnamed(dist, html)) found.push(`${name}: no page shows this picture`);
  for (const page of pages) {
    for (const { tag } of scripts(page.html)) {
      const src = tag.match(SRC)?.[1];
      if (src !== undefined && !/^\/(?![/\\])/.test(src)) found.push(`${page.name}: a script from another address: ${src}`);
    }
  }
  for (const { name, plain } of files(dist)) {
    if (plain && /\.(html|md|txt|xml)$/.test(name)) found.push(...fetched(name, readFileSync(join(dist, name), 'utf8'), known));
  }
  if (!pages.find((p) => p.name === 'docs/start.html')?.html.includes(known.key)) found.push('docs/start.html: does not name the key a download is checked with');
  const allowed = listed(known);
  for (const [of, where] of seen(dist)) {
    if (!allowed.has(of)) found.push(`${where}: a script that is not in scripts/allowed.txt. Is it the change you made? \`npm run allow\``);
  }
  if (!pages.length) found.push('no pages');
  const up = existsSync(join(dist, '_headers')) ? readFileSync(join(dist, '_headers'), 'utf8') : '';
  if (up !== headers(known)) found.push('_headers: not public/_headers with the hashes in scripts/allowed.txt');
  // Cloudflare leaves out a longer line and says so only in the deploy's log.
  if (up.split('\n').some((line) => line.length >= 2000)) found.push('_headers: a line of 2000 characters or more is left out by Cloudflare');
  return found;
}

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8');
const LIST = new URL('./allowed.txt', import.meta.url);

export const known = (): Known => ({
  headers: read('../public/_headers'),
  scripts: existsSync(LIST) ? read('./allowed.txt') : '',
  downloads: Object.values(site.downloads).filter(Boolean),
  key: read('../../release/release.toml').match(/^public_key = "(.+)"$/m)![1]!,
});

if (process.argv[1] && realpathSync(process.argv[1]) === import.meta.filename) {
  const dist = new URL('../dist', import.meta.url).pathname;
  const [what, more] = process.argv.slice(2);
  if (what === 'finish') finish(dist, known());
  else if (what === 'allow') {
    const all = new Map([...(more ? listed(known()) : []), ...seen(dist)]);
    writeFileSync(LIST, [...all].map(([of, where]) => `${of}  ${where}\n`).toSorted().join(''));
  } else {
    const found = wrong(dist, known());
    if (found.length) {
      console.error(found.join('\n'));
      process.exit(1);
    }
  }
}
