---
title: Add a language Murdock does not colour yet
nav: Add a language
description: 278 languages are in the app. For any other, give Murdock the GitHub repository of its parser, or have your coding agent teach it from one prompt.
section: setup
order: 5
covers:
  - "docs/code-intelligence.md#how-a-language-gets-here"
  - crates/core/src/intel/pack_source.rs
  - "docs/code-intelligence.md#a-language-the-person-taught"
---

Murdock colours 278 languages from the start. They are in the app, so nothing is downloaded for them and there is nothing to set up. A language it does not know stays plain text, and you can add it yourself.

See where yours stand in Settings › Languages, or in a terminal:

```sh
murdock packs status
```

```text
baltic-marina-guild/foghorn-sync  Go by name
Local/hut-firewood                Python by name · AsciiDoc by word
Local/loft-pitch                  Rust by name
Local/seed-drawer                 TSX and TypeScript by name

here       go           8 files in baltic-marina-guild/foghorn-sync
here       markdown     3 files in baltic-marina-guild/foghorn-sync, Local/loft-pitch, Local/seed-drawer
here       python       1 file in Local/hut-firewood
here       rust         1 file in Local/loft-pitch
no parser  AsciiDoc     1 file in Local/hut-firewood
```

The first lines say what a click on a name gives you in each repository. The same line is in Settings › Repositories.

- **Exact**: the language’s own tool says which one it is.
- **Ready**: the language’s own tool is there and has not answered a click in this repository yet.
- **By name**: Murdock lists what is declared under that name.
- **By word**: Murdock cannot read the language, so it lists the lines the name is written on.

`no parser` means that nothing Murdock knows reads the language. A language that is not listed at all is one it has not heard of.

A repository says ready once you turn on [Exact ⌘-click](/docs/review#jump-to-a-declaration) for it, and exact after the first click that the tool answered. If a tool stopped, the line says why. The tools Murdock downloads for that get a line of their own.

## What a language is made of

A language is a small folder called a language pack. It holds a [tree-sitter](https://tree-sitter.github.io/) parser and the rules that give each part of the code its colour. Many editors use the same parsers, so most languages have one already.

The parser is WebAssembly. It gets the code it is to read, and can reach neither your files nor the network.

## Have your agent add it

Copy this prompt into Claude Code, Codex or another agent, with your language in it.

```prompt Add a language
Add Clojure to Murdock.

1. Find the GitHub repository of its tree-sitter parser, one its makers keep up. Tell me which one and why.
2. Run `murdock packs add URL`. Show me what it prints and wait for my yes before you add it.
3. If the repository has no .wasm file in its releases, make a folder with three files instead: `parser.wasm` from `tree-sitter build --wasm`, the parser's `highlights.scm`, and `pack.toml` with format = 1, name, version, grammar, extensions and parser_sha256. Run `murdock packs install FOLDER` and wait for my yes again.
4. Check with `murdock packs list` that it is read.
```

## Have your agent teach it

No parser anywhere, or a language only your team writes? Your agent can teach Murdock to read it.

```prompt Teach a language
Teach Murdock to read Tally, the language of the .tly files here.

1. Run `murdock packs teach tally`. It prints everything you need. Follow it, and look at real files first.
2. Run `murdock packs try tally` until it passes, then `murdock packs try tally --in .` and read what it finds.
3. Tell me what has colours, which names are found and what is not.
```

The agent writes one folder in `~/.config/murdock/languages` on your computer. Murdock sends none of it anywhere. An open window has the colours as soon as the try passes, and a click on a name says **by name**.

If the language has a language server, the agent can name that too. Murdock tries it on a sample that the agent wrote. A server you do not have can be named by its download address and its `sha256`: then Murdock downloads it and runs it for that try, and the agent is told to ask you first. In a repository it runs only after you said yes there, on the card of a name or with `murdock packs allow`. The question shows what would be started and the settings it gets. When that is changed, Murdock asks you again.

To take it all out: **Remove** in Settings › Languages, or `murdock packs remove tally`.

## Add it from its repository

Look for `tree-sitter-` and the name of your language on GitHub. Then:

```sh
murdock packs add https://github.com/baltic-marina-guild/tree-sitter-tide
```

Murdock shows what it found and changes nothing:

```text
pack     tide 0.4.1
claims   .tide
from     https://github.com/baltic-marina-guild/tree-sitter-tide at v0.4.1 (e3c9cf368f68)
reads    colours and declarations
source   UNKNOWN: not in Murdock's catalog; read the repository before you trust it
```

`UNKNOWN` is there because nobody at Murdock has read that repository. If you trust it, run the command again with the `--yes=CODE` it printed.

The repository needs a release with a `.wasm` file, and a file `highlights.scm`.

| It says | Do |
|---|---|
| it does not say which files it reads | Name the endings: `--ext tide,tides` |
| the release has several parsers | Name one: `--wasm NAME` |
| there is no release or no `.wasm` | Make one from a folder, below |
| there is no highlight query | Make one from a folder, below |

## Make one from a folder

For a parser without a release, or one of your own. You need the [`tree-sitter` command](https://tree-sitter.github.io/tree-sitter/creating-parsers/1-getting-started.html).

1. In the parser's repository, run `tree-sitter build --wasm -o parser.wasm`.
2. Put `parser.wasm` in a new folder with the parser's `highlights.scm`. If it has none, write one: [how colours are written](https://tree-sitter.github.io/tree-sitter/3-syntax-highlighting.html).
3. Add a file `pack.toml`:

```toml
format = 1
name = "pilotbook"
version = "1.0.0"
grammar = "pilotbook"
extensions = ["pilot", "pilotbook"]
parser_sha256 = "…"
```

`grammar` is the name the parser gives itself. `parser_sha256` is what `shasum -a 256 parser.wasm` prints. An extension that starts with a capital is a whole file name, such as `Dockerfile`.

Then add the folder:

```sh
murdock packs install ./pilotbook
```

It shows the pack and asks for the same yes. To follow names in the code too, add the parser's [`tags.scm`](https://tree-sitter.github.io/tree-sitter/4-code-navigation.html) to the folder and `indexed = true` to `pack.toml`.

## Change or remove one

```sh
murdock packs list
murdock packs update
murdock packs remove orbit
```

A language you removed does not come back by itself, one of the app's own too: its files are plain until `murdock packs add NAME`. If you add a language that the app already reads, yours goes first. The packs you add are kept in `~/.config/murdock/packs` on this computer, so each teammate adds their own.
