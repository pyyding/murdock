# Read by bash as each shell command of Codex starts here (.codex/config.toml): killing by name goes to scripts/guard.
# Functions, as Codex puts its own PATH back after this file. Exported, so scripts and `bash -c` have them too.
unset BASH_ENV
guard="${BASH_SOURCE[0]%/hooks/*}/guard"
for name in pkill killall; do
  eval "$name() { '$guard/$name' \"\$@\"; }"
  export -f "$name"
done
unset guard name
. "${BASH_SOURCE[0]%/*}/own-git.sh"
