# Setting up a person's agents

A person copies one short prompt to their coding agent, in any folder. The agent reads how they already
work, and its first answer explains the plan: what it will do, which files their ways of working come
from, how we are tied into its loop, and how to clear it all. Then two choices: **Yolo** (these answers,
now) or **Make choices** (a few questions, one at a time, each with its default). After a yes it makes a
**local pull request** for every finished change, unasked. Code: `core/setup/`, `desktop/cli/setup.rs`.
Laws: `desktop/tests/oracle_cli_setup.rs`. The commands (`setup`, `setup apply`, `setup clear`,
`setup share`, `setup unshare`, `rules`) are in `docs/cli.md`.

The line under the list says it in one sentence, and "See what it does" opens Settings › Agents, which says what a
person gets, does and can undo. Its words stand together in `explained()` (`settings/agent_prompt.rs`): they change
with this page.

## 1. The prompt and the yes

- The prompt (`setup::prompt`) is one text for every agent. All that can change with a version is behind a
  command: the guide (`setup`), the plan (`setup apply`), the questions (`setup::questions`), the two
  choices (`setup::WAYS`). A prompt copied a year ago still works.
- The plan is the first answer's text. The agent shows it whole, so Yolo is a yes to a plan that was seen.
- `apply`, `clear`, `share` and `unshare` refuse a bare `--yes`: the yes has to be to a plan a person has seen.

## 2. One setup, the person's own

It holds in the repositories the person picked in the app (`[[repos]]`, not hidden), and in those they add
later. In any other checkout `rules` says there are none. There is no second way in the first run.

**A pointer, never a copy.** An agent's own instruction file gets three sentences between
`<!-- murdock:pointer -->` marks: before you change files, run `murdock rules` and follow it; asked to clear
it out, run `murdock setup clear`. It is before the change and not before the commit, since an agent left to
itself does not commit, and would never read that it should. Our rules are in no file of theirs, so
updating the app updates them everywhere. Lines an older version wrote are named by `rules`, and
`setup apply` puts the new ones in their place, after its plan and a yes.

| What | Where |
|---|---|
| The three sentences | `~/.claude/rules/murdock.md`, `~/.codex/AGENTS.md`, or the file `--pointer` names |
| The answers | `[workflow]` in `config.toml` |

- Their own text is never changed. What is between the marks is ours and nothing else is.
- Git sees none of it, and no teammate gets anything.
- The config is written last when setting up, and first when clearing: a run that stops on the way leaves
  lines that say nothing is set up.
- Nothing is written where one of the files cannot be, as in an agent's sandbox.

## 3. Clearing it all

One step, `setup clear`, from the command line, from the agent when asked to clear us out (the lines and
`rules` both name it), or from Settings › Agents › Clear, which shows the same plan before it writes. It takes the
lines out of every file of the person's, deletes a file that held nothing else, and takes `[workflow]` out.
A team's setup is the repository's, and stays: before the yes, `clear` names each picked repository that has
one, as its rules hold there again.

## 4. For a team, later

`setup share [DIR]` writes the person's answers that may be a team's into `.murdock/workflow.toml`, and the
lines into the repository's `AGENTS.md` and `CLAUDE.md`, whichever it has and does not import from the other.
Teammates get it when it is merged. `setup unshare [DIR]` takes both out again. Neither touches the person's
own files.

## 5. The answers

| Key | Values, the default first | |
|---|---|---|
| `local_prs` | `on`, `off` | `off` also leaves a team's setup, for this person |
| `descriptions` | `agent`, `commits` | who writes titles and descriptions: the agent, or the commit messages |
| `descriptions.rules` | a file | their own rules or template, outside every repository; `pr conventions` prints it |
| `push` | `ask`, `branch`, `draft`, `open` | |

**Which holds.** The team's file, then the person's own, key by key. A team's file cannot say whether an
agent pushes, nor name a file outside its repository: those are left out when it is read.

**A newer version's answers** are kept as they are, this version's default holds, and `rules` says so.

## 6. What the agent says

The first message shows the whole plan without its `--yes` line, links the files behind the choices in
one or two lines, then offers the two choices as `setup` prints them. After setup the agent can offer to
write down preferences it knows only from memory, with a separate yes. The repository's own instructions win where they say
otherwise, but never on pushing: where a file says push and the answer does not, the agent asks. Nor on
committing a finished change to its task branch: there is no local pull request without one, so the plan
says it, and a yes to the plan is a yes to that, also where a file says to ask first.
