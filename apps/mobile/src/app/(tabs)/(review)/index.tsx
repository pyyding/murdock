import { Section } from '@/ui/controls';
import { useRouter } from 'expo-router';
import type { ReviewRow, Tone } from '@/api/types';
import { setPick, useHome } from '@/api/home';
import { pickName } from '@/lib/pick';
import { ChangeRow } from '@/ui/ChangeRow';
import { useReviewHold } from '@/ui/Hold';
import { Behind, Empty, Nothing, Page, T } from '@/ui/native';
import { Picker } from '@/ui/Picker';
import { StillReading, Unread } from '@/ui/Repos';
import { SettingsButton } from '@/ui/SettingsButton';
import { c } from '@/ui/theme';

export default function Review() {
  const home = useHome();
  const router = useRouter();
  const hold = useReviewHold();
  const rows = home.data?.review ?? [];
  const waiting = rows.filter((r) => r.waiting);
  const others = rows.filter((r) => !r.waiting);
  const whole = home.data && !home.error && !home.late && home.data.repos.every((r) => r.read && !r.problem);
  const quiet = whole && !rows.length;

  const row = (r: ReviewRow) => (
    <ChangeRow
      key={`${r.repo}#${r.pr}`}
      repo={r.repo}
      pr={r.pr}
      {...stands(r)}
      title={r.title}
      keys={r.keys}
      author={r.author}
      face={r.face}
      approvals={r.approvals}
      comments={r.comments}
      when={r.updated}
      hold={hold(r)}
      onPress={() => router.push({ pathname: '/change', params: { repo: r.repo, pr: r.pr } })}
    />
  );

  return (
    <>
      <Picker all={home.all} pick={home.pick} />
      <SettingsButton />
      {!home.data || (home.late && !rows.length) ? (
        <Empty of={home} what="reviews" shape="changes" />
      ) : quiet ? (
        <Nothing
          title={home.pick ? `Nothing to review in ${pickName(home.pick)}` : 'Nothing to review'}
          says={home.pick && home.all!.review.length ? `There ${home.all!.review.length === 1 ? 'is 1' : `are ${home.all!.review.length}`} in other repositories.` : 'When somebody opens a pull request it shows up here.'}
          symbol="eyes"
          way={home.pick ? { says: 'All repositories', go: () => setPick(null) } : undefined}
        />
      ) : (
        <Page onRefresh={() => home.reload(true)}>
          <Behind of={home} />
          <Unread home={home.data} />
          {waiting.length || whole ? (
            <Section title={waiting.length ? `Waiting for you · ${waiting.length}` : 'Waiting for you'}>
              {waiting.length ? waiting.map(row) : <T color={c.text2}>You’re caught up.</T>}
            </Section>
          ) : null}
          {others.length ? <Section title="Other pull requests">{others.map(row)}</Section> : null}
          <StillReading home={home.data} />
        </Page>
      )}
    </>
  );
}

const stands = (r: ReviewRow): { says: string; state: string; tone: Tone } | null =>
  r.verdict === 'approved' ? { says: 'You approved', state: 'approved', tone: 'good' }
    : r.verdict ? { says: 'You requested changes', state: 'asked', tone: 'warn' }
      : r.draft ? { says: 'Draft', state: 'draft', tone: 'quiet' }
        : null;
