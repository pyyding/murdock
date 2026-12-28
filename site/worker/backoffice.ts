import { site } from '../site.config';
import type { Env } from './env';
import { hasSession, NO_SESSION, sameSecret, sender, sessionCookie } from './guard';
import { Html, html } from './html';
import { css } from './style';

const PAGE = 100;
const STATUSES = ['new', 'seen', 'done'] as const;
type Status = (typeof STATUSES)[number];
const isStatus = (s: unknown): s is Status => STATUSES.includes(s as Status);
const MOST_FORM_BYTES = 10_000;
const declaresAtMost = (request: Request, bytes: number) => Number(request.headers.get('Content-Length') ?? NaN) <= bytes;

export async function backoffice(request: Request, env: Env): Promise<Response> {
  const secret = env.ADMIN_SECRET;
  if (!secret || secret.length < 20) {
    return page('Not set up', html`<h1>Not set up</h1><p>Set ADMIN_SECRET, at least 20 characters. site/README.md says how.</p>`, 503);
  }
  const url = new URL(request.url);
  const path = url.pathname.slice('/backoffice'.length).replace(/\/$/, '');
  const now = Date.now();

  if (request.method === 'POST') {
    if (request.headers.get('Origin') !== url.origin) return page('Refused', html`<h1>That form is not ours.</h1>`, 403);
    if (!declaresAtMost(request, MOST_FORM_BYTES)) return page('Refused', html`<h1>That is too much.</h1>`, 413);
    const form = await request.formData().catch(() => new FormData());
    if (path === '/login') return login(request, env, secret, String(form.get('secret') ?? ''), now);
    if (path === '/logout') return go('/backoffice', NO_SESSION);
    if (!(await hasSession(request, secret, now))) return loginPage('Log in again: the session ended.', 401);
    return change(env.DB, path, form);
  }
  if (request.method !== 'GET' && request.method !== 'HEAD') return new Response(null, { status: 405, headers: { Allow: 'GET, HEAD, POST' } });
  if (!(await hasSession(request, secret, now))) return loginPage();

  const [, section = 'feedback', id] = path.split('/');
  const asked = url.searchParams.get('status');
  const status = isStatus(asked) ? asked : null;
  const before = Number(url.searchParams.get('before')) || Number.MAX_SAFE_INTEGER;
  if (section === 'feedback' && !id) return feedbackList(env.DB, status, before);
  if (section === 'crashes' && !id) return crashList(env.DB, status);
  if (section === 'crashes' && id) return crashGroup(env.DB, id);
  if (section === 'report' && id) return reportPage(env.DB, id);
  return nothing();
}

async function login(request: Request, env: Env, secret: string, given: string, now: number): Promise<Response> {
  const { success } = await env.LOGIN_LIMIT.limit({ key: sender(request) });
  if (!success) return loginPage('Too many tries. Wait a minute.', 429);
  if (!(await sameSecret(given, secret))) return loginPage('That is not it.', 401);
  return go('/backoffice', await sessionCookie(secret, now));
}

const loginPage = (problem?: string, status = 200) =>
  page(
    'Log in',
    html`<form class="login" method="post" action="/backoffice/login">
      <label for="secret">${problem ?? `${site.name} backoffice`}</label>
      <input id="secret" name="secret" type="password" autocomplete="current-password" required autofocus />
      <button>Log in</button>
    </form>`,
    status,
  );

async function change(db: D1Database, path: string, form: FormData): Promise<Response> {
  const id = form.get('id');
  const fingerprint = form.get('fingerprint');
  const [column, value] = typeof id === 'string' ? ['id', id] : ['fingerprint', fingerprint];
  if (typeof value !== 'string' || !value) return nothing();

  const kind = await db.prepare(`SELECT kind FROM reports WHERE ${column} = ? LIMIT 1`).bind(value).first<string>('kind');
  if (path === '/delete') {
    await db.prepare(`DELETE FROM reports WHERE ${column} = ?`).bind(value).run();
  } else if (path === '/status') {
    const status = form.get('status');
    if (!isStatus(status)) return nothing();
    await db.prepare(`UPDATE reports SET status = ? WHERE ${column} = ?`).bind(status, value).run();
  } else {
    return nothing();
  }
  return go(kind === 'crash' ? '/backoffice/crashes' : '/backoffice');
}

const actions = (field: 'id' | 'fingerprint', value: string, all = false) => html`<div class="actions">
  <form method="post" action="/backoffice/status">
    <input type="hidden" name="${field}" value="${value}" />
    <button name="status" value="done">${all ? 'All done' : 'Done'}</button>
    <button name="status" value="new">Back to new</button>
  </form>
  <details>
    <summary>Delete${all && ' all'}…</summary>
    <form method="post" action="/backoffice/delete">
      <input type="hidden" name="${field}" value="${value}" />
      <button class="danger">Delete for good</button>
    </form>
  </details>
</div>`;

async function feedbackList(db: D1Database, status: Status | null, before: number): Promise<Response> {
  const { results } = await db
    .prepare(
      `SELECT id, status, received_at, version, platform, email, substr(message, 1, 200) AS message FROM reports
       WHERE kind = 'feedback' AND (?1 IS NULL OR status = ?1) AND received_at < ?2 ORDER BY received_at DESC LIMIT ?3`,
    )
    .bind(status, before, PAGE)
    .all<{ id: string; status: Status; received_at: number; version: string; platform: string; email: string | null; message: string }>();
  const oldest = results.length === PAGE && results.at(-1)?.received_at;
  return page(
    'Feedback',
    html`${filters('/backoffice', status)}
      <ul>
        ${results.map(
          (r) => html`<li><a href="/backoffice/report/${r.id}" class="${r.status}">
            <b>${r.message}</b><span class="soft">${when(r.received_at)}</span>
            <span class="soft">${r.version} · ${r.platform}${r.email && ` · ${r.email}`}${r.status === 'done' && ' · done'}</span>
          </a></li>`,
        )}
      </ul>
      ${!results.length && html`<p class="soft">Nothing here.</p>`}
      ${oldest && html`<p><a href="/backoffice?before=${oldest}${status && `&status=${status}`}">Older</a></p>`}`,
    200,
    'feedback',
  );
}

async function crashList(db: D1Database, status: Status | null): Promise<Response> {
  // SQLite gives the bare columns of the row that max() picked, so the title is the latest one's.
  const { results } = await db
    .prepare(
      `SELECT fingerprint, count(*) AS count, max(received_at) AS last, substr(message, 1, 200) AS message,
              group_concat(DISTINCT version) AS versions, group_concat(DISTINCT platform) AS platforms,
              sum(status = 'new') AS fresh, min(status = 'done') AS done
       FROM reports WHERE kind = 'crash' AND (?1 IS NULL OR status = ?1)
       GROUP BY fingerprint ORDER BY last DESC LIMIT ?2`,
    )
    .bind(status, PAGE)
    .all<{ fingerprint: string; count: number; last: number; message: string; versions: string; platforms: string; fresh: number; done: number }>();
  return page(
    'Crashes',
    html`${filters('/backoffice/crashes', status)}
      <ul>
        ${results.map(
          (g) => html`<li><a href="/backoffice/crashes/${g.fingerprint}" class="${g.fresh ? 'new' : ''}">
            <b>${g.message || 'No message'}</b><span>${g.count}×</span>
            <span class="soft">${list(g.versions)} · ${list(g.platforms)}${!!g.done && ' · done'}</span><span class="soft">${when(g.last)}</span>
          </a></li>`,
        )}
      </ul>
      ${!results.length && html`<p class="soft">Nothing here.</p>`}`,
    200,
    'crashes',
  );
}

const filters = (path: string, now: Status | null) => html`<nav class="filters">
  ${[null, ...STATUSES].map(
    (s) => html`<a href="${path}${s && `?status=${s}`}"${s === now && html` aria-current="page"`}>${s ? s[0]!.toUpperCase() + s.slice(1) : 'All'}</a>`,
  )}
</nav>`;

async function crashGroup(db: D1Database, fingerprint: string): Promise<Response> {
  const { results } = await db
    .prepare(
      `SELECT id, received_at, version, platform, os, email, message, backtrace FROM reports
       WHERE fingerprint = ? ORDER BY received_at DESC LIMIT ?`,
    )
    .bind(fingerprint, PAGE)
    .all<{ id: string; received_at: number; version: string; platform: string; os: string; email: string | null; message: string; backtrace: string }>();
  const latest = results[0];
  if (!latest) return nothing();
  await db.prepare(`UPDATE reports SET status = 'seen' WHERE fingerprint = ? AND status = 'new'`).bind(fingerprint).run();
  return page(
    'Crash',
    html`<h1>${latest.message || 'No message'}</h1>
      ${actions('fingerprint', fingerprint, true)}
      <h2>Latest backtrace</h2>
      <pre>${latest.backtrace}</pre>
      <h2>${results.length === PAGE ? `The last ${PAGE}` : results.length} ${results.length === 1 ? 'report' : 'reports'}</h2>
      <ul>
        ${results.map(
          (r) => html`<li><a href="/backoffice/report/${r.id}">
            <b>${r.version} · ${r.platform} ${r.os}${r.email && ` · ${r.email}`}</b><span class="soft">${when(r.received_at)}</span>
          </a></li>`,
        )}
      </ul>`,
    200,
    'crashes',
  );
}

async function reportPage(db: D1Database, id: string): Promise<Response> {
  const r = await db.prepare('SELECT * FROM reports WHERE id = ?').bind(id).first<{
    id: string; kind: 'feedback' | 'crash'; status: Status; received_at: number; at: string; version: string; commit_sha: string;
    platform: string; os: string; arch: string; email: string | null; message: string; log: string | null;
    thread: string | null; backtrace: string | null; fingerprint: string | null;
  }>();
  if (!r) return nothing();
  if (r.status === 'new') await db.prepare(`UPDATE reports SET status = 'seen' WHERE id = ?`).bind(id).run();
  const crash = r.kind === 'crash';
  return page(
    crash ? 'Crash' : 'Feedback',
    html`${crash ? html`<h1>${r.message || 'No message'}</h1>` : html`<p class="words">${r.message}</p>`}
      <dl>
        ${r.email && html`<dt>From</dt><dd><a href="mailto:${encodeURIComponent(r.email)}">${r.email}</a></dd>`}
        <dt>Version</dt><dd>${r.version} <span class="soft">${r.commit_sha}</span></dd>
        <dt>System</dt><dd>${r.platform} ${r.os}, ${r.arch}</dd>
        ${r.thread && html`<dt>Thread</dt><dd>${r.thread}</dd>`}
        <dt>Received</dt><dd>${when(r.received_at)}</dd>
        <dt>Their clock</dt><dd>${r.at}</dd>
      </dl>
      ${crash && html`<p><a href="/backoffice/crashes/${r.fingerprint}">Every crash like this</a></p>`}
      ${actions('id', r.id)}
      ${r.backtrace && html`<h2>Backtrace</h2><pre>${r.backtrace}</pre>`}
      ${r.log && html`<h2>Log</h2><pre>${r.log}</pre>`}`,
    200,
    crash ? 'crashes' : 'feedback',
  );
}

const when = (ms: number) => new Date(ms).toISOString().slice(0, 16).replace('T', ' ') + ' UTC';
const list = (joined: string) => joined.split(',').join(', ');
const nothing = () => page('Nothing here', html`<h1>Nothing here.</h1><p><a href="/backoffice">Back</a></p>`, 404);

const go = (to: string, cookie?: string) =>
  new Response(null, { status: 303, headers: { Location: to, 'Cache-Control': 'no-store', ...(cookie ? { 'Set-Cookie': cookie } : {}) } });

function page(title: string, body: Html, status = 200, section?: 'feedback' | 'crashes'): Response {
  const nonce = crypto.randomUUID();
  const tab = (to: string, name: string, here: boolean) => html`<a href="${to}"${here && html` aria-current="page"`}>${name}</a>`;
  const text = html`<!doctype html>
    <html lang="en">
      <head>
        <meta charset="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <title>${title} · ${site.name} backoffice</title>
        <link rel="icon" href="/favicon.svg" />
        <style nonce="${nonce}">${new Html(css)}</style>
      </head>
      <body>
        ${section && html`<header>
          ${tab('/backoffice', 'Feedback', section === 'feedback')}${tab('/backoffice/crashes', 'Crashes', section === 'crashes')}
          <form method="post" action="/backoffice/logout"><button>Log out</button></form>
        </header>`}
        ${body}
      </body>
    </html>`.text;
  return new Response(text, {
    status,
    headers: {
      'Content-Type': 'text/html; charset=utf-8',
      'Cache-Control': 'no-store',
      'X-Robots-Tag': 'noindex, nofollow',
      'Referrer-Policy': 'same-origin',
      'X-Content-Type-Options': 'nosniff',
      'Content-Security-Policy': `default-src 'none'; img-src 'self'; style-src 'nonce-${nonce}'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'`,
    },
  });
}
