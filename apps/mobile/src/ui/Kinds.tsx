import { Button, HStack, Menu, Spacer, Text } from '@/ui/controls';
import type { Change } from '@/api/types';
import { standingKinds, turn } from '@/lib/kinds';
import { count } from '@/lib/names';
import { store } from '@/lib/store';

const picks = store<Record<string, string[]>>({});
const NONE: string[] = [];
export const useKinds = (change: string) => picks.useNow()[change] ?? NONE;

export function FilesHead({ says, of: { kinds }, change }: { says: string; of: Pick<Change, 'kinds'>; change: string }) {
  const picked = standingKinds(kinds, useKinds(change));
  const set = (next: string[]) => picks.set({ ...picks.get(), [change]: next });
  return (
    <HStack spacing={16}>
      <Text>{says}</Text>
      <Spacer minLength={0} />
      {picked.length ? <Button label="Show all" onPress={() => set([])} /> : null}
      {kinds.length > 1 ? (
        <Menu label="Filter">
          {kinds.map((k) => (
            <Button
              key={k.kind}
              label={`${picked.includes(k.kind) ? '✓ ' : ''}${k.kind} · ${count(k.files, 'file')}`}
              onPress={() => set(turn(kinds, picked, k.kind))}
            />
          ))}
        </Menu>
      ) : null}
    </HStack>
  );
}
