import { android } from '@/ui/device';
import { Button, HStack, Image, List, RNHostView, Section, Spacer, SwipeActions, Text } from '@/ui/controls';
import { AnswerBar } from '@/ui/AnswerBar';
import type { Act } from '@/ui/Bar';
import { accessibilityLabel, accessibilityValue, buttonStyle, contentShape, frame, shapes } from '@expo/ui/swift-ui/modifiers';
import * as Clipboard from 'expo-clipboard';
import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { createContext, memo, useContext, useEffect, useMemo, useState } from 'react';
import { useWindowDimensions, View, type ColorValue } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { Home, Change as ChangeT, Edit, FileRow, KindRow, OpKind, Tone, Waiting as WaitingT, WaitingAct } from '@/api/types';
import { mayAnswer, useWithdraw } from '@/api/next';
import { useEditHere } from '@/api/edit';
import { machine } from '@/api/machine';
import { useRead } from '@/api/read';
import { useViewed } from '@/api/viewed';
import { useAgo } from '@/lib/clock';
import { shownKinds } from '@/lib/kinds';
import { blocks, cut, plain } from '@/lib/markdown';
import { capital, count, named, pathParts, placed } from '@/lib/names';
import { markReady, waiting } from '@/lib/ready';
import { related } from '@/lib/related';
import { isGo, isGrave, symbolOf } from '@/lib/ops';
import { before, readUpTo, visited } from '@/lib/seen';
import { about, changeOf, paramsOf, targetOf, type Target } from '@/lib/target';
import { isOpen, threadsSay } from '@/lib/threads';
import { RowFace } from '@/ui/Face';
import { links, Hold } from '@/ui/Hold';
import { FilesHead, useKinds } from '@/ui/Kinds';
import { Markdown, openLink } from '@/ui/Markdown';
import { Behind, Empty, nearTop, Page, Parted, Press, Row, Stacked, T } from '@/ui/native';
import { ShownOf } from '@/ui/Shown';
import { stackSymbol } from '@/ui/stackSymbol';
import { c, runs, tones } from '@/ui/theme';

// The router's parameters are a new object at every draw, and all below would be drawn again for it.
function useTarget(): Target {
  const { repo, commit, pr, branch } = targetOf(useLocalSearchParams());
  return useMemo(() => ({ repo, commit, pr, branch }), [repo, commit, pr, branch]);
}

export default function Change() {
  const target = useTarget();
  const read = useRead<ChangeT>(about('change', target));
  const ch = read.data;
  const key = about('change', target);
  const seen = readUpTo.useNow()[key] ?? null;
  const setSeen = (head: string | null) => {
    if (!head) return;
    readUpTo.set({ ...readUpTo.get(), [key]: head });
    before.set({ ...before.get(), [key]: head });
  };
  const [opened] = useState(() => Date.now());
  const fresh = (read.at ?? 0) > opened - 30_000;
  useEffect(() => {
    if (fresh && ch?.head && !readUpTo.get()[key]) readUpTo.set({ ...readUpTo.get(), [key]: ch.head });
  }, [fresh, ch?.head, key]);
  useEffect(() => {
    if (seen && ch && !ch.mine) visited(key, seen);
  }, [seen, ch, key]);
  const last = before.useNow()[key] ?? null;
  return (
    <>
      <Stack.Screen options={{ title: target.pr ? named(target.repo, target.pr) : (target.branch ?? target.commit?.slice(0, 7) ?? ''), headerTransparent: !android }} />
      {ch ? (
        <>
          <Page onRefresh={() => read.reload()}>
            <Behind of={read} />
            {seen !== null && ch.head !== seen && ch.state === 'open' ? <Newer ch={ch} seen={seen} read={() => setSeen(ch.head)} />
              : last !== null && ch.head !== last && ch.state === 'open' ? <Newer ch={ch} seen={last} /> : null}
            <Body ch={ch} target={target} />
          </Page>
          <Answer ch={ch} read={read} target={target} head={seen ?? ch.head ?? ''} />
        </>
      ) : (
        <Empty of={read} what="the change" shape="change" />
      )}
    </>
  );
}

// `read` is a new object each time the page asks, and this is drawn only for what came of it.
const Body = memo(function Body({ ch, target }: { ch: ChangeT; target: Target }) {
  const router = useRouter();
  const to = (pathname: any, more: Record<string, string> = {}) =>
    router.push({ pathname, params: { ...paramsOf(target), ...more } });
  const key = about('change', target);
  const many = ch.kinds.length > 1;
  const kinds = shownKinds(ch.kinds, useKinds(key));
  const { busy, press } = useEditHere(target);
  const artifacts = ch.artifacts.length + ch.kept_files.length;
  const some = kinds.length < ch.kinds.length;
  const sum = (of: { added: number; removed: number }[]) => {
    const [added, removed] = [of.reduce((n, k) => n + k.added, 0), of.reduce((n, k) => n + k.removed, 0)];
    return [added && `+${added}`, removed && `−${removed}`].filter(Boolean).join(' ');
  };
  const heading = (k: KindRow) => [k.kind, count(k.files, 'file'), sum([k])].filter(Boolean).join(' · ');
  const seen = ch.files.filter((f) => f.viewed).length;
  const shown = kinds.reduce((n, k) => n + k.files, 0);
  const files = [some ? `${kinds.map((k) => k.kind).join(', ')} · ${shown} of ${count(ch.files.length, 'file')}` : `Files · ${ch.files.length}`, ch.files.length > 1 ? sum(kinds) : null, seen ? `${seen} viewed` : null].filter(Boolean).join(' · ');

  return (
    <>
      <Section modifiers={nearTop}>
        <Stacked gap={4}>
          <T as="title2" weight="bold" select>{ch.title}</T>
          <Meta ch={ch} />
          <T as="footnote" color={c.fine} mono lines={2}>{ch.commit?.slice(0, 12) ?? (ch.destination ? `${ch.branch} → ${ch.destination}` : ch.branch)}</T>
          {ch.verdict ? (
            <T as="subheadline" weight="medium" color={ch.verdict === 'approved' ? tones.good : tones.warn}>{ch.verdict === 'approved' ? 'You approved ✓' : 'You requested changes'}</T>
          ) : null}
        </Stacked>
        <InStack ch={ch} />
        <Why ch={ch} target={target} />
        <Said ch={ch} open={() => to('/about')} write={() => to('/write')} />
        <Builds of={ch.builds} open={(b) => to('/build', { build: b.key, name: b.name })} />
        {ch.gates.map((g) => (
          <Row key={g.says}>
            <Image systemName={g.tone === 'warn' ? 'clock' : 'xmark.circle'} size={17} color={tones[g.tone]} />
            <T as="subheadline">{g.says}</T>
          </Row>
        ))}
      </Section>

      {ch.words ? <Waiting words={ch.words} press={press} busy={busy} /> : null}

      {ch.waits ? (
        <Section title="Merge not known yet">
          <Row>
            <Image systemName="clock" size={17} color={tones.warn} />
            <T as="subheadline">{ch.waits}</T>
          </Row>
        </Section>
      ) : null}

      {ch.auto_merge ? (
        <Section title="Auto-merge is on">
          <Stacked gap={4}>
            <T as="subheadline">The host will merge this when all checks pass.</T>
            <T as="footnote" color={c.text2}>New commits cancel auto-merge.</T>
          </Stacked>
          {ch.cancel_auto_merge && ch.pr ? (
            <Button label={ch.cancel_auto_merge.label} onPress={() => router.push({
              pathname: '/confirm', params: { repo: ch.repo, branch: ch.branch, pr: ch.pr!, op: ch.cancel_auto_merge!.op },
            })} />
          ) : null}
        </Section>
      ) : null}

      {artifacts || ch.artifacts_unread ? (
        <Section title={artifacts ? `Artifacts · ${artifacts}` : 'Artifacts'}>
          {ch.artifacts_unread ? <T as="subheadline" color={c.text2}>{`They could not be read: ${ch.artifacts_unread}`}</T> : null}
          {ch.artifacts.map((a) => (
            <Row key={a.key} onPress={() => to('/artifact', { key: a.key, name: a.name })} end={<T as="footnote" color={c.text2}>{a.kind}</T>}>
              <Image systemName="doc.text" size={17} color={c.text2} />
              <Stacked>
                <T>{a.name}</T>
                <T as="footnote" color={c.text2}>{[a.author, a.at ? `at ${a.at}` : null].filter(Boolean).join(' · ')}</T>
                {a.stale ? <T as="footnote" color={tones.warn}>Possibly out of date</T> : null}
              </Stacked>
            </Row>
          ))}
          {ch.kept_files.length ? (
            <Row onPress={() => to('/artifacts')} end={<T as="footnote" color={c.text2}>{ch.kept_files.length}</T>}>
              <Image systemName="photo.on.rectangle" size={17} color={c.text2} />
              <Stacked>
                <T>Kept on your computer</T>
                <T as="footnote" color={c.text2} lines={2}>{ch.kept_files.map((a) => a.title).join(', ')}</T>
              </Stacked>
            </Row>
          ) : null}
        </Section>
      ) : null}

      {kinds.map((k, n) => (
        <Section
          key={k.kind}
          header={
            <Stacked gap={8}>
              {n ? null : <FilesHead says={files} of={ch} change={key} />}
              {many && !(some && kinds.length === 1) ? <Text>{heading(k)}</Text> : null}
            </Stacked>
          }>
          <Files of={ch} kind={k.kind} target={target} />
        </Section>
      ))}

      {ch.reviewers.length || (ch.can.edit && ch.pr) ? (
        <Section title={ch.reviewers.length ? `Reviewers · ${ch.reviewers.length}` : 'Reviewers'}>
          {ch.reviewers.map((r) => (
            <SwipeActions key={r.name}><Row
              end={r.verdict ? (
                <T as="subheadline" color={r.verdict === 'approved' ? tones.good : tones.warn}>{r.verdict === 'approved' ? '✓ Approved' : 'Requested changes'}</T>
              ) : r.unasked ? <T as="subheadline" color={c.text3}>{!ch.pr ? 'Asked on push' : ch.draft ? 'Asked once it’s ready' : 'Not asked yet'}</T>
                : ch.state === 'open' ? <T as="subheadline" color={c.text2}>Awaiting review</T>
                : undefined}>
              <RowFace name={r.name} url={r.face} />
              <T color={r.unasked || (ch.draft && !r.verdict) ? c.text3 : undefined}>{r.is_me ? 'You' : r.name}</T>
            </Row>
              {ch.can.ask_again && r.id && r.verdict ? (
                <SwipeActions.Actions>
                  <Button label="Ask again" onPress={() => press({ type: 'ask_again', who: r.id! })} />
                </SwipeActions.Actions>
              ) : null}
            </SwipeActions>
          ))}
          {ch.can.edit && ch.pr ? (
            <Press onPress={() => to('/people')}>
              <Image systemName="person.badge.plus" size={17} color={tones.info} />
              <T color={tones.info}>{ch.reviewers.length ? 'Change reviewers' : 'Ask for review'}</T>
            </Press>
          ) : null}
        </Section>
      ) : null}

      {ch.tasks.length ? (
        <Section title="Tasks">
          {ch.tasks.map((t) => (
            <Row key={t.key} onPress={() => (ch.can.move_tasks && t.status ? to('/task', { key: t.key }) : openLink(t.url))}>
              <Stacked>
                <T as="subheadline" lines={2}>{t.summary || t.key}</T>
                <T as="footnote" color={c.text2}>{`${t.key} · ${t.status}`}</T>
              </Stacked>
            </Row>
          ))}
        </Section>
      ) : null}

      <Elsewhere ch={ch} />

      {ch.can.browse ? (
        <Section>
          <Row onPress={() => to('/tree')}>
            <Image systemName="folder" size={17} color={c.text2} />
            <T>All files</T>
          </Row>
        </Section>
      ) : null}

      {ch.commit ? null : <Section title={count(ch.commits.length, 'commit')}>
        {ch.commits.map((k) => (
          <Hold key={k.sha} items={[[{ says: 'Copy commit hash', symbol: 'doc.on.doc', go: () => void Clipboard.setStringAsync(k.sha) }]]}><Row onPress={() => router.push({ pathname: '/change', params: { repo: ch.repo, commit: k.sha } })}><Stacked>
            <T as="subheadline">{k.subject}</T>
            <Dated lead={`${k.sha} · ${k.author}`} at={k.date} unpushed={k.unpushed} />
          </Stacked></Row></Hold>
        ))}
      </Section>}
    </>
  );
});

function Elsewhere({ ch }: { ch: ChangeT }) {
  const router = useRouter();
  const on = machine.useNow()?.name;
  const elsewhere = related(useRead<Home>(ch.keys.length ? '/v1/home' : null).data, ch);
  if (!elsewhere.length) return null;
  return (
    <Section title="Same task elsewhere">
      {elsewhere.map((r) => (
        <Row key={`${r.repo} ${r.branch}`} onPress={() => router.push(changeOf(r.repo, r))}>
          <Stacked>
            <T as="subheadline" lines={2}>{r.title || r.branch}</T>
            <T as="footnote" color={c.text2}>{`${named(r.repo, r.pr)} · ${'author' in r ? r.author : placed(r.says, on)}`}</T>
          </Stacked>
        </Row>
      ))}
    </Section>
  );
}

function Builds({ of, open }: { of: ChangeT['builds']; open: (b: ChangeT['builds'][number]) => void }) {
  const [all, setAll] = useState(false);
  const passed = of.filter((b) => b.state === 'passed');
  const rest = of.filter((b) => b.state !== 'passed');
  const row = (b: ChangeT['builds'][number], says: string) => (
    <Row key={b.key} onPress={() => open(b)}>
      <Image systemName={runs[b.state].symbol as any} size={17} color={tones[runs[b.state].tone]} />
      <T lines={2} color={b.state === 'failed' ? tones.bad : undefined}>{says}</T>
    </Row>
  );
  const says = rest.length ? `${passed.length} passed` : `${count(passed.length, 'build')} passed`;
  return (
    <>
      {rest.map((b) => row(b, `${b.name} · ${runs[b.state].says}`))}
      {passed.length === 1 ? row(passed[0], says) : passed.length ? (
        <>
          <Opens says={says} symbol={runs.passed.symbol} color={tones.good} on={all} press={() => setAll(!all)} />
          {all ? passed.map((b) => row(b, b.name)) : null}
        </>
      ) : null}
    </>
  );
}

function Opens({ says, symbol, color, on, press }: { says: string; symbol: string; color: ColorValue; on: boolean; press: () => void }) {
  return (
    <Button onPress={press} modifiers={[buttonStyle('plain'), accessibilityLabel(says), accessibilityValue(on ? 'Expanded' : 'Collapsed')]}>
      <HStack spacing={10} modifiers={[contentShape(shapes.rectangle())]}>
        <Image systemName={symbol as any} size={17} color={color} />
        <T>{says}</T>
        <Spacer minLength={0} />
        <Image systemName={on ? 'chevron.up' : 'chevron.down'} size={13} color={c.text3} />
      </HStack>
    </Button>
  );
}

function InStack({ ch }: { ch: ChangeT }) {
  const router = useRouter();
  const on = machine.useNow()?.name;
  const [open, setOpen] = useState(false);
  if (ch.stack.length < 2) return null;
  const one = ch.stack.every((s) => s.pr !== null) ? 'PR' : 'branch';
  return (
    <>
      <Opens says={`Stack · ${count(ch.stack.length, one, one === 'PR' ? 'PRs' : 'branches')}`} symbol={stackSymbol.stack} color={c.text2} on={open} press={() => setOpen(!open)} />
      {open ? ch.stack.map((s) => (
        <Row
          key={s.branch}
          onPress={s.here ? undefined : () => router.push(changeOf(ch.repo, s))}>
          <Stacked>
            <T as="subheadline" weight={s.here ? 'semibold' : undefined} lines={2}>{s.title || s.branch}</T>
            <T as="footnote" color={tones[s.tone]}>{[s.pr ? `#${s.pr}` : null, capital(placed(s.says, on)), s.here ? 'You are here' : null].filter(Boolean).join(' · ')}</T>
          </Stacked>
        </Row>
      )) : null}
    </>
  );
}

const SIDES = 80;

function Why({ ch, target }: { ch: ChangeT; target: Target }) {
  const [all, setAll] = useState(false);
  const { width } = useWindowDimensions();
  const { left, right } = useSafeAreaInsets();
  if (!blocks(ch.description).length) return null;
  const why = plain(ch.description);
  const more = cut(ch.description);
  return (
    <Stacked gap={more ? 0 : 8}>
      {all ? (
        <RNHostView matchContents>
          <View style={{ width: width - left - right - SIDES }}>
            <ShownOf target={target} pictures={ch.pictures}><Markdown small>{ch.description}</Markdown></ShownOf>
          </View>
        </RNHostView>
      ) : why ? <T as="subheadline" lines={more ? 4 : undefined} select>{why}</T> : null}
      {more ? (
        <Button onPress={() => setAll(!all)} modifiers={[buttonStyle('borderless')]}>
          <HStack modifiers={[frame({ minHeight: 44, alignment: 'leading' }), contentShape(shapes.rectangle())]}>
            <T as="subheadline" color={c.link}>{all ? 'Show less' : why ? 'Show more' : 'Show description'}</T>
          </HStack>
        </Button>
      ) : null}
    </Stacked>
  );
}

function Waiting({ words, press, busy }: { words: WaitingT; press: (edit: Edit) => unknown; busy: boolean }) {
  const canAct = machine.useNow()?.canAct ?? false;
  const [both, setBoth] = useState(false);
  const pick = words.changed && words.open;
  const act = (a: WaitingAct) => () => { if (!busy) void press({ type: 'waiting', act: a, texts: words.texts }); };
  return (
    <Section title={pick ? 'Two texts' : 'Not sent yet'}>
      <T as="subheadline">{words.says}</T>
      {both ? words.texts.map((t) => (
        <Stacked key={t.what} gap={4}>
          <T as="footnote" color={c.text2}>{`Reviewers see this ${t.what}:`}</T>
          <T as="subheadline" select>{t.host || 'Nothing'}</T>
          <T as="footnote" color={c.text2}>Yours:</T>
          <T as="subheadline" select>{t.mine}</T>
        </Stacked>
      )) : null}
      <Button label={both ? 'Hide' : pick ? 'Compare' : 'See what reviewers see'} onPress={() => setBoth(!both)} />
      {!canAct ? null : pick ? <Button label="Use mine" onPress={act('use_mine')} /> : words.open ? <Button label="Send now" onPress={act('send')} /> : null}
      {canAct ? <Button label={pick ? 'Keep theirs' : 'Discard'} onPress={act('discard')} /> : null}
    </Section>
  );
}

function Said({ ch, open, write }: { ch: ChangeT; open: () => void; write: () => void }) {
  const canAct = machine.useNow()?.canAct ?? false;
  if (ch.commit || !ch.pr) return null;
  const said = threadsSay(ch);
  if (!said) return canAct && ch.can.comment ? <Press onPress={write}><T color={c.text2}>Write a comment…</T></Press> : null;
  return (
    <Row onPress={open} end={<T color={said.waits ? tones.info : c.text2}>{said.says}</T>}>
      <T weight="medium">Threads</T>
    </Row>
  );
}

function Newer({ ch, seen, read }: { ch: ChangeT; seen: string; read?: () => void }) {
  const router = useRouter();
  const n = ch.commits.findIndex((k) => seen.startsWith(k.sha));
  const canAct = machine.useNow()?.canAct ?? false;
  const merges = canAct && [ch.op, ...ch.more].some((b) => b?.op === 'merge');
  const waits = mayAnswer(ch, canAct) ? 'An answer' : merges ? 'A merge' : null;
  const since = read ? 'since you began reading' : 'since your last visit';
  return (
    <Section modifiers={nearTop}>
      <HStack spacing={10}>
        <Image systemName="arrow.clockwise" size={17} color={tones.warn} />
        <Stacked>
          <T as="subheadline" weight="medium">{n > 0 ? `${count(n, 'new commit')} ${since}` : `Commits rewritten ${since}`}</T>
          {read && waits ? <T as="footnote" color={c.fine}>{`${waits} waits until you have read what changed.`}</T> : null}
        </Stacked>
      </HStack>
      {ch.commits.slice(0, Math.max(n, 0)).map((k) => (
        <Row key={k.sha} onPress={() => router.push({ pathname: '/change', params: { repo: ch.repo, commit: k.sha } })}>
          <Stacked>
            <T as="subheadline">{k.subject}</T>
            <Dated lead={k.author} at={k.date} />
          </Stacked>
        </Row>
      ))}
      {read ? <Press onPress={read}><T color={tones.info}>I have read it</T></Press> : null}
    </Section>
  );
}

function Dated({ lead, at, unpushed }: { lead: string; at: string; unpushed?: boolean }) {
  return <T as="footnote" color={unpushed ? tones.warn : c.text2}>{`${lead} · ${useAgo(at)}${unpushed ? ' · not pushed' : ''}`}</T>;
}

function Meta({ ch }: { ch: ChangeT }) {
  const on = machine.useNow()?.name;
  const stands: [string, Tone][] = [
    ...(ch.state === 'merged' ? [['Merged', 'good'] as [string, Tone]] : ch.state === 'declined' ? [['Declined', 'quiet'] as [string, Tone]] : []),
    ...(ch.draft && !ch.says?.startsWith('draft · ') ? [['Draft', 'quiet'] as [string, Tone]] : []),
    ...(ch.says && !['draft', 'open', ch.state].includes(ch.says) ? [[capital(placed(ch.says, on)), ch.tone] as [string, Tone]] : []),
  ];
  const who = [ch.mine ? null : ch.author, useAgo(ch.updated)].filter(Boolean).join(' · ');
  return <Parted as="subheadline" color={c.text2} lead={who} parts={stands.map(([says, tone], n) => ({ says: `${who || n ? ' · ' : ''}${says}`, tone }))} />;
}

// So many are drawn at once. Of more, only those near the screen are, and a row further away is an empty one of a file's usual height.
const AT_ONCE = 40;
const USUAL = 134 / 3;

type Drawn = { ch: ChangeT; of: Map<string, FileRow>; threads: Map<string, number>; target: Target; mark: ReturnType<typeof useViewed> };
const Shown = createContext<Drawn | null>(null);

function Files({ of: ch, kind, target }: { of: ChangeT; kind: string; target: Target }) {
  const { fontScale } = useWindowDimensions();
  const mark = useViewed(target, ch.rev);
  const files = ch.files.filter((f) => f.kind === kind);
  const threads = new Map<string, number>();
  for (const t of ch.threads) if (t.at && isOpen(t)) threads.set(t.at.path, (threads.get(t.at.path) ?? 0) + 1);
  const paths = useSplit(files.map((f) => f.path).join('\0'));
  return (
    <Shown value={{ ch, of: new Map(files.map((f) => [f.path, f])), threads, target, mark }}>
      {ch.files.length > AT_ONCE ? <List.ForEach data={paths} keyExtractor={itself} estimatedItemSize={USUAL * fontScale}>{fileAt}</List.ForEach>
        : paths.map((path) => <File key={path} path={path} />)}
    </Shown>
  );
}

// A new list drops the heights that were measured, so it stays the same one until a file comes or goes: a mark or a refresh moves nothing.
const useSplit = (paths: string) => useMemo(() => paths.split('\0'), [paths]);
const itself = (path: string) => path;
const fileAt = ({ item }: { item: string }) => <File path={item} />;

// A row further down is drawn by the one that left the top, so it may keep no state of its own.
function File({ path }: { path: string }) {
  const router = useRouter();
  const { ch, of, threads, target, mark } = useContext(Shown)!;
  const f = of.get(path);
  if (!f) return null;
  const turn = { says: f.viewed ? 'Not viewed' : 'Viewed', go: () => void mark(path, !f.viewed) };
  return (
    <SwipeActions>
      <Hold
        items={[[
          ...(ch.can.mark_viewed ? [{ ...turn, symbol: f.viewed ? 'circle' : 'checkmark.circle' }] : []),
          { says: 'Copy path', symbol: 'doc.on.doc', go: () => void Clipboard.setStringAsync(path) },
        ]]}>
        <FileFace f={f} here={threads.get(path) ?? 0} open={() => router.push({ pathname: '/file', params: { ...paramsOf(target), path } })} />
      </Hold>
      {ch.can.mark_viewed ? (
        <SwipeActions.Actions edge="leading">
          <Button label={turn.says} onPress={turn.go} />
        </SwipeActions.Actions>
      ) : null}
    </SwipeActions>
  );
}

function FileFace({ f, here, open }: { f: FileRow; here: number; open: () => void }) {
  const { name, folder } = pathParts(f.path);
  const status = f.status === 'renamed' ? `Renamed from ${pathParts(f.old_path ?? '').name}` : f.status === 'modified' ? '' : capital(f.status);
  return (
    <Row
      onPress={open}
      end={
        <HStack spacing={5}>
          {f.added ? <T as="footnote" mono color={tones.good}>{`+${f.added}`}</T> : null}
          {f.removed ? <T as="footnote" mono color={tones.bad}>{`−${f.removed}`}</T> : null}
        </HStack>
      }>
      {f.viewed ? <Image systemName="checkmark" size={13} color={c.text3} modifiers={[accessibilityLabel('Viewed')]} /> : null}
      <Stacked>
        <T as="subheadline" weight="medium" color={f.viewed ? c.text2 : undefined} lines={1}>{name}</T>
        {folder || status ? <T as="footnote" color={c.text2} lines={1}>{[folder, status].filter(Boolean).join(' · ')}</T> : null}
        {here ? <T as="footnote" color={tones.info}>{count(here, 'open thread')}</T> : null}
      </Stacked>
    </Row>
  );
}

function Answer({ ch, read, target, head }: { ch: ChangeT; read: ReturnType<typeof useRead<ChangeT>>; target: Target; head: string }) {
  const router = useRouter();
  const canAct = machine.useNow()?.canAct ?? false;
  const { busy, press } = useEditHere(target);
  const plan = (op: OpKind) => router.push({ pathname: '/confirm', params: { repo: ch.repo, branch: ch.branch, op, head, ...((op === 'merge' || op === 'decline') && ch.pr ? { pr: ch.pr } : {}) } });
  const rewrite = (field: string) => router.push({ pathname: '/edit', params: { ...paramsOf(target), field } });
  const waits = waiting(ch);
  const names = waits.map((r) => r.name).join(', ');
  const ready = () => markReady(ch, press);
  const withdraw = useWithdraw();
  const op = canAct && !mayAnswer(ch, canAct) ? ch.op : null;
  const mayAsk = (ch.draft || waits.length > 0) && op?.op !== 'ready';
  const merge = ch.more.find((b) => b.op === 'merge');
  const below = canAct ? ch.below : null;
  const own: Act[] = below ? [{ says: below.label, go: () => router.push(changeOf(ch.repo, below)), color: c.on }] : !op ? [] : [
    ...((op.op === 'sync' || op.op === 'ready') && merge ? [{ says: merge.label, go: () => plan('merge') }] : []),
    { says: op.label, go: op.op === 'ready' ? () => void ready() : () => plan(op.op), color: op.op === 'merge' && (ch.waits || ch.gates.length) ? undefined : isGo(op.op) ? c.go : isGrave(op.op) ? c.grave : c.on, busy: op.op === 'ready' && busy },
  ];
  return (
    <>
      <Stack.Toolbar placement="right">
        <Stack.Toolbar.Menu icon="ellipsis">
          {ch.verdict && mayAnswer(ch, canAct) ? (
            <Stack.Toolbar.MenuAction icon="arrow.uturn.backward" onPress={() => withdraw(target, ch.verdict!)}>
              {ch.verdict === 'approved' ? 'Withdraw approval' : 'Withdraw request'}
            </Stack.Toolbar.MenuAction>
          ) : null}
          {links(ch.url, ch.branch).map((i) => <Stack.Toolbar.MenuAction key={i.says} icon={i.symbol as any} onPress={i.go}>{i.says}</Stack.Toolbar.MenuAction>)}
          {ch.commit ? <Stack.Toolbar.MenuAction icon="doc.on.doc" onPress={() => Clipboard.setStringAsync(ch.commit!)}>Copy commit hash</Stack.Toolbar.MenuAction> : null}
          {ch.can.add_files ? <Stack.Toolbar.MenuAction icon="photo.badge.plus" onPress={() => router.push({ pathname: '/photo', params: paramsOf(target) })}>Add a photo</Stack.Toolbar.MenuAction> : null}
          {ch.undo ? (
            <Stack.Toolbar.MenuAction icon={symbolOf(ch.undo.op)} onPress={() => plan(ch.undo!.op)}>
              {ch.undo.label}
            </Stack.Toolbar.MenuAction>
          ) : null}
          {ch.more.length ? (
            <Stack.Toolbar.Menu inline>
              {ch.more.map((b) => (
                <Stack.Toolbar.MenuAction key={b.op} icon={symbolOf(b.op)} destructive={isGrave(b.op)} onPress={() => plan(b.op)}>
                  {b.label}
                </Stack.Toolbar.MenuAction>
              ))}
            </Stack.Toolbar.Menu>
          ) : null}
          {ch.can.words ? (
            <Stack.Toolbar.Menu inline>
              <Stack.Toolbar.MenuAction icon="textformat" onPress={() => rewrite('title')}>Edit title</Stack.Toolbar.MenuAction>
              <Stack.Toolbar.MenuAction icon="text.alignleft" onPress={() => rewrite('description')}>Edit description</Stack.Toolbar.MenuAction>
            </Stack.Toolbar.Menu>
          ) : null}
          {ch.can.edit && (ch.pr || mayAsk) ? (
            <Stack.Toolbar.Menu inline>
              {mayAsk ? (
                <Stack.Toolbar.MenuAction icon="eyes" onPress={ready}>
                  {!ch.draft ? `Ask ${names}` : waits.length ? `Ready, and ask ${names}` : 'Ready for review'}
                </Stack.Toolbar.MenuAction>
              ) : null}
              {ch.pr && !ch.draft ? (
                <Stack.Toolbar.MenuAction icon="pencil" onPress={() => press({ type: 'draft', on: true })}>Back to draft</Stack.Toolbar.MenuAction>
              ) : null}
              {ch.pr ? <Stack.Toolbar.MenuAction icon={symbolOf('decline')} destructive onPress={() => plan('decline')}>Decline</Stack.Toolbar.MenuAction> : null}
            </Stack.Toolbar.Menu>
          ) : null}
        </Stack.Toolbar.Menu>
      </Stack.Toolbar>
      <AnswerBar ch={ch} read={read} target={target} head={head} own={own} />
    </>
  );
}
