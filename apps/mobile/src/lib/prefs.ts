import * as Local from 'expo-local-authentication';
import { codeSize } from '../ui/theme';
import { load, save } from './disk';
import { store } from './store';

export type Prefs = { faceId: boolean; dev: boolean; branches: boolean; codeUpright: number; codeSideways: number };
export const prefs = store<Prefs>({ faceId: true, dev: false, branches: false, codeUpright: codeSize.upright, codeSideways: codeSize.sideways });

export const loadPrefs = () => prefs.set({ ...prefs.get(), ...load<Partial<Prefs>>('prefs', {}) });

export function setPrefs(some: Partial<Prefs>) {
  prefs.set({ ...prefs.get(), ...some });
  save('prefs', prefs.get());
}

/** Without the question anybody holding the phone could switch the question off. */
export async function setFaceId(on: boolean) {
  if (on || (await itsMe('Merge and push without asking').catch(() => false))) setPrefs({ faceId: on });
}

export async function itsMe(why: string): Promise<boolean> {
  if (!prefs.get().faceId) return true;
  if ((await Local.getEnrolledLevelAsync()) === Local.SecurityLevel.NONE) return true;
  return (await Local.authenticateAsync({ promptMessage: why })).success;
}
