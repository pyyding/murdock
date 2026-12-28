#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
. "$REPO/scripts/bench-home.sh"
N="${1:-3}"
STEPS="${2:-open,plan,comment,edit,resolve,delete,refresh,draft,repo,all,settings,close-settings}"
LAT="${MURDOCK_FAKE_LATENCY:-300}"
BIN="${MURDOCK_BENCH_BIN:-$BIN}"
[ -n "${MURDOCK_BENCH_BIN:-}" ] || cargo build -q -p murdock
BENCH="${MURDOCK_INSTANCE:-main}-flowbench"
SANDBOX="$(mktemp -d)"
if [ -n "${MURDOCK_BENCH_REAL:-}" ]; then
  case ",$STEPS," in *,comment,*|*,edit,*|*,resolve,*|*,delete,*) echo "a real run takes read-only steps only" >&2; exit 1 ;; esac
fi
ORIGIN="$SANDBOX/origin.git"
CLONE="$SANDBOX/widgets"
if [ -z "${MURDOCK_BENCH_REAL:-}" ]; then
git init -q --bare -b main "$ORIGIN"
git clone -q "$ORIGIN" "$CLONE" 2>/dev/null
(
  cd "$CLONE"
  git config user.email bench@localhost && git config user.name bench
  seq 1 200 > a.txt && mkdir -p src && seq 1 80 | sed 's/^/line /' > src/lib.rs
  git add . && git commit -qm "Start" && git push -q origin main
  git checkout -qb feature-a && sed -i 's/^line 10$/line ten/; s/^line 40$/line forty/' src/lib.rs && seq 201 220 >> a.txt
  git commit -qam "Add the thing" && git push -q origin feature-a
  git checkout -qb feature-b && echo "use the thing" > b.txt && git add b.txt && git commit -qm "Use the thing"
  git push -q origin feature-b
  echo "and more" >> b.txt && git commit -qam "Use it more" && git checkout -q main
)
bench_home "$SANDBOX"
keep_off_their_session "$(own_runtime "$SANDBOX/runtime")"
( cd "$CLONE" && git checkout -qb feature-c main && echo draft > c.txt && git add c.txt && git commit -qm "Draft the thing"
  MURDOCK_FORGE=fake "$BIN" track main >/dev/null 2>&1 || true
  git checkout -q main )
LOG_DIR="$SANDBOX/.local/share/murdock"
fi
LOG="$LOG_DIR/murdock-$BENCH.log"
mkdir -p "$LOG_DIR"
: > "$LOG"
start_xvfb 1440x900x24
XVFB=$XVFB_PID
KEPT="$FLOW_LOG"
mkdir -p "$(dirname "$KEPT")"
trap 'kill $XVFB 2>/dev/null; [ -n "${MURDOCK_BENCH_REAL:-}" ] || { cp "$LOG" "$KEPT" && echo "log: $KEPT"; }; if [ -L "$SANDBOX/runtime" ]; then rm -rf "$XDG_RUNTIME_DIR"; fi; rm -rf "$SANDBOX"' EXIT
software_drawing
i=0
while [ "$i" -lt "$N" ]; do
  i=$((i + 1))
  if [ -n "${MURDOCK_BENCH_REAL:-}" ]; then
    env MURDOCK_INSTANCE="$BENCH" MURDOCK_BENCH="$STEPS" timeout "${MURDOCK_BENCH_TIMEOUT:-300}" "$BIN" >/dev/null 2>&1 || true
  else
    env MURDOCK_INSTANCE="$BENCH" MURDOCK_FORGE=fake \
      MURDOCK_FAKE_LATENCY="$LAT" MURDOCK_FAKE_CI="${MURDOCK_FAKE_CI:-}" MURDOCK_BENCH="$STEPS" timeout "${MURDOCK_BENCH_TIMEOUT:-300}" "$BIN" >/dev/null 2>&1 || true
  fi
  printf '.'
done
echo
sed 's/\x1b\[[0-9;]*m//g' "$LOG" | awk -v lat="$LAT" -v real="${MURDOCK_BENCH_REAL:-}" '
  function val(key,    f, kv) { for (f = 1; f <= NF; f++) { if (index($f, "=") == 0) continue; split($f, kv, "="); if (kv[1] == key) { gsub(/"/, "", kv[2]); return kv[2] } } return "" }
  /flow="?boot/ { cur = "boot"; bootms[++nb] = val("ms") + 0 }
  /murdock::bench.*step start/ { cur = val("step") }
  /slow frame/ { w = val("ms") + 0; if (w > worst[cur]) worst[cur] = w }
  /murdock::timing.*skeletons/ { sk[cur] += val("ms"); skn[cur]++; m = val("most") + 0; if (m > skmax[cur]) skmax[cur] = m
    st = val("sites"); if (index(sites[cur], st) == 0) sites[cur] = sites[cur] (sites[cur] == "" ? "" : ",") st }
  /murdock::bench: step step=/ {
    s = val("step"); if (!(s in seen)) { seen[s] = 1; order[++k] = s }
    c[s]++; ms[s, c[s]] = val("ms") + 0; h[s] += val("http"); g[s] += val("git"); if (val("ok") != "true") bad[s]++
  }
  function med(s, n,    i, j, v, t) { for (i = 1; i <= n; i++) t[i] = ms[s, i]
    for (i = 1; i <= n; i++) for (j = i + 1; j <= n; j++) if (t[j] < t[i]) { v = t[i]; t[i] = t[j]; t[j] = v }
    return t[int((n + 1) / 2)] }
  END {
    if (real) print "real hosts\n"; else printf "latency %d ms per host call\n\n", lat
    printf "%-10s %8s %6s %6s %10s %10s %11s %6s\n", "step", "p50 ms", "http", "git", "skel ms", "skel most", "worst frame", "fail  sites"
    printf "%-10s %8d %6s %6s %10d %10d %11d %6s\n", "boot", bootms[int((nb + 1) / 2)], "-", "-", sk["boot"] / (nb ? nb : 1), skmax["boot"], worst["boot"], "  " sites["boot"]
    for (i = 1; i <= k; i++) { s = order[i]; n = c[s]
      printf "%-10s %8d %6.1f %6.1f %10d %10d %11d %6s\n", s, med(s, n), h[s] / n, g[s] / n, sk[s] / n, skmax[s], worst[s], (bad[s] ? bad[s] : "") "  " sites[s] }
  }'
