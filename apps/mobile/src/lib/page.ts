// Where a page may go: to a place in itself. Its address is this one, as it is handed over as text.
export const staysIn = (url: string) => /^about:blank(#|$)/.test(url);

// Whether a page says it is drawn dark on a dark phone. Any other has dark words, on the white a browser puts behind them.
export const drawsDark = (html: string) =>
  /(?<!prefers-)color-scheme\s*:[^;}"'<]*\bdark\b/i.test(html)
  || (html.match(/<meta\b[^>]*>/gi) ?? []).some((m) => /name\s*=\s*["']?color-scheme\b/i.test(m) && /\bdark\b/i.test(m));

// Why what is shown may not be what there is now.
export const oldBecause = (error: Error, computer = 'The computer') =>
  error.name === 'Unreachable' ? `${computer} is not answering. This is what was read before.` : error.message;
