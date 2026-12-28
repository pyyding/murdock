import { Image, Section } from '@/ui/controls';
import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { useDeferredValue, useState } from 'react';
import { useRead } from '@/api/read';
import type { TreeRow, TreeView } from '@/api/types';
import { pathParts } from '@/lib/names';
import { about, paramsOf, targetOf } from '@/lib/target';
import { Behind, Empty, Page, Row, Stacked, T } from '@/ui/native';
import { c, tones } from '@/ui/theme';

export default function Tree() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const router = useRouter();
  const [text, setText] = useState('');
  const find = useDeferredValue(text.trim());
  const dir = p.dir ?? '';
  const read = useRead<TreeView>(about('tree', target, find ? { find } : { dir }));
  const open = (r: TreeRow) =>
    r.files
      ? router.push({ pathname: '/tree', params: { ...paramsOf(target), dir: r.path } })
      : router.push({ pathname: '/source', params: { ...paramsOf(target), path: r.path } });
  return (
    <>
      <Stack.Screen options={{ title: pathParts(dir).name || 'All files' }} />
      <Stack.SearchBar placeholder="Find a file" hideWhenScrolling={false} onChangeText={(e) => setText(e.nativeEvent.text)} onCancelButtonPress={() => setText('')} />
      {!read.data ? (
        <Empty of={read} what="the files" />
      ) : (
        <Page onRefresh={() => read.reload()}>
          <Behind of={read} />
          <Section>
            {read.data.note || !read.data.rows.length ? <T as="footnote" color={c.text2}>{read.data.note ?? 'No file is called that.'}</T> : null}
            {read.data.rows.map((r) => (
              <Row
                key={r.path}
                onPress={() => open(r)}
                end={r.files ? <T as="footnote" color={c.text2}>{String(r.files)}</T> : r.changed ? <T as="footnote" mono color={tones.info}>{`+${r.added} −${r.removed}`}</T> : undefined}>
                <Image systemName={r.files ? 'folder' : 'doc.text'} size={17} color={r.changed ? tones.info : c.text2} />
                <Stacked>
                  <T as="subheadline" lines={1}>{r.name}</T>
                  {find && pathParts(r.path).folder ? <T as="caption" color={c.text2} lines={1}>{pathParts(r.path).folder}</T> : null}
                  {r.files && r.changed ? <T as="caption" color={tones.info}>Changed here</T> : null}
                </Stacked>
              </Row>
            ))}
          </Section>
        </Page>
      )}
    </>
  );
}
