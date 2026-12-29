#!/bin/sh
set -e
cd "$(git -C "$(dirname "$0")/.." rev-parse --show-toplevel)"
found=$(python3 - <<'PY'
import pathlib, re
FADE = re.compile(r"\bt\.[a-z_]+\.opacity\(")
LAYER = re.compile(r"\.with_priority\([0-9]")
REVEAL = re.compile(r"group_hover\([^;]*?\|\w+\| \{?\s*\w+\s*\.(visible\(|opacity\(1)")
SCROLL = re.compile(r"\.overflow_([xy]_)?scroll\(\)")
HUNG = re.compile(r"\banchored\(\)|\.(top|bottom)_full\(\)|mouse_position\(\)|\bev\.position\(\)|with_priority\([\w:]*popup::LAYER")
SHADOW = re.compile(r"\.shadow(_\w+)?\(")
TOOLTIP = re.compile(r"\.tooltip\(\s*(move\s*)?\||\.on_hover\([^;]*(tip|card)", re.I)
WHOLE = re.compile(r"\bload_directory\(|directory::(catalog|repositories|workspaces)\(")
GREEN_ACTION = re.compile(r"\.(when_)?tone\(.*Tone::Success")
FIELD = re.compile(r"\b(InputState|TextareaState|EditorState|Input|Textarea|Editor)::new\(|\.on_context_menu\(")
OUTSIDE = re.compile(r"\.on_(mouse_down_out|press_outside)\(")
HELD = re.compile(r"\.pressed_button\b|\.dragging\(\)")
# A Tab loop or a dialog made by hand.
BY_HAND = re.compile(r"\bfocus_(next|prev)\(|\.tab_index\(|with_priority\((crate::)?layer::(DIALOG|OVER_DIALOG|INTERRUPT)\)")
# A state's dot made by hand.
DOT = re.compile(r"\b(size|w)\(px\(6\.\)\).*\.rounded_full\(\)")
# A picture of a file that nothing ever lets go of.
PICTURE = re.compile(r"(?<![\w.:])(gpui::)?img\((?!\")")
HOLDS = ("src/pictures.rs", "src/icon.rs", "app/film.rs")
# A card hung by hand, which nothing makes scroll where the window has no room for it.
HANGS = re.compile(r"\.hang(_at)?\(")
# "3 file(s)": the reader is left to pick the word.
EITHER = re.compile(r"\{[\w.:]*\} [\w ]*\w\((s|es|ies)\)")
GIVES_BACK = re.compile(r"window\.focus\(&(self|this|m|main)\.focus\b")
# A line on a page: any one-sided border, or a fill one or two pixels thin, by number or by a constant
# stretched along a side. Pages draw lines through crate::rule alone, for one of its reasons.
RULE = re.compile(r"\.border_[tblrxy](_\w+)?\(|\b[wh]_px\(\)|\b[wh]\(px\((0?\.5|1|1\.0?|2|2\.0?)\)\)")
THIN = re.compile(r"\b[wh]\(px\([A-Z][A-Z0-9_]*\)\).*\.bg\(|\.bg\(.*\b[wh]\(px\([A-Z][A-Z0-9_]*\)\)")
STRETCHED = re.compile(r"\b[wh]_full\(\)|\b(top|bottom|left|right)_0\(\)")
PAGE = (
    "/app/detail/", "/page/", "app/media.rs",
    "app/people.rs", "app/comments.rs", "app/threads.rs", "app/writing.rs", "app/review.rs", "app/tables.rs",
    "app/stackcard.rs", "app/t3hand.rs", "app/composer.rs",
)
# Drawn inside the code. A button or a pill reads the palette itself, and there it is the code's.
CODE = ("src/change.rs", "src/find.rs", "src/page/lines.rs", "src/page/tabs.rs", "src/page/ide.rs",
    "src/page/tree.rs", "src/page/explorer.rs")
PAINTS_ITSELF = re.compile(r"\b(button|pill)\(")
SPACE = re.compile(r"\.(p|px|py|pt|pb|pl|pr|m|mx|my|mt|mb|ml|mr|gap|gap_x|gap_y)\(px\(-?[0-9]")
# A sentence put in an element as it is: a person can see it and cannot copy it.
SENTENCE = re.compile(r"""(?:\.child\(|\bmeta\(\s*\w+,)\s*(?:SharedString::from\(\s*)?(?:format!\(\s*)?"(?:[^"\\\s]*[\w{][^"\\\s]*\s+){3,}[^"\\\s]""")
# A key bound outside the one table, or heard by itself. Those that may: a field and what holds the keyboard while it
# is up, whose keys are the kit's, and an artifact's page, which gets every key.
BINDS = re.compile(r"\bKeyBinding::(new|load)\(")
BIND_HERE = ("src/keys.rs", "src/keys/laws.rs", "kit/src/field.rs")
HEARS = re.compile(r"\bkeystroke\.key\b|\bkey\.key\b|\bkeystroke\.modifiers\b")
HEAR_HERE = ("kit/src/control.rs", "kit/src/dialog.rs", "kit/src/drag.rs", "kit/src/menu.rs", "kit/src/order.rs",
    "src/held.rs", "app/mod.rs", "app/review.rs", "/artifact_page/keys.rs", "/artifact_page/drawn.rs", "/artifact_page/inline.rs")
SAYS_KEY = re.compile(r"keys::(primary|pretty)\(")
SAY_HERE = ("src/ui.rs", "src/field.rs", "app/mod.rs", "app/repo_row.rs", "app/selector.rs", "src/keys/laws.rs")
WRITTEN_KEY = re.compile(r'"[^"]*(\b(Ctrl|Alt|Super)\+|[\u2318\u2325\u2303]\w|\b(secondary|cmd|ctrl)-[a-z\d\[\]=,])')
out = []
for p in sorted(pathlib.Path("crates").rglob("src/**/*.rs")):
    for i, line in enumerate(p.read_text().splitlines()):
        if EITHER.search(line):
            out.append(f"{p}:{i + 1}: {line.strip()}  (say the word for the number: murdock_core::text::plural)")
DRAWN = [*pathlib.Path("crates/desktop/src").rglob("*.rs"), *pathlib.Path("crates/desktop/kit/src").rglob("*.rs")]
for p in sorted(DRAWN):
    s = str(p)
    lines = p.read_text().splitlines()
    tested = next((i for i, l in enumerate(lines) if re.match(r"(pub(\(\w+\))? )?mod \w+ \{", l) and "cfg(test)" in lines[i - 1]), len(lines))
    for i, line in enumerate(lines[:tested]):
        if line.lstrip().startswith("//"):
            continue
        if BINDS.search(line) and not s.endswith(BIND_HERE):
            out.append(f"{s}:{i + 1}: {line.strip()}  (a key is bound in the table of src/keys.rs, for a Mac and for Linux)")
        if HEARS.search(line) and not (s.endswith(HEAR_HERE) or any(h in s for h in HEAR_HERE)):
            out.append(f"{s}:{i + 1}: {line.strip()}  (a key is an act of src/keys.rs; the kit's own are heard in the kit)")
        if SAYS_KEY.search(line) and not s.endswith(SAY_HERE):
            out.append(f"{s}:{i + 1}: {line.strip()}  (say the key of an act: .shortcut(NAME), or app::pressing(NAME))")
        if "/lab/" not in s and not s.endswith(("src/keys.rs", "src/keys/laws.rs", "kit/src/field.rs")) and not re.search(r"simulate|\.keys\(\"|-click", line) and WRITTEN_KEY.search(line):
            out.append(f"{s}:{i + 1}: {line.strip()}  (a key in words comes from the table: app::pressing(NAME))")
    # The command line has no page.
    if "/cli/" not in s and not s.endswith(("app/tabs.rs", "app/refresh_keeps.rs")):
        for i, line in enumerate(lines):
            if ".review_git()" in line:
                out.append(f"{s}:{i + 1}: {line.strip()}  (a page's files are in Main::page_git: a branch has a worktree of its own)")
    if not s.endswith("kit/src/field.rs"):
        for i, line in enumerate(lines):
            if FIELD.search(line) and not line.lstrip().startswith("//"):
                out.append(f"{s}:{i + 1}: {line.strip()}  (a text field is murdock_kit::field::TextField)")
            if OUTSIDE.search(line) and not line.lstrip().startswith("//") and not s.endswith("kit/src/popup.rs") and not ("on_press" in line and "// not a menu:" in "\n".join(lines[max(0, i - 4) : i])):
                out.append(f"{s}:{i + 1}: {line.strip()}  (what a press closes is hung by crate::popup, which keeps the press; else on_press_outside and // not a menu:)")
    for i, line in enumerate(lines):
        if HELD.search(line) and not s.endswith(("kit/src/drag.rs", "kit/src/edge.rs")):
            out.append(f"{s}:{i + 1}: {line.strip()}  (a drag begins with crate::drag, and Escape puts it back; ask drag::over or drag::hovers)")
        if (drawn := PICTURE.search(line)) and (drawn[1] or "pictures::img" not in "\n".join(lines)) and "/lab/" not in s and not s.endswith(HOLDS):
            out.append(f"{s}:{i + 1}: {line.strip()}  (a picture in a file is crate::pictures::img, which lets go of it)")
        if DOT.search(line):
            out.append(f"{s}:{i + 1}: {line.strip()}  (a dot is crate::ui::dot, and one not there yet ui::hollow)")
        if BY_HAND.search(line) and not s.endswith(("kit/src/dialog.rs", "kit/src/control.rs")):
            out.append(f"{s}:{i + 1}: {line.strip()}  (a dialog is crate::ui::modal, and Tab is murdock_kit::dialog::step, which goes round in it)")
        if GIVES_BACK.search(line) and not s.endswith(("kit/src/field.rs", "app/keyboard.rs", "artifact_page/drawn.rs")) and "keyboard.lost()" not in lines[i - 1] and not any(re.match(r"mod \w+ \{|pub(\(\w+\))? mod tests \{", l) for l in lines[:i]):
            out.append(f"{s}:{i + 1}: {line.strip()}  (what opens over the page is a Layer and app/keyboard.rs gives the keyboard back; a field of the page ends with leave_field)")
    if "/app/lab/" in s or s.endswith("src/typo.rs") or "src/theme" in s:
        continue
    for i, line in enumerate(lines):
        if HANGS.search(line) and "/kit/" not in s and not s.endswith(("src/menu.rs", "src/ui.rs")):
            out.append(f"{s}:{i + 1}: {line.strip()}  (a card is crate::ui::popover or hover_card, which scroll where the window is too small)")
    whole = p.read_text()
    for m in SENTENCE.finditer(whole):
        i = whole.count("\n", 0, m.start())
        if "// pressed:" not in "\n".join(lines[max(0, i - 2) : i + 1]):
            out.append(f"{s}:{i + 1}: {lines[i].strip()}  (what is read is select::read, so it can be copied, and a heading or a count is select::label; a button's or a row's words say // pressed: what is)")
    for i, line in enumerate(lines):
        if line.lstrip().startswith("//"):
            continue
        if not s.endswith("src/menu.rs"):
            if ".bg(t.elevated)" in line:
                near = "\n".join(lines[max(0, i - 14) : i + 8])
                if ".occlude()" in near and "// not a menu:" not in "\n".join(lines[max(0, i - 16) : i]):
                    out.append(f"{s}:{i + 1}: {line.strip()}  (what is raised stands on crate::ui::raised; else say // not a menu:)")
                    continue
        if SHADOW.search(line) and not s.endswith("kit/src/popup.rs") and "// raised:" not in "\n".join(lines[max(0, i - 2) : i + 1]):
            out.append(f"{s}:{i + 1}: {line.strip()}  (what is raised stands on crate::ui::raised, or // raised: what else it is)")
            continue
        if TOOLTIP.search(line):
            out.append(f"{s}:{i + 1}: {line.strip()}  (a tooltip is crate::ui::Tips, and a card that comes with the pointer crate::hover::Hover)")
            continue
        if SCROLL.search(line) and not s.endswith("src/scroll.rs") and "// scrolls:" not in "\n".join(lines[max(0, i - 2) : i + 1]):
            out.append(f"{s}:{i + 1}: {line.strip()}  (crate::scroll::y, x or both, or // scrolls: why not)")
            continue
        if HUNG.search(line) and not s.endswith("kit/src/popup.rs") and "// by hand:" not in "\n".join(lines[max(0, i - 4) : i + 1]):
            out.append(f"{s}:{i + 1}: {line.strip()}  (crate::popup places it, or // by hand: what it is)")
            continue
        if WHOLE.search(line) and ("/settings/" in s or s.endswith(("app/setup.rs", "app/onboarding.rs"))):
            out.append(f"{s}:{i + 1}: {line.strip()}  (load_checkouts reads the disk, search_hosts asks on a press)")
            continue
        if GREEN_ACTION.search(line) and not any(re.search(r"\bmod tests\s*\{", l) for l in lines[:i]):
            out.append(f"{s}:{i + 1}: {line.strip()}  (green says what happened, not what to press: accent, warning or danger)")
            continue
        if any(k in s for k in PAGE) and (RULE.search(line) or (THIN.search(line) and STRETCHED.search(line))):
            out.append(f"{s}:{i + 1}: {line.strip()}  (space parts a page's sections; draw a line with crate::rule for one of its Parts)")
            continue
        if LAYER.search(line):
            out.append(f"{s}:{i + 1}: {line.strip()}  (take a layer from crate::layer)")
            continue
        if "group_hover(" in line and REVEAL.search("\n".join(lines[i : i + 5])) and not s.endswith("src/reveal.rs") and "// harmless:" not in "\n".join(lines[max(0, i - 2) : i + 1]):
            out.append(f"{s}:{i + 1}: {line.strip()}  (crate::reveal::over, or // harmless: why a stray press is)")
            continue
        if s.endswith(CODE) and PAINTS_ITSELF.search(line) and "fn " not in line and ".on_code()" not in "\n".join(lines[i : i + 6]):
            out.append(f"{s}:{i + 1}: {line.strip()}  (it stands in the code: .on_code())")
            continue
        sized = "text_size(px(" in line
        spaced = SPACE.search(line)
        faded = FADE.search(line) and not any(re.search(r"\bmod tests\s*\{", l) for l in lines[:i])
        if not (sized or spaced or faded):
            continue
        above = "\n".join(lines[max(0, i - 2) : i + 1])
        fn_above = next((lines[j - 1] for j in range(i, -1, -1) if lines[j].lstrip().startswith(("fn ", "pub fn ", "pub(crate) fn ", "pub(super) fn "))), "")
        if any(m in above or m in fn_above for m in ("// glyph:", "// scale:", "// grid:", "// tone:")):
            continue
        out.append(f"{s}:{i + 1}: {line.strip()}")
print("\n".join(out))
PY
)
if [ -n "$found" ]; then
  echo "design ratchet: a value written by hand; use a role, a step, or say why (// glyph:, // scale:, // grid:):" >&2
  echo "$found" >&2
  exit 1
fi

OLD_ID="git$(printf gut)"
found="$(git grep -in "$OLD_ID" -- .; git ls-files | grep -i "$OLD_ID")" || true
if [ -n "$found" ]; then
  echo "the old name is written nowhere:" >&2
  echo "$found" >&2
  exit 1
fi
