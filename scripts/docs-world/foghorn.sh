#!/bin/sh
# The made-up team of the public docs: foghorn-sync with its pull request #142, and three projects beside it.
# Its host is $DIR/host.json: run in it with MURDOCK_FAKE_SEED="$DIR/host.json" (docs-shots.sh).
set -e
DIR="${1:?usage: scripts/docs-world/foghorn.sh DIR}"
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
case "$DIR" in /*) ;; *) DIR="$PWD/$DIR" ;; esac
if [ -f "$DIR/.made-by-sandbox" ]; then rm -rf "$DIR"; fi
export MURDOCK_FAKE_SEED="$DIR/host.json"
MURDOCK_SANDBOX=no-repository "$REPO/scripts/sandbox.sh" "$DIR" true
eval "$("$REPO/scripts/sandbox.sh" "$DIR")"
"$HERE/foghorn-host.py" seed "$DIR/host.json"
BIN="${MURDOCK_BIN:-${CARGO_TARGET_DIR:-$REPO/target}/debug/murdock}"
git config --global user.name "Noora Halonen"
git config --global user.email noora@example.invalid
git config --global init.defaultBranch main
CODE="$DIR/code" SOURCE="$HERE/foghorn-sync"

# commit WHEN MESSAGE [AUTHOR]
commit() {
  who="${3:-Noora Halonen}"
  git add . && GIT_AUTHOR_DATE="$1" GIT_COMMITTER_DATE="$1" GIT_AUTHOR_NAME="$who" git commit -qm "$2"
}
origin() { git init -q --bare -b main "$1" && git remote add origin "$1" && git push -q -u origin main; }

mkdir -p "$CODE/foghorn-sync" && cd "$CODE/foghorn-sync" && git init -q
cp -R "$SOURCE/main/." . && commit 2026-11-02T10:00:00Z "The board follows the cleats" "Märt Kask"
# The one the made-up host answers for.
origin "$DIR/origin.git"
cat >"$XDG_CONFIG_HOME/murdock/config.toml" <<CFG
[[repos]]
provider = "bitbucket"
workspace = "baltic-marina-guild"
repo = "foghorn-sync"
path = "$PWD"
CFG
git checkout -qb debounce-cleat-disconnects
cp "$SOURCE/142/internal/cleat/reed.go" internal/cleat/ && commit 2026-11-18T08:40:00Z "Free a berth after 12 seconds of open circuit"
mkdir -p internal/cleat/testdata && cp "$SOURCE/142/internal/cleat/testdata/storm.csv" internal/cleat/testdata/
cp "$SOURCE/142/internal/cleat/reed_test.go" internal/cleat/ && commit 2026-11-18T08:58:00Z "Replay four minutes of storm"
cp "$SOURCE/142/cmd/foghornd/main.go" cmd/foghornd/ && commit 2026-11-18T09:15:00Z "Log the ring a berth was freed on"
git push -q origin HEAD
git checkout -qb count-slack-lines
cp -R "$SOURCE/143/." . && commit 2026-11-18T10:02:00Z "Count the slack lines the filter held back" && git push -q origin HEAD
git checkout -q main && git checkout -qb redraw-one-row
cp -R "$SOURCE/139/." . && commit 2026-11-16T13:18:00Z "Redraw only the berth that changed" "Tomasz Zieliński" && git push -q origin HEAD
git checkout -q main && git checkout -qb ais-checksum
cp -R "$SOURCE/144/." . && commit 2026-11-17T15:38:00Z "Drop AIS sentences with a wrong checksum" && git push -q origin HEAD
for pair in count-slack-lines:debounce-cleat-disconnects ais-checksum:main redraw-one-row:main debounce-cleat-disconnects:main; do
  git checkout -q "${pair%%:*}" && "$BIN" track "${pair#*:}" >/dev/null
done
# This host takes files. Of the pages the one published first stands first.
export MURDOCK_FAKE_PICTURES=itself
"$BIN" artifact publish "$SOURCE/storm-replay.html" --name "Storm replay" >/dev/null
"$BIN" artifact publish "$SOURCE/berth-board.html" --name "Berth board to try" >/dev/null
"$BIN" artifact publish "$SOURCE/panel-redraws.html" --name "What the panel draws" >/dev/null
# A diagram goes among the attachments, which a host that takes files itself has none of.
MURDOCK_FAKE_PICTURES=attachments "$BIN" pr 142 description edit --file "$SOURCE/142.md" >/dev/null
# The pictures and the recording go into the text of #139.
B="$DIR/board"
"$HERE/board.py" "$B"
git checkout -q redraw-one-row
"$BIN" artifact add "$B/wake.mp4" --caption "A ferry's wake on both panels" >/dev/null
"$BIN" artifact add "$B/after.png" --caption "After: only the row that changed" >/dev/null
"$BIN" artifact add "$B/before.png" --caption "Before: the whole panel flashes" >/dev/null
{ cat "$SOURCE/139.md" && printf '\n![](artifact:%s)\n' 3 2 1; } >"$B/139.md"
"$BIN" pr 139 description edit --file "$B/139.md" >/dev/null
git checkout -q debounce-cleat-disconnects
unset MURDOCK_FAKE_PICTURES
"$HERE/foghorn-host.py" names "$DIR/fake-host.json"

# A seed library's catalogue. Its first branch is large, and nearly all of it is drawings and generated code.
mkdir -p "$CODE/seed-drawer" && cd "$CODE/seed-drawer" && git init -q
mkdir -p src/varieties && printf 'export const drawings = {};\n' >src/drawings.ts
printf 'export function VarietyList() {\n  return null;\n}\n' >src/varieties/list.tsx
printf '# seed-drawer\n\nWhat lies in the 64 drawers of the seed library, who lent it and when it has to be sown again.\n' >README.md
commit 2026-11-02T10:00:00Z "Drawers and varieties"
origin "$DIR/origins/seed-drawer.git"
git checkout -qb drawing-components
mkdir -p src/drawings docs/drawings tests/drawings
i=0
for name in alkanet amaranth angelica artichoke asparagus barley basil beet borage broad-bean buckwheat calendula caraway carrot celeriac \
  chard chervil chicory clary comfrey coriander cornflower cress cucumber dill einkorn emmer endive fennel flax \
  garlic hemp hop hyssop kale kohlrabi leek lentil lettuce lovage mallow marjoram melilot millet mustard nigella \
  oat onion orache parsley parsnip pea poppy pumpkin purslane radish rampion rocket runner-bean rye safflower \
  sage salsify savory scorzonera skirret soapwort sorrel spelt spinach sunflower swede tansy teasel thyme tomato turnip vetch weld \
  wheat woad yarrow; do
  i=$((i + 1)); part="$(echo "$name" | awk -F- '{for (i=1;i<=NF;i++) printf "%s", toupper(substr($i,1,1)) substr($i,2)}')"
  {
    printf "import { Drawing, type DrawingProps } from './drawing';\n\n/** Drawn on a 24 px grid. */\n"
    printf 'export function %s(props: DrawingProps) {\n  return (\n    <Drawing name="%s" {...props}>\n' "$part" "$name"
    for k in 1 2 3 4 5 6 7 8 9 10 11 12; do printf '      <path d="M%d %dh%d" />\n' $((k + 3)) $((k * 3 % 20 + 2)) $((17 - k)); done
    printf '    </Drawing>\n  );\n}\n'
  } >"src/drawings/$name.tsx"
  printf "import { render } from '../render';\nimport { %s } from '../../src/drawings/%s';\n\ntest('%s draws on the grid', () => {\n  expect(render(<%s />)).toMatchSnapshot();\n});\n" \
    "$part" "$name" "$name" "$part" >"tests/drawings/$name.test.tsx"
  [ $((i % 2)) -eq 0 ] && printf '# %s\n\nPrinted on the packet and shown beside the drawer.\n\n<%s size={16} />\n' "$part" "$part" >"docs/drawings/$name.md"
done
printf '{\n  "extends": "./tsconfig.base.json",\n  "include": ["src/drawings"]\n}\n' >tsconfig.drawings.json
{
  printf '// @generated by scripts/drawings.ts from design/seeds.svg. Do not edit.\n'
  awk 'BEGIN { for (k = 1; k <= 2880; k++) printf "export const P%04d = \"M%d %dh%d\";\n", k, k % 24, k * 7 % 24, k % 13 + 1 }'
} >src/drawings/paths.generated.ts
commit 2026-11-17T09:10:00Z "Seed drawings are components, one file each"
"$BIN" track main --title "Seed drawings are components, one file each" >/dev/null
git checkout -q main && git checkout -qb keyboard-filter
printf 'export function VarietyList() {\n  // Typing filters the list; Enter opens the first match.\n  return null;\n}\n' >src/varieties/list.tsx
commit 2026-11-17T14:30:00Z "Filter varieties from the keyboard"
"$BIN" track main --title "Filter varieties from the keyboard" >/dev/null
"$BIN" repos add "$PWD" >/dev/null

# What a church organ's pipes sound like as the loft warms up.
mkdir -p "$CODE/loft-pitch/src" && cd "$CODE/loft-pitch" && git init -q
printf '# loft-pitch\n\nListens to 1,900 organ pipes at night and writes down how far each drifts with the loft'\''s warmth.\n' >README.md
printf '/// How far a pipe is off, in cents, at the warmth it was heard at.\npub struct Heard {\n    pub cents: f32,\n    pub celsius: f32,\n}\n\npub fn drift(heard: &[Heard]) -> f32 {\n    heard.iter().map(|h| h.cents).sum::<f32>() / heard.len() as f32\n}\n' >src/lib.rs
commit 2026-11-03T10:00:00Z "Drift by pipe"
origin "$DIR/origins/loft-pitch.git"
git checkout -qb skip-rehearsals
sed -i 's|    pub celsius: f32,|&\n    pub rehearsal: bool,|; s|heard.iter()|&.filter(\|h\| !h.rehearsal)|; s|heard.len() as f32|heard.iter().filter(\|h\| !h.rehearsal).count().max(1) as f32|' src/lib.rs
commit 2026-11-17T11:00:00Z "Leave out the nights the choir rehearsed"
"$BIN" track main --title "Leave out the nights the choir rehearsed" >/dev/null
"$BIN" repos add "$PWD" >/dev/null

# Firewood in the huts along a trail.
mkdir -p "$CODE/hut-firewood" && cd "$CODE/hut-firewood" && git init -q
printf '= hut-firewood\n\nHow much dry wood each trail hut has left, from the scale under its rack.\n' >README.adoc
printf 'def nights_left(kilos: float, kilos_a_night: float) -> float:\n    return kilos / kilos_a_night\n' >huts.py
commit 2026-11-04T10:00:00Z "Nights left by hut"
origin "$DIR/origins/hut-firewood.git"
git checkout -qb frozen-scales
printf 'def nights_left(kilos: float, kilos_a_night: float, celsius: float) -> float | None:\n    """None below -25, where the scales read half of what is there."""\n    if celsius < -25:\n        return None\n    return kilos / kilos_a_night\n' >huts.py
commit 2026-11-16T17:00:00Z "Believe no scale below 25 degrees of frost"
"$BIN" track main --title "Believe no scale below 25 degrees of frost" >/dev/null
"$BIN" repos add "$PWD" >/dev/null
echo "$DIR"
