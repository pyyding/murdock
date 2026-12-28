import { Image, Section } from '@/ui/controls';
import { Stack, useRouter } from '@/ui/navigation';
import { useEffect, useState } from 'react';
import type { ChangeState, Found } from '@/api/types';
import { setPick, useHome } from '@/api/home';
import { useRead } from '@/api/read';
import { pickName } from '@/lib/pick';
import { query } from '@/api/wire';
import { ChangeRow } from '@/ui/ChangeRow';
import { foundHold } from '@/ui/Hold';
import { Behind, Empty, Nothing, Page, Press, T } from '@/ui/native';
import { Picker } from '@/ui/Picker';
import { StillReading, Unread } from '@/ui/Repos';
import { c } from '@/ui/theme';

const usual = [
  { says: 'Merged', q: 'is:merged', symbol: 'arrow.triangle.merge' },
  { says: 'My merged pull requests', q: 'is:merged author:@me', symbol: 'person' },
  { says: 'Asked of me', q: 'review-requested:@me', symbol: 'eyes' },
  { says: 'Drafts', q: 'is:draft', symbol: 'pencil' },
  { says: 'Declined', q: 'is:declined', symbol: 'xmark.circle' },
] as const;

const state: Record<ChangeState, { says: string; tone: 'good' | 'quiet' | 'info' }> = {
  open: { says: 'Open', tone: 'info' },
  merged: { says: 'Merged', tone: 'good' },
  declined: { says: 'Declined', tone: 'quiet' },
  local: { says: 'Local', tone: 'quiet' },
};

export default function Search() {
  const [text, setText] = useState('');
  const [q, setQ] = useState('');
  useEffect(() => {
    const t = setTimeout(() => setQ(text.trim()), 350);
    return () => clearTimeout(t);
  }, [text]);
  const [picked, pick] = useState<(typeof usual)[number] | null>(null);
  const whole = [picked?.q, q].filter(Boolean).join(' ');
  const home = useHome();
  const read = useRead<Found>(whole ? `/v1/find${query({ q: whole, ...home.pick })}` : null);
  const router = useRouter();
  return (
    <>
      <Picker all={home.all} pick={home.pick} />
      <Stack.SearchBar placeholder="Title, branch, number or link" onChangeText={(e) => setText(e.nativeEvent.text)} onCancelButtonPress={() => setText('')} />
      {picked ? (
        <Stack.Toolbar placement="right">
          <Stack.Toolbar.Button icon="xmark" accessibilityLabel={`Not only ${picked.says}`} onPress={() => pick(null)} />
        </Stack.Toolbar>
      ) : null}
      <Stack.Screen options={{ title: picked?.says ?? 'Search' }} />
      {!whole ? (
        <Page>
          <Section>
            {usual.map((u) => (
              <Press key={u.q} onPress={() => pick(u)}>
                <Image systemName={u.symbol} size={17} color={c.text2} />
                <T>{u.says}</T>
              </Press>
            ))}
          </Section>
        </Page>
      ) : !read.data ? (
        <Empty of={read} what="what was found" shape="changes" />
      ) : !read.data.rows.length && !read.data.repos.length ? (
        <Nothing title={home.pick ? `Nothing found in ${pickName(home.pick)}` : 'Nothing found'} way={home.pick ? { says: 'Look in all repositories', go: () => setPick(null) } : undefined} says="Try part of a title, a branch name or #12." symbol="magnifyingglass" />
      ) : (
        <Page onRefresh={() => read.reload()}>
          <Behind of={read} />
          <Unread home={read.data} />
          <Section title={picked?.says}>
            {read.data.rows.map((r) => (
              <ChangeRow
                key={`${r.repo}#${r.pr}`}
                repo={r.repo}
                pr={r.pr}
                {...(r.draft ? { says: 'Draft', state: 'draft', tone: 'quiet' as const } : { ...state[r.state], state: r.state })}
                title={r.title}
                keys={[]}
                author={r.author}
                when={r.updated}
                hold={foundHold(r)}
                onPress={() => router.push({ pathname: '/change', params: { repo: r.repo, pr: r.pr } })}
              />
            ))}
          </Section>
          <StillReading home={read.data} />
        </Page>
      )}
    </>
  );
}
