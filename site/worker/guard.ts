const bytes = (text: string) => new TextEncoder().encode(text);

/** Hashing first makes both sides one length, so neither the text nor its length shows in the time. */
export async function sameSecret(a: string, b: string): Promise<boolean> {
  const [x, y] = await Promise.all([a, b].map((s) => crypto.subtle.digest('SHA-256', bytes(s))));
  return crypto.subtle.timingSafeEqual(x!, y!);
}

/** What a limit counts. An IPv6 customer is handed a whole /64, so that is one sender. */
export function sender(request: Request): string {
  const ip = request.headers.get('CF-Connecting-IP') ?? 'unknown';
  if (!ip.includes(':')) return ip;
  const [head = '', tail] = ip.split('::');
  const left = head.split(':').filter(Boolean);
  const right = tail?.split(':').filter(Boolean) ?? [];
  const zeros = Array.from({ length: tail === undefined ? 0 : 8 - left.length - right.length }, () => '0');
  return [...left, ...zeros, ...right].slice(0, 4).join(':');
}

const SESSION_DAYS = 14;
const COOKIE = '__Host-backoffice';

const hmacKey = (secret: string) =>
  crypto.subtle.importKey('raw', bytes(`backoffice session\n${secret}`), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign', 'verify']);

export async function sessionCookie(secret: string, now: number): Promise<string> {
  const ends = String(now + SESSION_DAYS * 86_400_000);
  const mac = new Uint8Array(await crypto.subtle.sign('HMAC', await hmacKey(secret), bytes(ends)));
  return `${COOKIE}=${ends}.${mac.toHex()}; Max-Age=${SESSION_DAYS * 86_400}; ${COOKIE_FLAGS}`;
}

const COOKIE_FLAGS = 'Path=/; Secure; HttpOnly; SameSite=Strict';
export const NO_SESSION = `${COOKIE}=; Max-Age=0; ${COOKIE_FLAGS}`;

export async function hasSession(request: Request, secret: string, now: number): Promise<boolean> {
  const found = /(?:^|;\s*)__Host-backoffice=(\d{13,15})\.([0-9a-f]{64})(?:;|$)/.exec(request.headers.get('Cookie') ?? '');
  if (!found || Number(found[1]) <= now) return false;
  return crypto.subtle.verify('HMAC', await hmacKey(secret), Uint8Array.fromHex(found[2]!), bytes(found[1]!));
}
