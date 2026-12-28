#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
OUT="${1:-$REPO/target/lab-shots}"; [ $# -gt 0 ] && shift
SCENES="${*:-rows description}"
SIZES="${MURDOCK_LAB_SIZES:-960x1050 1920x1050}"
mkdir -p "$OUT"
shot() {
  MURDOCK_LAB="$1" MURDOCK_HEADLESS_SIZE="$2" "$REPO/scripts/headless.sh" up lab >/dev/null
  sleep 1.5
  "$REPO/scripts/headless.sh" shot "$OUT/$1-$2.png" >/dev/null
  "$REPO/scripts/headless.sh" down >/dev/null
  echo "$OUT/$1-$2.png"
}
trap '"$REPO/scripts/headless.sh" down >/dev/null 2>&1' EXIT
trap 'exit 1' INT TERM
for scene in $SCENES; do
  for size in $SIZES; do
    shot "$scene" "$size"
  done
done
