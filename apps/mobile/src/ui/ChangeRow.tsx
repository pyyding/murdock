import { Button, HStack, Image, Spacer, Text } from '@/ui/controls';
import {
  accessibilityElement, accessibilityHidden, accessibilityLabel, buttonStyle, contentShape, font, foregroundStyle, layoutPriority, lineLimit, shapes,
} from '@expo/ui/swift-ui/modifiers';
import type { ReactNode } from 'react';
import type { Tone } from '@/api/types';
import { count, named, parted } from '@/lib/names';
import { useAgo } from '@/lib/clock';
import { useLargeText } from '@/lib/large';
import { RowFace } from './Face';
import { Hold, type HoldItem } from './Hold';
import { Stacked, T } from './native';
import { stackSymbol } from './stackSymbol';
import { c, stateSymbol, tones } from './theme';

export function ChangeRow({ repo, pr, branch, says, state = '', tone = 'quiet', title, keys, author, face = null, asked, approvals, comments, size, when, hold = [], onPress }: {
  repo: string;
  pr: number | null;
  branch?: string;
  says?: string; state?: string; tone?: Tone;
  title: string; keys: string[];
  author?: string; face?: string | null; asked?: string; approvals?: number; comments?: number;
  size?: string;
  when: string;
  hold?: HoldItem[][];
  onPress: () => void;
}) {
  const large = useLargeText();
  const age = useAgo(when);
  const bare = pr === null;
  const asBranch = bare && title === branch;
  const last = author || approvals || comments || says;
  return (
    <Hold items={hold}><Button onPress={onPress} modifiers={[buttonStyle('plain')]}>
      <HStack modifiers={[contentShape(shapes.rectangle())]}>
        <Stacked gap={4}>
          <Beside large={large} spacing={10}>
            <T as="subheadline" color={c.text2} lines={large ? 2 : 1}>{bare && branch && !asBranch ? `${named(repo, pr)} · ${branch}` : named(repo, pr)}</T>
            {large ? null : <Spacer minLength={4} />}
            <HStack spacing={10} modifiers={[layoutPriority(1)]}>
              {size ? <Mark symbol={stackSymbol.stack} tone="quiet" says={`A stack of ${size}`}>{size}</Mark> : null}
              <T as="subheadline" color={c.text2} lines={1}>{age}</T>
            </HStack>
          </Beside>
          <HStack spacing={6} alignment="firstTextBaseline">
            {bare ? <Image systemName="arrow.triangle.branch" size={14} color={c.text2} modifiers={[accessibilityLabel('Branch')]} /> : null}
            <Text key={title} modifiers={[font({ textStyle: asBranch ? 'body' : 'headline', ...(asBranch ? { design: 'monospaced' as const } : {}) }), lineLimit(large ? 8 : 3)]}>
              {parted(title, keys).map((p, n) => (p.key ? <Text key={n} modifiers={[foregroundStyle(tones.info as any)]}>{p.t}</Text> : p.t))}
            </Text>
          </HStack>
          {asked ? <Mark symbol="xmark.circle" tone="bad" says={asked}>{asked}</Mark> : null}
          {last ? (
            <Beside large={large} spacing={12}>
              {author ? <HStack spacing={6}><RowFace name={author} url={face} size={20} /><T as="subheadline" color={c.text2} lines={1}>{author}</T></HStack> : null}
              {approvals || comments ? (
                <HStack spacing={12}>
                  {approvals ? <Mark symbol="checkmark.circle" tone="good" says={count(approvals, 'approval')}>{String(approvals)}</Mark> : null}
                  {comments ? <Mark symbol="bubble" tone="quiet" says={count(comments, 'comment')}>{String(comments)}</Mark> : null}
                </HStack>
              ) : null}
              {large || !says ? null : <Spacer minLength={4} />}
              {says ? (
                <HStack spacing={4} modifiers={[layoutPriority(1)]}>
                  <Image systemName={(stateSymbol[state] ?? 'circle') as any} size={13} color={tones[tone]} modifiers={[accessibilityHidden(true)]} />
                  <T as="subheadline" color={tones[tone]} lines={large ? 3 : 1}>{says}</T>
                </HStack>
              ) : null}
            </Beside>
          ) : null}
        </Stacked>
        <Spacer minLength={0} />
      </HStack>
    </Button></Hold>
  );
}

function Beside({ large, spacing, children }: { large: boolean; spacing: number; children: ReactNode }) {
  return large ? <Stacked gap={spacing}>{children}</Stacked> : <HStack spacing={spacing}>{children}</HStack>;
}

function Mark({ symbol, tone, says, children }: { symbol: 'xmark.circle' | 'checkmark.circle' | 'bubble' | typeof stackSymbol.stack; tone: Tone; says: string; children?: ReactNode }) {
  return (
    <HStack spacing={3} modifiers={[accessibilityElement('ignore'), accessibilityLabel(says)]}>
      <Image systemName={symbol} size={13} color={tones[tone]} />
      {children ? <T as="subheadline" color={tones[tone]} lines={1}>{children}</T> : null}
    </HStack>
  );
}
