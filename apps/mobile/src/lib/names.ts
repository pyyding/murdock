export function repoName(repo: string): string {
  return repo.split('/').filter(Boolean).pop() ?? repo;
}

export const reposSay = (repos: string[]): string => (repos.length > 2 ? `${repos.length} repositories` : repos.map(repoName).join(' and '));

// One token reads many repositories, so its end is said once and not once for each.
export function unread(all: { repo: string; problem: string | null; read: string | null }[]): { problem: string; repos: string[]; read: string | null }[] {
  const of = new Map<string, typeof all>();
  for (const r of all) if (r.problem) of.set(r.problem, [...(of.get(r.problem) ?? []), r]);
  // As old as the oldest of them.
  return [...of].map(([problem, rs]) => ({ problem, repos: rs.map((r) => r.repo), read: rs.map((r) => r.read).reduce((a, b) => (a && b && (a < b ? a : b))) }));
}

export const named = (repo: string, pr: number | string | null | undefined): string => `${repoName(repo)}${pr ? ` #${pr}` : ''}`;

export const capital = (says: string): string => says.charAt(0).toUpperCase() + says.slice(1);

export function ago(iso: string, now = Date.now()): string {
  const at = Date.parse(iso);
  if (Number.isNaN(at)) return '';
  const s = Math.max(0, (now - at) / 1000);
  if (s < 60) return 'now';
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  if (s < 86400 * 7) return `${Math.floor(s / 86400)}d`;
  return new Date(at).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
}

export function since(at: number, now = Date.now()): string {
  const m = Math.floor((now - at) / 60_000);
  if (m < 1) return 'just now';
  if (m < 60) return `${m} min ago`;
  if (m < 60 * 24) return `${Math.floor(m / 60)} h ago`;
  return m < 60 * 24 * 7 ? `${count(Math.floor(m / 60 / 24), 'day')} ago` : ago(new Date(at).toISOString(), now);
}

export function count(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

export function lasted(seconds: number | null): string {
  if (seconds === null) return '';
  if (seconds < 60) return `${Math.round(seconds)}s`;
  return `${Math.floor(seconds / 60)}m ${Math.round(seconds % 60)}s`;
}

export function pathParts(path: string): { name: string; folder: string } {
  const cut = path.lastIndexOf('/');
  return cut < 0 ? { name: path, folder: '' } : { name: path.slice(cut + 1), folder: path.slice(0, cut) };
}

export function parted(title: string, keys: string[]): { t: string; key: boolean }[] {
  if (!keys.length) return [{ t: title, key: false }];
  const any = new RegExp(`\\b(${keys.map((k) => k.replace(/[^\w-]/g, '\\$&')).join('|')})\\b`, 'i');
  return title.split(any).map((t, n) => ({ t, key: n % 2 === 1 })).filter((p) => p.t);
}

export function placed(says: string, machine: string | undefined): string {
  return machine ? says.replace(/^local\b/, () => machine) : says;
}
