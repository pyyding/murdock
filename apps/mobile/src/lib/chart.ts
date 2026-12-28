import type { PictureRow } from '../api/types.ts';

// A chart in a list or a quote stands indented here and not in what the computer read.
const same = (text: string) => text.split('\n').map((l) => l.trim()).join('\n').trim();

export function chartOf(pictures: PictureRow[], text: string): PictureRow | undefined {
  const wanted = same(text);
  return pictures.find((p) => p.href.startsWith('mermaid:') && same(p.href.slice('mermaid:'.length)) === wanted);
}
