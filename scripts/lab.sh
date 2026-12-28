#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
seed_target
cd "$REPO"

PID=""
start() {
  [ -n "$PID" ] && kill "$PID" 2>/dev/null && wait "$PID" 2>/dev/null || true
  env -u MURDOCK_FORGE "$BIN" lab &
  PID=$!
}
build() { cargo build -q -p murdock; }
trap '[ -n "$PID" ] && kill "$PID" 2>/dev/null; exit 0' INT TERM

build
start
[ "${1:-}" = once ] && { wait "$PID"; exit 0; }

next_save() {
  if command -v inotifywait >/dev/null 2>&1; then
    inotifywait -q -r -e close_write,moved_to --include '\.(rs|scm|toml)$' crates >/dev/null
  else
    stamp="$(mktemp)"
    while [ -z "$(find crates -newer "$stamp" \( -name '*.rs' -o -name '*.toml' \) -print -quit)" ]; do
      sleep 0.5
    done
    rm -f "$stamp"
  fi
}

let_the_editor_finish_writing() { sleep 0.2; }

echo "lab: watching crates/ — save to rebuild, ctrl-c to stop"
while :; do
  next_save
  let_the_editor_finish_writing
  t0=$(date +%s)
  if build; then
    start
    echo "lab: reopened ($(( $(date +%s) - t0 ))s)"
  else
    echo "lab: build failed; the window shows the last good build"
  fi
done
