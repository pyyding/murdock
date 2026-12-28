import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { useRef, useState } from 'react';
import { Keyboard, Pressable, StyleSheet, Text, TextInput, type TextInputInstance } from 'react-native';
import type { Change } from '@/api/types';
import { answered, mayAnswer } from '@/api/next';
import { machine } from '@/api/machine';
import { touched, useRead } from '@/api/read';
import { useWrite } from '@/api/write';
import { apart } from '@/lib/apart';
import { draft, keepDraft, summaryOf, unsent } from '@/lib/drafts';
import { count, repoName } from '@/lib/names';
import { useLargeText } from '@/lib/large';
import { useLeave } from '@/lib/leave';
import { closed, sending, type Choice } from '@/lib/review';
import { about, paramsOf, targetOf } from '@/lib/target';
import { heldOf, threadsSay } from '@/lib/threads';
import { Action } from '@/ui/Action';
import { Choices } from '@/ui/Choices';
import { CloseButton } from '@/ui/CloseButton';
import { SymbolView } from '@/ui/controls';
import { felt } from '@/ui/felt';
import { HeldCard } from '@/ui/Held';
import { Mentions } from '@/ui/Mentions';
import { Empty } from '@/ui/native';
import { Problem } from '@/ui/Problem';
import { Sheet, useTyping } from '@/ui/Sheet';
import { Told, type Said } from '@/ui/Told';
import { c, tones } from '@/ui/theme';

const owed = new Set<string>();

function SubmitReview() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const router = useRouter();
  const { leave, still } = useLeave();
  const path = about('change', target);
  const { data: ch, ...read } = useRead<Change>(path);
  const canAct = machine.useNow()?.canAct ?? false;
  const large = useLargeText();
  const typing = useTyping();
  const answer = useWrite('/v1/verdict');
  const batch = useWrite('/v1/review/send');
  const where = summaryOf(path);
  const [words, setWords] = useState(() => draft(where)?.text ?? '');
  const [caret, setCaret] = useState(words.length);
  const [choice, setChoice] = useState<Choice | null>((['comment', 'approved', 'changes_requested'] as const).find((v) => v === p.verdict) ?? null);
  const field = useRef<TextInputInstance>(null);
  const [told, setTold] = useState<(Said & { unsure: boolean }) | null>(null);

  const [first, setFirst] = useState<string | null>(null);
  const unread = p.list === '1' && !p.head;
  if (ch?.head && first === null) setFirst(ch.head);
  const head = unread ? (first ?? ch?.head ?? '') : (p.head ?? '');

  if (!ch) return <Empty of={{ data: null, ...read }} what="the change" />;

  const held = heldOf(ch);
  const lost = held.filter((h) => h.lost).length;
  const body = words.trim();
  const may = mayAnswer(ch, canAct);
  // An answer on its way stays in the list: the host may have it already.
  const tried = answer.now.state !== 'ready' && answer.now.state !== 'done' ? choice : null;
  const choices = [
    ...(ch.can.comment ? [{ id: 'comment' as const, says: 'Comment' }] : []),
    ...(may && ch.can.approve && (ch.verdict !== 'approved' || tried === 'approved') ? [{ id: 'approved' as const, says: 'Approve' }] : []),
    ...(may && ch.can.request_changes && (ch.verdict !== 'changes_requested' || tried === 'changes_requested') ? [{ id: 'changes_requested' as const, says: 'Request changes' }] : []),
  ];
  const verdict = choice === 'comment' ? null : choice;
  const { says, needs } = sending(choice, held.length, !!body, lost, owed.has(`${path} ${head} ${choice}`));
  const now = verdict ? answer.now : batch.now;
  const offered = choices.some((x) => x.id === choice);
  const shut = offered || now.state === 'done' ? null : closed(choice, ch);
  const waits = shut ?? needs ?? (verdict && !head ? 'Open the change first, so that your answer is for what you read.' : null);
  const busy = now.state === 'sending';
  const frozen = busy || now.state === 'unheard';
  const moved = verdict !== null && ch.state === 'open' && ((!!head && ch.head !== head) || (now.state === 'refused' && now.moved));

  const threads = threadsSay(ch)?.link;
  const failed = ch.builds.filter((b) => b.state === 'failed').map((b) => b.name);
  const others = ch.reviewers.filter((r) => !r.is_me && r.verdict === 'changes_requested').map((r) => r.name);
  const left = unsent(path);

  const toChange = () => router.dismissTo({ pathname: '/change', params: paramsOf(target) });
  const toThreads = () => router.push({ pathname: '/about', params: { ...paramsOf(target), over: '1' } });
  const done = () => (p.file === '1' && verdict && still() ? toChange() : leave());
  const write = (text: string) => {
    setWords(text);
    keepDraft(where, text);
  };

  const send = async () => {
    const [repo, pr] = [target.repo, Number(target.pr)];
    const said = verdict
      ? await answer.run({ repo, pr, verdict, head: head || null, body: body || null, held: held.length })
      : await batch.run({ repo, pr, comments: held.length, body: body || null });
    if (said && verdict && !said.verdict_left) answered(repo, pr, verdict);
    if (said && verdict) {
      if (said.verdict_left && !said.body_left && !said.held_left) owed.add(`${path} ${head} ${verdict}`);
      else if (!said.verdict_left) for (const o of owed) if (o.startsWith(`${path} `)) owed.delete(o);
    }
    if (said && !said.body_left) write('');
    felt(!!said);
    touched([path, '/v1/home']);
    if (!said) return;
    const why = said.held_left ?? said.body_left ?? said.verdict_left;
    if (why) setTold({ title: said.said, says: why, unsure: said.verdict_unsure && !said.held_left && !said.body_left });
    else done();
  };

  const back = () => {
    answer.clear();
    batch.clear();
    setTold(null);
  };

  const at = [`${repoName(ch.repo)} #${ch.pr}`, (head || ch.head)?.slice(0, 7)].filter(Boolean).join(' · ');
  const picked = choices.find((x) => x.id === choice);

  if (told) return <Told title={told.title} says={told.unsure ? `${told.says}\n\nLook at the change before you answer again.` : `${told.says}\n\nWhat was not sent is kept, and only that goes next time.`} way={{ says: 'Close', go: done }} done="Back to the review" onDone={back} />;
  return (
    <>
      <Stack.Screen options={{ title: typing ? ch.title : 'Submit review', sheetAllowedDetents: held.length || large ? [1] : [0.75, 1] }} />
      <CloseButton />
      <Sheet
        head={typing ? (
          <>
            <Text numberOfLines={1} style={styles.note}>{at}</Text>
            {choices.length > 1 ? (
              <Pressable accessibilityRole="button" accessibilityLabel={`${picked?.says ?? 'No answer picked'}, change`} onPress={Keyboard.dismiss} style={({ pressed }) => [styles.picked, pressed && styles.pressed]}>
                {picked ? <SymbolView name="checkmark" size={17} tintColor={c.link} /> : null}
                <Text numberOfLines={1} maxFontSizeMultiplier={1.4} style={styles.answer}>{picked?.says ?? 'Pick an answer'}</Text>
                <Text maxFontSizeMultiplier={1.4} style={styles.way}>Change</Text>
              </Pressable>
            ) : null}
          </>
        ) : null}
        atEnd={caret >= words.length}
        foot={
          <>
            {moved ? null : <Problem now={now} />}
            {moved ? (
              <>
                <Text accessibilityRole="alert" style={styles.warn}>The change was updated. Check your review.</Text>
                <Action label="Back to the change" onPress={toChange} />
              </>
            ) : (
              <>
                {waits && now.state !== 'unheard' ? <Text accessibilityRole={shut ? 'alert' : undefined} style={shut ? styles.warn : styles.note}>{waits}</Text> : null}
                <Action
                  label={now.state === 'unheard' ? 'Try again' : says}
                  color={verdict === 'approved' ? c.go : undefined}
                  busy={busy}
                  doing="Sending…"
                  off={now.state !== 'unheard' && (!!waits || !offered || (!!verdict && (now.state === 'done' || ch.verdict === verdict)))}
                  onPress={send}
                />
              </>
            )}
          </>
        }>
        {typing ? null : (
          <>
            <Text accessibilityRole="header" style={styles.title}>{ch.title}</Text>
            <Text style={styles.note}>{`${at} · ${count(ch.commits.length, 'commit')}`}</Text>
            {threads ? (
              <Pressable accessibilityRole="link" onPress={toThreads} style={({ pressed }) => [styles.link, pressed && styles.pressed]}>
                <Text style={styles.way}>{`${threads} ›`}</Text>
              </Pressable>
            ) : null}
            {may && unread ? <Text style={styles.warn}>{`You have not opened it on this phone. ${count(ch.files.length, 'file')}, +${ch.added} −${ch.removed}.`}</Text> : null}
            {failed.length ? <Text style={[styles.warn, { color: tones.bad }]}>{`Failed: ${failed.join(', ')}`}</Text> : null}
            {others.length ? <Text style={styles.warn}>{`${others.join(', ')} requested changes`}</Text> : null}
            {held.length ? <Text accessibilityRole="header" style={styles.label}>{count(held.length, 'pending comment')}</Text> : null}
            {held.map((h) => <HeldCard key={h.comment.id} of={h} target={target} />)}
            {left ? <Text style={styles.note}>{`${count(left, 'draft')} won’t be sent`}</Text> : null}
            {choices.length > 1 ? <Choices of={choices} on={choice} off={frozen} pick={(to) => {
              setChoice(to);
              if (sending(to, held.length, !!body, 0, owed.has(`${path} ${head} ${to}`)).needs) field.current?.focus();
            }} /> : null}
          </>
        )}
        {ch.can.comment ? (
          <>
            <Text accessibilityRole="header" style={styles.label}>Summary</Text>
            <TextInput
              ref={field}
              autoFocus={choice === 'changes_requested' && !!needs && !moved}
              multiline
              scrollEnabled={false}
              editable={!frozen}
              value={words}
              onChangeText={(t) => {
                write(t);
                setCaret(t.length);
              }}
              onSelectionChange={(e) => setCaret(e.nativeEvent.selection.end)}
              placeholder={choice === 'changes_requested' ? 'What should change?' : 'Write a summary…'}
              placeholderTextColor={c.text2 as string}
              accessibilityLabel="Summary"
              style={styles.words}
            />
            <Mentions repo={target.repo} text={words} caret={caret} onPick={(text, at) => { write(text); setCaret(at); }} />
          </>
        ) : null}
      </Sheet>
    </>
  );
}

export default apart(SubmitReview);

const styles = StyleSheet.create({
  title: { fontSize: 22, lineHeight: 27, fontWeight: '700', color: c.text },
  label: { marginTop: 8, fontSize: 15, lineHeight: 20, fontWeight: '600', color: c.text },
  note: { fontSize: 15, lineHeight: 20, color: c.text2 },
  warn: { fontSize: 15, lineHeight: 20, color: tones.warn },
  link: { minHeight: 44, justifyContent: 'center', alignSelf: 'flex-start' },
  picked: { flexDirection: 'row', alignItems: 'center', gap: 8, minHeight: 48 },
  answer: { flex: 1, fontSize: 17, lineHeight: 22, fontWeight: '600', color: c.text },
  way: { fontSize: 17, lineHeight: 22, color: c.link },
  pressed: { opacity: 0.5 },
  words: { minHeight: 72, padding: 12, paddingTop: 12, borderRadius: 12, backgroundColor: c.fill, fontSize: 17, lineHeight: 24, color: c.text, textAlignVertical: 'top' },
});
