# Which page, and which command

One page per area. A page not named here is what its name says, and `docs/cli.md` has every command.

| Area | Read |
|---|---|
| What words and states mean, when the app must ask, `murdock://` links | `ui-flow.md` |
| Every key of `config.toml`, and what leaving it out means | `config.md` |
| Where tokens live, design lints, accessibility floor | `design.md` |
| What Bitbucket, GitHub, GitLab and Jira do that they do not document | `hosts.md` |
| How a search matches and ranks, and the table of real searches to add to | `search.md` |
| Writes that do not wait for the host | `optimistic.md` |
| What a host requires before it merges, per branch | `merge-rules.md` |
| Restack, fold, undo | `stacking-model.md` |
| Logs, memory limit, retries, host request budget, speed | `robustness.md` |
| The phone and other computers on another version | `contract.md` |
| Reports agents put on a pull request | `artifacts.md` |
| The prompt that sets up a person's agents, `murdock rules` | `agent-setup.md` |
| A change page's settings, analysers | `review.md` |
| T3 Code: which thread built a change, and what is handed to it | `ui-flow.md`, "T3 Code" |
| Mermaid diagrams, and what Bitbucket gets of them | `diagrams.md` |
| Where a pull request's pictures and files go | `media-adapters.md` |
| Language packs, libraries, Reach | `code-intelligence.md` |
| The languages in the app, how they are made and taken out, and the signed list | `packs.md` |
| Releases: building, version, keys, how an installed app updates itself | `release.md` |
| Feedback and crash reports: what is taken out, what is not covered | `reports.md` |
| The daily jobs that update crates and models, the release smoke test | `upkeep.md` |
| The website: docs pages, feedback and crash reports, publishing it | `site/README.md` |
| Front doors missed in a repository | `skills/murdock-framework`; across a repository, framework or language: `skills/murdock-reach` |

`skills/murdock-prepare` has an agent write a pull request's title and description. It waits there: nothing
installs or offers it yet.

## Reading a change

`TARGET` is a PR number, branch, commit, `base..head`, `staged`, `unstaged` or `uncommitted`.

| Question | Command |
|---|---|
| What changed, and the hunk ids to anchor on? | `murdock diff TARGET [--patch]` |
| Would the host merge it now, and if not, why? | `murdock pr PR checks` |
| What does the PR say, and its reviewers? | `murdock pr PR`, `murdock comments PR` |
| Why is CI red? | `murdock builds PR --log --tests` |
| Do auth and the host client work? | `murdock prs` |
| What did this change break in the linters? | `murdock check TARGET` |
| Which routes and jobs does it reach? | `murdock intel entrypoints TARGET` |
| Who else uses what it changed? | `murdock intel impact TARGET`, `murdock intel uses NAME` |
| Where is a name declared? | `murdock intel peek NAME --from PATH` |
| Why is this code uncoloured? | `murdock highlight TARGET [PATH]` |

`intel` matches names in syntax trees. Treat a hit as a lead.

## When something is wrong

| Question | Look at |
|---|---|
| What did the app just do? Why was it slow? | `./scripts/log.sh [N]`; `grep WARN` first |
| What does one command cost? | `MURDOCK_LOG=debug cargo run -p murdock -- diff 15` |
| What do merges, pushes and loads cost? | `./scripts/report.sh [SINCE]` |
| What do opening, a flow or a frame cost? | the benches in `robustness.md` |
| Why does a branch think its parent is X? | `murdock history`; a wrong record: `stacking-model.md` 13 |
| How do I put branches back? | `murdock undo --list`, then `murdock undo` |
| Is the setup right? | `murdock doctor`, `murdock auth`, `murdock secrets` |
