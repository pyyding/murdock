#!/bin/sh
# Install Murdock for this user: the folder this script is in goes to ~/.local/opt/murdock, and
# the command, the launcher's entry and murdock:// links point at it. No root, and the app
# updates itself from there. `./install.sh --remove` takes it out again; settings stay.
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
DEST="${MURDOCK_PREFIX:-$HOME/.local/opt/murdock}"
BIN="$HOME/.local/bin/murdock"
APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ENTRY="$APPS/murdock.desktop"

if [ "${1:-}" = --remove ]; then
  [ "$(readlink "$BIN" 2>/dev/null)" != "$DEST/bin/murdock" ] || rm "$BIN"
  ! grep -qsF "\"$DEST/bin/murdock\"" "$ENTRY" || rm "$ENTRY"
  [ ! -f "$DEST/release.json" ] || rm -rf "$DEST" "$(dirname "$DEST")/.murdock-update"
  echo "Murdock is removed. Its settings are still in ~/.config/murdock."
  exit 0
fi

if [ -e "$DEST" ] && [ ! -f "$DEST/release.json" ]; then
  echo "$DEST is there and is not an installed Murdock; move it away first" >&2
  exit 1
fi
if [ "$HERE" != "$DEST" ]; then
  # Copied beside the old one and renamed over it, so an install cut short leaves the old one.
  mkdir -p "$(dirname "$DEST")"
  rm -rf "$DEST.new" "$DEST.old"
  cp -R "$HERE" "$DEST.new"
  "$DEST.new/bin/murdock" version >/dev/null || { rm -rf "$DEST.new"; echo "this build does not run here" >&2; exit 1; }
  [ ! -e "$DEST" ] || mv "$DEST" "$DEST.old"
  mv "$DEST.new" "$DEST"
  rm -rf "$DEST.old"
fi

mkdir -p "$(dirname "$BIN")" "$APPS" "${XDG_CONFIG_HOME:-$HOME/.config}"
if [ -e "$BIN" ] && [ ! -L "$BIN" ]; then
  echo "kept $BIN, which is a file of yours; the new command is $DEST/bin/murdock"
else
  [ ! -L "$BIN" ] || [ "$(readlink "$BIN")" = "$DEST/bin/murdock" ] || echo "$BIN was $(readlink "$BIN")"
  ln -sfn "$DEST/bin/murdock" "$BIN"
fi
cat > "$ENTRY" <<EOF
[Desktop Entry]
Type=Application
Name=Murdock
Comment=Review and stack pull requests
Exec="$DEST/bin/murdock" %u
Icon=$DEST/share/murdock.png
Terminal=false
Categories=Development;RevisionControl;
StartupWMClass=murdock
MimeType=x-scheme-handler/murdock;
EOF
command -v xdg-mime >/dev/null 2>&1 && xdg-mime default murdock.desktop x-scheme-handler/murdock || true
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" 2>/dev/null || true
echo "Murdock $("$DEST/bin/murdock" version | cut -d' ' -f2) is in $DEST"
case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) echo "Put ~/.local/bin on your PATH to use the murdock command." ;;
esac
