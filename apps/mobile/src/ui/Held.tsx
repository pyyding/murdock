import { useRouter } from '@/ui/navigation';
import { useCallback } from 'react';
import { Alert, StyleSheet, Text, View } from 'react-native';
import { useWriteHere } from '@/api/here';
import { touched } from '@/api/read';
import type { At, CommentRow } from '@/api/types';
import { placeOf } from '@/lib/lines';
import { about, paramsOf, type Target } from '@/lib/target';
import { heldKey, type Held } from '@/lib/threads';
import { Word } from './Action';
import { Markdown } from './Markdown';
import { c, mono, tones } from './theme';

/** `lost` is the place a comment had before its lines changed: it is sent only once it stands on others. */
export function HeldActions({ of, lost, target }: { of: CommentRow; lost: At | null; target: Target }) {
  const router = useRouter();
  const path = about('change', target);
  const after = useCallback(() => void touched([path]), [path]);
  const { busy, press } = useWriteHere('/v1/review/edit', after);
  const discard = () =>
    Alert.alert('Discard this comment?', 'Nobody has seen it.', [
      { text: 'Cancel', style: 'cancel' },
      { text: 'Discard', style: 'destructive', onPress: () => void press({ repo: target.repo, pr: Number(target.pr), comment: of.id, was: of.body, body: null }) },
    ]);
  return (
    <View style={styles.acts}>
      {lost ? <Word label="Choose a line" onPress={() => router.push({ pathname: '/file', params: { ...paramsOf(target), path: lost.path, held: heldKey(lost, of.body) } })} />
        : <Word label="Edit" onPress={() => router.push({ pathname: '/edit', params: { ...paramsOf(target), field: 'comment', comment: String(of.id), waits: '1' } })} />}
      <Word label="Discard" busy={busy} onPress={discard} />
    </View>
  );
}

export function HeldCard({ of: h, target }: { of: Held; target: Target }) {
  return (
    <View style={styles.card}>
      <Text style={styles.where}>{h.at ? placeOf(h.at) : h.to ? `Reply to ${h.to}` : 'On the pull request'}</Text>
      <Markdown small>{h.comment.body}</Markdown>
      {h.lost ? <Text style={styles.lost}>This line changed.</Text> : null}
      <HeldActions of={h.comment} lost={h.lost ? h.at : null} target={target} />
    </View>
  );
}

const styles = StyleSheet.create({
  card: { gap: 8, padding: 12, paddingBottom: 4, borderRadius: 12, backgroundColor: c.fill },
  where: { fontFamily: mono, fontSize: 13, lineHeight: 18, color: c.text2 },
  lost: { fontSize: 15, lineHeight: 20, color: tones.warn },
  acts: { flexDirection: 'row', gap: 28, minHeight: 44, alignItems: 'center' },
});
