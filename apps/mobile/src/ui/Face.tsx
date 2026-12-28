import { RNHostView } from '@/ui/controls';
import { Image } from 'expo-image';
import { StyleSheet, Text, View } from 'react-native';
import { c, people } from './theme';

export function Face({ name, url, size = 24 }: { name: string; url: string | null; size?: number }) {
  const initial = [...name].find((x) => /[\p{L}\p{N}]/u.test(x))?.toUpperCase() ?? '?';
  const tone = people[[...name].reduce((n, x) => n + x.codePointAt(0)!, 0) % people.length];
  return (
    <View accessible={false} importantForAccessibility="no-hide-descendants" accessibilityElementsHidden style={[styles.disc, { width: size, height: size, borderRadius: size / 2 }]}>
      <View style={[StyleSheet.absoluteFill, styles.tint, { backgroundColor: tone }]} />
      <Text allowFontScaling={false} style={{ fontSize: size * 0.52, lineHeight: size * 0.7, fontWeight: '600', color: tone }}>{initial}</Text>
      {url ? <Image source={url} cachePolicy="disk" contentFit="cover" transition={120} style={StyleSheet.absoluteFill} /> : null}
    </View>
  );
}

export function RowFace(of: { name: string; url: string | null; size?: number }) {
  return <RNHostView matchContents><Face {...of} /></RNHostView>;
}

const styles = StyleSheet.create({
  disc: { overflow: 'hidden', alignItems: 'center', justifyContent: 'center', backgroundColor: c.page },
  tint: { opacity: 0.18 },
});
