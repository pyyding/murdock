const FRAMES = 3;

const RUST_BACKTRACE_FRAME = /^\s*\d+:\s+(?:0x[0-9a-f]+\s+-\s+)?(.+?)(?:::h[0-9a-f]{16})?$/i;
const RUNTIME = /^(?:<*(?:&?mut |&)?(?:dyn )?(?:std|core|alloc|backtrace|test)::|_*rust_|rust_|_start$|_*libc_start|start_thread$|main$|_*clone3?$|_*pthread|<?unknown>?|0x)/i;

export async function fingerprint(message: string, backtrace: string): Promise<string> {
  const frames = backtrace
    .split('\n')
    .map((line) => RUST_BACKTRACE_FRAME.exec(line)?.[1]?.trim())
    .filter((name): name is string => !!name && !RUNTIME.test(name))
    .slice(0, FRAMES);
  const said = (message.split('\n', 1)[0] ?? '')
    .replaceAll(/"[^"]*"|`[^`]*`|'[^']*'/g, '…')
    .replaceAll(/(?:[A-Za-z]:)?[\w.~-]*(?:[/\\][\w.~-]+)+/g, '…')
    .replaceAll(/0x[0-9a-f]+|\b[0-9a-f]{7,}\b|\d+/gi, '…');
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode([said, ...frames].join('\n')));
  return new Uint8Array(digest).toHex().slice(0, 16);
}
