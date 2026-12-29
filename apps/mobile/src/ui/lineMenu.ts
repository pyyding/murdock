import * as Clipboard from 'expo-clipboard';
import { router } from 'expo-router';
import { showOptions } from './device';
import type { LineView } from '@/api/types';
import { namesIn, textOf } from '@/lib/lines';
import { paramsOf, type Target } from '@/lib/target';

export function lineMenu({ target, path, line, browse, several }: { target: Target; path: string; line: LineView; browse: boolean; several?: () => void }) {
  const to = (pathname: '/look' | '/wrote', more: Record<string, string>) => router.push({ pathname, params: { ...paramsOf(target), path, ...more } });
  const all: [string, () => void][] = [
    ...(several ? [['Comment on several lines', several] as [string, () => void]] : []),
    ...(browse ? namesIn(line).map((name): [string, () => void] => [`Look up ${name}`, () => to('/look', line.new !== null ? { name, line: String(line.new) } : { name })]) : []),
    ...(browse ? [['Who wrote this line', () => to('/wrote', line.new !== null ? { line: String(line.new) } : { old: String(line.old) })] as [string, () => void]] : []),
    [line.cut ? 'Copy the part shown' : 'Copy line', () => void Clipboard.setStringAsync(textOf(line))],
  ];
  showOptions({ options: [...all.map(([says]) => says), 'Cancel'], cancelButtonIndex: all.length }, (n) => all[n]?.[1]());
}
