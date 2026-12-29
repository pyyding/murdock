---
name: murdock-framework
description: Teach Murdock a repository's front doors — the routes, screens, IPC channels, jobs and listeners `murdock intel entrypoints` walks a change up to — by writing a framework pack into this clone's own pack folder (`murdock reach teach` names it), tested, and moved into the repository's `.murdock/frameworks/` only when the person asks to share it. Use when the user says Murdock finds no or wrong routes/screens/APIs for a change, "map our framework", "Murdock doesn't know our routing", "add front doors for <framework>", or when `intel entrypoints` says no framework pack applies or a folder is not read, or sends you to `murdock reach teach`.
---

# Murdock framework pack

`murdock intel entrypoints <target>` lists what a change reaches: **intended** front doors (the
change edits the handler or its contract) and **collateral** ones (reached through shared code),
each with its chain of calls, plus the migrations and contract types it touches. What a *front
door* is comes from **framework packs**: tree-sitter queries plus a little TOML. When a
repository's doors are missing or wrong, you write its pack, so the person does not have to.
Write it in this clone's own folder, `.git/murdock/frameworks/<name>/`: git never sees it and
every worktree of the clone reads it. Test it against the repository's own code and a real
change. Never write into the repository's committed files unasked: move the pack to
`.murdock/frameworks/` and commit it only when the person wants their team to have it.

## The loop

```sh
murdock reach teach [FOLDER]             # what applies, where this clone's packs go, these steps
murdock frameworks                       # which packs apply here, and why (or why not)
murdock intel entrypoints <target>       # the symptom: no doors, wrong labels, noise
murdock intel tree PATH --lines 40-60    # the syntax tree to write a query against
murdock intel doors PATH                 # what the applied packs find in one file
murdock frameworks test [NAME] [--bless] # the pack's own samples against their .doors
murdock reach label <rev>                # a real commit's doors, numbered, with what was said of them
murdock reach why <rev> N                # one door's chain, a line a hop, and why the walk took it
murdock reach check [--save]             # what the packs see and lost from sight, then every labelled commit
```

1. **Find how this repository declares a way in.** Read a route file, a controller, the
   navigator, the IPC setup. Name the shape (see "Three shapes" below). Look for the
   framework's own name in `package.json`, `build.gradle(.kts)`, `pom.xml`, `Package.swift` or
   `requirements.txt` for the detect rule.
2. **Look at the tree.** `murdock intel tree <file> --lines A-B` prints every node with its field
   name (`function: (member_expression)`) and leaf text. Write the query against those names.
   Do not guess them, because grammars differ: TypeScript puts an `export class`'s decorators on
   the `export_statement`, and Kotlin calls are `call_expression` + `call_suffix`.
3. **Write the pack** in `.git/murdock/frameworks/<name>/` (format below; `reach teach` prints
   the folder, which is the main clone's `.git` even from a worktree).
4. **Check one file.** `murdock intel doors <file>`: every door with its label, verb and path. Fix
   the query until the list is exactly the doors in that file, no more (a `map.get(...)` is not
   a route) and no fewer.
5. **Add tests.** Copy a few representative snippets into `<pack>/tests/` as source files,
   covering the forms the repository uses and one thing that must *not* match. Run
   `murdock frameworks test <name> --bless`, read every line of the `.doors` files it writes,
   and fix the query if any line is wrong before blessing again.
6. **Label real changes.** Pick three to five merged commits that touch handlers, of the kinds
   this repository has (a route edit, a shared service, a DTO). For each, `murdock reach label
   <sha>` lists the doors with their chains; give each a verdict — `reach label mark <sha> 2,3 real
   "WHY"` or `… wrong "WHY"` — by asking: would a reviewer of this change want to open this door?
   Judge the door, not the chain: a right door on a weak chain is real. Write down a door the
   walk should list and does not with `reach label missed <sha> LABEL PATH "WHY"`. Where the code does not let you
   decide, leave the door without a verdict rather than guess. When the user knows the code
   better, show them the list and let them say; their verdicts are the ones to keep.
7. **Check, and keep the baseline.** `murdock reach check` first counts what the packs see, "35 routes,
   31 with a known caller", beside the commit this work left trunk at: read it, because a route with no
   caller may be a way of calling the pack does not know. Then it prints recall and precision over
   every labelled commit; `reach why <sha> N` shows why a wrong door was reached, hop by hop,
   which says whether a query (too wide, wrong scope) or the walk itself is to blame. When the
   numbers are right, `murdock reach check --save` keeps them as the baseline: from then on
   `reach check` fails on a real door lost or weakened, or a wrong one back, so the next edit of
   the pack — yours or anyone's — is checked against what the people who know the code said.
   It fails, and saves nothing, while a door you wrote down with `reach label missed` is still not listed
   (`MISSING`), or while the packs stopped seeing a door or a call the code still has (`LOST`: a hook
   renamed, a path moved into a constant). Teach the pack first. A gap that has to stay is said openly
   and with its reason, `murdock reach label gap LABEL PATH "WHY" --rev <sha>` for a door of one commit, and
   without `--rev` for what the packs do not see at all: every check then prints it. `LOST` compares
   the code, and committed packs, with an earlier commit. A pack still in `.git/` is read as it is now on both
   sides, so after an edit of its queries compare `intel doors` and the counts yourself.
8. **Hand it over.** Tell the user what the pack recognises, the recall and precision on the
   labelled commits, and what it still does not cover. The pack, the labels and the baseline
   stay in this clone (`.git/murdock/frameworks/`, `.git/murdock/reach/`); ask whether to share
   them. If yes, move them to `.murdock/frameworks/<name>/` and `.murdock/reach/`, where the
   team's labels are read too; they are the person's to commit.

A pack in this clone's folder replaces a catalog pack of the same name, and one in
`.murdock/frameworks/` replaces both, so the same loop fixes a pack Murdock ships.

This loop fixes the doors of one change. When Reach is wrong across a repository, a framework
or a language, use the **murdock-reach** skill: it runs this loop inside rounds judged by a
fresh critic on many real changes, and keeps the before and after.

## Pack format

```
.git/murdock/frameworks/<name>/       or .murdock/frameworks/<name>/ once shared
  framework.toml
  <language>.scm      one per language: typescript, tsx, javascript, java, kotlin, swift, python, csharp …
  tests/<sample>      source files, each with <sample>.doors written by --bless
```

```toml
format = 1
name = "fastify"
version = "1.0.0"
covers = "fastify >=4"                 # the framework versions the queries are written for
note = "Fastify routes"

[detect]                               # which repositories it applies to
files = ["package.json", "**/package.json"]   # globs look four folders deep, skipping node_modules and build output
matches = ["\"fastify\""]              # any file holding any of these; omit `matches` to mean "exists"
scope = "package"                      # npm workspaces: cover only the folders whose manifest matched.
                                       # Leave out where deps are central (Gradle catalog, one pom).

[paths]                                # optional: migration tools
migrations = ["**/db/migrate/**"]

[labels]                               # optional: how a door kind reads
route = "{method} /{route}"            # {method} {verb} {path} {route} {name} {kind}

[scope]                                # optional: the files its doors may be in
files = ["**/routes/**"]

[file_routes]                          # optional: a route's path from its file's name
root = "routes"                        # the folder of route files
convention = "flat"                    # React Router / Remix flat routes

[[specs]]                              # optional: routes a document declares, not the code
format = "openapi"                     # OpenAPI 2/3, YAML or JSON
files = ["**/openapi.yml"]             # each operation's operationId names its handler method
```

A pack with only `[paths]` (a migration tool) and no queries is fine, and so is one with only
`[[specs]]`: when the routes are generated from a spec at build time (openapi-generator's
`interfaceOnly`), no annotation in the repository names them, and Murdock's own `openapi` pack
reads them from the spec instead — the handler is the method named for the `operationId` in a
class implementing a type the repository does not declare.

## Captures

| Capture | On | Meaning |
|---|---|---|
| `@door.<kind>` | the declaration or the registering call | a front door. Kinds with built-in labels: `route`, `graphql`, `page`, `screen`, `ipc`, `job`, `listener`, `app`. Any other word works and reads as `<kind> <path or name>`, or as its `[labels]` template |
| `@name` | the declaration's name identifier | **annotated** doors only. Leave it out for doors registered by a call |
| `@path` | a string or expression | the route path, channel, screen name, event |
| `@verb` | anything | text the HTTP method is read from (`GetMapping`, `post`, `method = RequestMethod.DELETE`) |
| `@prefix` + `@prefix.path` | a container (class, export) and its path | prepended to every route inside the container |
| `@mount` + `@mount.path` + `@mount.target` | a declaration that hands requests to another class (JAX-RS sub-resource locator), its path, and the class's name | prepended (under the prefixes around the mount) to every route of the target class, in any file; a declaration that is itself a route mounts nothing |
| `@component` + `@name` | a class | rendered by a template: its methods climb to it, and it climbs to whatever names it (a route, a parent's `imports`, `dialog.open(X)`) |

| `@client.<kind>` + `@path` | a call in another app | it asks for the door of that kind with that path (`useRead('/v1/home')`): the walk goes from the door on to the code the call is in, in any language. With a `@verb` too, only the door of that method. `${…}` as a segment is one the route takes; `build/log` with no slash in front is the route's end |

`(#set! path "/v1/comment")` and `(#set! verb "POST")` say what the code does not write out, as for a match's last arm.

Names starting with `_` are for predicates only (`@_m (#eq? @_m "ipcMain")`).

## Three shapes, with one example each

**Annotated**: the declaration carries the door. Capture `@name`.
```scheme
(method_declaration
  (modifiers (annotation name: (identifier) @verb (#match? @verb "^(Get|Post)Mapping$")
    arguments: (annotation_argument_list (string_literal) @path)?))
  name: (identifier) @name) @door.route
```

**Registered by a call**: no `@name`. The door is the call's span: a change inside it is that
door, a handler named or called inside it reaches it, and a deleted one shows as removed.
```scheme
(call_expression
  function: (member_expression
    object: (identifier) @_r (#match? @_r "^(app|router|[a-z]*Router)$")
    property: (property_identifier) @verb (#match? @verb "^(get|post|put|patch|delete|all)$"))
  arguments: (arguments . (string) @path . (_))) @door.route
```
The receiver filter (`@_r`) matters: without it, every `map.get("x", …)` is a route.

**Rendered**: a screen in a navigator, or a component.
```scheme
(jsx_self_closing_element
  name: (member_expression property: (property_identifier) @_s (#eq? @_s "Screen"))
  (jsx_attribute (property_identifier) @_n (#eq? @_n "name") (string) @path)) @door.screen
```
React components (capitalised functions, `memo(...)` constants) and SwiftUI `body` properties
already climb on their own. Only Angular-style template classes need `@component`.

## When the answer is still wrong

- **No doors at all:** start with `murdock frameworks`. No pack applies → the detect rule did
  not match (the pack lists what it looked for), or there is no pack for this framework yet:
  write one. A pack applies but finds nothing → `intel doors <a handler's file>`; for a spec
  pack, its `specs:` line says how many operations it read and from where, and says so when its
  globs match no file. A repository pack in `.murdock/frameworks/` replaces Murdock's own of the
  same name, so a stale one there hides the shipped one.

- **Nothing reached, but the door is in `intel doors`:** the walk lost the way. Run
  `murdock intel impact <target>` to see what the change touches, and `murdock intel uses NAME`
  for each step up. A step through something Murdock cannot see (dependency injection by
  string, reflection, a template file the language pack does not index) is a real limit. Say
  so instead of forcing it.
- **Too many doors:** read a door's chain with `murdock reach why <rev> N`. A pack that
  matches too much (missing receiver filter, test fixtures under a scanned folder) shows in
  `intel doors`.
- **Wrong labels:** use `[labels]`, or capture `@path` / `@verb` on the right node.
- **The language is not read at all** (`no grammar reads …`): `murdock packs` lists the
  installed languages, and `murdock packs add NAME` installs one from the catalog.
- **A walk rule that no query can express** (a new way code is reached): that is Murdock's code,
  not a pack. Say what you found and stop.
