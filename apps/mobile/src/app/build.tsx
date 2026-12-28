import { android } from '@/ui/device';
import { HStack, Image, ScrollView, Section } from '@/ui/controls';
import { Stack, useLocalSearchParams, useRouter } from '@/ui/navigation';
import { Alert } from 'react-native';
import type { BuildView, Change } from '@/api/types';
import { machine } from '@/api/machine';
import { useLive } from '@/api/live';
import { touched, useRead } from '@/api/read';
import { useWrite } from '@/api/write';
import { useAgo } from '@/lib/clock';
import { lasted } from '@/lib/names';
import { about, paramsOf, targetOf } from '@/lib/target';
import { openLink } from '@/ui/Markdown';
import { Behind, Empty, nearTop, Page, Row, Stacked, T } from '@/ui/native';
import { c, runs, tones } from '@/ui/theme';

export default function Build() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const router = useRouter();
  const canAct = machine.useNow()?.canAct ?? false;
  const path = about('build', target, { build: p.build });
  const read = useRead<BuildView>(path);
  const change = useRead<Change>(about('change', target));
  const row = change.data?.builds.find((b) => b.key === p.build);
  const age = useAgo(row?.updated ?? '');
  const { now, run } = useWrite('/v1/build/rerun');
  const v = read.data;
  useLive(v?.steps.some((s) => s.state === 'running') ?? false, read.reload);

  const rerun = async () => {
    const said = await run({ repo: target.repo, pr: Number(target.pr), build: p.build });
    if (said) touched([path, about('change', target)]);
  };
  const says = now.state === 'refused' || now.state === 'unheard' || now.state === 'unsure' ? now.says : null;

  return (
    <>
      <Stack.Screen options={{ title: p.name ?? v?.name ?? 'Build', headerTransparent: !android }} />
      <Stack.Toolbar placement="right">
        {row?.url ? <Stack.Toolbar.Button icon="safari" accessibilityLabel="Open in browser" onPress={() => openLink(row.url!)} /> : null}
      </Stack.Toolbar>
      {canAct && row?.can_rerun && target.pr ? (
        <Stack.Toolbar>
          <Stack.Toolbar.Spacer />
          <Stack.Toolbar.Button
            disabled={now.state === 'sending'}
            onPress={() => Alert.alert('Run it again?', `${row.name} starts over on the same commit.`, [{ text: 'Cancel', style: 'cancel' }, { text: 'Run again', onPress: rerun }])}>
            {now.state === 'sending' ? 'Starting…' : 'Run again'}
          </Stack.Toolbar.Button>
        </Stack.Toolbar>
      ) : null}
      {!v ? (
        <Empty of={read} what="the build" />
      ) : (
        <Page onRefresh={() => read.reload()}>
          <Behind of={read} />
          <Section modifiers={nearTop}>
            <HStack spacing={10}>
              <Image systemName={runs[v.state].symbol as any} size={20} color={tones[runs[v.state].tone]} />
              <Stacked>
                <T weight="semibold" color={tones[runs[v.state].tone]}>{runs[v.state].says}</T>
                {row ? <T as="footnote" color={c.text2} lines={3}>{[row.description, age].filter(Boolean).join(' · ')}</T> : null}
              </Stacked>
            </HStack>
          </Section>
          {says ? <Section><T as="subheadline" color={tones.bad}>{says}</T></Section> : null}
          {v.note ? <Section><T as="subheadline" color={c.text2}>{v.note}</T></Section> : null}
          {v.tests.length ? (
            <Section title="Failed tests">
              {v.tests.map((t, n) => (
                <Stacked key={n} gap={4}>
                  <T as="subheadline" weight="medium" select>{t.name}</T>
                  {t.message ? <ScrollView axes="horizontal"><T as="footnote" mono lines={12} select>{t.message}</T></ScrollView> : null}
                </Stacked>
              ))}
            </Section>
          ) : null}
          {v.steps.length ? (
            <Section title="Steps">
              {v.steps.map((s) => (
                <Row key={s.id} onPress={() => router.push({ pathname: '/log', params: { ...paramsOf(target), build: p.build, step: s.id, name: s.name, ...(s.state === 'running' ? { live: '1' } : {}) } })}>
                  <Image systemName={runs[s.state].symbol as any} size={17} color={tones[runs[s.state].tone]} />
                  <Stacked>
                    <T>{s.name}</T>
                    <T as="footnote" color={c.text2}>{[runs[s.state].says, lasted(s.seconds)].filter(Boolean).join(' · ')}</T>
                  </Stacked>
                </Row>
              ))}
            </Section>
          ) : null}
        </Page>
      )}
    </>
  );
}
