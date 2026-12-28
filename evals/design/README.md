# The design eval

A score for how well Murdock carries out the design it already has: type on the scale, spacing
on the grid, things lined up, states that read, the screen used well, at the two screens it is
used on (a 14" MacBook Pro full screen, 1512×982, and a 27" display, 2560×1440), in light and
dark. It is cheap enough to run on every change, so a design can be **hill-climbed**: change one
thing, score it, keep it if the score rose and nothing else fell.

It never asks for a different look. The brief tells the panel so, and the checks are about
execution, not taste.

Borrowed from T3 Code's mobile design eval (`pingdotgg/t3code`, branch `t3/evals-mobile-design`):
scenes as data with the complaint each guards, contact sheets, a blind brief, a JSON reply with
specific fixes, the median of a panel, deltas against a baseline. Different from it where a climb
needs it: yes/no checks rather than 1–10 scores (far less noise round to round), an exact lint
beside the judged part, held-out scenes, and a keep/reject rule.

## Two kinds of round

**A benchmark** (`pack`, `score`): three reviewers answer `checklist.toml`'s yes/no checks for
every scene, majority per check. It says where the design stands and gives the next fixes. It
is **too noisy to climb on**: on 20 pictures that were the same pixels in two runs, 32 % of the
three Opus-low reviewers' answers flipped (2026-11-18). `score OUT BASE` carries the baseline's
verdicts over to every scene whose pictures did not change, so only changed scenes can move.

**A climb step** (`pair`, `compare`): only the scenes whose pictures changed, shown blind as A
and B side by side in an order kept out of the pack (`pair-order.json`), and each reviewer says
per check which is better or `same`, and which it would ship. A comparison is far steadier than
an absolute score: the first step's three reviewers agreed on all nine answers. It costs half a
benchmark (one sheet per picture, about 12 s a reviewer).

| part | what | cost |
|---|---|---|
| **lint** | source: text sizes off the `FONT_*` scale, weights other than normal/medium/semibold, spacing off the 4 px grid; pixels: box edges stacked in a column that miss each other by 1–3 px | free, exact |
| **benchmark panel** | yes/no checks per scene, majority of three | ~1 min, three Opus at low effort |
| **pair panel** | A/B per changed scene and check, majority of three | ~15 s |
| **coverage** | scenes pictured over scenes plus `[[missing]]` screens in `cases.toml` | free |

The benchmark's one number weighs lint 0.45, panel 0.45, coverage 0.10 (`score.json` keeps the
parts apart, and the held-out share apart from the visible one).

## Running it

```sh
evals/design/run.py all target/design/rB         # capture (~2 min) + lint + benchmark pack
# benchmark: three reviewers, each given rB/pack/brief.md (Claude Code: three Agent calls,
#   model opus, effort low), each writing its reply to rB/reviews/<name>.md
evals/design/run.py score target/design/rB

# one climb step
evals/design/run.py all target/design/sN         # after the change
evals/design/run.py pair target/design/rB target/design/sN
# three reviewers on sN/pair/brief.md, replies to sN/pair-reviews/<name>.md
evals/design/run.py compare target/design/rB target/design/sN   # exit 0 = keep
```

`just design-eval OUT` runs the first line. Capture runs this checkout's build on the invisible
display of `scripts/headless.sh`, one window per picture, with a copy of Noto Sans Mono named
Menlo (`target/design/fonts/`, listed by `fonts.conf`: Linux has no Menlo and gpui looks a family
up by name, so a fontconfig alias is not enough) and `MURDOCK_LAB_BARE` so the lab's own captions
are left out.

## The climb

```
baseline = rB (benchmarked)
loop:
  pick one failing check or fix from rB/summary.md — VISIBLE scenes only
  make one change for it (an implementer agent, or by hand); ./scripts/check.sh
  run.py all sN; run.py pair rB sN; pair panel; run.py compare rB sN
  keep → commit; sN is the new baseline (benchmark it again every few steps)
  reject → reset the change
```

- **Keep** when the lint does not fall, no changed scene loses `overall` by majority, at least
  one wins it, and more checks went better than worse.
- **A cleanup the eye cannot see** — fractions made whole pixels, a value moved onto the grid —
  is kept on a tie with `compare --neutral-ok`: nothing lost and nothing worse. It is logged
  as a tie, so the log says which steps the panel saw and which only the rules did.
- **One idea per step.** A small change is clear to judge and cheap to undo.
- **Held-out scenes** (`holdout = true`) are pictured and judged, but their findings are not
  given to whoever makes the change: a change that wins the visible scenes and loses a held-out
  one is fitting the judge, and `compare` rejects it.
- **What the climber may not touch:** `cases.toml`, `checklist.toml`, `brief.md`, `pair.md`,
  `run.py` and the lab's sample data. Changing them starts a new baseline.
- **Every attempt is logged**, kept or not, to `target/design-climb.jsonl`.
- **A person is the last judge.** Every few kept steps, look at the pictures.

## The regression gate

`just design-gate` pictures every scene from this checkout and compares the pictures pixel for
pixel with main's (`target/design/gate-main`, made with `just design-gate update` on main). A
picture that changed is listed with a before/after sheet, its region outlined, in
`target/design/gate/diff/`, and the gate fails: a visual change is one somebody meant. A
refactor (a role, a step, a theme method) is checked this way: no picture may move.
`just design-gate -- app-pr components` pictures only those scenes.

## Adding a scene

A scene is a lab view: add the view under `crates/desktop/src/app/lab/` (a free function over
plain data, the way `components.rs` is), then an entry to `cases.toml` with its `source`. A
screen the lab cannot draw yet goes under `[[missing]]`; it costs coverage until it is drawn.

## What it cannot see yet

- **Text alignment.** The pixel lint finds box edges, not where text starts (a glyph's own side
  bearing moves that by a pixel). Exact text positions need the lab to write out its layout —
  each element's bounds and font — next to each picture; that is the next piece.
- **Hover and motion.** Pictures are still; the components scene shows the fills hover and
  selection put on rows instead.
- **The Mac's own fonts.** Captures are Linux at scale 1: the system UI font and Menlo are
  stand-ins, so a judgement about a glyph's shape is not one about the Mac.
