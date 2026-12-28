import type { Env } from './env';
import { fingerprint } from './fingerprint';
import { sameSecret, sender } from './guard';
import { Invalid, parse, type Kind } from './validate';

const DAY = 86_400_000;
const BODY_CAP = 200 * 1024;
export const DAILY_CAP = 1000;
export const KEPT_DAYS = 180;

const refuse = (status: number, error: string, retryAfter?: number) =>
  Response.json({ error }, { status, headers: retryAfter ? { 'Retry-After': String(retryAfter) } : {} });

const INSERT_UNDER_DAILY_CAP = `INSERT INTO reports (id, kind, received_at, at, version, commit_sha, platform, os, arch, email, message, log, thread, backtrace, fingerprint)
     SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15
     WHERE (SELECT count(*) FROM reports WHERE received_at > ?16) < ?17
     ON CONFLICT (id) DO NOTHING`;

export async function receive(kind: Kind, request: Request, env: Env): Promise<Response> {
  if (request.method !== 'POST') {
    return Response.json({ error: 'Send a report with POST.' }, { status: 405, headers: { Allow: 'POST' } });
  }
  if (!env.REPORTS_KEY) return refuse(503, 'Reports are not set up yet.', 3600);
  const { success } = await env.REPORT_LIMIT.limit({ key: sender(request) });
  if (!success) return refuse(429, 'Too many reports from this address. Try again in a minute.', 60);

  const key = /^Bearer (.+)$/i.exec(request.headers.get('Authorization') ?? '')?.[1] ?? '';
  if (!(await sameSecret(key, env.REPORTS_KEY))) return refuse(401, 'The key is wrong or missing.');

  const body = await readCapped(request, BODY_CAP);
  if (body === null) return refuse(413, 'A report can be at most 200 KiB.');
  let report;
  try {
    report = parse(kind, body);
  } catch (error) {
    if (error instanceof Invalid) return refuse(400, error.message);
    throw error;
  }

  const now = Date.now();
  const { meta } = await env.DB.prepare(INSERT_UNDER_DAILY_CAP)
    .bind(
      report.id, kind, now, report.at, report.version, report.commit, report.platform, report.os, report.arch,
      report.email, report.message, report.log, report.thread, report.backtrace,
      report.backtrace === null ? null : await fingerprint(report.message, report.backtrace),
      now - DAY, DAILY_CAP,
    )
    .run();
  if (meta.changes === 0) {
    const had = await env.DB.prepare('SELECT 1 FROM reports WHERE id = ?').bind(report.id).first();
    if (!had) return refuse(429, 'Too many reports today. Try again later.', 3600);
  }
  return Response.json({ id: report.id }, { status: 202 });
}

async function readCapped(request: Request, cap: number): Promise<string | null> {
  if (Number(request.headers.get('Content-Length')) > cap) return null;
  if (!request.body) return '';
  const decoder = new TextDecoder();
  let size = 0;
  let text = '';
  for await (const chunk of request.body) {
    size += chunk.byteLength;
    if (size > cap) return null;
    text += decoder.decode(chunk, { stream: true });
  }
  return text + decoder.decode();
}

export async function sweep(db: D1Database, now: number): Promise<void> {
  await db.prepare('DELETE FROM reports WHERE received_at < ?').bind(now - KEPT_DAYS * DAY).run();
}
