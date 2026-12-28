#!/usr/bin/env python3
"""Copy pstack (cursor/plugins@147a230, pstack/) into .claude/ and apply the Claude Code adaptations.

Every edit is an exact replacement that must match a stated number of times, so a changed
upstream fails loudly instead of being half-adapted. Writes the change list as markdown.
Usage: pstack-install.py SRC_PSTACK_DIR DEST_REPO OUT_CHANGES_MD
"""
import shutil
import sys
from pathlib import Path

src, repo, out = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
dest = repo / ".claude"

RULE = "`.claude/rules/pstack-models.md`"
OLD_RULE = "`~/.cursor/rules/pstack-models.mdc`"
TRANSCRIPTS = (
    "the `.jsonl` files directly in `~/.claude/projects/<slug>/`, where `<slug>` is the "
    "workspace path with each `/` and `.` changed to `-`"
)

# The two steps of setup-pstack that migrate rules older Cursor setups wrote.
OLD_RULES = """Older defaults put another Gemini model, then `gemini-4-neon-high`, in the panel seat. So in any rule, a `gemini-4-neon-high` entry, or a `gemini-4-*` entry other than `gemini-4-neon-*`, in a panel role (`arena runners`, `arena cross-judge pool`, `interrogate reviewers`) is an old default. Each one becomes `gemini-4-neon-xhigh`. A Gemini 4 Neon entry at any other level is the user's choice and stays. Tell the user which entries you replaced.

A rule without the `# defaults: 3` line comes from an older setup. That setup wrote a line for every role, so some of its values are old defaults, not choices. Before step 3, replace these values:

- An `arena cross-judge pool` list of exactly one `claude-fable-*` entry, one `claude-opus-*` entry, and one `gemini-*` entry, in any order, takes the role's step 5 list. Fable and Opus are one vendor, so the Fable entry could judge only where the Opus entry also could.
- A `# budget: unlimited` line becomes `large`, because no role runs above `xhigh`.
- If the rule has no `# defaults: 2` line either, an old slug is one that matches `grok-*`. An old slug in `feature, refactoring`, `bug-fix`, `perf-issue`, `hillclimb`, or `swarm workers` takes the role's step 5 default. In a panel role (`arena runners`, `arena cross-judge pool`, `interrogate reviewers`), a list of exactly one `claude-opus-*` entry and one old slug, in either order, takes the role's step 5 list. In any other list, each old slug becomes `claude-opus-5-5-high-fast`.

"""

# (file, old, new, expected count). Grouped by four rules plus the few
# Cursor-only names that would otherwise send an agent to a tool that is not there.
EDITS = [
    # --- 1. .cursor/skills -> .claude/skills
    ("skills/create-verification-skill/SKILL.md", ".cursor/skills/verify-", ".claude/skills/verify-", 3),
    ("skills/maintain-verification-skill/SKILL.md", ".cursor/skills/verify-", ".claude/skills/verify-", 1),
    ("skills/automate-me/SKILL.md", "`.cursor/skills/**/*-mode/SKILL.md` and `~/.cursor/skills/*-mode/SKILL.md`",
     "`.claude/skills/**/*-mode/SKILL.md` and `~/.claude/skills/*-mode/SKILL.md`", 1),
    ("skills/automate-me/SKILL.md", "(`.cursor/skills/<handle>/`)", "(`.claude/skills/<handle>/`)", 1),
    ("skills/automate-me/SKILL.md", "use `.cursor/skills/<handle>/<handle>-mode/SKILL.md`", "use `.claude/skills/<handle>/<handle>-mode/SKILL.md`", 1),
    ("skills/automate-me/SKILL.md", "default to `.cursor/skills/<handle>-mode/SKILL.md` in the project (or `~/.cursor/skills/<handle>-mode/`",
     "default to `.claude/skills/<handle>-mode/SKILL.md` in the project (or `~/.claude/skills/<handle>-mode/`", 1),
    ("skills/reflect/SKILL.md", "`.cursor/skills/<skill>/` or `~/.cursor/skills/<skill>/`", "`.claude/skills/<skill>/` or `~/.claude/skills/<skill>/`", 1),
    ("skills/no-prose/SKILL.md", "`.cursor/rules/**`, `.cursor/skills/**`", "`.claude/rules/**`, `.claude/skills/**`", 1),
    ("agents/poteto-agent.md",
     "With no path, before any other work, search `~/.cursor/plugins/` for a file whose path ends in `skills/poteto-mode/SKILL.md`. If more than one file matches, use the copy whose `.cursor-plugin/plugin.json` has the highest `version`.",
     "With no path, before any other work, read `.claude/skills/poteto-mode/SKILL.md` at the repository root.", 1),

    # --- 2. Task + subagent_type -> Agent tool, same agent names
    ("skills/no-comments/SKILL.md", "Spawn `Task` with `subagent_type: \"comment-sicko\"`.", "Spawn an `Agent` with `subagent_type: \"comment-sicko\"`.", 1),
    ("skills/how/SKILL.md", "Spawn one Task subagent with `subagent_type: generalPurpose` and `readonly: true` that explores and explains in one pass.",
     "Spawn one subagent with the `Agent` tool and `subagent_type: \"Explore\"` that explores and explains in one pass, and tell it not to edit files.", 1),
    ("skills/interrogate/SKILL.md", "Spawn each adversary as `generalPurpose`.", "Spawn each adversary as `general-purpose`.", 1),
    ("skills/poteto-mode/SKILL.md", "whether a Task subagent or a Project worker", "whether an `Agent` subagent or a Project worker", 1),
    ("skills/poteto-mode/SKILL.md", "**Defaults for every `Task` call.** `run_in_background: true`, agent mode (readonly strips MCP), file pointers",
     "**Defaults for every `Agent` call.** Background (Claude Code's default, so pass no `run_in_background`), never `Explore` (it strips edits and MCP), file pointers", 1),
    ("skills/poteto-mode/SKILL.md", "so omit `model` and spawn `generalPurpose`, because", "so omit `model` and spawn `general-purpose`, because", 1),
    ("skills/poteto-mode/SKILL.md", "If the Task tool rejects a slug, never pass it again.", "If the `Agent` tool rejects a model or effort, never pass it again.", 1),
    ("skills/arena/SKILL.md", "so omit `model` and spawn `generalPurpose`. If the Task tool rejects a slug,", "so omit `model` and spawn `general-purpose`. If the `Agent` tool rejects a model or effort,", 1),
    ("skills/arena/SKILL.md", "Spawn all N subagents in one message with `run_in_background: true`, each with", "Spawn all N subagents in one message, each with", 1),
    ("skills/arena/SKILL.md", "spawn one readonly judge from", "spawn one read-only judge (`subagent_type: \"Explore\"`, told not to edit files) from", 1),
    ("skills/arena/SKILL.md", "If the Task tool rejects a slug, use the nearest valid slug of the same family, then the next such entry,",
     "If the `Agent` tool rejects a model or effort, use the nearest valid value of the same family, then the next such entry,", 1),
    ("skills/swarm/SKILL.md", "If the Task tool rejects a slug, use the default and say so.", "If the `Agent` tool rejects a model or effort, use the default and say so.", 1),
    ("skills/swarm/SKILL.md",
     "Spawn all N workers in one message with `subagent_type: generalPurpose`, `environment: \"cloud\"`, `run_in_background: true`, and the step 3 model, left unset for `auto` or `inherit-parent`. Use `environment: \"local\"` only when the worker needs access to something on the user's computer.",
     "Spawn all N workers in one message with `subagent_type: \"general-purpose\"`, `isolation: \"worktree\"`, and the step 3 model, left unset for `auto` or `inherit-parent`. Name the branch or commit each worker checks out. Omit `isolation` only when the worker needs access to something on the user's computer.", 1),
    ("skills/swarm/SKILL.md", "When a worker must start from a non-default pushed branch, pass `cloud_base_branch`.",
     "When a worker must start from a non-default pushed branch, tell it to check out that branch first.", 1),
    ("skills/recall/SKILL.md", "in agent mode because readonly strips MCP access", "as `general-purpose`, not `Explore`, because `Explore` strips MCP access", 1),
    ("agents/poteto-agent.md", "Substituting `generalPurpose` skips that read and drifts.", "Substituting `general-purpose` skips that read and drifts.", 1),
    ("agents/poteto-agent.md", "owns the playbook, the todo list, and every Task spawn.", "owns the playbook, the todo list, and every Agent spawn.", 1),
    ("agents/poteto-agent.md", "is_background: true\n", "background: true\n", 1),
    ("skills/automate-me/SKILL.md", "confirm intent with `AskQuestion`", "confirm intent with `AskUserQuestion`", 1),
    ("skills/automate-me/SKILL.md", "Use the `AskQuestion` tool (structured multi-choice)", "Use the `AskUserQuestion` tool (structured multi-choice)", 1),
    ("skills/automate-me/SKILL.md", "`allow_multiple: true` for category questions", "`multiSelect: true` for category questions", 1),
    ("skills/poteto-mode/playbooks/autonomous-run.md", "or use `AskQuestion`.", "or use `AskUserQuestion`.", 1),
    ("skills/setup-pstack/SKILL.md", "Prefer AskQuestion over free text.", "Prefer AskUserQuestion over free text.", 2),
    ("skills/poteto-mode/playbooks/autopilot-full.md", "Each owner is a Cursor cloud agent that builds,", "Each owner is a subagent in its own worktree (`isolation: \"worktree\"`) that builds,", 1),
    ("skills/poteto-mode/playbooks/shipping.md", "One verifier per PR, each a Cursor cloud agent, runs", "One verifier per PR, each a subagent in its own worktree (`isolation: \"worktree\"`), runs", 1),
    ("skills/poteto-mode/playbooks/autonomous-run.md", "using Cursor's `/loop` command (a built-in, not a pstack skill)", "using Claude Code's `/loop` command (a built-in, not a pstack skill)", 1),
    ("skills/poteto-mode/playbooks/bug-fix.md", "with Cursor's `/loop` command.", "with Claude Code's `/loop` command.", 1),

    # --- 3. ~/.cursor/rules model rule -> project .claude/rules
    ("skills/poteto-mode/SKILL.md", f"`/setup-pstack` writes {OLD_RULE}", f"`/setup-pstack` writes {RULE}", 1),
    ("skills/arena/SKILL.md", OLD_RULE, RULE, 2),
    ("skills/swarm/SKILL.md", OLD_RULE, RULE, 1),
    ("skills/poteto-help/SKILL.md", f"No {OLD_RULE} means", f"No {RULE} means", 1),
    ("skills/setup-pstack/SKILL.md", f"Write {OLD_RULE}, an always-applied rule", f"Write {RULE}, an always-applied rule", 1),
    ("skills/setup-pstack/SKILL.md", f"If {OLD_RULE} already exists", f"If {RULE} already exists", 1),
    ("skills/setup-pstack/SKILL.md", f"Write {OLD_RULE} with `alwaysApply: true`, the", f"Write {RULE} with no frontmatter (Claude Code applies a rule without `paths` always), the", 1),
    ("skills/setup-pstack/SKILL.md",
     "---\ndescription: pstack per-role model choices (overrides skill defaults)\nalwaysApply: true\n---\n# pstack model configuration.",
     "# pstack model configuration.", 1),
    ("skills/setup-pstack/SKILL.md", "(omit Task `model` and spawn `generalPurpose`)", "(omit Agent `model` and spawn `general-purpose`)", 1),
    ("skills/setup-pstack/SKILL.md",
     "Enumerate the model slugs you can pass to a `Task` subagent in this session. That is the dependable source.",
     "Enumerate the models you can pass to an `Agent` subagent in this session: the `model` values its tool schema lists, each with an `effort` value it lists, written as `<model> <effort>`, such as `opus xhigh`. That is the dependable source. Count only Fable and Opus: no role here runs on Sonnet or Haiku.", 1),

    # --- 4. Cursor model slugs -> Claude Code models, written `<model> <effort>`
    ("agents/poteto-agent.md", "model: claude-opus-5-5-xhigh-fast\n", "model: opus\neffort: xhigh\n", 1),
    ("skills/poteto-mode/SKILL.md",
     "- Code, prose, and judgment: `claude-opus-5-5-xhigh-fast`.\n- Trivial mechanical edits: `claude-opus-5-5-high-fast`.\n- Diverse review and design panels: one runner each on `claude-fable-5-2-high`, `claude-opus-5-5-high-fast`, and `gemini-4-neon-xhigh`.",
     "- Code, prose, and judgment: `opus xhigh`.\n- Trivial mechanical edits: `opus high`.\n- Diverse review and design panels: one runner each on `fable high` and `opus high`.\n\nA model value `<model> <effort>`, such as `opus xhigh`, is the `Agent` tool's `model` and `effort`.", 1),
    ("skills/poteto-mode/SKILL.md",
     "No role runs above xhigh. Opus 5.5 always runs its `-fast` slug. Verification always runs on the `swarm workers` model, `claude-opus-5-5-high-fast` by default. A Gemini seat runs at `gemini-4-neon-xhigh` unless its line names another level.",
     "No role runs above xhigh. Verification always runs on the `swarm workers` model, `opus high` by default. Every role, judges and helpers included, runs on Fable or Opus, never on Sonnet or Haiku.", 1),
    ("skills/arena/SKILL.md", "by default `claude-fable-5-2-high`, `claude-opus-5-5-high-fast`, and `gemini-4-neon-xhigh`.", "by default `fable high` and `opus high`.", 1),
    ("skills/arena/SKILL.md",
     "use the nearest valid slug of the same family or drop the seat, keep at least two runners, and say so. Families go by prefix, and the longest match wins: `claude-fable-*`, `claude-*`, and `gemini-*`, after dropping a leading `cursor-`. Any other slug's family is its text before the first hyphen.",
     "use the nearest valid effort of the same model or drop the seat, keep at least two runners, and say so. A family is the model: `fable` or `opus`.", 1),
    ("skills/arena/SKILL.md", "by default `claude-opus-5-5-high-fast`, `gemini-4-neon-xhigh`.", "by default `fable high`, `opus high`.", 1),
    ("skills/arena/SKILL.md", "If you do not know the parent's model, use the first real slug", "If you do not know the parent's model, use the first real model", 1),
    ("skills/swarm/SKILL.md", "If the rule or that line is missing, use `claude-opus-5-5-high-fast`.", "If the rule or that line is missing, use `opus high`.", 1),
    ("skills/swarm/SKILL.md", "use the closest valid slug of the same family from its error message.", "use the closest valid effort of the same model from its error message.", 1),
    ("skills/poteto-mode/playbooks/bug-fix.md", "(default `claude-opus-5-5-xhigh-fast`)", "(default `opus xhigh`)", 1),
    ("skills/poteto-mode/playbooks/feature.md", "(default `claude-opus-5-5-xhigh-fast`)", "(default `opus xhigh`)", 1),
    ("skills/poteto-mode/playbooks/hillclimb.md", "(default `claude-opus-5-5-xhigh-fast`)", "(default `opus xhigh`)", 1),
    ("skills/poteto-mode/playbooks/perf-issue.md", "(default `claude-opus-5-5-xhigh-fast`)", "(default `opus xhigh`)", 1),
    ("skills/poteto-mode/playbooks/refactoring.md", "(default `claude-opus-5-5-xhigh-fast`)", "(default `opus xhigh`)", 1),
    ("skills/poteto-mode/playbooks/eval.md", "runs on `claude-opus-5-5-medium-fast`.", "runs on `opus medium`.", 1),
    ("skills/setup-pstack/SKILL.md",
     "The effort token is the last token, or the one before a trailing `fast`. If the result is not a detected slug, use the same family's detected slug with the highest effort at or below the target, else mark the role as needing a choice. `inherit-parent` and `auto` do not change. So `medium` turns `claude-opus-5-5-xhigh-fast` into `claude-opus-5-5-high-fast` and `claude-opus-5-5-high-fast` into `claude-opus-5-5-medium-fast`, and `small` turns them into `claude-opus-5-5-medium-fast` and `claude-opus-5-5-low-fast`. Opus 5.5 always runs its `-fast` slug, so every Opus 5.5 value ends in `-fast`. Fable 5.2 and Gemini have no fast slug, so never write one. Gemini 4 Neon slugs run from `low` to `xhigh` with no `max` or `fast` slug, so its seat runs at `gemini-4-neon-xhigh`, its top slug. A Gemini 4 Neon entry in a panel role takes its own target, `xhigh` moved by the budget, so `large` keeps `gemini-4-neon-xhigh`, `medium` writes `gemini-4-neon-high`, and `small` writes `gemini-4-neon-medium`.",
     "The effort token is the last token. If the result is not a detected value, use the same model's detected value with the highest effort at or below the target, else mark the role as needing a choice. `inherit-parent` and `auto` do not change. So `medium` turns `opus xhigh` into `opus high` and `opus high` into `opus medium`, and `small` turns them into `opus medium` and `opus low`.", 1),
    ("skills/setup-pstack/SKILL.md",
     "feature, refactoring: claude-opus-5-5-xhigh-fast\nbug-fix: claude-opus-5-5-xhigh-fast\nperf-issue: claude-opus-5-5-xhigh-fast\nhillclimb: claude-opus-5-5-xhigh-fast\njudgment and prose: claude-opus-5-5-xhigh-fast\narena runners: claude-fable-5-2-high, claude-opus-5-5-high-fast, gemini-4-neon-xhigh\narena cross-judge pool: claude-opus-5-5-high-fast, gemini-4-neon-xhigh\nswarm workers: claude-opus-5-5-high-fast\ninterrogate reviewers: claude-fable-5-2-high, claude-opus-5-5-high-fast, gemini-4-neon-xhigh",
     "feature, refactoring: opus xhigh\nbug-fix: opus xhigh\nperf-issue: opus xhigh\nhillclimb: opus xhigh\njudgment and prose: opus xhigh\narena runners: fable high, opus high\narena cross-judge pool: fable high, opus high\nswarm workers: opus high\ninterrogate reviewers: fable high, opus high", 1),

    # --- Transcripts: Cursor's agent-transcripts/ -> Claude Code's ~/.claude/projects/<slug>/
    ("skills/recall/SKILL.md",
     "Transcripts live at `~/.cursor/projects/<slug>/agent-transcripts/<uuid>/<uuid>.jsonl`, where `<slug>` is the workspace path with the leading slash dropped and each \"/\" turned into \"-\" (so `/Users/you/proj` becomes `Users-you-proj`).",
     "Transcripts live at `~/.claude/projects/<slug>/<uuid>.jsonl`, where `<slug>` is the workspace path with each \"/\" and \".\" turned into \"-\" (so `/Users/you/proj` becomes `-Users-you-proj`).", 1),
    ("skills/automate-me/SKILL.md",
     "The system prompt names the workspace's `agent-transcripts/` directory. Use only that path. Don't glob across `~/.cursor/projects/*/`.",
     f"They are {TRANSCRIPTS}. Use only that path. Don't glob across `~/.claude/projects/*/`.", 1),
    ("skills/show-me-your-work/SKILL.md",
     "Read this run's transcript under the active workspace's `agent-transcripts/` directory (the system prompt names the path). Don't glob across `~/.cursor/projects/*/`.",
     f"Read this run's transcript, one of {TRANSCRIPTS}. Don't glob across `~/.claude/projects/*/`.", 1),
    ("skills/poteto-mode/playbooks/eval.md",
     "Read each candidate's local transcript under the active workspace's `agent-transcripts/` directory (the system prompt names this path). Do not glob across `~/.cursor/projects/*/`.",
     f"Read each candidate's local transcript, one of {TRANSCRIPTS}. Do not glob across `~/.claude/projects/*/`.", 1),
    ("skills/poteto-mode/playbooks/session-pickup.md",
     "A local transcript under the active workspace's `agent-transcripts/` directory (the system prompt names the path. Do not glob across `~/.cursor/projects/*/`, that",
     f"A local transcript, one of {TRANSCRIPTS} (do not glob across `~/.claude/projects/*/`, that", 1),
    ("skills/poteto-mode/scripts/worktree-audit.sh",
     "# Transcripts dir: ~/.cursor/projects/<slugified-repo-path>/agent-transcripts.\nslug=$(printf '%s' \"$main_wt\" | sed 's#^/##; s#/#-#g')\ntranscripts=\"$HOME/.cursor/projects/$slug/agent-transcripts\"",
     "# Transcripts dir: ~/.claude/projects/<repo path with / and . as ->.\nslug=$(printf '%s' \"$main_wt\" | sed 's#[/.]#-#g')\ntranscripts=\"$HOME/.claude/projects/$slug\"", 1),

    # --- 5. Markers this repository's checks read are not comments to delete
    ("agents/comment-sicko.md", "- Issue or RFC links that explain a constraint code cannot express.\n",
     "- Issue or RFC links that explain a constraint code cannot express.\n"
     "- Markers a check in the repository reads: `// glyph:`, `// scale:`, `// grid:`, `// tone:`, `// raised:`, `// not a menu:`, `// scrolls:`, `// by hand:`, `// harmless:`, `// pressed:`, `// recursion:`, `// no folder:`, `// not started:`, and any other a script, linter or test looks for. I search the checks before I kill a comment that opens with a word and a colon.\n", 1),
    ("skills/no-comments/SKILL.md", "Restore deletions only with exact exceptions and scoped proof.",
     "Restore deletions only with exact exceptions and scoped proof. A marker a repository check reads is such an exception, and the check is its proof.", 1),

    # --- 6. Names of skills and tools that are not here
    ("skills/poteto-mode/SKILL.md",
     "- Before commit → `/deslop` from the `cursor-team-kit` plugin. Before review → **no-comments**.\n- Shipping UI / IDE / CLI → `control-ui` or `control-cli` from `cursor-team-kit`.\n",
     "- Before review → **no-comments**.\n- Shipping a change to the window, the command line or the phone app → **verify-murdock**.\n", 1),
    ("skills/poteto-mode/playbooks/opening-a-pr.md", " Run `/deslop` from `cursor-team-kit` over the diff before commit.", "", 1),
    ("skills/poteto-mode/playbooks/autopilot-full.md",
     "only after the slop-strip (the `deslop` skill from the `cursor-team-kit` plugin (`/deslop`)) and the `/no-comments` pass", "only after the `/no-comments` pass", 1),
    ("skills/poteto-mode/playbooks/autopilot-full.md", "its control skill (such as `control-ui` or `control-cli` from `cursor-team-kit`)", "its control skill (**verify-murdock**)", 1),
    ("skills/poteto-mode/playbooks/shipping.md", "the matching control skill (such as `control-ui` or `control-cli` from `cursor-team-kit`)", "the control skill (**verify-murdock**)", 1),
    ("skills/poteto-mode/playbooks/authoring-a-skill.md", "1. Use the **create-skill** skill (Cursor's built-in for authoring SKILL.md files).",
     "1. Write the `SKILL.md` yourself, in the shape of the skills beside it.", 1),
    ("skills/automate-me/SKILL.md", "Drafts or revises a personal -mode skill via create-skill + unslop,", "Drafts or revises a personal -mode skill, edited with unslop,", 1),
    ("skills/automate-me/SKILL.md",
     "This skill orchestrates three others: an inline mining pass (see step 1), Cursor's built-in `create-skill` (authoring), and the **unslop** skill (prose discipline). It sequences them. It doesn't replace them.",
     "This skill mines the user's history (step 1), drafts the skill (step 4), and edits it with the **unslop** skill (step 5).", 1),
    ("skills/automate-me/SKILL.md", "Use Cursor's built-in `create-skill` skill to author the skill. Placement:", "Write the `SKILL.md` yourself. Placement:", 1),
    ("skills/automate-me/SKILL.md", "follow `create-skill`'s YAML rules. Keep `description` as one YAML scalar.", "keep `description` as one YAML scalar.", 1),
    ("skills/automate-me/SKILL.md", "Apply the **unslop** skill and `create-skill`'s writing guidelines to every line.", "Apply the **unslop** skill to every line.", 1),
    ("skills/automate-me/SKILL.md", "A `create-skill`-style test/iterate benchmark loop isn't useful here.", "A test-and-iterate benchmark loop isn't useful here.", 1),
    ("skills/automate-me/SKILL.md", "`create-skill` alone, no mining required.", "write it directly, no mining required.", 1),

    ("skills/poteto-help/SKILL.md", "- `/deslop`, `control-cli`, and `control-ui` ship in the `cursor-team-kit` plugin.",
     "- `/deslop`, `control-cli`, and `control-ui` are not installed here. `/verify-murdock` drives the app.", 1),
    ("skills/poteto-help/SKILL.md", "- `/loop` and `/create-skill` are Cursor built-ins.", "- `/loop` is a Claude Code built-in.", 1),

    # --- 7. One vendor here: ask for another model, and only Fable or Opus
    ("skills/show-me-your-work/SKILL.md", "on another vendor's model than the one that did the work.", "on a different model than the one that did the work, Fable or Opus.", 1),
    ("skills/arena/SKILL.md", "The judge is never from the parent's vendor, and Fable counts as Claude for that check, so use the first entry from another vendor.",
     "The judge never runs on the parent's model, so use the first entry that names another one.", 1),
    ("skills/arena/SKILL.md", "say that the vendor check did not run.", "say that this check did not run.", 1),
    ("skills/poteto-mode/SKILL.md", "A second opinion is the same prompt on another vendor's model.", "A second opinion is the same prompt on a different model.", 1),
    ("skills/poteto-mode/playbooks/eval.md", "from a vendor other than yours, per the", "on a model other than yours, per the", 1),
    ("skills/no-prose/SKILL.md", "a separate judge model from another vendor,", "a separate judge on a different model,", 1),
    ("skills/setup-pstack/SKILL.md",
     "It tries only values from a vendor other than the parent's, in list order, so order it by preference. Fable and the other Claude models are one vendor.",
     "It tries only models other than the parent's, in list order, so order it by preference.", 1),
    ("skills/recall/SKILL.md", "Spawn parallel subagents on a fast, cheap model, each taking", "Spawn parallel subagents, each taking", 1),
    ("skills/poteto-help/SKILL.md", "pick a smaller budget or cheaper models.", "pick a smaller budget.", 1),

    # --- 8. Cursor's old rule files match nothing Claude Code writes
    ("skills/setup-pstack/SKILL.md", " If Cursor also exposes a models API or CLI that lists the user's entitled models, prefer it for completeness.", "", 1),
    ("skills/setup-pstack/SKILL.md", OLD_RULES, "", 1),
    ("skills/setup-pstack/SKILL.md", "stays, including an old slug in any other role and every `inherit-parent` or `auto` value. Tell the user which values you replaced.",
     "stays, including every `inherit-parent` or `auto` value.", 1),

    # --- 9. Effort and length fit the question
    ("skills/how/SKILL.md", "## 1. Explain\n\n", "## 1. Explain\n\nWhen a few reads answer the question, read and explain it yourself, to the brief below. For a subsystem or a flow across many files:\n\n", 1),
    ("skills/how/SKILL.md", "Present the subagent's output.", "Present a subagent's output as it is.", 1),
    ("skills/ketchup/SKILL.md", "Keep what happened under 100 words, not counting pictures, and shorter when less happened.", "Keep what happened short, and shorter when less happened.", 1),
    ("skills/ketchup/SKILL.md",
     "Give each item about 30 words. The reply grows with the number of items: two items need well under 150 words in all, not counting pictures, and thirty need far more. Never cut items or shrink them to stay under a word count: no count in place of a list, and no link in place of an item.",
     "Give each item what the user needs to decide it, and no more. The reply grows with the number of items. Never cut or shrink an item to shorten the reply: no count in place of a list, and no link in place of an item.", 1),
    ("skills/ketchup/SKILL.md", "Under the summary, give at most three short lines that change what the user knows or must do.", "Under the summary, give in short lines only what changes what the user knows or must do.", 1),
    ("skills/recall/SKILL.md", "- **Capsule.** At most 5 bullets. What this work is", "- **Capsule.** A few bullets. What this work is", 1),
    ("skills/recall/SKILL.md", "- **Problems.** At most 5, the recurring ones.", "- **Problems.** The recurring ones.", 1),
    ("skills/teach/SKILL.md",
     "Don't print framing labels (\"the one idea to hold onto\", \"the thing to walk away with\", \"the key insight\", \"at its core\", \"TL;DR\"). Give the smallest complete answer first,",
     "State the idea itself, because a label in front of it makes the reader wait for it. Give the smallest complete answer first,", 1),
    ("skills/teach/SKILL.md",
     "No quizzes. No pacing theater. Don't print \"Pause\", don't ask them to say it back, don't announce \"the sentence to nail\", and don't flag a part as important or hard (\"here is the part worth slowing down on\", \"this is the tricky part\", \"here is where it gets interesting\"). Just say it. When you would pause, stop and let them respond.",
     "No quizzes. They set the pace and judge for themselves what is hard, so say each part plainly. When you would pause, stop and let them respond.", 1),
    ("skills/teach/SKILL.md",
     "Avoid mirror sentences (\"A without B, or B without A\") and tidy closers (\"the rest follows\", \"it all falls out\"). The words in these steps are directions to you, not labels to print. Don't echo the structure as headers or stock phrases.",
     "End when the explanation is complete: a sentence that only rounds it off teaches nothing. The words in these steps are directions to you, so the reply has the shape of the subject, not of these steps.", 1),

    # --- 10. A finished change lands as a local PR (AGENTS.md)
    ("skills/poteto-mode/SKILL.md", "- PR status → the **Babysit** playbook, not Cursor's built-in babysit skill. Landing a green stack → the **Shipping** playbook.",
     "- A finished change → a local PR, per `AGENTS.md`, \"Local PR workflow\". Babysit, Shipping and both Autopilots act on PRs at the host, so run them only when the user asks for PRs there.\n- PR status at the host → the **Babysit** playbook. Landing a green stack there → the **Shipping** playbook.", 1),
    ("skills/poteto-mode/playbooks/opening-a-pr.md",
     "Title: `type(scope): subject`, naming a real symbol when one carries the change. Body: a one-minute briefing under 40 lines with these `##` headings in order, dropping empty ones: `## Why`, `## What changed`, `## Scope`, `## Tradeoffs` (only rejected alternatives a reviewer would otherwise ask about), `## Blast Radius`, `## Verification`.",
     "Open a local PR, per `AGENTS.md`, \"Local PR workflow\". `murdock pr conventions` says how its title and description are written.", 1),
    ("skills/poteto-mode/playbooks/opening-a-pr.md",
     "Stack follow-ups by base branch. Open PRs ready, through the run's PR tool with `draft: false`. Without one, use `gh pr create` without `--draft`, or `origin pr create --status open` when Origin's CLI resolves the repository. Opening a PR does not start a babysit.",
     "Stack follow-ups by naming the parent branch in `murdock track`. Push a branch or open a PR at the host only when the user asks for it, then open it ready, not as a draft. That does not start a babysit.", 1),
    ("skills/poteto-mode/worker.md",
     "- Open every PR ready for review, never as a draft.\n- PR title: `type(scope): subject`.\n- PR body: 40 lines at most, with these `##` headings in this order, empty ones dropped: `Why`, `What changed`, `Scope`, `Tradeoffs`, `Blast Radius`, `Verification`.\n",
     "- A finished change is a local PR, titled and described as `murdock pr conventions` says (`AGENTS.md`, \"Local PR workflow\"). Open one at the host only when the operator asked for it, and then ready, not as a draft.\n", 1),
    ("skills/automate-me/SKILL.md", "Work in a worktree off main. Commit and open a PR. Don't push to main directly.", "Land it as a local PR, per `AGENTS.md`, \"Local PR workflow\".", 1),
    ("skills/maintain-verification-skill/SKILL.md", "For changed: one PR of proven corrections, re-read every changed file first.",
     "For changed: one local PR of proven corrections (`AGENTS.md`, \"Local PR workflow\"), re-read every changed file first.", 1),
]


def main() -> None:
    if dest.joinpath("skills").exists() or dest.joinpath("agents").exists():
        sys.exit(f"{dest} already has skills/ or agents/; refusing to overwrite")
    dest.mkdir(exist_ok=True)
    shutil.copytree(src / "skills", dest / "skills")
    shutil.copytree(src / "agents", dest / "agents")
    shutil.copy2(src / "LICENSE", dest / "PSTACK-LICENSE")
    shutil.copy2(src / ".gitignore", dest / "skills/.gitignore")

    rows = []
    for rel, old, new, want in EDITS:
        path = dest / rel
        text = path.read_text()
        got = text.count(old)
        if got != want:
            sys.exit(f"{rel}: expected {want} match(es), found {got}:\n{old[:200]}")
        path.write_text(text.replace(old, new))
        rows.append((rel, old, new, want))

    last = dest / "skills/automate-me/SKILL.md"
    last.write_text(last.read_text().rstrip("\n") + "\n")

    with out.open("w") as f:
        for rel, old, new, want in rows:
            times = "" if want == 1 else f" ({want}×)"
            f.write(f"- `{rel}`{times}\n  - was: {one_line(old)}\n  - now: {one_line(new) or "(nothing)"}\n")
    print(f"installed into {dest}; {len(rows)} edits")


def one_line(s: str) -> str:
    return s.replace("\n", "⏎")


main()
