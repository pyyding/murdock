import type { MineRow, Tone } from '../api/types.ts';
import { capital, placed } from './names.ts';

export function standing(r: Pick<MineRow, 'chip' | 'says' | 'tone' | 'approvals'> & { part?: string }, machine: string | undefined): { says: string; state: string; tone: Tone } | null {
  const says = r.chip ?? r.says;
  if (!says || says === 'open' || (says === 'approved' && r.approvals)) return null;
  if (says === 'approved' && r.part) return { says: r.part, state: '', tone: 'quiet' };
  return { says: capital(placed(says, machine)), state: r.chip ?? '', tone: r.tone };
}
