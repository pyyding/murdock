# Setting up a person's agents

A person copies one short prompt to their coding agent, in any folder. The agent reads how they already
work, and its first answer explains the plan: what it will do, which files their ways of working come
from, how we are tied into its loop, and how to clear it all. Then three choices: **Yolo** (these answers,
now), **Keep it local** (the same, but nothing is pushed until they ask) or **Make choices** (a few questions,
one at a time). After a yes it makes a **local pull request** for every finished change, unasked, and pushes it as
a draft unless they keep it local. Code: `core/setup/`, `desktop/cli/setup.rs`. Laws:
`desktop/tests/oracle_cli_setup.rs`, and `oracle_cli_yes.rs` for what is pushed unasked. The commands (`setup`, `setup apply`, `setup clear`,
`setup share`, `setup unshare`, `rules`) are in `docs/cli.md`.

The line under the list says it in one sentence, and "See what it does" opens Settings › Agents, which says what a
person gets, does and can undo. Its words stand together in `explained()` (`settings/agent_prompt.rs`): they change
with this page.

## 1. The prompt and the yes

- The prompt (`setup::prompt`) is one text for every agent. All that can change with a version is behind a
  command: the guide (`setup`), the plan (`setup apply`), the questions (`setup::questions`), the three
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
| `local_prs` | `on`, `off` | `off` switches the whole setup off, a team's too, for this person: no rules, and nothing is pushed through it. No other answer goes with it |
| `descriptions` | `agent`, `commits` | who writes titles and descriptions: the agent, or the commit messages |
| `descriptions.rules` | a file | their own rules or template, outside every repository; `pr conventions` prints it |
| `push` | `draft`, `ask`, `branch`, `open` | written down at the first setup; absent means `ask` |

**Which holds.** The team's file, then the person's own, key by key. A team's file cannot say whether an
agent pushes, nor name a file outside its repository: those are left out when it is read.

**A newer version's answers** are kept as they are, this version's default holds, and `rules` says so.

## 6. What the agent says

The first message shows the whole plan without its `--yes` line, links the files behind the choices in
one or two lines, then offers the three choices as `setup` prints them. After setup the agent can offer to
write down preferences it knows only from memory, with a separate yes. The repository's own instructions win where they say
otherwise. On pushing, whichever pushes less holds: where only a file says push, the agent asks. Not on
committing a finished change to its task branch: there is no local pull request without one, so the plan
says it, and a yes to the plan is a yes to that, also where a file says to ask first.

The rules hold after a push too: read the comments, find why CI failed, add a picture. **People answer people**: the
agent says what is true in a comment and fixes what the person agrees to, and no text of ours leads it to a reply.

**One change kept local.** With `push=draft` a person can say "keep this one local". The agent makes its local pull
request and does not push it. Nothing is written down of that, and nothing has to be: a finished change goes up as it
is finished, so one below it with no pull request was kept, or is not finished. A push of what stands on it asks.

**What the yes at setup covers.** With `push=draft`, `push --draft` with nobody at a terminal shows its plan and goes
on without a second yes (`plan::beyond_a_draft`), where all it does is send the finished branch and open its draft, and
send new commits to your open pull requests under it. The command decides that, never the agent. It counts only where
the person's own answers are `local_prs = "on"` and `push = "draft"`: a team's `on`, or a word there is not, is no yes.
It prints its plan and ends with 3 where it would

- push a branch by its name (`push BRANCH --draft`): the yes was to the finished change that is checked out;
- open a pull request for a branch under it too;
- send to another address than the one origin is read from, or to several;
- tell the host the push options git is set to (`push.pushOption`), which the plan names;
- rewrite a branch on origin as it opens a draft (one that opens nothing may rewrite your own, as without the setup);
- put back what somebody took off origin, or send what meets a stranger's pull request;
- link one to a teammate's pull request, on a host that merges stacks;
- point a pull request elsewhere (this asks without the setup too, as does a push to somebody else's);
- open one again for a branch whose pull request was closed;
- push to a branch others build on, as the host or `bases` says, or where the host cannot say;
- push with no host connected.

Any other flag or branch typed with it is as without the setup. A host or origin that does not answer stops the push.
What goes up is what the plan had: the branches, their commits and the tips they go over, or nothing (`Asks::goes`). A
host that refuses the draft, or opens it ready, ends the push there: it says so and what went up, and tries no more.

`push --over`, `--rewrite`, marking ready and merging are commands of their own, and ask as before.
