# Did this commit break another of our apps?

You were given a commit and its repository. Answer for each app that calls it. `map.md`, beside this file, says which apps
those are and how to find a use in them. **The map is where to look, never the answer.** The answer is in the code.

Change nothing in any repository: no checkout, no fetch, no commit. You read with `git show`, `git grep` and `git log`.

## 1. Read the map, and find the repositories

Read `map.md` whole. It names a repository by its remote address. Find the clones on this computer: compare that with
`git remote get-url origin` in the folder you are in, the folders beside it, and wherever the person keeps their code. A
repository you do not find is answered with "could not tell: not on this computer". Do not clone it.

## 2. List what the commit takes away

Read all of `git show COMMIT` (for a merge, `git diff COMMIT^1 COMMIT`), also where the title sounds harmless. Write down
everything a caller could have relied on, **before you run any tool that lists it for you**:

- a route that is gone, renamed, moved, or answers another method;
- a field or value that is no longer **sent**, has another name, another type, or can now be empty;
- a parameter or field that is no longer **read**, has another name, or is now required;
- another shape around the same data, another status, another default, another right that is needed.

What a program sends and what it takes are two things. A name that still stands in the code may be there only for the other
one, for old files, or in a comment. For a type, follow it to the routes that send or take it.

If the commit takes nothing away, that is the answer for every app: say what it adds or changes inside, and stop.

## 3. Look in each caller, as it was then

Take each app the map says calls this API, also through a shared package. Read it as it was on its main branch just before
the commit, because later commits may already hold the repair:

```sh
git show -s --format=%cI COMMIT                                    # in the API's repository: when
git log -1 --first-parent --before=WHEN --format='%H %cs' BRANCH   # in the caller: the commit to read, REV
git grep -n 'WORDS' REV -- . ':!*.lock'
git show REV:PATH
```

`BRANCH` is `origin/main`, or whatever its main branch is called. For a commit that is not merged yet, read the newest commit.

Search as the map says for that caller. Addresses are often put together from pieces, so search for the last parts alone, and
for a field in the ways its language writes it (`created_at`, `createdAt`). Then read the lines you find: is this really a call to
this API, does it use what is gone, and does it do so in the version that is asked for?

The map can be out of date. If a caller's code is not as it says, trust the code, and say that the map is old.

## 4. Answer

Start with one line for all: which apps break, or that none was found to. Then for each app one of these:

- **Yes**: what is gone, and each line that still uses it (`path:line` and the line itself), at which commit and day, and what
  the person would see go wrong.
- **No**: what you searched for, where, and at which commit and day.
- **Could not tell**: what stopped you, and what would settle it.

"Yes" is for an app that uses what is gone. What only might go wrong is "could not tell". Never write that something is safe,
or safe to remove. Nobody was *found*, in the repositories of the map, and what the map lists as not read was not
looked at. Say that when it matters here.

`frameworks/`, beside this file, holds what {NAME} was taught while the map was made. With {NAME} installed,
`{PREFIX}FRAMEWORKS=PATH_OF_THIS_FOLDER/frameworks {CLI} intel entrypoints COMMIT`, in the API's repository, lists the routes a
commit reaches. Run it after your own list of step 2 is written, and add what it has and you do not. What it does not
list is not safe: a pack reads only the ways of writing a route it was taught.
