#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
. "$REPO/scripts/bench-home.sh"
OUT="$(realpath -m "${1:?usage: frame-bench.sh OUT [BASE HEAD] [STEPS]}")"
BASE="${2:-HEAD~60}"; HEAD_REV="${3:-HEAD~40}"
STEPS="${4:-idle:3,open,idle:2,scroll:80,hover:90,files,idle:2,scroll:80,hover:90,compose,type:the quick brown fox jumps over it,idle:4}"
[ -n "${MURDOCK_BENCH_BIN:-}" ] && BIN="$MURDOCK_BENCH_BIN" || cargo build -q -p murdock
SANDBOX="$(mktemp -d)"
ORIGIN="$SANDBOX/origin.git"; CLONE="$SANDBOX/widgets"
git init -q --bare -b main "$ORIGIN"
git clone -q "$ORIGIN" "$CLONE" 2>/dev/null
( cd "$REPO" && git archive "$BASE" crates ) | ( cd "$CLONE" && tar x )
(
  cd "$CLONE"
  git config user.email bench@localhost && git config user.name bench
  git add . && git commit -qm "Start" && git push -q origin main
  git checkout -qb feature-a && rm -rf crates
  ( cd "$REPO" && git archive "$HEAD_REV" crates ) | tar x
  git add -A . && git commit -qm "The range" && git push -q origin feature-a
  git checkout -qb feature-b && echo "on top" > b.txt && git add b.txt && git commit -qm "On top"
  git push -q origin feature-b && git checkout -q main
)
bench_home "$SANDBOX"
keep_off_their_session "$(own_runtime "$SANDBOX/runtime")"
start_xvfb 1440x900x24
XVFB=$XVFB_PID
trap 'kill $XVFB 2>/dev/null; cp "$SANDBOX"/.local/share/murdock/*.log "${OUT%.*}".log 2>/dev/null; cp "$SANDBOX"/.local/share/murdock/stderr*.log "${OUT%.*}".stderr 2>/dev/null; rm -rf "$XDG_RUNTIME_DIR" "$SANDBOX"' EXIT
software_drawing
env MURDOCK_INSTANCE="${MURDOCK_INSTANCE:-main}-framebench" MURDOCK_FORGE=fake \
  MURDOCK_FAKE_LATENCY="${MURDOCK_FAKE_LATENCY:-0}" MURDOCK_BENCH="$STEPS" MURDOCK_FRAME_TRACE="$OUT" \
  timeout 400 "$BIN" >/dev/null 2>&1 || true
echo "$(wc -l < "$OUT") lines in $OUT"
