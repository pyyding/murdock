/** Whether the site serves what is in `dist`: fetches three pages and says where they differ. `npm run live [-- ORIGIN]` */
import { readFileSync } from 'node:fs';
import { setTimeout as wait } from 'node:timers/promises';
import links from '../app-links.json' with { type: 'json' };

const PAGES = { '/': 'index.html', '/docs': 'docs.html', '/open': 'open.html' };
/** What Cloudflare puts into a page by itself: the search for agents, and the visitor counter. */
const ADDED = /<meta name="agent:(?:instructions|endpoint|method|documentation)" content="[^"]*"\s*\/?>|<script\b[^>]*\ssrc="https:\/\/static\.cloudflareinsights\.com\/beacon\.min\.js[^"]*"[^>]*><\/script>/g;
const plain = (html: string) => html.replace(ADDED, '').replace(/\s+/g, '');

const origin = (process.argv[2] ?? links.url).replace(/\/+$/, '');

async function differs(path: string, file: string) {
  const answer = await fetch(origin + path, { redirect: 'manual', signal: AbortSignal.timeout(20_000) });
  if (answer.status !== 200) return `${path}: answers ${answer.status}`;
  const [live, built] = [plain(await answer.text()), plain(readFileSync(new URL(`../dist/${file}`, import.meta.url), 'utf8'))];
  if (live === built) return '';
  let at = 0;
  while (live[at] === built[at]) at++;
  const around = (text: string) => JSON.stringify(text.slice(Math.max(0, at - 40), at + 120));
  return `${path}: not the page that was built, from here on (spaces left out)\n  live   ${around(live)}\n  built  ${around(built)}`;
}

for (let tries = 1; ; tries++) {
  const found: string[] = [];
  for (const [path, file] of Object.entries(PAGES)) {
    const said = await differs(path, file).catch((e: Error) => `${path}: ${e.cause ?? e.message}`);
    if (said) found.push(said);
  }
  if (!found.length) {
    console.log(`${origin} serves the three pages as they were built`);
    break;
  }
  // A new version takes a moment to reach every one of Cloudflare's machines.
  if (tries === 4) {
    console.error(found.join('\n'));
    process.exit(1);
  }
  await wait(10_000);
}
