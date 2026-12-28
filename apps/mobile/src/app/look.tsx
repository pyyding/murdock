import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { Pressable, StyleSheet, Text, View } from 'react-native';
import { useRead } from '@/api/read';
import type { PeekView } from '@/api/types';
import { count } from '@/lib/names';
import { about, paramsOf, targetOf } from '@/lib/target';
import { Word } from '@/ui/Action';
import { CloseButton } from '@/ui/CloseButton';
import { Line, useCode } from '@/ui/Code';
import { Scroll } from '@/ui/Scroll';
import { Empty } from '@/ui/native';
import { c, mono } from '@/ui/theme';

export default function Look() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const router = useRouter();
  const { size } = useCode();
  const read = useRead<PeekView>(about('peek', target, { name: p.name, from: p.path, line: p.line }));
  const open = (path: string, line: number) => {
    router.back();
    router.push({ pathname: '/source', params: { ...paramsOf(target), path, line: String(line) } });
  };
  const it = read.data;
  return (
    <>
      <Stack.Screen options={{ title: p.name }} />
      <CloseButton />
      {!it ? (
        <Empty of={read} what="the repository" />
      ) : (
        <Scroll contentContainerStyle={styles.page}>
          {it.note ? <Text style={styles.note}>{it.note}</Text> : null}
          {it.declared.map((d) => (
            <View key={d.place} style={styles.card}>
              <View style={styles.head}>
                <Text selectable style={styles.name}>{d.place}</Text>
                <Text style={styles.note}>{d.why}</Text>
              </View>
              {d.lines.map((l) => <Line key={l.new} line={l} size={size} left={0} right={0} picked={l.new === d.line} />)}
              {d.path ? <View style={styles.head}><Word label="Open the file" onPress={() => open(d.path!, d.line)} /></View> : null}
            </View>
          ))}
          {it.uses.length ? <Text accessibilityRole="header" style={styles.section}>{count(it.uses.length, 'use')}</Text> : null}
          {it.uses.map((u) => (
            <Pressable key={`${u.path}:${u.line}`} accessibilityRole="button" onPress={() => open(u.path, u.line)} style={({ pressed }) => [styles.use, pressed && styles.pressed]}>
              <Text allowFontScaling={false} numberOfLines={2} style={[styles.code, { fontSize: size + 1, lineHeight: size * 1.5 }]}>{u.text}</Text>
              <Text style={styles.small}>{[`${u.path}:${u.line}`, u.within].filter(Boolean).join(' · ')}</Text>
            </Pressable>
          ))}
        </Scroll>
      )}
    </>
  );
}

const styles = StyleSheet.create({
  page: { paddingBottom: 40, gap: 12 },
  card: { borderRadius: 16, overflow: 'hidden', backgroundColor: c.card, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line, paddingBottom: 6 },
  head: { padding: 12, gap: 2 },
  name: { fontSize: 15, lineHeight: 21, fontWeight: '600', color: c.text },
  section: { marginTop: 8, fontSize: 20, lineHeight: 26, fontWeight: '700', color: c.text },
  use: { gap: 2, paddingVertical: 4 },
  pressed: { opacity: 0.5 },
  code: { fontFamily: mono, color: c.text },
  note: { fontSize: 13, lineHeight: 18, color: c.text2 },
  small: { fontSize: 13, lineHeight: 18, color: c.text2 },
});
