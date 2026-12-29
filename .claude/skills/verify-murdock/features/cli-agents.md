# Artifacts and agents (command line)

What agents leave on a change: reports on the pull request and files kept with it; T3 Code threads,
the rules an agent follows here, and the agent setup.

## Sub-features

- `artifact`: `artifact list|show`, kept here `add|remove|send`, on the pull request `publish|unpublish`.
- `t3`: `t3 thread|resolve`.
- `rules`, `setup`, `setup apply … --agent claude` (plan, then yes).

## How to get to it (user POV)

- A terminal; the agent skill `/murdock-artifacts`; Settings › Agents.

## Driving it with vm

Preconditions: baseline.

| Action | Command | Observe |
|---|---|---|
| Artifacts | `artifact list 1`, `artifact publish FILE 1` (exit 3), `--yes=CODE`, `artifact show NAME 1` | "Usage limits" by Astrid; the plan; the file as it reads |
| Files kept here | in web-console: `artifact list`, `artifact add FILE --caption T`, `artifact remove FILENAME`, `artifact send` | 3 then 2 rows; "queued" (not on the host) |
| T3 | `t3 thread`, `t3 resolve 1` | refused: no T3 Code in the world |
| Rules, setup | in web-console: `rules`; `setup`; `setup apply push=draft --agent claude` (exit 3), `--yes=CODE` | the rules; the plan; "Written." to the world's `~/.claude/rules/murdock.md` and config |

## Gotchas

- `rules` in billing-api says it is "not one of the repositories this person picked": the world's origin is
  a file path, so the repository reads as a local one and not as acme/billing-api. Run it in web-console.
