<img src="brand/svg/mark-auto.svg" alt="" width="48" height="48">

# Murdock

Murdock is a PR workbench for Bitbucket Cloud, GitHub and GitLab: a desktop app for macOS and Linux, and a command line.

- **Stacks.** Split work into pull requests that build on each other. Murdock keeps them in order when one changes
  or merges: it restacks, pushes, and merges the whole stack when you ask.
- **Review.** The description, the diff, comments, builds and what a merge still needs, in one window. You can read a
  pull request without cloning its repository. 267 languages are coloured from the start.
- **Your agent.** Everything the app does has a command, so a coding agent or a script can do it too. Murdock itself
  contains no AI.

There is no Murdock server and no Murdock account. Tokens stay in your system's secret store.
[CONTEXT.md](CONTEXT.md) says what Murdock is and is not.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/src/content/docs/media/wide-dark.webp">
  <img src="site/src/content/docs/media/wide.webp" alt="A pull request in Murdock with its artifacts open beside it: a page of the new screen runs in the panel, next to pictures and a recording">
</picture>

## Install

Downloads for macOS and Linux are coming soon at [getmurdock.com](https://getmurdock.com). Until then, build it from source.

You need `git`, `cmake` and [Rust](https://rustup.rs) 1.95 or later.

**macOS.** Install the Xcode Command Line Tools, then:

```sh
./scripts/bundle.sh     # ~/Applications/Murdock.app, and the command in ~/.local/bin
```

**Linux.** On Ubuntu or Debian the first script installs the libraries the build needs. On another system, install the
same ones by its own names.

```sh
./scripts/ci-linux-deps.sh
cargo run -p murdock    # builds the app and opens it
```

The command is then `target/debug/murdock`. To open `murdock://` links and to see HTML pages attached to pull requests,
run `./scripts/ci-page-deps.sh` once and start the app with `./scripts/restart.sh`.

## First run

The app asks where your code lives, opens the page where you create a token, and lists your repositories. Tick the ones
you want, and their pull requests are there. **Open a local repository** tries it without an account.

The same from a terminal:

```sh
murdock auth add github --dir ~/code    # or gitlab, or bitbucket with --email
murdock repos search billing
murdock clone acme/billing-api
murdock doctor                          # what is set up, and how to fix what is not
```

[What a token may do](docs/permissions.md) lists the permissions each host needs. [The config file](docs/config.md) has
every setting, GitHub Enterprise Server included.

## The commands that matter

Run these inside a clone:

```sh
murdock prs                       # open pull requests, as stacks
murdock diff 12 --patch           # what pull request 12 changes
murdock comments 12               # its comments, each under its line
murdock create my-change -m "…"   # a branch on this one, from what is staged
murdock push --dry-run            # what would go up
murdock push                      # push the stack, open the pull requests that are missing
murdock sync                      # after a merge: tidy up, restack and push the rest
murdock merge --dry-run           # how the stack would merge
murdock undo                      # put back the last change to your branches
```

Restacking rewrites commits, so Murdock force-pushes stacked branches, always with a lease: a branch somebody else
pushed to is left alone. What cannot be taken back shows its plan and waits for a yes. In a script it exits with code 3
and prints the `--yes=CODE` that carries out that plan.

`murdock help` lists every command, and so does [docs/cli.md](docs/cli.md).

## Documentation

- [Every command](docs/cli.md), its flags and what it can change
- [Configuration](docs/config.md)
- [How stacks work](docs/stacking-model.md) and [how one is merged](docs/stack-merge.md)
- [The other pages](docs/README.md), mostly for work on Murdock itself

## Layout

| Folder | What it holds |
|---|---|
| `crates/core` | Hosts, git, stacks and review. No UI |
| `crates/desktop` | The app and the `murdock` command |
| `crates/bitbucket`, `crates/jira`, `crates/http` | Clients for Bitbucket Cloud and Jira, and the HTTP they share |
| `crates/page`, `crates/page-inline` | The programs that show an HTML page on Linux |
| `apps/mobile` | The iPhone app, not released yet |
| `packs` | Languages: grammars and the queries that colour them |
| `site` | getmurdock.com |

`just --list` shows the recipes for building, checking and running a checkout.

## Taking part

Bug reports and ideas are very welcome: [open an issue](https://github.com/pyyding/murdock/issues/new/choose), or choose
**Report a problem** in the app. We do not take code from others for now.

## Built with

Murdock stands on the work of others. Thank you.

**The app**

| Project | What it does here | Licence |
|---|---|---|
| [GPUI](https://www.gpui.rs), from [Zed](https://github.com/zed-industries/zed) | The UI framework the whole window is drawn with | Apache-2.0 |
| [gpui-fast](https://github.com/longbridge/gpui-fast) and [gpui-base](https://github.com/longbridge/gpui-kit), from Longbridge | The faster build of GPUI we use, and how our controls behave | Apache-2.0 |
| [Taffy](https://github.com/DioxusLabs/taffy) and [COSMIC Text](https://github.com/pop-os/cosmic-text) | Layout, and text on Linux | MIT; MIT or Apache-2.0 |
| [tree-sitter](https://github.com/tree-sitter/tree-sitter) | Parses code, for colours and for finding names | MIT |
| [Wasmtime](https://github.com/bytecodealliance/wasmtime) | Runs the parsers as WebAssembly, apart from the app | Apache-2.0 with LLVM exception |
| [resvg](https://github.com/linebender/resvg) | Draws SVGs and diagrams | Apache-2.0 or MIT |
| [pulldown-cmark](https://github.com/raphlinus/pulldown-cmark) | Reads Markdown | MIT |
| [similar](https://github.com/mitsuhiko/similar) | Compares text for the diff | Apache-2.0 |
| [ureq](https://github.com/algesten/ureq) and [rustls](https://github.com/rustls/rustls) | Requests to the hosts, and TLS | MIT or Apache-2.0; also ISC for rustls |
| [keyring](https://github.com/open-source-cooperative/keyring-rs) | Keeps tokens in the system's secret store | MIT or Apache-2.0 |

It runs `git` for everything it does to a repository. Where they are installed, it also uses [FFmpeg](https://www.ffmpeg.org) to
play recordings and, on Linux, [WebKitGTK](https://webkitgtk.org) or [WPE WebKit](https://wpewebkit.org) to show HTML pages.

**Languages**

| Project | What we took | Licence |
|---|---|---|
| 267 tree-sitter grammars | Their parsers, and often their queries. Each language's folder in [`packs`](packs) names its makers and holds their licence | MIT, Apache-2.0, BSD or ISC |
| [Helix](https://github.com/helix-editor/helix) | The queries that colour 221 languages, and the list of which grammar and which language tool goes with what. Our changed copies stay under its licence | [MPL-2.0](packs/lists/helix/LICENSE) |
| [Linguist](https://github.com/github-linguist/linguist) | What languages are called | [MIT](packs/lists/linguist/LICENSE) |
| [nvim-treesitter](https://github.com/nvim-treesitter/nvim-treesitter) | The queries that colour Kotlin and Markdown | Apache-2.0 |

**Icons, colours and fonts**

| Project | What we took | Licence |
|---|---|---|
| [Lucide](https://lucide.dev), and Feather, which it grew from | Most icons in the app | [ISC and MIT](crates/desktop/assets/icons/LICENSE) |
| [Simple Icons](https://simpleicons.org) | The marks of the hosts, Jira and most editors. The website's GitHub mark is the same drawing, a little smaller | CC0-1.0 |
| [Lobe Icons](https://github.com/lobehub/lobe-icons), [vscode-icons](https://github.com/vscode-icons/vscode-icons) and [T3 Code](https://github.com/pingdotgg/t3code) | The marks of Cursor, VS Code and T3 | MIT |
| [Primer](https://primer.style), by way of Zed's GitHub theme | The colours of the GitHub Dark theme | MIT |
| [Space Grotesk](https://github.com/floriankarsten/space-grotesk), [Arimo](https://github.com/googlefonts/arimo) and [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic) | The website's fonts | [OFL-1.1](site/src/assets/fonts/OFL.txt) |

The marks belong to their owners. Showing one does not mean its owner endorses Murdock.

**The phone app and the website**

| Project | What it does here | Licence |
|---|---|---|
| [React Native](https://github.com/facebook/react-native) and [Expo](https://github.com/expo/expo) | The iPhone app, with the system's own controls | MIT |
| [Reanimated](https://github.com/software-mansion/react-native-reanimated) | Its movement | MIT |
| [Astro](https://github.com/withastro/astro) | Builds the website | MIT |
| [Pagefind](https://github.com/Pagefind/pagefind) and [sharp](https://github.com/lovell/sharp) | The website's search, and its pictures | MIT; Apache-2.0 |

**How we work**

- [pstack](https://github.com/cursor/plugins/tree/147a2302d0e023771af7554e55251643a91e0b57/pstack) by Lauren Tan, MIT: the
  agent skills in `.claude/skills`, changed to fit this repository ([what changed](.claude/PSTACK.md), [licence](.claude/PSTACK-LICENSE)).
- [T3 Code](https://github.com/pingdotgg/t3code)'s mobile design eval gave us the idea for [our own](evals/design/README.md).

Hundreds of smaller libraries are in it too. `python3 scripts/licences.py write notices.txt` writes the name, source and
licence text of every one the desktop app carries.

## Licence

[MIT](LICENSE). The parts above that came from others keep their own licences.
