import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
import laws

LAWS = """use proptest::prelude::*;

fn shared() {}

proptest! {
    #![proptest_config(oracle::config())]

    /// What it says.
    #[test]
    fn first(a in 0..3) {
        body(a);
    }

    #[test]
    fn second(open: bool) {
        body(open);
    }
}

#[test]
fn plain() {
    body(1);
}

#[test]
fn runner() {
    TestRunner::new(config).run(&any(), |a| Ok(body(a)));
}

#[test]
fn closure() {
    proptest!(config, |(a in any())| { body(a) });
}
"""
SOURCE = "fn product() {}\n\n#[cfg(test)]\nmod tests {\n" + "".join(f"    {row}\n" if row else "\n" for row in LAWS.split("\n")) + "}\n"
EVERY = ["first", "second", "runner", "closure"]


class Laws(unittest.TestCase):
    def after(self, path, was, now):
        with tempfile.TemporaryDirectory() as at:
            git = lambda *a: subprocess.run(["git", *a], cwd=at, check=True, capture_output=True, text=True).stdout.strip()
            git("init", "-q")
            trees, file = [], Path(at, path)
            file.parent.mkdir(parents=True)
            for text in (was, now):
                file.write_text(text) if text is not None else file.unlink(missing_ok=True)
                git("add", "-A")
                trees.append(git("write-tree"))
            return laws.of_change(at, *trees)

    def test_a_file_of_tests_that_changed_gives_its_laws_and_no_plain_test(self):
        path = "crates/core/tests/oracle_x.rs"
        self.assertEqual(self.after(path, None, LAWS), {path: EVERY})
        self.assertEqual(self.after(path, LAWS, LAWS.replace("body(open)", "body(!open)")), {path: EVERY})
        self.assertEqual(self.after(path, LAWS, LAWS), {})
        self.assertEqual(self.after(path, LAWS, None), {})
        self.assertEqual(self.after(path, None, "#[test]\nfn plain() {\n}\n"), {})

    def test_a_line_taken_out_below_a_comment_counts(self):
        path = "crates/core/tests/oracle_x.rs"
        self.assertEqual(self.after(path, LAWS.replace("        body(a);", "        // Why.\n        assume(a);\n        body(a);"), LAWS.replace("        body(a);", "        // Why.\n        body(a);")), {path: EVERY})

    def test_in_a_source_file_only_its_tests_count(self):
        path = "crates/core/src/x.rs"
        self.assertEqual(self.after(path, SOURCE, SOURCE.replace("fn product() {}", "fn product() { more() }")), {})
        self.assertEqual(self.after(path, SOURCE, SOURCE.replace("body(open)", "body(!open)")), {path: EVERY})

    def test_a_source_file_that_is_all_tests_counts_from_its_first_line(self):
        path = "crates/desktop/src/app/x_keeps.rs"
        self.assertEqual(self.after(path, LAWS, LAWS.replace("fn shared() {}", "fn shared() { more() }")), {path: EVERY})
        self.assertEqual(self.after(path, "// Once.\n" + LAWS, LAWS), {path: EVERY})

    def test_every_law_of_the_repository_is_seen(self):
        # A form this does not read would be a law that is never run again.
        unseen, before = [], []
        for path in (ROOT / "crates").rglob("*.rs"):
            text = path.read_text()
            name = str(path.relative_to(ROOT))
            if "target" in path.parts or not re.search(r"^[^/\n]*(?:\bproptest!|\bTestRunner::)", text, re.M):
                continue
            # It draws for the laws of other files, and has none.
            if not laws.within(text) and name != "crates/core/tests/world/campaign.rs":
                unseen.append(name)
            first = text.split("\n")[: max(0, laws.tests_from(name, text) - 1)]
            before += [f"{name}: {law}" for law in laws.within("\n".join(first))]
        self.assertEqual(unseen, [], "scripts/laws.py finds no law in these")
        self.assertEqual(before, [], "these stand over what scripts/laws.py takes for the tests of their file")


if __name__ == "__main__":
    unittest.main()
