import { reader } from './fit.ts';
import { contract } from './shapes.ts';

export const fit = reader(contract);

export class Refused extends Error {
  status: number;
  unsure: boolean;
  constructor(status: number, message: string, unsure = false) {
    super(message);
    this.name = 'Refused';
    this.status = status;
    this.unsure = unsure;
  }
  get moved() {
    return this.status === 409;
  }
  get unpaired() {
    return this.status === 401;
  }
}

export class Unreachable extends Error {
  constructor() {
    super('No answer');
    this.name = 'Unreachable';
  }
}

export type Params = Record<string, string | number | null | undefined>;

export function query(params: Params): string {
  const parts = Object.entries(params)
    .filter(([, v]) => v !== null && v !== undefined)
    .map(([k, v]) => `${k}=${encodeURIComponent(String(v))}`);
  return parts.length ? `?${parts.join('&')}` : '';
}

export type PairLink = { url: string; code: string };

export function pairLink(text: string): PairLink | null {
  const m = /^\s*(https?:\/\/[^\s#/]+)\/?#([A-Za-z0-9_-]{8,})\s*$/.exec(text);
  return m ? { url: m[1], code: m[2] } : null;
}

export function address(typed: string): string | null {
  const t = typed.trim().replace(/\/+$/, '');
  if (!t || /\s/.test(t)) return null;
  if (/^https?:\/\/[^/#?]+$/.test(t)) return t;
  if (/[/#?]/.test(t)) return null;
  return `http://${/:\d+$/.test(t) ? t : `${t}:7457`}`;
}

export function mayAsk(url: string): boolean {
  if (/^https:\/\//i.test(url)) return true;
  const host = /^http:\/\/(\[[0-9a-f:]+\]|[^\s/:@#?[\]]+)(:\d+)?(\/|$)/i.exec(url)?.[1].toLowerCase();
  if (!host) return false;
  if (host.startsWith('[')) return host === '[::1]' || /^\[(f[cd][0-9a-f]{2}|fe[89ab][0-9a-f]):/.test(host);
  const four = /^(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})$/.exec(host)?.slice(1).map(Number);
  if (four) {
    const [a, b] = four;
    return four.every((n) => n < 256) && (a === 127 || a === 10 || (a === 100 && b >= 64 && b < 128) || (a === 172 && b >= 16 && b < 32) || (a === 192 && b === 168) || (a === 169 && b === 254));
  }
  return /\.(ts\.net|local|localhost)$/.test(host) || /^(?!0x)(?=.*[a-z])[a-z0-9-]+$/.test(host);
}

export function request(machine: { url: string; token?: string }, path: string): { uri: string; headers: Record<string, string> } | null {
  if (!mayAsk(machine.url)) return null;
  return { uri: `${machine.url}${path}`, headers: machine.token ? { authorization: `Bearer ${machine.token}` } : {} };
}

export type PairSaid = { machine: { id: string; name: string }; token: string; scope: string };

export const paired = (said: PairSaid, url: string) => ({
  id: said.machine.id,
  name: said.machine.name,
  url,
  token: said.token,
  canAct: said.scope.toLowerCase() === 'act',
});

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

export async function ask<T>(
  fetch: Fetch,
  machine: { url: string; token?: string },
  path: string,
  body?: unknown,
  timeout = 30_000,
  heard?: (text: string) => void,
): Promise<T> {
  const to = request(machine, path);
  if (!to) throw new Refused(400, 'Plain HTTP only goes to your own network. Use HTTPS or the computer’s Tailscale address.');
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), timeout);
  let status: number;
  let text: string;
  try {
    const answer = await fetch(to.uri, {
      method: body === undefined ? 'GET' : 'POST',
      headers: {
        ...to.headers,
        ...(body === undefined ? {} : { 'content-type': 'application/json' }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: stop.signal,
    });
    const answeredFrom = answer.url;
    if (answeredFrom && !mayAsk(answeredFrom)) throw new Unreachable();
    status = answer.status;
    text = await answer.text();
  } catch {
    throw new Unreachable();
  } finally {
    clearTimeout(timer);
  }
  let said: any = null;
  try {
    said = text ? JSON.parse(text) : null;
  } catch {
    if (status >= 200 && status < 300) throw new Unreachable();
  }
  if (status >= 200 && status < 300) {
    try {
      const read = fit(path, said) as T;
      heard?.(text);
      return read;
    } catch (e) {
      const write = body !== undefined;
      throw write ? new Unreachable() : e;
    }
  }
  const proxyErrorPage = status === 502 || status === 503 || status === 504;
  if (proxyErrorPage) throw new Unreachable();
  throw new Refused(status, said?.error ?? `The computer answered ${status}.`, said?.unsure === true);
}
