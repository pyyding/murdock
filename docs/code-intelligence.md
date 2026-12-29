# Code intelligence

The rule for `crates/core/src/intel/` and the `murdock intel` commands: tree-sitter over the whole checkout, in
Rust. No language server and no compiler, with one exception: in a repository a person said yes for, a click on a name also asks the language's own tool, the
one on the computer or one of `intel/exact/servers.toml` ("The language's own tool"). Nothing else asks it: not Reach, not
references, not colours. `docs/cli.md` has the commands.

## What an answer may claim

- **A mention is not a reference.** A name match is a lead, never a caller. An overload, a shadowed local and an
  unrelated method of the same name all come back; a call through an interface does not. Say so wherever it is
  printed. "No match" is not proof that something is unused.
- **Say what is not covered**, before the findings: files not read and why, and that the index is the **worktree**
  on disk, not the revision asked about.
- A name written in more than 60 files is not read: give the count and the command that asks anyway.
- No score that looks like a probability. Print the evidence instead.
- The index lives in the worktree's own git folder and is keyed by size, time and the language pack, so a changed
  query is noticed. Raise `VERSION` when the code reads the same declarations another way: nothing notices that.
- **The first answer is the last.** A name is answered once every file that writes it is read, not once the
  repository is (`Index::for_name`): no file still unread can change what is said. The rest is read after, behind
  everything else the machine does. An index held in memory is compared with the files before it answers.
  `oracle_intel_first_answer` holds both.

## 7. Peek: the declaration behind a name

It ranks and lists, and **never silently picks**: opening the wrong `handleSubmit` is worse than showing three. The
order is same file, the module an import names, a library that is imported, same folder (the Java rung: a package
needs no import), then the rest, each with its reason shown. The file that was clicked answers first, without an
index. The code shown is the worktree's, unless the language's own tool answered for another version.

**What stands beside the name says what it can mean** (`intel/meant.rs`), the same in every language. A name on a module
is that module's, never a type's field and never the asking file's own. The label in `Page{Title: t}` is `Page`'s own
field, or one of a type it extends. A member stands behind its type, and none of another family's type is named
(`family` in the pack's `[conventions]`).

### Libraries: a name the checkout does not declare

No index of dependencies is built. The import line in the clicked file says where the name is from, and that one
library is read where the build tool keeps it on this machine (`intel/deps/`). Where one ecosystem differs, its spec
in `deps/<name>.toml` says so, never Murdock's code. The format is the comments of `intel/deps/spec.rs`. A member of
a value whose type is not written is never guessed. Where there is no source, say why, where it looked, and what
fetches it; the standard library comes with its language (`[standard]`), and no project's command fetches it. Nothing
is decompiled, and only the next part fetches.

**A name the clicked file imports from a library, or that stands on one, is never answered with the project's own thing
of that name**: the reason is the answer (`intel/deps/outside.rs`). How an import is known to be a library's is `outside`
in the spec, and what is the project's own is `[[own]]`; where that is not certain, the project's are listed as before.
A project may add to a library's type in some languages, and to its values in Python (`fixed_members`). In Java and
Kotlin a member of the class around it hides an import (`bare_members`), and one of a class that extends another may be
inherited, so the project's methods stay listed there.

### A library that is not here

Where the library is not on this machine and the project's lock file names its version, that one library is fetched on the
click, checked, unpacked into our cache and read like any other (`intel/deps/library.rs`). Its lock files are
`[[lock]]` in the spec, each kind a parser in `deps/lock.rs`; whom to ask is `[registry]` (`deps/registry.rs`).

- **Nothing of a library is ever run**: one archive over https, no package manager, no install script, no build.
- **The version is the lock file's.** Where it has several and nothing says which one the clicked file means, it says so. Once the person
  installs that version, theirs is opened.
- **One click fetches one library.** Where that one only hands the name on from another, the card shows the line that does, and a button for the
  next one, which is looked up as the first needs it.
- **A name that may be private is told to nobody by itself.** Only the public registry of the spec is asked, by name and version, and never an
  address out of a lock file. No sign-in is read or sent. `Registry::may_be_told` is the one judgement, and says one of three:
  - *No*, also with a person's yes: the lock file or a setting names another place for the name, or keeps it private, or the library is of a folder,
    git or the workspace. Settings are those of the project, of the folders above it and of the person: files, the variables this app has, those of
    a `.env`, and those of a new terminal, for which the login shell is asked right before a fetch and never earlier.
  - *Asked first*: a lock file that does not say where the library is from (pnpm, newer Yarn, Go), and a name with an owner; a name without one,
    where any setting names another place or a sign-in for one; a name that begins like the project's own; and where the shell did not answer, or a
    settings file is there and was not read. The card says why in one line and has a button, "Fetch from proxy.golang.org". `intel peek` says the
    same line and takes the yes as `--fetch`.
  - *Yes*: all else. `known` in the spec holds the owners that are whoever's who runs the registry, so `golang.org/` and never `github.com/`.
- **The yes** is for one owner's names, or one library that has no owner, in one project. It is kept in the settings (`[[tells_names]]`) and
  taken back in Settings › Repositories. Nothing in a repository is one.
- **What a script exports by itself** before it installs is not seen, and no script is searched. Where the lock file does not say the
  registry, the question covers it.
- **Checked before a byte is unpacked**, by the lock file's hash. A kind that always has one (npm, pnpm, Cargo, Go, uv, Poetry, newer Hex) refuses
  without it, and every kind refuses one that cannot be read. Yarn, Bundler and Composer may have none: then it is the registry's word over
  https for that exact version, and the card says "no hash".
- **An archive is a stranger's.** A path out of its folder refuses all of it. Links, hidden files and what is no code are left out.
  Its size, what it unpacks to, its files and its time have limits, and a redirect goes only to the registry's own hosts.
- **So is a lock file, a manifest and a setting** (`deps/plain.rs`): only a plain file is read, to a limit, and none in a checkout that is a link.
- **Only a click fetches**, in the window and in `intel peek`, while `[ui] fetch_libraries` is on. The phone's does not. An empty card holds the
  fetching line alone while it waits, and one that has a tentative match keeps it with that line above. It fills in only where nothing was
  found and nobody touched it; else the answer is one press away.
- **A link to a library's page** comes by the same judgement: none where it is in no lock file, or may be private. It sends nothing until
  it is pressed, and its tooltip says which site then sees the name. Java, Kotlin, Swift and C# have no lock file that we read, so a library
  there has a link unless the project shows it may be private (`deps/link.rs`): another registry in its settings, a folder it comes from, or
  its own owner's name. The person's own settings (`~/.m2/settings.xml`, Gradle's init scripts, NuGet's) are not read for this.
- **The cache** (`deps/libraries`, a folder by sha256 for each) has a limit, and what nobody read for longest goes first. Of several that want one
  library, one fetches it.

A repository's own spec cannot name a registry. NuGet's packages hold no source, and Maven's lock is not one file, so they are not fetched.

### Shortcuts: what a project calls its own files

A project may name its files by a word of its own: `#/x` by `imports` in `package.json`, `@/x` by `paths` in a
`tsconfig.json`. `intel/shortcuts.rs` reads the nearest such file and those it extends, and every reader of an import
asks it. **A shortcut the project declares is never a library**, whether its file is there or not. Which files say it,
and in which fields, is `[[shortcut]]` in `deps/<name>.toml`.

### The language's own tool

Only a compiler knows a type. A click also asks a language server (`intel/exact/`), once a person turned on **Exact ⌘-click**
for the repository: the one they have on their computer, or else one of `intel/exact/servers.toml`. Where it names a declaration the card shows what it names and
nothing else, with the reason "exact". The window, `murdock intel peek` and the phone go through one place,
`intel/click.rs`. What differs from one tool to the next is in that file or in `listed.toml`, never in code.

- **Our own answer is always there beneath.** With no tool, or one that is slow, dead, over its memory, or that answers
  nothing, garbage or the clicked word itself, a click gives what it gave before. `oracle_intel_exact` holds it.
- **An answer nobody measured yet does not stand alone.** Until 40 places of a real project were read by hand, a row
  has no `measured`, and what the tool names stands over our own answer, each place once.
- **An open card never changes by itself**, but for the one that waits ("One yes for a repository"). It waits 300 ms for the
  tool, and up to 2 s where we found nothing ourselves. What comes later is for the next click.
- **It is asked about the version on the page.** For a commit or a pull request it is handed the text of every file
  that is something else there. Where that cannot be done truthfully (over 500 files or 32 MB, a removed line),
  our own answer stands.
- **It may be led by something older than a file**, such as the map of a build made before the source changed. Where a file of the
  project declares the name, but not at the place the tool says, the tool is asked what it calls the thing there. By an alias or
  a default export that is the other name, and the place stands. Else our own answer does (`answer.rs`).
- **A library is shown from inside the project, or from where its library folders lead**, links followed
  (`deps::library_of`): the settings in a pull request may name any file of the disk. A library's own library in a store that projects
  share outside of them gets our own answer.
- **Which program of ours.** One pinned release for each system, from its makers' own package. The package and the program in it
  must have the hashes in `servers.toml`, and that of its whole folder is read again before each start. Never the project's own compiler. One that only comes as source (`build`, Go's) is built from the pinned source by the person's toolchain,
  and that build ends with the yes, with the app, and after twenty minutes. It may fetch the newer Go the source asks for, which goes with
  all the build made.
  It comes the way a language does ("How a language gets here"), after the yes, and lies in `tools/` of the data folder.
- **What costs a person nothing is off, whatever they said yes to.** TypeScript's loads no plugin, no compiler from `node_modules` and no program that
  a `tsconfig.json` names (`runExternalCode` alone stops those), and fetches no types. Angular's loads nothing of the project, and Node's own
  permissions hold it where it did. Both have an empty `PATH`, a home of their own and none of the person's environment.
  `intel_exact_tool` holds that with a made-up tool, `scripts/exact-real.py` with the real ones: run that before another version is pinned.
- **It costs only who clicks.** It starts with a click, one for each checkout, two at a time: one that still
  reads its project stays before one that has answered. It is stopped after five idle
  minutes, over its `most_memory_mb` (that project then goes without until the app starts again), and when the app ends in any way.
  What it started ends and counts with it (`exact/family.rs`), also what made a session of its own, as Gradle's daemon does.
  That holds for a build of ours too, and where the app is ended by TERM, HUP or Ctrl-C. Nothing of ours runs any more after a KILL: Linux
  then ends the tool itself, and the next start of the app ends what else is left. It knows them by pid and start time, and on Linux by a
  mark they all inherit (`MARK`), never by name. On a Mac what was started within the last second before a KILL may stay. What the person's
  login shell starts and leaves running, such as `ssh-agent`, has no mark and is never ended after the shell answered.
- **On a Mac** the program is signed by its makers. By Apple's rules a file an app fetches itself is not quarantined, unless the app
  asks for it (`LSFileQuarantineEnabled`), and ours does not, so nothing should ask the person. Never tried on a Mac: a
  start that fails is told in `packs status`, and clicks give our own answer.

#### The tool you have goes first

A tool that came with the person's toolchain fits what they build with, and for most languages there is no other here.
`exact/listed.toml` has 143 tools for 148 languages, made from Helix's list by `scripts/packs-lists.py --tools`. The script picks none by
hand: `packs/lists/rows.toml` says which are left out and why (no way to a declaration, or it fetches what it runs, as
`ruby-lsp` does).

**Scala's `metals` and Elixir's `elixir-ls` download parts of themselves while they run**, and write in the project (`.metals`, `.bloop`,
`project/metals.sbt`, `.elixir_ls`). So they run only where the person has them and said yes, and we fetch neither. `metals` is
quiet for a while between two parts of its work, so it gets longer before nothing counts as its answer (`settles_secs`). For any other that nobody measured this is ten seconds, also
from its start.

- **Theirs is asked first, then ours, then our own answer.** One that does not start, ends, grows too large, is too slow, or says that something is
  wrong and finds nothing gives way: the next gets the same question, and it is not started there again before the app is, or a new yes. One
  that answers "nothing" has answered. `oracle_intel_gives_way` holds it.
- **Where it may lie**: in a folder of `PATH`, as this app knows it (`login_path.rs`) and as the login shell says. Never in a checkout this app knows, in
  a relative or empty entry, or in an editor's folder (`is_an_editors`), links followed. `oracle_intel_own_first` holds it. To see whether one is
  there nothing is opened or started: before the yes it is only asked whether a file of that name exists, for the names of this language's
  tools and the toolchains they need (`Programs::find`). Decided 2026-12-26.
  A version manager's stand-in (rustup, Volta, mise, asdf) lies in the person's folder, but picks the program by the project's own files, so a
  project can have it run one of its own. That is after the yes, whose words say that the project's code runs.
- **It is started as an editor does**: in the project, with the person's environment, 4 GB at most. A row of ours says with `own` which programs
  of theirs its care holds for: Go's, Rust's, Java's and C#'s own, and TypeScript's older one. So those write nothing in a checkout and fetch no types.
  What others write there by themselves nobody here checked. C#'s `omnisharp` and `csharp-ls` are among those.
  Some connect by themselves: `yaml-language-server` and `tombi` for their lists of schemas, `julia` and `dart`.
- **Nobody here tried them all**, so none but those that are the same program as ours is `measured`: what another names stands over our own answer.
  One that says it finds no declarations gives way.
- **Ours is fetched only where theirs is not there, or failed** for that language in that repository (`Wanted::tools`).
- **It is told the outermost folder with a file that makes a project** (`folder_for`: `pyproject.toml`, `pom.xml`), so that a module is read with its
  whole. With none it is the checkout. Two such folders side by side are two projects.
- **With none at all** the card names the one that would do: "ty, which would make Python exact, is not on this computer". Nothing is installed.

#### One yes for a repository

One yes covers every tool of every language in a repository, the ones added later too. Before it nothing is fetched,
opened or started, TypeScript's included. There is no rule for one tool and none for another.

- **What it gives away.** The tool may run the project's code as the person, with their files and sign-ins, now and in later pull
  requests: a build file is a program, and so is what it fetches. Nothing walls a build in. It may also
  download a tool and write files into the project. The question says so (`exact/yes.rs`, `asks`, `asks_where_on`), and that it counts for
  every language. Whoever changes what a tool may do changes that sentence.
- **An entry without its mark is no yes** (decided 2026-12-28). The mark says that the words were those of now, which name the person's own tools
  (`yes::given`). Nothing runs or is fetched by one without it, and the question comes as if nobody had answered.
- **A tool that the person named themselves needs a yes of its own** beside this one: "Its own tool", in section 11.
- **It is asked when code of the repository is opened** (decided 2026-12-26), by a small card over the end of the code
  (`app/exact_ask.rs`). It moves nothing, takes no key and covers none of the code's buttons, and it is not drawn over a comment, lines that wait
  to be deleted or a toast. **Not now** ends it for good, kept as `[[runs_no_tools_in]]`. So does a yes that is taken back. Left alone it goes
  with the page and comes once more: twice at most, counted once it was up for three seconds. `oracle_intel_ask_on_open` holds it.
- **Only where the yes gets an exact answer** in the file in front (`exact::is_worth_asking`): the person's tool is there, or ours can
  come, and so is the toolchain it needs. Else there is no question, and a click names what is missing. That the .NET there is too old for ours is only
  seen after the yes, as it has to be started for that. While the login shell has not said which folders there are, nothing is called missing:
  a click then offers the yes, and no card comes.
- **A click asks too**, where our own answer is nothing, or several that nothing tells apart: one line, whose button puts the question under
  it. That on a tool the person named themselves comes in full once for each repository while the app runs. Never a dialog.
- **The short words** (`asks_in_short`) keep four things: it can run the project's code, later pull requests count, it may download a tool and
  write files into the project, and only for projects one trusts. The long ones stand in Settings, in `murdock packs allow` and over a tool of the person's own.
- **One answer that is wrong gets no question.** It cannot be told from a right one. In two TypeScript projects that was 93 of 800
  clicks, and 460 of the 800 had the question.
- **A yes is for one clone and where it comes from**, kept as `[[runs_tools_in]]` in the settings, never in the repository, so none can give it to
  itself. It counts for its worktrees and later pull requests. Another clone in the same folder is asked about anew.
  `oracle_intel_asks` holds it.
- **Only a person gives it**: the button on either card, the switch in Settings › Repositories, or `murdock packs allow`
  with the code it printed. A bare `--yes` is none. The phone has a line that says so, and no way to give it.
- **The card that waits fills in**: one that had nothing to show, or where the yes was given, while nobody touched it. Any
  other says that the tool names another one, with a button. While a tool still reads the project the card says that.
- **A repository that lies in another one's checkout needs the yes for both**: a clone inside, a submodule. Build tools read the folders above,
  so the outer one's files run too. One question names both and gives both, never one that was not named, and either taken back ends the tools of the inner one.
  A home folder that is a repository is an outer one like any other.
- **It says why there is no answer**, in the tool's own words where we have none: it did not come and why, it stopped and why (then not started there again before the app
  is, or a new yes), it cannot read the project and why (`complains` in `servers.toml`), or it does not know the name either.
- **No secret is in what it says**, on a card, in a log or on a phone: of a failed fetch or build a reason of ours and the last line, without
  what looks like a sign-in (`text::without_secrets`). `oracle_text_secrets` holds it.
- **No yes is out of sight.** One for a repository that is hidden, off the list or gone, or that waits for the outer one's, stands under the list in Settings with
  its own way off, and in `packs status`. It still counts there, also for a worktree of a bare clone and for a submodule.
- **Taken back** by the same switch or by `packs forget`, which is also how a command says "Not now". Every tool of that repository ends, at once in the app that does it and within two
  seconds in any other, also while it reads a project or is being fetched. With the last yes, all that was fetched and kept for the tools
  goes. Whoever ends or fetches one last clears up, and what is left then goes at the next look at the languages.

#### As the project builds

A tool that runs the project's build (`as_person`: Java, Go, Rust, C#) does it as the person does: their home, settings, sign-ins and
toolchain. So names from libraries behind a login in `~/.m2/settings.xml` or `~/.gradle` are found.

- **Their login shell is asked once** while the app runs, after the first yes, or right before a click fetches a library, and never earlier
  (`exact/setup.rs`), since an app started from the Dock has none of it. It is asked in the person's home folder. What it says holds secrets: it stays in memory and in no log. One that hangs is told as that, not as a
  toolchain that is missing. The yes is looked at again after it answered.
- **No program that lies in a checkout is run.** Folders of `PATH` and variables that lead into one this app knows, links followed, are left out: a
  pull request could have brought what is there. `oracle_intel_setup` holds it. A checkout the app never heard of is not told from any other
  folder, and a build may of course run what it likes.
- **Nothing here ever installs a language, or a version of one**, in any project, by itself or with a yes. Many build tools do it on their
  own: Go fetches the version `go.mod` names, `rustup` that of `rust-toolchain.toml`, Gradle a JDK, `mise` anything. `servers.toml` tells each
  not to (`[as_person]`, and Gradle's row). A version that the person's own build has fetched before is used (`kept`). A new row for a tool that can do it adds what stops it, and a case to `scripts/exact-real.py`.
- **What is missing is said**: "Go is not on this computer", or with the version where the project asks for another one, "The Go this project asks
  for, 1.27, is not on this computer". On the card and in the repository's line. No button. Our own answer stays, and it is looked for
  again after a minute. So too where the tool runs on a newer one than the project asks for (`needs.also`): C#'s needs .NET 10 beside.
- **Gradle gets 1 GB**, whatever the project asks for: the tool and all it starts share one limit (`most_memory_mb`).
- **What a tool writes goes under `exact/projects`** in the cache folder, where the build tool allows. Gradle has its caches of the project
  and its daemon there, `buildSrc` and included builds are built there, and C#'s intermediate files go there. Gradle's annotation processors
  are not run, as that build would not be told so: what the person's own build made with them is read.
- **No lock file is made or renewed.** Cargo runs with `--locked` and .NET in its locked mode. Where `Cargo.lock` is missing or old, names of the
  project itself are still exact, those of its libraries are not, and the card says why. A .NET project without a lock gets none.
- **What is still written in a checkout**: Go's `go.work.sum` in a workspace, which no setting stops, Maven's empty folders under `target/`, and
  what a project's own build file writes there, such as an output folder or a NuGet lock it names itself.
- **What it fetches goes where the person's own goes**: `~/.m2`, `~/.gradle`, `~/go`, `~/.cargo`, `~/.nuget`.
- **Build files are the ones on disk.** A tool with `from_disk` reads the project there. A pull request that is not checked
  out never has its own build run, and a file that is not on disk gets our own answer.

### By word: what nothing here can look up

**A click on a name that is written somewhere else never gives nothing** (`intel/word.rs`), in any text file, known language or
not. An answer says how it was found, in one of three words, the same on the card, in `intel peek` and on the phone:

- **exact**: the language's own tool says it is this one.
- **by name**: found among what is declared, as above.
- **by word**: nobody here reads that file's language, or only its declarations and none is of that name, so these are the
  lines that write the word.

By word, the lines come in the order of how much each looks like the one that makes the name, told by the signs around it, the
indents and how near the file is. **No language and no word of one is named in that code.** In 80 of 100 clicks the right line was
among the first three: measure again after any change to what counts. Only the first may be said to look like it, only
where it does so clearly, and none is ever opened for the person.

Where the language's own tool may still answer, as in Angular's templates, this is no more than an empty answer: the
tool is waited for, and offered.

A name that nothing declares is also looked for **written another way**: `:orders` finds `Order`, `<order-row>` finds `OrderRow`
or a file called that. Capitals, signs and the plural are all that may differ, and the row says that this is why.
In a file that is read, variables too, only that is added: its own reading said what the name is not, so the places stay a
list of uses. **Where declarations are read and variables are not** (`Lang::reads_variables`: makefiles, Protobuf and all that
come from the public lists), the lines that write the word stand behind what is declared. One goes before it only where it
looks like where the name is made, in the pressed file, and the declaration is in another.
`oracle_intel_by_word` holds all of this.

### Nothing found

**An empty answer always has its reason** (`intel/nothing.rs`), one line, the same in the window, the terminal and the
phone. The first of these that holds: the language is not read, or not here yet; the file is not in the clone; the
import names a file of the project; the name is a word of the language or built into it; its library is not installed;
what stands before the dot is not known; no file read declares it. The import line and where it looked are said in the
terminal alone. The window's card opens the editor at the letter that was pressed,
and looks the name up again by itself when a language arrives.

## 11. Language packs

A pack is data: `pack.toml`, `parser.wasm` and the queries `highlights.scm`, `tags.scm`, `injections.scm`,
`refs.scm`, `locals.scm` (`packs/`, `intel/pack.rs`). How a language writes what the walk reads goes in the pack's
queries and its `[conventions]`, not in code.
`tags.scm` names every kind of declaration the language has, fields and constants too.
`every_language_declares_every_kind_it_has` (`intel/symbols.rs`) is the one table of them, and a language without a row
fails it. JSON, YAML, XML, properties, TOML, Markdown, HTML and SCSS have no `tags.scm`: they declare no name that code
calls. A name is found where what a click takes for a word is the whole of it, so `valid?`, `box-size` and `Foo::Bar` are not.
`@def.member` is a field declared by a line inside another declaration: `self.x = 1` in `__init__`.
`@def.key` is a key of an object declared at the top of a file.
`@def.clause` is one clause of a function (Elixir): the first of a run with the same name declares it.

- **No native code is loaded from outside Murdock's own build.** The one program that is run, never loaded, is "The
  language's own tool". A grammar from elsewhere is WebAssembly and can
  only parse. `parser.wasm` must hash to the manifest's `parser_sha256`.
- **Only what the person installed is trusted.** An install prints what it is and writes the very bytes it showed
  (`trusted.toml`). An installed pack is hashed at every start, and one that changed is not loaded. A `trusted.toml`
  that cannot be read loads nothing and is never written back empty.
- **A cloned repository's files are never read as a pack**, and its pins (`.murdock/packs.toml`) never make Murdock
  fetch or load one.
- **278 languages are in the app**, their parsers packed (`packs.md`, "In the app"). One added by address always asks.
- A pack that fails costs that language its colours or declarations, never the process. A parse past its budget is
  given up. One stuck inside the grammar is put away until `packs retry`.
- `testdata/lang/golden/` holds what each grammar must give.

### How a language gets here

`intel/ready.rs` keeps the one answer to how each picked repository's languages stand, computed from what is on disk. The
window and `murdock packs status` read the same.

- **A language in the app is here at once**, with no download. A pack is only fetched for one that is not in the app and that the
  catalog or the signed list has, by its hash, and only with `[ui] auto_packs` on. Today there is none. What is said of fetching below is true of the
  languages' tools today, and of packs should the parsers leave the app again.
- **It starts when a repository is picked**, in the window, by `repos add` or by `clone`, and again when a change with
  another language in it is opened. Four are fetched at a time, and one that is slow or fails holds back no other.
- **The language's own tool comes by the same tries**, for the files of a repository that has its yes and no other. The yes asks for it, so
  `auto_packs` does not count. `packs status` has a line for it.
- **A repository without a clone** is asked for the names of its files alone: git fetches the newest commit without any
  file's content, over the connection a clone would use, and keeps nothing. It never asks for a password. A host that ignores that filter sends the files
  too. The answer is good for a day.
- **A clone is found wherever it is in the home**, four folders deep and within two seconds
  (`session::repositories::on_this_computer`). Not entered: links, hidden and built folders, network drives, and on a Mac
  the folders that ask the person. A path a person chose is never replaced.
- **What failed is tried again by itself**: after 15 seconds, a minute, four, then every ten, and at once when the network
  is back.
- **What a person removed stays away**, one of the app's own too, until they add it again, and so does a version that hung until `murdock packs retry`:
  `packs status` calls them kept out.
- **Each repository has one line that says how well names in it can be looked up now** ("TypeScript exact · Rust by name · .tly by
  word", in Settings › Repositories, `packs status` and its `--json`), in the words of "By word" above, first what most files
  are in. Exact is said only once a tool named a declaration in that clone (`exact/stood.rs`), and **ready** while one is here and has
  yet to. A toolchain that is missing and why a tool failed are said behind it. Files with an ending nobody
  knows count where the repository is written in them: a twentieth of its files, three at least, and text. Languages whose
  pack is not `indexed` (Markdown, JSON) are left out, unless there is nothing else. One that is not
  cloned names its languages and says that a clone is needed.
- **Only a failure is said.** What is on its way, what came, and a file no language claims are not (decided
  2026-12-24). An open page takes its colours without being read again, so no line moves.
- **More languages come by a signed list** (`intel/listed.rs`, `packs.md`), asked for once a day and at once where there is
  none. It adds to the languages the app knows by itself and never replaces one. When a new one came, every repository is
  looked at again. Not on yet: no key is made.
- **A language written inside another comes with it**: an `.erb` file brings Ruby and HTML (`inside`). Its pack's `family` is
  that of the code inside, so a click on a Ruby method in a template finds where Ruby declares it.
- **The longest claim wins**: `.blade.php` is Blade's although PHP reads `.php`. Of two that claim the same, one the person added
  goes before the app's.
- `[[without]]` in the catalog names the languages there is no parser for, so that `packs status` can say which files stay
  plain. `packs.md` is about building those.

A claim in `extensions` that begins with a capital is a file's name: `Makefile` claims `makefile` and `Makefile.local` too.
One behind a slash is a name and nothing else, in that case only: `/go.mod`, or what a name begins with, `/.env.*`.
Grammars write their queries for several editors: the names those use for a colour are all in `highlight.rs`, `CAPTURES`. A
rule with a condition only another editor knows is left out, since it would hold everywhere.

`oracle_intel_ready` holds that every file of a known language ends coloured, against a server that is slow, wrong and
missing. `oracle_intel_list` holds what the signed list promises. `oracle_intel_inside` holds that a language of the app is read as the person left it. `scripts/packs-real.py` fetches the whole catalog for real, by hand, and
`scripts/exact-real.py` the tools.

### A language the person taught

A language that no list has: `murdock packs teach NAME` prints all that a coding agent needs in one go, the agent writes a folder in the
person's settings, `~/.config/murdock/languages/NAME/`, and `murdock packs try NAME` runs it (`intel/taught.rs`, `skills/murdock-teach`).
The app has no AI in it, sends nothing of it, and an open window reads the language as soon as a try passes. Tried with six agents,
six languages nobody prepared, 95 of 120 names right first, 65 by word.

- **The folder**: `language.toml` and `sample/`. What declares a name is said by patterns, a line each (`[words]`, `[[declares]]`,
  `intel/words.rs`), or by a parser that is there already (`[grammar]`, with `parser.wasm` and its queries). `teach` prints an example that passes as it is.
- **A try clicks for real**: a repository is made of the sample, each `[[try]]` goes the way a person's click goes, and the line it has
  to land on must come first and by what is declared, not by the word. A `.git` in the sample, in any case, is left out, and git runs there with no hook,
  filter or file watcher. A pattern that finds nothing in the sample is a fault as well.
- **Only what passed is read.** It is installed as any pack, version `taught`, and held to its hash. A folder that was changed since, or fails, leaves
  what passed before as it was. Its faults name the file, the line and what to write instead. `oracle_intel_taught` holds it.
- **It only reads.** Patterns are Rust's `regex`, whose time is bounded, with a cap on their number and size, and a parser stays behind the wall
  of every pack. A file that takes over two seconds is left plain, and is known by its hash after that (`intel/slow.rs`), as with any pack: no click
  waits for it again until it or its parser changes. A language that is read here already cannot be taught again under its name.
- **Its answers are by name**, never exact. Files that are no UTF-8 are read by nothing here, taught or not.
- `packs try --in DIR` says what it finds in a real project, and `packs remove` or Settings › Languages takes it out. The folder stays.

#### Its own tool

`[tool]` in the same file, a row as in `servers.toml`, names the language's own tool (`exact/mine.rs`), which goes before any of ours for that
language. For a language that is read here already the folder may be only that.

- **Only the person's settings name a tool.** No file of a repository is read for it, and a program that lies in a repository the app
  knows is not started, wherever `PATH` leads. `oracle_intel_own_tool` holds it.
- **The program is one the person has**, by its name alone, or files fetched over https and held to
  their hashes, at the try, also after a redirect over https only. The app installs nothing else. Shells and the usual runners (`npx`, `docker`) are refused as a hint to the agent: no list of names is a wall, the yes is.
- **Its try runs on the sample alone**, which is the person's own, so it asks for no yes. Every click has to land, but for those marked
  `exact = false`. A row that fails is not used, the one before it neither.
- **The yes is for the row as it was tried**, by its hash, in one repository (`[[runs_own_tools]]`), beside the yes that every tool needs. The question
  gives both and says that nobody here checked it. Under those words stands the row in a low box that scrolls: what is started, all of
  `init` and `settings`, and in words whatever else the row says (`Mine::says`). The command adds twelve signs of its hash. Signs that hide or turn a text are written as `\u{…}`. The switch in Settings › Repositories gives only the general one.
- **A row that changed** does not run. What passed goes on until the new one is tried, and then every repository is asked anew. One that is
  replaced or removed ends in every window within two seconds, and what was fetched for it goes.
- **Its answers are exact**, but not measured by us: they stand over ours, which stay in sight.

### References

`refs.scm` and `locals.scm` say what each reference in a file does (`intel::facts`), read when the walk opens the
file. TypeScript, TSX, JavaScript, Java, Kotlin, Swift, Rust, Python, Go and C# have both. A pack without `refs.scm`, or a
file that does not parse in time, gets its references read off its lines (`facts::from_text`). The other languages that
declare names have `locals.scm` alone, so that a click finds a variable or a parameter; Make and protobuf have none.
`every_language_finds_its_locals` is their table. The facts are not yet the
walk's only reader: six helpers still read a line's text for a receiver or a type (`receiver_on`, `local_type`,
`imported`, `receiver_of_call`, `declared_otherwise`, `bare_on`), to move into the facts and delete.

- `@call`, `@construct`, `@write`, `@pass`, `@read`: the reference, one per match. `@name` is the name it uses
  (`@pass` alone is its own name), `@receiver` what it is reached through, `@path` a module or type it is reached
  through by path (`Svc::new`), `@arguments` the argument list, `@more` an argument written outside it (a trailing
  closure), `@value` what a write stores. `@call.more` marks a call another trailing closure follows. `@type` is a
  name used as a type (`List<Calc>`, a return type, a cast), its own name.
- `@own` is the object the code runs on; `@wrapper` around `@wrapped` an expression that is what it holds (`await
  x`, `(x)`, `x!`, Go's `&x`); `@spread` an argument that stands for any number; `@static` the name of a field or
  method that belongs to its type. A new pack says these in its queries, with no change to the walk.
- `@local.scope`, then `@local.definition` with `@local.type` and `@local.value`. A method's parameters are the locals
  of its header. A name is not known yet inside its own value. `@local.scope.end` is where a scope stops short of its
  node, such as before the `else` of an `if let`. `@local.everywhere` is one known in all of its scope, also
  above where it is declared: Haskell's `where`. `@local.scope.closed` knows nothing of the scopes around it: Ruby's
  `def`.
- `@local.pattern` is a pattern: every name in it, at any depth, is a local, but for what is `@local.apart` in it (a
  variant to compare with, what is called).
- `@local.part` is a local a pattern takes out of something. The type or variant the pattern names (`@local.of`), or
  the value it is matched against (`@local.from`), says what it is, by the field it takes (`@local.slot`) or its place
  in the pattern (`@local.parts`): looked up in `@holder`, a type or variant, and `@held`, what it holds.
- `@part` is a name that is one of something else, such as an argument's label: a click on it is not on the variable
  of the same name.
- `@gives` is the type a function returns, `@gives.of` its name. `@open` around `@opened` takes the one value out of
  what a call returns (`x?`, `await x`, `let Some(y) = x` by `@local.opened`), and around `@kept` leaves it in.
- `@test` is what only a test build has (`#[cfg(test)] mod tests`). The walk neither starts in it nor goes through it, nor
  through the file of a `mod x;` so marked.
- `@loose` is code the grammar gives as loose words, such as what a Rust macro is given. It is read as its lines read.
- From these the walk knows a reference's role, its receiver (the object the code runs on, a field of it, a name, an
  object made there, what another call returns), how many arguments it passes and their written types, and which
  local a name means.
- `[conventions]` says the rest: what reaches into something (`member_access`: `.`, `::` and `->` unless said), the
  language `family` calls stay inside, whether an object is made by calling its
  type (`constructs_by_call`), the names a constructor is declared by (`constructors`), whether a method needs a
  receiver (`methods_need_receiver`, Rust), whether a type's methods span files (`types_span_files`, Rust's `impl`),
  what a function that makes the type named after it starts with (`makers`: Go's `NewServer()` makes a `Server`), the
  generic types whose members are those of what they hold (`holders`: Rust's `Box`), and those one value is taken out
  of (`openers`: `Result`, `Promise`), and the methods that hand a function what such a type holds (`hands_on`: `map`).

## 12. Front doors and framework packs

`murdock intel entrypoints TARGET` walks from what changed up to the routes, jobs, listeners and screens it reaches,
in two groups: **intended** (the change edits the door's own file) and **collateral**.

- **A door does not end the walk.** Code that other doors also call (a notification provider's `send`, a door for its
  lookup by string, called by the push route too) is walked on to them: with a door on every provider, uptime-kuma's
  gauntlet went from 43 to 51 of 95 real doors, at the same precision.
- **A door is listed only with a way to it that can be shown.** A call that matches by name alone is not followed.
  With such links more doors were found, and more of them were wrong.
- What a door is comes from a **framework pack** (`framework.toml` and queries), never from Murdock's code. The format
  and the way to write one are in `skills/murdock-framework`.
- Later over earlier by name: the packs inside the program (`frameworks/`, which a development build reads live from its
  checkout), the signed catalog, this clone's own `.git/<ID>/frameworks/`, the repository's `.murdock/frameworks/`, then
  `MURDOCK_FRAMEWORKS=DIR` for writing one. A catalog pack loads only if signed by the key in the binary.
- **From one app to another by the path both write.** A pack marks a call that asks for a route (`@client.route`), and
  the walk goes from the route on to it, whatever language it is in: the daemon's `/v1/plan` to the phone's `useRead`.
  This repository's own packs are in `.murdock/frameworks/`, held to the phone's contract by `intel_own_packs`. It also
  breaks each route by itself, and every phone screen that writes the path must be named: a pack that no longer knows
  how the phone asks fails there.
- A change to the walk earns its place only by what `evals/reach/run.py` says over all its repositories: run it with
  `--check` on a debug build before and after. A rule for one case belongs in a pack.

### What Reach is for

Decided 2026-12-16 and narrowed on 2026-12-17: Reach keeps the edges
and the paths to them, and grades no contract. Certainty per step is decided and not built yet.

- **A reviewer's quick, honest first read of what a change touches**: where it goes, how far, and whether it reaches
  the edges, without reading the line counts. It is not proof, never runs code and is not test coverage. Tests are
  agents' work, outside Reach.
- **Precision matters as much as recall.** A door listed that the change does not reach alarms a reviewer for nothing.
- **Nothing dims, and nothing claims proof.** Reach never says a contract is the same, or that it held: on 96 judged
  changes the blast lab found 32 of 50 real behaviour changes keep their signature. No new languages, and no grading
  of contracts (breaking, dangerous, additive over carried types).
- **Gaps are loud**: a package no pack reads is "not read", and a door says what of it was not read, and why. Where no
  changed file counts as code, the answer names those taken for tests or generated code and says that they were not
  followed (`not_followed`).

### Door states

Each door has a state (`intel::entrypoints::State`), read off the doors each side of a changed file declares and the
code lines the change edits, never by running or compiling anything:

- **new**: its label is on no old side of the change. **removed**: on an old side and on no new one; it is listed
  though nothing reaches it. A handler renamed on the same route, or moved whole to another file, is the door it was.
  Whoever still asks for a removed door by its path is listed too, unless another door answers it, in a file the change touches or not.
- **edited**: the change edits one of its own code lines: its declaration, a decorator written over it, the header of
  the class it is in (a guard there guards it), or the call that registers it. A comment or a blank line is none.
- **reached**: none of the above; the change edits code the door reaches. It says nothing of the door's contract.

A page's route is compared only when its path is written out. Where it is a name (`internalRoutes.accounts.path`),
the page says "route not read" (`not_read`), whatever its state.

### What a call is not

- **An import is evidence only for what it brings into the call.** A declaration at the top of its file is called
  bare under the name the import binds, or on what the import binds whole (`import * as api`, Python's `import mod`).
  `import {Screen as Settings}` binds `Settings`, so the walk follows `Settings` in that file, and `Stack.Screen` is no
  call of `Screen`, aliased or not, nor is it on an imported `{Stack}` (`intel::imports`). An import whose bindings a
  line does not say (a wildcard) still counts for a declaration at the top of its file.
- **A method is reached through what its receiver is known to be**, never through an import of its file alone:
  `response.send()` in server.js is not `Notification.send` because server.js imports notification.js. Known is the
  class itself (`Monitor.sendStats`), a field typed in the class or in its constructor's parameters, a local or a
  constant at the top of the file made as one (`new T(…)`, `T.getInstance()`, `x: T`, read past a later `x = x.with()`), one that holds another's value (`y = x`, Rust's `x.clone()`),
  or an instance of a class the calling file constructs (`new SIGNL4()` in a registry, then `providerList[type].send()`).
  Anything else is not followed: on uptime-kuma's gauntlet, 2026-12-16, this took precision from 50% to 78% and lost
  two real doors, both reached by a wrong chain.
- **A variable is what the declarations it goes through say.** One taken out by a pattern (`Run::Fold(plan, _)`,
  `{ plan }: Props`) is what the variant or type holds there. One that holds what a call returns (`shop.plan()?`,
  `match made() { Ok(x) => x, … }`, `await load()`) is what that function writes as its result, and so is a call on the
  call itself. Which function is meant goes by the type it is called on, or by what the file imports. Of a tuple, a
  list, a loop or a function that writes no result nothing is known, and the call is not followed. Where two types have one name, the module written in front of it
  says which. `oracle_intel_types` holds this for Rust.
- **More that a declaration says of a variable** (Rust):
  - What a function is handed is what the call it is given to declares: `h` of `lists.of(repo, |h| h.keep(rows))` is the
    `Heard` of `f: impl FnOnce(&mut Heard) -> T`. A library's type that takes one type hands on that one,
    first, in the methods the pack names (`hands_on`): `this` in a listener on `cx: &mut Context<Main>` is `Main`,
    wherever it is written. Where nothing says what `this` is,
    it is the object the code runs on, as before.
  - A field is what its `struct` says, in whatever file, and so is a field of a field (`s.forge`, `self.app.store`).
  - What an `if` or a `match` gives is a type only where every branch that gives a value has that one.
- **A local is seen only in the function that declares it.** A closure (`const safeBeat = async () => …`) is a step
  of its own, reached from every bare use of its name in that function: called (`await beat()`) or handed on
  (`setTimeout(safeBeat, …)`, a door when a pack registers that call). A local never named again is its function's
  code. These steps cost no hop of the seven, and a declaration reached again by fewer hops is walked again from
  there. A function handed to a call as an argument (`[1].map(tick)`, or inside an object or array there:
  `use({ load })`, `use([load])`) runs where it is passed; a member handed on bare is not counted, as `isAfter(start)`
  hands on a local far more often.
- **A changed field reaches the code that reads it**, on a receiver typed as its class, not every user of the class.
  A type named only as the receiver of a static (`UptimeCalculator.getUptimeCalculator()`) is a call of that static;
  named as a type on the same line too (`List<Calc> xs = Calc.all()`), it is a use of the type. A class that keeps
  its own instance (`EmbeddedMariaDB.instance = new EmbeddedMariaDB()`, `Db.instance ??= new Db()`, Java's bare
  `instance = new Db()` in a static field, or `this.instance = new Store()` in a static method, where `this` is the
  class) is not made anew by whoever asks for it; a field each object has (`next = new Node(v)`) is no such keeper.
  Walked as uses of the class,
  `stopping = false` reached every caller of the singleton. A type still reaches whoever makes it new (`new D()`, a
  factory returning one, a view in a body) and whatever carries it in a signature.
- **What changed is where the walk starts, as narrowly as the change is.** A type whose changed lines of code all
  sit in methods walked on their own (`recalculateLoan` added to a builder) is followed only to what carries it in a
  signature, not to the 330 routes that make one; a line of its own (`extends A` made `extends B`) changes the type.
  Of overloads, the one the change is in starts the walk, and a call is dropped only where its arguments certainly
  fill another (`baseQuery()` is not `baseQuery(boolean)`): a parameter with a default or a `?` may be left out,
  varargs take any number, and a call whose arguments cannot be counted for certain (`new HashMap<String, Long>()`,
  a spread, a trailing closure) is kept. Of two overloads that take as many, a call passing a local whose type is
  written goes to the one taking exactly that type (`assembleFrom(loanId)` with `Long loanId` is not
  `assembleFrom(JsonCommand)`), but only where every argument the two differ on has a known type: `save(id,
  repo.find(id))` may be `save(Object, Loan)` as well as `save(Long, Rate)`. An implementation is the overload of its
  interface with its own parameter types.
  A changed line of a method storing an object it makes (`this.stripe = new Stripe({ apiVersion })`) reaches what
  reads that field, as an injected service has no caller; a value read by key (`cleanEnv(env, { … })`) gaining a key
  does not.
- **Making an object calls its constructor.** A changed constructor reaches every `new LoanChargeData(…)` (or
  `Svc()` where the language makes an object by calling its type) with as many arguments as it takes. The receiver of
  a chained construction is the type made: `new J1().run()` calls `J1.run`.
- **A stored field is its own type's.** A protocol it shares with other types owns it only when it declares it:
  another SwiftUI `View` writing `isLoading` means its own. A property with no written type is what it starts as
  (`var client = InstanceSocialClient()`). From a view's `body` to the view is no hop, as one screen is many views deep.
- **A type more than twenty types implement is a plug-in point.** Which one runs is picked as the program runs (a
  fineract command handler by its `@CommandType`, of 422), so a call on a receiver typed as it says nothing of any
  one: the walk does not follow it, and says so under its limits. Implementations are counted through the types
  between (`H1 implements Special`, `Special extends Handler`), and for the type the file means where two packages
  each declare one of the name. A call from the type's own code (`BaseJob.run` calling `step()`) is still followed,
  as it runs on the object it was called on. A pack can make the pick a door of its own.
- **Calls stay inside their language family** (the pack's `family`: web, JVM, native, each other language alone), and of two top-level
  types of one name an import goes to the file whose path it spells most of. A Rust method is never called bare, nor
  a free function after a `.`.
- **A path's words are modules.** `branch::plan()` calls the function in that module, found by the import or beside the
  file that says `mod branch;`, whatever local is called `branch`; `read::home()` uses no method `read`.
- **In Rust a name is what the file says it is** (`intel::scope`): what the file declares, or what its `use` lines lead to,
  through `as`, `pub use`, a wildcard and `mod`, into another crate by the name its `Cargo.toml` gives it. `Place` out of a
  library is not the new `Place` of the next file, and a call on a `FoldPlan` is one on `fold::Plan`. Where the files do not
  say (two of a name, one a macro declares, a `type` alias, a module `#[path]` puts elsewhere), the rules below decide. A free function found so is not
  followed on that ground alone, but one handed on under another name (`pub use land::plan as land`) is followed
  wherever a file writes that name and means it. `oracle_intel_names` holds this.
- **A path says which crate it is in.** `base::stack` is not the `stack.rs` of the crate that writes it, where the
  repository has a crate in a folder `base` (`Index::leads_out`). A first word that fits no folder says nothing, nor does
  `crate::session`: it may be another crate's module, taken in with `pub use base::session`.
- **Test code is no way in**, whether a file is a test by its name or its kind (`.murdock/kinds.toml`, for a fake host),
  or the pack marks the span `@test`. Eleven commands were once reached through the host a test makes.
- **The index keeps an import as its whole statement** (up to 2000 characters), never its pieces, and in JavaScript
  and TypeScript a module is only ever its quoted path. A fragment such as `{type Metrics, metrics}`, or a long import
  cut before its path, was read as an import of the module `metrics`, and joined two packages' `MetricsClient`s.
- **A walk cannot run its thread's stack out.** It runs on a thread of its own with a deep stack, whoever asks: a
  macOS background thread has 512 KB. A JAX-RS sub-resource locator's path is followed six classes up, on a list the
  walk keeps, with a file reading nothing while its mounts are worked out. Read inside the lookup, every file naming a
  class looked up its own mounts. On a Mac that went 190 calls deep and crashed the app.
- **Not followed yet:** a default export imported under another name (`import Settings from './VerificationSettings'`
  for `export default function Screen`): the index does not say which declaration is the default. A factory that does
  not write what it returns. And a method in Go: the index does not know
  the type it belongs to, so no call on a variable reaches one.
- **A type's name is not enough when two packages declare it.** A call on `Client` from a file that cannot see the
  changed `Client`'s file is a name match, and `this.start()` inside the other `Client` calls its own `start`.
- **A walk follows at most 5000 declarations**, seven calls deep, and says when it stopped. Seven calls bound every
  walk measured (the eval's 34 commits and the gauntlet's 44, 2026-12-16): the largest took 3033 declarations, the
  next 2431, the rest under 1900. A limit below that decided which doors a Fineract commit listed, and which ones
  hung on the order the walk met them in. Steps are taken shallowest first and each level by file and declaration,
  so at the limit, where it takes in nothing more, what it holds does not hang on the order of the changes.

### How much Reach shows

The walk's answer is complete; the command says what it comes to before listing it. `intel::causes::by_cause`
groups doors by the changed declaration they reach, the last step of each chain, by its file and name:

- Eight doors or fewer are listed whole (`FLAT`). Past that, a declaration that four or more reach (`GROUP_AT`) is a
  group: "330 routes reach CommandWrapperBuilder", then "most through X (k of n)" when one step is on more than ¾ of
  its chains.
- `intel entrypoints` prints this over the doors reached through shared code, on a way it can show
  (`causes::reached`), on top of its list.
- **The list is rows, nearest first** (`intel::rows`). A route and every screen that asks for it are one row. The doors
  the change does not edit come first; within one distance, a row whose door asks for something the change took away.
- **More than five calls away (`NEAR`) goes behind one line** that says how many there are and the command that lists
  them (`--all`). `--json` has every door, always. Five, because every right door of 30 breaks was within it.
- `intel impact` stops printing places after 400
  and says so; its `--json` has them all.
- Every reader counts one door per path, label and handler (`entrypoints::one_per_door`): a screen registered twice
  in a navigator is one door.

### When a door is missing

The person never writes a pack; their agent does. Where no pack applies, or the change edits a package no pack reads
(`unread`: the nearest folder with a manifest, where no door was reached from), `intel entrypoints` prints
`murdock reach teach [FOLDER]`. That command writes nothing. It prints what applies and from where,
the folder for this clone's own packs (`.git/<ID>/frameworks/`, which git never sees and every worktree reads), and the
skill's steps. A pack moves to `.murdock/frameworks/` and is committed only when the person asks to share it. So do
the labels and the baseline `reach label` and `reach check --save` write in `.git/<ID>/reach/`; the team's in
`.murdock/reach/` are read under them.

### A setup it cannot use (2026-12-17)

A repository's Reach setup can fall out of step with the Murdock that reads it.
`intel::reach_setup::check` makes one list of what cannot be used. Each entry has a kind, whose it is (the
repository's, or Murdock's own packs and catalog), what it costs and what puts it right:

| Kind | Costs | Put right by |
|---|---|---|
| a pack refused: a later `format`, a key this build does not know | doors may be missing | writing it again in this clone's own `.git/<ID>/frameworks/` |
| an applied pack's query its grammar no longer compiles | doors may be missing | writing the query again where it is, asking first if it is committed: the pack loads, so a copy under it would not |
| `.murdock/review.toml` does not parse | none of its settings are read | fixing it, after asking |

A refused pack goes by its manifest's `name`, else its folder's (`framework::pack_name`), and stops counting once a pack
of that name loads from anywhere, Murdock's own included. So following `reach teach` leaves nothing. Whose an entry is
comes from one place, `Source::whose`: the repository's for its own folder, this clone's and `MURDOCK_FRAMEWORKS`,
Murdock's for its own and the catalog.

`reach teach` lists each with its remedy; `intel entrypoints` and `frameworks` print them as `refused` lines; `doctor`
names them, Murdock's own included.

The intel index needs none of this: it carries its own version and is rebuilt when that changes.

### Before a release

Murdock's own framework packs are inside every build (`build.rs`), and a development build reads them live from its
checkout instead. The catalog, which would bring a fix without a release, is not live: it needs a signing key in
`CATALOG_KEY` (`intel/framework.rs`), a public host for `catalog.toml`, its signature and the packs, and the fetch that
fills `~/.config/<ID>/frameworks/`.

### Checking a repository's own doors

`murdock reach label REV` lists the doors found for a commit, and `reach label mark` takes a verdict on each. The verdicts are kept in
this clone's `.git/<ID>/reach/` until the person shares them in `.<ID>/reach/`. `murdock reach check` fails on three
things, each under a heading of its own:

- `LOST`: the packs stopped seeing something the code still has. It needs no labels. `intel::entrypoints::sight` reads
  the checkout, and the commit it left trunk at (`--since REV` names another), each with its own packs, and counts the
  doors, the doors with a known caller, and the calls. What was seen there and is not seen now is lost when the code
  still says it is there: its path is written where no pack reads it, a constant holds it that the file now uses, the
  declaration stands under another name, or a call still asks for the door. Otherwise it "went away with the change",
  which is printed and fails nothing. So a hook given another name fails the check, and a screen taken out does not.
- `REGRESSION`: beside the saved baseline, a real door is lost, or a wrong one is back.
- `MISSING`: a door is labelled real, is not listed, and was not in the baseline either. `--save` writes nothing while
  something is missing or lost.

A gap to live with is a label with `gap = true` and a reason, and every check prints it: `reach label gap LABEL
PATH WHY --rev REV` for a door of one commit, and without `--rev` (`labels/gaps.toml`) for what the packs do not see at all.
A pack kept only in this clone (`.git/<ID>/frameworks/`) has no earlier self, so an edit of its queries is not compared,
and the check says so.
Not seen: a path put together from pieces that are nowhere whole and whose end has no slash, a word without a slash that
moved to a file of another name, and a loss in the same change that also gives the path another text.

For a whole repository, framework or language, `skills/murdock-reach` runs a gauntlet: up to three rounds of Reach on
8 to 11 real merged changes, judged each round by a new critic subagent against the code, with pack fixes from its
critique between rounds. Each round's output is kept under `.git/<ID>/reach/gauntlet/`, and every round is scored from it
against the final labels, because `reach check` walks with today's packs and cannot score a round from before a fix.

## What was tried and is not coming back by accident

Handing a review agent a prepared package of related code changed nothing for one that can search, and cost more than
it gave (fourteen runs, 2026-09-12). The last version is `git show cddaae2:crates/core/src/intel/prepare.rs`.
