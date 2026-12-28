import json
import re
import unittest

import icons

RUN = "run scripts/icons.py"


class OneIcon(unittest.TestCase):
    def test_every_copy_of_the_icon_is_the_current_one(self):
        for copy, of in icons.COPIES.items():
            with self.subTest(copy):
                same = (icons.ROOT / copy).read_bytes() == (icons.ROOT / of).read_bytes()
                self.assertTrue(same, f"{copy} is not {of}: {RUN}")
        for out, draw in icons.DRAWINGS.items():
            with self.subTest(out):
                self.assertEqual((icons.ROOT / out).read_text(), draw(), RUN)
        page = (icons.ROOT / icons.LAUNCH).read_text()
        self.assertEqual(page, icons.launch(page), RUN)

    def test_every_picture_was_drawn_from_the_current_drawing(self):
        self.assertEqual(json.loads(icons.DRAWN.read_text()), icons.drawn(), RUN)

    def test_the_phone_shows_only_copies_of_the_icon(self):
        app = (icons.ROOT / "apps/mobile/app.json").read_text()
        shown = {f"apps/mobile/{p}" for p in re.findall(r"assets/[\w.-]+", app)}
        self.assertTrue(shown)
        self.assertLessEqual(shown, icons.COPIES.keys())


if __name__ == "__main__":
    unittest.main()
