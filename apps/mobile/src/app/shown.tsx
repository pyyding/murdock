import { Image } from 'expo-image';
import { Stack, useLocalSearchParams } from '@/ui/navigation';
import * as Sharing from 'expo-sharing';
import { useVideoPlayer, VideoView } from 'expo-video';
import { useState } from 'react';
import { Alert, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import { copyOf, sourceOf } from '@/api/picture';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { useRead } from '@/api/read';
import type { KeptFileRow, ShownView } from '@/api/types';
import { about, targetOf, type Target } from '@/lib/target';
import { Action } from '@/ui/Action';
import { Line, useCode } from '@/ui/Code';
import { CodeList } from '@/ui/CodeList';
import { Markdown } from '@/ui/Markdown';
import { Scroll, Zoom } from '@/ui/Scroll';
import { Empty } from '@/ui/native';
import { Table } from '@/ui/Table';
import { c } from '@/ui/theme';

export default function Shown() {
  const p = useLocalSearchParams<{ key: string; title: string; kind: KeptFileRow['kind']; reads?: string }>();
  const target = targetOf(p);
  const [busy, setBusy] = useState(false);
  const share = async () => {
    setBusy(true);
    try {
      await Sharing.shareAsync((await copyOf(target, p.key, p.title || p.kind)).uri);
    } catch (e) {
      Alert.alert('Could not fetch it', (e as Error).message);
    }
    setBusy(false);
  };
  return (
    <>
      <Stack.Screen options={{ title: p.title || '' }} />
      <Stack.Toolbar placement="right">
        <Stack.Toolbar.Button icon="square.and.arrow.up" accessibilityLabel="Share" disabled={busy} onPress={share} />
      </Stack.Toolbar>
      {p.kind === 'picture' ? (
        <Zoomed target={target} of={p.key} title={p.title} />
      ) : p.kind === 'recording' ? (
        <Player target={target} of={p.key} />
      ) : p.reads ? (
        <Read target={target} of={p.key} />
      ) : (
        <View style={styles.middle}>
          <Text style={styles.says}>{p.title}</Text>
          <Action label="Open in another app" busy={busy} onPress={share} />
        </View>
      )}
    </>
  );
}

function Read({ target, of }: { target: Target; of: string }) {
  const { size, left, right, sideways } = useCode();
  const read = useRead<ShownView>(about('shown', target, { key: of }));
  const it = read.data;
  if (!it) return <Empty of={read} what="the file" shape="code" />;
  if (it.lines.length)
    return (
      <CodeList
        rows={it.lines.map((line, n) => ({ key: String(n), line }))}
        at={-1}
        sideways={sideways}
        head={it.note ? <Text style={styles.note}>{it.note}</Text> : <></>}
        renderRow={({ item }) => <Line line={item.line} size={size} left={left} right={right} />}
      />
    );
  return (
    <Scroll style={styles.fill} contentContainerStyle={styles.text}>
      {it.note ? <Text style={styles.note}>{it.note}</Text> : null}
      {it.rows.length ? <Table rows={it.rows} /> : null}
      {it.markdown !== null ? <Markdown>{it.markdown}</Markdown> : null}
      {!it.note && !it.rows.length && !it.markdown ? <Text style={styles.note}>The file is empty.</Text> : null}
    </Scroll>
  );
}

const NAV_BAR = 54;

function Zoomed({ target, of, title }: { target: Target; of: string; title?: string }) {
  const { width, height } = useWindowDimensions();
  const insets = useSafeAreaInsets();
  return (
    <Zoom style={styles.fill}>
      <Image source={sourceOf(target, of)} accessibilityLabel={title || 'Picture'} contentFit="contain" style={{ width, height: height - insets.top - NAV_BAR - insets.bottom }} />
    </Zoom>
  );
}

function Player({ target, of }: { target: Target; of: string }) {
  const player = useVideoPlayer(sourceOf(target, of), (it) => {
    it.loop = true;
    it.play();
  });
  return <VideoView player={player} nativeControls contentFit="contain" style={styles.fill} />;
}

const styles = StyleSheet.create({
  fill: { flex: 1, backgroundColor: c.page },
  text: { paddingVertical: 16, gap: 12, width: '100%', maxWidth: 760, alignSelf: 'center' },
  note: { padding: 16, fontSize: 15, lineHeight: 21, color: c.text2 },
  middle: { flex: 1, justifyContent: 'center', padding: 32, gap: 20 },
  says: { fontSize: 17, lineHeight: 24, color: c.text, textAlign: 'center' },
});
