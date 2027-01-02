# What a token may do

One table in core (`crates/core/src/forge/access.rs`, `NEEDS`) lists every action Murdock
takes on a host, with the Bitbucket scope, the GitHub permission and the repository role it
needs. The buttons, Settings › the connection, `murdock auth`, which prints it, and the scopes a new token is asked
for (**Copy scope names**) all read it. Start CI and Read merge rules are extras: listed, not asked for.

Read merge rules is the one most tokens lack. Without it every merge strategy is offered and the
host may refuse one, which is why the merge card links the repository's settings pages instead.
`write:repository` also allows pushing code. Murdock never pushes with a token: every push is the person's own `git`, with
their SSH key or credentials. Without Carry builds, a stack merge on a branch that requires passing builds waits for a restacked
pull request's real build: the head is pushed again without `[skip ci]`, and the run says why.

## Disabled only when certain, always with the reason

- **Bitbucket** says which scopes a token has: on any answer with `X-OAuth-Scopes`, and in the
  `granted` list of every 403. It says the account's role on a repository
  (`/user/workspaces/{workspace}/permissions/repositories`, read at `warm`). Once it has said, an action whose scope
  is not granted, or whose role is above the account's, is disabled with a tooltip such as
  *Your token has no write:pullrequest scope · Settings*. Until it has said, the action is
  **not tried yet** and stays live.
- **GitHub** does not say what a fine-grained token may do. An action stays live until GitHub
  refuses it once (a 403 that is not a rate limit). From then on it is disabled in that
  repository the same way: *GitHub refused this token in acme/app: it needs Pull requests: Read
  and write · Settings*. GitLab is read the same way. Of a picture (Add pictures) a 401 and a 404 count as well:
  GitHub hides a repository that may not be written to.
- **A refused merge** (2026-12-18) is kept only where the host spoke of the token. Who may merge is
  decided per branch, so any other refusal is shown for that press and kept nowhere, and the button stays
  live. What a branch asks is said before the press, by its rules (`merge-rules.md`). Each adapter knows its
  host's words (`refuses_the_token`); an answer it does not know is never read as the token's.

  | Host | The token may not | The branch does not let you |
  |---|---|---|
  | GitHub | 403 [`Resource not accessible by …`](https://docs.github.com/en/rest/using-the-rest-api/troubleshooting-the-rest-api) | [405](https://docs.github.com/en/rest/pulls/pulls#merge-a-pull-request) `You're not authorized to push to this branch` |
  | GitLab | 403 [`insufficient_scope`](https://docs.gitlab.com/api/rest/authentication/), or a fine-grained permission by name | [401](https://docs.gitlab.com/api/merge_requests/#merge-a-merge-request) while `/user` still answers |
  | Bitbucket | 403 with the missing scope in `error.detail.required` | `Merging a pull request requires write access to the destination branch`; its status is not documented |
- **A refusal holds for an hour** (2026-12-18, `REFUSED_FOR`). It is kept so that a button known to fail is
  not pressed for nothing, and while it is off nothing here could find out that the right was given
  meanwhile. After the hour the button is live again and the next press asks. Nothing asks by itself, so it costs
  the host one request an hour at most, and none where nobody presses.
- **A refusal counts in the repository it was said in**, on every host (2026-12-14). The token may
  not have been made for that repository, or the account may only read there, and neither is so of
  the next one, where the action stays *not tried yet*. Only what the host says about the token as
  a whole, its scopes on Bitbucket, disables an action in every repository. A refusal of a call
  about no repository counts for the connection.
- Nothing is hidden, and nothing is disabled on a guess. A scope that implies another counts as
  it (`covers`), so a missing implication can only leave a button live.

A 401 on a write can mean the host refused that action. The three host clients check
`GET /user` afresh. Only another 401 confirms that the token was rejected. An account
the token lacks permission to read, or no answer, proves nothing about expiry. The original
write fails once and is never retried. A GitHub rate limit counts against neither access nor expiry.

A 403 on one action but a merge is that permission missing, kept against the action and the repository. It does
not expire the whole connection (`expiry`). Only a refusal of Read pull requests, which everything else
rests on, does. A success clears an earlier refusal in that repository. Saving the connection in Settings
forgets everything learnt, because a GitHub token's permissions are edited in place and Save
is how a refusal is lifted before its hour is over. `murdock auth forget CONNECTION` does the same by hand.

What is learnt is kept in `~/.config/<ID>/machine/access.json`, so the CLI and the app agree.

A refusal is told where the action is and stays findable with the connection, naming the repository it was said in. `murdock auth
[CONNECTION] [--json]` prints the whole table. In the JSON, `refused_in` names the repository of a refusal, so an action can be listed
more than once.

Try it on the fake host: `MURDOCK_FAKE_FAIL="approve=403 no write:pullrequest"` makes the first
Approve be refused. After that it is disabled in that repository for an hour.

## Where a token is kept

In the Keychain on macOS and the Secret Service on Linux, never in `config.toml` (`core/secrets.rs`):
all of them in one item, so macOS asks once (`docs/release.md`, "The keychain"). A machine with
neither uses `~/.config/murdock/secrets.toml`, mode 0600. `MURDOCK_SECRETS=file|keyring` picks one
by hand; `keyring` only for the app in its own home. `murdock secrets` says where each token is read from, and why the store refused, if it
did. A token written in `config.toml` or `remotes.json` is not read.
