#!/bin/sh
LOG="${1:-$(. "$(dirname "$0")/instance.sh" && echo "$FLOW_LOG")}"
sed 's/\x1b\[[0-9;]*m//g' "$LOG" | awk '
  function t(s,    a) { split(s, a, ":"); return (a[1] * 3600 + a[2] * 60 + a[3]) * 1000 }
  / step start / { for (f = 1; f <= NF; f++) if ($f ~ /^step=/) { step = substr($f, 6) } ; t0 = t($2); print "\n== " step; next }
  / fake .* start call=/ { call = $(NF - 2); s[call, ++n[call]] = t($2) - (step == "" ? 0 : t0); next }
  / fake .* end call=/ { call = $(NF - 2); printf "  %-22s %6d → %6d ms\n", (step == "" ? "[boot] " : "") call, s[call, n[call]], t($2) - (step == "" ? 0 : t0) }
'
