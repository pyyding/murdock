import { Stack, useLocalSearchParams } from 'expo-router';
import { useRef } from 'react';
import { RefreshControl, StyleSheet, Text, View, type ScrollViewInstance } from 'react-native';
import type { LogLine, LogView } from '@/api/types';
import { useLive } from '@/api/live';
import { useRead } from '@/api/read';
import { count } from '@/lib/names';
import { about, targetOf } from '@/lib/target';
import { Across, Scroll } from '@/ui/Scroll';
import { Empty } from '@/ui/native';
import { c, mono } from '@/ui/theme';

const LINES_A_TEXT = 40;
// A line that is cut ends its text, and says so under it.
const allDrawnInTexts = (lines: LogLine[]) => {
  const texts: { lines: string[]; cut?: string }[] = [];
  for (const { text, cut } of lines) {
    const last = texts.at(-1);
    if (last && !last.cut && last.lines.length < LINES_A_TEXT) Object.assign(last, { lines: [...last.lines, text], cut });
    else texts.push({ lines: [text], cut });
  }
  return texts;
};

export default function Log() {
  const p = useLocalSearchParams<Record<string, string>>();
  const read = useRead<LogView>(about('build/log', targetOf(p), { build: p.build, step: p.step }));
  const live = read.data ? !read.data.done : !!p.live;
  useLive(live, read.reload);
  const page = useRef<ScrollViewInstance>(null);
  const atEnd = useRef(true);
  const tall = useRef(0);
  const long = useRef(0);
  const toEnd = () => atEnd.current && tall.current > 0 && long.current > tall.current && page.current?.scrollToEnd({ animated: false });
  return (
    <>
      <Stack.Screen options={{ title: p.name ?? 'Log' }} />
      {!read.data ? (
        <Empty of={read} what="the log" shape="code" />
      ) : (
        <Scroll
          ref={page}
          style={styles.page}
          side={14}
          contentContainerStyle={{ paddingVertical: 12 }}
          refreshControl={<RefreshControl refreshing={false} onRefresh={() => read.reload()} />}
          onLayout={({ nativeEvent: e }) => {
            tall.current = e.layout.height;
            toEnd();
          }}
          onContentSizeChange={(_, height) => {
            long.current = height;
            toEnd();
          }}
          onScrollBeginDrag={() => {
            atEnd.current = false;
          }}
          onMomentumScrollEnd={({ nativeEvent: e }) => {
            atEnd.current = e.contentOffset.y + e.layoutMeasurement.height >= e.contentSize.height - 40;
          }}>
          {read.data.omitted ? <Text style={styles.note}>{`${count(read.data.omitted, 'earlier line')} left out`}</Text> : null}
          {read.data.lines.length ? null : <Text style={styles.note}>{live ? 'It has written nothing yet.' : 'It has written nothing.'}</Text>}
          <Across>
            <View>{allDrawnInTexts(read.data.lines).map((t, n) => <View key={n}><Text selectable style={styles.line}>{t.lines.join('\n')}</Text>{t.cut ? <Text style={styles.cut}>{t.cut}</Text> : null}</View>)}</View>
          </Across>
        </Scroll>
      )}
    </>
  );
}

const styles = StyleSheet.create({
  page: { flex: 1, backgroundColor: c.page },
  line: { fontFamily: mono, fontSize: 13, lineHeight: 19, color: c.text },
  cut: { fontSize: 13, lineHeight: 19, color: c.text2 },
  note: { fontSize: 13, lineHeight: 18, color: c.text2, paddingBottom: 10 },
});
