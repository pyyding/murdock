# The `murdock` command line

<!-- Written by `murdock help --markdown` from crates/desktop/src/cli/spec.rs.
     Change the table there, then: MURDOCK_BLESS=1 cargo test -p murdock cli:: -->

With no command, `murdock` opens the app. Every command and subcommand takes `--help`;
`murdock help --json` is this page for an agent.

## Safety

What a command does not know stops it before it runs, with exit code 2: a flag, a word too many, one that
is missing or empty. So a mistyped `--dry-run` is never the real thing.

- **A command that reads never writes**, whatever is added to it. What writes is named by a word of its own:
  `pr 12 title` prints the title, `pr 12 title edit "New title"` writes it.
- **What starts with `-` is a flag**, never a text or a name. One that is meant goes after `--`, or after `=` as
  the value of a flag: `pr 12 title edit -- "--json works"`, `track --title="--json works"`.
- **A text is one argument**: put several words in quotes. Where a usage line has `-`, it reads standard input.

Beyond that, each command is one of these:

| Tag | What it means |
|---|---|
| **reads** | Only reads. |
| **local** | Writes on this machine only. |
| **undoable** | Changes branches and the stack here, nothing on origin. It ends with the `undo ID` that puts it back. |
| **leased push** | Can force-push, always with a lease: origin takes it only if the branch is still where it was when you asked. Prints each branch it replaced, and ends with the `undo ID` that puts it back, or with what it told the host that no undo takes back. |
| **leased, no undo** | Can force-push, always with a lease: origin takes it only if the branch is still where it was when you asked. `undo` here does not cover it. |
| **on the host** | Others see it on the host as soon as it runs. |
| **asks first** | Prints what it will do, with a code, and waits for a yes: typed at a terminal, or `--yes=CODE`. Without one, or when the plan is another by then, it changes nothing and exits 3. |

### Force pushes

Restacking rewrites commits, so a stack is force-pushed as a matter of course. What keeps that safe:

1. **Leased, always.** Origin takes the push only if the branch is where it was when you asked. A teammate's
   push in between stops it.
2. **Said.** Every branch it replaced is a line: the old and new commit, how many commits were
   replaced, and which of them changed rather than only moved.
3. **Undoable.** The `murdock undo ID` it ends with puts origin and your branches back, under a lease of
   its own. It never takes a teammate's commit off origin. Where the host was told what no push takes
   back, as by `merge`, undo changes nothing and says what to do by hand. `sync --dry-run` runs the
   whole sync on a throwaway copy.
4. **A way out that is not force.** `murdock pull` takes a teammate's commits in. `murdock push --over BRANCH`
   replaces them, after showing whose they are.
5. **Trunk and bases need a person.** Rewriting one takes its name typed at a terminal, or
   `--rewrite BRANCH`, which an agent passes only after asking.

### Exit codes

Where what reads the output leaves early, as `| head` does, a command that only reads ends with 141 and no
word. One that writes does all it was to, writes that down, and ends with its own code. A plan that was not
read to its end is not agreed to.

| Code | Means |
|---|---|
| 0 | Done, or a dry run. A read the host did not answer shows what was last read, and stderr says how old it is |
| 1 | It failed; stderr says why |
| 2 | Called wrongly; nothing ran |
| 3 | The plan was printed and waits for `--yes=CODE`, with the code it was printed with; nothing changed |

## Reading a change

| Command | | Safety |
|---|---|---|
| [`diff`](#murdock-diff) | A change's files and hunk ids, split by kind | reads |
| [`comments`](#murdock-comments) | A pull request's comments under the line each is on | reads |
| [`browse`](#murdock-browse) | The repository's files as the change leaves them | reads |
| [`tags`](#murdock-tags) | A repository's tags, and what is different between two | reads |
| [`check`](#murdock-check) | Findings the change introduced, from the repository's own analysers | reads |
| [`highlight`](#murdock-highlight) | Why code is or is not coloured | reads |
| [`link`](#murdock-link) | The link that opens a pull request in the app, also a local one | reads |
| [`open`](#murdock-open) | Open a change in the app: a checkout's, or a pull request | local |

### murdock diff

A change's files and hunk ids, split by kind.

```
murdock diff TARGET [--kind KIND] [--patch]
```

- `--kind KIND` — only code, tests, evals, docs, config or generated
- `--patch` — print every hunk's lines under its id

A target is a pull request number, a branch or commit, base..head, staged, unstaged or uncommitted.

```sh
murdock diff 12 --patch   # pull request 12, every line
murdock diff main..HEAD --kind tests   # what this branch tests
```

### murdock comments

A pull request's comments under the line each is on.

```
murdock comments PR [COMMENT] [--json]
```

- `--json` — print JSON, for a script or an agent

With COMMENT, the thread it is in as Markdown with the code it is about, as Copy gives it.

### murdock browse

The repository's files as the change leaves them.

```
murdock browse TARGET [PATH[:LINE]]
murdock browse TARGET --search TEXT
```

- `--search TEXT` — every line that has TEXT, in any file of trunk, a pull request or a commit

A target is a pull request number, a branch or commit, base..head, staged, unstaged or uncommitted.

`trunk` is the repository's trunk as origin had it at the last fetch.

```sh
murdock browse trunk   # what trunk's last commit is, and every file of it
murdock browse trunk README.md   # that file as trunk has it, whatever is checked out
murdock browse trunk --search plan   # the lines of trunk that say plan
```

### murdock tags

A repository's tags, and what is different between two.

```
murdock tags [--find TEXT] [--all] [--limit N] [--json]
murdock tags TAG [--from TAG|BRANCH] [--json]
murdock tags --pr PR [--json]
```

- `--find TEXT` — only those with this in their name, or in their pull request's number or title
- `--all` — of every repository on your list
- `--limit N` — how many, the newest (50)
- `--from TAG|BRANCH` — what to compare with, in place of the tag before it
- `--pr PR` — the tags this pull request is in, the oldest first
- `--json` — print JSON, for a script or an agent

```sh
murdock tags v1.4.0   # what came in since the tag before it
murdock tags --pr 12   # where pull request 12 went out
```

### murdock check

Findings the change introduced, from the repository's own analysers.

```
murdock check TARGET [--only NAME] [--json]
```

- `--only NAME` — run one of [checks] alone
- `--json` — print JSON, for a script or an agent

A target is a pull request number, a branch or commit, base..head, staged, unstaged or uncommitted.

### murdock highlight

Why code is or is not coloured.

```
murdock highlight TARGET [PATH]
```

A target is a pull request number, a branch or commit, base..head, staged, unstaged or uncommitted.

### murdock link

The link that opens a pull request in the app, also a local one.

```
murdock link [PR|BRANCH]… [--web] [--markdown] [--json]
```

- `--web` — print it as a web address that opens the app, for a chat, where often only those can be clicked
- `--markdown` — print each as a Markdown link with its title
- `--json` — print JSON, for a script or an agent

The checked-out branch when none is named. The link is of the repository and not of a folder, so it opens on another computer, and after the worktree is gone. A local pull request's link opens the pull request once it is pushed. Teammates without the app need its address on the host: `url` in --json.

```sh
murdock link 12 14 --web --markdown   # two pull requests, as lines for a chat
murdock link count-slack-lines   # a local pull request, by its branch
```

### murdock open

Open a change in the app: a checkout's, or a pull request.

```
murdock open [PATH[:LINE]] [BASE]
murdock open PR|BRANCH
murdock open trunk [PATH[:LINE]]
```

A file or a folder of that name goes before a branch.

With trunk, the repository's page: its README, its files and its pull requests.

```sh
murdock open 12   # pull request 12
murdock open src/cache.rs:14   # this branch's change, at that line
murdock open trunk   # the repository's page
```

## Building a stack

| Command | | Safety |
|---|---|---|
| [`status`](#murdock-status) | Where the checked-out branch stands, and what is next | reads |
| [`stack`](#murdock-stack) | The checked-out branch's stack, trunk first | reads |
| [`branches`](#murdock-branches) | Every branch in flight and its state | reads |
| [`local`](#murdock-local) | Local pull requests: tracked, not on the host yet | reads |
| [`create`](#murdock-create) | Start a branch on top of this one, already stacked on it | undoable |
| [`up`](#murdock-up) | Check out the branch that sits on this one | local |
| [`down`](#murdock-down) | Check out the branch this one sits on | local |
| [`top`](#murdock-top) | Check out the last branch of the stack | local |
| [`bottom`](#murdock-bottom) | Check out the first branch of the stack | local |
| [`track`](#murdock-track) | Make this branch a local pull request onto a parent | undoable |
| [`untrack`](#murdock-untrack) | Forget a branch's parent and its local pull request | undoable |
| [`restack`](#murdock-restack) | Rebase this branch and everything on it onto moved parents | undoable |
| [`pull`](#murdock-pull) | Get what someone else pushed to a branch | undoable |
| [`fold`](#murdock-fold) | Fold this branch into the one under it: they are one change | asks first |
| [`delete`](#murdock-delete) | Delete a branch and its clean worktree | asks first |
| [`rename`](#murdock-rename) | Rename a branch, with its local pull request and what is stacked on it | asks first |
| [`clean-up`](#murdock-clean-up) | Delete the branches here whose pull requests merged, or the finished ones you name | asks first |
| [`undo`](#murdock-undo) | Put back the last change to branches made from this checkout | asks first |
| [`history`](#murdock-history) | What the stack's record saw, newest first | reads |

### murdock status

Where the checked-out branch stands, and what is next.

```
murdock status [--json]
```

- `--json` — print JSON, for a script or an agent

### murdock stack

The checked-out branch's stack, trunk first.

```
murdock stack [--json]
```

- `--json` — print JSON, for a script or an agent

### murdock branches

Every branch in flight and its state.

```
murdock branches [--json]
```

- `--json` — print JSON, for a script or an agent

### murdock local

Local pull requests: tracked, not on the host yet.

```
murdock local [--json]
```

- `--json` — print JSON, for a script or an agent

### murdock create

Start a branch on top of this one, already stacked on it.

```
murdock create NAME [-m MESSAGE]
```

- `-m, --message MESSAGE` — commit what is staged as its first commit

Uncommitted work comes along.

```sh
murdock create cache-ttl -m "Expire cached rows"   # a branch with the staged work on it
```

### murdock up

Check out the branch that sits on this one.

```
murdock up [BRANCH]
```

Where the stack forks, name the branch. Refuses over uncommitted work.

### murdock down

Check out the branch this one sits on.

```
murdock down
```

### murdock top

Check out the last branch of the stack.

```
murdock top [BRANCH]
```

Where the stack forks, name the branch.

### murdock bottom

Check out the first branch of the stack.

```
murdock bottom
```

### murdock track

Make this branch a local pull request onto a parent.

```
murdock track [PARENT] [--title TEXT] [--description-file FILE|-]
```

- `--title TEXT` — its title; the commits' otherwise
- `--description-file FILE|-` — its description, from a file or - for stdin

The parent is trunk when none is given. Run on a tracked branch, it moves it onto another parent.

`pr conventions` says how titles and descriptions are written here.

A line `![alt](FILE)` or `![alt](artifact:N)` in a description puts that picture or recording there: it is kept as an artifact and goes up through the connection's artifact storage, now or at push, and only its link changes. `artifact:N` with no caption of its own shows the artifact's `--caption` under it.

Run in a T3 Code thread (`T3CODE_THREAD_ID`), it notes that the thread made the branch, for its link on the pull request.

```sh
murdock track main --title "Cache rows" --description-file pr.md   # a local pull request onto main
```

### murdock untrack

Forget a branch's parent and its local pull request.

```
murdock untrack [BRANCH]
```

The branch and its commits stay.

### murdock restack

Rebase this branch and everything on it onto moved parents.

```
murdock restack [BRANCH] [--dry-run]
```

- `-n, --explain, --dry-run` — say whether it applies, and what conflicts if not

Every branch moves or none does: a conflict changes nothing.

A branch under it that needs a restack is named and left where it is.

Nothing is pushed, unlike the app's Restack: `push` sends what moved.

Origin is asked first. A branch with a commit there that is not here stays, and the commit is named.

### murdock pull

Get what someone else pushed to a branch.

```
murdock pull [BRANCH] [--theirs] [--yes]
```

- `--theirs` — get only theirs: what was never pushed from here leaves the branch
- `-n, --dry-run` — print what it would do and change nothing
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now

The way out of "changed on origin since your last push". Nothing is pushed.

Where every commit here was on origin once, the branch is then exactly what origin has. What somebody took off there goes here too.

A commit never pushed goes on top of theirs, or nothing moves and it says why. `--theirs` names those that leave the branch, and asks.

Where nothing here says whether yours were on origin before, it prints the plan and asks. So does the next push of them.

Where origin only has yours from before you rewrote them, there is nothing to pull.

On trunk it fast-forwards, or refuses.

### murdock fold

Fold this branch into the one under it: they are one change.

```
murdock fold [-m MESSAGE] [--yes]
```

- `-m, --message MESSAGE` — the folded commit's message
- `-n, --dry-run` — print what it would do and change nothing
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now

Its pull request is declined with a note where the code went; what sits on it and beside it moves too, and is pushed where it has a pull request. Where nothing is pushed, closed or put back it does not ask: `undo ID` brings all of it back.

### murdock delete

Delete a branch and its clean worktree.

```
murdock delete BRANCH [--yes]
```

- `-n, --dry-run` — print what it would do and change nothing
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now

Says how many commits are on no remote and not in trunk. What sat on it moves to its parent. A branch with an open pull request is refused. `undo` brings the branch back, not the worktree: the plan names the files git ignores there, which go for good.

### murdock rename

Rename a branch, with its local pull request and what is stacked on it.

```
murdock rename [BRANCH] NEW [--replace-pr] [--yes]
```

- `-n, --dry-run` — print what it would do and change nothing
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now
- `--replace-pr` — close the branch's open pull request and open it again from NEW; without it such a branch is refused

The checked-out branch when only NEW is given. Its parent, base, title, description and artifacts move to NEW, and the branches on it stay stacked on it.

A branch only this machine has is renamed at once, and `undo ID` puts the old name back.

A branch origin has asks first: NEW goes up, the pull requests onto the old name are pointed at NEW, and the old name is deleted on origin. The host goes first and the rename here last; one that stopped part way is finished by running it again.

No host lets a pull request change its source branch, so a branch with an open one is refused unless --replace-pr is given: it is closed with a note and opened again from NEW, and the refusal says how many approvals and comments stay behind on it.

```sh
murdock rename cache-rows   # the checked-out branch, as cache-rows
```

### murdock clean-up

Delete the branches here whose pull requests merged, or the finished ones you name.

```
murdock clean-up [BRANCH…] [--yes]
```

- `-n, --dry-run` — print what it would do and change nothing
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now

It lists the others that are finished, by why: on trunk without a pull request, declined and kept on another branch, or only kept on another branch. Those go only by name.

Local only. `undo` brings the branches back, not the worktrees: the plan names the files git ignores there, which go for good.

### murdock undo

Put back the last change to branches made from this checkout.

```
murdock undo [ID] [--yes]
murdock undo --list [--json]
```

- `--list` — what was done from this checkout, newest first, each with its ID
- `--json` — print JSON, for a script or an agent
- `-n, --dry-run` — print what it would do and change nothing
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now

A command that moved something ends with its ID. Without one the newest is shown, and only a person at a terminal is asked: `--yes` needs an ID.

Restores branches, origin's copy of them (one push, all or none, leased on what the write left there), the stack, the checkout and what was staged.

It stops rather than lose anything, and changes nothing: when a branch moved since, when trunk or a base moved on origin, or when the host was told something a push does not take back. Then it says what was told and how to put that right by hand.

It covers what was done from this checkout by a command, in the window, from a phone and from another computer, also where that failed half way. The last 50 are kept for each checkout.

```sh
murdock undo u17   # put back what u17 did, after a yes
```

### murdock history

What the stack's record saw, newest first.

```
murdock history [N] [--json]
```

- `--json` — print JSON, for a script or an agent

## Pushing and merging

| Command | | Safety |
|---|---|---|
| [`push`](#murdock-push) | Push a branch, and what is under it down to an open pull request, and open those that have none | leased push |
| [`sync`](#murdock-sync) | After merges: drop merged branches, retarget and restack what is left, push it | leased push |
| [`merge`](#murdock-merge) | Merge a stack of pull requests, bottom first | asks first |
| [`decline`](#murdock-decline) | Decline a pull request | asks first |

### murdock push

Push a branch, and what is under it down to an open pull request, and open those that have none.

```
murdock push [PR|BRANCH] [--onto BRANCH] [--draft] [--dry-run] [--yes]
murdock push PR|BRANCH… [--draft] [--dry-run] [--yes]
murdock push --all [--draft] [--dry-run] [--yes]
murdock push --over BRANCH [--rewrite BRANCH] [--dry-run] [--yes]
```

- `--all` — every local pull request, parents first
- `--onto BRANCH` — open the pull request onto BRANCH, or point it there
- `--draft` — open them as drafts
- `--over BRANCH` — replace what someone else pushed to BRANCH with yours
- `--rewrite BRANCH` — with --over: yes to rewriting trunk or a base others build on
- `-n, --dry-run` — print what it would do and change nothing
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now

The checked-out branch when none is named. Naming one checks nothing out and touches no file, also where the branch is checked out in another worktree. Of several, one that cannot go keeps back all of them.

Opening a pull request, pointing one elsewhere, adding to somebody else's, and --over print the plan and wait for a yes. New commits on your open pull request do not, nor does `push --draft` with no branch named where your agent setup says push=draft.

A push that puts back what somebody took off on origin prints that, changes nothing and ends with 3. It goes with the --yes=CODE it prints.

A bare --yes is refused: the yes is to a plan a person saw, by its code.

Every push is leased on your last one: if a teammate pushed since, it stops. Then `pull` takes theirs in, and `push --over BRANCH` replaces it.

--rewrite is a person's word: an agent asks the user before passing it.

```sh
murdock push --dry-run   # what would go up, and what it would replace
murdock push --draft   # open the pull request as a draft
murdock push fix-login 12   # that branch and the one #12 is from, whatever is checked out
```

### murdock sync

After merges: drop merged branches, retarget and restack what is left, push it.

```
murdock sync [--dry-run] [--yes]
```

- `-n, --dry-run` — run it on a throwaway copy and say what it did there
- `-y, --yes[=CODE]` — do what was printed with CODE as well, once for each; without CODE, all it asks about

Two things it only asks about, each on its own: closing a pull request whose commits landed through one above it, and moving somebody else's. Without a yes it leaves them, does the rest, and prints the `--yes=CODE` of each. Yours that sat on a merged branch moves without asking.

### murdock merge

Merge a stack of pull requests, bottom first.

```
murdock merge [TARGET] [--one-commit|--every-commit] [--keep-branches] [--ask-again] [--yes]
```

- `--one-commit` — each pull request lands as one commit
- `--every-commit` — each lands commit by commit
- `--keep-branches` — the merged branches stay, here and on the host
- `--ask-again` — ask once more for a merge the host has not made, if it is still open
- `-n, --dry-run` — print what it would do and change nothing
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now

Stops at the first that cannot merge and says why. A merge cannot be undone.

It deletes what merged, here and on the host, and the plan names it. A branch kept with `--keep-branches` stays through every later `sync`, until you delete it.

| | | Safety |
|---|---|---|
| `murdock merge setup` | What stack merges need here | reads |
| `murdock merge setup edit --on\|--off [--one-commit\|--every-commit] [--checked ID]…`<br>`murdock merge setup edit --one-commit\|--every-commit [--checked ID]…`<br>`murdock merge setup edit --checked ID…` | Turn stack merges on or off, and say how they land | local |

### murdock decline

Decline a pull request.

```
murdock decline PR [--alone] [--delete-branches] [--reason TEXT] [--reason-file FILE|-] [--yes]
murdock decline PR --stack [--theirs] [--delete-branches] [--reason TEXT] [--reason-file FILE|-] [--yes]
```

- `--alone` — leave what stands on it where it is
- `--stack` — decline every open pull request of its stack, from the top down
- `--theirs` — somebody else's in it too
- `--delete-branches` — delete the branches of what is declined on origin too
- `--reason TEXT` — why, for whoever reads it
- `--reason-file FILE|-` — the same from a file, or - for stdin
- `-n, --dry-run` — print what it would do and change nothing
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now

An open pull request that goes to its branch goes onto what it went onto instead. No branch is rebased and nothing is pushed, so it keeps the commits. A branch there with no pull request yet goes too. Where one of yours does not have the newest commits, nothing is declined and the way to bring it up to date is printed. The declined one gets a note where its commits go on. Where one is somebody else's, a bare `--yes` is not enough. If the host refuses one, nothing is declined.

With `--stack` nothing goes onto what is under it, so the work is in no open pull request afterwards. Somebody else's stays open and is named, unless `--theirs` is given and a yes by code. After a stop halfway the same command goes on with what is still open, also where PR itself is declined by then. A yes by code is asked for again. Where the host does not show for sure which stack PR was in, nothing is done and an open one to run it on is named.

`--delete-branches` deletes a branch only where the branch of that name here has every commit it has on origin. It keeps trunk, a base, a fork's, somebody else's in the stack, and one that another open pull request or a branch here still needs, and says why. No branch here is deleted, and `git push origin BRANCH` puts one back. Where the host does not answer and one stays for that, the command that deletes it is printed.

The reason stands on each that is declined: on Bitbucket in the place it has for that, elsewhere as a comment right before. Where the host does not take that comment, nothing is declined.

Bitbucket cannot reopen a declined pull request.

## Pull requests on the host

| Command | | Safety |
|---|---|---|
| [`prs`](#murdock-prs) | Open pull requests as stacks, or every one a filter names | reads |
| [`pr`](#murdock-pr) | One pull request: read it, write it, review it | reads |
| [`threads`](#murdock-threads) | Answer a conversation on a pull request | on the host |
| [`builds`](#murdock-builds) | A pull request's CI runs, and why one failed | reads |
| [`issues`](#murdock-issues) | The tracker's tasks a pull request names, or those you name | reads |
| [`members`](#murdock-members) | Who can review, with the handle that mentions each | reads |

### murdock prs

Open pull requests as stacks, or every one a filter names.

```
murdock prs [FILTER…] [--limit N] [--json]
```

- `--limit N` — how many at most, with a filter (50)
- `--json` — print JSON, for a script or an agent

```sh
murdock prs is:merged author:@me   # what you have merged
```

### murdock pr

One pull request: read it, write it, review it.

```
murdock pr PR|BRANCH [--json]
```

- `--json` — print JSON, for a script or an agent

A branch name is its local pull request; its title, description and reviewers are the only things there to write. Once that is open, write it by its number.

```sh
murdock pr 12 approve   # approve pull request 12
murdock pr 12 comment add "Why 30 s?" --at src/cache.rs:14 --commit 3f9c2ab41d07   # a comment on a line, as read on that commit
```

| | | Safety |
|---|---|---|
| `murdock pr new [--onto BRANCH]` | Give this branch a destination, as a local pull request | undoable |
| `murdock pr conventions` | How titles and descriptions are written here | reads |
| `murdock pr PR show [--json]` | Title, description, branches and state | reads |
| `murdock pr PR title [--json]` | Its title | reads |
| `murdock pr PR title edit TEXT\|- [--now]` | Write the title | on the host |
| `murdock pr PR description [--json]` | Its description | reads |
| `murdock pr PR description edit --file FILE\|- [--now]`<br>`murdock pr PR description edit TEXT\|- [--now]` | Write the description | on the host |
| `murdock pr PR waiting [--json]` | The new title or description that waits here, beside what reviewers see | reads |
| `murdock pr PR waiting send [--over] [--yes]` | Send it now, before the commits | on the host |
| `murdock pr PR waiting discard [--yes]` | Throw it away; reviewers keep what they see | asks first |
| `murdock pr PR approve [HEAD] [--yes]` | Approve it, optionally requiring the reviewed commit | asks first |
| `murdock pr PR unapprove` | Take your approval back | on the host |
| `murdock pr PR request-changes [HEAD] [--yes]` | Ask for changes on the reviewed commit | asks first |
| `murdock pr PR send-review [--yes]` | Send the comments held back, with no verdict | asks first |
| `murdock pr PR unrequest-changes` | Take your request for changes back | on the host |
| `murdock pr PR draft on`<br>`murdock pr PR draft off [--yes]` | Mark it a draft, or ready for review | asks first |
| `murdock pr PR auto-merge HEAD --into BRANCH [--yes]`<br>`murdock pr PR auto-merge cancel [--yes]` | Merge the reviewed commit when the builds pass, or cancel it | asks first |
| `murdock pr PR checks [--json]` | What the host requires before it merges this, and what is missing | reads |
| `murdock pr PR commits [--json]` | Its commits, the oldest first | reads |
| `murdock pr PR reviewers [--json]` | Who reviews it, and what each said | reads |
| `murdock pr PR reviewers add NAME` | Ask one | on the host |
| `murdock pr PR reviewers remove NAME` | Take one off | on the host |
| `murdock pr PR reviewers rerequest NAME` | Ask one again | on the host |
| `murdock pr PR comment add TEXT\|-`<br>`murdock pr PR comment add TEXT\|- --at PATH:LINE --commit HEAD`<br>`murdock pr PR comment ID edit TEXT\|-`<br>`murdock pr PR comment ID resolve\|reopen`<br>`murdock pr PR comment ID delete [--yes]` | Add, edit, resolve or delete a comment | on the host |
| `murdock pr PR attach FILE [ALT]` | Put a picture in the description | on the host |

### murdock threads

Answer a conversation on a pull request.

```
murdock threads COMMAND …
```

| | | Safety |
|---|---|---|
| `murdock threads reply PR COMMENT TEXT\|-` | Reply under a comment's thread | on the host |

### murdock builds

A pull request's CI runs, and why one failed.

```
murdock builds PR [RUN] [--step NAME] [--log] [--full|--lines N] [--tests] [--json]
```

- `--step NAME` — one step of the run
- `--log` — the failed steps' last 80 lines
- `--full` — the whole log
- `--lines N` — how many lines of it
- `--tests` — the tests that failed
- `--json` — print JSON, for a script or an agent

```sh
murdock builds 12 --log --tests   # why pull request 12 is red
```

| | | Safety |
|---|---|---|
| `murdock builds PR rerun NAME` | Start a run again on the host | on the host |

### murdock issues

The tracker's tasks a pull request names, or those you name.

```
murdock issues PR
murdock issues KEY…
```

| | | Safety |
|---|---|---|
| `murdock issues move KEY… --to STATUS` | Move tasks to another status, on the tracker | on the host |

### murdock members

Who can review, with the handle that mentions each.

```
murdock members [QUERY] [--json]
```

- `--json` — print JSON, for a script or an agent

| | | Safety |
|---|---|---|
| `murdock members default` | Whom a new pull request asks | reads |
| `murdock members default add NAME` | Put one on the list here | local |
| `murdock members default remove NAME` | Take one off it | local |

## Artifacts and agents

| Command | | Safety |
|---|---|---|
| [`artifact`](#murdock-artifact) | Files with a change: pictures, recordings, pages, reports, anything | reads |
| [`t3`](#murdock-t3) | T3 Code threads about a change | reads |
| [`rules`](#murdock-rules) | How an agent works in this repository, as the person set it up | reads |
| [`setup`](#murdock-setup) | Set up your agents for the repositories you pick | reads |

### murdock artifact

Files with a change: pictures, recordings, pages, reports, anything.

```
murdock artifact [PR] [--branch BRANCH]
```

- `--branch BRANCH` — another branch's

One kept here has a number and stays on this computer until it is sent. One on the pull request has a name, and every reviewer sees it.

GitHub keeps the published ones itself, with every version; on Bitbucket and GitLab each is one comment of yours per name, its files put up through the artifact adapter. Replacing one asks first where no earlier version is kept, or where it is a teammate's: on Bitbucket and GitLab theirs stays beside yours, on GitHub yours becomes its newest version. Taking one off always asks. A page is read as its text here, never run.

| | | Safety |
|---|---|---|
| `murdock artifact list [PR\|BRANCH\|--branch BRANCH]` | What is on the pull request, by name, then what is kept here, by number | reads |
| `murdock artifact show NAME [PR]`<br>`murdock artifact show N [PR\|--branch BRANCH]` | One as it reads; a page as its text | reads |
| `murdock artifact add FILE [--caption TEXT] [--describe] [--branch BRANCH]` | Keep a file with the change | local |
| `murdock artifact remove N\|FILENAME [--branch BRANCH]` | Take one kept here off the list; its file stays in the store | local |
| `murdock artifact send [BRANCH\|--branch BRANCH]` | Send pictures waiting for the description | on the host |
| `murdock artifact publish FILE [--name NAME] [--commit REV] [PR] [--dry-run] [--yes]` | Put a .md or .html file on the pull request by name, or a new version of one | asks first |
| `murdock artifact unpublish NAME [PR] [--dry-run] [--yes]` | Take one off the pull request | asks first |
| `murdock artifact setup` | How HTML ones open in the app on this system, and the command that would open them inside it | reads |
| `murdock artifact storage [status]` | Where a connection's pictures and artifacts go | reads |
| `murdock artifact storage setup [CONNECTION]` | The steps for your agent to set one up, change it or take it away | reads |
| `murdock artifact storage set CONNECTION PROGRAM [--yes]` | Have a connection upload with a program | asks first |
| `murdock artifact storage clear CONNECTION [--yes]` | Take a connection's adapter away | asks first |
| `murdock artifact storage status [--connection NAME]` | Where they go or why nowhere, and what its program can do | reads |
| `murdock artifact storage downloads CONNECTION on\|off` | Put them in the repository's Downloads, or not (Bitbucket) | local |
| `murdock artifact storage put FILE [--connection NAME]` | Upload a file | on the host |
| `murdock artifact storage fetch URL`<br>`murdock artifact storage fetch NAME PR` | Fetch one, or a pull request's attachment | local |
| `murdock artifact storage attachments PR` | A pull request's attachments, and which are yours | reads |
| `murdock artifact storage allow` | Let the adapter reach what it needs to attach files | local |

### murdock t3

T3 Code threads about a change.

```
murdock t3 COMMAND …
```

| | | Safety |
|---|---|---|
| `murdock t3 thread [BRANCH]` | The thread that worked on a branch | reads |
| `murdock t3 resolve TARGET` | Have that thread resolve a conflict | leased push |

### murdock rules

How an agent works in this repository, as the person set it up.

```
murdock rules
```

### murdock setup

Set up your agents for the repositories you pick.

```
murdock setup
```

Copy the prompt from Settings › Agents and paste it into your agent in any folder.

| | | Safety |
|---|---|---|
| `murdock setup apply [KEY=VALUE]… [--agent NAME]… [--pointer FILE] [--yes]` | Save your choices and update your agents' instructions | asks first |
| `murdock setup clear [--yes]` | Clear your agent setup | asks first |
| `murdock setup share [DIR] [--yes]` | Share your setup with a team through its repository | asks first |
| `murdock setup unshare [DIR] [--yes]` | Remove the shared setup from a repository | asks first |

## What a change reaches

| Command | | Safety |
|---|---|---|
| [`intel`](#murdock-intel) | What code declares, and where a change is felt | reads |
| [`reach`](#murdock-reach) | Label and check what Reach finds | reads |
| [`frameworks`](#murdock-frameworks) | Which framework packs apply here, and why | reads |
| [`packs`](#murdock-packs) | Language packs: the grammars that colour and index code | reads |

### murdock intel

What code declares, and where a change is felt.

```
murdock intel COMMAND …
```

Built from syntax trees, not a compiler: a mention is a name that matches.

| | | Safety |
|---|---|---|
| `murdock intel entrypoints TARGET [--all] [--json]` | The routes, jobs and screens a change reaches | reads |
| `murdock intel impact TARGET [--json]` | What it declares or edits, and every place that writes those names | reads |
| `murdock intel uses NAME… [--calls] [--json]` | Every place a name is written | reads |
| `murdock intel peek NAME [--from PATH] [--at LINE[:COLUMN]] [--rev REV] [--on RECEIVER] [--here] [--fetch] [--lines N] [--json]` | A name’s declarations, most likely first. The code of a library that is not here can be fetched | local |
| `murdock intel symbols PATH` | A file's declarations | reads |
| `murdock intel doors PATH` | The front doors found in one file | reads |
| `murdock intel tree PATH [--lines A-B] [--all]` | A file's syntax tree | reads |
| `murdock intel deps [PATH] [--json]` | Where libraries' sources are, and what a file imports | reads |
| `murdock intel index [--rebuild]` | What the index holds, and the grammars | reads |

### murdock reach

Label and check what Reach finds.

```
murdock reach COMMAND …
```

| | | Safety |
|---|---|---|
| `murdock reach label REV` | A commit's doors, and what was said of each | reads |
| `murdock reach label mark REV N[,N…] real\|wrong [WHY]` | Say whether a reviewer should open them | local |
| `murdock reach label missed REV LABEL PATH [WHY]` | Write down one it should list and does not | local |
| `murdock reach label gap LABEL PATH WHY [--rev REV]` | Write down one that is not found and may stay so | local |
| `murdock reach label rename REV LABEL PATH NEW_LABEL NEW_PATH` | Keep a verdict under the name a door has now | local |
| `murdock reach label drop LABEL PATH [--rev REV]` | Take a verdict away | local |
| `murdock reach why REV N` | One door's chain, line by line | reads |
| `murdock reach check [--since REV] [--save]` | What the packs see and stopped seeing, and recall and precision over the repository's labels | local |
| `murdock reach teach [FOLDER]` | For an agent: how to teach Reach a missing door, in this clone | reads |
| `murdock reach map [--to FOLDER]` | For an agent: how to map this folder of repositories, so that any agent can say which app a commit broke | local |

### murdock frameworks

Which framework packs apply here, and why.

```
murdock frameworks [list]
```

| | | Safety |
|---|---|---|
| `murdock frameworks list` | Every pack and whether it applies | reads |
| `murdock frameworks test [NAME] [--bless]` | Run the packs' own samples | local |
| `murdock frameworks sign DIR --key FILE` | For the catalog's maintainer: sign packs | local |
| `murdock frameworks keygen` | For the catalog's maintainer: print a new key | reads |

### murdock packs

Language packs: the grammars that colour and index code.

```
murdock packs [list]
```

| | | Safety |
|---|---|---|
| `murdock packs list` | Every pack installed or built in | reads |
| `murdock packs status [--json]` | How well names in each repository can be looked up, and which of its languages are coloured | reads |
| `murdock packs fetch [--json]` | Fetch what they are missing, as the window does by itself | local |
| `murdock packs add NAME\|URL [--rev TAG] [--ext A,B] [--name NAME] [--wasm NAME] [--expect SHA256] [--yes]` | Fetch a grammar's release and show it before trusting it | asks first |
| `murdock packs install DIR [--expect SHA256] [--yes]` | The same from a directory | asks first |
| `murdock packs remove NAME[@VERSION]` | Take one out | local |
| `murdock packs use NAME VERSION\|--default` | Which version is read | local |
| `murdock packs pin NAME VERSION\|--none` | Which version this project reads | local |
| `murdock packs update [NAME] [--yes]` | Fetch newer releases | asks first |
| `murdock packs retry NAME` | Try a pack that failed to load again | local |
| `murdock packs teach NAME [--json]` | All that an agent needs to teach the app a language that nothing here reads | reads |
| `murdock packs try NAME [--json]`<br>`murdock packs try NAME --in DIR [--all] [--json]`<br>`murdock packs try NAME --tree FILE` | Try what was written for it on its sample, and read files by it once all of that passes | local |
| `murdock packs sign DIR --number N --key FILE` | For the list's maintainer: sign the list of languages in a folder | local |
| `murdock packs allow [--yes]` | Turn on Exact ⌘-click here: the languages' own tools say where a name is declared | asks first |
| `murdock packs forget` | Take that back, or say no: the window does not ask about it here again | local |

## Setup and this machine

| Command | | Safety |
|---|---|---|
| [`doctor`](#murdock-doctor) | Check git, origin, the host, tokens and the stack, and say what to fix | reads |
| [`auth`](#murdock-auth) | Connect an account, and what each one's token may do | reads |
| [`secrets`](#murdock-secrets) | Where tokens are kept | reads |
| [`repos`](#murdock-repos) | The repositories you added, and what each still needs | reads |
| [`clone`](#murdock-clone) | Clone a repository and add it | local |
| [`theme`](#murdock-theme) | Themes, and which is on | reads |
| [`bring`](#murdock-bring) | Your accounts, repositories and settings from your other computer, over Tailscale | asks first |
| [`serve`](#murdock-serve) | Let paired machines read this one | local |
| [`machines`](#murdock-machines) | This machine, and which may reach it | reads |
| [`remote`](#murdock-remote) | Machines this one is paired with, and working on them | reads |
| [`usage`](#murdock-usage) | Days used, and how every flow went | reads |
| [`refresh`](#murdock-refresh) | Have the open window read something again | local |
| [`lab`](#murdock-lab) | The app's components on sample data | local |
| [`completions`](#murdock-completions) | Print completion for a shell | reads |
| [`update`](#murdock-update) | Put the newest release in this one's place | asks first |
| [`feedback`](#murdock-feedback) | Open a new issue on GitHub about a problem or an idea, filled in | local |
| [`version`](#murdock-version) | The version and the commit it was built from | reads |
| [`help`](#murdock-help) | This list, or one command | reads |

### murdock doctor

Check git, origin, the host, tokens and the stack, and say what to fix.

```
murdock doctor [--json]
```

- `--json` — print JSON, for a script or an agent

Exits 1 when something is broken.

### murdock auth

Connect an account, and what each one's token may do.

```
murdock auth [CONNECTION] [--json]
```

- `--json` — print JSON, for a script or an agent

| | | Safety |
|---|---|---|
| `murdock auth add github\|bitbucket\|gitlab [--name NAME] [--email ADDRESS] [--workspace NAME]… [--token-file FILE\|-]` | Connect an account, or give one a new token | local |
| `murdock auth forget CONNECTION` | Ask the host again what its token may do | local |

### murdock secrets

Where tokens are kept.

```
murdock secrets [status]
```

| | | Safety |
|---|---|---|
| `murdock secrets status` | Where each token is read from | reads |

### murdock repos

The repositories you added, and what each still needs.

```
murdock repos [--json]
murdock repos DIR [--json]
```

- `--json` — print JSON, for a script or an agent

A clone in a folder that `repos add` was given is listed too, added or not. With DIR: every clone and worktree under it.

NAME is WORKSPACE/REPO, or REPO alone where only one has it. An unclear one lists what it could be.

```sh
murdock repos search foghorn   # find it on your hosts
murdock repos add ~/code/api   # a clone that is there
murdock repos add ~/code   # all clones in a folder, and what is cloned there later
murdock repos add foghorn-sync seed-drawer loft-pitch   # several at once
```

| | | Safety |
|---|---|---|
| `murdock repos list [--json]` | Every repository here | reads |
| `murdock repos search [WORD…] [--json]` | Find one on your hosts by its name | reads |
| `murdock repos add PATH\|NAME… [--connection CONNECTION]` | Add clones that are there, folders of clones, or repositories of a host to read without one | local |
| `murdock repos hide NAME\|PATH` | Take one off the list; its folder stays | local |
| `murdock repos unhide NAME\|PATH` | Put it back | local |

### murdock clone

Clone a repository and add it.

```
murdock clone NAME [DIR] [--connection CONNECTION]
```

- `--connection CONNECTION` — the account to read it with, where several could: `auth` lists them

NAME is WORKSPACE/REPO, its clone address, or REPO alone where only one has it. `github:`, `bitbucket:` or `gitlab:` before it says which host.

Without DIR it goes beside the other clones of its owner, or into the one folder that `repos add` was given. One that is cloned already is not cloned again.

```sh
murdock clone baltic-marina-guild/foghorn-sync   # beside what is cloned of baltic-marina-guild
murdock clone foghorn-sync ~/boats   # into a folder of your own
```

### murdock theme

Themes, and which is on.

```
murdock theme [show]
```

| | | Safety |
|---|---|---|
| `murdock theme show` | Every theme and the one picked | reads |
| `murdock theme set ID` | Pick one | local |
| `murdock theme clear` | Back to the default | local |
| `murdock theme new ID [--dark\|--light]` | Start a theme file | local |
| `murdock theme roles` | The colours a theme can set | reads |
| `murdock theme check [ID]` | Code colours too faint to read | reads |

### murdock bring

Your accounts, repositories and settings from your other computer, over Tailscale.

```
murdock bring [COMPUTER] [--yes]
```

- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now

Without a name it lists your computers. With one it asks there and shows a number. Nothing leaves that computer before a person says yes on it, where it shows the same number.

Nothing here is replaced without a yes. The accounts and tokens that are here stay.

Folders do not come over: it looks through the home folder, two folders down, for clones of what came.

```sh
murdock bring desk   # on the new computer, and say yes on desk
```

| | | Safety |
|---|---|---|
| `murdock bring send [NUMBER]` | Be asked where no window is open, and send it | on the host |
| `murdock bring on` | Let your other computers ask this one | local |
| `murdock bring off` | Let none ask | local |

### murdock serve

Let paired machines read this one.

```
murdock serve [--bind ADDR|--tailscale] [--port N]
```

- `--bind ADDR` — the address to listen on (127.0.0.1)
- `--tailscale` — listen on this machine's tailnet address
- `--port N` — the port

### murdock machines

This machine, and which may reach it.

```
murdock machines [whoami]
```

| | | Safety |
|---|---|---|
| `murdock machines whoami` | This machine's name and id | reads |
| `murdock machines rename NAME` | Name it | local |
| `murdock machines list` | The machines paired with it | reads |
| `murdock machines pair [--act] [--ttl MIN] [--url URL]` | Print a one-time code for a phone or another machine | local |
| `murdock machines revoke ID\|NAME` | Shut a machine out, from its next request | local |

### murdock remote

Machines this one is paired with, and working on them.

```
murdock remote [NAME]
```

| | | Safety |
|---|---|---|
| `murdock remote list` | Every paired machine, and whether it answers | reads |
| `murdock remote add URL CODE` | Pair with one | local |
| `murdock remote forget NAME` | Let go of one | local |
| `murdock remote NAME prs` | Its repositories' branches and pull requests | reads |
| `murdock remote NAME push BRANCH [--repo ID]` | Push a branch from its checkout | leased, no undo |

### murdock usage

Days used, and how every flow went.

```
murdock usage [--machines] [--json]
```

- `--machines` — paired machines' too
- `--json` — print JSON, for a script or an agent

### murdock refresh

Have the open window read something again.

```
murdock refresh [config|stack|pr|packs]
```

The word is what changed. Everything when left out.

### murdock lab

The app's components on sample data.

```
murdock lab [SCENE]
```

### murdock completions

Print completion for a shell.

```
murdock completions bash|zsh|fish
```

For bash or zsh, put `source <(murdock completions bash)` (or zsh) in the shell's rc file.

```sh
murdock completions fish > ~/.config/fish/completions/murdock.fish   # for fish, for good
```

### murdock update

Put the newest release in this one's place.

```
murdock update [--yes]
murdock update --check [--json]
murdock update --back [--yes]
```

- `--check` — only say whether there is one
- `--back` — return to the version before this one, kept beside it
- `-y, --yes[=CODE]` — carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now
- `--json` — print JSON, for a script or an agent

A release is signed, and one that does not start on this machine is never put in place.

An open window keeps running its own version until it is restarted.

### murdock feedback

Open a new issue on GitHub about a problem or an idea, filled in.

```
murdock feedback [TEXT|-] [--idea] [--json]
murdock feedback --crash [--json]
```

- `--idea` — an idea, and not a problem
- `--crash` — the report of the last crash, which a window that does not open cannot ask about
- `--json` — print JSON, for a script or an agent

It prints the address, and at a terminal opens it in the browser. An issue is public, and nothing is posted before you press Submit there.

### murdock version

The version and the commit it was built from.

```
murdock version [--about]
murdock version [--check]
murdock version [--licences]
```

- `--about` — also when it was built, whether it is a release, and the system, for a bug report
- `--check` — also prove this build can run its language packs
- `--licences` — the licences of the work of others a release carries

### murdock help

This list, or one command.

```
murdock help [COMMAND…]
murdock help --json
murdock help --markdown
```

- `--json` — every command as JSON, for an agent
- `--markdown` — the page docs/cli.md is
