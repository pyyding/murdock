import re
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import licences as li

MIT = "MIT License\n\nCopyright (c) Somebody\n"
GPL = "                    GNU GENERAL PUBLIC LICENSE\n                       Version 2, June 1991\n"


class Licences(unittest.TestCase):
    def crate(self, name="x", licence="MIT", repository="https://h/x", version="1.0.0", authors=(), **files):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        for file, text in files.items():
            at = Path(tmp.name, file.replace("__", "/"))
            at.parent.mkdir(parents=True, exist_ok=True)
            at.write_text(text)
        return {"name": name, "version": version, "license": licence, "repository": repository, "authors": list(authors), "manifest_path": f"{tmp.name}/Cargo.toml"}

    def test_an_expression_is_met_by_any_side_of_or_and_every_side_of_and(self):
        for yes in ["MIT", "GPL-3.0 OR MIT", "MIT/GPL-3.0", "(MIT OR GPL-2.0) AND ISC", "Apache-2.0 WITH LLVM-exception", "MIT OR GPL-2.0 AND GPL-3.0"]:
            self.assertTrue(li.allowed(yes), yes)
        for no in ["GPL-3.0", "MIT AND GPL-3.0", "(MIT OR ISC) AND MPL-2.0", "GPL-2.0 WITH Classpath-exception-2.0", "", None, "SEE LICENSE IN x", "(MIT", "MIT)"]:
            self.assertFalse(li.allowed(no), no)

    def test_a_crate_under_a_licence_nobody_allowed_fails(self):
        self.assertIn("x is under AGPL-3.0", li.crate_problems([self.crate(licence="AGPL-3.0", LICENSE="AGPL")], [])[0])
        self.assertIn("no licence it names", li.crate_problems([self.crate(licence=None, LICENSE=MIT)], [])[0])

    def test_a_crate_that_says_mit_over_a_copyleft_part_fails(self):
        crate = self.crate(LICENSE=MIT, vendored__COPYING=GPL)
        self.assertIn("a licence file in it is copyleft", li.crate_problems([crate], [crate])[0])

    def test_a_text_in_a_licences_folder_counts_whatever_its_name(self):
        crate = self.crate(LICENSE=MIT, **{"vendored__LICENSES__Two.txt": GPL})
        self.assertIn("a licence file in it is copyleft", li.crate_problems([crate], [crate])[0])

    def test_the_notices_say_what_a_licence_that_asks_more_asks(self):
        crate = self.crate(licence="MPL-2.0", LICENSE=MIT)
        with mock.patch.object(li, "ASKED", {"x": ("MPL-2.0", "why", "The source: here", "")}):
            self.assertIn("crates/x/1.0.0\n    The source: here\n", li.notices([crate], [crate], []))

    def test_a_licence_that_asks_for_no_notice_has_a_line_that_says_so(self):
        crates = [self.crate("a", licence="CC0-1.0", LICENSE="CC0"), self.crate("b", LICENSE=MIT)]
        self.assertEqual(re.findall(r"  (\w) [^\n]*\n    It asks for no notice", li.notices(crates, crates, [])), ["a"])

    def test_the_half_of_a_choice_not_taken_is_left_out(self):
        crate = self.crate(licence="MIT OR GPL-2.0-only", LICENSE=MIT, COPYING=GPL)
        self.assertEqual(li.crate_texts(crate, [crate]), [MIT])

    def test_a_crate_without_a_text_takes_its_repository_s_or_names_its_authors(self):
        bare, beside = self.crate("a-b"), self.crate("a", LICENSE=MIT)
        self.assertEqual(li.crate_texts(bare, [bare, beside]), [MIT])
        alone = self.crate(repository="https://h/y", authors=["Ann <ann@h>", "Bo"])
        self.assertIn("Copyright (c) Ann, Bo\n", li.crate_texts(alone, [alone, beside])[0])
        self.assertIn("no licence text", li.crate_problems([self.crate(licence="Zlib")], [])[0])

    def test_an_asset_nobody_named_fails(self):
        bad = li.asset_problems([*(f for a in li.ASSETS for f in a[4]), f"{li.ICONS}/rocket.svg", "crates/core/font.ttf"], li.ASSETS)
        self.assertEqual([b.split(":")[0] for b in bad], [f"{li.ICONS}/rocket.svg", "crates/core/font.ttf"])

    def test_a_phone_package_fails_unless_it_only_builds_the_app(self):
        lock = {"packages": {"": {}, "node_modules/a": {"license": "GPL-3.0"}, "node_modules/b": {"license": "GPL-3.0", "dev": True}, "node_modules/c/node_modules/lightningcss-linux": {"license": "MPL-2.0"}}}
        self.assertEqual([b.split(" ")[0] for b in li.phone_problems(lock)], ["a"])

    def test_a_text_stands_once_under_all_it_covers(self):
        crates = [self.crate("a", LICENSE=MIT), self.crate("b", LICENSE=MIT.replace("\n", "\n  "))]
        said = li.notices(crates, crates, [])
        self.assertEqual(said.count("Copyright (c) Somebody"), 1)
        self.assertIn("  a 1.0.0, MIT, https://crates.io/crates/a/1.0.0\n  b 1.0.0, MIT,", said)

    def test_an_answer_takes_the_question_away(self):
        asked = {"a": ("MPL-2.0", "why", "said", ""), "b": ("MPL-2.0", "why", "said", "yes")}
        with mock.patch.object(li, "ASKED", asked), mock.patch("builtins.print") as said:
            li.main(["undecided"])
        self.assertEqual(said.call_args.args, ("a, MPL-2.0: why",))


if __name__ == "__main__":
    unittest.main()
