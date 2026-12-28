export type Disk = {
  get(key: string): string | null;
  /** Writes nothing when the phone has that value already. */
  set(key: string, value: string): void;
  remove(key: string): void;
  keys(): string[];
};

const LIST = 'reads';
const SINCE = 'reads-again';
const PAGE = 'read:';
const DATA = ',"data":';
const textOf = (page: string) => page.slice(page.indexOf(DATA) + DATA.length, -1);

export function parsed<T>(text: string | null, none: T): T {
  try {
    return JSON.parse(text ?? 'null') ?? none;
  } catch {
    return none;
  }
}

/** Keeps pages and when each was read, newest first, and lets the oldest go past `most`. */
export function keeper(disk: Disk, most: number) {
  const read = <T>(key: string, none: T): T => parsed(disk.get(key), none);
  const write = (key: string, value: unknown) => disk.set(key, JSON.stringify(value));
  // When a page was last answered with what is kept already. Its own time is written with it.
  const since = () => read<Record<string, number>>(SINCE, {});
  return {
    get(page: string): { at: number; data: unknown } | null {
      const kept = read<{ at: number; data: unknown } | null>(PAGE + page, null);
      return kept && { ...kept, at: since()[page] ?? kept.at };
    },
    /** Whether the same text was kept already. */
    keep(page: string, text: string, at: number): boolean {
      const key = PAGE + page;
      const { [page]: _, ...times } = since();
      const was = disk.get(key);
      const same = was !== null && textOf(was) === text;
      if (same) times[page] = at;
      disk.set(key, same ? was : `{"at":${at}${DATA}${text}}`);
      const list = [key, ...read<string[]>(LIST, []).filter((k) => k !== key)];
      for (const old of list.splice(most)) {
        disk.remove(old);
        delete times[old.slice(PAGE.length)];
      }
      write(SINCE, times);
      write(LIST, list);
      return same;
    },
    drop(its: (page: string) => boolean) {
      for (const key of disk.keys()) if (key.startsWith(PAGE) && its(key.slice(PAGE.length))) disk.remove(key);
      write(SINCE, Object.fromEntries(Object.entries(since()).filter(([page]) => !its(page))));
      write(LIST, read<string[]>(LIST, []).filter((key) => !its(key.slice(PAGE.length))));
    },
  };
}
