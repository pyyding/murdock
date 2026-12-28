import { android } from './device';
import { useHeaderHeight } from 'expo-router/react-navigation';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Keyboard, StyleSheet, TextInput, useWindowDimensions, View, type KeyboardEvent, type ScrollViewInstance, type ViewInstance } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { Scroll } from './Scroll';
import { c } from './theme';

export function useTyping() {
  const [up, setUp] = useState(false);
  useEffect(() => {
    const [shows, hides] = android ? (['keyboardDidShow', 'keyboardDidHide'] as const) : (['keyboardWillShow', 'keyboardWillHide'] as const);
    const subs = [Keyboard.addListener(shows, () => setUp(true)), Keyboard.addListener(hides, () => setUp(false))];
    return () => subs.forEach((s) => s.remove());
  }, []);
  return up;
}

const keyboardOverWindow = (e: KeyboardEvent, windowHeight: number) => Math.max(0, windowHeight - e.endCoordinates.screenY);

export function Sheet({ children, head, foot, gap = 10, atEnd = false }: {
  children: ReactNode; head?: ReactNode; foot: ReactNode; gap?: number;
  atEnd?: boolean;
}) {
  const insets = useSafeAreaInsets();
  const { height } = useWindowDimensions();
  const header = useHeaderHeight();
  const bar = android ? 0 : header;
  const [tall, setTall] = useState(0);
  const over = head ? tall : 0;
  const [keyboard, setKeyboard] = useState(0);
  const [under, setUnder] = useState(0);
  useEffect(() => {
    if (android) return;
    const sub = Keyboard.addListener('keyboardWillChangeFrame', (e) => {
      Keyboard.scheduleLayoutAnimation(e);
      setKeyboard(keyboardOverWindow(e, height));
    });
    return () => sub.remove();
  }, [height]);
  const page = useRef<ScrollViewInstance>(null);
  const room = useRef<ViewInstance>(null);
  const from = useRef(0);
  const show = useCallback((settle: boolean) => {
    if (!keyboard) return;
    TextInput.State.currentlyFocusedInput()?.measureInWindow((_x, y, _w, long) =>
      room.current?.measureInWindow((_rx, top, _rw, height) => {
        const end = y + long + 12 - (top + height - under);
        const by = atEnd ? end : Math.min(end, y - (top + bar + over) - 12);
        const to = Math.max(-bar, from.current + by);
        if (by > 0 || (settle && to < from.current)) page.current?.scrollTo({ y: to, animated: true });
      }),
    );
  }, [keyboard, under, bar, over, atEnd]);
  useEffect(() => show(true), [show]);
  return (
    <View style={[styles.fill, { paddingBottom: keyboard }]}>
      <View ref={room} onLayout={() => show(true)} style={styles.fill}>
        <Scroll
          ref={page}
          scrollEventThrottle={16}
          scrollToOverflowEnabled
          onScroll={({ nativeEvent: e }) => {
            from.current = e.contentOffset.y;
          }}
          onContentSizeChange={() => show(false)}
          side={20}
          keyboardShouldPersistTaps="handled"
          keyboardDismissMode="interactive"
          contentContainerStyle={{ gap, paddingTop: over, paddingBottom: under + keyboard + 12 }}>
          {children}
        </Scroll>
        {head ? <View onLayout={(e) => setTall(e.nativeEvent.layout.height)} style={[styles.head, { top: bar, paddingLeft: insets.left + 20, paddingRight: insets.right + 20 }]}>{head}</View> : null}
        <View onLayout={(e) => setUnder(e.nativeEvent.layout.height)} style={[styles.foot, { paddingBottom: (android || keyboard ? 0 : insets.bottom) + 12, paddingLeft: insets.left + 20, paddingRight: insets.right + 20 }]}>{foot}</View>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  head: { position: 'absolute', left: 0, right: 0, paddingBottom: 8, backgroundColor: c.page },
  foot: { position: 'absolute', left: 0, right: 0, bottom: 0, paddingTop: 12, gap: 10, backgroundColor: c.page },
});
