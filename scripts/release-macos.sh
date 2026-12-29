#!/bin/sh
set -e
. "$(dirname "$0")/release-env.sh"
[ "$(uname -s)" = Darwin ] || die "the macOS release is built on a Mac"
command -v cmake >/dev/null 2>&1 || die "the build needs cmake: brew install cmake"
UNSIGNED=0
[ "${1:-}" != --unsigned ] || UNSIGNED=1

ENTITLEMENTS="$REPO/release/Murdock.entitlements"
if [ "$UNSIGNED" = 1 ]; then
  IDENTITY=-
else
  [ -n "$TEAM_ID" ] || die "team_id is empty in release/release.toml"
  IDENTITY="${MURDOCK_SIGN_IDENTITY:-$(security find-identity -v -p codesigning | sed -n "s/.*\"\(Developer ID Application: .*($TEAM_ID)\)\"/\1/p" | sort -u)}"
  [ -n "$IDENTITY" ] || die "no Developer ID Application certificate of team $TEAM_ID in the keychain"
  [ "$(printf '%s\n' "$IDENTITY" | wc -l)" -eq 1 ] || die "several certificates; pick one with MURDOCK_SIGN_IDENTITY: $IDENTITY"
fi

sign() {
  if [ "$UNSIGNED" = 1 ]; then codesign --force --sign - "$@"; else codesign --force --timestamp --sign "$IDENTITY" "$@"; fi
}

notarize() {
  if [ -n "${MURDOCK_NOTARY_PROFILE:-}" ]; then
    set -- "$1" --keychain-profile "$MURDOCK_NOTARY_PROFILE"
  elif [ -n "${MURDOCK_NOTARY_KEY_FILE:-}" ]; then
    set -- "$1" --key "$MURDOCK_NOTARY_KEY_FILE" --key-id "$MURDOCK_NOTARY_KEY_ID" --issuer "$MURDOCK_NOTARY_ISSUER"
  else
    die "no notary credentials: set MURDOCK_NOTARY_PROFILE"
  fi
  answer="$(xcrun notarytool submit "$@" --wait --output-format json)" || true
  echo "$answer"
  case "$answer" in
    *'"status":"Accepted"'* | *'"status": "Accepted"'*) ;;
    *)
      id="$(printf %s "$answer" | sed -n 's/.*"id" *: *"\([^"]*\)".*/\1/p' | head -1)"
      shift
      [ -z "$id" ] || xcrun notarytool log "$id" "$@" || true
      die "Apple did not notarize it"
      ;;
  esac
}

export MACOSX_DEPLOYMENT_TARGET=13.0
BINS=""
for arch in ${MURDOCK_MAC_ARCHS:-aarch64 x86_64}; do
  rustup target add "$arch-apple-darwin" >/dev/null 2>&1 || true
  dist_build --target "$arch-apple-darwin"
  BINS="$BINS $TARGET_DIR/$arch-apple-darwin/$PROFILE_DIR/murdock"
done

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/Murdock.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$OUT"
lipo -create $BINS -output "$APP/Contents/MacOS/Murdock"
# It must start on macOS 13: Network's proxy functions are new in 14, so the app looks them up at
# run time and never links them (crates/desktop/src/app/artifact_page/inline.rs).
if nm -m "$APP/Contents/MacOS/Murdock" | grep '_nw_proxy_config' | grep -qv 'weak'; then
  die "the app links a macOS 14 function, so it would not start on macOS 13"
fi
cp AppBundleInfo.plist "$APP/Contents/Info.plist"
# CFBundleVersion must only ever grow.
plutil -replace CFBundleShortVersionString -string "${VERSION%%-*}" "$APP/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$(date -u +%Y%m%d.%H%M)" "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
./scripts/icon.sh
cp target/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cp LICENSE "$APP/Contents/Resources/LICENSE"
python3 scripts/licences.py write "$APP/Contents/Resources/THIRD-PARTY-NOTICES.txt"
release_json "$APP/Contents/Resources/release.json"

sign --options runtime --entitlements "$ENTITLEMENTS" "$APP"
codesign --verify --strict --deep --verbose=2 "$APP"
# The keychain knows an app by its designated requirement (bundle id and team); ad hoc, by its hash alone.
REQUIREMENT="$(codesign -d -r- "$APP" 2>&1)"
echo "$REQUIREMENT" | grep designated || true
if [ "$UNSIGNED" = 0 ]; then
  case "$REQUIREMENT" in *"identifier \"$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist")\""*) ;;
    *) die "the signature does not name the bundle id" ;; esac
  case "$REQUIREMENT" in *"subject.OU] = $TEAM_ID"* | *"subject.OU] = \"$TEAM_ID\""*) ;;
    *) die "the signature does not name team $TEAM_ID" ;; esac
fi
HOME="$STAGE/home" "$APP/Contents/MacOS/Murdock" version --check

if [ "$UNSIGNED" = 0 ]; then
  ditto -c -k --keepParent "$APP" "$STAGE/app.zip"
  notarize "$STAGE/app.zip"
  xcrun stapler staple "$APP"
  spctl --assess --type execute --verbose=2 "$APP"
fi

FILE="$OUT/murdock-$VERSION-macos.tar.gz"
COPYFILE_DISABLE=1 tar -C "$STAGE" --no-read-sparse --no-xattrs --no-mac-metadata -czf "$FILE" Murdock.app
echo "$FILE ($(du -h "$FILE" | cut -f1)), $(lipo -archs "$APP/Contents/MacOS/Murdock")"
lipo -archs "$APP/Contents/MacOS/Murdock" > "$OUT/murdock-$VERSION-macos.archs"

# dmgbuild writes the window's settings itself, so nothing drives Finder and a CI runner can build it.
PY="$(python_for_dmg)"
[ -n "$PY" ] || die "the disk image needs Python 3.11 or later: brew install python"
"$PY" -m venv "$STAGE/venv"
"$STAGE/venv/bin/pip" install -q --disable-pip-version-check --require-hashes -r release/dmg/requirements.txt
DMG="$OUT/Murdock-$VERSION.dmg"
rm -f "$DMG"
"$STAGE/venv/bin/dmgbuild" -s release/dmg/settings.py -D "here=$REPO/release/dmg" -D "app=$APP" Murdock "$DMG"
sign "$DMG"
if [ "$UNSIGNED" = 0 ]; then
  notarize "$DMG"
  xcrun stapler staple "$DMG"
  spctl --assess --type open --context context:primary-signature --verbose=2 "$DMG"
fi
echo "$DMG ($(du -h "$DMG" | cut -f1))"
[ "$UNSIGNED" = 0 ] || echo "unsigned: for this Mac only, never to be published"
