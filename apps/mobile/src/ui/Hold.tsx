import { shareLink } from '@/ui/device';
import { Button, ContextMenu, Menu, Section } from '@/ui/controls';
import * as Clipboard from 'expo-clipboard';
import { useRouter } from 'expo-router';
import { useRef, type ReactNode } from 'react';
import { Alert } from 'react-native';
import { useEditRow } from '@/api/edit';
import { machine } from '@/api/machine';
import { useWithdraw } from '@/api/next';
import { readNow, touched } from '@/api/read';
import type { Change, MineRow, OpButton, ReviewRow } from '@/api/types';
import { isGrave, symbolOf } from '@/lib/ops';
import { readUpTo } from '@/lib/seen';
import { markReady, readyFromRow, waiting } from '@/lib/ready';
import { asRow, type Stack } from '@/lib/stacks';
import { about, changeOf, type Target } from '@/lib/target';
import { openLink } from './Markdown';

type Item = { says: string; symbol: string; go: () => void; grave?: boolean };
export type HoldItem = Item | { says: string; of: HoldItem[][] };

export function Hold({ items, children }: { items: HoldItem[][]; children: ReactNode }) {
  const groups = items.filter((g) => g.length);
  if (!groups.length) return children;
  return (
    <ContextMenu>
      <ContextMenu.Trigger>{children}</ContextMenu.Trigger>
      <ContextMenu.Items><Groups of={groups} /></ContextMenu.Items>
    </ContextMenu>
  );
}

function Groups({ of }: { of: HoldItem[][] }) {
  return of.filter((g) => g.length).map((g) => (
    <Section key={g[0].says}>
      {g.map((i) => 'of' in i
        ? <Menu key={i.says} label={i.says}><Groups of={i.of} /></Menu>
        : <Button key={i.says} label={i.says} systemImage={i.symbol as any} role={i.grave ? 'destructive' : undefined} onPress={i.go} />)}
    </Section>
  ));
}

export const links = (url: string | null, branch: string): Item[] => [
  ...(url ? [
    { says: 'Open in browser', symbol: 'safari', go: () => openLink(url) },
    { says: 'Copy link', symbol: 'link', go: () => void Clipboard.setStringAsync(url) },
    { says: 'Share link', symbol: 'square.and.arrow.up', go: () => void shareLink(url) },
  ] : []),
  ...(branch ? [{ says: 'Copy branch name', symbol: 'arrow.triangle.branch', go: () => void Clipboard.setStringAsync(branch) }] : []),
];

export const foundHold = (r: { url: string | null }): HoldItem[][] => [links(r.url, '')];

export function askToDecline(pr: number, decline: () => void) {
  Alert.alert(`Decline #${pr}?`, 'It closes without merging. The branch and its commits stay.', [
    { text: 'Cancel', style: 'cancel' },
    { text: 'Decline', style: 'destructive', onPress: decline },
  ]);
}

const askThem = (names: string) =>
  new Promise<boolean>((said) =>
    Alert.alert(`Ready for review, and ask ${names}?`, undefined, [
      { text: 'Cancel', style: 'cancel', onPress: () => said(false) },
      { text: 'Ready, and ask', onPress: () => said(true) },
    ], { onDismiss: () => said(false) }));

export function useMineHold() {
  const router = useRouter();
  const may = machine.useNow()?.canAct ?? false;
  const { press } = useEditRow();
  const going = useRef(false);
  const ready = async (target: Target) => {
    if (going.current) return;
    going.current = true;
    try {
      const ch = await readNow<Change>(about('change', target));
      if (!ch.draft && !waiting(ch).length) return void touched(['/v1/home'], [], true);
      await readyFromRow(ch, askThem, (of) => markReady(of, (edit) => press(target, edit)));
    } catch (e) {
      Alert.alert('Not done', (e as Error).message);
    } finally {
      going.current = false;
    }
  };
  const one = (r: MineRow): HoldItem[][] => {
    const target = { repo: r.repo, ...(r.pr ? { pr: String(r.pr) } : { branch: r.branch }) };
    const head = readUpTo.get()[about('change', target)];
    const op = (b: OpButton): HoldItem => ({
      says: b.label, symbol: symbolOf(b.op), grave: isGrave(b.op),
      go: () => router.push({ pathname: '/confirm', params: { repo: r.repo, branch: r.branch, op: b.op, ...(b.op === 'merge' ? { head, pr: r.pr } : {}) } }),
    });
    const pr: HoldItem[] = r.open && r.pr ? [
      { says: 'Edit title', symbol: 'textformat', go: () => router.push({ pathname: '/edit', params: { ...target, field: 'title' } }) },
      { says: 'Edit description', symbol: 'text.alignleft', go: () => router.push({ pathname: '/edit', params: { ...target, field: 'description' } }) },
      { says: 'Change reviewers', symbol: 'person.badge.plus', go: () => router.push({ pathname: '/people', params: target }) },
      { says: r.draft ? 'Ready for review' : 'Back to draft', symbol: r.draft ? 'eyes' : 'pencil', go: () => void (r.draft ? ready(target) : press(target, { type: 'draft', on: true })) },
      { says: 'Decline', symbol: 'xmark.circle', grave: true, go: () => askToDecline(r.pr!, () => void press(target, { type: 'decline' })) },
    ] : [];
    const ops = may ? [...(r.op ? [r.op] : []), ...r.more].filter((b) => b.op !== 'merge' || head) : [];
    return [ops.map(op), links(r.url, r.branch), may ? pr : []];
  };
  return {
    one,
    stack: ({ repo, rows }: Stack): HoldItem[][] => {
      if (rows.length === 1) return one(rows[0]);
      const { next } = asRow({ repo, rows });
      const first = may && next.op ? one(next)[0].filter((i) => i.says === next.op!.label) : [];
      return [first, rows.map((r) => ({ says: r.title || r.branch, of: [[{ says: 'Open', symbol: 'doc.text', go: () => router.push(changeOf(r.repo, r)) }], ...one(r)] }))];
    },
  };
}

export function useReviewHold() {
  const router = useRouter();
  const withdraw = useWithdraw();
  const may = machine.useNow()?.canAct ?? false;
  return (r: ReviewRow): HoldItem[][] => {
    const target = { repo: r.repo, pr: String(r.pr) };
    const answer = (verdict: string) => () =>
      router.push({ pathname: '/verdict', params: { ...target, verdict, head: readUpTo.get()[about('change', target)] ?? '', list: '1' } });
    const mine: HoldItem[] = !may ? [] : [
      ...(r.verdict !== 'approved' ? [{ says: 'Approve', symbol: 'checkmark.circle', go: answer('approved') }] : []),
      ...(r.verdict !== 'changes_requested' && r.can_request_changes ? [{ says: 'Request changes', symbol: 'exclamationmark.bubble', go: answer('changes_requested') }] : []),
      ...(r.verdict ? [{ says: r.verdict === 'approved' ? 'Withdraw approval' : 'Withdraw request', symbol: 'arrow.uturn.backward', go: () => withdraw(target, r.verdict!) }] : []),
    ];
    return [mine, links(r.url, r.branch)];
  };
}
