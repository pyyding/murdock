# Search

Two searches: **names** (a file, a repository, a pull request, a branch, a person) and the **text** of
files. Each has one implementation, in core.

## Names: `core/fuzzy.rs`

| Place | Looks in |
|---|---|
| ⇧⌘O | repositories; pull requests and branches by title, branch, number, last commit and repository; with a change in front, its files |
| ⇧⌘O › Open file | every file at the change's head |
| The repository picker | every repository, the host's too |
| Reviewers, `@` in a comment, `murdock members` | the name, and the handle where it is a name |
| The phone's file search | every file at the change's head |

**What is read.** Letters and digits. Separators (`-`, `_`, `.`, `/`), capitals and accents never
matter, in what is typed or in what is found. Several words go in any order.

**What fits**, the best first:

1. The name typed whole: `package.json`, then `packagejson`, then `package` for `package.json`.
2. **In a run**: `dockercom` in `docker-compose.yml`, `fig` in `config`. One that begins
   inside a word goes on into the next only where a word was typed to begin there: `hook-url` finds
   `webhook-url.ts`, and `ana` does not find `Joan Adams`.
3. **Nearly**: one letter wrong, missing, too many or swapped, in a word of four or more: `pacakge`. Only
   where nothing holds what was typed in runs.
4. **Apart**: letters left out of a word that was begun, or going on at a later word: `pkgjson`, `usrctl`. A
   letter is never taken from the middle of a word that was not begun, and digits are never left out, so
   `12` does not find `102`. What costs too much is left out: in a long list any few letters are
   somewhere.

Within each: the start of the file name, then a later word of it, then a folder, then inside a
word. What is left equal goes to what was used last, then to the shorter path. For files that is those
read in the editor, the latest first, then the change's own; an empty field lists them in that order,
with the file on screen after the change's others, so enter goes back to the one read before it. A line
after the name opens there: `palette.rs:120`, or `palette.rs:120:8` as a compiler writes it.

On ⇧⌘O's base level the groups go repositories, pull requests and branches, files; a group whose first row
was typed whole goes first, then one whose first row holds it in a run: `package.json` is the file, not a branch that bumps it, and so is `readme` (a
file's name without its ending counts as whole). `:120` alone goes to line 120 of the file on screen.

**A list that keeps its own order** (the list's filter, Settings) takes only runs: a looser row could not
be put after the others. So does `@` in a comment, where the words are one name in order: `@todo` is not Tom
Doe. `@name` on the command line takes one person: the whole name, else a run.

**When a search lets you down,** add the line to `testdata/search/queries.txt`: what was typed and what
should have been first. `cargo test -p murdock-core --test search_queries` says what else a change of the
costs moves. The promises are laws in `core/tests/oracle_search_names.rs`.

**Why not `nucleo`** (Helix's matcher, MPL-2.0, 3 900 lines and no dependency we lack): its licence is fine and
it is faster. It takes any letters in order, which is right for paths and finds every second title for
five letters; it knows no mistyped letter, no file name and no separator left out of a typed path. All of
that would stand around it, and the part it would do is some hundred lines. Zed's own matcher is GPL-3.0
and was not copied.

**Speed.** 100 000 paths of 104 letters each, a release build, 2026-12-14: 3 to 15 ms where runs fill the list, up to 45 ms at
worst (letters apart, none in a run).

## Text: `core/git/grep.rs`

⇧⌘F asks `git grep` at the change's head. Lines that hold what was typed come first. After them, under
**Written another way**, come those that hold it with one other separator between two letters, from the
start of a word: `dockercom` finds `docker-compose` and `docker compose`. Not under four letters, and not
with match case, whole word or regular expression on, nor for anything but letters, digits and
separators: those ask for exactly what they say.

Git is stopped once there are enough lines, and when the text changes: without that, one
letter on a repository of 45 000 files would read 580 MB of lines to show 200.

⌘F in an editor is exact: it steps through a file, where "0 of 0" has to mean it is not there.

## The palette while typing

- The host's other repositories are asked for on the first letter typed, not when the palette opens.
- Looking happens off the window's thread. The rows on screen stay until the new ones are there.
- An older text's rows never replace a newer one's. Enter waits for the rows of the text it was pressed
  on, and for git's list of the files where that is not read yet.
- A list that lands under a reader keeps the row they moved to, whatever its number is now.
- Enter takes a row the reader moved to at once, whatever is still on its way.
- The card hangs from its top edge, and only the bottom moves. The reviewer picker too: it opens where
  its longest list has room.
