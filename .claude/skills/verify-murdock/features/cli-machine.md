# Setup and this machine (command line)

Is the setup right, where tokens are, the repositories, themes, the browser link and media, how much
was landed, telling an open window to read again, shell completions, updates, feedback and crash
reports, the version and help.

## Sub-features

- `health`: `doctor`, `auth`, `secrets`, `repos`.
- `look`: `theme`, `theme check`.
- `links`: `browser status`, `media status`.
- `usage`, `refresh`, `completions bash|zsh|fish`.
- `update --check`, `feedback TEXT` (plan), `feedback --crash`, `version`, `help`, every `--help`.
- `clone NAME`, `auth add`, `browser install`, `update` (reach the network).

## How to get to it (user POV)

- A terminal; Settings shows the same (`settings.md`).

## Driving it with vm

Preconditions: baseline, billing-api.

| Action | Command | Observe |
|---|---|---|
| Health | `doctor`, `auth`, `secrets`, `repos` | version, "no host connected", branch, origin, host reads acme/billing-api: 4 open; store secrets.toml; three repositories |
| Look | `theme`, `theme check` | paper and the built-ins; pairs moved until they read |
| Links | `browser status`, `media status` | not linked; "no connection reads this repository" |
| Usage | `usage` | pull requests and stacks merged |
| Refresh | `refresh` | "no Murdock window is running here" (or the open window reads again) |
| Shells | `completions bash` | a `complete -F _murdock murdock` script |
| Update | `update --check` | "a build from a checkout, which `just update` updates" |
| Feedback | `feedback "…"`, `feedback --crash` | "this build was given nowhere to send feedback" (a debug build) |
| Help | `version`, `help`, `feedback --help`, `clone --help`, `lab --help`, `auth --help`, `secrets --help` | usage text, exit 0 |

## Gotchas

- `media status` fails here because the fake host needs no connection; that is the world, not the product.
- A release build's `feedback` without `--yes` prints what it would send; never pass `--yes` in a run: it sends to the real site.
- Not driven, they reach the network: `auth add`, `clone`, `update`, `feedback --yes`, `browser install`.
