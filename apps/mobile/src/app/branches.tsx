import { Button, Image, Section, SwipeActions } from '@/ui/controls';
import { tint } from '@expo/ui/swift-ui/modifiers';
import { useLocalSearchParams, useRouter } from 'expo-router';
import type { BranchesView, OpButton } from '@/api/types';
import { machine } from '@/api/machine';
import { useRead } from '@/api/read';
import { query } from '@/api/wire';
import { isGrave, symbolOf } from '@/lib/ops';
import { standing } from '@/lib/standing';
import { changeOf } from '@/lib/target';
import { ChangeRow } from '@/ui/ChangeRow';
import { useMineHold } from '@/ui/Hold';
import { Behind, Empty, Nothing, Page, Press, T } from '@/ui/native';
import { c, tones } from '@/ui/theme';

export default function Branches() {
  const { repo } = useLocalSearchParams<{ repo: string }>();
  const router = useRouter();
  const hold = useMineHold();
  const on = machine.useNow()?.name;
  const read = useRead<BranchesView>(`/v1/branches${query({ repo })}`);
  const plan = (branch: string, b: OpButton) => router.push({ pathname: '/confirm', params: { repo, branch, op: b.op } });
  if (!read.data) return <Empty of={read} what="the branches" shape="changes" />;
  const { rows, trunk } = read.data;
  const whole = [read.data.clean_up, read.data.undo].filter((b) => b !== null);
  if (!rows.length && !whole.length && !read.error) {
    return <Nothing title="No other branches" says="A branch without a pull request, or one that is finished, shows up here." symbol="arrow.triangle.branch" />;
  }
  return (
    <Page onRefresh={() => read.reload()}>
      <Behind of={read} />
      {rows.length ? (
        <Section>
          {rows.map((r) => (
            <SwipeActions key={r.branch}>
              <ChangeRow
                repo={repo}
                pr={r.pr}
                branch={r.branch}
                {...standing(r, on)}
                title={r.title || r.branch}
                keys={r.keys}
                approvals={r.approvals}
                comments={r.comments}
                when={r.updated}
                hold={hold.one(r)}
                onPress={() => router.push(changeOf(repo, r))}
              />
              {r.op ? (
                <SwipeActions.Actions edge="trailing" allowsFullSwipe={false}>
                  <Button label={r.op.label} onPress={() => plan(r.branch, r.op!)} modifiers={[tint(isGrave(r.op.op) ? c.grave : c.on)]} />
                </SwipeActions.Actions>
              ) : null}
            </SwipeActions>
          ))}
        </Section>
      ) : null}
      {whole.length ? (
        <Section>
          {whole.map((b) => (
            <Press key={b.op} onPress={() => plan(trunk, b)}>
              <Image systemName={symbolOf(b.op)} size={17} color={isGrave(b.op) ? tones.bad : tones.info} />
              <T color={isGrave(b.op) ? tones.bad : tones.info}>{b.label}</T>
            </Press>
          ))}
        </Section>
      ) : null}
    </Page>
  );
}
