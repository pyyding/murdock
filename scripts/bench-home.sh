# bench_home FOLDER: from here on FOLDER is the home, and nothing of the person's is read. The clone in its `widgets`
# is the one repository picked. Sourced by frame-bench.sh and flow-bench.sh, after instance.sh.
bench_home() {
  export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
  export HOME="$1" GIT_CONFIG_GLOBAL="$1/.gitconfig" XDG_DATA_HOME="$1/.local/share" XDG_CACHE_HOME="$1/.cache" XDG_CONFIG_HOME="$1/.config"
  mkdir -p "$XDG_CONFIG_HOME/murdock"
  cat > "$XDG_CONFIG_HOME/murdock/config.toml" <<CFG
[[repos]]
provider = "bitbucket"
workspace = "acme"
repo = "widgets"
path = "$1/widgets"
CFG
}
