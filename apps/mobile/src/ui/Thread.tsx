import { showOptions } from '@/ui/device';
import * as Clipboard from 'expo-clipboard';
import * as Haptics from 'expo-haptics';
import { useState } from 'react';
import { useRouter } from '@/ui/navigation';
import { SymbolView } from '@/ui/controls';
import { Alert, Pressable, StyleSheet, Text, View } from 'react-native';
import type { Thread as ThreadT } from '@/api/types';
import { useEditHere } from '@/api/edit';
import { machine } from '@/api/machine';
import { touched } from '@/api/read';
import { useWrite } from '@/api/write';
import { placeOf } from '@/lib/lines';
import { plain } from '@/lib/markdown';
import { useAgo } from '@/lib/clock';
import { count } from '@/lib/names';
import { about, paramsOf, type Target } from '@/lib/target';
import { Word } from './Action';
import { Face } from './Face';
import { HeldActions } from './Held';
import { Markdown } from './Markdown';
import { Problem } from './Problem';
import { c, tones } from './theme';

type Comment = ThreadT['comments'][number];

export function ThreadCard({ thread, target, canComment, flat }: { thread: ThreadT; target: Target; canComment: boolean; flat?: boolean }) {
  const router = useRouter();
  const canAct = machine.useNow()?.canAct ?? false;
  const { now, run } = useWrite('/v1/resolve');
  const { press } = useEditHere(target);
  const [open, setOpen] = useState(false);
  const remove = (id: number) =>
    Alert.alert('Delete this comment?', 'It is gone for everybody.', [
      { text: 'Cancel', style: 'cancel' },
      { text: 'Delete', style: 'destructive', onPress: () => press({ type: 'delete_comment', comment: id }) },
    ]);
  const own = (k: Comment) => canAct && canComment && !!target.pr && k.mine && !k.pending;
  const menu = (k: Comment) => {
    Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
    const all: { says: string; run: () => void; grave?: boolean }[] = [
      ...(own(k) ? [{ says: 'Edit', run: () => router.push({ pathname: '/edit', params: { ...paramsOf(target), field: 'comment', comment: String(k.id) } }) }] : []),
      { says: 'Copy text', run: () => void Clipboard.setStringAsync(k.body) },
      ...(own(k) ? [{ says: 'Delete', run: () => remove(k.id), grave: true }] : []),
    ];
    const grave = all.findIndex((o) => o.grave);
    showOptions(
      { options: [...all.map((o) => o.says), 'Cancel'], cancelButtonIndex: all.length, ...(grave < 0 ? {} : { destructiveButtonIndex: grave }) },
      (n) => all[n]?.run(),
    );
  };
  const root = thread.comments[0];
  const write = canAct && canComment && target.pr && !root?.pending;
  const folded = thread.resolved && !open;
  const replies = thread.comments.length - 1;
  const turn = write ? (
    <Word
      label={thread.resolved ? 'Reopen' : 'Resolve'}
      busy={now.state === 'sending'}
      onPress={async () => {
        const said = await run({ repo: target.repo, pr: Number(target.pr), thread: thread.id, resolved: !thread.resolved });
        if (said) touched([about('change', target)]);
      }}
    />
  ) : null;
  const { at } = thread;
  const place = at && thread.outdated ? placeOf(at) : at && !flat && at.start !== null ? `Lines ${at.start}–${at.new ?? at.old}` : null;
  return (
    <View style={[styles.card, flat && styles.flat]}>
      {thread.outdated ? <Text style={[styles.state, { color: tones.warn }]}>{['Outdated', place].filter(Boolean).join(' · ')}</Text>
        : place ? <Text style={styles.state}>{place}</Text> : null}
      {thread.resolved ? (
        <Pressable accessibilityRole="button" accessibilityState={{ expanded: open }} onPress={() => setOpen(!open)} style={({ pressed }) => [styles.fold, pressed && styles.held]}>
          <Text style={styles.done}>✓ Resolved</Text>
          {folded ? <Text numberOfLines={1} style={[styles.state, styles.grow]}>{[plain(root?.body ?? ''), replies ? count(replies, 'reply', 'replies') : null].filter(Boolean).join(' · ')}</Text> : <View style={styles.grow} />}
          <SymbolView name={open ? 'chevron.up' : 'chevron.down'} size={13} tintColor={c.text3} />
        </Pressable>
      ) : null}
      {folded ? null : thread.comments.map((k, n) => (
        <View key={k.id} style={n > 0 && styles.reply}>
          <Pressable
            onLongPress={() => menu(k)}
            accessibilityHint={own(k) ? 'Hold to edit or delete it' : 'Hold to copy it'}
            accessibilityActions={[{ name: 'more', label: 'More about this comment' }]}
            onAccessibilityAction={() => menu(k)}
            style={({ pressed }) => [styles.comment, pressed && styles.held]}>
            <View style={styles.head}>
              <Face name={k.author} url={k.face} size={20} />
              <Text style={styles.who}>
                {k.mine ? 'You' : k.author}
                <When of={k} />
              </Text>
            </View>
            <Markdown small still>{k.body}</Markdown>
          </Pressable>
          {k.pending && canAct ? <HeldActions of={k} lost={thread.outdated && k === root ? at : null} target={target} /> : null}
        </View>
      ))}
      {write ? (
        <View style={styles.actions}>
          {folded ? null : <Word label="Reply" onPress={() => router.push({ pathname: '/write', params: { ...paramsOf(target), parent: String(thread.id), to: root?.mine ? 'yourself' : (root?.author ?? '') } })} />}
          {turn}
        </View>
      ) : null}
      <Problem now={now} />
    </View>
  );
}

function When({ of: k }: { of: { pending: boolean; created: string } }) {
  const age = useAgo(k.created);
  return <Text style={styles.when}>{` · ${k.pending ? 'Pending' : age}`}</Text>;
}

const styles = StyleSheet.create({
  card: { marginHorizontal: 12, marginVertical: 8, padding: 12, gap: 10, borderRadius: 16, backgroundColor: c.card, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line },
  flat: { marginHorizontal: 0, marginVertical: 0 },
  state: { fontSize: 13, lineHeight: 18, color: c.text2 },
  comment: { gap: 4 },
  head: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  held: { opacity: 0.6 },
  who: { fontSize: 15, lineHeight: 20, fontWeight: '600', color: c.text },
  when: { fontSize: 13, fontWeight: '400', color: c.text2 },
  actions: { flexDirection: 'row', gap: 28, minHeight: 44, marginBottom: -8, alignItems: 'center' },
  fold: { flexDirection: 'row', alignItems: 'center', gap: 8, minHeight: 32 },
  done: { fontSize: 15, lineHeight: 20, fontWeight: '600', color: tones.good },
  grow: { flex: 1 },
  reply: { paddingTop: 10, borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line },
});
