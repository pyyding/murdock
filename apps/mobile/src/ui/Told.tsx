import { useEffect } from 'react';
import { AccessibilityInfo, StyleSheet, Text } from 'react-native';
import { Action } from './Action';
import { Sheet } from './Sheet';
import { c } from './theme';

export type Said = { title: string; says: string };

export function Told({ title, says, way, onDone, done = 'Done' }: Said & { way?: { says: string; go: () => void }; onDone: () => void; done?: string }) {
  useEffect(() => AccessibilityInfo.announceForAccessibility(`${title}. ${says}`), [title, says]);
  return (
    <Sheet foot={<>{way ? <Action quiet label={way.says} onPress={way.go} /> : null}<Action label={done} onPress={onDone} /></>}>
      <Text accessibilityRole="header" style={styles.title}>{title}</Text>
      <Text style={styles.says}>{says}</Text>
    </Sheet>
  );
}

const styles = StyleSheet.create({
  title: { marginTop: 8, fontSize: 22, lineHeight: 28, fontWeight: '700', color: c.text },
  says: { fontSize: 17, lineHeight: 24, color: c.text },
});
