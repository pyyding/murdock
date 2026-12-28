"""A law that is switched off has an entry under Open in `docs/oracle.md`, and nothing else is.

Every `#[ignore]` names the title of its entry, and an entry names no test that runs: an entry that
was settled goes with its `#[ignore]`, so neither is forgotten. The tests in `*_live.rs` talk to a
real host and are run by hand. This reads the source, so it answers before anything is built;
`scripts/run-tests.py` holds what the test programs say they left out to the same rule."""

import re
import runpy
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUN = runpy.run_path(str(Path(__file__).with_name("run-tests.py")))
PAGE, titles, forgotten = RUN["PAGE"], RUN["titles"], RUN["forgotten"]
IGNORE = re.compile(
    r'#\[(?:cfg_attr\((?:[^"\]]|"[^"]*")*?,\s*)?ignore\b(?:\s*=\s*r?#*"((?:[^"\\]|\\.)*)"#*)?\s*\)?\s*\]'
)
TEST = re.compile(r"#\[test\]((?:\s*(?:#\[[^\n]*\]|//[^\n]*))*)\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)")


def problems(page, sources):
    """`sources` is each Rust file's text by path."""
    entries, bad, runs, off = titles(page), [], set(), set()
    for path, text in sources.items():
        live = path.endswith("_live.rs")
        for m in IGNORE.finditer(text):
            why = m.group(1) or ""
            if not live and not (PAGE in why and any(t in why for t in entries)):
                line = text.count("\n", 0, m.start()) + 1
                bad.append(f"{path}:{line}: #[ignore] names no entry under Open in {PAGE}: {why!r}")
        for m in TEST.finditer(text):
            (off if IGNORE.search(m.group(0)) else runs).add(m.group(2))
    for title, said in entries.items():
        for name in re.findall(r"`(?:\w+::)*(\w+)`", said):
            if name in runs - off:
                bad.append(f"{PAGE}, Open, {title!r}: {name} runs, so the entry is settled or names the wrong test")
        for name in re.findall(r"`(?:\w+::)*(\w+)`\)?,?\s+\(?ignored", said):
            if name not in runs | off:
                bad.append(f"{PAGE}, Open, {title!r}: there is no test {name}")
    return bad


def sources():
    return {str(p.relative_to(ROOT)): p.read_text() for p in (ROOT / "crates").rglob("*.rs") if "target" not in p.parts}


PAGE_OF = "# x\n\n## Open\n\n- **A thing\n  undecided** (2026-01-01) — Held by `file::law` (ignored).\n\n## Decided\n\n- **Old**\n"


def law(ignore):
    return {"crates/a/tests/file.rs": f"#[test]\n{ignore}\nfn law() {{}}\n"}


class OpenLaws(unittest.TestCase):
    def test_an_ignored_test_names_its_entry(self):
        self.assertEqual(problems(PAGE_OF, law('#[ignore = "docs/oracle.md, Open: A thing undecided"]')), [])
        for off in ("#[ignore]", '#[ignore = "slow"]', '#[ignore = "docs/oracle.md, Open: Old"]', "#[cfg_attr(unix, ignore)]",
                    '#[cfg_attr(target_os = "linux", ignore)]', '#[ignore = r"slow"]', '#[ignore = r#"slow"#]'):
            self.assertTrue(any("names no entry" in b for b in problems(PAGE_OF, law(off))), off)

    def test_what_a_program_left_out_names_its_entry(self):
        said = "test a::law ... ignored, {}\ntest b ... ok\n\ntest result: ok. 1 passed; 0 failed; 1 ignored"
        self.assertEqual(forgotten("file", said.format("docs/oracle.md, Open: A thing undecided"), PAGE_OF), [])
        self.assertEqual(forgotten("x_live", said.format("talks to it"), PAGE_OF), [])
        for off in (said.format("slow"), "test law ... ignored\n", "test law - should panic ... ignored\n"):
            self.assertEqual(len(forgotten("file", off, PAGE_OF)), 1, off)

    def test_a_live_host_is_asked_by_hand(self):
        live = {"crates/a/tests/x_live.rs": '#[test]\n#[ignore = "talks to it"]\nfn x() {}\n'}
        self.assertFalse(any("names no entry" in b for b in problems(PAGE_OF, live)))

    def test_an_entry_names_no_test_that_runs_or_is_gone(self):
        self.assertTrue(any("runs" in b for b in problems(PAGE_OF, law("// on"))))
        self.assertTrue(any("no test law" in b for b in problems(PAGE_OF, {})))

    def test_the_repository_passes(self):
        bad = problems((ROOT / PAGE).read_text(), sources())
        self.assertEqual(bad, [], "\n" + "\n".join(bad))


if __name__ == "__main__":
    unittest.main()
