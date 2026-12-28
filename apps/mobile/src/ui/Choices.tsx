import { Pressable, StyleSheet, Text, View } from 'react-native';
import { SymbolView } from '@/ui/controls';
import { c } from './theme';

export function Choices<T extends string>({ of, on, off, pick }: { of: { id: T; says: string }[]; on: T | null; off?: boolean; pick: (id: T) => void }) {
  return (
    <View accessibilityRole="radiogroup">
      {of.map(({ id, says }, n) => (
        <Pressable
          key={id}
          accessibilityRole="radio"
          accessibilityState={{ checked: id === on, disabled: !!off }}
          disabled={off}
          onPress={() => pick(id)}
          style={({ pressed }) => [styles.row, n > 0 && styles.ruled, pressed && styles.pressed]}>
          <Text style={[styles.says, id === on && styles.on]}>{says}</Text>
          {id === on ? <SymbolView name="checkmark" size={17} tintColor={c.link} /> : null}
        </Pressable>
      ))}
    </View>
  );
}

const styles = StyleSheet.create({
  row: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 12, minHeight: 48, paddingVertical: 10 },
  ruled: { borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line },
  pressed: { opacity: 0.5 },
  says: { flex: 1, fontSize: 17, lineHeight: 22, color: c.text },
  on: { fontWeight: '600' },
});
