import { ScrollView, StyleSheet, Text, View } from 'react-native';
import { c } from './theme';

export function Table({ rows }: { rows: string[][] }) {
  const widths = (rows[0] ?? []).map((_, k) => Math.min(Math.max(...rows.slice(0, 60).map((r) => (r[k] ?? '').length)) * 7.6 + 26, 240));
  const numbers = widths.map((_, k) => rows.length > 1 && rows.slice(1).every((r) => /^\s*[-−+]?[\d.,]+\s*\S{0,3}$/.test(r[k] ?? '')));
  return (
      <ScrollView horizontal style={styles.box} contentContainerStyle={styles.wide}>
        <View style={styles.fill}>
          {rows.map((row, n) => (
            <View key={n} style={[styles.row, n > 0 && styles.ruled]}>
              {widths.map((width, k) => (
                <Text key={k} selectable style={[styles.cell, { width }, k === 0 && styles.fill, n === 0 && styles.head, numbers[k] && styles.number]}>{row[k] ?? ''}</Text>
              ))}
            </View>
          ))}
        </View>
      </ScrollView>
  );
}

const styles = StyleSheet.create({
  box: { borderWidth: StyleSheet.hairlineWidth, borderColor: c.line, borderRadius: 10 },
  wide: { minWidth: '100%' },
  fill: { flexGrow: 1 },
  row: { flexDirection: 'row' },
  ruled: { borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: c.line },
  cell: { paddingHorizontal: 10, paddingVertical: 8, fontSize: 15, lineHeight: 20, color: c.text },
  head: { fontWeight: '600' },
  number: { textAlign: 'right', fontVariant: ['tabular-nums'] },
});
