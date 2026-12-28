#!/bin/sh
# A build runs on the glibc it was made with and later, so CI makes releases on ubuntu-22.04.
set -e
. "$(dirname "$0")/release-env.sh"
ARCH="$(uname -m)"

# The programs an HTML artifact runs in go beside the app (on macOS a page runs inside the app).
dist_build -p murdock-page -p murdock-page-inline
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
UNIT="$STAGE/murdock"
mkdir -p "$UNIT/bin" "$UNIT/share" "$OUT"
cp "$TARGET_DIR/$PROFILE_DIR/murdock" "$UNIT/bin/murdock"
cp "$TARGET_DIR/$PROFILE_DIR/murdock-page" "$TARGET_DIR/$PROFILE_DIR/murdock-page-inline" "$UNIT/bin/"
cp crates/desktop/assets/appicon/rounded.png "$UNIT/share/murdock.png"
cp release/linux/install.sh "$UNIT/install.sh"
cp LICENSE "$UNIT/LICENSE"
python3 scripts/licences.py write "$UNIT/THIRD-PARTY-NOTICES.txt"
chmod 755 "$UNIT/bin/"* "$UNIT/install.sh"
release_json "$UNIT/release.json"

HOME="$STAGE/home" XDG_CONFIG_HOME="" XDG_DATA_HOME="" "$UNIT/bin/murdock" version --check
"$UNIT/bin/murdock-page" --check >/dev/null || die "the page program does not load its libraries"
"$UNIT/bin/murdock-page-inline" --check | grep -q "^ok" || die "the program that draws a page does not start without WPE WebKit"

FILE="$OUT/murdock-$VERSION-linux-$ARCH.tar.gz"
tar -C "$STAGE" --sort=name --owner=0 --group=0 --numeric-owner -czf "$FILE" murdock
echo "$FILE ($(du -h "$FILE" | cut -f1))"
if command -v objdump >/dev/null 2>&1; then
  echo "needs glibc $(objdump -T "$UNIT/bin/"* | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -1) or later"
  echo "an HTML artifact's page needs bubblewrap, and WPE WebKit 2.54 or webkit2gtk-4.1; without them it shows as text"
fi
