#!/bin/sh
# Says which of the Rusts on this machine is the version rust-toolchain.toml names, and fetches it when none is:
#   RUSTUP_TOOLCHAIN="$(scripts/rust.sh)"
# The file alone is not enough: mise sets RUSTUP_TOOLCHAIN, which rustup puts before it.
# What it fetches stands beside the others, and the person's default stays theirs.
set -eu
cd "$(dirname "$0")/.."
MAC=aarch64-apple-darwin  # scripts/mac-clippy.sh
want="$(sed -n 's/^channel = "\([0-9][0-9.]*\)"$/\1/p' rust-toolchain.toml)"
[ -n "$want" ] || { echo "rust-toolchain.toml names no version" >&2; exit 1; }
if ! command -v rustup >/dev/null; then
  echo "no rustup here, so this is built with $(rustc -V) and not with Rust $want" >&2
  exit 0
fi

fits() {
  case "$(rustup run "$1" rustc -V)" in "rustc $want "*) ;; *) return 1 ;; esac
  rustup run "$1" cargo-clippy -V && rustup run "$1" rustfmt -V && [ -d "$(rustup run "$1" rustc --print sysroot)/lib/rustlib/$MAC" ]
} >/dev/null 2>&1

for name in "${RUSTUP_TOOLCHAIN:-stable}" stable "$want"; do
  ! fits "$name" || { echo "$name"; exit 0; }
done
rustup toolchain install "$want" --profile minimal --component clippy,rustfmt --target "$MAC" --no-self-update >&2
echo "$want"
