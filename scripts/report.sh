#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
LOG="${MURDOCK_LOG_FILE:-$LOG_FILE}"
SINCE="${1:-}"
[ -r "$LOG" ] || { echo "no log at $LOG" >&2; exit 1; }

awk -v since="$SINCE" '
  /murdock::flow/ {
    stamp = $1 " " $2
    if (since != "" && substr(stamp, 1, length(since)) < since) next
    name = ""; outcome = ""; ms = -1; g = -1; h = -1; stuck = 0
    for (i = 1; i <= NF; i++) {
      split($i, kv, "=")
      if (kv[1] == "flow") name = kv[2]
      else if (kv[1] == "outcome") outcome = kv[2]
      else if (kv[1] == "ms") ms = kv[2] + 0
      else if (kv[1] == "git") g = kv[2] + 0
      else if (kv[1] == "http") h = kv[2] + 0
      else if (kv[1] == "stuck") stuck = 1
    }
    if (stuck) { stuck_n[name]++; next }
    if (name == "" || ms < 0) next
    n[name]++
    times[name, n[name]] = ms
    gits[name] += g; https[name] += h
    out[name, outcome]++
    outcomes[outcome] = 1
    if (outcome != "ok") bad[name]++
  }
  function percentile(name, p,   k, i, j, tmp, count) {
    count = n[name]
    for (i = 1; i <= count; i++) tmp[i] = times[name, i]
    for (i = 2; i <= count; i++) { j = i; while (j > 1 && tmp[j-1] > tmp[j]) { k = tmp[j]; tmp[j] = tmp[j-1]; tmp[j-1] = k; j-- } }
    i = int((count - 1) * p + 0.5) + 1
    return tmp[i]
  }
  END {
    if (length(n) == 0) { print "no flow events in the log"; exit }
    printf "0\t%-18s %6s %8s %8s %7s %7s  %s\n", "flow", "runs", "p50 ms", "p95 ms", "git", "http", "outcomes"
    for (name in n) {
      line = ""
      for (o in outcomes) if (out[name, o] > 0) line = line sprintf("%s=%d ", o, out[name, o])
      printf "1\t%-18s %6d %8d %8d %7.1f %7.1f  %s\n", name, n[name], percentile(name, 0.5), percentile(name, 0.95), gits[name] / n[name], https[name] / n[name], line
    }
    total_stuck = 0
    for (name in stuck_n) total_stuck += stuck_n[name]
    printf "2\t\n2\tstuck: %d", total_stuck
    for (name in stuck_n) printf "  %s=%d", name, stuck_n[name]
    printf "\n"
  }
' "$LOG" | sort | cut -f2-
