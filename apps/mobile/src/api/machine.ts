import { phone } from '../ui/device';
import * as SecureStore from 'expo-secure-store';
import { randomUUID } from 'expo-crypto';
import { store } from '../lib/store';
import { current, joined, parted, readMachines, type Machine, type Machines } from './machines';
import { ask, paired, type PairLink, type PairSaid } from './wire';

const KEY = 'machine';
const ME = 'phone';
const onlyHere = { keychainAccessible: SecureStore.WHEN_UNLOCKED_THIS_DEVICE_ONLY };

export const machines = store<Machines>(readMachines(SecureStore.getItem(KEY, onlyHere)));
export const machine = store<Machine | null>(current(machines.get()));

async function hold(next: Machines) {
  await (next.of.length ? SecureStore.setItemAsync(KEY, JSON.stringify(next), onlyHere) : SecureStore.deleteItemAsync(KEY, onlyHere));
  machines.set(next);
  machine.set(current(next));
}

async function me(): Promise<{ id: string; name: string }> {
  let id = await SecureStore.getItemAsync(ME, onlyHere);
  if (!id) {
    id = randomUUID();
    await SecureStore.setItemAsync(ME, id, onlyHere);
  }
  return { id, name: phone };
}

export async function pair({ url, code }: PairLink): Promise<Machine> {
  const said = await ask<PairSaid>(fetch, { url }, '/v1/pair', { code, client: await me() }, 15_000);
  const now: Machine = paired(said, url);
  await hold(joined(machines.get(), now));
  return now;
}

export const turnTo = (id: string) => hold({ ...machines.get(), at: id });

export const forget = (id: string) => hold(parted(machines.get(), id));
