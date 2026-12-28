import contextlib
import importlib.util
import io
import tempfile
import unittest
from pathlib import Path

from by_path import load

HAS = all(importlib.util.find_spec(m) for m in ("numpy", "PIL"))


@unittest.skipUnless(HAS, "requires NumPy and Pillow")
class DesignGate(unittest.TestCase):
    def gate(self, before, after):
        from PIL import Image

        run = load("../evals/design/run.py")
        with tempfile.TemporaryDirectory() as at, contextlib.redirect_stdout(io.StringIO()) as said:
            for side, size in (("base", before), ("new", after)):
                shots = Path(at, side, "shots")
                shots.mkdir(parents=True)
                Image.new("RGB", size, "#1c1c1e").save(shots / "list--mbp14--dark.png")
            try:
                run.diff(Path(at, "base"), Path(at, "new"))
            except SystemExit as stopped:
                return stopped.code, said.getvalue()
        return 0, said.getvalue()

    def test_a_picture_whose_size_changed_fails_it(self):
        for after in ((160, 110), (160, 90), (170, 100), (320, 200)):
            code, said = self.gate((160, 100), after)
            self.assertEqual((code, "list--mbp14--dark.png" in said), (1, True), f"{after}: {said}")

    def test_the_same_picture_passes_it(self):
        self.assertEqual(self.gate((160, 100), (160, 100)), (0, "no picture changed\n"))
