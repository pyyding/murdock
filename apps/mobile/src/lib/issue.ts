import type { Fall } from './fall';

/** `repository` of release/release.toml, which a test holds this to. */
export const REPOSITORY = 'https://github.com/pyyding/murdock';
/** As `LONGEST` in crates/core/src/reports/issue.rs: a login page carries the address encoded once more. */
export const LONGEST = 8000;
const TITLE = 100;
const CUT = '\n(cut to fit in the address)';

export type App = { version: string; system: string };

/** `encodeURIComponent` leaves `(` and `)`, which a login page does not, and every frame has both. */
export const encoded = (text: string) => encodeURIComponent(text).replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);
const length = (text: string) => encoded(encoded(text)).length;

function address(form: 'bug' | 'idea', fields: [string, string][]) {
  const filled = fields.map(([id, says]) => `&${id}=${encoded(says)}`).join('');
  return `${REPOSITORY}/issues/new?template=${form}.yml${filled}`;
}

export const newIssue = (form: 'bug' | 'idea', { version, system }: App) => address(form, [['version', version], ['system', system]]);

export function crashIssue({ message, backtrace }: Fall, { version, system }: App) {
  const start = address('bug', [
    ['title', `Crash: ${message}`.slice(0, TITLE)],
    ['version', version],
    ['system', system],
    ['what', 'Murdock stopped by itself. I was '],
    ['report', ''],
  ]);
  const room = LONGEST - length(start);
  const whole = `${message}\n\n${backtrace}`.trim();
  if (length(whole) <= room) return start + encoded(whole);
  const lines = whole.split('\n');
  let left = room - length(CUT);
  const end = lines.findIndex((line, i) => (left -= length(i ? `\n${line}` : line)) < 0);
  return start + encoded(lines.slice(0, end).join('\n') + CUT);
}
