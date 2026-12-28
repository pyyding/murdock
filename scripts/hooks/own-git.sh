# The person's git settings are read by an agent and never written: sourced as each session of Claude starts
# (scripts/worktree-setup.sh) and each shell command of Codex (codex-shell.sh). XDG_CONFIG_HOME is set in their
# session, so scripts that had only moved HOME gave them another name, three times. Git gets a file that takes in
# theirs, in a folder nobody writes to: whatever starts it, it cannot make its lock there, and says the folder's name.
own_git() {
  local at new theirs name value
  # One for each home, so an agent in a made-up one leaves the others theirs.
  at="$(printf %s "$HOME:${XDG_CONFIG_HOME:-}" | cksum | cut -d' ' -f1)"
  at="${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/murdock-agents/$at/REFUSED-these-are-the-persons-git-settings.-In-a-script-set-HOME,-XDG_CONFIG_HOME-and-GIT_CONFIG_GLOBAL-to-a-made-up-home"
  case "${GIT_CONFIG_GLOBAL:-}" in
    "$at/config") unset GIT_CONFIG_GLOBAL ;;
    ?*) return 0 ;;
  esac
  new="$(
    for theirs in "${XDG_CONFIG_HOME:-$HOME/.config}/git/config" "$HOME/.gitconfig"; do
      printf '[include]\n\tpath = "%s"\n' "$theirs"
    done
    # `git config --global NAME` follows no include, and Murdock asks for these two so.
    for name in name email; do
      value="$(git config --global "user.$name" 2>/dev/null)" || continue
      printf '[user]\n\t%s = "%s"\n' "$name" "$(printf %s "$value" | sed 's/[\\"]/\\&/g')"
    done
  )"
  if [ "$(cat "$at/config" 2>/dev/null)" != "$new" ]; then
    mkdir -p "$at" && chmod 700 "$at" && printf '%s\n' "$new" >"$at/new" && chmod 400 "$at/new" && mv -f "$at/new" "$at/config" || return 0
  fi
  chmod 500 "$at"
  export GIT_CONFIG_GLOBAL="$at/config"
}
own_git
unset -f own_git
