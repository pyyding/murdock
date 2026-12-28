export type Kind = 'feedback' | 'crash';

export interface Report {
  id: string;
  at: string;
  version: string;
  commit: string;
  platform: string;
  os: string;
  arch: string;
  email: string | null;
  message: string;
  log: string | null;
  thread: string | null;
  backtrace: string | null;
}

export class Invalid extends Error {}

const KIB = 1024;
const PLATFORMS = ['macos', 'linux', 'ios', 'android'];
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const RFC3339 = /^\d{4}-\d\d-\d\d[Tt]\d\d:\d\d:\d\d(\.\d{1,9})?([Zz]|[+-]\d\d:\d\d)$/;
const EMAIL = /^[^\s@<>"]{1,64}@[^\s@<>"]{1,185}\.[^\s@<>".]{2,63}$/;

export function parse(kind: Kind, body: string): Report {
  let sent: unknown;
  try {
    sent = JSON.parse(body);
  } catch {
    throw new Invalid('The body is not JSON.');
  }
  if (typeof sent !== 'object' || sent === null || Array.isArray(sent)) throw new Invalid('The body must be a JSON object.');
  const fields = sent as Record<string, unknown>;

  const withoutNulOrLoneSurrogates = (value: string) => value.toWellFormed().replaceAll('\0', '');
  const optional = (name: string): string | null => {
    const value = fields[name] ?? null;
    if (value === null) return null;
    if (typeof value !== 'string') throw new Invalid(`"${name}" must be a string.`);
    return withoutNulOrLoneSurrogates(value);
  };
  const required = (name: string): string => {
    const value = optional(name);
    if (value === null) throw new Invalid(`"${name}" is missing.`);
    return value;
  };
  const chars = (name: string, value: string, most: number, least = 0) => {
    const count = [...value].length;
    if (count > most) throw new Invalid(`"${name}" is longer than ${most} characters.`);
    if (value.trim().length < least) throw new Invalid(`"${name}" is empty.`);
    return value;
  };
  const size = <T extends string | null>(name: string, value: T, most: number): T => {
    if (value !== null && new TextEncoder().encode(value).length > most) throw new Invalid(`"${name}" is larger than ${most / KIB} KiB.`);
    return value;
  };
  const shaped = (name: string, value: string, shape: RegExp, what: string) => {
    if (!shape.test(value)) throw new Invalid(`"${name}" must be ${what}.`);
    return value;
  };

  const at = shaped('at', required('at'), RFC3339, 'a time such as 2026-01-31T09:30:00Z');
  if (Number.isNaN(Date.parse(at))) throw new Invalid('"at" is not a time that exists.');
  const platform = required('platform');
  if (!PLATFORMS.includes(platform)) throw new Invalid(`"platform" must be one of ${PLATFORMS.join(', ')}.`);
  const email = optional('email')?.trim() || null;

  return {
    id: shaped('id', required('id').toLowerCase(), UUID, 'a UUID'),
    at,
    version: chars('version', required('version'), 64, 1),
    commit: chars('commit', required('commit'), 64),
    platform,
    os: chars('os', required('os'), 100),
    arch: chars('arch', required('arch'), 32),
    email: email && shaped('email', email, EMAIL, 'an email address'),
    message: kind === 'feedback' ? chars('message', required('message'), 8000, 1) : chars('message', required('message'), 2000),
    log: size('log', optional('log'), 64 * KIB),
    thread: kind === 'crash' ? chars('thread', required('thread'), 200) : null,
    backtrace: kind === 'crash' ? size('backtrace', required('backtrace'), 64 * KIB) : null,
  };
}
