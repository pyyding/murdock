import { randomUUID } from 'expo-crypto';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert } from 'react-native';
import { disk, load, save } from '@/lib/disk';
import { machine } from './machine';
import { chosen, press, send, settles, stillUnheard, type Press } from './press';
import type { Writes } from './types';
import { ask, Refused, Unreachable } from './wire';

export type Writing =
  | { state: 'ready' }
  | { state: 'sending'; slow: boolean }
  | { state: 'done' }
  | { state: 'refused'; says: string; moved: boolean }
  | { state: 'unsure'; says: string }
  | { state: 'unheard'; says: string };

export const MAYBE = 'This may have gone through';
const sentence = (says: string) => (says.endsWith('.') ? says : `${says}.`);

const KEY = 'unheard';
type Unheard = Press<any> & { of: string; path: string; at: number };
const unheard = new Map<string, Unheard>();
const small = ([said]: [string, unknown]) => said.length < 100_000;
const keep = () => save(KEY, [...unheard].filter(small));

export function loadUnheard() {
  for (const [said, p] of load<[string, Unheard][]>(KEY, [])) if (stillUnheard(p.at, Date.now())) unheard.set(said, p);
}

export function clearUnheard() {
  unheard.clear();
  disk.remove(KEY);
}

const patience: Record<string, number> = { '/v1/act': 180_000, '/v1/verdict': 60_000, '/v1/artifact/add': 180_000 };

const wondering = (path: string) => (path === '/v1/act' ? 2_000 : 8_000);

export function useWrite<P extends keyof Writes>(path: P, tell?: (answer: Writes[P]['hears']) => { title: string; says: string }) {
  type B = Omit<Writes[P]['sends'], 'key'>;
  type T = Writes[P]['hears'];
  const [now, setNow] = useState<Writing>({ state: 'ready' });
  const busy = useRef(false);
  const here = useRef(true);
  useEffect(() => {
    here.current = true;
    return () => void (here.current = false);
  }, []);

  const run = useCallback(
    async (body: B): Promise<T | null> => {
      const m = machine.get();
      if (!m || busy.current) return null;
      busy.current = true;
      setNow({ state: 'sending', slow: false });
      const slow = setTimeout(() => setNow((n) => (n.state === 'sending' ? { state: 'sending', slow: true } : n)), wondering(path));
      const said = `${m.id} ${path} ${chosen(body)}`;
      const before = unheard.get(said);
      const p = press(body, randomUUID, before && stillUnheard(before.at, Date.now()) ? before : null);
      unheard.set(said, { ...p, of: m.id, path, at: Date.now() });
      keep();
      const failed = (title: string, next: Writing & { says: string }) => {
        setNow(next);
        if (!here.current) Alert.alert(title, next.says);
      };
      try {
        const answer = await send<B, T>(
          p,
          (b) => ask<T>(fetch, m, path, b, patience[path] ?? 20_000),
          (ms) => new Promise((r) => setTimeout(r, ms)),
        );
        unheard.delete(said);
        for (const [other, old] of unheard) if (old.of === m.id && settles({ path, body }, old)) unheard.delete(other);
        setNow({ state: 'done' });
        if (!here.current && tell) {
          const { title, says } = tell(answer);
          Alert.alert(title, says);
        }
        return answer;
      } catch (e) {
        if (e instanceof Unreachable) {
          failed('No answer', {
            state: 'unheard',
            says: `${m.name} did not answer, so this may or may not have gone through. Trying again is safe: it runs once.`,
          });
        } else {
          unheard.delete(said);
          if (e instanceof Refused && e.unsure) {
            failed(MAYBE, { state: 'unsure', says: `${sentence(e.message)} Look at the change before you do it again.` });
            return null;
          }
          failed('Not done', { state: 'refused', says: (e as Error).message, moved: e instanceof Refused && e.moved });
        }
        return null;
      } finally {
        clearTimeout(slow);
        keep();
        busy.current = false;
      }
    },
    [path, tell],
  );
  const clear = useCallback(() => setNow({ state: 'ready' }), []);
  return { now, run, clear };
}
