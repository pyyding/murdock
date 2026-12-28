import { Button, Section, SwipeActions } from '@/ui/controls';
import { tint } from '@expo/ui/swift-ui/modifiers';
import { useRouter } from 'expo-router';
import { useState } from 'react';
import { machine } from '@/api/machine';
import { setPick, useHome } from '@/api/home';
import { repoName } from '@/lib/names';
import { prefs } from '@/lib/prefs';
import { accountName, accounts, pickName } from '@/lib/pick';
import { asRow, mineLists, type Stack as StackT } from '@/lib/stacks';
import { standing } from '@/lib/standing';
import { changeOf } from '@/lib/target';
import { ChangeRow } from '@/ui/ChangeRow';
import { useMineHold } from '@/ui/Hold';
import { Behind, Empty, Nothing, Page, Press, Row, T } from '@/ui/native';
import { Picker } from '@/ui/Picker';
import { StillReading, Unread } from '@/ui/Repos';
import { SettingsButton } from '@/ui/SettingsButton';
import { c, tones } from '@/ui/theme';

export default function Mine() {
  const home = useHome();
  const router = useRouter();
  const hold = useMineHold();
  const on = machine.useNow()?.name;
  const [all, setAll] = useState(false);
  const { branches } = prefs.useNow();
  const { offers, ready, moving } = mineLists(home.data?.mine ?? [], home.data?.offers ?? [], branches);

  const row = (g: StackT) => {
    const { next, size, asked, approvals, part, updated } = asRow(g);
    return (
      <SwipeActions key={`${g.repo}:${g.rows[0].branch}`}>
        <ChangeRow
          repo={next.repo}
          pr={next.pr}
          branch={next.branch}
          {...standing({ ...next, approvals, part }, on)}
          title={next.title || next.branch}
          keys={next.keys}
          asked={asked}
          approvals={approvals}
          comments={next.comments}
          size={size}
          when={updated}
          hold={hold.stack(g)}
          onPress={() => router.push(changeOf(next.repo, next))}
        />
        {next.op && home.data?.can_act && next.op.op !== 'merge' ? (
          <SwipeActions.Actions edge="trailing">
            <Button
              label={next.op.label}
              onPress={() => router.push({ pathname: '/confirm', params: { repo: next.repo, branch: next.branch, op: next.op!.op } })}
              modifiers={[tint(c.on)]}
            />
          </SwipeActions.Actions>
        ) : null}
      </SwipeActions>
    );
  };

  return (
    <>
      <Picker all={home.all} pick={home.pick} />
      <SettingsButton />
      {!home.data ? (
        <Empty of={home} what="your branches" shape="changes" />
      ) : !home.data.repos.length && !home.error ? (
        <Nothing title="No repositories" says="The repositories open on the computer show up here." symbol="arrow.triangle.branch" />
      ) : !branches && !ready.length && !moving.length && !home.error && !home.late && home.data.repos.every((r) => !r.problem) ? (
        <Nothing
          title={home.pick ? `Nothing in flight in ${pickName(home.pick)}` : 'Nothing in flight'}
          says="Your pull requests show up here."
          symbol="person"
          way={home.pick ? { says: 'All repositories', go: () => setPick(null) } : undefined}
        />
      ) : (
        <Page onRefresh={() => home.reload(true)}>
          <Behind of={home} />
          <Unread home={home.data} />
          {offers.length ? (
            <Section title="New work">
              {offers.slice(0, all ? undefined : 1).map((r) => row({ repo: r.repo, rows: [r] }))}
              {offers.length > 1 ? (
                <Press onPress={() => setAll(!all)}><T as="subheadline" color={tones.info}>{all ? 'Only the newest' : `${offers.length - 1} more`}</T></Press>
              ) : null}
            </Section>
          ) : null}
          {ready.length ? <Section title="Ready to merge">{ready.map(row)}</Section> : null}
          {moving.length ? <Section title="In flight">{moving.map(row)}</Section> : null}
          {branches ? <Section title="Other branches">
            {home.data.repos.map((r) => (
              <Row key={r.repo} end={accounts(home.data!.repos).length > 1 ? <T as="footnote" color={c.text2}>{accountName(r.connection ?? '')}</T> : undefined} onPress={() => router.push({ pathname: '/branches', params: { repo: r.repo } })}>
                <T>{repoName(r.repo)}</T>
              </Row>
            ))}
          </Section> : null}
          <StillReading home={home.data} />
        </Page>
      )}
    </>
  );
}
