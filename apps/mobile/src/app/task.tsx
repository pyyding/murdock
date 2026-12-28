import { CloseButton } from '@/ui/CloseButton';
import { Image, Section } from '@/ui/controls';
import { Stack, useLocalSearchParams } from '@/ui/navigation';
import { useEdit } from '@/api/edit';
import { useRead } from '@/api/read';
import type { Change, Moves } from '@/api/types';
import { query } from '@/api/wire';
import { apart } from '@/lib/apart';
import { useLeave } from '@/lib/leave';
import { about, targetOf } from '@/lib/target';
import { openLink } from '@/ui/Markdown';
import { Empty, Page, Press, Row, T } from '@/ui/native';
import { Problem } from '@/ui/Problem';
import { tones } from '@/ui/theme';

function Task() {
  const p = useLocalSearchParams<Record<string, string>>();
  const target = targetOf(p);
  const { leave } = useLeave();
  const task = useRead<Change>(about('change', target)).data?.tasks.find((t) => t.key === p.key);
  const moves = useRead<Moves>(`/v1/moves${query({ repo: target.repo, key: p.key })}`);
  const { now, edit } = useEdit(target);
  const go = async (to: string) => {
    if (await edit({ type: 'task', task: p.key, to })) leave();
  };
  return (
    <>
      <Stack.Screen options={{ title: p.key }} />
      <CloseButton />
      {task ? (
        <Stack.Toolbar placement="right">
          <Stack.Toolbar.Button icon="safari" accessibilityLabel="Open in browser" onPress={() => openLink(task.url)} />
        </Stack.Toolbar>
      ) : null}
      <Problem now={now} pad />
      {!moves.data ? (
        <Empty of={moves} what="where it can go" />
      ) : (
        <Page>
          {task ? (
            <Section>
              <T>{task.summary || task.key}</T>
            </Section>
          ) : null}
          <Section title="Status">
            {task?.status ? (
              <Row>
                <Image systemName="checkmark" size={15} color={tones.good} />
                <T weight="semibold">{task.status}</T>
              </Row>
            ) : null}
            {moves.data.to.filter((s) => s !== task?.status).map((s) => (
              <Press key={s} off={now.state === 'sending' || now.state === 'done'} onPress={() => go(s)}>
                <Image systemName="arrow.right" size={15} color={tones.info} />
                <T>{`Move to ${s}`}</T>
              </Press>
            ))}
          </Section>
        </Page>
      )}
    </>
  );
}

export default apart(Task);
