# Settings

Settings: a nav of sections (Accounts, Code, Agents, Preferences, Activity) with each one's current
value, a search box, and each section's page. Changes save to the config at once.

## Sub-features

- `links`: every `murdock://settings/NAME` opens its section. NAME is connection, repositories,
  languages, artifacts, agents, t3-code, appearance, editor,
  pull-request-page, suggestions, updates, feedback, usage, requests, developer.
- `change`: picking a theme repaints at once and writes `ui = { theme = "…" }` to the config.
- `search`: `/` then a word filters the nav.
- `onboarding`: the nav's Onboarding · show again (`first-run.md`).

## How to get to it (user POV)

- The gear in the bottom left corner; a `murdock://settings/NAME` link; "Open settings" on a toast.

## Driving it with vm

Preconditions: baseline; `$V up`.

| Action | Command | Observe |
|---|---|---|
| Every section | `for s in connection repositories …; do VM_PAUSE=2 $V open "murdock://settings/$s"; $V shot settings-$s; done` | each page's title matches its name (usage is "How it's going", requests is "Host requests") |
| Change | `$V open murdock://settings/appearance; $V key Down Down Down Down Down; $V shot settings-20-dark` | GitHub Dark ticked, the window dark |
| Saved | `$V sh settings-21-config -- grep theme "$HOME/.config/murdock/config.toml"` | `ui = { theme = "github-dark" }` |
| Read back | `$V cli settings-22-theme -- theme` | `theme  github-dark` |
| Search | `$V key slash; $V type editor; $V shot settings-23-search; $V key Escape Escape` | the nav shows Editor and its editors |
| Put back | `$V open murdock://settings/appearance; $V key Up Up Up Up Up` | Paper |

## Gotchas

- Put the theme back: later shots compare against a light window.
- Connection offers buttons that reach a real host; open it, do not press them.
- Languages are fetched from github.com. `MURDOCK_PACKS_HOST=http://127.0.0.1:PORT` on `$V up` and `$V cli` asks a server
  of yours instead, at `/github.com/…` and `/raw.githubusercontent.com/…`; one that answers 503 shows a failure.
