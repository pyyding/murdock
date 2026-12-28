import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { StyleSheet, Text, View } from 'react-native';
import { useRead } from '@/api/read';
import type { Change, FileView } from '@/api/types';
import { pathParts } from '@/lib/names';
import { about, paramsOf, targetOf } from '@/lib/target';
import { Line, useCode } from '@/ui/Code';
import { CodeList } from '@/ui/CodeList';
import { lineMenu } from '@/ui/lineMenu';
import { Empty } from '@/ui/native';
import { c } from '@/ui/theme';

export default function Source() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const router = useRouter();
  const { sideways, size, left, right } = useCode();
  const ch = useRead<Change>(about('change', target)).data;
  const file = useRead<FileView>(about('source', target, { path: p.path }));
  const { name, folder } = pathParts(p.path);
  const changed = ch?.files.some((f) => f.path === p.path);
  const rows = (file.data?.hunks ?? []).flatMap((h) => h.lines).map((line) => ({ key: String(line.new), line }));
  return (
    <>
      <Stack.Screen options={{ title: name }} />
      <Stack.Toolbar placement="right">
        {changed ? <Stack.Toolbar.Button icon="plus.forwardslash.minus" accessibilityLabel="Only what changed" onPress={() => router.push({ pathname: '/file', params: { ...paramsOf(target), path: p.path } })} /> : null}
      </Stack.Toolbar>
      {!file.data ? (
        <Empty of={file} what="the file" shape="code" />
      ) : (
        <CodeList
          rows={rows}
          at={p.line ? rows.findIndex((r) => r.key === p.line) : -1}
          sideways={sideways}
          onRefresh={() => file.reload()}
          head={
            <View style={[styles.head, { paddingLeft: left + 16, paddingRight: right + 16 }]}>
              {folder ? <Text selectable style={styles.note}>{folder}</Text> : null}
              {ch && !changed ? <Text style={styles.note}>Not part of this change</Text> : null}
              {file.data.note ? <Text style={styles.note}>{file.data.note}</Text> : null}
            </View>
          }
          renderRow={({ item }) => {
            const more = () => lineMenu({ target, path: p.path, line: item.line, browse: true });
            return <Line line={item.line} size={size} left={left} right={right} picked={item.key === p.line} onPress={more} onLongPress={more} hint="Shows what can be asked about it" />;
          }}
        />
      )}
    </>
  );
}

const styles = StyleSheet.create({
  head: { paddingVertical: 10, gap: 4 },
  note: { fontSize: 13, lineHeight: 18, color: c.text2 },
});
