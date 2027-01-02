#!/bin/sh
set -e
REPO="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${MURDOCK_DOCS_OUT:-$REPO/site/src/content/docs/media}"
WORLD="$REPO/target/docs-harbor"
RAW="$REPO/target/docs-shots"
# The README's pictures: PNG, and outside site/, which would publish them a second time.
README_OUT="${MURDOCK_DOCS_OUT:-$REPO/docs/media}"
want() { [ -z "$ONLY" ] || case " $ONLY " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }
ONLY="$*"
# MURDOCK_HEADLESS_BIN: an app that is built already.
if [ -n "${MURDOCK_HEADLESS_BIN:-}" ]; then
  export MURDOCK_BIN="$MURDOCK_HEADLESS_BIN"
else
  (cd "$REPO" && . ./scripts/instance.sh && seed_target && cargo build -q -p murdock -p murdock-page -p murdock-page-inline)
fi
mkdir -p "$OUT" "$RAW" "$README_OUT"
REAL_HOME="$HOME"
DOCK="$WORLD/code/foghorn-sync" SEEDS="$WORLD/code/seed-drawer"
export GIT_CEILING_DIRECTORIES="$REPO/target"
# Each look has a world made anew, as taking the pictures changes it: both then show the same.
new_world() {
  export MURDOCK_FAKE_SEED="$WORLD/host.json"
  "$REPO/scripts/docs-world/foghorn.sh" "$WORLD" >/dev/null
  made="$("$REPO/scripts/sandbox.sh" "$WORLD")"
  eval "$made"
}
HOME_PHONE="${MURDOCK_PHONE_DIR:-$REAL_HOME/.cache/murdock-phone}"
headless() { "$REPO/scripts/headless.sh" "$@"; }
trap 'headless down >/dev/null 2>&1' EXIT
trap 'exit 1' INT TERM

up() {
  w="$1" h="$2"; shift 2
  headless down >/dev/null 2>&1 || true
  env "$@" MURDOCK_HEADLESS_SIZE="${w}x${h}" "$REPO/scripts/headless.sh" up >/dev/null
  sleep 4
  away
}
# The pointer where it lights nothing: the bottom right corner.
away() { headless x mousemove "$(px "$((w - 4))")" "$(px "$((h - 4))")"; sleep 0.8; }
open_() { headless open "$@" >/dev/null; sleep "${PAUSE:-3}"; }
px() { echo $(($1 * 2)); }
press() { headless press "$1"; sleep 1.5; }
shot() {
  name="$1$SUFFIX"; shift
  headless shot "$RAW/$name.png" >/dev/null
  if [ $# -eq 4 ]; then
    magick "$RAW/$name.png" -crop "$(px "$3")x$(px "$4")+$(px "$1")+$(px "$2")" +repage "$RAW/$name.png"
  fi
  shot_file "$name"
}
shot_file() {
  name="$1"
  # With 256 colours the small red marks turn orange and the teal ones blue.
  magick "$RAW/$name.png" -quantize YUV -dither None -colors 1024 -define webp:lossless=true -define webp:method=6 "$OUT/$name.webp"
  echo "$OUT/$name.webp $(magick identify -format '%wx%h' "$OUT/$name.webp") $(($(wc -c <"$OUT/$name.webp") / 1024)) KB"
}

# An artifact open beside the pull request. The page is drawn by WPE WebKit: installed, or in the folder
# PAGE_INLINE_TEST_USR names.
page_beside() {
  up "$1" "$2"
  open_ "murdock://diff$DOCK#artifact=$3"
  # The tiles draw their pages one after another, and one that moves takes three seconds.
  sleep 9
  headless point "Load remote content" >/dev/null &&
    ! headless names | grep -qE "Show the page|See Settings" || { echo "the page does not run here: murdock artifact setup" >&2; exit 1; }
}
desktop() {
  if want diagram || want list || want stack; then
    up 1280 800
    open_ "$DOCK"
    want diagram && shot diagram 40 460 816 290
    want stack && shot stack 888 160 352 108
    if want list; then press "Back to the list"; away; shot list 236 48 812 400; fi
  fi

  if want setup; then
    up 1280 1000
    open_ "$DOCK"
    press "Set up"
    away
    shot setup 176 177 928 646
  fi

  if want kinds; then
    git -C "$SEEDS" checkout -q drawing-components
    up 1280 800
    open_ "$SEEDS"
    sleep 3
    shot kinds 888 130 352 212
  fi
  # An artifact once open leaves the panel open, so these come after the pages without it.
  if want wide; then
    page_beside 1720 1000 "Storm replay"
    away
    shot wide
    readme="$README_OUT/wide$SUFFIX.png"
    # A PNG with a palette has 256 at most, and k-means chooses them best.
    magick "$RAW/wide$SUFFIX.png" -dither None -kmeans 256x5 -strip -define png:compression-level=9 "PNG8:$readme"
    echo "$readme $(magick identify -format '%wx%h' "$readme") $(($(wc -c <"$readme") / 1024)) KB"
  fi
  if want window; then
    page_beside 1600 940 "Berth board to try"
    # "Send the ferry", and the picture once its wake is among the boats.
    headless x mousemove "$(px 1355)" "$(px 317)" click 1; sleep 9.2
    away
    shot window
  fi

  # The pull request with pictures and a recording in its text.
  want recording || want pictures && git -C "$DOCK" checkout -q redraw-one-row
  if want recording; then
    up 1280 800
    open_ "murdock://diff$DOCK#artifact=1"
    press "Fill the window"
    headless x mousemove "$(px 640)" "$(px 300)" click 1; sleep 5
    headless x key space; sleep 1
    shot recording
  fi
  if want pictures; then
    up 1280 800
    open_ "murdock://diff$DOCK#artifact=3"
    away
    shot pictures 0 0 1280 612
  fi

  if want connect; then
    first="$RAW/first-home"; rm -rf "$first"; mkdir -p "$first"
    up 1280 800 MURDOCK_HEADLESS_CWD="$first" HOME="$first" XDG_CONFIG_HOME="$first/.config" \
      XDG_DATA_HOME="$first/.local/share" XDG_CACHE_HOME="$first/.cache" XDG_STATE_HOME="$first/.local/state"
    press Connect
    shot connect 300 60 680 564
  fi
  # Last: the repositories it chooses stay chosen, and a pull request of another then shows no stack.
  if want switcher; then
    up 1280 800
    open_ "$DOCK"
    press "Back to the list"
    press Local/loft-pitch
    press loft-pitch
    headless x key Up ctrl+Return; sleep 0.5
    away
    shot switcher 0 0 544 296
  fi
}

DESKTOP="wide window recording diagram list stack setup kinds pictures connect switcher"
for name in $DESKTOP; do
  want "$name" || continue
  for look in paper github-dark; do
    if [ "$look" = paper ]; then SUFFIX=; else SUFFIX=-dark; fi
    export MURDOCK_THEME="$look"
    new_world
    desktop
    # Still up, it wrote into the world as the next look deleted it.
    headless down >/dev/null 2>&1 || true
  done
  break
done

headless down >/dev/null 2>&1 || true

phone() { env HOME="$REAL_HOME" "$REPO/scripts/phone.sh" "$@"; }
pshot() {
  SCALE=100 phone shot "$RAW/$1.png" >/dev/null
  size="$(magick identify -format '%wx%h' "$RAW/$1.png")"
  [ "$size" = 1206x2622 ] || { echo "$1: the phone is $size, not an iPhone 17 Pro's 1206x2622" >&2; exit 1; }
  magick "$RAW/$1.png" -resize 804x1748! "$RAW/$1.png"
  shot_file "$1"
}
if want phone-review || want phone-code || want phone-approve; then
  if [ -z "$(phone see 2>/dev/null)" ]; then
    echo "the phone is not up, so its pictures are as they were: \`just phone up\`, then" \
      "scripts/docs-shots.sh phone-review phone-code phone-approve" >&2
    [ -z "$ONLY" ] || exit 1
  else
    if want phone-review; then phone open mine >/dev/null; phone press Review >/dev/null; pshot phone-review; fi
    if want phone-code; then
      phone open "file?repo=acme/billing-api&pr=1&path=src/limits/rate_limiter.rs" >/dev/null; sleep 3; pshot phone-code
    fi
    if want phone-approve; then
      phone open "file?repo=acme/billing-api&pr=3&path=web/chart/tooltip.ts" >/dev/null
      phone press 'added line 4:   return formatInWorkspaceTz(d, tz, "EEE d MMM");' >/dev/null
      phone type "Does this hold in summer time?" >/dev/null
      phone press "Start review" >/dev/null
      phone open mine >/dev/null; phone press Review >/dev/null
      head="$(git -C "$HOME_PHONE/demo/origin.git" rev-parse chart-tooltip-dates)"
      phone open "verdict?repo=acme/billing-api&pr=3&head=$head" >/dev/null
      phone press Approve >/dev/null; sleep 1
      pshot phone-approve
      phone press Discard >/dev/null; phone press Discard >/dev/null; phone press Close >/dev/null
    fi
  fi
fi
