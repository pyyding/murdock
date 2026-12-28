#!/bin/sh
set -e
cd "$(dirname "$0")/.."
DIR="${1:-${TMPDIR:-/tmp}/murdock-mobile-demo}"
PORT="${PORT:-7467}"
HOST="${HOST:-127.0.0.1}"
TARGET="${CARGO_TARGET_DIR:-$(pwd)/target}"
BIN="$TARGET/debug/murdock"
[ -x "$BIN" ] && [ -z "$(find crates packs frameworks Cargo.toml Cargo.lock -type f -newer "$BIN" -print -quit)" ] ||
  cargo build -q -p murdock
known="$(mktemp -d)"
cp -a "$DIR"/.config/*/machine "$known/" 2>/dev/null || true
MURDOCK_BIN="$BIN" ./evals/design/sandbox.sh "$DIR" >/dev/null
for config in "$DIR"/.config/*/; do
  [ ! -d "$known/machine" ] || [ -d "$config/machine" ] || cp -a "$known/machine" "$config"
done
rm -rf "$known"
echo "$BIN" >"$DIR/bin"
DIR="$(cd -P "$DIR" && pwd)"
. ./scripts/own-session.sh
keep_off_their_session "$(own_runtime "$DIR/.runtime")"
export HOME="$DIR" GIT_CONFIG_GLOBAL="$DIR/.gitconfig" XDG_CONFIG_HOME="$DIR/.config" XDG_DATA_HOME="$DIR/.local/share" XDG_CACHE_HOME="$DIR/.cache"
export MURDOCK_FORGE=fake MURDOCK_FAKE_SEED=showcase MURDOCK_SECRETS=file MURDOCK_FAKE_ORIGIN="$DIR/origin.git"
# The host of this run, which what is put up below and the daemon share.
export MURDOCK_FAKE_KEEP="$DIR/fake-host.json" && rm -f "$MURDOCK_FAKE_KEEP"
[ -z "${MURDOCK_FAKE_HOST:-}" ] || sed -i "s/^provider = \"bitbucket\"/provider = \"$MURDOCK_FAKE_HOST\"/" "$XDG_CONFIG_HOME"/*/config.toml
cd "$DIR"
kept="$DIR/kept" && mkdir -p "$kept"
repo="$(cd "$DIR" && find . -maxdepth 4 -type d -name billing-api | head -1)"
asset() { [ ! -f "$kept/$2" ] || (cd "$DIR/$repo" && "$BIN" asset add "$kept/$2" --branch "$1" --caption "$3" ${4:-} >/dev/null); }
if command -v magick >/dev/null; then
  panel() {
    magick -size "$2" "xc:$3" -fill "$4" -draw "roundrectangle 60,60 520,130 16,16" -draw "roundrectangle 60,180 $5 24,24" \
      -fill "$3" -draw "roundrectangle 100,230 700,262 8,8 roundrectangle 100,300 560,332 8,8 roundrectangle 100,370 640,402 8,8" "$kept/$1" || true
  }
  panel usage.png 1600x1000 '#F3F1EC' '#2E5E4E' 1540,940
  panel usage-dark.png 1600x1000 '#121412' '#7FB69E' 1540,940
  panel phone.png 900x1900 '#F3F1EC' '#B4532A' 840,1840
fi
command -v ffmpeg >/dev/null && ffmpeg -v error -y -f lavfi -i testsrc=size=960x600:rate=24:duration=4 -pix_fmt yuv420p "$kept/limit.mp4" || true
printf 'endpoint,before ms,after ms\n/usage,212,38\n/usage/daily,340,41\n' >"$kept/timings.csv"
asset pay-412-usage-rate-limits usage.png "The usage page with the limit shown"
asset pay-412-usage-rate-limits phone.png "The same on a narrow screen"
asset pay-412-usage-rate-limits limit.mp4 "Reaching the limit"
asset pay-412-usage-rate-limits timings.csv "Timings"
asset node-22-runners usage-dark.png "The runner page after the update" --describe
cat >"$kept/rate-limits.md" <<'MD'
## Faster, and nobody is cut off

The limit is counted once a minute, so a page reads one row and not a day of them.

| Endpoint | Before | After |
|---|---|---|
| `/usage` | 212 ms | 38 ms |
| `/usage/daily` | 340 ms | 41 ms |

```mermaid
flowchart TD
  A[A request] --> B{Over the limit?}
  B -->|no| C[Answer]
  B -->|yes| D[429, with when to come back]
```

- **Kept:** every key has the limit it had.
- **Not measured:** more than 200 keys at once.
MD
cat >"$kept/latency.html" <<'HTML'
<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Latency by endpoint</title>
<style>
  :root { color-scheme: light dark; }
  body { font: 16px/1.5 system-ui; margin: 20px; }
  h1 { font-size: 24px; margin: 0 0 4px; }
  .row { margin: 18px 0; }
  .bar { height: 18px; border-radius: 4px; background: #8a8f8c; margin: 4px 0; }
  .after { background: #2e8b63; }
</style></head><body>
<h1>Latency by endpoint</h1>
<p>The slowest of twenty requests, before and after.</p>
<div class="row"><b>/usage</b><div class="bar" style="width:62%"></div><div class="bar after" style="width:11%"></div>212 ms, now 38 ms</div>
<div class="row"><b>/usage/daily</b><div class="bar" style="width:100%"></div><div class="bar after" style="width:12%"></div>340 ms, now 41 ms</div>
<p id="drawn">Drawn by its style alone.</p>
<script>document.getElementById('drawn').textContent = 'Drawn by its script.';</script>
</body></html>
HTML
artifact() { (cd "$DIR/$repo" && "$BIN" artifact add "$kept/$1" 1 --name "$2" --commit "$3" >/dev/null) || true; }
artifact rate-limits.md "Rate limits" pay-412-usage-rate-limits
artifact latency.html "Latency by endpoint" main
(
  cd "$DIR/$repo" && was="$(git branch --show-current)" && git checkout -q main && git checkout -qb pay-430-usage-api
  mkdir -p api && printf '{ "name": "billing-api", "dependencies": { "express": "^5.1.0" } }\n' >package.json
  printf 'export class UsageTotals {\n  round(n: number): number {\n    return Math.round(n);\n  }\n\n  total(rows: number[]): number {\n    return this.round(rows.reduce((a, b) => a + b, 0));\n  }\n}\n' >api/totals.ts
  printf "import express from 'express';\nimport { UsageTotals } from './totals';\n\nconst app = express();\nconst totals: UsageTotals = new UsageTotals();\n\napp.get('/v1/usage/total', function usageTotal(req, res) {\n  res.json(totals.total([1, 2]));\n});\n\napp.get('/v1/usage/daily', function usageDaily(req, res) {\n  res.json(totals.round(2.4));\n});\n" >api/routes.ts
  git add -A && git commit -qm "Usage totals over HTTP" && "$BIN" track main --title "Usage totals over HTTP"
  git checkout -qb pay-431-round-half-even
  sed -i 's/return Math.round(n);/const down = Math.floor(n);\n    return n - down === 0.5 \&\& down % 2 === 0 ? down : Math.round(n);/' api/totals.ts
  git commit -qam "Round half to even" && "$BIN" track pay-430-usage-api --title "Totals round half to even"
  git checkout -q "$was" && git worktree add -q "$DIR/worktrees/totals" pay-431-round-half-even
) >/dev/null 2>&1 || true
(
  cd "$DIR/$repo" && was="$(git branch --show-current)" && git checkout -q main && git checkout -qb export-usage-csv
  printf 'export const csv = (rows: number[][]) => rows.map((r) => r.join(",")).join("\\n");\n' >csv.ts && git add csv.ts && git commit -qm "Usage can be exported as CSV"
  git checkout -q main && git checkout -qb retry-after-header && printf 'export const retryAfter = 60;\n' >retry.ts
  git add retry.ts && git commit -qm "A limited request says when to come back" && git push -q origin retry-after-header
  git checkout -q "$was"
) >/dev/null 2>&1 || true
(
  cd "$DIR/code" && git init -qb main console && cd console
  git config user.email astrid@example.invalid && git config user.name Astrid
  printf 'export const limits = {};\n' >limits.ts && git add . && git commit -qm "Console"
  git checkout -qb pay-412-show-limit && printf 'export const limits = { perMinute: 60 };\n' >limits.ts
  git commit -qam "PAY-412 Show the limit beside the usage" && "$BIN" track main --title "PAY-412 Show the limit beside the usage"
  printf '\n[[repos]]\nprovider = "local"\nworkspace = "%s"\nrepo = "console"\npath = "%s"\n' "$DIR/code/console/.git" "$DIR/code/console" >>"$XDG_CONFIG_HOME/murdock/config.toml"
) >/dev/null 2>&1 || true
export MURDOCK_FAKE_THEIRS="Jonas Berg@invoice-due-dates=Invoices say when they are due;Aino Laine@usage-export-columns=The usage export names its columns"
(
  cd "$DIR/$repo" && was="$(git branch --show-current)"
  git checkout -q main && git checkout -qb invoice-due-dates && mkdir -p web/invoices
  printf "export function dueDate(issued: Date, days: number): Date {\n  const due = new Date(issued);\n  due.setDate(due.getDate() + days);\n  return due;\n}\n" >web/invoices/due.ts
  printf "import { dueDate } from './due';\n\ntest('an invoice is due after its term', () => {\n  expect(dueDate(new Date('2026-11-01'), 30)).toEqual(new Date('2026-12-01'));\n});\n" >web/invoices/due.test.ts
  git add web/invoices && git -c user.name="Jonas Berg" commit -qm "Invoices say when they are due" && git push -q origin invoice-due-dates
  git checkout -q main && git checkout -qb usage-export-columns
  printf "export const COLUMNS = ['day', 'endpoint', 'requests', 'limited'] as const;\n" >web/chart/columns.ts
  git add web/chart && git -c user.name="Aino Laine" commit -qm "The usage export names its columns" && git push -q origin usage-export-columns
  git checkout -q "$was" && git branch -qD invoice-due-dates usage-export-columns
) >/dev/null 2>&1 || true
"$BIN" machines rename studio >/dev/null
"$BIN" machines pair --act --ttl 600 --url "http://$HOST:$PORT"
exec "$BIN" serve --bind "$HOST" --port "$PORT"
