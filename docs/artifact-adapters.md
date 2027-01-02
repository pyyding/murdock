# Artifact adapters

A pull request's pictures and files go wherever you like. Where they go with nothing set up:

| Host | Pictures and an artifact's page |
|---|---|
| Bitbucket Cloud | the repository's Downloads (below) |
| GitLab | GitLab takes them itself, always |
| GitHub | github.com takes pictures and recordings itself, and keeps a page as the pull request's own artifact |
| GitHub Enterprise Server, a Bitbucket server | nowhere, until the connection has a place of its own |

A connection can name an **artifact adapter**, a program of your choice: it puts a file up (answering the
address to write in markdown) and reads back the addresses it claims. It goes first, and where it fails nothing
is sent elsewhere. One answer, `artifact_files/goes.rs`, says where a connection's files go or why nowhere; Settings, the
picture button, the first run, `murdock artifact storage` and the upload all read it. The code is `crates/core/src/artifact_files/`.

## Your agent sets one up

Settings, under Artifacts, has a prompt per connection to paste into a coding agent. It has the agent run
`murdock artifact storage setup CONNECTION`, which prints how the connection stands and the steps: what to ask, the plan
to show, a program for S3, and how to try it. The steps are the text of `skills/murdock-artifact-adapter/SKILL.md`,
so an agent with no skill installed follows the same ones; `artifact_files/setup.rs` fills in the names.

- The program goes to `~/.config/murdock/artifacts/CONNECTION`. Keys stay out of it: it uses a sign-in the person's own
  tools have.
- `murdock artifact storage set CONNECTION PROGRAM` writes the `artifacts` line, and `murdock artifact storage clear CONNECTION`
  takes it out again, with the program if it is the one at that path and no other connection runs it. Both print a plan and wait for its
  code. `set` starts the program first, and writes nothing if it does not answer `hello` with a `put`.
- A picture shows on the host only if the reader's browser can open its address: a public address, one signed for
  at most 7 days, or one on a network the reader is on.

## Choosing one by hand

```toml
[[connections]]
name = "work"
provider = "bitbucket"
artifacts = { run = "~/bin/upload-to-s3 shots" }       # a program murdock starts per request
# artifacts = { socket = "/run/user/1000/up.sock" }    # one already listening
# artifacts = { run = "…", identity = "{account-id}" } # refuse answers made as anyone else
# artifacts = "none"                                   # no adapter, and no Downloads unless `downloads = true`
```

`murdock artifact storage` prints where the files of the current repository's connection go, and what its adapter said in
`hello`; `murdock artifact storage put FILE` and `murdock artifact storage fetch URL` try it by hand, and
`murdock artifact storage fetch NAME PR` reads an attachment as the host has it now. With `--connection NAME`,
`artifact storage status` and `artifact storage put` run from any folder. A program is started with the `PATH` of the login shell, but with nothing
else a terminal exports.

## The protocol (version 1)

One JSON object per line each way: over a Unix socket, or on a command's stdin and the first
line of its stdout (the command is started per request; stderr is shown when it answers
nothing). Every request has `v` and `op`. Every answer has `ok`; a refusal has `kind` and
`error` (words a person reads).

| op | request | answer |
|---|---|---|
| `hello` | — | `name`, `ops` (which of these it does), `serves` (address patterns, `*` = one path segment), `forges` (empty = any), `max_bytes` |
| `whoami` | — | `identity: {id, name?}`, `blocked?` (what the person has to allow first) |
| `put` | `scope: {forge, workspace, repo, pr?}`, `name`, `type`, `data` (base64) | `href`, `identity?` |
| `get` | `url` | `type`, `data`, `identity?` |
| `attach` | the same as `put`, with `scope.pr` | `href` where the attachment has an address, `identity?` |
| `attachments` | `scope` with `pr` | `attachments: [{name, mine}]`, `mine` null where the host names no uploader; `identity?` |
| `attachment` | `scope` with `pr`, `name`, `by?` | `type`, `data`, `identity?`; of the file the account `by` put up, never another's |
| `detach` | `scope` with `pr`, `name` | `identity?`; one that is gone already is off |
| `signin` | — | opens the host's sign-in where the adapter signs in |
| `allow` | — | opens the page where the person allows what `blocked` names |
| `reload` | — | reads its own files again |

`put` is for a file shown inside text: a description's picture or recording. `attach` is for a
file of the pull request's own, an artifact's page or a diagram's picture (`docs/diagrams.md`): the host's attachment, where it has one. On
Bitbucket an attachment has no address, as it opens in a panel on the pull request's own page. So
Murdock gives the file a name made of its contents (`Chart-0a1b2c3d4e5f60718293a4b5c6d7e8f9.html`, `artifact_files/attached.rs`),
`attach` answers no `href`, and `attachment` and `detach` go by that name. The same name is the same
file, so an `attach` sent again after an answer that never came puts up nothing twice. `detach` takes off only
what the host says this account put up; under a name with a file of no known uploader it takes off nothing.
Murdock waits 120 s for an `attach` and 60 s for the rest. Change nothing after that.
`scope.forge` is `bitbucket`, `bitbucket-server`, `github` or `github-enterprise`. `kind` is one
of `unreachable`, `signed_out`, `wrong_identity`, `not_allowed`, `unsupported`, `too_big`, `other`; Murdock
reads an unknown kind as `other`.

What Murdock guarantees on its side:

- It only asks `get` for an `https://` address the adapter claims in `serves`, and never one with `..`,
  `?`, `#`, `%2e`, `%2f` or `\` in it: a description is written by whoever opened the pull
  request, and nothing in it is fetched with the reader's session unless it is the adapter's.
- What comes back for an `attachment` is checked against its name: other bytes are refused.
- An address from `attach` with a `?` or `#` in it is refused: a download link carries its reader's
  token, and the address goes in a comment.
- `attach` and `detach` ask `whoami` first where an identity is expected, so neither is done as
  someone else.
- With an expected identity (`identity` in the config), an
  answer without that identity is refused, and a line over the app's list says who is signed in.
  `signed_out` raises the line too. Its **Sign in** sends `signin`; for a program without `signin` in its `ops`
  **How to sign in** shows the `error` it gave, so name the command to run in it. **Later** hides the line
  until the problem is solved and comes back, or the app starts again; an upload still says it failed.
  With no identity expected, a program that does `whoami` is asked whether it is over; without it, the next `put` tells.
  `not_allowed` raises none: the person is asked where they tried, in the artifacts panel or by `murdock artifact storage allow`,
  and both send `allow`.
- An artifact's page goes the first way that takes it: the adapter's `attach`, then its `put`, then
  the repository's Downloads where the connection uses them. A picture goes the same way from `put` on. A refusal of the file
  (`unsupported`, `too_big`) hands it to the next; any other stops, and nothing is sent. When none
  takes it, the artifact's comment holds the text alone (`docs/artifacts.md`).
- Fetched files are cached by address (`~/.cache/murdock/pictures`); a file just put up is
  cached from the local bytes, never fetched back.

## Artifacts

The app loads no address by itself, a public one either: a description is written by whoever opened the pull
request. It draws its own copy of what was put up here, or what `get` brings for an address in `serves`, and shows a
link for any other. So an adapter that only does `put` shows pictures on the host's page, and in the app to the one
who put them up.

## Downloads

```toml
[[connections]]
name = "work"
provider = "bitbucket"
downloads = false     # `murdock artifact storage downloads work off`, or the tick in Settings → Artifacts
```

On Bitbucket Cloud pictures and artifacts go to the repository's Downloads with the connection's token, which needs
`write:repository`, unless `downloads = false` or the connection has a place of its own. With a place of its own,
`downloads = true` sends there what that place refuses. **Everyone who can read the repository can open
those files, and on a public repository anyone.** They stay after the pull request closes. To take one back, delete it on
Bitbucket, under Downloads.

- **Names:** an artifact's page is `pr{N}-{name}-{hash}.{ext}` and a picture `{name}-{hash}.{ext}`, as a picture may go up before its
  pull request has a number. The hash is of the contents, so a file sent again never replaces another.
- **Read back** with the reader's own token, for this repository's Downloads only. The token goes to Bitbucket, never
  to where Bitbucket keeps the file.
- **Replacing** an artifact deletes its earlier page there, and removing it deletes its page, unless another
  artifact on the pull request links the same file; both plans name the file. A comment write the host surely refused
  deletes the page just put up; one that timed out, and may have landed, keeps it and names it.
- **Free plan:** Downloads answer 402 there to every call, a read too. One read per workspace tells, when a page or
  Settings opens, and the answer is kept for an hour.
- **Nowhere to go** (Free plan, a token without the scope, off): a picture is refused where it is added, with the reason and the
  button that helps, and an artifact goes up as its text.
