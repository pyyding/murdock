<img src="brand/svg/mark-auto.svg" alt="" width="48" height="48">

# Murdock

Murdock is a PR workbench for Bitbucket, GitHub and GitLab. Its focus is Bitbucket and modern forge DX: PR stacking, inline artifacts and usability on mobile.

It has no AI dependencies or features, and no code tours. Your agents review the code and you don't read it anyways. You can tho, it has excellent code support.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/wide-dark.png">
  <img src="docs/media/wide.png" alt="A pull request in Murdock with its artifacts open beside it: a replay of four stormy minutes runs in the panel, with two more pages to try above it">
</picture>

## How it's built

It was initially built to bring PR stacking to Bitbucket, and Bitbucket is the part I use daily. GitHub and GitLab work too and are tested against real sandbox repos, but I don't use them daily.

It started with PR tours, agent reviewers and so on. But because we don't read code anymore, all of this agent mambojambo got ripped out.

Claude wrote the whole thing. The UI is still rough and could be much better. I clean it up daily, but it's early and I'm trying to figure out how devs will review PRs in 2027. Soon we probably won't even do that.

## Why another one

There are lots of similar tools with different focuses:

| | Focus |
|---|---|
| [Graphite](https://graphite.com) | PR stacking and AI review, on GitHub only |
| [GitButler](https://gitbutler.com) | Changing git history, by hand or by agent |
| [nit](https://nit.sidwebworks.com) | Reviewing code in the browser |
| [px0](https://px0.ai) | Reading and reviewing code with your agent beside it |
| **Murdock** | Bitbucket, artifacts, PR stacking and digesting PRs nicely. Not the code part |

## What it focuses on

- **Artifacts.** Its main strength is showing them big, on the PR's home page and in the wide screen layout. Pictures, recordings, diagrams, and interactive HTML with JS and all, so your agent can put a working prototype right in the PR and you click around in it.
- **PR stacking.** Also on Bitbucket, which has no stacks of its own.
- **Digesting PRs.** What it does, how it looks, who approved it, what the builds say and what's still missing before you can merge, all on one page. On your iPhone too, once that app is released.

You can also check your unpushed work as a local PR, or open a project and browse the code. Cmd-click works for most languages. If yours doesn't, ask your agent to write a pack.

There is no Murdock server and no Murdock account. Tokens stay in your system's secret store.

## Artifacts in Bitbucket

Murdock has the same pitfall every Bitbucket client has: Bitbucket has no public API for PR attachments. The usual recommendation is to use the Downloads API, and that's the default here too.

It has serious downsides. Anything uploaded in Bitbucket's own UI won't show in Murdock, and your project's Downloads section will become a graveyard of artifacts.

But you can [write an adapter](docs/artifact-adapters.md) for PR artifacts, so ask your agent to plug any source into it.

## Cross-repo impact

Change an API in one repo and something in another can break. [Reach](https://getmurdock.com/docs/reach) shows which routes, jobs and screens a change touches, and your agent can map all your repos to find what calls them. Use it to make your local reviewer nicer, or build your own guardrails on it.

## With T3 Code

I use it together with [T3 Code](https://github.com/pingdotgg/t3code) and you can go both ways. A PR in Murdock links to the T3 threads that built it. And your agent can post a web link in the chat that opens the PR in Murdock: `murdock link 12 --web`.

It's even nicer if you make a custom frontend that opens `murdock://` links, then you skip the browser.

## Install

Downloads for macOS and Linux are coming soon at [getmurdock.com](https://getmurdock.com). Until then, build it from source.

You need `git`, `cmake` and [rustup](https://rustup.rs), which fetches the Rust this is built with (`rust-toolchain.toml`).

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
murdock auth add github                 # or gitlab, or bitbucket with --email
murdock repos search foghorn
murdock clone baltic-marina-guild/foghorn-sync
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
murdock push                      # push this branch, open the pull requests that are missing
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

## Built with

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
