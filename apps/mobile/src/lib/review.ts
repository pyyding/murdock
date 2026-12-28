import type { Change } from '../api/types.ts';
import { count } from './names.ts';

export type Choice = 'comment' | 'approved' | 'changes_requested';

/** Why `choice` is not offered any more, though the page before it did offer it. */
export function closed(choice: Choice | null, ch: Pick<Change, 'state' | 'verdict'>): string | null {
  if (ch.state === 'declined') return 'This pull request was declined, so it takes no review now.';
  if (ch.state === 'merged') return 'This pull request has merged, so it takes no review now.';
  if (!choice) return null;
  if (ch.verdict === choice) return choice === 'approved' ? 'You have approved it already.' : 'You have requested changes already.';
  return 'This answer cannot be given now.';
}

export function sending(choice: Choice | null, held: number, words: boolean, lost = 0, owed = false): { says: string; needs: string | null } {
  const goes = [words ? 'summary' : '', held ? count(held, 'comment') : ''].filter(Boolean).join(' + ');
  const also = goes ? ` and send ${goes}` : '';
  const needs = lost ? `The line under ${count(lost, 'comment')} changed. Choose a line for ${lost === 1 ? 'it' : 'each'}, or discard ${lost === 1 ? 'it' : 'them'}.` : null;
  switch (choice) {
    case 'approved':
      return { says: `Approve${also}`, needs };
    case 'changes_requested':
      return { says: `Request changes${also}`, needs: needs ?? (held || words || owed ? null : 'Add a summary or comment.') };
    case 'comment':
      return { says: `Send ${goes || 'summary'}`, needs: needs ?? (held || words ? null : 'Write a summary first.') };
    case null:
      return { says: 'Send', needs: 'Pick an answer.' };
  }
}
