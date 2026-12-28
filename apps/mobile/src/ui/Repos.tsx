import { HStack, Image, Section } from '@/ui/controls';
import type { Home } from '@/api/types';
import { repoName, reposSay, since, unread } from '@/lib/names';
import { nearTop, Stacked, T } from './native';
import { c, tones } from './theme';

export function Unread({ home }: { home: Pick<Home, 'repos'> }) {
  const bad = unread(home.repos);
  if (!bad.length) return null;
  return (
    <Section modifiers={nearTop}>
      {bad.map((b) => (
        <HStack key={b.problem} spacing={10}>
          <Image systemName="exclamationmark.triangle" size={17} color={tones.warn} />
          <Stacked>
            <T as="subheadline" weight="medium">{`${reposSay(b.repos)} could not be read`}</T>
            <T as="footnote" color={c.text2}>{b.problem}</T>
            {b.read ? <T as="footnote" color={c.text2}>{`Last read ${since(Date.parse(b.read))}`}</T> : null}
            {b.repos.length > 2 ? <T as="footnote" color={c.text2}>{b.repos.map(repoName).join(', ')}</T> : null}
          </Stacked>
        </HStack>
      ))}
    </Section>
  );
}

export function StillReading({ home }: { home: Pick<Home, 'repos'> }) {
  const late = home.repos.filter((r) => r.late).map((r) => r.repo);
  if (!late.length) return null;
  return <Section><T as="footnote" color={c.text2}>{`Still reading ${reposSay(late)}…`}</T></Section>;
}
