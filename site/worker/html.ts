export class Html {
  constructor(readonly text: string) {}
}

const ENTITIES: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

type Value = Html | Html[] | string | number | false | null | undefined;
const put = (value: Value): string => {
  if (value === false || value === null || value === undefined) return '';
  if (Array.isArray(value)) return value.map(put).join('');
  return value instanceof Html ? value.text : String(value).replaceAll(/[&<>"']/g, (c) => ENTITIES[c]!);
};

export const html = (parts: TemplateStringsArray, ...values: Value[]) =>
  new Html(parts.map((part, i) => part + (i < values.length ? put(values[i]) : '')).join(''));
