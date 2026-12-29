import { Appearance, DynamicColorIOS, Platform, PlatformColor, type ColorValue } from 'react-native';
import type { RunState, Tone } from '@/api/types';

const darkMode = Appearance.getColorScheme() === 'dark';
const two = (light: string, dark: string): ColorValue =>
  Platform.OS === 'ios' ? DynamicColorIOS({ light, dark }) : darkMode ? dark : light;
const system = (ios: string, light: string, dark: string): ColorValue =>
  Platform.OS === 'ios' ? PlatformColor(ios) : darkMode ? dark : light;

export const c = {
  text: system('label', '#000', '#f5f5f5'),
  text2: system('secondaryLabel', '#555', '#c1c1c5'),
  // For small thin words, where the system's own grey is under 4.5 to 1.
  fine: two('#636369', '#A5A5AC'),
  text3: system('tertiaryLabel', '#888', '#a5a5ac'),
  line: system('separator', '#ccc', '#444448'),
  page: system('systemBackground', '#fff', '#121412'),
  grouped: system('systemGroupedBackground', '#f2f2f7', '#101110'),
  card: system('secondarySystemGroupedBackground', '#fff', '#202220'),
  fill: system('tertiarySystemFill', '#eee', '#343634'),
  bar: system('systemGray5', '#e5e5ea', '#414341'),
  badge: two('#6C6C70', '#8E8E93'),
  link: system('link', '#06c', '#91baff'),
  ink: two('#121412', '#F3F1EC'),
  onInk: two('#FFFFFF', '#121412'),
  addedRow: two('#E9F7EC', '#12261A'),
  removedRow: two('#FDECEA', '#2C1615'),
  addedWord: two('#B7E8C2', '#1F5231'),
  removedWord: two('#F9C6C0', '#66302A'),
  picked: two('#FFF1C9', '#3B3210'),
  go: '#1C7A3E',
  on: '#2563C9',
  grave: '#B83A24',
  onGo: '#FFFFFF',
  overCamera: '#FFFFFF',
  camera: '#000000',
  shade: '#000000A0',
  behindPage: '#FFFFFF',
} as const;

export const bars = {
  light: { primary: '#121412', background: '#FFFFFF' },
  dark: { primary: '#F3F1EC', background: '#000000' },
};

export const tones: Record<Tone, ColorValue> = {
  quiet: c.text2,
  info: two('#2563C9', '#7FB0FF'),
  good: two('#1C7A3E', '#5FD58A'),
  warn: two('#9A5B00', '#F2B45A'),
  bad: two('#C0341D', '#FF8B78'),
};

export const people = [tones.info, tones.good, tones.warn, tones.bad, two('#7A3FC0', '#C3A1F5'), two('#0F6E7C', '#7CCBD6')] as const;

export const token: Record<string, ColorValue> = {
  keyword: two('#A626A4', '#D895E8'),
  type: two('#8A5A00', '#E9C47A'),
  function: two('#2756C5', '#82AEFF'),
  property: two('#0F6E7C', '#7CCBD6'),
  string: two('#3B7A28', '#9FD089'),
  number: two('#A3460B', '#F0A36C'),
  constant: two('#A3460B', '#F0A36C'),
  comment: two('#6B7280', '#8F97A3'),
  operator: two('#4B5563', '#B4BBC6'),
  punctuation: two('#4B5563', '#B4BBC6'),
  tag: two('#B3372A', '#F28B7D'),
  attribute: two('#8A5A00', '#E9C47A'),
};

export const runs: Record<RunState, { symbol: string; tone: Tone; says: string }> = {
  passed: { symbol: 'checkmark.circle.fill', tone: 'good', says: 'Passed' },
  failed: { symbol: 'xmark.circle.fill', tone: 'bad', says: 'Failed' },
  running: { symbol: 'circle.dotted', tone: 'info', says: 'Running' },
  stopped: { symbol: 'minus.circle.fill', tone: 'quiet', says: 'Stopped' },
  unknown: { symbol: 'questionmark.circle', tone: 'quiet', says: 'Not known' },
};

export const stateSymbol: Record<string, string> = {
  approved: 'checkmark.circle', local: 'laptopcomputer', draft: 'pencil.circle', open: 'arrow.triangle.pull', review: 'eye',
  restack: 'arrow.triangle.2.circlepath', outdated: 'clock.arrow.circlepath', 'draft · outdated': 'clock.arrow.circlepath', unpushed: 'arrow.up.circle', conflict: 'exclamationmark.triangle',
  changed: 'arrow.down.circle', diverged: 'arrow.triangle.branch', merged: 'arrow.triangle.merge', declined: 'xmark.circle', asked: 'xmark.circle',
};

export const codeSize = { upright: 9, sideways: 9, least: 7, most: 18 } as const;

export const sans = Platform.select({ ios: 'System', default: 'sans-serif' });
export const mono = Platform.select({ ios: 'Menlo', default: 'monospace' });
