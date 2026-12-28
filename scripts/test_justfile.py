import unittest
from pathlib import Path

JUSTFILE = Path(__file__).resolve().parent.parent / "justfile"


class Justfile(unittest.TestCase):
    def test_a_recipe_takes_its_arguments_as_they_were_given(self):
        # `just x type 'release/*'` once typed the checkout's files: {{args}} is pasted into a line the shell reads.
        lines = [line for line in JUSTFILE.read_text().splitlines() if not line.startswith("#")]
        self.assertIn("set positional-arguments", lines)
        self.assertEqual([line for line in lines if "{{" in line], [], 'write "$@" or "$1"')
