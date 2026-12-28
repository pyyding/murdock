---
name: murdock-theme
description: Restyle Murdock by writing a theme file — colours for the chrome, the diff surface and syntax, and how long a switch fades — that the running app picks up live, with no restart. Use when the user asks to theme, recolour or restyle Murdock ("give Murdock a solarized theme", "make the diff background darker", "slower theme fade"), or to switch or undo its theme.
---

# Murdock theme

A theme is a JSON file in `~/.config/murdock/themes/<id>.json` (`murdock theme` prints the
directory). Every Murdock window on this machine re-reads the directory a few times a second:
a new file shows up in **Settings › Appearance**, and a rewrite of the theme in use is on
screen a moment later, crossfaded in over the file's `motion_ms`.

```sh
murdock theme                  # the pick, the built-ins and every file (BROKEN ones say why)
murdock theme new nightfall    # a starter file (--light for a light one); prints its path
murdock theme set nightfall    # pick it: writes [ui] theme, the running window switches
murdock theme roles            # every name `colors` can set
murdock theme clear            # back to the default (paper)
```

## The file

Three facts make a whole palette; everything else is derived and can be overridden:

```json
{
  "name": "Nightfall",
  "about": "Tokyo-night blues",
  "appearance": "dark",
  "canvas": "#1a1b26",
  "accent": "#7aa2f7",
  "motion_ms": 400,
  "colors": { "error": "#f7768e", "syntax.keyword": "#bb9af7", "diffAddedBg": "#9ece6a26" },
  "code": { "canvas": "#16161e", "accent": "#7dcfff", "colors": { "syntax.string": "#9ece6a" } }
}
```

- `appearance` is `dark` or `light`; `canvas` is the content sheet, `accent` the links, focus
  and primary buttons. Colours are `#rgb`, `#rrggbb` or `#rrggbbaa` (tints want alpha).
- `colors` keys are role names from `murdock theme roles`, snake_case or camelCase.
- `code` is the surface the diff is read on, when it should differ from the chrome (the
  built-in Guava and Overcast read code on a dark sheet inside a light app).
- What a file leaves unsaid comes from its canvas and accent, and the rest (syntax, the diff, the
  states) from GitHub Dark for a dark theme and Paper for a light one.
- `motion_ms` is how long a switch into this theme fades (default 220, 0 snaps, at most 2000).

## Rules

- Write to a temporary file in the same directory and rename it over the theme, so a window
  never reads half a file. A file that does not parse is skipped, and the window shows Paper, or
  GitHub Dark while the system asks for dark, until it does; check `murdock theme` after each write.
- The stem is the id: keep it stable while iterating. A built-in's id is refused: `paper`, `folio`,
  `iris`, `overcast`, `guava` (light), `github-dark`, `reactor`, `chamois`, `pitch`, `abyss` (dark).
- Do not edit Murdock's source to restyle it for one person; that is what this file is for.
- To undo, `murdock theme set paper` (or the theme they had; `murdock theme` shows it first).
