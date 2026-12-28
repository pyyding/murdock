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
