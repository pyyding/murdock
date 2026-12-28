import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CAPS = {"CONTEXT.md": 4096, "AGENTS.md": 5632}


class FirstRead(unittest.TestCase):
    def test_the_pages_read_first_stay_short(self):
        for name, cap in CAPS.items():
            size = len((ROOT / name).read_bytes())
            with self.subTest(name):
                self.assertLessEqual(
                    size, cap, f"{name} is {size} bytes, over its {cap}: move what is not a hard rule to docs/"
                )


if __name__ == "__main__":
    unittest.main()
