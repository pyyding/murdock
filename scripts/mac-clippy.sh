#!/usr/bin/env bash
# Type-check the macOS code on a machine without a Mac: clippy for aarch64-apple-darwin, warnings as errors.
#
#   scripts/mac-clippy.sh          the app, the page program and their tests
#   scripts/mac-clippy.sh ARGS…    clippy with these arguments instead, e.g. -p murdock
#
# What it proves: the Rust behind `cfg(target_os = "macos")` compiles and is clean. What it does not: there
# is no Apple SDK here, so C and Objective-C become empty objects, the Metal shaders an empty file, and
# nothing is linked or run. `scripts/release-macos.sh` on a Mac builds the real thing.
set -euo pipefail
cd "$(dirname "$0")/.."
TARGET=aarch64-apple-darwin
[ "$(uname -s)" != Darwin ] || { echo "this is a Mac: run cargo clippy, it checks more" >&2; exit 2; }
for need in clang llvm-ar; do
  command -v "$need" >/dev/null || { echo "needs $need (the clang and llvm packages)" >&2; exit 2; }
done
[ -d "$(rustc --print sysroot)/lib/rustlib/$TARGET" ] || { echo "needs: rustup target add $TARGET" >&2; exit 2; }

OUT="${MURDOCK_MAC_TARGET:-$PWD/target/mac-clippy}"
STUBS="$OUT/stubs"
mkdir -p "$STUBS"
# Called as the C compiler: an empty object wherever one is asked for. A question (-E, --version) goes to clang.
cat > "$STUBS/cc" <<'CC'
#!/bin/sh
out=
compile=
previous=
for a in "$@"; do
  [ "$previous" != -o ] || out=$a
  [ "$a" != -c ] || compile=1
  previous=$a
done
[ -n "$compile" ] && [ -n "$out" ] || exec clang "$@"
exec clang --target=arm64-apple-macos13 -x c -c /dev/null -o "$out"
CC
# Called before rustc, once a crate: gpui's build script writes its shaders only on a Mac, and the crate includes them.
cat > "$STUBS/rustc" <<'RUSTC'
#!/bin/sh
case "${CARGO_PKG_NAME:-}" in
  gpui*-apple) [ -z "${OUT_DIR:-}" ] || [ -e "$OUT_DIR/stitched_shaders.metal" ] || : > "$OUT_DIR/stitched_shaders.metal" ;;
esac
exec "$@"
RUSTC
chmod +x "$STUBS/cc" "$STUBS/rustc"

[ $# -gt 0 ] || set -- -p murdock -p murdock-page --all-targets
CC_aarch64_apple_darwin="$STUBS/cc" CXX_aarch64_apple_darwin="$STUBS/cc" AR_aarch64_apple_darwin=llvm-ar \
  RUSTC_WRAPPER="$STUBS/rustc" CARGO_TARGET_DIR="$OUT" \
  cargo clippy --target "$TARGET" --keep-going --config "build.warnings='deny'" "$@"
echo "mac clippy: the macOS Rust compiles and is clean. C, shaders, linking and running: not checked"
