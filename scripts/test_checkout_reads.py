import re
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SRC = REPO / "crates/core/src"
# A pull request can commit a link to a file that never ends, and a bare read of it fills the memory.
BARE = re.compile(r"\b(?:fs|trace)::read(?:_to_string)?\(|\bFile::open\(")
TESTS = re.compile(r"^#\[cfg\((?:all\()?test\b.*\]\n(?:#\[.*\]\n)*mod \w+ \{\n.*?^\}\n", re.M | re.S)
ONLY_TESTS = ("tests.rs", "parity.rs")
# How many bare reads a file may have: of what the app keeps, of the system's files, or of a file the person picked.
MAY = {
    "intel/deps/archive.rs": 2, "intel/deps/library.rs": 1, "intel/deps/mod.rs": 1, "intel/exact/family.rs": 3,
    "intel/exact/session.rs": 1, "intel/exact/tool.rs": 3, "intel/exact/yes.rs": 1, "intel/framework.rs": 3,
    "intel/listed.rs": 5, "intel/pack.rs": 1, "intel/ready.rs": 2, "intel/taught.rs": 1, "review/kept_files.rs": 2,
    "review/attachments.rs": 2, "review/drawn.rs": 1, "review/library.rs": 1, "review/private.rs": 3, "review/viewed.rs": 1,
    "review/words.rs": 1,
}


class CheckoutReads(unittest.TestCase):
    def test_a_file_of_the_checkout_is_read_through_the_guard(self):
        found = {}
        for folder in ("intel", "review"):
            for path in sorted((SRC / folder).rglob("*.rs")):
                if n := len(BARE.findall(TESTS.sub("", path.read_text()))) if path.name not in ONLY_TESTS else 0:
                    found[str(path.relative_to(SRC))] = n
        self.assertEqual(found, MAY, "read a file of the checkout with intel::deps::plain; count only what is none in MAY")

    def test_a_file_as_it_is_on_disk_is_shown_through_the_guard(self):
        body = re.search(r"pub fn show_file\(.*?\n    \}\n", (SRC / "git/mod.rs").read_text(), re.S)
        self.assertNotRegex(body[0], BARE)


if __name__ == "__main__":
    unittest.main()
