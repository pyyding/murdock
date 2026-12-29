import { showOptions } from '@/ui/device';
import * as Haptics from 'expo-haptics';
import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { RefreshControl, StyleSheet, useWindowDimensions, View } from 'react-native';
import { useWriteHere } from '@/api/here';
import type { KeptFileRow, Change } from '@/api/types';
import { touched, useRead } from '@/api/read';
import { about, paramsOf, targetOf } from '@/lib/target';
import { Scroll } from '@/ui/Scroll';
import { Empty } from '@/ui/native';
import { Tile } from '@/ui/Shown';

export default function Artifacts() {
  const target = targetOf(useLocalSearchParams());
  const read = useRead<Change>(about('change', target));
  const { width } = useWindowDimensions();
  const router = useRouter();
  const { press } = useWriteHere('/v1/artifact/remove', () => touched([about('change', target)]));
  if (!read.data) return <Empty of={read} what="the change" />;
  const may = read.data.can.add_files;
  const ask = (a: KeptFileRow) => {
    Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
    showOptions(
      { title: a.title, message: 'A description that shows it keeps it.', options: ['Take it off this change', 'Cancel'], destructiveButtonIndex: 0, cancelButtonIndex: 1 },
      (n) => n === 0 && press({ repo: target.repo, pr: target.pr ? Number(target.pr) : null, branch: target.branch ?? null, file: a.key }),
    );
  };
  const across = width > 700 ? 3 : 1;
  return (
    <>
      {may ? (
        <Stack.Toolbar placement="right">
          <Stack.Toolbar.Button icon="plus" accessibilityLabel="Add a photo" onPress={() => router.push({ pathname: '/photo', params: paramsOf(target) })} />
        </Stack.Toolbar>
      ) : null}
      <Scroll
        refreshControl={<RefreshControl refreshing={false} onRefresh={() => read.reload()} />}
        contentContainerStyle={styles.page}>
        {Array.from({ length: across }, (_, at) => (
          <View key={at} style={styles.column}>
            {read.data!.kept_files.filter((_, n) => n % across === at).map((a) => <Tile key={a.key} caption target={target} of={a} onHold={may ? () => ask(a) : undefined} />)}
          </View>
        ))}
      </Scroll>
    </>
  );
}

const styles = StyleSheet.create({
  page: { flexDirection: 'row', paddingVertical: 12, gap: 16 },
  column: { flex: 1, gap: 20 },
});
