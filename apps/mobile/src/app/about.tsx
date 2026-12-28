import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { useRef, useState } from 'react';
import { Pressable, RefreshControl, StyleSheet, Text, View, type ScrollViewInstance } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { Change } from '@/api/types';
import { machine } from '@/api/machine';
import { useRead } from '@/api/read';
import { placeOf } from '@/lib/lines';
import { about, paramsOf, targetOf } from '@/lib/target';
import { inOrder, isOpen } from '@/lib/threads';
import { Word } from '@/ui/Action';
import { android } from '@/ui/device';
import { Scroll } from '@/ui/Scroll';
import { Empty } from '@/ui/native';
import { ShownOf } from '@/ui/Shown';
import { ThreadCard } from '@/ui/Thread';
import { c } from '@/ui/theme';

export default function Threads() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const over = p.over === '1';
  const router = useRouter();
  const inset = useSafeAreaInsets();
  const canAct = machine.useNow()?.canAct ?? false;
  const read = useRead<Change>(about('change', target));
  const ch = read.data;
  const page = useRef<ScrollViewInstance>(null);
  // The open question stays in sight while pictures over it are still drawn, until the person scrolls.
  const question = useRef<number | null>(null);
  const offset = useRef(0);
  const put = useRef<number | 'now' | null>(null);
  const toQuestion = () => {
    const at = put.current;
    if (question.current === null || (typeof at === 'number' && Math.abs(offset.current - at) > 1)) return;
    put.current = 'now';
    page.current?.scrollTo({ y: question.current - 12, animated: false });
  };
  const threads = ch ? inOrder(ch) : [];
  const [first, setFirst] = useState<number | null | undefined>(undefined);
  if (ch && first === undefined) setFirst(threads.find(isOpen)?.id ?? null);
  if (!ch) return <Empty of={read} what="the change" shape="text" />;
  const write = canAct && ch.can.comment && !!target.pr;
  return (
    <ShownOf target={target} pictures={ch.pictures}>
      {over ? (
        <Stack.Toolbar placement="left">
          <Stack.Toolbar.Button icon="xmark" accessibilityLabel="Back to your review" onPress={() => router.back()} />
        </Stack.Toolbar>
      ) : null}
      <Scroll
        ref={page}
        scrollEventThrottle={16}
        onScroll={({ nativeEvent: e }) => {
          offset.current = e.contentOffset.y;
          if (put.current === 'now') put.current = offset.current;
        }}
        onContentSizeChange={toQuestion}
        refreshControl={<RefreshControl refreshing={false} onRefresh={() => read.reload()} />}
        style={styles.page}
        contentContainerStyle={styles.threads}>
        {threads.length ? null : <Text style={styles.none}>Nothing has been said yet.</Text>}
        {threads.map((t, n) => (
          <View
            key={t.id}
            style={styles.thread}
            onLayout={t.id === first && n > 0 ? ({ nativeEvent: e }) => {
              question.current = e.layout.y;
              toQuestion();
            } : undefined}>
            {t.at && !t.outdated && over ? <Text style={styles.where}>{placeOf(t.at)}</Text> : t.at && !t.outdated ? (
              <Word
                label={placeOf(t.at)}
                onPress={() =>
                  router.push({
                    pathname: '/file',
                    params: { ...paramsOf(target), path: t.at!.path, ...(t.at!.new !== null ? { line: String(t.at!.new) } : t.at!.old !== null ? { old: String(t.at!.old) } : {}) },
                  })
                }
              />
            ) : null}
            <ThreadCard flat thread={t} target={target} canComment={ch.can.comment} />
          </View>
        ))}
      </Scroll>
      {write ? (
        <View style={[styles.foot, { paddingBottom: android ? 12 : Math.max(inset.bottom, 12), paddingHorizontal: 16 + Math.max(inset.left, inset.right) }]}>
          <Pressable accessibilityRole="button" onPress={() => router.push({ pathname: '/write', params: paramsOf(target) })} style={({ pressed }) => [styles.field, pressed && styles.pressed]}>
            <Text style={styles.none}>Write a comment…</Text>
          </Pressable>
        </View>
      ) : null}
    </ShownOf>
  );
}

const styles = StyleSheet.create({
  page: { flex: 1, backgroundColor: c.page },
  threads: { paddingVertical: 12, gap: 20, width: '100%', maxWidth: 760, alignSelf: 'center' },
  thread: { gap: 8 },
  where: { fontSize: 15, lineHeight: 20, color: c.text2 },
  none: { fontSize: 17, lineHeight: 22, color: c.text2 },
  foot: { paddingTop: 8, backgroundColor: c.page },
  field: { minHeight: 44, justifyContent: 'center', paddingHorizontal: 16, borderRadius: 22, backgroundColor: c.fill },
  pressed: { opacity: 0.6 },
});
