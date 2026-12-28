# Component lab

The app's components on sample data, one scene at a time: `rows` (every kind of row of the list, and the card of
each) and `description` (a change's description with reviewers,
builds, commits and tasks).

## Sub-features

- `rows`: the default scene.
- `description`: `MURDOCK_LAB=description`.

## How to get to it (user POV)

- `just lab` / `murdock lab [SCENE]`, for someone working on the app's look.

## Driving it with vm

Preconditions: `$V launch`.

| Action | Command | Observe |
|---|---|---|
| Rows | `$V down; $V up lab; $V shot lab-1-start` | one-line rows under four headings (Your turn, Waiting for others, Not ready yet, Done), their cards to the right |
| Description | `$V down; MURDOCK_LAB=description $V up lab; $V shot lab-3-description` | PAY-412's description, the plan table, a code block, Reviewers, Builds, Commits, Tasks |
| Back | `$V down; $V up` | |

## Gotchas

- Keys do nothing much in the lab; a scene is picked by the variable when it starts (`scripts/lab-shots.sh`).
