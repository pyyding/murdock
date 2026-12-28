import { Button, ContentUnavailableView, Host, HStack, Image, List, refreshable, Section, Spacer, Text, VStack } from '@/ui/controls';
import {
  accessibilityAddTraits, accessibilityElement, buttonStyle, contentShape, disabled, font, foregroundStyle, lineLimit, listSectionMargins, listStyle,
  shapes, textSelection, tint,
} from '@expo/ui/swift-ui/modifiers';
import { useEffect, useState, type ReactNode } from 'react';
import { StyleSheet, View, type ColorValue } from 'react-native';
import type { Tone } from '@/api/types';
import type { Reading } from '@/api/read';
import { gone } from '@/api/read';
import { machine } from '@/api/machine';
import { since } from '@/lib/names';
import { Skeleton, type Shape } from './Skeleton';
import { c, tones } from './theme';

type Style = 'body' | 'headline' | 'subheadline' | 'footnote' | 'caption' | 'title2';

export function T({ children, as = 'body', weight, color, lines, mono, select }: {
  children: ReactNode; as?: Style; weight?: 'medium' | 'semibold' | 'bold'; color?: ColorValue;
  lines?: number; mono?: boolean; select?: boolean;
}) {
  return (
    <Text
      modifiers={[
        font({ textStyle: as, ...(weight ? { weight } : {}), ...(mono ? { design: 'monospaced' as const } : {}) }),
        ...(color ? [foregroundStyle(color as any)] : []),
        ...(lines ? [lineLimit(lines)] : []),
        ...(select ? [textSelection(true)] : []),
      ]}>
      {children}
    </Text>
  );
}

export function Parted({ lead, parts, as, color }: {
  lead: string; parts: { says: string; tone: Tone }[]; as?: Style; color?: ColorValue;
}) {
  return (
    // @expo/ui's text in parts keeps its old words and colours, so a change to either draws it anew.
    <T key={[lead, ...parts.map((p) => `${p.tone} ${p.says}`)].join('\n')} as={as} color={color}>
      {lead}
      {parts.map((p) => <Text key={p.says} modifiers={[foregroundStyle(tones[p.tone] as any)]}>{p.says}</Text>)}
    </T>
  );
}

export function Row({ children, end, onPress }: { children: ReactNode; end?: ReactNode; onPress?: () => void }) {
  const inside = (
    <HStack spacing={10} modifiers={[contentShape(shapes.rectangle()), ...(onPress ? [] : [accessibilityElement('combine')])]}>
      {children}
      <Spacer minLength={0} />
      {end}
      {onPress ? <Image systemName="chevron.right" size={13} color={c.text3} /> : null}
    </HStack>
  );
  return onPress ? <Button onPress={onPress} modifiers={[buttonStyle('plain')]}>{inside}</Button> : inside;
}

export function Press({ children, onPress, on, off }: { children: ReactNode; onPress: () => void; on?: boolean; off?: boolean }) {
  return (
    <Button onPress={onPress} modifiers={[buttonStyle('plain'), disabled(!!off), ...(on ? [accessibilityAddTraits(['isSelected'])] : [])]}>
      <HStack spacing={10} modifiers={[contentShape(shapes.rectangle())]}>
        {children}
        <Spacer minLength={0} />
      </HStack>
    </Button>
  );
}

export function Stacked({ children, gap = 3 }: { children: ReactNode; gap?: number }) {
  return <VStack alignment="leading" spacing={gap}>{children}</VStack>;
}

export function Page({ children, onRefresh }: { children: ReactNode; onRefresh?: () => Promise<void> }) {
  return (
    <Host style={styles.fill}>
      <List modifiers={[listStyle('insetGrouped'), ...(onRefresh ? [refreshable(onRefresh)] : [])]}>{children}</List>
    </Host>
  );
}

export function Behind({ of }: { of: Reading<unknown> & { reload: () => Promise<void> } }) {
  const [now, tick] = useState(() => Date.now());
  const { loading } = of;
  const [waits, setWaits] = useState(false);
  useEffect(() => {
    const t = setInterval(() => tick(Date.now()), 30_000);
    return () => clearInterval(t);
  }, []);
  useEffect(() => {
    const t = loading ? setTimeout(() => setWaits(true), 4_000) : undefined;
    return () => {
      clearTimeout(t);
      setWaits(false);
    };
  }, [loading]);
  const old = waits && now - (of.at ?? now) > 120_000;
  if (!of.data || (!of.error && !old)) return null;
  const name = machine.get()?.name ?? 'The computer';
  const unpaired = gone(of.error);
  const says = !of.error ? `Waiting for ${name}`
    : unpaired ? `${name} no longer knows this phone. Pair it again in Settings.`
      : of.error.name === 'Unreachable' ? `${name} offline` : of.error.message;
  return (
    <Section modifiers={nearTop}>
      <HStack spacing={10}>
        <Image systemName={!of.error ? 'clock' : unpaired ? 'lock.slash' : 'wifi.exclamationmark'} size={17} color={of.error ? tones.warn : c.text2} />
        <T as="subheadline" color={of.error ? tones.warn : c.text2}>{unpaired || of.at === null ? says : `${says} · Last read ${since(of.at, now)}`}</T>
        {of.error && !unpaired ? (
          <>
            <Spacer minLength={0} />
            <Button label="Retry" onPress={() => void of.reload()} modifiers={[buttonStyle('borderless'), tint(c.link), disabled(loading)]} />
          </>
        ) : null}
      </HStack>
    </Section>
  );
}

export function Empty({ of, what, shape = 'rows' }: { of: Reading<unknown> & { reload?: () => Promise<void> }; what: string; shape?: Shape }) {
  if (!of.error) return <Skeleton what={what} shape={shape} />;
  const name = machine.get()?.name ?? 'The computer';
  const away = of.error.name === 'Unreachable';
  return (
    <Host style={styles.fill}>
        <ContentUnavailableView
          title={gone(of.error) ? 'Not paired any more' : away ? `${name} is not answering` : `Could not read ${what}`}
          systemImage={away ? 'wifi.exclamationmark' : 'exclamationmark.triangle'}
          description={
            gone(of.error)
              ? `${name} no longer knows this phone. Pair it again in Settings.`
              : away
                ? 'Check that it is awake, that it is serving, and that Tailscale is on here.'
                : of.error.message
          }
          actions={of.reload && !gone(of.error) ? <Button label="Try again" onPress={() => of.reload?.()} modifiers={[buttonStyle('bordered')]} /> : undefined}
        />
    </Host>
  );
}

export function Nothing({ title, says, symbol, way }: { title: string; says: string; symbol: string; way?: { says: string; go: () => void } }) {
  return (
    <View style={styles.fill}>
      <Host style={styles.fill}>
        <ContentUnavailableView title={title} description={says} systemImage={symbol as any} actions={way ? <Button label={way.says} onPress={way.go} modifiers={[buttonStyle('bordered')]} /> : undefined} />
      </Host>
    </View>
  );
}

export const nearTop = [listSectionMargins({ length: 12, edges: 'top' })];
const styles = StyleSheet.create({ fill: { flex: 1 } });
