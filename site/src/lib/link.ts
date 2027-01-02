import { cli } from './cli.ts';

export interface Opens {
  /** The app's own link, written anew: only letters, digits and `-_.~/:%`. */
  url: string;
  /** Empty for a local link. */
  host: string;
  /** Empty for a local folder with a name that could be read as a message. */
  repository: string;
  which: string;
}

/** The one kind of link that is let through. */
const KIND = 'pr/';
/** What stands for a host where a repository has none (`NO_HOST` in crates/core/src/link.rs). */
const NO_HOST = 'local';
const LONGEST = 8191;

const encode = (path: string) =>
  path.split('/').map((part) => encodeURIComponent(part).replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`)).join('/');

const decode = (text: string) => {
  try {
    return decodeURIComponent(text);
  } catch {
    return null;
  }
};

const isBranch = (name: string) =>
  !['@', 'HEAD'].includes(name) &&
  !/^-|\.$|\.\.|@\{|[\0-\x20\x7f~^:?*[\\]/.test(name) &&
  name.split('/').every((part) => part && !part.startsWith('.') && !part.endsWith('.lock'));

/** Anybody writes the link, and this stands in the page's headline. */
const isShown = (folder: string) => /^[\p{L}\p{M}\p{N}._~-]{1,40}$/u.test(folder);

/** A character that turns, hides or spaces out the text around it is shown as one that is not there. The last two are blank
 *  and count as signs: an empty braille pattern and an empty note head. */
export const shown = (name: string) => name.replace(/[\p{Zs}\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\u2800\u{1D159}]/gu, '\ufffd');

const isPlain = (part: string) => !['', '.', '..'].includes(part);

/** What follows the `#`, held to the rules by which the app reads its own links (`parse_pr`). Null is not one of ours. */
export function read(fragment: string): Opens | null {
  const scheme = `${cli}://`;
  if (!fragment.startsWith(KIND) || new TextEncoder().encode(scheme + fragment).length > LONGEST) return null;
  const rest = fragment.slice(KIND.length);
  if (/[\p{White_Space}\p{Cc}?#]/u.test(rest)) return null;
  const colon = rest.indexOf(':');
  const place = colon < 0 ? rest : rest.slice(0, colon);
  const branch = colon < 0 ? null : decode(rest.slice(colon + 1));
  if (colon >= 0 && (branch === null || !isBranch(branch))) return null;
  const slash = place.indexOf('/');
  if (slash < 0) return null;
  const host = place.slice(0, slash).toLowerCase();
  const path = place.slice(slash + 1);

  if (place.slice(0, slash) === NO_HOST) {
    const folder = decode(path);
    if (branch === null || folder === null || /\p{Cc}/u.test(folder)) return null;
    const parts = folder.split('/');
    if (!parts.every(isPlain)) return null;
    const name = parts.at(-2) ?? '';
    return { url: `${scheme}${KIND}${host}/${encode(folder)}:${encode(branch)}`, host: '', repository: isShown(name) ? name : '', which: branch };
  }

  if (host === NO_HOST || host.startsWith('-') || !host.split('.').every((part) => /^[a-z0-9-]+$/.test(part))) return null;
  const names = path.split('/');
  const number = branch === null ? names.pop()! : '';
  if (branch === null && (!/^[1-9]\d{0,19}$/.test(number) || BigInt(number) >= 2n ** 64n)) return null;
  if (names.length < 2 || !names.every((name) => isPlain(name) && /^[\w.~-]+$/.test(name))) return null;
  const repository = names.join('/');
  const which = branch === null ? `/${number}` : `:${encode(branch)}`;
  return { url: `${scheme}${KIND}${host}/${repository}${which}`, host, repository, which: branch ?? `#${number}` };
}
