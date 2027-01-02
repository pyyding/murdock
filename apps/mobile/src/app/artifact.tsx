import { useHeaderHeight } from 'expo-router/react-navigation';
import { useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { machine } from '@/api/machine';
import { useRead } from '@/api/read';
import type { ArtifactView, Change } from '@/api/types';
import { apart } from '@/lib/apart';
import { useAgo } from '@/lib/clock';
import { oldBecause } from '@/lib/page';
import { about, targetOf } from '@/lib/target';
import { Word } from '@/ui/Action';
import { android } from '@/ui/device';
import { Markdown } from '@/ui/Markdown';
import { Empty } from '@/ui/native';
import { Stack, useLocalSearchParams } from '@/ui/navigation';
import { Scroll } from '@/ui/Scroll';
import { ShownOf } from '@/ui/Shown';
import { c, tones } from '@/ui/theme';
import { WebPage } from '@/ui/WebPage';

export default apart(Artifact);

function Artifact() {
  const p = useLocalSearchParams<{ key: string; name: string }>();
  const target = targetOf(p);
  const { left, right } = useSafeAreaInsets();
  const bar = useHeaderHeight();
  const change = useRead<Change>(about('change', target)).data;
  const [remote, setRemote] = useState(false);
  const [stopped, setStopped] = useState(false);
  const read = useRead<ArtifactView>(about('artifact', target, { key: p.key, remote: remote ? '1' : undefined }));
  const it = read.data;
  const row = change?.artifacts.find((a) => a.key === p.key);
  const age = useAgo(row?.updated ?? '');
  const page = android || stopped ? null : it?.page;
  const elsewhere = page && !page.self_contained;
  const gone = change && !change.artifacts_unread && !row;
  const old = !it ? null : gone ? 'It was changed or removed since. Go back to see the artifacts as they are now.' : read.error ? oldBecause(read.error, machine.get()?.name) : null;
  const note = it?.note ?? (!it?.page ? null : android ? 'The page shows on an iPhone and on the computer. This is its text.' : stopped ? 'The page stopped. This is its text.' : null);
  const head = (
    <View style={styles.head}>
      {row ? <Text style={styles.says}>{[row.author, row.at ? `at ${row.at}` : null, age].filter(Boolean).join(' · ')}</Text> : null}
      {row?.stale ? <Text style={[styles.says, styles.stale]}>Possibly out of date. It describes an earlier commit.</Text> : null}
      {old ? <Text style={[styles.says, styles.stale]}>{old}</Text> : null}
      {note ? <Text style={styles.says}>{note}</Text> : null}
      {page ? (
        <>
          {elsewhere ? <Text style={styles.says}>{remote ? 'It loads from other sites, and they see each request.' : 'Parts of this page come from other sites, which see each request.'}</Text> : null}
          {page.scripts ? <Text style={styles.says}>Its scripts are off on the phone, so parts may be missing. The computer can run them.</Text> : null}
          {remote || !elsewhere ? null : <Word label="Load them" onPress={() => setRemote(true)} />}
        </>
      ) : null}
      {stopped ? <Word label="Show the page" onPress={() => setStopped(false)} /> : null}
    </View>
  );
  return (
    <>
      <Stack.Screen options={{ title: p.name ?? '' }} />
      {!it ? <Empty of={read} what="the artifact" shape="text" /> : page ? (
        <View style={styles.fill}>
          <View style={[styles.above, { paddingTop: bar + 8, paddingLeft: left + 16, paddingRight: right + 16 }]}>{head}</View>
          <WebPage html={page.html} title={p.name ?? 'Page'} onStopped={() => setStopped(true)} />
        </View>
      ) : (
        <Scroll style={styles.fill} contentContainerStyle={styles.text}>
          {head}
          <ShownOf target={target} pictures={change?.pictures ?? []}><Markdown>{it.markdown}</Markdown></ShownOf>
        </Scroll>
      )}
    </>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1, backgroundColor: c.page },
  above: { paddingBottom: 12, borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: c.line },
  text: { paddingVertical: 16, gap: 16, width: '100%', maxWidth: 760, alignSelf: 'center' },
  head: { gap: 6 },
  says: { fontSize: 15, lineHeight: 21, color: c.text2 },
  stale: { color: tones.warn },
});
