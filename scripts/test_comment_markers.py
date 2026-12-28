import re
import subprocess
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SICKO = ".claude/agents/comment-sicko.md"
# A marker as a check spells it: a string that opens with `// word:`.
MARKER = re.compile(r"""["'](// [a-z][a-z ]*:)""")


class CommentMarkers(unittest.TestCase):
    def test_the_comment_killer_keeps_every_marker_a_check_reads(self):
        files = subprocess.run(
            ["git", "ls-files", "scripts", "crates/*/tests", "crates/ratchet/src", "apps/mobile/lint"],
            cwd=REPO, capture_output=True, text=True, check=True,
        ).stdout.splitlines()
        markers = {m for f in files if (REPO / f).is_file() and not (REPO / f).is_symlink()
                   for m in MARKER.findall((REPO / f).read_text(errors="replace"))}
        self.assertLessEqual({"// glyph:", "// not a menu:", "// recursion:"}, markers, "the pattern finds nothing any more")
        kept = (REPO / SICKO).read_text()
        lost = sorted(m for m in markers if f"`{m}`" not in kept)
        self.assertEqual(lost, [], f"name them in {SICKO} and .claude/pstack-install.py, or /no-comments deletes them")


if __name__ == "__main__":
    unittest.main()
