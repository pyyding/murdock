# The languages in the app, how they are made, and the list that is fetched

What a language pack is, and how one gets to a person: `code-intelligence.md`, "Language packs". 278 languages travel in the
app: 38 whose parsers their makers publish, and 240 we build from public lists. This page says how they lie in it, how they are made, and how
one could come without a new app: by a signed list.

**No list is out.** The repository is not public and the key is not made. Until then the app asks for none
(`SITE` in `intel/listed.rs` is `None`), and works as if there were none.

## In the app

`packs/inside/NAME/parser.wasm.zst` is the parser of each, packed with zstd at its highest level: 13.4 MB for 234 MB. A language that has no
other folder has all of its pack there. Those with rules of ours keep their queries in `packs/NAME` or `packs/ours/NAME`.

- **Every language is read the same way.** The app knows which files each one claims, unpacks a parser when the first file needs it, and
  drops the bytes once it is loaded. Nothing is asked of a network, and no list, key, question or setting is in the way.
- **What comes out has to be what `pack.toml` names**, by sha256. One that is not is said and the file is plain
  (`oracle_intel_inside`).
- **What a person added goes before it**: their own pack, another version, or a language they taught.
- **What a person removed stays away**, `packs remove NAME` for any of them, until `packs add NAME`, which fetches nothing.
- **Only `scripts/packs-lists.py --bless` writes the folder**, one file for a parser, and only those that changed. Without `--bless`
  it says which file is not what came out. `every_language_that_is_listed_is_in_the_app_with_the_parser_it_names` holds
  each against `made.toml` and `catalog.toml` in every check.

### Taking them out again

`crates/core/build.rs` is the one place that reads the folder. To have the parsers come by download again:

1. `git rm -r packs/inside`. The app builds as it is: ten languages stay in it (those `catalog.toml` does not name) and the others that `catalog.toml` names are fetched.
   The rest come by the signed list, once that is out.
2. Take out `put_inside`, `of_the_app` and the check of them in `scripts/packs-lists.py`, and "Helix's queries" from
   `scripts/licences.py`.
3. `oracle_intel_inside` goes, and three tests that count on a language only the folder has: `every_language_that_is_listed_is_in_the_app…`
   (`intel/pack.rs`), `a_name_is_looked_up_as_every_claim_would_say` (`intel/lang.rs`), and `what_no_pack_reads_is_named_and_the_rest_is_not`
   (`intel/ready.rs`), where SQL is without a parser again.

Nobody has to do anything on their computer. What they added, taught or removed is kept as it was. `MURDOCK_PACKS_BY_DOWNLOAD=1` makes a debug build
act like that without deleting anything: the tests of the download, and `scripts/packs-real.py`, run so.

## How they are made

`scripts/packs-lists.py` reads two public lists at the commits in `packs/lists/rows.toml`: **Helix's**, which says which
grammar at which commit with which queries reads which files, and **Linguist's**, which says what a language is called.

```sh
scripts/packs-lists.py                # builds what made.toml says: every byte has to come out the same
scripts/packs-lists.py --bless        # writes made.toml from the lists, after a new commit of one or a new row
scripts/packs-lists.py gleam erb      # some of them
```

- **No language is named in the script.** What has to be said of one by hand is a row in `rows.toml`. `made.toml` is
  written by the script and has every language: what was built from what, or why it was left out.
- **Nothing of a grammar's is run.** The C its makers checked in is fetched, and only a compiler reads it, behind a wall with
  no network that shows it nothing else. Not their scripts, not `npm install`, not `grammar.js`.
- **The app itself tries each pack** in a made-up home. It has to load and to colour a sample: half the lines of a programming
  language, one of anything else. The sample is Linguist's, else the makers' own.
- **A pack that says it declares names has to find one** in its samples. Else its language is by word, and a build of the
  list that finds none where `made.toml` counts some fails.
- **A hand-made pack wins** over the lists: those of `packs/` and the eight in `packs/ours/`, which
  `scripts/packs-ours.py` builds.
- **A file two languages claim** goes to the one Helix lists last. A longer claim beats a shorter one, also over a language
  that is here: `.blade.php` over PHP's `.php`.
- **The languages inside** are named with it only where a part of the file is always in them, as HTML and Ruby in `.erb`. Nix
  names twenty that a string may be in: those get their colours where they are here for another reason.
- **Language tools** come from the same list: `--tools` writes only `crates/core/src/intel/exact/listed.toml`, under the MPL 2.0 too
  (`code-intelligence.md`, "The tool you have goes first"). One left out has its reason under `[tools]` in `rows.toml`.
- **Queries stay Helix's**, under the MPL 2.0, in `packs/lists/helix/` as they are there. What the script changes for our reader,
  as the spelling of a declaration, is in the pack, whose files say where they are from.

### Licences

A grammar's licence is read from the file its makers checked in. MIT, Apache 2.0, ISC and BSD go in,
and so do those that ask for even less: CC0, Unlicense, WTFPL, 0BSD, MIT-0 and zlib. Of these the whole text has to be there: a
file that only names one is unclear and stays out, as WebAssembly text's does. The notices say where none is asked for.
Everything else is left out, and `made.toml` says which licence it was. One kind is worth the owner's word:

- **MPL 2.0** (Nim, Inko, Ink), which is what Helix's queries are under already.

GPL and its kin (Prolog, Hare, Vala, nginx, Jinja and others) stay out, and so does a grammar with no licence file.

## The list that is fetched

Off, and kept for a language that should not wait for a new app. When it is on, the app asks for two files, once a day, or at once where it has none (`intel/listed.rs`):

| File | Where | What |
|---|---|---|
| `packs/lists/latest.toml` | the repository's `main` | the number of the newest list and its sha256, signed |
| `languages.json` | the release `packs-N` | the list: every pack but its parser, 0.9 MB |

A parser is fetched when a file needs it, from the release it last changed in, and has to be the bytes its pack names.
**Only these are asked for:** no request says which repository is open or who asks. A parser's own name does say that some
file here is written in it.

- **The number only goes up.** A list with a lower one than the last seen is refused, whoever signed it, and so is one under
  `least`, the newest there was when the app was built.
- **What is not whole, not signed, or for a later app** changes nothing: the list that is here stays, and it is asked again.
- **The languages in the app** need no list, and win over one of the same name in it. With all of ours in the app, the first list adds
  nothing: a later one adds the languages that are new since.
- `oracle_intel_list` holds all of that. `intel_listed` walks one language from nothing to a click.

**What the key can do:** whoever has it decides which parsers and queries every app loads. A parser runs in WebAssembly with
no files and no network, so the worst is wrong colours, wrong names or a slow file. It is kept like the update key
all the same (`release.md`).

### Trying it on one machine

A debug build takes another site and key from `MURDOCK_PACKS_LIST="OWNER/REPO PUBLICKEY"`, and `MURDOCK_PACKS_HOST` sends
every download to a server of one's own, which serves `/raw.githubusercontent.com/…` and `/github.com/…`. A release build
ignores the first.

## The steps to put it out

With the owner, once the repository is public. Nothing here was done yet.

1. **The key.** `murdock frameworks keygen` prints both halves. The private one goes where the update key is kept and
   nowhere else. A key of its own, not the framework packs' one.
2. **The app.** Set `SITE` in `intel/listed.rs`: the repository, the public half, and `1` for `least`. Every later release of the app
   sets `least` to the newest list.
3. **Build and sign**: `scripts/packs-lists.py --number 1`, then
   `murdock packs sign target/packs-lists/release --number 1 --key FILE`.
4. **The parsers and the list**, before anything points at them. `latest.toml` is not one of them:
   ```sh
   cd target/packs-lists/release && gh release create packs-1 *.wasm languages.json SHA256SUMS LICENSES.txt --prerelease \
     --title "Languages 1" --notes "Parsers the app downloads by itself. Not a version of the app."
   ```
5. **It must never be the latest release**: the updater may read `releases/latest` (`release.md`), and GitHub makes the newest one
   that by itself. A prerelease never is. Look that `releases/latest` still leads to the app's own.
6. **Point at it**: copy `latest.toml` to `packs/lists/latest.toml` and push it to `main`. From then on every app has it within a
   day. This is the one step that changes what people have.
7. Try it with a fresh home, as a new person's app does.

**The next list** is the same from step 3 with the next number: `--bless --number N`, look at the diff of `made.toml`, then
sign, release and point. Only parsers that changed are in the new release. A release of packs never changes, since older
lists name it. A pack that is on a
machine already stays until `packs update` or `packs remove`: a higher number only changes what is fetched from then on, so
one that has to go is not taken back by it.

`CODEOWNERS` or a rule for `packs/lists/latest.toml` is not needed: without the key a changed one is refused.

## A language somebody taught

What an agent wrote with `murdock packs teach` (`code-intelligence.md`, "A language the person taught") stays on that computer: the app sends
nothing and offers no way to. Whoever wants to share one opens a pull request here with their folder, or gives the folder to a
friend, who puts it in their own `languages/` and runs `packs try`. We take one with words and patterns after reading it and running its tries,
one with a parser only by its source at a commit, built by us as above, and a `[tool]` never as it is: it becomes a
row in `servers.toml`, read and measured by us first.
