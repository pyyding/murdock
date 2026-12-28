export type Fall = { message: string; backtrace: string };

const MESSAGE = 2000;
const TRACE = 60_000;

const FRAME = /(?:address at )?[^\s()]*?([\w.-]+\.(?:js)?bundle)[^\s()]*?(:\d+:\d+)/g;

export function fallen(error: unknown): Fall {
  const e = error instanceof Error ? error : new Error(String(error));
  const said = `${e.name}: ${e.message}`;
  const stack = e.stack ?? '';
  const frames = (stack.startsWith(said) ? stack.slice(said.length) : stack).replace(FRAME, '$1$2').replace(/^\s+/gm, '');
  return { message: said.slice(0, MESSAGE), backtrace: frames.slice(0, TRACE) };
}

export const readsAsEmail = (text: string) => !text.trim() || /^[^\s@<>"]{1,64}@[^\s@<>"]{1,185}\.[^\s@<>".]{2,63}$/.test(text.trim());
