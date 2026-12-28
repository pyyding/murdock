export function mentioning(text: string, caret: number): { from: number; find: string } | null {
  const from = text.lastIndexOf('@', caret - 1);
  if (from < 0 || (from > 0 && !/[\s([{>*_]/.test(text[from - 1]))) return null;
  const find = text.slice(from + 1, caret);
  return /\n/.test(find) || find.length > 40 ? null : { from, find };
}

export function fitting(names: string[], find: string): string[] {
  const at = find.toLowerCase();
  const fits = names.filter((n) => names.indexOf(n) === names.lastIndexOf(n) && (n.toLowerCase().startsWith(at) || n.toLowerCase().includes(` ${at}`)));
  return fits.some((n) => n.toLowerCase() === at.trimEnd()) && fits.length === 1 ? [] : fits;
}

export function withName(text: string, caret: number, from: number, name: string): { text: string; caret: number } {
  const after = text.slice(caret);
  const put = `@${name}${/^\s/.test(after) ? '' : ' '}`;
  return { text: text.slice(0, from) + put + after, caret: from + put.length };
}
