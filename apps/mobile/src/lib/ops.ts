import type { OpKind } from '@/api/types';
import { stackSymbol } from '@/ui/stackSymbol';

const drawn = {
  push: { symbol: 'arrow.up' },
  restack: { symbol: 'arrow.trianglehead.2.clockwise.rotate.90' },
  sync: { symbol: 'arrow.trianglehead.2.clockwise.rotate.90' },
  pull: { symbol: 'arrow.down' },
  cancel_auto_merge: { symbol: 'clock.badge.xmark' },
  merge: { symbol: 'arrow.triangle.merge' },
  undo: { symbol: 'arrow.uturn.backward' },
  open: { symbol: 'plus' },
  retarget: { symbol: 'arrow.triangle.branch' },
  push_draft: { symbol: 'pencil' },
  push_stack: { symbol: stackSymbol.push },
  push_over: { symbol: 'exclamationmark.arrow.trianglehead.2.clockwise.rotate.90', grave: true },
  push_trunk: { symbol: 'arrow.up' },
  fold: { symbol: 'arrow.triangle.merge' },
  land: { symbol: 'arrow.triangle.merge' },
  delete: { symbol: 'trash', grave: true },
  untrack: { symbol: 'minus.circle' },
  open_on_host: { symbol: 'arrow.up' },
  hide: { symbol: 'eye.slash' },
  ready: { symbol: 'eyes' },
  clean_up: { symbol: 'trash', grave: true },
} as const satisfies Record<OpKind, { symbol: string; grave?: true }>;

export const symbolOf = (op: OpKind) => drawn[op].symbol;
export const isGrave = (op: OpKind) => 'grave' in drawn[op];
export const isGo = (op: OpKind) => op === 'merge' || op === 'land' || op === 'fold';
