import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { Fragment, useEffect, useRef, useState } from 'react';
import { StyleSheet, Text, TextInput, useWindowDimensions, View } from 'react-native';
import { touched, useRead } from '@/api/read';
import type { Change, FileView } from '@/api/types';
import { useWrite } from '@/api/write';
import { apart } from '@/lib/apart';
import { draft, elsewhere, keepDraft, leaving, placed, setLeaving } from '@/lib/drafts';
import { useLeave } from '@/lib/leave';
import { around, linesAt, placeOf, spanOf, textOf } from '@/lib/lines';
import { about, targetOf } from '@/lib/target';
import { held, heldCount } from '@/lib/threads';
import { Action, Word } from '@/ui/Action';
import { CloseButton } from '@/ui/CloseButton';
import { felt } from '@/ui/felt';
import { Mentions } from '@/ui/Mentions';
import { Problem } from '@/ui/Problem';
import { Sheet } from '@/ui/Sheet';
import { c, mono } from '@/ui/theme';

const SHOWN = 10;

function Write() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const router = useRouter();
  const { leave, still } = useLeave();
  const { width, fontScale } = useWindowDimensions();
  const where = p.held ? placed(about('change', target), 'move', p.held) : placed(about('change', target), p.parent, p.path, p.line, p.old, p.says);
  const ch = useRead<Change>(about('change', target)).data;
  const found = p.held && ch ? held(ch, p.held) : null;
  const [moves, setMoves] = useState(found);
  const [body, setBody] = useState(() => draft(where)?.text ?? moves?.body ?? '');
  if (found && !moves) {
    setMoves(found);
    setBody(draft(where)?.text ?? found.body);
  }
  // Written as a new one it would stand twice.
  const gone = !!p.held && !!ch && !moves;
  const [caret, setCaret] = useState(body.length);
  const [other, setOther] = useState(() => (p.held || draft(where) ? null : elsewhere(where)));
  const post = useWrite('/v1/comment');
  const hold = useWrite('/v1/review/add');
  const move = useWrite('/v1/review/move');
  const [how, setHow] = useState<'post' | 'hold'>('post');
  const now = moves ? move.now : how === 'hold' ? hold.now : post.now;
  const file = useRead<FileView>(p.path ? about('file', target, { path: p.path, rev: p.rev }) : null).data;
  const tapped = p.path ? { path: p.path, new: p.line ? Number(p.line) : null, old: p.old ? Number(p.old) : null, start: p.start ? Number(p.start) : null } : null;
  const [from, setFrom] = useState(tapped?.start ?? null);
  const at = tapped && { ...tapped, start: from };
  const ends = file && at ? linesAt(file, at) : null;
  const span = file && ends ? spanOf(file, ends.first, ends.last) : null;
  const above = (() => {
    const lines = file?.hunks.find((h) => ends && h.lines.includes(ends.first))?.lines;
    const up = lines && ends ? lines.slice(0, lines.indexOf(ends.first)).findLast((l) => l[at!.new !== null ? 'new' : 'old'] !== null) : undefined;
    return up && !up.unpushed ? up : null;
  })();
  const side = at?.new !== null ? 'new' : 'old';
  const code = file && span ? around(file, span).map(({ line, on }) => ({ text: textOf(line), on, cut: line.cut })) : [{ text: p.says || ' ', on: true, cut: undefined }];
  const shown = code.length > SHOWN ? [...code.slice(0, SHOWN / 2), null, ...code.slice(-SHOWN / 2)] : code;
  const before = leaving.useNow().has(where) && now.state !== 'sending';
  const waited = useRef(false);
  useEffect(() => {
    if (waited.current && !before) setBody(draft(where)?.text ?? moves?.body ?? '');
    waited.current = before;
  }, [before, where, moves]);
  const sending = now.state === 'sending' || before;
  const moved = p.path ? now.state === 'refused' && now.moved : false;
  const off = (!!p.held && !moves) || !body.trim() || sending || now.state === 'done';

  const write = (text: string) => {
    setBody(text);
    keepDraft(where, text, moves?.body);
  };
  const send = async (how: 'post' | 'hold') => {
    setHow(how);
    setLeaving(where, true);
    const words = { repo: target.repo, pr: Number(target.pr), body: body.trim(), at };
    const said = moves && at
      ? await move.run({ ...words, at, comment: moves.id, was: moves.body, rev: p.rev })
      : await (how === 'hold' ? hold : post).run({ ...words, parent: p.parent ? Number(p.parent) : null, rev: p.path ? p.rev : null });
    if (said) keepDraft(where, '');
    setLeaving(where, false);
    if (said) touched([about('change', target)]);
    felt(!!said);
    if (!said) return;
    if (!moves) leave();
    else if (still()) router.dismiss(2);
  };

  const reviewing = !!ch && heldCount(ch) > 0;
  const ways = p.held ? (['hold'] as const) : ch?.can.review ? (reviewing ? (['post', 'hold'] as const) : (['hold', 'post'] as const)) : (['post'] as const);
  const tall = width / fontScale < 355;

  return (
    <>
      <Stack.Screen options={{ title: moves ? 'Move comment' : p.parent ? `Reply to ${p.to || 'thread'}` : 'Comment' }} />
      <CloseButton />
      <Sheet
        gap={p.path ? 8 : 12}
        atEnd={caret >= body.length}
        foot={
          <>
            <Problem now={now} />
            {moved || gone ? (
              <>
                <Text style={styles.note}>{gone ? 'This comment changed in your review, so it was not moved. Start again from there.' : 'Your words are kept. Pick the line again and they are offered there.'}</Text>
                <Action label="Back to the file" onPress={() => router.back()} />
              </>
            ) : (
              <View style={tall ? styles.tall : styles.ways}>
                {ways.map((w, n) => (
                  <View key={w} style={tall ? null : styles.way}>
                    <Action
                      quiet={n < ways.length - 1}
                      label={now.state === 'unheard' && how === w ? 'Try again' : moves ? 'Move to this line' : w === 'post' ? 'Post now' : reviewing ? 'Add to review' : 'Start review'}
                      busy={sending && how === w}
                      doing="Sending…"
                      off={off || (now.state === 'unheard' && how !== w)}
                      onPress={() => send(w)}
                    />
                  </View>
                ))}
              </View>
            )}
          </>
        }>
        {p.path ? (
          <>
            <Text selectable style={styles.where}>{at && placeOf(at)}</Text>
            <View style={styles.excerpt}>
              {shown.map((l, n) => (
                <Fragment key={n}>
                  <Text numberOfLines={!l?.on ? 1 : l.cut ? 4 : undefined} style={[styles.code, l ? l.on && styles.on : styles.dim]}>{l ? l.text || ' ' : '…'}</Text>
                  {l?.on && l.cut ? <Text style={[styles.cut, styles.on]}>{l.cut}</Text> : null}
                </Fragment>
              ))}
            </View>
            {ch?.can.comment_lines && !sending && (above || from !== null) ? (
              <View style={styles.more}>
                {above ? <Word label="Add line above" onPress={() => setFrom(above[side])} /> : null}
                {from !== null && span ? <Word label="Remove top line" onPress={() => setFrom(span.lines.length > 2 ? span.lines[1][side] : null)} /> : null}
              </View>
            ) : null}
          </>
        ) : null}
        {other && !body.trim() ? (
          <View style={styles.draft}>
            <Text style={styles.note}>You wrote this and did not send it</Text>
            <Text numberOfLines={4} style={styles.words}>{other.text}</Text>
            <Word
              label="Resume draft"
              onPress={() => {
                keepDraft(other.where, '');
                write(other.text);
                setOther(null);
              }}
            />
          </View>
        ) : null}
        <TextInput
          autoFocus
          multiline
          scrollEnabled={false}
          editable={!sending}
          value={body}
          onChangeText={(t) => {
            write(t);
            setCaret(t.length);
          }}
          onSelectionChange={(e) => setCaret(e.nativeEvent.selection.end)}
          placeholder="Write a comment…"
          placeholderTextColor={c.text2 as string}
          accessibilityLabel="Comment"
          style={[styles.input, p.path ? styles.short : null]}
        />
        <Mentions repo={target.repo} text={body} caret={caret} onPick={(text, at) => { write(text); setCaret(at); }} />
      </Sheet>
    </>
  );
}

export default apart(Write);

const styles = StyleSheet.create({
  where: { fontFamily: mono, fontSize: 13, lineHeight: 18, color: c.text2 },
  excerpt: { paddingVertical: 12, borderRadius: 12, backgroundColor: c.fill, overflow: 'hidden' },
  code: { paddingHorizontal: 12, fontFamily: mono, fontSize: 13, lineHeight: 20, color: c.text2 },
  on: { color: c.text, backgroundColor: c.picked },
  cut: { paddingHorizontal: 12, fontSize: 13, lineHeight: 20 },
  dim: { color: c.text3 },
  more: { flexDirection: 'row', flexWrap: 'wrap', columnGap: 28, minHeight: 44, alignItems: 'center' },
  draft: { gap: 6, padding: 12, borderRadius: 12, backgroundColor: c.fill },
  words: { fontSize: 15, lineHeight: 21, color: c.text },
  input: { minHeight: 96, fontSize: 17, lineHeight: 24, color: c.text, textAlignVertical: 'top' },
  short: { minHeight: 48 },
  note: { fontSize: 15, lineHeight: 20, color: c.text2 },
  ways: { flexDirection: 'row', gap: 12 },
  way: { flex: 1 },
  tall: { flexDirection: 'column-reverse', gap: 8 },
});
