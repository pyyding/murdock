"""What the draft job signs and sends: each machine's own files, and nothing that came along with them."""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path

import files
import flow

GIVEN = [
    "linux/0.2.0/murdock-0.2.0-linux-x86_64.tar.gz", "macos/0.2.0/Murdock-0.2.0.dmg",
    "macos/0.2.0/murdock-0.2.0-macos.tar.gz", "macos/0.2.0/murdock-0.2.0-macos.archs",
]


class Files(unittest.TestCase):
    def take(self, *more, without=(), empty=()):
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stdout(io.StringIO()):
            given, out = Path(tmp, "in"), Path(tmp, "out")
            for name in [n for n in GIVEN if n not in without] + [*more]:
                (given / name).parent.mkdir(parents=True, exist_ok=True)
                (given / name).write_text("" if name in empty else name)
            try:
                files.take(given, "0.2.0", out)
            except flow.Refused as e:
                self.assertFalse(out.exists(), "some were taken")
                return str(e)
            return {p.name: p.read_text() for p in out.iterdir()}

    def test_what_both_machines_made_is_taken(self):
        self.assertEqual(self.take(), {Path(n).name: n for n in GIVEN})

    def test_a_stray_a_missing_and_a_doubled_file_each_stop_it(self):
        for stray in [
            "linux/0.2.0/x.sh", "linux/0.2.0/.hidden", "macos/0.2.0/manifest.json", "other/0.2.0/a", "a", "linux/0.1.0/murdock-0.1.0-linux-x86_64.tar.gz",
            # A file of one machine that the other brought as well.
            "linux/0.2.0/Murdock-0.2.0.dmg", "macos/0.2.0/murdock-0.2.0-linux-x86_64.tar.gz",
        ]:
            self.assertEqual(self.take(stray), f"{stray} is not one of the files a release has")
        for name in GIVEN:
            self.assertEqual(self.take(without=[name]), f"{name} is missing")
            self.assertEqual(self.take(empty=[name]), f"{name} is no plain file, or an empty one")
