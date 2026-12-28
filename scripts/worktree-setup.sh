#!/bin/sh
set -e
. "$(dirname "$0")/instance.sh"
# Run as each Claude session here starts (.claude/settings.json), it puts scripts/guard first on that session's PATH,
# so an X server an agent starts by hand cannot land on the person's display, and keeps their git settings as they are.
if [ -n "${CLAUDE_ENV_FILE:-}" ]; then
  echo "export PATH=\"$REPO/scripts/guard:\$PATH\"" >>"$CLAUDE_ENV_FILE"
  (. "$REPO/scripts/hooks/own-git.sh"; [ -z "${GIT_CONFIG_GLOBAL:-}" ] || echo "export GIT_CONFIG_GLOBAL='$GIT_CONFIG_GLOBAL'") >>"$CLAUDE_ENV_FILE"
fi
# Every worktree shares one hook folder. It runs the main checkout's copy, so a fix reaches all of them at once. A
# hook that is there, or a hook folder the person chose, is theirs and stays.
hook="$MAIN_REPO/.git/hooks/pre-push"
if [ ! -e "$hook" ] && [ ! -L "$hook" ] && [ -z "$(git config core.hooksPath)" ]; then
  mkdir -p "${hook%/*}"
  new="$(mktemp "$hook.XXXXXX")"
  cat >"$new" <<'HOOK'
#!/bin/sh
hook="$(git rev-parse --path-format=absolute --git-common-dir)/../scripts/hooks/pre-push"
[ ! -x "$hook" ] || exec "$hook" "$@"
HOOK
  chmod 755 "$new"
  # ln, not mv: of two setups at once, or a hook made meanwhile, the first stays.
  ln "$new" "$hook" 2>/dev/null || true
  rm -f "$new"
fi
seed_target
echo "worktree ready${MURDOCK_INSTANCE:+ as instance $MURDOCK_INSTANCE}"
