# The config file

`~/.config/<ID>/config.toml`, on every platform. On macOS too: a developer tool's hand-edited file does not
belong in `Library/Application Support`. Settings writes parts of it and keeps your comments and the rest of
the file. Everything else is written by hand. The code is `crates/core/src/config.rs`, and a test there reads
the example below, so it parses as shown.

- No file reads as an empty one, and the app then opens Settings.
- A file that does not parse is never written over. Fix it by hand first: Settings says so and saves nothing.
- A save that would not read back is refused. Two saves at once both land.
- The file is readable by its owner only, also through a symlink.
- A key it does not know is ignored.
- Top-level keys (`merge`, `places`) go above the first table. Below one, TOML reads them as
  that table's.

## An example

```toml
merge = "squash"
places = ["~/code"]

[[connections]]
name = "work"
provider = "bitbucket"
email = "you@example.com"
workspaces = ["acme-labs"]
tracker = { provider = "jira", site = "acme.atlassian.net" }
artifacts = { run = "~/bin/upload-to-s3" }

[[connections]]
name = "personal"
provider = "github"
host = "github.example.com"

[ui]
theme = "paper"
editor = "zed"
editor_width = 1400
auto_packs = false
suggestions = { pull_requests = true }

[t3]
enabled = false

[keys]
next-file = ["j", "]"]

[[repos]]
provider = "bitbucket"
connection = "work"
workspace = "acme"
repo = "webapp"
path = "/Users/me/acme/webapp"
sync = "merge"
bases = ["release/*"]
default_reviewers = [{ id = "{6f1b…}", name = "Ada Lovelace" }]
merge_picks = { strategy = "fast-forward", remove_worktree = true }
```

## Top level

- `merge`: the strategy the merge button starts on: `squash`, `merge-commit`, `fast-forward` or `rebase`.
  Case, hyphens, underscores and spaces do not matter, and `merge` and `ff` are read too. Another word is an
  error. Absent, or one the host does not offer: the first the host offers.
- `places`: folders on this computer whose clones join the list by themselves, now and later, found up to two
  folders deep. `~` is your home folder. Settings › Repositories and `murdock repos add FOLDER` write it, and it
  never goes to another computer. Whose a clone is, its remote says (`connection`, below), not the folder.
- `sends_setup`: `false` stops your other computers from asking this one for its accounts and settings
  (`multi-machine.md`). Absent: they can ask over Tailscale, and nothing goes before you say yes here.

## `[[connections]]`

An account on a host. Two accounts on one host are two entries. Settings writes them.

- `name`: what `[[repos]] connection` names. Unique among connections. Absent: the provider. A second
  account added unnamed on a host already there is named `<provider>-2` (then `-3`…); a name in use is
  refused, on adding and on renaming. A rename takes its tokens and the `[[repos]]` that named it along.
- `provider`: `bitbucket`, `github` or `gitlab`.
- `email`: Bitbucket's API token signs in with the Atlassian account's email.
- `host`: a self-hosted instance. Absent: the public host.
- `workspaces`: workspaces to list repositories from, beside those its clones show, and the only ones whose
  clones join from `places`. Bitbucket
  cannot list them for a token without `read:workspace` (`hosts.md`).
- `tracker`: the task tracker this account's pull requests name keys from, and where the change's tasks
  stand. `{ provider = "jira", site, email }`. Absent `email`: the connection's own. Bitbucket and Jira are
  one Atlassian account, so a connection on another host saves the email its Bitbucket connections agree on;
  where they name two, it is asked for.
- `artifacts`: where the pull requests' pictures and files go (`artifact-adapters.md`; `murdock artifact storage set` writes it). Absent: the
  repository's Downloads on Bitbucket Cloud, and GitLab takes them itself.
- `downloads` (Bitbucket Cloud; the tick in Settings → Artifacts, `murdock artifact storage downloads`): whether pictures and artifacts go in
  the repository's Downloads, with the token, which needs `write:repository`. Absent: `true` where the connection has no `artifacts`,
  `false` where it has. Everyone who can read the repository reads those files, and on a public repository anyone.

There is no `token`. Settings keeps it in the system's secret store (`permissions.md`), and the tracker's
beside it. With `MURDOCK_FORGE=fake`, which takes any token, a connection is saved only in a home
made for the run, never in your own. A `token` line is not read, and saving the connection takes it out. A connection whose
token the store does not give is signed out: Settings lists it as that, nothing is asked of a host through it,
and its repositories show their local branches and say so until it is signed in again.

`MURDOCK_BITBUCKET_TOKEN`, `MURDOCK_GITHUB_TOKEN` or `MURDOCK_GITLAB_TOKEN` in the environment stands, for that
run, as a connection of its host named after it, only while the file sets up no
connection of that host. It never signs in one the file has, nothing of it is saved, no repository entry is
given its name, and Settings shows it as from the environment.

## `[[repos]]`

The repositories picked in the app: their pull requests are what the app lists. The picker writes them. A
repository listed twice is read once, and a save goes to its first entry.

The app started inside a repository while nothing is picked picks that one.

- `provider`, `workspace`, `repo`: which repository. The same names on another host are another repository.
  - `provider` is absent where the remote's host did not say (an ssh alias). Then any provider's connection
    may read it.
  - `provider = "local"` is a repository with no host. `workspace` is its shared git folder, so its worktrees
    are one repository and two folders with one name are two.
- `connection`: the `[[connections]]` entry that reads it, and no other ever does. One that is gone, signed out
  or on another host is said over the list, with its fix, and the repository shows its local branches.
  Absent: the connection on the host its clone's remote names, signed in or not. Of several there, the only one
  whose `workspaces` has its workspace. Otherwise none reads it until one is chosen (Settings › Repositories).
  Adding, editing or removing a connection first writes into each entry that names none the connection it
  is read through then, so none moves to another account.
- `path`: its clone; `~` is your home. Absent until one is found or made. For one without, the home folder is looked
  through, but not the system's own folders for documents, pictures and the like, nor a cloud's.
- `hidden = true`: not opened. The entry is kept so a look through `places` does not add it again, and its
  settings stay. Hiding one with no clone left takes its entry out. Picking it again shows it.
- `sync`: how a pull request last took the new commits of its trunk, picked on the card, which is what the next does
  (`stacking-model.md` 10). `rebase` replays its commits on the trunk's tip, and the push replaces them under a
  lease. `merge` merges the trunk's tip into it, and the push only adds. Absent is `rebase`.
- `bases`: branches a stack ends at, names or globs (`release/*`): a team's `test` promoted to `master`,
  whatever it is called (`stacking-model.md` 17).
- `default_reviewers`: whom a new pull request asks, by the host's id. Read only where the host has no default
  reviewers or will not say: `members default add NAME` refuses elsewhere.
- `stack_merge`: whether a stack lands in one go, and how (`stack-merge.md`, "Setting it up"). Absent: nobody
  set it up. Merge then lands one pull request at a time, and a stack offers the setup.
  - `on`: Merge on a stacked pull request lands it and the ones under it.
  - `dismissed`: the offer was put away. Settings › Repositories still has it.
  - `commits`: `one` (absent) squashes each pull request into one commit titled like it before it lands. The
    merge is still a fast-forward, so nothing above it breaks. `every` fast-forwards the branch as it is.
  - `checked`: what the person said they checked on the host: the rules a token without admin cannot read.
- `merge_picks`: what its merge card was last sent with, which it opens on next. The app writes it. An absent
  field is the card's own default.
  - `strategy`: spelled as the top-level `merge`.
  - `remove_worktree`: whether the worktrees of the branches that merge go too, the clean ones. They stay until it is ticked.
  - `keep_branches`: whether the branches that merge stay, here and on the host.
  - `move_tasks`: the status the change's tasks move to once it has merged, in the tracker's words. Absent:
    they stay where they are.

## `[[runs_tools_in]]`

The repositories where a person turned on **Exact ⌘-click**: the languages' own tools run there and may run the project's code
(`code-intelligence.md`, "One yes for a repository"). Settings and `murdock packs allow` write them. Never read from a
repository.

- `clone`: the folder git keeps it in. It counts for its worktrees too. A repository in another one's checkout needs an entry for both.
  An entry counts only with its mark in `[[runs_own_tools]]`.
- `origin`: where it came from then. Another clone in that folder is not meant.

## `[[runs_no_tools_in]]`

The repositories where a person pressed **Not now**, or took the yes back: the window does not ask about Exact ⌘-click there by
itself. `murdock packs forget` writes them too, and a yes takes them out.

- `clone` and `origin`: as in `[[runs_tools_in]]`.

## `[[runs_own_tools]]`

The language tools of the person's own (`[tool]` in `languages/NAME/language.toml`) that they said yes to in a repository
(`code-intelligence.md`, "Its own tool"). The button on the card and `murdock packs allow` write them. Never read from a repository.

- `clone` and `origin`: as in `[[runs_tools_in]]`, which has to name the repository too.
- `tools`: each the language and the hash of its row as it was then. Another row is asked about anew.
  `* on this computer` is the mark of the yes in `[[runs_tools_in]]`.

## `[[tells_names]]`

Whose libraries' names a person let a public registry be told, where nothing in the project says that they are public
(`code-intelligence.md`, "A library that is not here"). The button on the card and `murdock intel peek NAME --fetch` write them, and
Settings › Repositories takes them back. Never read from a repository.

- `clone` and `origin`: as in `[[runs_tools_in]]`.
- `names`: the registry and the owner, `proxy.golang.org/github.com/spf13`, or the library itself where it has no owner.

## `[ui]`

How the app looks and what it opens. Settings writes most of it.

- `theme`: a theme id (`murdock theme` lists them). Absent: `paper`. One that is not there shows `paper`, or
  `github-dark` while the system asks for dark; what is written stays.
- `editor`: what **Open in …** launches: `zed` (absent), `cursor`, `vscode`, `intellij`, `webstorm` or
  `custom`. `editor_command` is what `custom` runs: `{path}` and, if it takes them, `{line}` and
  `{column}`.
- `file_list_width`: the width of the file tree beside an editor, in pixels, as last dragged.
- `editor_width`: the width of the change page's editor, centred, as its right edge was last dragged. Absent:
  1400. A narrower window gets the window's width, and a page 1600 wide or wider all of it that the message
  beside the code leaves.
- `artifacts_open`, `artifacts_width`: the artifacts panel beside a pull request's page, as it was last opened
  or closed and dragged. Absent: open in a window from 2072 wide, and as wide as the page leaves it.
- `pages_on_graphics_card = false`: on Linux, an HTML artifact's page inside the window is drawn on the
  processor. Absent: on the graphics card, which opens the card's device to what the page runs
  (`artifacts.md`, "Inside the window on Linux").
- `fetch_libraries = false`: a click on a name of a library that is not on this computer does not fetch that library's code
  (`code-intelligence.md`, "A library that is not here"). The switch is in Settings → Languages.
- `auto_packs = false`: a language pack that is not in the app is not fetched by itself when a repository or a
  change has files it would read. Today every pack is in the app, so the switch is not in Settings and this changes nothing. Only packs pinned by sha256 are ever added
  that way. A pack added by URL never is.
- `auto_update = false`: a released app does not fetch a new version by itself and put it in place when it is
  closed (Settings › Updates).
- `updates = "releases"`: a build from a checkout stops pulling and building `main` to update. A released copy
  always takes releases.
- `crash_reports`: what is done with a crash report: `ask` (absent), or `never` write one
  (`reports.md`).

Settings writes `auto_packs`, `fetch_libraries`, `auto_update`, `updates` and `crash_reports` only when they differ from the
default: picking the default again takes the line out.

- `favourites`: your repository shortcuts, `{ provider, workspace, repo }` each. They change no picks and no
  checkouts.
- `order`: your own order of the repositories, named as `favourites` are. The app writes it when you drag one, in
  the row over the list or in the repositories' menu, and when you open one that was not listed or hide one. Both
  show it connection by connection. One that comes in later is written last, and one you hide keeps its place.
  Absent: they stand as `[[repos]]` does.
- `suggestions`: what is suggested to you (Settings › Suggestions). Settings writes a pick that is the default
  too, so it outlives a change of the default. All are off until they are `true`.
  - `branches`: branches with no pull request are in the list, and new ones are offered one.
  - `pull_requests`: a branch with fresh commits and no pull request is offered one.
  - `remove_worktrees`: a merged branch still checked out in a worktree is offered its removal.

## `[t3]`

What is handed to the T3 Code threads on this machine (`ui-flow.md`, "T3 Code").

- `enabled = false`: nothing of T3 Code is shown and nothing is handed to a thread. Absent: on.

## `[keys]`

What each shortcut is bound to, by action name (`ui-flow.md`, "Shortcuts"). A value is one keystroke or a list
of them. An action named here loses its default keys, and another that had one of these loses that one.
`murdock doctor` says what in it cannot be done.

## Other tables

- `[review]`: how change pages read for you, over each repository's `.murdock/review.toml` (`review.md`).
- `[workflow]`: how your agents work in the repositories you picked (`agent-setup.md`).
- `[checks.<name>]`: the analysers `murdock check` runs (`review.md`).
