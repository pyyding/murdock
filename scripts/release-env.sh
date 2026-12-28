cd "$(git -C "$(dirname "$0")/.." rev-parse --show-toplevel)"
REPO="$(pwd)"
VERSION="${MURDOCK_VERSION:-$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)}"
COMMIT="$(git rev-parse --short=7 HEAD)"
DATE="$(date -u +%Y-%m-%d)"
NOTES_DIR="${MURDOCK_NOTES_DIR:-release/notes}"
case "$NOTES_DIR" in /*) ;; *) NOTES_DIR="$REPO/$NOTES_DIR" ;; esac
[ -z "${MURDOCK_NOTES_DIR:-}" ] || export MURDOCK_NOTES_DIR="$NOTES_DIR"
NOTES="$NOTES_DIR/$VERSION.md"
OUT="${MURDOCK_OUT:-$REPO/target/release-out/$VERSION}"

setting() {
  eval "given=\${MURDOCK_$1:-}"
  if [ -n "$given" ]; then printf %s "$given"; else sed -n "s/^$2 = \"\(.*\)\"/\1/p" release/release.toml; fi
}
MANIFEST_URL="$(setting MANIFEST_URL manifest_url)"
FILES_URL="$(setting FILES_URL files_url)"
PUBLIC_KEY="$(setting PUBLIC_KEY public_key)"
TEAM_ID="$(setting TEAM_ID team_id)"
REPORTS_URL="$(setting REPORTS_URL reports_url)"
REPORTS_KEY="${MURDOCK_REPORTS_KEY:-}"

die() { echo "error: $*" >&2; exit 1; }

TARGET_DIR="${CARGO_TARGET_DIR:-$REPO/target}"
dist_build() {
  [ -z "$REPORTS_URL" ] || [ -n "$REPORTS_KEY" ] || die "reports_url is set, so this build needs MURDOCK_REPORTS_KEY"
  # rustc applies the last --remap-path-prefix that matches.
  C_PATHS="-ffile-prefix-map=$HOME=/home"
  MURDOCK_RELEASE=1 CFLAGS="${CFLAGS:-} $C_PATHS" CXXFLAGS="${CXXFLAGS:-} $C_PATHS" \
  RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/home --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$REPO=/murdock" \
    cargo build -p murdock --profile "${MURDOCK_PROFILE:-dist}" --locked "$@"
}
PROFILE_DIR="${MURDOCK_PROFILE:-dist}"
[ "$PROFILE_DIR" != dev ] || PROFILE_DIR=debug

release_json() {
  printf '{ "version": "%s", "commit": "%s", "date": "%s" }\n' "$VERSION" "$COMMIT" "$DATE" > "$1"
}

python_for_dmg() {
  for p in python3.14 python3.13 python3.12 python3.11 python3; do
    if command -v "$p" >/dev/null 2>&1 && "$p" -c 'import sys; sys.exit(sys.version_info < (3, 11))'; then echo "$p"; return 0; fi
  done
}
