import { useCallback } from 'react';
import { Alert } from 'react-native';
import { about, type Target } from '@/lib/target';
import { amend } from './read';
import type { Change } from './types';
import { useWrite } from './write';

let before: Promise<unknown> = Promise.resolve();

export function useViewed(target: Target, rev: string | undefined) {
  const { run } = useWrite('/v1/viewed');
  return useCallback(
    async (path: string, on: boolean) => {
      if (!rev) return;
      const show = (viewed: boolean) =>
        amend<Change>(about('change', target), (ch) => ({ ...ch, files: ch.files.map((f) => (f.path === path ? { ...f, viewed } : f)) }));
      show(on);
      const mine = before.then(() => run({ repo: target.repo, pr: target.pr ? Number(target.pr) : null, branch: target.branch ?? null, path, rev, on }));
      before = mine.catch(() => {});
      const said = await mine;
      if (said) return;
      show(!on);
      Alert.alert('Not marked', 'The computer did not take the mark. The file may have changed; pull down to read it again.');
    },
    [run, rev, target],
  );
}
