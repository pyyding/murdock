# The window and the command line

`scripts/design-ratchet.sh` (2 s) holds sizes, spacing, dialogs, tab order, text fields, tooltips, layers and
scrolling, and says what to use.
Where the values live: `docs/design.md`. What words and states mean, and when to ask: `docs/ui-flow.md`.

## The window

- Draw every menu, select and picker with `crate::menu`, whose keys, place and motion are the kit's, and hang a
  card that a press closes with `ui::popover`. Every other list asks
  `murdock_kit::list` where a key goes.
- Closed, a dialog or a menu is still drawn while it leaves: hold what it is about in `dialog::Held`, and what it reads
  off the page in `popup::Kept`.
- In a dialog, a button that Enter presses as it opens, though it is not its primary one, `answers()`.
- What is pressed as a whole is a `ui::button` or stands in `ui::control`, which gives it Tab, Enter, Space and the
  ring. A field's label `field::names` it.
- A hover card whose owner the keyboard can stand on also opens by a key.
- Call `crate::frames::notify(cx)`, not `cx.notify()`. Do no git, HTTP or file reads while drawing.
- Try a new component in the lab first (`just lab`; `just up lab` unseen; `just lab-shots` for pictures), then move
  it into the app.
- See a change unseen with `just up`, then `open`, `x`, `shot`, `record` and `down` (`just --list`). On macOS:
  `scripts/demo.sh`.
- To show a failure or a teammate's comment, set `MURDOCK_FAKE_FAIL` or `MURDOCK_FAKE_SAYS` before `just up`
  (`docs/ui-flow.md`). `MURDOCK_SANDBOX=no-repository` or `no-prs` makes an empty home of `scripts/sandbox.sh`.

## The command line

- Add commands and flags in `src/cli/spec.rs`, then run `MURDOCK_BLESS=1 just test --bin murdock -- cli::` to
  rewrite `docs/cli.md`.
- A command that cannot be undone says its whole plan, with the commits, to a `safe::Plan` and calls its `ask`
  (`src/cli/safe.rs`), and gets its case in `oracle_cli_yes`.
- One that moves branches is registered with `moves(…)`, or like `sync` calls `safe::moving` for each pass. One that
  tells the host what no push takes back calls `told`.
