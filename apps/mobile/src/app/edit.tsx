import { keyboard } from '@/ui/device';
import { Stack, useLocalSearchParams } from '@/ui/navigation';
import { useState } from 'react';
import { KeyboardAvoidingView, StyleSheet, Text, TextInput, View } from 'react-native';
import { useEdit } from '@/api/edit';
import { touched, useRead } from '@/api/read';
import { useWrite } from '@/api/write';
import type { Change } from '@/api/types';
import { apart } from '@/lib/apart';
import { draft, keepDraft, placed } from '@/lib/drafts';
import { useLeave } from '@/lib/leave';
import { about, targetOf, type Target } from '@/lib/target';
import { Action } from '@/ui/Action';
import { CloseButton } from '@/ui/CloseButton';
import { felt } from '@/ui/felt';
import { Scroll } from '@/ui/Scroll';
import { Empty } from '@/ui/native';
import { Mentions } from '@/ui/Mentions';
import { Problem } from '@/ui/Problem';
import { c, tones } from '@/ui/theme';

const names = { title: 'Title', description: 'Description', comment: 'Edit comment' } as const;
type Field = keyof typeof names;

function standing(ch: Change, field: Field, comment: number): string | null {
  if (field === 'title') return ch.title;
  if (field === 'description') return ch.written;
  return ch.threads.flatMap((t) => t.comments).find((k) => k.id === comment)?.body ?? null;
}

function EditText() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const field = p.field as Field;
  const read = useRead<Change>(about('change', target));
  const is = read.data && standing(read.data, field, Number(p.comment));
  const [first, setFirst] = useState<string | null>(null);
  if (first === null && is !== null) setFirst(is);
  return (
    <>
      <Stack.Screen options={{ title: names[field] }} />
      <CloseButton />
      {first === null ? <Empty of={read} what="the change" shape="text" /> : <Words is={is ?? first} gone={!!read.data && is === null} field={field} target={target} comment={Number(p.comment)} waits={p.waits === '1'} />}
    </>
  );
}

export default apart(EditText);

function Words({ is, gone, field, target, comment, waits }: { is: string; gone: boolean; field: Field; target: Target; comment: number; waits: boolean }) {
  const { leave } = useLeave();
  const where = placed(about('change', target), field, comment || null);
  const [kept] = useState(() => draft(where));
  const [was, setWas] = useState(kept?.was ?? is);
  const [text, setText] = useState(kept?.text ?? is);
  const [caret, setCaret] = useState(text.length);
  const changed = useEdit(target);
  const held = useWrite('/v1/review/edit');
  const { now, clear } = waits ? held : changed;
  const sending = now.state === 'sending';
  const moved = now.state === 'refused' && now.moved;
  const same = text.trim() === was.trim();

  const write = (t: string) => {
    setText(t);
    keepDraft(where, t.trim() === was.trim() ? '' : t, was);
  };
  const save = async () => {
    const said = waits
      ? await held.run({ repo: target.repo, pr: Number(target.pr), comment, was, body: text.trim() })
      : await changed.edit(field === 'comment' ? { type: 'comment', comment, was, now: text.trim() } : { type: field, was, now: text.trim() });
    felt(!!said);
    if (waits) touched([about('change', target)]);
    if (!said) return;
    keepDraft(where, '');
    leave();
  };

  return (
    <>
      <Stack.Toolbar placement="right">
        <Stack.Toolbar.Button
          variant="prominent"
          tintColor={c.ink}
          disabled={gone || sending || now.state === 'done' || moved || same || (field !== 'description' && !text.trim())}
          onPress={save}>
          {now.state === 'unheard' ? 'Try again' : 'Save'}
        </Stack.Toolbar.Button>
      </Stack.Toolbar>
      <KeyboardAvoidingView behavior={keyboard} style={styles.fill}>
        <Scroll keyboardShouldPersistTaps="handled" contentContainerStyle={styles.page}>
          {gone ? <Text accessibilityRole="alert" style={[styles.note, { color: tones.warn }]}>This comment was deleted meanwhile. Your words are still here to copy.</Text> : <Problem now={now} />}
          {moved && !gone ? (
            <View style={styles.theirs}>
              <Text style={styles.note}>It says this now:</Text>
              <Text selectable style={styles.body}>{is || 'Nothing'}</Text>
              <Action
                label="Keep mine instead"
                quiet
                off={is === was}
                onPress={() => {
                  setWas(is);
                  keepDraft(where, text, is);
                  clear();
                }}
              />
            </View>
          ) : null}
          <TextInput
            autoFocus
            multiline
            editable={!sending}
            value={text}
            onChangeText={(t) => {
              write(t);
              setCaret(t.length);
            }}
            onSelectionChange={(e) => setCaret(e.nativeEvent.selection.end)}
            accessibilityLabel={names[field]}
            style={[styles.input, field === 'title' && styles.title]}
          />
          {field === 'comment' ? <Mentions repo={target.repo} text={text} caret={caret} onPick={(t, at) => { write(t); setCaret(at); }} /> : null}
          <Text style={styles.note}>
            {sending ? 'Saving…' : field === 'description' ? 'Markdown works here.' : waits ? 'Part of your review. Nobody sees it until you send that.' : field === 'comment' ? 'Everybody on the pull request sees the new words.' : ' '}
          </Text>
        </Scroll>
      </KeyboardAvoidingView>
    </>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  page: { paddingVertical: 16, gap: 12 },
  theirs: { gap: 8 },
  body: { fontSize: 15, lineHeight: 21, color: c.text },
  input: { minHeight: 120, fontSize: 17, lineHeight: 24, color: c.text, textAlignVertical: 'top' },
  title: { minHeight: 0, fontSize: 20, lineHeight: 26, fontWeight: '600' },
  note: { fontSize: 13, lineHeight: 18, color: c.text2 },
});
