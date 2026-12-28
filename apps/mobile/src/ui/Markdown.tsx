import * as WebBrowser from 'expo-web-browser';
import { useMemo } from 'react';
import { ScrollView, StyleSheet, Text, View } from 'react-native';
import { blocks, type Span } from '@/lib/markdown';
import { Chart, Picture } from './Shown';
import { c, mono } from './theme';

export function openLink(href: string) {
  if (/^https?:\/\//i.test(href)) WebBrowser.openBrowserAsync(href).catch(() => {});
}

function Spans({ of }: { of: Span[] }) {
  return of.map((s, n) => (
    <Text
      key={n}
      onPress={s.href && /^https?:/i.test(s.href) ? () => openLink(s.href!) : undefined}
      style={[
        s.b && styles.bold,
        s.i && styles.italic,
        s.code && styles.code,
        s.href ? styles.link : null,
      ]}>
      {s.t}
    </Text>
  ));
}

export function Markdown({ children, small, still }: { children: string; small?: boolean; still?: boolean }) {
  const read = useMemo(() => blocks(children), [children]);
  const size = small ? styles.small : styles.body;
  return (
    <View style={styles.gap}>
      {read.map((b, n) => {
        switch (b.type) {
          case 'heading':
            return <Text key={n} selectable={!still} accessibilityRole="header" style={[b.level < 3 ? styles.h2 : styles.h3, n > 0 && styles.above]}><Spans of={b.spans} /></Text>;
          case 'text':
            return <Text key={n} selectable={!still} style={size}><Spans of={b.spans} /></Text>;
          case 'item':
            return (
              <View key={n} style={[styles.item, { paddingLeft: b.depth * 18 }]}>
                <Text style={[size, styles.mark]} accessibilityLabel={b.done === undefined ? undefined : b.done ? 'Done' : 'Not done'}>
                  {b.done === undefined ? b.mark : b.done ? '☑' : '☐'}
                </Text>
                <Text selectable={!still} style={[size, styles.grow]}><Spans of={b.spans} /></Text>
              </View>
            );
          case 'code': {
            const text = (
              <ScrollView key={n} horizontal style={styles.block} contentContainerStyle={styles.blockIn}>
                <Text selectable={!still} style={styles.blockText}>{b.text}</Text>
              </ScrollView>
            );
            return b.lang.toLowerCase() === 'mermaid' ? <Chart key={n} text={b.text}>{text}</Chart> : text;
          }
          case 'quote':
            return <View key={n} style={styles.quote}><Text selectable={!still} style={[size, styles.quoted]}><Spans of={b.spans} /></Text></View>;
          case 'image':
            return (
              <View key={n} style={styles.pictured}>
                <Picture href={b.href} alt={b.alt} />
                {b.caption ? <Text selectable={!still} style={[styles.small, styles.caption]}>{b.caption}</Text> : null}
              </View>
            );
          case 'table':
            return (
              <ScrollView key={n} horizontal>
                <View style={styles.table}>
                  {b.rows.map((row, r) => (
                    <View key={r} style={[styles.row, r > 0 && styles.ruled]}>
                      {row.map((cell, k) => (
                        <Text key={k} selectable={!still} style={[styles.small, styles.cell, r === 0 && styles.bold]}><Spans of={cell} /></Text>
                      ))}
                    </View>
                  ))}
                </View>
              </ScrollView>
            );
          case 'rule':
            return <View key={n} style={styles.rule} />;
        }
      })}
    </View>
  );
}

const styles = StyleSheet.create({
  gap: { gap: 10 },
  body: { fontSize: 17, lineHeight: 24, color: c.text },
  small: { fontSize: 15, lineHeight: 21, color: c.text },
  h2: { fontSize: 20, lineHeight: 26, fontWeight: '700', color: c.text },
  h3: { fontSize: 17, lineHeight: 23, fontWeight: '600', color: c.text },
  above: { marginTop: 8 },
  bold: { fontWeight: '600' },
  italic: { fontStyle: 'italic' },
  code: { fontFamily: mono, fontSize: 14, backgroundColor: c.fill },
  link: { color: c.link },
  item: { flexDirection: 'row', gap: 8 },
  mark: { color: c.text2, minWidth: 14 },
  grow: { flex: 1 },
  quoted: { color: c.text },
  block: { backgroundColor: c.fill, borderRadius: 10 },
  blockIn: { padding: 12 },
  blockText: { fontFamily: mono, fontSize: 13, lineHeight: 18, color: c.text },
  quote: { borderLeftWidth: 3, borderLeftColor: c.line, paddingLeft: 12 },
  table: { borderWidth: StyleSheet.hairlineWidth, borderColor: c.line, borderRadius: 8 },
  row: { flexDirection: 'row' },
  ruled: { borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: c.line },
  cell: { width: 140, padding: 8 },
  rule: { height: StyleSheet.hairlineWidth, backgroundColor: c.line, marginVertical: 6 },
  pictured: { gap: 4 },
  caption: { color: c.text2 },
});
