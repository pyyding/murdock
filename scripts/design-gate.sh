#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
BASE="$REPO/target/design/gate-main"
HEAD="$REPO/target/design/gate"
case "${1:-}" in
  update)
    shift
    rm -rf "$BASE"
    python3 "$REPO/evals/design/run.py" capture "$BASE" ${1:+--scene "$@"}
    echo "baseline: $BASE"
    ;;
  *)
    [ "${1:-}" = "--" ] && shift
    [ -d "$BASE/shots" ] || { echo "no baseline yet: run scripts/design-gate.sh update on main first" >&2; exit 2; }
    rm -rf "$HEAD"
    python3 "$REPO/evals/design/run.py" capture "$HEAD" ${1:+--scene "$@"}
    python3 "$REPO/evals/design/run.py" diff "$BASE" "$HEAD"
    ;;
esac
