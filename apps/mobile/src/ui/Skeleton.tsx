import { useEffect, useState } from 'react';
import { AccessibilityInfo, Animated, StyleSheet, Text, useWindowDimensions, View, type DimensionValue } from 'react-native';
import { machine } from '@/api/machine';
import { Scroll } from './Scroll';
import { c } from './theme';

export type Shape = 'changes' | 'change' | 'rows' | 'code' | 'text';

const SOON = 150;
const LONG = 6000;

export function Skeleton({ what, shape }: { what: string; shape: Shape }) {
  const [waited, setWaited] = useState(0);
  const [pulse] = useState(() => new Animated.Value(1));
  const { height } = useWindowDimensions();
  useEffect(() => {
    const soon = setTimeout(() => setWaited(1), SOON);
    const long = setTimeout(() => setWaited(2), LONG);
    const loop = Animated.loop(
      Animated.sequence([
        Animated.timing(pulse, { toValue: 0.45, duration: 800, useNativeDriver: true }),
        Animated.timing(pulse, { toValue: 1, duration: 800, useNativeDriver: true }),
      ]),
    );
    let gone = false;
    AccessibilityInfo.isReduceMotionEnabled().then((still) => !still && !gone && loop.start());
    return () => {
      gone = true;
      clearTimeout(soon);
      clearTimeout(long);
      loop.stop();
    };
  }, [pulse]);
  const onCards = shape === 'changes' || shape === 'change' || shape === 'rows';
  return (
    <View style={[styles.page, { backgroundColor: onCards ? c.grouped : c.page }]} accessible accessibilityRole="progressbar" accessibilityLabel={`Reading ${what}`}>
      <Scroll side={0} scrollEnabled={false}>
        {waited ? <Animated.View style={{ opacity: pulse }}>{drawn(shape, height)}</Animated.View> : null}
      </Scroll>
      {waited === 2 ? (
        <View style={styles.late} pointerEvents="none">
          <Text style={styles.says}>{`Still reading ${what} from ${machine.get()?.name ?? 'the computer'}…`}</Text>
        </View>
      ) : null}
    </View>
  );
}

const Bar = ({ w, h = 12 }: { w: DimensionValue; h?: number }) => <View style={[styles.bar, { width: w, height: h, borderRadius: h / 2 }]} />;
const widths = [82, 64, 91, 48, 73, 86, 57, 78] as const;
const some = (n: number) => Array.from({ length: n }, (_, k) => widths[k % widths.length]);

function Card({ children }: { children: React.ReactNode[] }) {
  return <View style={styles.card}>{children.map((row, n) => <View key={n} style={[styles.row, n > 0 && styles.line]}>{row}</View>)}</View>;
}

function drawn(shape: Shape, height: number) {
  switch (shape) {
    case 'changes':
      return (
        <Card>
          {some(Math.max(3, Math.floor((height - 260) / 92))).map((w, n) => (
            <View key={n} style={styles.three}>
              <View style={styles.across}><Bar w="46%" h={10} /><Bar w="18%" h={10} /></View>
              <Bar w={`${w}%`} h={15} />
              <Bar w="30%" h={10} />
            </View>
          ))}
        </Card>
      );
    case 'change':
      return (
        <>
          <Card>{[<View key="a" style={styles.three}><Bar w="88%" h={18} /><Bar w="42%" h={10} /><Bar w="60%" h={10} /></View>, <View key="b" style={styles.three}><Bar w="94%" /><Bar w="71%" /></View>]}</Card>
          <Card>{some(2).map((w, n) => <Bar key={n} w={`${w * 0.6}%`} />)}</Card>
          <Card>{some(5).map((w, n) => <View key={n} style={styles.across}><Bar w={`${w * 0.6}%`} /><Bar w="12%" h={10} /></View>)}</Card>
        </>
      );
    case 'rows':
      return <Card>{some(7).map((w, n) => <View key={n} style={styles.three}><Bar w={`${w * 0.75}%`} /><Bar w={`${w * 0.4}%`} h={9} /></View>)}</Card>;
    case 'code':
      return <View style={styles.code}>{some(Math.floor(height / 16)).map((w, n) => <View key={n} style={{ paddingLeft: [0, 14, 28, 28, 14][n % 5] }}><Bar w={`${w * 0.8}%`} h={6} /></View>)}</View>;
    case 'text':
      return <View style={styles.text}><Bar w="70%" h={22} />{some(9).map((w, n) => <Bar key={n} w={`${n % 4 === 3 ? w * 0.5 : 94}%`} />)}</View>;
  }
}

const styles = StyleSheet.create({
  page: { flex: 1 },
  bar: { backgroundColor: c.bar },
  card: { marginHorizontal: 20, marginTop: 20, borderRadius: 26, backgroundColor: c.card, paddingHorizontal: 16 },
  row: { paddingVertical: 15 },
  line: { borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line },
  three: { gap: 9 },
  across: { flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' },
  code: { paddingHorizontal: 16, paddingTop: 16, gap: 8 },
  text: { paddingHorizontal: 20, paddingTop: 20, gap: 13 },
  late: { position: 'absolute', left: 0, right: 0, bottom: 110, alignItems: 'center', paddingHorizontal: 24 },
  says: { fontSize: 15, lineHeight: 20, color: c.text2, textAlign: 'center' },
});
