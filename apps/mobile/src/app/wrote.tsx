import { useLocalSearchParams, useRouter } from '@/ui/navigation';
import { StyleSheet, Text } from 'react-native';
import { useRead } from '@/api/read';
import type { BlameView } from '@/api/types';
import { ago } from '@/lib/names';
import { placeOf } from '@/lib/lines';
import { about, targetOf } from '@/lib/target';
import { Action } from '@/ui/Action';
import { CloseButton } from '@/ui/CloseButton';
import { Markdown } from '@/ui/Markdown';
import { Scroll } from '@/ui/Scroll';
import { Empty } from '@/ui/native';
import { c } from '@/ui/theme';

export default function Wrote() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const router = useRouter();
  const read = useRead<BlameView>(about('blame', target, { path: p.path, line: p.line, old: p.old }));
  const k = read.data;
  return (
    <>
      <CloseButton />
      {!k ? (
        <Empty of={read} what="who wrote it" />
      ) : (
        <Scroll side={20} contentContainerStyle={styles.page}>
          <Text style={styles.note}>{placeOf({ path: p.path, new: p.line ? Number(p.line) : null, old: p.old ? Number(p.old) : null, start: null })}</Text>
          <Text accessibilityRole="header" selectable style={styles.title}>{k.subject}</Text>
          <Text style={styles.note}>{`${k.author} · ${ago(k.date)} · ${k.sha}`}</Text>
          {k.body ? <Markdown>{k.body}</Markdown> : null}
          <Action
            quiet
            label="Open commit"
            onPress={() => {
              router.back();
              router.push({ pathname: '/change', params: { repo: target.repo, commit: k.sha } });
            }}
          />
        </Scroll>
      )}
    </>
  );
}

const styles = StyleSheet.create({
  page: { paddingBottom: 40, gap: 10 },
  title: { fontSize: 20, lineHeight: 26, fontWeight: '700', color: c.text },
  note: { fontSize: 15, lineHeight: 21, color: c.text2 },
});
