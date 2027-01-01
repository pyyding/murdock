# Murdock: agent notes

Read `CONTEXT.md` first: what the product is, what it is not, and the few hard rules. `docs/README.md`
says which page holds what and which command answers what. How the app looks today is no rule.

Read `crates/desktop/AGENTS.md` before work on the window or the command line, and
`apps/mobile/AGENTS.md` before work on the phone app.

## Where you are

Several checkouts are worked on at once: the main one and git worktrees. Every script and `just`
recipe (`just --list`) touches only the checkout it runs in.

- **Main checkout:** after a task that touches code, run `just run` to rebuild and relaunch the app.
- **Worktree:** relaunch nothing unless asked. Finish with the headless command that shows the change.
- After deleting `target/`: `./scripts/worktree-setup.sh` before a build, or every dependency is built again.
- Run `murdock X`, wherever this file names it, as `cargo run -q -p murdock -- X`. A `murdock` on PATH is another build.

## Never

- **The user's own windows:** never drive or capture them, and never start the app itself: a guard stops Claude, not
  Codex. `just up` starts the app unseen. It reads their
  real config and repositories, only the host is fake, so a click can change them.
  `scripts/sandbox.sh DIR CMD…` runs any command in a made-up home instead.
- **Their settings** (`~/.config/murdock`, `~/.claude`, `~/.codex`): never write them unless asked, from a
  shell either. Guards stop file edits and `git config --global`; a script sets `GIT_CONFIG_GLOBAL` too.
- **Processes:** end only what you started, by the pid you kept. A guard stops `pkill NAME`, not
  `kill $(pgrep NAME)`.
- **`main` at the host:** never rewrite or delete it.

## Before a commit

- Code: `./scripts/check.sh` must pass. It builds nothing when only scripts or notes changed.
- Some tests alone: `just test --test 'oracle_git_*'` or `just test --lib -- NAME`. Not `cargo test -p …`,
  which builds the dependencies again.
- Documentation only: `git diff --check` and `just docs-due` instead.
- The phone app only (`apps/mobile`): `just mobile-check` (2 s) instead. The full check too where its `package.json`,
  `app.json` or the types in `src/api` change.
- Anything under `site/`: `npm run check` there.
- Keep no todo file.

## Local PR workflow

Every finished change lands through a **local PR**: a tracked local branch with a chosen parent.
It sends nothing anywhere.

1. On `main`, make a task branch before editing.
2. Read `murdock pr conventions`, write the title and description that way, then run
   `murdock track main --title TEXT --description-file FILE`. Do it even for one commit, and name
   another parent if the branch sits on one.
3. When the task is done, and unless it says not to land, merge it into `main` and `git push origin main` without
   asking. Merge from the main checkout (a worktree cannot check out `main`), fast-forward where possible.
4. Do not push task branches, or open, edit or merge forge PRs, unless the user asks.

## Ask the person first

- Exit code 3 means a command printed its plan and changed nothing. Show the plan, get a yes, then run
  it again with the `--yes=CODE` it printed. At another 3 the plan has changed: show the new one.
- `murdock sync` leaves two things for a yes, each with its own `--yes=CODE`: closing a pull request and moving
  somebody else's. It does the rest and exits 0; no undo takes back what it tells the host.
- "Make this one PR": `murdock fold` on the top branch, no new branch.
- Undo by the ID your command ended with: `murdock undo ID`. The newest may be somebody else's.
- A push that "needs a person's yes" rewrites trunk or a base. Ask before you add `--rewrite BRANCH`.
- `murdock merge setup` prints what stack merges need. Show it and ask before any `murdock merge setup edit`.

## Writing code

- **Mistakes:** one that a linter could have caught becomes a rule, not a note. A test only as **Lasting tests** says.
  A note is one line, at most two short sentences.
- **Name:** paths, refs, usage lines and user-facing prose take the name from
  `crates/core/src/brand.rs` (`NAME`, `CLI`, `ID`, `SCHEME`). Never write the word itself.
- **Secrets:** tokens go in the system's secret store (`core/secrets.rs`), never in `config.toml`,
  `machine/remotes.json` or the repository.
- **Made-up names** in tests, texts and pictures. The check refuses those in `.git/private-names`, but reads no picture.
- **Git:** run it through `git::Git`. A name becomes a revision with `Git::rev`; `not_a_rev` is for paths,
  messages and full ref names.
- **Undo:** a write to the host that a stack operation makes goes through `Cached::noted` (`forge/cache.rs`).
- **Lasting tests:** keep one where work or data could be lost (stacks, undo, push, tokens).
  Prove anything else once and say how in the description.
- **Oracles:** such code with a rule you can state gets an oracle or a new law in the same change
  (`skills/murdock-oracles-explore`). An edge case it finds that nobody decided goes under **Open** in
  `docs/oracle.md` with the law ignored. Do not decide it yourself.
- **Speed:** measure before and after any change meant to make something faster.

## Pull requests, comments and CI

- Read them with `murdock diff`, `pr`, `comments` and `builds`, never through the host's MCP or web page.
- To mention a person in a comment, use the handle from `murdock members`. A typed name notifies nobody.
- After editing config or state by hand, run `murdock refresh` so the open app reads it again.
- Screenshots or other artifacts the user asks for: `murdock artifact add FILE --caption TEXT` as you take each one
  (`skills/murdock-artifacts`). It needs no local PR.
