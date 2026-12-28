# pstack, installed for Claude Code

Lauren Tan's pstack, her original, from Cursor's official plugins repository:

- Source: https://github.com/cursor/plugins/tree/147a2302d0e023771af7554e55251643a91e0b57/pstack
- Commit: `147a2302d0e023771af7554e55251643a91e0b57`
- Version: 0.15.51 (`plugin.json`)
- License: MIT, © 2026 Lauren Tan, kept as `.claude/PSTACK-LICENSE`

Installed: all of `skills/` as `.claude/skills/<name>/`, `agents/comment-sicko.md` and
`agents/poteto-agent.md` as `.claude/agents/`, and the plugin's `.gitignore` as
`.claude/skills/.gitignore`. Left out: `automations/`, `docs/`, `assets/`, the plugin manifests and `README.md`.

Taken out again on 2026-12-27, as nothing here used them: `statechart` with `create-` and
`maintain-formal-verification-skill`, `make-bot-ui`, `poteto-help`, and of `poteto-mode` what works on PRs at a host
(`scripts/`, `references/`, the playbooks Babysit, Shipping, Worktree cleanup and both Autopilots). They are at the source above.

`.claude/settings.json` (the worktree setup and a guard on the person's settings) names no skill, agent or rule, so nothing in it
conflicts.

## How it was adapted

`.claude/pstack-install.py SRC_PSTACK_DIR REPO OUT.md` copies the files and applies each change as an
exact replacement that must match a stated number of times; `EDITS` in it is the list. The mapping follows pstack's own Claude Code adapter (`docs/harness/claude-code.md` at the same commit),
with two differences:

- The model rule is the project's `.claude/rules/pstack-models.md`, not `~/.claude/rules/`.
  Nothing here writes `~/.claude` or `~/.cursor`. `/setup-pstack` has not been run, so every role
  keeps its default.
- The Gemini panel seat is dropped, not `inherit-parent`: every role runs on Fable or Opus, never on
  Sonnet or Haiku. Models are written `<model> <effort>` (`opus xhigh`), which the `Agent` tool takes
  as `model` and `effort`.

And what fits it to this repository: `/no-comments` keeps the markers our checks read
(`scripts/test_comment_markers.py` holds that), names of skills that are not here are gone, a judge
is another model instead of another vendor's, a finished change is a local PR as `AGENTS.md` says,
and fixed word counts and lists of banned phrases gave way to the reason for them.

Agent names stay `comment-sicko` and `poteto-agent` (installed per project, so no `pstack:` prefix).

## Not adapted, and what that means here

- `cursor-team-kit` (`/deslop`, `control-ui`, `control-cli`) and Cursor's `create-skill` are not here, and
  no skill sends an agent to them. `verify-murdock` drives the app.
- Custom Modes, Plan Mode, Bugbot and Automations are left as written.
- Every skill but `setup-pstack` has `disable-model-invocation: true`: a person types `/name`. When one
  skill tells an agent to run another, the agent reads `.claude/skills/<name>/SKILL.md`; the `Skill`
  tool refuses those.
- Every model is one vendor's, so a judge is the other of Fable and Opus.
