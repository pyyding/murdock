# Pull requests on the host (command line)

Reading and writing one pull request on the host: its text, verdicts, drafts, reviewers, comments and
pictures; conversations; builds; the tracker's tasks; the team's handles; how titles are written here.

## Sub-features

- `prs`: `prs`, `prs --json`.
- `pr-read`: `pr N`, `pr N show`, `pr N title`, `pr N description`, `pr N checks`, `pr conventions`.
- `pr-write`: `pr N title edit TEXT`, `pr N description edit TEXT`, `pr N draft on|off`, `pr N attach FILE ALT`.
- `verdicts`: `approve`, `unapprove`, `request-changes`, `unrequest-changes`, `send-review`, `auto-merge`.
- `reviewers`: `reviewers`, `add NAME`, `remove NAME`, `rerequest NAME`.
- `comments`: `comment add TEXT [--at PATH:LINE --commit HEAD]`, `comment ID edit|resolve|reopen|delete`.
- `threads`, `builds`, `issues`, `members`, `pr new`.

## How to get to it (user POV)

- A terminal; an agent reading a change (`docs/README.md`, "Reading a change").

## Driving it with vm

Preconditions: baseline, billing-api. Each command is its own process on the fake host.

| Action | Command | Observe |
|---|---|---|
| Read | `prs --json`, `pr 1`, `pr 1 show`, `pr 1 title`, `pr 1 description`, `pr 1 checks` | #1's text; Bitbucket "does not say what it requires" |
| Write | `pr 2 title edit "…"`, `pr 2 description edit "…"`, `pr 3 draft on`, `pr 4 draft off` | "#2: title saved", "#3 is a draft" |
| Verdicts | `pr 2 approve`, `pr 1 unapprove`, `pr 1 request-changes`, `pr 2 unrequest-changes`, `pr 1 send-review` | Approved; taken back; Changes requested; "there is nothing to send" |
| Reviewers | `pr 1 reviewers`, `… add "Aino Laine"`, `… remove "Carla Mendes"`, `… rerequest "Jonas Berg"` | the list each time; rerequest refused on Bitbucket |
| Comments | `pr 1 comment add "…"`, `… --at src/limits/plans.rs:8 --commit FULL_HEAD`, `comment 1001 edit "…"`, `1002 resolve`, `1002 reopen`, `1001 delete` (exit 3) then `--yes=CODE` | ids, states |
| Picture | `pr 1 attach ../../before.png Before` | an images URL on the fake host |
| Conversation | `threads reply 1 1002 "…"` | replied as comment #1003 |
| Builds | `builds 1`, `builds 1 deploy-preview --log` | passed test, lint; running deploy-preview |
| Tasks, people | `issues 1`, `members`, `pr conventions` | PAY-412 In Review, PAY-411 Done; handles; the rules |
| Local PR | `pr new`, then `undo` (exit 3), `undo ID --yes=CODE` | a destination, then put back |

## Gotchas

- `approve` and `request-changes` ask (exit 3) only when comments are held; with none they act at once. By design.
- `send-review` needs held comments, which the window makes (`comment-verdict.md`); here only its "nothing to send" path runs.
- `auto-merge` ("unavailable here") and `reviewers rerequest` are refused by the Bitbucket fake: host limits, not failures.
- `--at PATH:LINE --commit HEAD` needs at least 12 characters of the head.
- A write is proved by a second command that reads it.
