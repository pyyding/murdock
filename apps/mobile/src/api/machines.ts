export type Machine = { id: string; name: string; url: string; token: string; canAct: boolean };

export type Machines = { at: string; of: Machine[] };

export const none: Machines = { at: '', of: [] };

export function readMachines(kept: string | null): Machines {
  try {
    const was = JSON.parse(kept ?? 'null') as Machines | null;
    return was && Array.isArray(was.of) ? was : none;
  } catch {
    return none;
  }
}

export const current = ({ at, of }: Machines): Machine | null => of.find((m) => m.id === at) ?? of[0] ?? null;

export function joined({ of }: Machines, now: Machine): Machines {
  const was = of.findIndex((m) => m.id === now.id || m.url === now.url);
  const others = of.filter((m) => m.id !== now.id && m.url !== now.url);
  return { at: now.id, of: was < 0 ? [...others, now] : others.toSpliced(was, 0, now) };
}

export function parted(was: Machines, id: string): Machines {
  const of = was.of.filter((m) => m.id !== id);
  return { at: current({ at: was.at, of })?.id ?? '', of };
}
