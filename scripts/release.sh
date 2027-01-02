#!/bin/sh
# Everything a release is made with (docs/release.md). It builds and signs files in
# target/release-out/<version>/. Only `ship --yes` sends anything anywhere, and nothing here publishes.
#
#   scripts/release.sh cut [VERSION]        the branch release/VERSION, bumped, with notes to edit
#   scripts/release.sh ship [--yes]         check it all, then tag, push and take it back to main
#   scripts/release.sh check [--ci]         what is ready and what is missing; --ci leaves this machine out
#   scripts/release.sh build [--unsigned]   this machine's archives (macOS or Linux)
#   scripts/release.sh manifest             sign a manifest over every archive in the directory, and SHA256SUMS
#   scripts/release.sh verify               read it all back the way an installed copy will
#
# `cut`, `ship` and `check` are release/flow.py, which has the details (`scripts/release.sh cut --help`).
set -e
. "$(dirname "$0")/release-env.sh"

build() {
  case "$(uname -s)" in
    Darwin) ./scripts/release-macos.sh "$@" ;;
    Linux) ./scripts/release-linux.sh "$@" ;;
    *) die "nothing is built on $(uname -s)" ;;
  esac
}

toolchain() {
  RUSTUP_TOOLCHAIN="$(./scripts/rust.sh)"
  if [ -n "$RUSTUP_TOOLCHAIN" ]; then export RUSTUP_TOOLCHAIN; else unset RUSTUP_TOOLCHAIN; fi
}

# A build runs code of every crate it takes in, so it is not given the key. CI has built the tool a step before, where
# there was none to find.
TOOL="$TARGET_DIR/debug/murdock-release"
tool() {
  if [ -n "${CI:-}" ]; then
    [ -x "$TOOL" ] || die "the signing tool is not built: cargo build -p murdock-release --locked, in a step without the key"
  else
    (unset MURDOCK_SIGN_KEY MURDOCK_SIGN_KEY_FILE MURDOCK_SIGN_PASSWORD; toolchain; cargo build -q -p murdock-release --locked)
  fi
}

manifest() {
  [ -s "$NOTES" ] && ! grep -q '<!-- DRAFT' "$NOTES" || die "$NOTES is not written yet"
  [ -n "$FILES_URL" ] || die "files_url is empty in release/release.toml"
  set --
  for f in "$OUT/murdock-$VERSION-linux-"*.tar.gz; do
    [ -f "$f" ] || continue
    arch="${f##*-linux-}"
    set -- "$@" "linux-${arch%.tar.gz}=$f"
  done
  mac="$OUT/murdock-$VERSION-macos.tar.gz"
  if [ -f "$mac" ]; then
    for arch in $(cat "$OUT/murdock-$VERSION-macos.archs"); do
      [ "$arch" != arm64 ] || arch=aarch64
      set -- "$@" "macos-$arch=$mac"
    done
  fi
  [ "$#" -gt 0 ] || die "no archives in $OUT"
  tool
  "$TOOL" manifest "$OUT/manifest.json" --version "$VERSION" \
    --commit "$COMMIT" --date "$DATE" --files-url "$FILES_URL" --notes "$NOTES_DIR" "$@"
  # What a person downloads, for who wants to check it before opening it (site/src/content/docs/start.md).
  set --
  for f in "$OUT/Murdock-$VERSION.dmg" "$OUT/murdock-$VERSION-linux-"*.tar.gz; do
    [ ! -f "$f" ] || set -- "$@" "$f"
  done
  [ "$#" -eq 0 ] || "$TOOL" sums "$OUT/SHA256SUMS" "$@"
  verify
}

verify() {
  [ -n "$PUBLIC_KEY" ] || die "public_key is empty in release/release.toml"
  tool
  "$TOOL" verify "$OUT/manifest.json" "$PUBLIC_KEY" "$OUT"
}

case "${1:-}" in
  ship | check | build) toolchain ;;
esac
case "${1:-}" in
  cut | ship | check | gate) exec python3 release/flow.py "$@" ;;
  manifest | verify) "$1" ;;
  build) shift; build "$@" ;;
  *) sed -n '2,/^[^#]/s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
