import { useBack } from '@/ui/useBack';
import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { useEffect, useMemo, useState } from 'react';
import { Alert, StyleSheet, Text, View } from 'react-native';
import type { At, Change, FileView, LineView } from '@/api/types';
import { machine } from '@/api/machine';
import { AnswerBar } from '@/ui/AnswerBar';
import { Bar } from '@/ui/Bar';
import { useRead } from '@/api/read';
import { useViewed } from '@/api/viewed';
import { Refused } from '@/api/wire';
import { walk } from '@/lib/kinds';
import { rows, sits, spanOf, textOf, type DiffRow } from '@/lib/lines';
import { plain } from '@/lib/markdown';
import { pathParts, since } from '@/lib/names';
import { readUpTo } from '@/lib/seen';
import { about, paramsOf, targetOf } from '@/lib/target';
import { held } from '@/lib/threads';
import { CloseButton } from '@/ui/CloseButton';
import { HunkHead, Line, useCode } from '@/ui/Code';
import { CodeList } from '@/ui/CodeList';
import { useKinds } from '@/ui/Kinds';
import { lineMenu } from '@/ui/lineMenu';
import { Empty } from '@/ui/native';
import { ShownOf } from '@/ui/Shown';
import { ThreadCard } from '@/ui/Thread';
import { c, tones } from '@/ui/theme';

const WIDEST = 620;

export default function File() {
  const params = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(params);
  const router = useRouter();
  const { sideways, size, left, right } = useCode();
  const canAct = machine.useNow()?.canAct ?? false;
  const change = useRead<Change>(about('change', target));
  const ch = change.data;
  // A held comment looks for a new line. Its own file may be gone from the change, and any other will do.
  const path = params.held && ch?.files.length && !ch.files.some((f) => f.path === params.path) ? ch.files[0].path : params.path;
  const moves = params.held && ch ? held(ch, params.held) : null;
  const file = useRead<FileView>(ch ? about('file', target, { path, rev: ch.rev }) : null);

  const moved = file.error instanceof Refused && file.error.moved;
  const reloadChange = change.reload;
  useEffect(() => {
    if (moved) reloadChange();
  }, [moved, reloadChange]);

  const { rows: lines, loose } = useMemo(
    () => (file.data ? rows(file.data, (ch?.threads ?? []).filter((t) => !moves || !t.comments.includes(moves))) : { rows: [], loose: [] }),
    [file.data, ch, moves],
  );

  const asked: At | null = params.line || params.old ? { path, new: params.line ? Number(params.line) : null, old: params.old ? Number(params.old) : null, start: null } : null;
  const line = asked ? lines.findIndex((r) => r.type === 'line' && sits(asked, path, r.line)) : -1;

  const files = walk(ch?.files ?? [], ch?.kinds ?? [], useKinds(about('change', target)), path);
  const at = files.findIndex((f) => f.path === path);
  const step = (by: number) => {
    const next = files[at + by];
    if (next) router.replace({ pathname: '/file', params: { ...paramsOf(target), path: next.path, ...(params.held ? { held: params.held } : {}) } });
  };
  const row = files[at];
  const mark = useViewed(target, ch?.rev);
  const viewed = () => {
    if (!row || !ch) return;
    mark(path, !row.viewed);
    const next = row.viewed ? -1 : files.findIndex((f, n) => n > at && !f.viewed);
    if (next > 0) step(next - at);
  };
  const { name, folder } = pathParts(path);
  const head = readUpTo.useNow()[about('change', target)];
  const canWrite = canAct && !!ch?.can.comment && !!target.pr && (!params.held || !!moves);

  const [end, setEnd] = useState<LineView | null>(null);
  useBack(end ? () => setEnd(null) : null);
  const write = (a: LineView, b: LineView) => {
    if (!file.data) return;
    const { rev } = file.data;
    const span = spanOf(file.data, a, b);
    if (!span) return Alert.alert('Pick lines that stand together', 'A comment cannot reach over a part of the file that is not shown.');
    if (span.lines.some((l) => l.unpushed)) return Alert.alert('Not pushed yet', 'Some of these lines are only on the computer.');
    setEnd(null);
    const { at } = span;
    router.push({
      pathname: '/write',
      params: {
        ...paramsOf(target), path, rev,
        ...(at.new !== null ? { line: String(at.new) } : {}),
        ...(at.old !== null ? { old: String(at.old) } : {}),
        ...(at.start !== null ? { start: String(at.start) } : {}),
        ...(params.held ? { held: params.held } : {}),
        says: textOf(span.lines.at(-1)!).trim().slice(0, 300),
      },
    });
  };

  const arrows = (key: string) => [
    at > 0 ? <Stack.Toolbar.Button key={`${key}-last`} icon="chevron.up" accessibilityLabel="Previous file" onPress={() => step(-1)} /> : null,
    at >= 0 && at + 1 < files.length ? <Stack.Toolbar.Button key={`${key}-next`} icon="chevron.down" accessibilityLabel="Next file" onPress={() => step(1)} /> : null,
  ];
  const card = (r: DiffRow) => <View key={r.key} style={{ paddingLeft: left, paddingRight: right, maxWidth: left + right + WIDEST }}>{said(r)}</View>;
  const said = (r: DiffRow) =>
    r.type === 'thread' ? <ShownOf key={r.key} target={target} pictures={ch?.pictures ?? []}><ThreadCard thread={r.thread} target={target} canComment={!!ch?.can.comment} /></ShownOf> : null;

  return (
    <>
      <Stack.Screen options={{ title: name }} />
      {params.held ? (
        <CloseButton />
      ) : null}
      <Stack.Toolbar placement="right">
        {sideways && files.length > 1 ? arrows('up') : null}
        {ch?.can.mark_viewed && row ? (
          <Stack.Toolbar.Button
            icon={row.viewed ? 'checkmark.circle.fill' : 'checkmark.circle'}
            accessibilityLabel={row.viewed ? 'Mark unviewed' : 'Mark viewed'}
            onPress={viewed}
          />
        ) : null}
      </Stack.Toolbar>
      {end ? (
        <Stack.Toolbar>
          <Stack.Toolbar.Button onPress={() => setEnd(null)}>Cancel</Stack.Toolbar.Button>
          <Stack.Toolbar.Spacer />
          <Stack.Toolbar.Button disabled>Tap the other end</Stack.Toolbar.Button>
        </Stack.Toolbar>
      ) : null}
      {!file.data || file.data.path !== path ? (
        <Empty of={ch ? (moved ? { ...file, error: null } : file) : change} what="the file" shape="code" />
      ) : (
        <CodeList
          rows={lines}
          at={line}
          sideways={sideways}
          onRefresh={() => change.reload()}
          head={
            <View style={[styles.head, { paddingLeft: left, paddingRight: right }, sideways && styles.low]}>
              <View style={styles.across}>
                <Text selectable style={[styles.small, styles.grow]}>{[folder, at >= 0 && files.length > 1 ? `${at + 1} of ${files.length}` : null].filter(Boolean).join(' · ')}</Text>
                <Text style={styles.small}>
                  {row?.added ? <Text style={{ color: tones.good }}>{`+${row.added}`}</Text> : null}
                  {row?.removed ? <Text style={{ color: tones.bad }}>{`${row.added ? ' ' : ''}−${row.removed}`}</Text> : null}
                </Text>
              </View>
              {row && row.status !== 'modified' ? <Text style={[styles.small, styles.side]}>{row.status === 'renamed' ? `Renamed from ${row.old_path}` : row.status === 'added' ? 'New file' : 'Deleted'}</Text> : null}
              {file.error || change.error ? (
                <Text style={[styles.note, { color: tones.warn }]}>{`${(change.error ?? file.error)!.name === 'Unreachable' ? 'The computer is not answering.' : (change.error ?? file.error)!.message} ${file.at ? `Last read ${since(file.at)}.` : ''}`}</Text>
              ) : null}
              {file.data.note ? <Text style={styles.note}>{file.data.note}</Text> : null}
              {loose.map(said)}
            </View>
          }
          renderRow={({ item, index }) => {
            if (item.type === 'hunk') return <HunkHead context={item.hunk.context} first={index === 0} size={size} left={left} />;
            if (item.type !== 'line') return card(item);
            const may = canWrite && !item.line.unpushed;
            return (
              <Line
                line={item.line}
                size={size}
                left={left}
                right={right}
                picked={item.line === end || sits(asked, path, item.line)}
                onPress={may ? () => write(end ?? item.line, item.line) : undefined}
                onLongPress={() => lineMenu({ target, path, line: item.line, browse: !!ch?.can.browse, several: may && ch?.can.comment_lines ? () => setEnd(item.line) : undefined })}
              />
            );
          }}
        />
      )}
      {!end && params.held ? (
        <Bar
          acts={[]}
          says={moves ? `Tap a line for “${plain(moves.body)}”` : ch ? 'This comment is not in your review any more.' : ' '}
          previous={!sideways && at > 0 ? () => step(-1) : undefined}
          following={!sideways && at + 1 < files.length ? () => step(1) : undefined}
        />
      ) : !end && ch && row && file.data?.path === path && !moved ? (
        <AnswerBar ch={ch} read={change} target={target} head={head ?? ''} file={at === files.length - 1 ? 'last' : 'middle'}
          previous={!sideways && at > 0 ? () => step(-1) : undefined}
          following={!sideways && at + 1 < files.length ? () => step(1) : undefined}
        />
      ) : null}
    </>
  );
}

const styles = StyleSheet.create({
  head: { paddingVertical: 10, gap: 4 },
  low: { paddingVertical: 4 },
  across: { flexDirection: 'row', gap: 12, paddingHorizontal: 16 },
  side: { paddingHorizontal: 16 },
  grow: { flex: 1 },
  small: { fontSize: 13, lineHeight: 18, color: c.text2 },
  note: { paddingHorizontal: 16, paddingTop: 6, fontSize: 15, lineHeight: 20, color: c.text2 },
});
