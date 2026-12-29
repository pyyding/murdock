import { Image } from 'expo-image';
import { useRouter } from 'expo-router';
import { SymbolView } from '@/ui/controls';
import { createContext, useContext, useState, type ReactNode } from 'react';
import { Pressable, StyleSheet, Text, useColorScheme, View } from 'react-native';
import { sourceOf } from '@/api/picture';
import type { KeptFileRow, PictureRow } from '@/api/types';
import { chartOf } from '@/lib/chart';
import { paramsOf, type Target } from '@/lib/target';
import { c } from './theme';

const Here = createContext<{ target: Target; pictures: PictureRow[] } | null>(null);

export function ShownOf({ target, pictures, children }: { target: Target; pictures: PictureRow[]; children: ReactNode }) {
  return <Here.Provider value={{ target, pictures }}>{children}</Here.Provider>;
}

export function Picture({ href, alt }: { href: string; alt: string }) {
  const here = useContext(Here);
  const row = here?.pictures.find((p) => p.href === href);
  if (here && row) return <Tile target={here.target} of={{ key: row.key, title: alt, kind: 'picture', width: row.width, height: row.height, reads: false }} />;
  return /^https:/i.test(href) ? (
    <Image source={href} accessibilityLabel={alt} contentFit="contain" style={styles.unknown} />
  ) : (
    <Text style={styles.none}>{`Picture on the computer: ${alt || 'no caption'}`}</Text>
  );
}

// Text longer than this is no reading for a phone.
const LONG = 4000;

// A chart as the computer drew it, or `children`, its text, where the computer drew none: behind a press when it is long.
export function Chart({ text, children }: { text: string; children: ReactNode }) {
  const here = useContext(Here);
  const dark = useColorScheme() === 'dark';
  const [open, setOpen] = useState(false);
  const row = here && chartOf(here.pictures, text);
  if (!here || !row) {
    if (text.length <= LONG) return children;
    return (
      <View style={styles.tile}>
        <Text style={styles.none}>A diagram too large to show</Text>
        <Pressable accessibilityRole="button" onPress={() => setOpen(!open)} hitSlop={10} style={({ pressed }) => pressed && styles.pressed}>
          <Text style={styles.link}>{open ? 'Hide its text' : 'Show its text'}</Text>
        </Pressable>
        {open ? children : null}
      </View>
    );
  }
  return <Tile tall target={here.target} of={{ key: (dark && row.dark) || row.key, title: 'Diagram', kind: 'picture', width: row.width, height: row.height, reads: false }} />;
}

const symbols = { picture: 'photo', recording: 'play.circle.fill', file: 'doc' } as const;

export function Tile({ target, of, caption, tall, onHold }: { target: Target; of: KeptFileRow; caption?: boolean; tall?: boolean; onHold?: () => void }) {
  const router = useRouter();
  const open = () => router.push({ pathname: '/shown', params: { ...paramsOf(target), key: of.key, title: of.title, kind: of.kind, ...(of.reads ? { reads: '1' } : {}) } });
  const named = of.title || (of.kind === 'picture' ? 'Picture' : of.kind === 'recording' ? 'Recording' : 'File');
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`Open ${named}`}
      accessibilityActions={onHold ? [{ name: 'more', label: 'More about this file' }] : undefined}
      onAccessibilityAction={onHold}
      onPress={open}
      onLongPress={onHold}
      style={({ pressed }) => [styles.tile, pressed && styles.pressed]}>
      {of.kind === 'picture' ? (
        // Two views: the height comes from a view's width before its own maxWidth, and a small picture would be cut.
        <View style={{ maxWidth: of.width }}>
          <View style={[styles.frame, { aspectRatio: Math.max(of.width / of.height, tall ? 0.3 : 0.6) }]}>
            <Image source={sourceOf(target, of.key)} contentFit="cover" contentPosition="top" transition={120} style={styles.fill} />
          </View>
        </View>
      ) : (
        <View style={styles.plain}>
          <SymbolView name={of.reads ? 'doc.text' : symbols[of.kind]} size={24} tintColor={c.text2} />
          <Text numberOfLines={2} style={styles.name}>{named}</Text>
        </View>
      )}
      {caption && of.kind === 'picture' && of.title ? <Text style={styles.none}>{of.title}</Text> : null}
    </Pressable>
  );
}

const styles = StyleSheet.create({
  tile: { gap: 6 },
  pressed: { opacity: 0.7 },
  frame: { width: '100%', borderRadius: 10, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line, backgroundColor: c.fill, overflow: 'hidden' },
  fill: { flex: 1 },
  unknown: { width: '100%', aspectRatio: 16 / 10, borderRadius: 10, backgroundColor: c.fill },
  plain: { flexDirection: 'row', alignItems: 'center', gap: 12, padding: 14, borderRadius: 10, backgroundColor: c.fill },
  name: { flex: 1, fontSize: 15, lineHeight: 21, color: c.text },
  link: { fontSize: 15, lineHeight: 21, color: c.link },
  none: { fontSize: 15, lineHeight: 21, color: c.text2 },
});
