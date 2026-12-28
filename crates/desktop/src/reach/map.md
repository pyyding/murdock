# Map these repositories

You are making a map for other agents. One of them will later stand in one of these repositories, or on a coworker's
computer, and be asked: "did this commit break another of our apps?" It can read code as well as you can. What it cannot
know is that the other repositories exist, which one calls which, and how to find a use there. Write down that, and
nothing it can read for itself.

**Read only.** In the repositories you change nothing: no file, no commit, no checkout, no fetch, no pull. You also run
nothing that belongs to them: no install, no build, no script. Everything you write goes into `{MAP}`.

## 1. Read each repository

Read the main branch as it is on this computer (the commits are in the list above). If other work is checked out, read
with `git show REV:PATH` and `git grep PATTERN REV`.

For each repository, find:

- **What it serves**: which API, where its routes are declared, how a route's whole address comes about (what stands in
  front of it, and where that is written), and where the types it sends and takes are. A description of the API
  (OpenAPI, GraphQL, proto) that is made from the code counts too: say which file, and what makes it.
- **What it asks for**: which of the other repositories, or which outside API, and through which files. Look for the
  calls (`fetch`, `axios`, `http`, `URLSession`, `Retrofit`, a client of its own), for the setting that holds the API's
  address, and for the other repositories' names.
- **How an address is put together there**, from the setting to the last part, with the file and line of each step.
  This decides whether a search finds anything: where `/api/v2/orders/open` is written as `"orders/open"`, a search for
  the whole address finds nothing.
- **Where it reads what comes back**: its own types, generated ones, or fields read straight off the answer.
- **What they share**: a package, generated client or schema that one makes and another uses. A change there reaches
  every user of it.

`{CLI} frameworks` in a repository says which of {NAME}'s framework packs apply to it, and `{CLI} intel doors PATH` lists
the routes they find in one file. Both read what is checked out, not the main branch. Use them where they apply, and
check them against the code.

## 2. Teach a framework no pack knows

Do this for a repository that **serves** something where no pack finds its routes, or finds them wrong. `{CLI} reach teach`
there prints how to write a pack. Two things are different here:

- write it in `{MAP}/frameworks/NAME/`, not where `teach` says, because nothing is written in a repository;
- put `{PREFIX}FRAMEWORKS={MAP}/frameworks` in front of each {NAME} command, so that it reads your pack.

It is done when `intel doors` lists exactly the routes of two or three real files and `{CLI} frameworks test NAME`
passes. If it says no grammar reads the language, do not install one: write under "Not read" that no pack covers it, and
describe in the map how its routes are written. That is enough for an agent.

## 3. Write `{MAP}/map.md`

One file, short enough to be read whole: about 15 lines for a repository, fewer for a small one. Plain sentences. Name
files with their line, and copy an example of a line wherever the way it is written matters. In this order:

```markdown
# Map of our repositories

Made on DAY by an agent. It says where to look. It is never the answer: read the code.

| Repository | Serves | Asks | Read at |
|---|---|---|---|
| github.com/acme/orders | the orders API | - | main 1a2b3c4d5e6f, 2026-01-31 |
| github.com/acme/shop | - | orders | main 6f5e4d3c2b1a, 2026-01-30 |

## github.com/acme/orders

Serves the orders API. Routes are in `src/api/*.ts`, one file for each subject. `/api/v2` is put in front of all of them
in `src/server.ts:31`. What it sends is in `src/dto/`; what it takes is checked in `src/validate/`, apart from that.
Called by: shop.

## github.com/acme/shop

Asks orders, through `src/http.ts` and nowhere else. The address is put together in `src/http.ts:22`: the setting
`ORDERS_URL`, then `/api/v2/`, then what the caller gives: `get("orders/open")`. So search for the last parts without a
slash in front (`orders/open`). An id is filled in as `${id}`, so search for the words around it. Answers are typed by hand
in `src/types/orders.ts`. Fields keep the API's names, but `src/map.ts` turns snake_case into camelCase: search for both.

## Not read

- What you could not follow, and why: an address made as the program runs, a folder with no code, a service that is
  called but is not among these repositories.
```

- Write each repository's address exactly as in the list above. Do not take it from `git remote`: that one can hold a password.
- No path on this computer that starts at the root or in a home folder, no name of a computer or a person, no secret and no value of a setting.
- Say what is there, not what you think will go wrong. No advice, no list of weak places, no history.
- Describe each caller as a whole. A list of every address it asks for is out of date in a week: say how to find them.
- "I found no caller" is written as that, with where you looked. It never means that nobody calls it.

If there is a `{MAP}/map.md` already, correct it instead of starting over. Read again what has moved since the commit in its
table, and keep what is still true.

## 4. Check it

- `grep -nF {OWN} {MAP}/map.md` and `grep -nE '://[^/ ]*@' {MAP}/map.md` print nothing: no path of this computer, no login.
- Take one address from each caller, follow only what you wrote about how to search, and see that it finds the line.
- Every repository in the list above is in the table or under "Not read".
- `git status --short` in each repository says what it said before.

## 5. Tell the person

What you mapped in a few lines, what you could not read, and these two things, word for word:

> Ask any agent, in any window: "Follow {SHOWN}/check.md: did commit X in repository Y break another of our apps?"

> For the AGENTS.md of a repository that others call, one line:
> `{LINE}`

A coworker needs only the folder `{SHOWN}`. It works with their own clones, wherever those are.
