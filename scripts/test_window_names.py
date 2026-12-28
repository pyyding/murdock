"""A recipe or a script presses what is on the window by its name (`headless.sh press`, scripts/window-names.py). A
spot written down is wrong after the next change of the layout, and the click then lands on nothing unsaid."""

import re
import runpy
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

REPO = Path(__file__).resolve().parent.parent
TOOL = runpy.run_path(str(Path(__file__).with_name("window-names.py")))
pick = TOOL["pick"]
SPOT = re.compile(r"\b(?:click|hover|move|mousemove)\s+\d+\s+\d+")
HELD = [".claude/skills/verify-murdock/features/*.md", "scripts/*-shots.sh"]


class Names(unittest.TestCase):
    def test_a_name_means_the_whole_one_before_one_that_begins_so_and_never_a_part_of_one(self):
        things = [("Approve and send 1 comment", 1), ("Approve", 2), ("#3, Dates, approved", 3), ("#3, Dates, open", 4)]
        for name, want in [("Approve", [2]), ("Approve and", [1]), ("#3, ", [3, 4]), ("approve", []), ("Dates", [])]:
            with self.subTest(name):
                self.assertEqual([at for _, at in pick(things, name)], want)

    def test_a_window_redrawn_while_it_is_read_is_read_again_and_not_used_by_half(self):
        class Redrawn(Exception):
            pass

        def node(said, children=()):
            def child(i):
                if isinstance(children[i], Exception):
                    raise children[i]
                return children[i]

            at = SimpleNamespace(x=0, y=0, width=10, height=10)
            return SimpleNamespace(
                get_child_count=lambda: len(children),
                get_child_at_index=child,
                get_name=lambda: said,
                get_role=lambda: "button",
                get_process_id=lambda: 7,
                get_component_iface=lambda: SimpleNamespace(get_extents=lambda _: at),
            )

        for left, want in [([Redrawn()], []), ([], [("Details", (5, 5))])]:
            desktop = node("", [node("app", [node("Details"), *left])])
            atspi = SimpleNamespace(
                init=lambda: None,
                get_desktop=lambda _, it=desktop: it,
                Role=SimpleNamespace(FRAME="frame"),
                CoordType=SimpleNamespace(WINDOW=1),
            )
            glib = SimpleNamespace(Error=Redrawn, LogLevelFlags=SimpleNamespace(LEVEL_WARNING=1), log_set_handler=lambda *_: None)
            made_up = {
                "gi": SimpleNamespace(require_version=lambda *_: None),
                "gi.repository": SimpleNamespace(Atspi=atspi, GLib=glib),
            }
            with self.subTest(left=left), mock.patch.dict(sys.modules, made_up):
                self.assertEqual(TOOL["on_window"](7, (100, 100)), want)

    def test_no_recipe_names_a_spot(self):
        files = [path for held in HELD for path in sorted(REPO.glob(held))]
        self.assertGreater(len(files), 15, "the recipes are somewhere else now")
        found = [
            f"{path.relative_to(REPO)}:{n}: {line.strip()[:120]}"
            for path in files
            for n, line in enumerate(path.read_text().splitlines(), 1)
            if SPOT.search(line)
        ]
        self.assertEqual(found, [], "press it by its name: `vm press NAME`, `headless.sh press NAME`")


if __name__ == "__main__":
    unittest.main()
