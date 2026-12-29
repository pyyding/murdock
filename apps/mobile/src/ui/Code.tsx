import { memo } from 'react';
import { Pressable, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { LineView } from '@/api/types';
import { textOf } from '@/lib/lines';
import { prefs } from '@/lib/prefs';
import { c, mono, sans, token } from './theme';

export function useCode() {
  const { width, height, fontScale } = useWindowDimensions();
  const { left, right } = useSafeAreaInsets();
  const { codeUpright, codeSideways } = prefs.useNow();
  const sideways = width > height;
  return { sideways, left, right, size: (sideways ? codeSideways : codeUpright) * Math.min(Math.max(fontScale, 1), 1.6) };
}

export const Line = memo(function Line({ line, size, left, right, picked, onPress, onLongPress, hint }: {
  line: LineView; size: number; left: number; right: number; picked?: boolean; onPress?: () => void; onLongPress?: () => void; hint?: string;
}) {
  const added = line.side === 'added';
  const removed = line.side === 'removed';
  const number = removed ? line.old : line.new;
  return (
    <Pressable
      accessibilityRole={onPress ? 'button' : 'text'}
      accessibilityHint={onPress ? (hint ?? 'Writes a comment here') : undefined}
      accessibilityActions={onLongPress ? [{ name: 'more', label: 'More about this line' }] : undefined}
      onAccessibilityAction={onLongPress}
      accessibilityLabel={`${added ? 'added ' : removed ? 'removed ' : ''}line ${number}: ${[textOf(line), line.cut].filter(Boolean).join('. ')}`}
      onPress={onPress}
      onLongPress={onLongPress}
      disabled={!onPress && !onLongPress}
      style={({ pressed }) => [
        styles.line,
        { paddingLeft: left, paddingRight: right + 10 },
        added && styles.added,
        removed && styles.removed,
        (picked || pressed) && styles.picked,
      ]}>
      <Text allowFontScaling={false} style={[styles.number, { fontSize: size - 2, lineHeight: size * 1.5, width: size * 2.9 }]}>{number}</Text>
      <Text allowFontScaling={false} style={[styles.mark, { fontSize: size, lineHeight: size * 1.5 }, added && styles.plus, removed && styles.minus]}>
        {added ? '+' : removed ? '−' : ' '}
      </Text>
      <Text allowFontScaling={false} style={[styles.code, { fontSize: size, lineHeight: size * 1.5 }]}>
        {line.runs.map((r, n) => (
          <Text
            key={n}
            style={[
              r.c ? { color: token[r.c] ?? c.text } : null,
              r.e ? { backgroundColor: added ? c.addedWord : c.removedWord } : null,
            ]}>
            {r.t}
          </Text>
        ))}
        {line.cut ? <Text style={[styles.cut, { fontSize: size }]}>{`\n${line.cut}`}</Text> : null}
      </Text>
    </Pressable>
  );
});

export function HunkHead({ context, first, size, left }: { context: string; first: boolean; size: number; left: number }) {
  if (!context) return first ? null : <View style={styles.gap} />;
  return (
    <View style={[styles.hunk, { paddingLeft: left + 14 }, !first && styles.hunkGap]}>
      <Text allowFontScaling={false} numberOfLines={1} style={[styles.context, { fontSize: size, lineHeight: size * 1.4 }]}>{context}</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  line: { flexDirection: 'row' },
  added: { backgroundColor: c.addedRow },
  removed: { backgroundColor: c.removedRow },
  picked: { backgroundColor: c.picked },
  number: { fontFamily: mono, color: c.text3, textAlign: 'right', paddingRight: 6, fontVariant: ['tabular-nums'] },
  mark: { fontFamily: mono, color: c.text3, width: 14 },
  plus: { color: token.string },
  minus: { color: token.tag },
  code: { flex: 1, fontFamily: mono, color: c.text },
  cut: { fontFamily: sans, color: c.text2 },
  gap: { height: 20 },
  hunk: { paddingRight: 14, paddingVertical: 5, backgroundColor: c.fill },
  hunkGap: { marginTop: 14 },
  context: { fontFamily: mono, color: c.text2 },
});
