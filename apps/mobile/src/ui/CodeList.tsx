import * as Haptics from 'expo-haptics';
import { useCallback, useEffect, useRef, useState, type ReactElement } from 'react';
import { FlatList, RefreshControl, StyleSheet, type ListRenderItem } from 'react-native';
import { GestureDetector, useNativeGesture, usePinchGesture, useSimultaneousGestures } from 'react-native-gesture-handler';
import { prefs, setPrefs } from '@/lib/prefs';
import { zoomed } from '@/lib/zoom';
import { c, codeSize } from './theme';

export function CodeList<R extends { key: string }>({ rows, at, sideways, head, renderRow, onRefresh }: {
  rows: R[]; at: number; sideways: boolean; head: ReactElement; renderRow: ListRenderItem<R>; onRefresh?: () => void;
}) {
  const list = useRef<FlatList<R>>(null);
  const went = useRef(false);
  const goTo = useCallback(() => {
    if (went.current || at < 0) return;
    went.current = true;
    list.current?.scrollToIndex({ index: at, viewPosition: 0.3, animated: false });
  }, [at]);

  const middle = useRef(-1);
  const keep = useRef(-1);
  const seen = useCallback(({ viewableItems: v }: { viewableItems: { index?: number | null }[] }) => {
    middle.current = v.length && v[0].index !== 0 ? (v[v.length >> 1].index ?? -1) : -1;
  }, []);
  useEffect(() => {
    keep.current = middle.current;
    const done = setTimeout(() => (keep.current = -1), 500);
    return () => clearTimeout(done);
  }, [sideways]);
  const resized = () => {
    if (keep.current >= 0) list.current?.scrollToIndex({ index: keep.current, viewPosition: 0.5, animated: false });
    else goTo();
  };

  const which = sideways ? 'codeSideways' : 'codeUpright';
  const [pinching, setPinching] = useState(false);
  const from = useRef<number | null>(null);
  const pinch = usePinchGesture({
    runOnJS: true,
    onActivate: () => {
      from.current = prefs.get()[which];
      setPinching(true);
    },
    onUpdate: ({ scale }) => {
      if (from.current === null) return;
      const was = prefs.get()[which];
      const to = zoomed(from.current, scale, codeSize);
      if (to === was) return;
      prefs.set({ ...prefs.get(), [which]: to });
      if (to === codeSize.least || to === codeSize.most) Haptics.selectionAsync();
    },
    onFinalize: () => {
      if (from.current === null) return;
      from.current = null;
      setPinching(false);
      setPrefs({});
    },
  });
  const both = useSimultaneousGestures(pinch, useNativeGesture({}));

  return (
    <GestureDetector gesture={both}>
      <FlatList
        ref={list}
        style={styles.page}
        contentInsetAdjustmentBehavior="automatic"
        contentContainerStyle={{ paddingBottom: 40 }}
        data={rows}
        maintainVisibleContentPosition={pinching ? { minIndexForVisible: 0 } : undefined}
        scrollEnabled={!pinching}
        keyExtractor={(r) => r.key}
        initialNumToRender={60}
        windowSize={11}
        onViewableItemsChanged={seen}
        onContentSizeChange={resized}
        onScrollToIndexFailed={({ index }) => {
          went.current = false;
          list.current?.scrollToEnd({ animated: false });
          setTimeout(() => list.current?.scrollToIndex({ index, viewPosition: 0.3, animated: false }), 60);
        }}
        refreshControl={onRefresh ? <RefreshControl refreshing={false} onRefresh={onRefresh} /> : undefined}
        ListHeaderComponent={head}
        renderItem={renderRow}
      />
    </GestureDetector>
  );
}

const styles = StyleSheet.create({ page: { flex: 1, backgroundColor: c.page } });
