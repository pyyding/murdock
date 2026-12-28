import { Stack } from '@/ui/navigation';
import type { Home } from '@/api/types';
import { setPick } from '@/api/home';
import { machine, machines, turnTo } from '@/api/machine';
import { repoName } from '@/lib/names';
import { accountName, accounts, pickName, type Pick } from '@/lib/pick';

const TOP = 7;

export function Picker({ all, pick }: { all: Home | null; pick: Pick }) {
  const { of } = machines.useNow();
  const at = machine.useNow();
  const groups = accounts(all?.repos ?? []);
  const busy = new Set([...(all?.review ?? []), ...(all?.mine ?? [])].map((r) => r.repo));
  const isOn = (repo: string) => !!pick && 'repo' in pick && pick.repo === repo;
  const action = (repo: string) => (
    <Stack.Toolbar.MenuAction key={repo} isOn={isOn(repo)} onPress={() => setPick({ repo })}>{repoName(repo)}</Stack.Toolbar.MenuAction>
  );
  const rows = (repos: string[]) => {
    const sorted = [...repos].sort((a, b) => Number(isOn(b)) - Number(isOn(a)) || Number(busy.has(b)) - Number(busy.has(a)));
    const rest = sorted.slice(TOP);
    return [
      ...sorted.slice(0, TOP).map(action),
      rest.length ? <Stack.Toolbar.Menu key="more" title={`${rest.length} more`}>{rest.map(action)}</Stack.Toolbar.Menu> : null,
    ];
  };
  if (!all && of.length < 2) return null;
  return (
    <Stack.Toolbar placement="left">
      <Stack.Toolbar.Menu accessibilityLabel={`Showing ${pickName(pick)}`}>
        <Stack.Toolbar.Label>{pickName(pick)}</Stack.Toolbar.Label>
        <Stack.Toolbar.MenuAction isOn={!pick} onPress={() => setPick(null)}>All repositories</Stack.Toolbar.MenuAction>
        {groups.map((g) => (
          <Stack.Toolbar.Menu key={g.connection} inline title={groups.length > 1 ? accountName(g.connection) : undefined}>
            {groups.length > 1 && g.repos.length > 1 ? (
              <Stack.Toolbar.MenuAction isOn={!!pick && 'connection' in pick && pick.connection === g.connection} onPress={() => setPick({ connection: g.connection })}>
                {`Everything in ${accountName(g.connection)}`}
              </Stack.Toolbar.MenuAction>
            ) : null}
            {rows(g.repos)}
          </Stack.Toolbar.Menu>
        ))}
        {of.length > 1 ? (
          <Stack.Toolbar.Menu inline title="Computer">
            {of.map((m) => (
              <Stack.Toolbar.MenuAction key={m.id} icon="desktopcomputer" isOn={m.id === at?.id} onPress={() => turnTo(m.id)}>{m.name}</Stack.Toolbar.MenuAction>
            ))}
          </Stack.Toolbar.Menu>
        ) : null}
      </Stack.Toolbar.Menu>
    </Stack.Toolbar>
  );
}
