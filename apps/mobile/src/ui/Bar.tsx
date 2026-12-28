import { Pressable, StyleSheet, Text, useWindowDimensions, View, type ColorValue } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { SymbolView } from '@/ui/controls';
import { Action, Word } from './Action';
import { android } from './device';
import { c } from './theme';

export type Act = { says: string; go: () => void; color?: ColorValue; busy?: boolean };

export function Bar({ acts, says, strip, previous, following, over = c.page }: {
  acts: Act[]; says?: string; strip?: { says: string; go: () => void };
  previous?: () => void; following?: () => void; over?: ColorValue;
}) {
  const inset = useSafeAreaInsets();
  const { width, fontScale } = useWindowDimensions();
  if (!acts.length && !says && !strip && !previous && !following) return null;
  const tall = acts.length > 1 && (width - inset.left - inset.right) / fontScale < 355;
  const letters = acts.reduce((n, a) => n + a.says.length, 0);
  const arrow = (says: string, symbol: 'chevron.up' | 'chevron.down', go?: () => void) =>
    go ? (
      <Pressable accessibilityRole="button" accessibilityLabel={says} onPress={go} style={({ pressed }) => [styles.arrow, pressed && styles.pressed]}>
        <SymbolView name={symbol} size={20} tintColor={c.link} />
      </Pressable>
    ) : <View style={styles.arrow} />;
  return (
    <View style={[styles.bar, { paddingHorizontal: 16 + Math.max(inset.left, inset.right), paddingBottom: android ? 12 : Math.max(inset.bottom, 12), backgroundColor: over }]}>
      {previous || following || strip || says ? (
        <View style={styles.row}>
          {previous || following ? arrow('Previous file', 'chevron.up', previous) : null}
          <View style={says || previous || following ? styles.middle : null}>{says ? <Text numberOfLines={2} style={styles.says}>{says}</Text> : strip ? <Word label={`${strip.says} ›`} onPress={strip.go} /> : null}</View>
          {previous || following ? arrow('Next file', 'chevron.down', following) : null}
        </View>
      ) : null}
      {acts.length ? (
        <View style={[styles.acts, tall && styles.tall]}>
          {acts.map((a) => (
            <View key={a.says} style={tall ? styles.wide : { flexGrow: 1 + a.says.length / letters, flexShrink: 1, flexBasis: 0 }}>
              <Action quiet={!a.color} color={a.color} label={a.says} busy={a.busy} onPress={a.go} />
            </View>
          ))}
        </View>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  bar: { paddingTop: 8, gap: 4 },
  row: { flexDirection: 'row', alignItems: 'center', minHeight: 44 },
  middle: { flex: 1, alignItems: 'center' },
  says: { fontSize: 15, lineHeight: 20, color: c.text, textAlign: 'center' },
  arrow: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
  pressed: { opacity: 0.5 },
  acts: { flexDirection: 'row', gap: 12 },
  tall: { flexDirection: 'column-reverse' },
  wide: { width: '100%' },
});
