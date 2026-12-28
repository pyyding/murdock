#!/bin/sh
set -e
cd "$(dirname "$0")/.."
OUT=target/appicon
rm -rf "$OUT"; mkdir -p "$OUT/AppIcon.iconset"
for art in square small; do
  swift scripts/appicon.swift "crates/desktop/assets/appicon/$art.png" "$OUT/$art.png"
done
size() {
  case "$1" in 16 | 32) art=small ;; *) art=square ;; esac
  sips -z "$1" "$1" "$OUT/$art.png" --out "$OUT/AppIcon.iconset/$2.png" >/dev/null
}
for s in 16 32 128 256 512; do
  size $s "icon_${s}x${s}"
  size $((s*2)) "icon_${s}x${s}@2x"
done
iconutil -c icns "$OUT/AppIcon.iconset" -o target/AppIcon.icns
echo "Built target/AppIcon.icns"
