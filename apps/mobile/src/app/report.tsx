import * as Clipboard from 'expo-clipboard';
import { useState } from 'react';
import { StyleSheet, Text } from 'react-native';
import { crash, settled } from '@/api/crash';
import { crashIssue } from '@/lib/issue';
import { useLeave } from '@/lib/leave';
import { openIssue, thisApp } from '@/ui/issue';
import { Action, Word } from '@/ui/Action';
import { CloseButton } from '@/ui/CloseButton';
import { useRouter } from '@/ui/navigation';
import { Sheet } from '@/ui/Sheet';
import { c, mono } from '@/ui/theme';

export default function Report() {
  const router = useRouter();
  const [fall] = useState(crash.get);
  const { leave } = useLeave();
  const [open, setOpen] = useState(false);
  const [lost, setLost] = useState(false);
  if (!fall) return null;
  const whole = `${fall.message}\n\n${fall.backtrace}`;
  const report = async () => {
    void Clipboard.setStringAsync(whole);
    if (!(await openIssue(crashIssue(fall, thisApp)))) return setLost(true);
    settled();
    leave();
  };
  return (
    <>
      <CloseButton />
      <Sheet
        foot={
          <>
            <Action label="Open an issue on GitHub" onPress={report} />
            <Action quiet label="Don’t report" onPress={() => { settled(); router.back(); }} />
          </>
        }>
        <Text accessibilityRole="header" style={styles.title}>Murdock stopped the last time</Text>
        <Text style={styles.note}>An issue helps to mend it. An issue is public: anyone can read it. Nothing is posted before you submit it on GitHub.</Text>
        <Text style={styles.note}>The whole report goes on your clipboard too, as a long one is cut to fit in the address.</Text>
        {lost ? <Text accessibilityLiveRegion="polite" style={styles.lost}>No browser opened. The report is on your clipboard.</Text> : null}
        <Word label={open ? 'Hide report details' : 'Report details'} onPress={() => setOpen(!open)} />
        {open ? <Text selectable style={styles.trace}>{whole}</Text> : null}
      </Sheet>
    </>
  );
}

const styles = StyleSheet.create({
  title: { fontSize: 22, lineHeight: 28, fontWeight: '700', color: c.text },
  note: { fontSize: 15, lineHeight: 21, color: c.text2 },
  lost: { fontSize: 15, lineHeight: 21, color: c.text },
  trace: { fontFamily: mono, fontSize: 12, lineHeight: 17, color: c.text },
});
