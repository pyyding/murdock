import { useBack } from '@/ui/useBack';
import * as Haptics from 'expo-haptics';
import { useNavigation } from 'expo-router';
import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { SymbolView } from '@/ui/controls';
import { useEffect, useState, type ReactNode } from 'react';
import { Pressable, StyleSheet, Switch, Text, TextInput, View } from 'react-native';
import type { ActAnswer, MineRow, NoteView, OpKind, PlanView } from '@/api/types';
import { machine } from '@/api/machine';
import { useHome } from '@/api/home';
import { merged } from '@/api/next';
import { touched, useRead } from '@/api/read';
import { query, Refused } from '@/api/wire';
import { MAYBE, useWrite } from '@/api/write';
import { apart } from '@/lib/apart';
import { useLargeText } from '@/lib/large';
import { useLeave } from '@/lib/leave';
import { picturesNamed } from '@/lib/markdown';
import { isGo, isGrave } from '@/lib/ops';
import { itsMe } from '@/lib/prefs';
import { nextReady } from '@/lib/stacks';
import { about, changeOf } from '@/lib/target';
import { Action, Word } from '@/ui/Action';
import { Choices } from '@/ui/Choices';
import { CloseButton } from '@/ui/CloseButton';
import { Empty, Nothing } from '@/ui/native';
import { Problem } from '@/ui/Problem';
import { Segments } from '@/ui/Segments';
import { Sheet } from '@/ui/Sheet';
import { c, mono, tones } from '@/ui/theme';

type Asked = { repo: string; branch: string; pr?: string; op: OpKind; head?: string };

const headline = (a: ActAnswer) => (a.waits ? MAYBE : (a.title ?? 'Done'));
const outcome = (a: ActAnswer) => ({
  title: headline(a),
  says: [a.stopped, ...a.lines].filter(Boolean).join('\n'),
});
const symbols = { bad: 'xmark.octagon.fill', warn: 'exclamationmark.triangle.fill', info: 'info.circle', good: 'checkmark.circle.fill' } as const;

export default apart(Confirm);

function Confirm() {
  const p = useLocalSearchParams<Asked>();
  const router = useRouter();
  const navigation = useNavigation();
  const [how, setHow] = useState<string | null>(null);
  const path = `/v1/plan${query({ repo: p.repo, branch: p.branch, pr: p.pr, op: p.op, head: p.op === 'merge' ? p.head : undefined, how })}`;
  const read = useRead<PlanView>(path);
  const { reload } = read;
  const { now, run, clear } = useWrite('/v1/act', outcome);
  const { still } = useLeave();
  const large = useLargeText();
  const merge = p.op === 'merge';
  const [writing, setWriting] = useState(false);
  const [moving, setMoving] = useState(false);
  const [since, setSince] = useState(() => Date.now());
  const [held, setHeld] = useState<PlanView | null>(null);
  if (!held && read.data && !read.loading && !read.error && (read.at ?? 0) >= since) setHeld(read.data);
  useEffect(() => void reload(), [reload]);
  const [done, setDone] = useState<ActAnswer | null>(null);
  const [asking, setAsking] = useState(false);
  const name = machine.useNow()?.name ?? 'The computer';
  const plan = held ?? read.data;
  const long = !!plan?.merges && plan.merges.from.length > plan.merges.into.length;
  const [words, setWords] = useState<string | null>(null);
  const says = plan?.writes?.may_edit ? words : null;
  const [goes, setGoes] = useState<string | null | undefined>(undefined);
  const moveTo = plan?.moves ? (goes === undefined ? plan.moves.on : goes) : null;
  const readAgain = () => {
    clear();
    setHeld(null);
    setSince(Date.now());
    reload();
  };
  const pick = (id: string) => {
    clear();
    setHeld(null);
    setSince(Date.now());
    setHow(id);
  };
  const askAgain = () => {
    setDone(null);
    readAgain();
  };
  const sent = now.state === 'sending' || now.state === 'unheard';
  const changed = !!held && !!read.data && read.data.fingerprint !== held.fingerprint && now.state === 'ready';

  const go = async () => {
    if (!held || asking) return;
    setAsking(true);
    const me = await itsMe(held.title).catch(() => false);
    setAsking(false);
    if (!me || !still()) return;
    const said = await run({ repo: p.repo, branch: p.branch, pr: p.pr ? Number(p.pr) : null, op: p.op, fingerprint: held.fingerprint, how, message: says?.trim() || null, move_to: moveTo });
    if (said) setDone(said);
    Haptics.notificationAsync(
      said?.waits ? Haptics.NotificationFeedbackType.Warning : said && !said.stopped ? Haptics.NotificationFeedbackType.Success : Haptics.NotificationFeedbackType.Error,
    ).catch(() => {});
    if (said && !said.stopped && p.op === 'merge' && !held.schedules) merged(p.repo, p.branch, p.pr ? Number(p.pr) : null);
    touched(['/v1/home'], [about('change', { repo: p.repo, pr: p.pr }), about('change', { repo: p.repo, branch: p.branch })]);
  };

  const leave = () => (done?.gone ? router.dismissTo('/mine') : router.back());
  useBack(done?.gone ? leave : null);
  const home = useHome();
  const next = p.op === 'merge' && !held?.schedules && done && !done.stopped ? nextReady(home.data?.mine ?? [], p) : null;
  const toNext = (to: MineRow) => {
    router.dismissTo('/mine');
    router.push({ pathname: '/change', params: { repo: to.repo, pr: to.pr! } });
  };
  const moved = now.state === 'unsure' || (now.state === 'refused' && now.moved);
  const old = !!read.error;
  const passed = read.error instanceof Refused && read.error.moved;
  const outdated = passed || !!plan?.blocked || (now.state === 'refused' && now.moved);
  useEffect(() => {
    if (outdated) void touched([], [about('change', { repo: p.repo, pr: p.pr }), about('change', { repo: p.repo, branch: p.branch })]);
  }, [outdated, p.repo, p.pr, p.branch]);
  const toChange = () => {
    const { routes, index } = navigation.getState() ?? { routes: [], index: 0 };
    if (routes[index - 1]?.name === 'change') router.back();
    else router.dismissTo(changeOf(p.repo, p));
  };
  const unpicked = !!plan?.blocked && plan.ways.length > 0 && !plan.ways.some((w) => w.on);
  return (
    <>
      <Stack.Screen options={{ title: done ? '' : merge && plan ? plan.title : '', ...(merge && !done ? { sheetAllowedDetents: [1] } : {}) }} />
      <CloseButton onPress={leave} />
      {done ? (
        <Sheet
          foot={
            <>
              {done.undo ? (
                <Action label="Undo…" quiet onPress={() => router.replace({ pathname: '/confirm', params: { repo: p.repo, branch: p.branch, op: 'undo' } })} />
              ) : null}
              {next ? (
                <>
                  <Text numberOfLines={2} style={styles.note}>{`Also ready: #${next.pr} ${next.title}`}</Text>
                  <Action label="Next to merge" onPress={() => toNext(next)} />
                </>
              ) : null}
              {done.waits ? <Action label="Ask again…" quiet onPress={askAgain} /> : null}
              <Action label={done.stopped ? 'Close' : 'Done'} quiet={!!next} onPress={leave} />
            </>
          }>
          <Text accessibilityRole="header" style={styles.title}>{headline(done)}</Text>
          {done.stopped ? <Text accessibilityRole="alert" selectable style={[styles.body, done.waits ? null : { color: tones.bad }]}>{done.stopped}</Text> : null}
          {done.stopped && done.lines.length ? <Text style={styles.label}>Before that</Text> : null}
          {done.lines.filter((l) => done.stopped || l !== done.title).map((l, n) => <Text key={n} selectable style={styles.body}>{l}</Text>)}
        </Sheet>
      ) : !plan && passed ? (
        <Nothing title="It changed meanwhile" says={read.error!.message} symbol="arrow.clockwise" way={{ says: 'Back to the change', go: toChange }} />
      ) : !plan ? (
        <Empty of={read} what="what it would do" />
      ) : (
        <Sheet
          foot={
            <>
              <Problem now={now} heard />
              {old ? (
                <Text style={[styles.note, { color: tones.warn }]}>
                  {read.error!.name === 'Unreachable' ? `${name} is not answering, so this cannot run now.` : read.error!.message}
                </Text>
              ) : null}
              {plan.blocked ? (
                <Action label="Close" quiet onPress={() => router.back()} />
              ) : passed && now.state !== 'unheard' ? (
                <Action label="Back to the change" onPress={toChange} />
              ) : moved || changed || (old && now.state === 'ready') ? (
                <>
                  {changed ? <Text accessibilityRole="alert" style={[styles.note, { color: tones.warn }]}>This changed since you read it.</Text> : null}
                  <Action label="Read it again" busy={read.loading} doing="Reading…" onPress={readAgain} />
                </>
              ) : (
                <Action
                  label={now.state === 'unheard' ? 'Try again' : plan.confirm}
                  color={isGrave(p.op) || (isGo(p.op) && plan.notes.some((n) => n.tone === 'bad')) ? c.grave : isGo(p.op) && !plan.waits ? c.go : undefined}
                  busy={now.state === 'sending'}
                  doing={plan.schedules ? 'Setting auto-merge…' : plan.waits ? 'Asking again…' : p.op === 'merge' ? 'Merging…' : undefined}
                  off={!held || asking || (!plan.writes?.optional && says?.trim() === '') || (now.state !== 'unheard' && (old || read.loading))}
                  onPress={go}
                />
              )}
            </>
          }>
          <View style={styles.head}>
            <Text accessibilityRole="header" numberOfLines={large ? 2 : 3} style={styles.title}>{plan.merges?.title ?? plan.title}</Text>
            {plan.merges ? (
              <View accessible accessibilityLabel={`${plan.merges.from} into ${plan.merges.into}`} style={styles.branches}>
                <Text numberOfLines={1} ellipsizeMode="middle" style={[styles.branch, long ? styles.gives : styles.stays]}>{plan.merges.from}</Text>
                <Text numberOfLines={1} ellipsizeMode="middle" style={[styles.branch, long ? styles.stays : styles.gives]}>{` → ${plan.merges.into}`}</Text>
              </View>
            ) : null}
          </View>
          {plan.blocked ? (
            <Text accessibilityRole={unpicked ? 'text' : 'alert'} selectable style={[styles.body, unpicked ? styles.dim : { color: tones.bad }]}>{plan.blocked}</Text>
          ) : null}
          {plan.waits ? (
            <View style={styles.step}>
              <SymbolView name="clock" size={17} tintColor={tones.warn} style={styles.symbol} />
              <Text selectable style={[styles.note, styles.grow, { color: tones.warn }]}>{plan.waits}</Text>
            </View>
          ) : null}
          {plan.notes.filter(weighs).map((s, n) => (
            <View key={n} style={styles.step}>
              <SymbolView name={symbols[s.tone]} size={17} tintColor={tones[s.tone]} style={styles.symbol} />
              <Text selectable style={[styles.note, styles.grow, { color: tones[s.tone] }]}>{s.says}</Text>
            </View>
          ))}
          {plan.ways.length ? (
            <Segments
              of={plan.ways.map((w) => ({ id: w.id, says: w.label }))}
              on={plan.ways.find((w) => w.on)?.id ?? null}
              off={sent}
              pick={(id) => {
                if (!plan.ways.some((w) => w.on && w.id === id)) pick(id);
              }}
            />
          ) : null}
          {plan.ticks.map((tick, n) => (
            <View key={n} style={styles.tick}>
              <Text style={[styles.note, styles.grow, tick.can ? { color: c.text } : null]}>{tick.label}</Text>
              <Switch accessibilityLabel={tick.label} disabled={sent || !tick.can} value={tick.on} onValueChange={() => pick(tick.id)} />
            </View>
          ))}
          {plan.blocked || !plan.steps.length ? null : (
            <>
              <Text accessibilityRole="header" style={styles.part}>Plan</Text>
              {plan.steps.map((s, n) => (
                <View key={n} style={styles.step}>
                  <Text style={[styles.body, styles.dim]}>{`${n + 1}.`}</Text>
                  <Text selectable style={[styles.body, styles.grow]}>{s}</Text>
                </View>
              ))}
            </>
          )}
          {plan.notes.filter((s) => !weighs(s)).map((s, n) => <Text key={n} selectable style={styles.note}>{s.says}</Text>)}
          {plan.blocked ? null : (
            <View>
              {plan.writes?.may_edit && plan.writes.optional ? (
                <View style={styles.why}>
                  <Text style={styles.label}>{plan.writes.label}</Text>
                  <TextInput
                    multiline
                    editable={!sent}
                    value={words ?? plan.writes.text}
                    onChangeText={setWords}
                    accessibilityLabel={plan.writes.label}
                    style={styles.input}
                  />
                </View>
              ) : plan.writes?.may_edit ? (
                <Opens says={plan.writes.label} value={writing ? '' : says?.trim() === '' ? 'Write a message first' : (words ?? plan.writes.text).trim()} way={writing ? 'Done' : 'Edit'} press={() => setWriting(!writing)}>
                  {writing ? (
                    <TextInput
                      multiline
                      scrollEnabled={false}
                      editable={!sent}
                      value={words ?? plan.writes.text}
                      onChangeText={setWords}
                      accessibilityLabel="Message to write"
                      style={styles.code}
                    />
                  ) : null}
                </Opens>
              ) : null}
              {plan.moves ? (
                <Opens
                  says={plan.moves.keys.length === 1 ? plan.moves.keys[0] : plan.moves.keys.length === 2 ? 'Both tasks' : `All ${plan.moves.keys.length} tasks`}
                  value={[plan.moves.keys.length > 1 ? plan.moves.keys.join(', ') : '', moveTo ? 'After the merge' : ''].filter(Boolean).join(' · ')}
                  way={`${moveTo ?? 'Leave unchanged'} ›`}
                  press={() => setMoving(!moving)}>
                  {moving ? (
                    <Choices
                      of={[{ id: '', says: 'Leave unchanged' }, ...plan.moves.to.map((to) => ({ id: to, says: to }))]}
                      on={moveTo ?? ''}
                      off={sent}
                      pick={(to) => {
                        setGoes(to || null);
                        setMoving(false);
                      }}
                    />
                  ) : null}
                </Opens>
              ) : null}
            </View>
          )}
          {plan.writes && !plan.writes.may_edit && !plan.blocked ? (
            <View style={styles.message}>
              <Text style={styles.label}>{plan.writes.label}</Text>
              <Text selectable style={styles.code}>{picturesNamed(plan.writes.text)}</Text>
            </View>
          ) : null}
        </Sheet>
      )}
    </>
  );
}

const TWO_LINES_OF_TEXT = 80;

const weighs = (n: NoteView): n is NoteView & { tone: 'bad' | 'warn' | 'good' } => n.tone === 'bad' || n.tone === 'warn' || n.tone === 'good';

function Opens({ says, value, way, press, children }: { says: string; value: string; way: string; press: () => void; children: ReactNode }) {
  const [whole, setWhole] = useState(false);
  const long = value.trim().split(/\n+/).length > 2 || value.length > TWO_LINES_OF_TEXT;
  return (
    <View style={styles.opens}>
      <Pressable accessibilityRole="button" accessibilityLabel={`${says}, ${[value, way].filter(Boolean).join(', ')}`} accessibilityState={{ expanded: !!children }} onPress={press} style={({ pressed }) => [styles.row, pressed && styles.pressed]}>
        <View style={styles.grow}>
          <Text style={styles.body}>{says}</Text>
          {value ? <Text numberOfLines={whole ? undefined : 2} style={styles.note}>{whole ? value : value.replace(/\n+/g, '\n')}</Text> : null}
        </View>
        <Text style={[styles.body, styles.way]}>{way}</Text>
      </Pressable>
      {long ? <View style={styles.more}><Word small label={whole ? 'Show less' : 'Show more'} onPress={() => setWhole(!whole)} /></View> : null}
      {children}
    </View>
  );
}

const styles = StyleSheet.create({
  title: { fontSize: 22, lineHeight: 28, fontWeight: '700', color: c.text },
  head: { gap: 4, marginBottom: 4 },
  branches: { flexDirection: 'row' },
  branch: { fontFamily: mono, fontSize: 13, lineHeight: 20, color: c.fine },
  gives: { flexShrink: 1 },
  stays: { flexShrink: 0, maxWidth: '50%' },
  part: { marginTop: 8, fontSize: 17, lineHeight: 22, fontWeight: '600', color: c.text },
  opens: { borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line },
  row: { flexDirection: 'row', alignItems: 'center', gap: 12, minHeight: 48, paddingVertical: 8 },
  more: { paddingBottom: 12, alignItems: 'flex-start' },
  way: { color: c.link, maxWidth: '50%', textAlign: 'right' },
  pressed: { opacity: 0.5 },
  body: { fontSize: 17, lineHeight: 24, color: c.text },
  dim: { color: c.text2, fontVariant: ['tabular-nums'] },
  grow: { flex: 1 },
  tick: { flexDirection: 'row', alignItems: 'center', gap: 12 },
  step: { flexDirection: 'row', gap: 8 },
  symbol: { marginTop: 2 },
  note: { fontSize: 15, lineHeight: 21, color: c.text2 },
  label: { fontSize: 13, lineHeight: 18, color: c.text2 },
  message: { marginTop: 6, gap: 6, padding: 14, borderRadius: 12, backgroundColor: c.fill },
  why: { gap: 6, marginTop: 6 },
  input: { minHeight: 72, padding: 12, borderRadius: 12, backgroundColor: c.fill, fontSize: 17, lineHeight: 24, color: c.text, textAlignVertical: 'top' },
  code: { paddingBottom: 12, fontFamily: mono, fontSize: 13, lineHeight: 19, color: c.text },
});
