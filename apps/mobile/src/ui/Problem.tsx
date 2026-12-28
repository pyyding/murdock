import { StyleSheet, Text, View } from 'react-native';
import { MAYBE, type Writing } from '@/api/write';
import { machine } from '@/api/machine';
import { c, tones } from './theme';

export function Problem({ now, pad, heard }: { now: Writing; pad?: boolean; heard?: boolean }) {
  if (now.state === 'sending' && now.slow) return <Text accessibilityRole="alert" style={[styles.says, pad && styles.pad]}>{heard ? 'This takes a few seconds. You can close it and go on; you will hear how it went.' : `Still waiting for ${machine.get()?.name ?? 'the computer'}. You can close this; you will hear if it fails.`}</Text>;
  if (now.state !== 'refused' && now.state !== 'unheard' && now.state !== 'unsure') return null;
  return (
    <View accessibilityRole="alert" style={[styles.box, pad && styles.pad]}>
      <Text style={[styles.title, { color: now.state === 'refused' ? tones.bad : tones.warn }]}>
        {now.state === 'unheard' ? 'No answer' : now.state === 'unsure' ? MAYBE : now.moved ? 'It changed meanwhile' : 'Not done'}
      </Text>
      <Text selectable style={styles.says}>{now.says}</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  pad: { padding: 16 },
  box: { gap: 2, padding: 12, borderRadius: 12, backgroundColor: c.fill },
  title: { fontSize: 15, lineHeight: 20, fontWeight: '600' },
  says: { fontSize: 15, lineHeight: 20, color: c.text },
});
