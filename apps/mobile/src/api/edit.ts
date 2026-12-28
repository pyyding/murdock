import { useCallback, useRef } from 'react';
import { about, type Target } from '@/lib/target';
import { useWriteHere } from './here';
import { touched } from './read';
import type { Done, Edit } from './types';
import { useWrite } from './write';

export function useEdit(target: Target) {
  const { now, run, clear } = useWrite('/v1/edit');
  const { repo, pr, branch } = target;
  const edit = useCallback(
    async (what: Edit): Promise<Done | null> => {
      const said = await run({ repo, pr: pr ? Number(pr) : null, branch: branch ?? null, edit: what });
      touched([about('change', { repo, pr, branch }), '/v1/home']);
      return said;
    },
    [run, repo, pr, branch],
  );
  return { now, edit, clear };
}

export function useEditRow() {
  const last = useRef<Target | null>(null);
  const after = useCallback(() => {
    if (last.current) touched(['/v1/home'], [about('change', last.current)]);
  }, []);
  const { busy, press: send } = useWriteHere('/v1/edit', after);
  const press = useCallback(
    ({ repo, pr, branch }: Target, edit: Edit) => {
      last.current = { repo, pr, branch };
      return send({ repo, pr: pr ? Number(pr) : null, branch: branch ?? null, edit });
    },
    [send],
  );
  return { busy, press };
}

export function useEditHere({ repo, pr, branch }: Target) {
  const { busy, press: send } = useEditRow();
  const press = useCallback((edit: Edit) => send({ repo, pr, branch }, edit), [send, repo, pr, branch]);
  return { busy, press };
}
