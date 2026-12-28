#!/bin/sh
set -e
RESTART=1
[ "${1:-}" = --no-restart ] && RESTART=0
ARG="${1:-}"
cd "$(dirname "$0")"
MAIN="$(cd "$(git rev-parse --git-common-dir)/.." && pwd)"
cd "$MAIN"

if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "$MAIN has uncommitted changes; commit or stash them first" >&2
  exit 1
fi

git fetch origin main
[ "$(git symbolic-ref --short HEAD)" = main ] || git checkout main
git merge --ff-only origin/main
# sh reads a script as it runs it, and the pull may have changed this one.
if [ -z "${MURDOCK_UPDATING:-}" ]; then
  MURDOCK_UPDATING=1 exec sh "$MAIN/scripts/update.sh" ${ARG:+"$ARG"}
fi
echo "main is at $(git log -1 --format='%h %s')"

if [ "$(uname -s)" = Darwin ] && [ ! -d "$HOME/Applications/Murdock.app" ]; then
  ./scripts/bundle.sh
fi
if [ "$RESTART" = 1 ]; then
  ./scripts/restart.sh
else
  cargo build -p murdock
  echo "built; restart to run it"
fi

for dir in "$HOME/.claude/skills" "$HOME/.agents/skills" "$HOME/.codex/skills"; do
  [ -d "$dir" ] || continue
  for link in "$dir"/*; do
    [ -L "$link" ] || continue
    case "$(readlink "$link")" in
      "$MAIN"/skills/*) [ -e "$link" ] || { rm "$link"; echo "skill: $link removed"; } ;;
    esac
  done
  for skill in "$MAIN"/skills/*/; do
    skill="${skill%/}"
    [ "${skill##*/}" != murdock-prepare ] || continue # not shipped yet (docs/README.md)
    ln -sfn "$skill" "$dir/$(basename "$skill")"
    echo "skill: $dir/$(basename "$skill") -> $skill"
  done
done

if python3 -c 'import tomllib' 2>/dev/null; then python3 upkeep/upkeep.py install --if-there; fi

mkdir -p "$HOME/.local/bin"
[ -e "$HOME/.local/bin/murdock" ] || ln -sfn "$MAIN/target/debug/murdock" "$HOME/.local/bin/murdock"
"$MAIN/target/debug/murdock" --version
