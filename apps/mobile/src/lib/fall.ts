export type Fall = { message: string; backtrace: string };

const TRACE = 60_000;
/** The patterns take the square of a word's length, or worse. */
const LONGEST_FRAME = 1000;

const FRAME = /(?:address at )?[^\s()]*?([\w.-]+\.(?:js)?bundle)[^\s()]*?(:\d+:\d+)/g;
/** What the engine and React say in their own words. Anything else may name a person or a repository. */
const SAYS =
  /^(?:Cannot read propert(?:y|ies)|undefined is not a function|[\w$.]+ is not a function|Maximum call stack size exceeded|Cannot convert undefined value to object|Cannot assign to read-only property|Invalid array length|iterator method is not callable|Property '[\w$]+' doesn't exist|Rendered (?:more|fewer) hooks than|Minified React error #\d+|Invalid hook call|Element type is invalid|Objects are not valid as a React child|Text strings must be rendered within a <Text> component|JSON Parse error|Network request failed)/;

/** What may be shown to anyone: an issue is public. */
export function fallen(error: unknown): Fall {
  const e = error instanceof Error ? error : new Error(String(error));
  const kept = SAYS.exec(e.message)?.[0] ?? '';
  const said = kept === e.message ? kept : `${kept} <text>`.trim();
  const frames = (e.stack ?? '')
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line.startsWith('at ') && line.length < LONGEST_FRAME)
    .map((line) => line.replace(FRAME, '$1$2').replace(/[^\s()]*\/[^\s()]*/g, '<path>').replace(/[^ -~]/g, '?'));
  return { message: `${/^\w+$/.exec(e.name)?.[0] ?? 'Error'}: ${said}`, backtrace: frames.join('\n').slice(0, TRACE) };
}
