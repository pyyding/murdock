#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
seed_target
# On Linux the page programs run an HTML artifact; the app works without them and shows the page's text.
# On macOS the page runs inside the app.
if [ "$(uname -s)" = Linux ]; then cargo build -p murdock -p murdock-page -p murdock-page-inline; else cargo build -p murdock; fi
stop_window
case "$(uname -s)" in
  Darwin)
    APP="$HOME/Applications/Murdock.app"
    if [ -z "$MURDOCK_INSTANCE" ] && [ -d "$APP" ]; then
      # By name, as scripts/guard would refuse: the path is the one installed app's.
      /usr/bin/pkill -f "^$APP/Contents/MacOS/" || true
      # `open` on a bundle whose process is still exiting only activates it, and nothing opens.
      for _ in $(seq 1 50); do
        pgrep -f "^$APP/Contents/MacOS/" >/dev/null || break
        sleep 0.1
      done
      /usr/bin/pkill -9 -f "^$APP/Contents/MacOS/" 2>/dev/null || true
      rm -f "$APP/Contents/MacOS/"*
      cp AppBundleInfo.plist "$APP/Contents/Info.plist"
      cp "$BIN" "$APP/Contents/MacOS/Murdock"
      sign_bundle "$APP"
      link_cli "$APP"
      /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP"
      # -n: a new instance even if LaunchServices still holds the old one as running.
      open -n -a "$APP" --stderr "$STDERR_FILE"
    else
      [ -n "$MURDOCK_INSTANCE" ] || echo "no app bundle — run scripts/bundle.sh for murdock:// links"
      (nohup "$BIN" >>"$STDERR_FILE" 2>&1 &)
    fi
    ;;
  Linux)
    if [ -z "$MURDOCK_INSTANCE" ] && command -v xdg-mime >/dev/null 2>&1; then
      DESKTOP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
      mkdir -p "$DESKTOP_DIR"
      [ -f "$HOME/.local/opt/murdock/release.json" ] || cat > "$DESKTOP_DIR/murdock.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Murdock
Exec="$REPO/scripts/launch-linux.sh" %u
Icon=$REPO/crates/desktop/assets/appicon/rounded.png
Terminal=false
MimeType=x-scheme-handler/murdock;
EOF
      xdg-mime default murdock.desktop x-scheme-handler/murdock
    fi
    ./scripts/launch-linux.sh
    ;;
  *)
    echo "unsupported desktop platform: $(uname -s)" >&2
    exit 1
    ;;
esac
echo "murdock relaunched${MURDOCK_INSTANCE:+ as instance $MURDOCK_INSTANCE}"
