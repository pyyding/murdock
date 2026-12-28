import { CloseButton } from '@/ui/CloseButton';
import { Image, Section } from '@/ui/controls';
import { Stack, useLocalSearchParams } from '@/ui/navigation';
import { useState } from 'react';
import { useEdit } from '@/api/edit';
import { useRead } from '@/api/read';
import type { Change, MemberRow } from '@/api/types';
import { query } from '@/api/wire';
import { apart } from '@/lib/apart';
import { useLeave } from '@/lib/leave';
import { about, targetOf } from '@/lib/target';
import { felt } from '@/ui/felt';
import { Empty, Page, Press, T } from '@/ui/native';
import { RowFace } from '@/ui/Face';
import { Problem } from '@/ui/Problem';
import { c } from '@/ui/theme';

function People() {
  const target = targetOf(useLocalSearchParams());
  const { leave } = useLeave();
  const change = useRead<Change>(about('change', target));
  const members = useRead<MemberRow[]>(`/v1/members${query({ repo: target.repo })}`);
  const { now, edit } = useEdit(target);
  const [find, setFind] = useState('');
  const [turned, setTurned] = useState<Record<string, boolean>>({});

  if (!change.data || !members.data) return <Empty of={change.data ? members : change} what="who is here" />;
  const asked = new Set(change.data.reviewers.flatMap((r) => r.id ?? []));
  const is = (id: string) => turned[id] ?? asked.has(id);
  const add = Object.keys(turned).filter((id) => turned[id] && !asked.has(id));
  const remove = Object.keys(turned).filter((id) => !turned[id] && asked.has(id));
  const answered = new Set(change.data.reviewers.filter((r) => r.verdict).map((r) => r.id));
  const gone = change.data.reviewers.flatMap((r) => (r.id && !members.data!.some((m) => m.id === r.id) ? [{ id: r.id, name: r.name, face: r.face }] : []));
  const fits = [...members.data, ...gone].filter((m) => m.name.toLowerCase().includes(find.trim().toLowerCase()) && m.name !== change.data!.author);
  const first = [...fits].sort((a, b) => Number(asked.has(b.id)) - Number(asked.has(a.id)) || a.name.localeCompare(b.name));

  const save = async () => {
    const said = await edit({ type: 'reviewers', add, remove });
    felt(!!said);
    if (said) leave();
  };
  return (
    <>
      <Stack.SearchBar placeholder="Name" hideWhenScrolling={false} onChangeText={(e) => setFind(e.nativeEvent.text)} />
      <CloseButton />
      <Stack.Toolbar placement="right">
        <Stack.Toolbar.Button
          variant="prominent"
          tintColor={c.ink}
          disabled={now.state === 'sending' || now.state === 'done' || (!add.length && !remove.length)}
          onPress={save}>
          {now.state === 'unheard' ? 'Try again' : 'Save'}
        </Stack.Toolbar.Button>
      </Stack.Toolbar>
      <Problem now={now} pad />
      <Page>
        <Section>
          {first.map((m) => (
            <Press key={m.id} on={is(m.id)} onPress={() => setTurned({ ...turned, [m.id]: !is(m.id) })}>
              <Image systemName={is(m.id) ? 'checkmark.circle.fill' : 'circle'} size={20} color={is(m.id) ? c.link : c.text3} />
              <RowFace name={m.name} url={m.face} />
              <T>{m.name}</T>
              {answered.has(m.id) ? <T as="footnote" color={c.text2}>Answered</T> : null}
            </Press>
          ))}
          {first.length ? null : <T color={c.text2}>Nobody by that name</T>}
        </Section>
      </Page>
    </>
  );
}

export default apart(People);
