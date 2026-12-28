import { android } from '@/ui/device';
import Constants from 'expo-constants';
import { useLocalSearchParams, useRouter } from '@/ui/navigation';
import { useState } from 'react';
import { Platform, StyleSheet, Text, TextInput } from 'react-native';
import { crash, settled } from '@/api/crash';
import { useWrite } from '@/api/write';
import { draft, keepDraft } from '@/lib/drafts';
import { readsAsEmail } from '@/lib/fall';
import { useLeave } from '@/lib/leave';
import { Action, Word } from '@/ui/Action';
import { CloseButton } from '@/ui/CloseButton';
import { felt } from '@/ui/felt';
import { Problem } from '@/ui/Problem';
import { Sheet } from '@/ui/Sheet';
import { Told, type Said } from '@/ui/Told';
import { c, mono } from '@/ui/theme';

const WHERE = 'feedback';

export default function Report() {
  const router = useRouter();
  const { leave } = useLeave();
  const [fall] = useState(crash.get);
  const of = useLocalSearchParams<{ of?: string }>().of === 'crash' ? fall : null;
  const [words, setWords] = useState(() => (of ? '' : (draft(WHERE)?.text ?? '')));
  const [told, setTold] = useState<Said | null>(null);
  const [email, setEmail] = useState('');
  const [open, setOpen] = useState(false);
  const { now, run } = useWrite('/v1/report');
  const busy = now.state === 'sending';
  const write = (text: string) => {
    setWords(text);
    if (!of) keepDraft(WHERE, text);
  };
  const send = async () => {
    const about = { version: Constants.expoConfig?.version ?? '', os: android ? `Android API ${Platform.Version}` : String(Platform.Version) };
    const said = await run(of
      ? { kind: 'crash', message: of.message, backtrace: of.backtrace, email: null, ...about }
      : { kind: 'feedback', message: words.trim(), backtrace: null, email: email.trim() || null, ...about });
    if (!said) return;
    if (of) settled();
    else write('');
    felt(true);
    setTold({ title: of ? 'Report sent' : 'Feedback sent', says: 'It is on its way to the people who make Murdock.' });
  };
  if (told) return <Told {...told} onDone={leave} />;
  return (
    <>
      <CloseButton />
      <Sheet
        foot={
          <>
            <Problem now={now} />
            <Action label={now.state === 'unheard' ? 'Try again' : 'Send'} busy={busy} doing="Sending…" off={now.state === 'done' || (!of && (!words.trim() || !readsAsEmail(email)))} onPress={send} />
            {of ? <Action quiet label="Don’t send" off={busy} onPress={() => { settled(); router.back(); }} /> : null}
          </>
        }>
        <Text accessibilityRole="header" style={styles.title}>{of ? 'Send crash report?' : 'Send feedback'}</Text>
        <Text style={styles.note}>
          {of
            ? 'Murdock stopped the last time. Nothing is sent unless you press Send. Your computer first takes out what it knows: paths, addresses, repository names.'
            : `It goes to the people who make Murdock, through your computer, with the version of the app and of ${android ? 'Android' : 'iOS'}.`}
        </Text>
        {of ? (
          <>
            <Word label={open ? 'Hide report details' : 'Report details'} onPress={() => setOpen(!open)} />
            {open ? <Text selectable style={styles.trace}>{`${of.message}\n\n${of.backtrace}`}</Text> : null}
          </>
        ) : (
          <>
            <TextInput multiline scrollEnabled={false} editable={!busy} value={words} onChangeText={write} placeholder="What should be better?" placeholderTextColor={c.text2 as string} accessibilityLabel="Feedback" style={[styles.field, styles.words]} />
            <TextInput editable={!busy} value={email} onChangeText={setEmail} placeholder="Email (optional)" placeholderTextColor={c.text2 as string} accessibilityLabel="Email (optional)" autoCapitalize="none" autoCorrect={false} keyboardType="email-address" textContentType="emailAddress" style={styles.field} />
            {readsAsEmail(email) ? null : <Text style={styles.note}>That does not read as an email address yet.</Text>}
          </>
        )}
      </Sheet>
    </>
  );
}

const styles = StyleSheet.create({
  title: { fontSize: 22, lineHeight: 28, fontWeight: '700', color: c.text },
  note: { fontSize: 15, lineHeight: 21, color: c.text2 },
  field: { padding: 12, borderRadius: 12, backgroundColor: c.fill, fontSize: 17, color: c.text },
  words: { minHeight: 120, paddingTop: 12, lineHeight: 24, textAlignVertical: 'top' },
  trace: { fontFamily: mono, fontSize: 12, lineHeight: 17, color: c.text },
});
