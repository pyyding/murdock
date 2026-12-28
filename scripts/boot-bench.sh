#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
N="${1:-5}"
REAL=""
[ "${2:-}" = "--real" ] && REAL=1
BIN="${MURDOCK_BENCH_BIN:-$BIN}"
[ -n "${MURDOCK_BENCH_BIN:-}" ] || cargo build -q -p murdock
BENCH="${MURDOCK_INSTANCE:-main}-bench"
LOG="$LOG_DIR/murdock-$BENCH.log"
: > "$LOG"
start_xvfb 1440x900x24
XVFB=$XVFB_PID
trap 'kill $XVFB 2>/dev/null' EXIT
mkdir -p "$REPO/target"
[ -n "$REAL" ] || keep_off_their_session "$(own_runtime "$REPO/target/boot-bench.runtime")"
software_drawing
[ -n "$REAL" ] || export MURDOCK_FORGE=fake
i=0
while [ "$i" -lt "$N" ]; do
  i=$((i + 1))
  env MURDOCK_INSTANCE="$BENCH" MURDOCK_EXIT_AFTER_BOOT=1 timeout 120 "$BIN" >/dev/null 2>&1 || true
  printf '.'
done
echo
sed 's/\x1b\[[0-9;]*m//g' "$LOG" | grep 'flow="boot"\|flow=boot' | awk '
  {
    for (f = 1; f <= NF; f++) {
      split($f, kv, "=")
      if (kv[1] == "ms") total[++n] = kv[2] + 0
      else if (kv[1] == "git") g += kv[2]
      else if (kv[1] == "http") h += kv[2]
      else if (kv[1] == "repos") repos = kv[2]
      else if (kv[1] == "phases") {
        gsub(/"/, "", kv[2]); m = split(kv[2], ps, ",")
        for (p = 1; p <= m; p++) {
          split(ps[p], pv, ":"); name = pv[1]
          if (!(name in seen)) { seen[name] = 1; order[++k] = name }
          c[name]++; t[name, c[name]] = pv[2] + 0
        }
      }
    }
  }
  function pct(arr, key, cnt, q,    i, j, v, tmp, idx) {
    for (i = 1; i <= cnt; i++) tmp[i] = (key == "" ? arr[i] : arr[key, i])
    for (i = 1; i <= cnt; i++) for (j = i + 1; j <= cnt; j++) if (tmp[j] < tmp[i]) { v = tmp[i]; tmp[i] = tmp[j]; tmp[j] = v }
    idx = int((cnt - 1) * q + 0.5) + 1
    return tmp[idx]
  }
  END {
    if (n == 0) { print "no boot line: the app never got to its first list (see the log)"; exit 1 }
    printf "%-12s %8s %8s\n", "phase", "p50 ms", "p95 ms"
    for (i = 1; i <= k; i++) printf "%-12s %8d %8d\n", order[i], pct(t, order[i], c[order[i]], 0.5), pct(t, order[i], c[order[i]], 0.95)
    printf "%-12s %8d %8d\n", "total", pct(total, "", n, 0.5), pct(total, "", n, 0.95)
    printf "\n%d boots, %s repositories, %.1f git processes and %.1f HTTP requests each\n", n, repos, g / n, h / n
  }'
