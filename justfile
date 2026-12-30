# The dev lifecycle, the same in the main checkout and in any worktree: each recipe works out
# which checkout it runs in (scripts/instance.sh) and touches only that checkout's app. The
# scripts are the real thing; this is their index.

# A recipe takes its arguments as "$@" and "$1": `{{…}}` pastes them into the line, and the shell reads them again.
set positional-arguments

default:
    @just --list

# fmt, clippy without a warning, tests — what has to pass before a commit
check:
    ./scripts/check.sh

# tests, side by side and with what is already built: just test --test 'oracle_git_*', just test --lib -- NAME
test *args:
    @./scripts/worktree-setup.sh >/dev/null
    @./scripts/run-tests.py "$@"

# other people and old clutter around a clean-up, drawn for that long and counted by kind: just others 10m [keep] [LAW…]
others *args:
    @./scripts/worktree-setup.sh >/dev/null
    @./scripts/others.py "$@"

# the macOS code, type-checked on Linux (nothing is linked or run): just mac-clippy
mac-clippy *args:
    @./scripts/mac-clippy.sh "$@"

# public docs pages that describe code changed since they were last checked (site/README.md)
docs-due:
    node site/scripts/covers.ts check

# rebuild and relaunch this checkout's window (main: the main app; worktree: its own instance)
run:
    ./scripts/restart.sh

# the component lab: the app's own pieces on sample data, rebuilt and reopened on every save (app/lab/)
lab:
    ./scripts/lab.sh

# pictures of the lab's scenes at half-screen and full width: just lab-shots [OUT_DIR] [SCENE…]
# (MURDOCK_LAB_SIZES="960x1050 1920x1050" picks the sizes)
lab-shots *args:
    ./scripts/lab-shots.sh "$@"

# every picture of the public docs, made again from a made-up team at twice the pixels, in light and as NAME-dark: just docs-shots [NAME…]
# (MURDOCK_DOCS_OUT=DIR writes them elsewhere; MURDOCK_HEADLESS_BIN=APP takes an app that is built)
docs-shots *args:
    ./scripts/docs-shots.sh "$@"

# follow this checkout's app log
log n="50":
    ./scripts/log.sh "$1"

# per-flow runs, timings and outcomes from this checkout's log
report since="":
    ./scripts/report.sh "$1"

# this checkout's app on an invisible display, for driving and recording (fake host)
up url="":
    ./scripts/headless.sh up "$1"

# open a path / path:line / base in the headless window
open +args:
    ./scripts/headless.sh open "$@"

# xdotool on the headless display: `just x key ctrl+k`
x +args:
    ./scripts/headless.sh x "$@"

# one screenshot of the headless window
shot file:
    ./scripts/headless.sh shot "$1"

# start recording the headless window; `just stop-record` finishes the file
record file:
    ./scripts/headless.sh record "$1"

stop-record:
    ./scripts/headless.sh stop-record

# `export DISPLAY=…` for driving the headless window with other tools
env:
    @./scripts/headless.sh env

# stop the headless app and its display
down:
    ./scripts/headless.sh down

# fast-forward the main checkout to origin/main, rebuild + relaunch the app, relink the skills
update:
    ./scripts/update.sh

# the design eval: pictures of the lab's scenes at 14" and 27", lint and the panel's pack (evals/design/)
design-eval out="target/design/latest":
    python3 evals/design/run.py all "$1"

# the visual regression gate: picture every scene and compare with main's (`update` to re-baseline)
design-gate *args:
    ./scripts/design-gate.sh "$@"

# the phone app's copy of what crosses, and the contract's fixtures; with a name, kept as that release (docs/contract.md)
mobile-types keep="":
    MURDOCK_BLESS=1 MURDOCK_KEEP="$1" cargo test -q -p murdock-core --lib remote::contract

# the phone app on an iPhone simulator on Linux: just phone (lists what it can do), just phone up
phone *args:
    @./scripts/phone.sh "$@"

# the phone app's lint, types and tests
mobile-check:
    . ./scripts/instance.sh && packages && cd apps/mobile && npm run -s check

# a sandbox repository and its daemon, for the phone app to pair with: just mobile-demo [DIR]
# (HOST and PORT pick where it listens, 127.0.0.1:7467)
mobile-demo *args:
    ./scripts/mobile-demo.sh "$@"

# cut a release and send it out (docs/release.md): just release cut|ship|check|build|manifest|verify
release *args:
    ./scripts/release.sh "$@"

# the release build, installed into an empty home and used: its commands, its window, pictures
release-smoke out="target/release-smoke" *args:
    ./scripts/release-smoke.sh "$@"

# the daily jobs (docs/upkeep.md): just upkeep status | install | uninstall | cve | models
upkeep *args:
    python3 upkeep/upkeep.py "$@"

# start a daily job now on this machine's T3 Code: just upkeep-run cve | models
upkeep-run job:
    "${T3CODE_CLI_PATH:-$HOME/.t3/bin/t3}" workflow start "murdock-$1" --key "by-hand-$(date +%s)" --input "{\"scheduledAt\":\"$(date -u +%Y-%m-%dT%H:%M:%S.000Z)\"}"
