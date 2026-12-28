#!/bin/sh
# LaunchServices routes a URL scheme only to a registered bundle, never to a loose binary.
# macOS titles the app menu after the executable's path and LaunchServices resolves symlinks, so the bundle holds a copy.
set -e
. "$(dirname "$0")/instance.sh"

case "${1:-}" in
  --release) cargo build -p murdock --release; BIN="$REPO/target/release/murdock" ;;
  *)         cargo build -p murdock;           BIN="$REPO/target/debug/murdock" ;;
esac

APP="$HOME/Applications/Murdock.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp AppBundleInfo.plist "$APP/Contents/Info.plist"
cp "$BIN" "$APP/Contents/MacOS/Murdock"
./scripts/icon.sh
cp target/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
sign_bundle "$APP"

# Tell LaunchServices about the scheme now rather than whenever it next walks ~/Applications.
LSREGISTER=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
"$LSREGISTER" -f "$APP"

# The keychain knows an app by its signature, so the CLI links to the bundle's copy rather than being a second one.
DEST="$HOME/.local/bin"
mkdir -p "$DEST"
ln -sf "$APP/Contents/MacOS/Murdock" "$DEST/murdock"

echo "Installed app: $APP  ->  $BIN"
echo "Installed CLI: $DEST/murdock  ->  $APP/Contents/MacOS/Murdock"
echo "Try: murdock open ."

case ":$PATH:" in
  *":$DEST:"*) ;;
  *) echo "Note: $DEST is not on your PATH; add it in ~/.zshrc to use \`murdock open\`." ;;
esac
