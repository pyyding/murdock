#!/bin/sh
. "$(dirname "$0")/instance.sh"
LOG="${1:-$LOG_DIR/murdock-${MURDOCK_INSTANCE:-main}-bench.log}"
DEPTH="${2:-2}"
sed 's/\x1b\[[0-9;]*m//g' "$LOG" | grep 'murdock::git: ' | awk -v depth="$DEPTH" '
  {
    who = ""; cmd = ""; on = 0
    for (f = 1; f <= NF; f++) {
      if ($f == "git" && !on) { on = 1; cmd = $(f + 1); continue }
      if ($f ~ /^who=/) { who = substr($f, 5); gsub(/"/, "", who) }
    }
    n = split(who, fr, "<"); key = ""
    for (i = 1; i <= n && i <= depth; i++) key = key (i > 1 ? " < " : "") fr[i]
    count[cmd "  " key]++; total++
  }
  END { for (k in count) printf "%5d  %s\n", count[k], k; printf "%5d  total\n", total }' | sort -rn
