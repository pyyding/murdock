"""Before Claude's Edit, Write and NotebookEdit (.claude/settings.json): a file of the person's own settings is refused.

Not a `deny` rule there: Claude also reads those into shell commands, and then refuses `cp -r ~/.config/murdock DIR` and a
write to `~/.config/murdock` after HOME has moved, both ordinary here. So a shell command is not covered, nor is Codex.
"""

import json
import os
import sys

THEIRS = [
    ".config/murdock",
    ".claude/settings.json",
    ".claude/skills",
    ".claude/agents",
    ".claude/plugins",
    ".claude/CLAUDE.md",
    ".codex/config.toml",
    ".codex/AGENTS.md",
    ".codex/rules",
]


def theirs(path, home):
    """The setting that `path` is or is inside of, by its own name or by where its links lead."""
    for at in (os.path.abspath(path), os.path.realpath(path)):
        for name in THEIRS:
            for own in (os.path.join(home, name), os.path.join(os.path.realpath(home), name)):
                if at == own or at.startswith(own + os.sep):
                    return name
    return None


if __name__ == "__main__":
    said = json.load(sys.stdin)["tool_input"]
    path = said.get("file_path") or said.get("notebook_path") or ""
    name = theirs(os.path.expanduser(path), os.path.expanduser("~")) if path else None
    if name:
        print(
            f"refused: ~/{name} is the person's own, not this project's. To try a setting, use a home of its own:"
            " scripts/sandbox.sh DIR COMMAND. If theirs has to change, say in your report what and why.",
            file=sys.stderr,
        )
        sys.exit(2)
