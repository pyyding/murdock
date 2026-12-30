export type Span = { t: string; b?: boolean; i?: boolean; code?: boolean; href?: string };
export type Block =
  | { type: 'heading'; level: number; spans: Span[] }
  | { type: 'text'; spans: Span[] }
  | { type: 'item'; depth: number; mark: string; done?: boolean; spans: Span[] }
  | { type: 'code'; lang: string; text: string }
  | { type: 'quote'; spans: Span[] }
  | { type: 'image'; alt: string; href: string; caption?: string }
  | { type: 'table'; rows: Span[][][] }
  | { type: 'rule' };

const INLINE =
  /(`+)([\s\S]*?[^`])\1(?!`)|\[([^\]]+)\]\((\S+?)(?:\s+"[^"]*")?\)|<?(https?:\/\/[^\s<>)]+)>?|\*\*([\s\S]+?)\*\*|__([\s\S]+?)__|(?<![\w*])\*([^*\s][^*]*?)\*(?![\w*])|(?<!\w)_([^_\s][^_]*?)_(?!\w)/;

const ITS_PAGE = /(?<![\w/])([A-Z][A-Z0-9_]+-\d+) *\((https?:\/\/[^\s/?#()<]+(?:\/[^\s/?#()<]*)*?\/\1)\)/g;

export function spans(text: string): Span[] {
  return keysForTheirPages(inline(text));
}

// A key with its own page in brackets behind it reads as the key, as on the desktop (crates/desktop/src/inline.rs).
function keysForTheirPages(all: Span[]): Span[] {
  let out = all;
  for (const m of [...all.map((s) => s.t).join('').matchAll(ITS_PAGE)].reverse()) {
    const [key, end] = [m.index + m[1].length, m.index + m[0].length];
    const cut = (from: number, to: number) => {
      let at = 0;
      return out.flatMap((s) => {
        const t = s.t.slice(Math.max(from - at, 0), Math.max(to - at, 0));
        at += s.t.length;
        return t ? [{ ...s, t }] : [];
      });
    };
    if (cut(m.index, end).some((s) => s.code || (s.href && s.href !== m[2]))) continue;
    out = [...cut(0, m.index), ...cut(m.index, key).map((s) => ({ ...s, href: m[2] })), ...cut(end, Infinity)];
  }
  return out;
}

function inline(text: string, style: Omit<Span, 't'> = {}): Span[] {
  const out: Span[] = [];
  let rest = text;
  while (rest) {
    const m = INLINE.exec(rest);
    if (!m) break;
    if (m.index) out.push({ ...style, t: rest.slice(0, m.index) });
    if (m[1]) out.push({ ...style, code: true, t: m[2].trim() || m[2] });
    else if (m[3]) out.push(...inline(m[3], { ...style, href: m[4] }));
    else if (m[5]) {
      const url = m[5].replace(/[.,;:!?]+$/, '');
      out.push({ ...style, href: url, t: url });
      rest = rest.slice(m.index + m[0].length - (m[5].length - url.length));
      continue;
    } else if (m[6] ?? m[7]) out.push(...inline(m[6] ?? m[7], { ...style, b: true }));
    else out.push(...inline(m[8] ?? m[9], { ...style, i: true }));
    rest = rest.slice(m.index + m[0].length);
  }
  if (rest) out.push({ ...style, t: rest });
  return out;
}

const ENTITIES = new Map([['amp', '&'], ['lt', '<'], ['gt', '>'], ['quot', '"'], ['apos', "'"]]);

function entityOf(name: string): string | undefined {
  if (name[0] !== '#') return ENTITIES.get(name);
  const code = parseInt(name.slice(1).replace(/^x/i, '0x'));
  return code > 0 && code <= 0x10ffff && !(code >= 0xd800 && code <= 0xdfff) ? String.fromCodePoint(code) : undefined;
}

// A caption as plain words, read the way the desktop reads it (crates/core/src/artifact_files/caption.rs):
// `\` escapes and entities become their characters, a link its words, and markup they did not escape goes.
export function captionWords(raw: string): string {
  let out = '';
  let prev = '';
  let link: [number, number] | null = null;
  for (let i = 0; i < raw.length; ) {
    if (link && i === link[0]) {
      i = link[1];
      link = null;
      continue;
    }
    const ch: string = raw[i];
    if (ch === '\\' && /[!-/:-@[-`{-~]/.test(raw[i + 1] ?? '')) {
      out += prev = raw[i + 1];
      i += 2;
      continue;
    }
    const entity = ch === '&' ? /^&(#x[0-9a-f]+|#\d+|[a-z]+);/i.exec(raw.slice(i, i + 11)) : null;
    const named = entity && entityOf(entity[1]);
    if (entity && named) {
      out += prev = named;
      i += entity[0].length;
      continue;
    }
    const closes: [number, number] | null = ch === '[' && !link ? linkAt(raw, i) : null;
    if (closes) {
      link = closes;
      i++;
      continue;
    }
    const next = raw[i + 1] ?? '';
    const inWord = /[\p{L}\p{N}]/u.test(prev) && /[\p{L}\p{N}]/u.test(next);
    if (!(/[*`~]/.test(ch) || (ch === '_' && !inWord))) out += ch;
    prev = ch;
    i++;
  }
  return out.split(/\s+/).filter(Boolean).join(' ');
}

// For a link `[words](address)` opening at `open`: where its `]` is, and where it ends.
function linkAt(raw: string, open: number): [number, number] | null {
  let i = open + 1;
  while (i < raw.length && raw[i] !== ']') {
    if (raw[i] === '[') return null;
    i += raw[i] === '\\' ? 2 : 1;
  }
  if (raw[i + 1] !== '(') return null;
  const end = raw.indexOf(')', i + 2);
  return end < 0 ? null : [i, end + 1];
}

// The emphasised line under a picture, when it closes: a closer escaped by `\` closes nothing.
function captionLine(line: string): string | null {
  const under = /^\s*([*_])(?!\1)(\S(?:.*\S)?)\1\s*$/.exec(line);
  return under && /^(\\\\)*$/.test(/\\*$/.exec(under[2])?.[0] ?? '') ? under[2] : null;
}

const cells = (line: string) =>
  line.trim().replace(/^\||\|$/g, '').split('|').map((c) => spans(c.trim()));

export function blocks(source: string): Block[] {
  const lines = source.replace(/\r\n?/g, '\n').replace(/<!--[\s\S]*?-->/g, '').split('\n');
  const out: Block[] = [];
  let para: string[] = [];
  const flush = () => {
    if (para.length) out.push({ type: 'text', spans: spans(para.join('\n')) });
    para = [];
  };
  for (let n = 0; n < lines.length; n++) {
    const line = lines[n];
    const fence = /^\s*(```+(?!.*`)|~~~+)\s*(\S*)/.exec(line);
    if (fence) {
      flush();
      const body: string[] = [];
      for (n++; n < lines.length && !lines[n].trim().startsWith(fence[1]); n++) body.push(lines[n]);
      out.push({ type: 'code', lang: fence[2], text: body.join('\n') });
      continue;
    }
    if (!line.trim()) {
      flush();
      continue;
    }
    const heading = /^(#{1,6})\s+(.*?)\s*#*$/.exec(line);
    const item = /^(\s*)([-*+]|\d+[.)])\s+(?:\[([ xX])\]\s+)?(.*)$/.exec(line);
    // A picture alone on its line, with Bitbucket's `{: … }` or GitLab's `{width=…}`, and a `\` that
    // joins the caption line under it on GitHub and GitLab.
    const image = /^\s*!\[([^\]]*)\]\((?:<([^>]*)>|([^)\s]+))[^)]*\)\s*(\{[^}]*\})?\s*(\\)?\s*$/.exec(line);
    if (heading) {
      flush();
      out.push({ type: 'heading', level: heading[1].length, spans: spans(heading[2]) });
    } else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
      flush();
      out.push({ type: 'rule' });
    } else if (image) {
      flush();
      const attr = /data-caption\s*=\s*(['"])(.*?)\1/.exec(image[4] ?? '');
      const under = image[5] ? captionLine(lines[n + 1] ?? '') : null;
      const caption = attr ? captionWords(attr[2]) : under !== null ? captionWords(under) : '';
      if (under !== null) n++;
      out.push({ type: 'image', alt: image[1], href: image[2] ?? image[3], ...(caption ? { caption } : {}) });
    } else if (item) {
      flush();
      const text = [item[4]];
      while (n + 1 < lines.length && /^\s{2,}\S/.test(lines[n + 1]) && !/^\s*([-*+]|\d+[.)]|```+)(\s|$)/.test(lines[n + 1]))
        text.push(lines[++n].trim());
      out.push({
        type: 'item',
        depth: Math.floor(item[1].replace(/\t/g, '  ').length / 2),
        mark: /\d/.test(item[2]) ? item[2] : '•',
        ...(item[3] === undefined ? {} : { done: item[3] !== ' ' }),
        spans: spans(text.join(' ')),
      });
    } else if (/^\s*>/.test(line)) {
      flush();
      const body = [line];
      while (n + 1 < lines.length && /^\s*>/.test(lines[n + 1])) body.push(lines[++n]);
      out.push({ type: 'quote', spans: spans(body.map((l) => l.replace(/^\s*>\s?/, '')).join('\n')) });
    } else if (/^\s*\|/.test(line) && /^\s*\|?[\s:|-]+-[\s:|-]*$/.test(lines[n + 1] ?? '')) {
      flush();
      const rows = [cells(line)];
      for (n += 2; n < lines.length && /^\s*\|/.test(lines[n]); n++) rows.push(cells(lines[n]));
      n--;
      out.push({ type: 'table', rows });
    } else para.push(line);
  }
  flush();
  return out;
}

export function plain(source: string): string {
  return blocks(source)
    .filter((b) => b.type === 'text' || b.type === 'item' || b.type === 'quote')
    .map((b) => (b as { spans: Span[] }).spans.map((s) => s.t).join(''))
    .join(' ')
    .replace(/\s+/g, ' ')
    .trim();
}

export const picturesNamed = (text: string) => text.replace(/!\[([^\]]*)\]\((?:<file:[^>]*>|file:[^)]*)\)/g, (_, says) => `[Picture: ${says || 'no caption'}]`);

export function cut(source: string): boolean {
  const read = blocks(source);
  return read.length > 1 || read.some((b) => b.type !== 'text' || b.spans.some((s) => s.href)) || plain(source).length > 160;
}
