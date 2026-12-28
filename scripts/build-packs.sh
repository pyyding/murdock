#!/bin/sh
set -e
cd "$(dirname "$0")/.."
command -v tree-sitter >/dev/null || { echo "needs the tree-sitter CLI" >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

field() { sed -n "s/^$2 *= *\"\(.*\)\"/\1/p" "$1" | head -1; }

# Of the commit the parser is built from; a repository that added its licence later has it at HEAD.
licence() {
  for rev in "$3" HEAD; do
    for file in LICENSE LICENSE.md LICENSE.txt; do
      curl -sfL -o "$1/LICENSE" "https://raw.githubusercontent.com/${2#https://github.com/}/$rev/$file" && return 0
    done
  done
  # Written by hand, where its makers only name one.
  [ "$(field "$1/pack.toml" licence_text)" = "by hand" ] && [ -f "$1/LICENSE" ] && return 0
  echo "$1: $2 holds no licence text" >&2
  exit 1
}

for dir in packs/*/; do
  # packs/ours: scripts/packs-ours.py
  [ -f "$dir/pack.toml" ] || continue
  name="$(basename "$dir")"
  if [ $# -gt 0 ]; then
    case " $* " in *" $name "*) ;; *) continue ;; esac
  fi
  manifest="$dir/pack.toml"
  crate="$(field "$manifest" crate)"
  git="$(field "$manifest" git)"
  subdir="$(field "$manifest" subdir)"
  src="$work/$name"
  mkdir -p "$src"
  release_parser_url="$(field "$manifest" wasm)"
  if [ -n "$release_parser_url" ]; then
    echo "$name: downloading the release parser"
    curl -sSfL -o "$dir/parser.wasm" "$release_parser_url"
    licence "$dir" "$git" "$(field "$manifest" rev)"
    sha="$(sha256sum < "$dir/parser.wasm" | cut -c1-64)"
    sed -i.bak "s/^parser_sha256 = .*/parser_sha256 = \"$sha\"/" "$manifest" && rm -f "$manifest.bak"
    continue
  elif [ -n "$crate" ]; then
    version="$(field "$manifest" version)"
    want="$(field "$manifest" crate_sha256)"
    curl -sSfL -o "$work/$name.crate" "https://static.crates.io/crates/$crate/$crate-$version.crate"
    got="$(sha256sum < "$work/$name.crate" | cut -c1-64)"
    [ -n "$want" ] && [ "$got" = "$want" ] || { echo "$name: $crate $version is $got, pack.toml says ${want:-nothing}" >&2; exit 1; }
    tar -xzf "$work/$name.crate" -C "$src" --strip-components=1
    licence "$dir" "$(field "$src/Cargo.toml" repository)" "$(sed -n 's/.*"sha1": *"\([0-9a-f]*\)".*/\1/p' "$src/.cargo_vcs_info.json")"
  elif [ -n "$git" ]; then
    git clone -q "$git" "$src"
    rev="$(field "$manifest" rev)"
    echo "$rev" | grep -Eq '^[0-9a-f]{40}$' || { echo "$name: rev must be a full commit id" >&2; exit 1; }
    git -C "$src" checkout -q "$rev"
    licence "$dir" "$git" "$rev"
  else
    echo "$name: [source] names no crate and no git repository" >&2
    exit 1
  fi
  echo "$name: building parser.wasm"
  (cd "$src/${subdir:-.}" && tree-sitter build --wasm -o "$work/$name.wasm" .)
  cp "$work/$name.wasm" "$dir/parser.wasm"
  sha="$(sha256sum < "$dir/parser.wasm" | cut -c1-64)"
  sed -i.bak "s/^parser_sha256 = .*/parser_sha256 = \"$sha\"/" "$manifest" && rm -f "$manifest.bak"
done
