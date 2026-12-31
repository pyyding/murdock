/** Whose download the page offers. Put into the page as text and run before it is drawn, so it uses nothing outside itself. */
export function systemOf({ platform, userAgent, maxTouchPoints }: Pick<Navigator, 'platform' | 'userAgent' | 'maxTouchPoints'>) {
  if (platform.startsWith('Mac') && maxTouchPoints < 2) return 'mac'; // An iPad says it is a Mac.
  if (platform === 'Linux x86_64' && !/Android|CrOS/.test(userAgent)) return 'linux';
  return '';
}
