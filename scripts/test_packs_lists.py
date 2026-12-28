import re
import unittest

from by_path import load

pl = load("packs-lists.py")


def flat(query):
    return re.sub(r"\s+", " ", query).strip()


class Spelled(unittest.TestCase):
    """Law: every declaration a query has is still there, of a kind our reader knows, with a name beside it."""

    def test_the_name_alone_becomes_the_name_of_what_it_stands_in(self):
        self.assertEqual(flat(pl.spelled("(rule (name) @definition.function)")), "(rule (name) @name) @definition.function")

    def test_what_our_reader_has_already_stays(self):
        query = "(rule name: (word) @name) @definition.function"
        self.assertEqual(flat(pl.spelled(query)), query)

    def test_several_in_one_pattern_are_each_their_own_name(self):
        said = flat(pl.spelled("(file [(a) @definition.function (b) @definition.type])"))
        self.assertEqual(said, "(file [(a) @name @definition.function (b) @name @definition.type])")

    def test_a_condition_asks_of_the_name_also_where_its_text_has_brackets(self):
        said = flat(pl.spelled('((word) @definition.function (#match? @definition.function "^(x|y)$"))'))
        self.assertEqual(said, '((word) @name @definition.function (#match? @name "^(x|y)$"))')

    def test_an_unknown_kind_is_a_constant_and_what_declares_nothing_goes(self):
        said = flat(pl.spelled('; (old) @definition.type\n(use) @reference.call\n(head (text) @definition.section) ; ")"\n"(" @x'))
        self.assertEqual(said, "(head (text) @name) @definition.constant")

    def test_every_query_of_the_list_keeps_all_its_declarations(self):
        for file in sorted((pl.LISTS / "helix").glob("*/tags.scm")):
            query = re.sub(r"(?m);.*$", "", file.read_text())
            said = pl.spelled(file.read_text())
            count = lambda text: len(re.findall(r"@definition\.", re.sub(r"\(#[^()]*\)", "", text)))
            self.assertEqual(count(said), count(query), file)
            self.assertLessEqual(set(re.findall(r"@definition\.([\w.-]+)", said)), pl.KINDS, file)
            self.assertEqual("@definition." in said, "@name" in said, file)


if __name__ == "__main__":
    unittest.main()
