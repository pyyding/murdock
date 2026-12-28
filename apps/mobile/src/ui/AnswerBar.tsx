import { useRouter } from '@/ui/navigation';
import type { Change } from '@/api/types';
import { machine } from '@/api/machine';
import { mayAnswer, useNext } from '@/api/next';
import type { Reading } from '@/api/read';
import { count } from '@/lib/names';
import { paramsOf, type Target } from '@/lib/target';
import { heldCount } from '@/lib/threads';
import { Bar, type Act } from './Bar';
import { c } from './theme';

export function AnswerBar({ ch, read, target, head, file, own = [], previous, following }: {
  ch: Change; read: Reading<unknown> & { reload: () => Promise<void> }; target: Target; head: string;
  file?: 'last' | 'middle'; own?: Act[]; previous?: () => void; following?: () => void;
}) {
  const router = useRouter();
  const canAct = machine.useNow()?.canAct ?? false;
  const next = useNext(ch);
  const held = canAct && ch.can.comment ? heldCount(ch) : 0;
  const open = (verdict: string) => () =>
    router.push({ pathname: '/verdict', params: { ...paramsOf(target), head, verdict, ...(file ? { file: '1' } : {}) } });

  const answer = file !== 'middle' && mayAnswer(ch, canAct) && !!head;
  const toNext = !file && !ch.mine && !ch.commit && (ch.verdict || ch.state !== 'open') && next
    ? { says: 'Next review', go: () => router.replace({ pathname: '/change', params: next.params }) } : null;
  const lands = ch.more.find((b) => b.op === 'merge');
  const merge = !file && canAct && !ch.mine && ch.state === 'open' && ch.verdict === 'approved' && lands
    ? { says: lands.label, go: () => router.push({ pathname: '/confirm', params: { repo: ch.repo, branch: ch.branch, op: 'merge', head, pr: ch.pr! } }) } : null;
  const ready = !!merge && !ch.gates.length && !ch.waits;
  const acts: (Act | null | false)[] = [
    answer && ch.can.request_changes && !ch.verdict && { says: 'Request changes', go: open('changes_requested') },
    answer && ch.can.approve && ch.verdict !== 'approved' && { says: 'Approve', go: open('approved'), color: toNext ? undefined : c.go },
    !ready && merge,
    toNext && { ...toNext, color: ready ? undefined : c.on },
    ready && merge && { ...merge, color: c.go },
    ...own,
  ];
  const all = acts.filter((a) => !!a);
  const away = read.error?.name === 'Unreachable';
  return (
    <Bar
      over={file ? c.page : c.grouped}
      previous={previous}
      following={following}
      strip={held ? { says: count(held, 'pending comment'), go: open('comment') } : undefined}
      acts={away && all.length ? [{ says: answer ? 'Reconnect to review' : 'Reconnect', go: () => void read.reload() }] : all}
    />
  );
}
