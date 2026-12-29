# First run

Onboarding in two steps: connect where your code lives (Bitbucket, GitHub, GitLab; email, token, the scopes it
needs), then tick the repositories. Home is there right after, with what is still coming in, and one line about the
coding agent. Not now and Open a local repository skip it.

## Sub-features

- `auto`: it comes up by itself for someone with no connection and no repositories who has not been through it.
- `from-settings`: Settings › Onboarding · show again opens it at the first step not done.
- `step1`: Connect where your code lives, Step 1 of 2.
- `bring`: Bring it over from another computer: which one, the number, then all of it (`murdock bring` is the command).
- `not-now`: closes it.
- `step2`: worked in lately, on this computer, the rest of the account; words find another; Look in another folder.
- `home-after`: Coming in, a repository that could not be read with Try again, no network, colours that failed, the agent line.
- `empty`: no repository, no clone, nothing in flight.
- `no-clone-card`: a name pressed in a repository without a clone: Choose its folder, Clone.

## How to get to it (user POV)

- Starting the app for the first time; Settings › Onboarding.

## Driving it with vm

Preconditions: `$V launch`. `scripts/first-run-world.py` makes a home nobody has been in, with a host of its own that
answers as its `team.json` says (`docs/ui-flow.md`). `R=$(cat target/verify-murdock/RUN/root)`.

| Action | Command | Observe |
|---|---|---|
| A new home | `MURDOCK_BIN=$PWD/target/debug/murdock scripts/first-run-world.py $R/new; export VM_WORLD=new MURDOCK_FAKE_TEAM=$R/new/team.json; $V up` | Step 1 of 2 comes up by itself |
| Connect | `$V key Tab; $V key Tab; $V type tok; $V key Return` | Step 2 of 2, repositories in groups |
| Pick | `$V press acme/billing-web; $V press "Add 1"` | home, its pull request, the agent line at the foot |
| Slow, failed | before Add, `"fail": "list_open_prs=slow 8"` or `"list_open_prs=500 no"` on a repository in `team.json` | Coming in, then its rows; or why, with Try again |
| Worked in lately, as a command | `$V sh lately --world new $PWD/target/debug/murdock repos search` | those first, each with why |
| No network | `"away": true` in `team.json`, later `false` | what is kept and one line; it comes back by itself |
| Nothing there | the script with `--bare`, `--empty` or `--many` | no clone, no repository, a long list |
| No clone | open the pull request, Code, `web/invoices.ts`; ctrl-click `request` | the card with Choose its folder and Clone |
| From Settings | `$V open murdock://settings/appearance; $V press Onboarding` | the first step not done |
| Not now | `$V press "Not now"` | onboarding closed |
| No pull request | `$V down; VM_WORLD=quiet MURDOCK_SANDBOX=no-prs $V up` | billing-api, and an empty list |

## Gotchas

- `bring` needs two homes, each with a `MURDOCK_TAILSCALE` program of its own that says who is who, on two addresses of
  127.0.0.0/8, and a `MURDOCK_INSTANCE` each: `world` in `crates/desktop/tests/cli_bring.rs` has both programs' answers.

- `maybe_onboard` (`crates/desktop/src/app/onboarding.rs`) starts it on the fake host only with `MURDOCK_FAKE_TEAM`.
- `team.json` is read again at each call. A repository's `fail` is read when it is opened, which is when it is ticked.
  One with a clone asks for its pull requests twice, so both must fail: `list_open_prs=500 no;list_open_prs:2=500 no`.
- Languages are downloaded only where `MURDOCK_PACKS_HOST` names a server: one that passes on what github.com says.
- The system's folder dialog does not open here unless something answers `org.freedesktop.portal.FileChooser` on the
  bus in `$R/runtime/bus`. Tests hand its answer to the code behind it (`picking.rs`, `no_clone.rs`).
- In such a home git reads `git@bitbucket.org:acme/` from a folder, so `repos add PATH` takes a clone with that
  address for a local one. An `https://` origin is not rewritten.
