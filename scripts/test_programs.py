import re
import subprocess
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
HELPER = "crates/core/tests/support/program.rs"
# Where the tests of a source file begin.
TESTS = re.compile(r"^\s*#\[cfg\((test|all\(test\b.*)\)\]\n\s*(pub(\(\w+\))? )?mod \w+ \{", re.M)
# Giving a file a mode that runs it, or one not written here. Reading one (`mode()`) is no gift.
RUNS = re.compile(r"(\b(from_mode|set_mode)|::mode|\.mode)\((?!\s*\)|&\w+\.permissions\(\))(?![^()]*\b0o[0246]+\))|[\"' ]chmod\b")
SAID = "// not started:"

# What came to git after 2.39, which many a Mac has, and `--deepen`, by which that one may cut a history shorter.
NEWER = re.compile(
    r"--ref-format|--merge-base=|ahead-behind:|--no-lazy-fetch|--deepen\b|for-each-ref[^;\]]*?--(exclude|start-after|include-root-refs)\b"
    r"|ls-remote[^;\]]*?--branches|worktree[^;\]]*?add[^;\]]*?--orphan|(\bgit (-\S+ \S+ )*|\")config(\", \"| )(set|get|unset|list)\b"
    r"|cherry-pick[^;\]]*?--empty\b|\bgit (-\S+ \S+ )*(replay|refs|backfill)\b|\"replay\", \"--|\"backfill\",|\"refs\", \"(migrate|verify|list|exists)\""
)
# Their own code falls back where git knows it not; their tests may not ask.
FALLS_BACK = {"crates/core/src/git/mod.rs", "crates/core/src/git/replay.rs", "scripts/run-tests.py"}


def newer(text):
    """The lines that ask git for something newer, comments apart."""
    code = "\n".join("" if re.match(r"\s*(//|#(?!\[))", line) else line for line in text.splitlines())
    return [code.count("\n", 0, m.start()) + 1 for m in NEWER.finditer(code)]


def found(name, text):
    """The lines of its tests that make a file a program."""
    begins = TESTS.search(text)
    lines = text.splitlines()
    first = 0 if "/tests/" in name or name.endswith("/tests.rs") else text.count("\n", 0, begins.start()) if begins else len(lines)
    for n in range(first, len(lines)):
        if RUNS.search(lines[n]) and SAID not in "\n".join(lines[max(0, n - 1) : n + 1]):
            yield f"{name}:{n + 1}: {lines[n].strip()}"


class Programs(unittest.TestCase):
    def test_a_test_writes_a_program_through_the_helper(self):
        # Written any other way, it fails now and then with "Text file busy" when the test starts it.
        files = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", "--", "crates/*.rs"], cwd=REPO, capture_output=True, text=True, check=True).stdout.split()
        self.assertIn(HELPER, files)
        bad = [line for name in files if name != HELPER and (REPO / name).is_file() for line in found(name, (REPO / name).read_text())]
        self.assertEqual(bad, [], f"write it with write_program ({HELPER}), or say `{SAID} why`")

    def test_no_test_or_script_asks_for_a_newer_git_than_a_mac_has(self):
        files = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", "--", "crates/*.rs", "*.sh", "*.py"], cwd=REPO, capture_output=True, text=True, check=True).stdout.split()
        texts = {f: (REPO / f).read_text() for f in files if f not in ("scripts/test_programs.py", "scripts/test_guards.py") and (REPO / f).is_file()}
        for f in FALLS_BACK:
            begins = TESTS.search(texts[f])
            texts[f] = texts[f][begins.start():] if begins else ""
        self.assertIn("crates/core/tests/support/mod.rs", texts)
        self.assertEqual([f"{f}:{n}" for f, text in texts.items() for n in newer(text)], [], "a git 2.39 refuses it: ask another way")

    def test_it_sees_a_newer_git_asked_for(self):
        for line in (
            'sh(tmp, &["init", "-q", "--ref-format=files"]);',
            'let since = format!("--merge-base={since}");',
            'sh(&work, &["for-each-ref",\n "--exclude=refs/x", of]);',
            'sh(&work, &["config", "set", "a.b", "c"]);',
            'sh(&work, &["cherry-pick", "--empty=drop", c]);',
            'sh(&work, &["fetch", "-q", "--deepen=3"]);',
            'git -C "$dir" config set a.b c',
            "git refs migrate",
        ):
            self.assertTrue(newer(line), line)
        for line in ('sh(&work, &["merge-base", "a", "b"]);', '// --ref-format', 'sh(&work, &["log", "--exclude=x", "--branches"]);', 'sh(&work, &["config", "--get", "a"]);', 'run(["git", "for-each-ref"])\nrun(["rsync", "--exclude=x"])'):
            self.assertEqual(newer(line), [], line)

    def test_it_sees_the_ways_there_are(self):
        for line in (
            "std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();",
            "std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o700);",
            "std::fs::OpenOptions::new().write(true).mode(0o755).open(&at);",
            "std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o755);",
            "perms.set_mode(mode);",
            'sh(dir, &["-c", "chmod +x hook"]);',
        ):
            test = f"fn made() {{}}\n\n#[cfg(test)]\nmod tests {{\n    {line}\n}}\n"
            self.assertEqual(list(found("crates/a/src/a.rs", test)), [f"crates/a/src/a.rs:5: {line}"])
            self.assertEqual(list(found("crates/a/tests/a.rs", line)), [f"crates/a/tests/a.rs:1: {line}"])
            self.assertEqual(list(found("crates/a/tests/a.rs", f"{SAID} a folder\n{line}")), [])
            self.assertEqual(list(found("crates/a/src/a.rs", line)), [], "the app's own")
        for line in ("assert_eq!(m.permissions().mode() & 0o777, 0o700);", "PermissionsExt::mode(&meta.permissions())", "Permissions::from_mode(0o600)", "theme.set(0o755)"):
            self.assertEqual(list(found("crates/a/tests/a.rs", line)), [])


if __name__ == "__main__":
    unittest.main()
