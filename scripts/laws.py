"""Which laws a change may have changed: tests that make up their own cases (`proptest`), in files it touches.

One that holds in most runs passes a check by chance, and fails somebody else's later: one passed the tests and
failed 13 of 40 repeats. So `scripts/run-tests.py` runs these, and no others, several times over in the check.
"""

import re
import subprocess

TEST = re.compile(r"^([ \t]*)#\[(?:gpui::)?test[^\n]*\]\s*(?:(?:#\[[^\n]*\]|//[^\n]*)\s*)*(?:async\s+)?fn\s+(\w+)", re.M)
BLOCK = re.compile(r"^([ \t]*)(?:proptest::)?proptest! *\{", re.M)
MADE_UP = re.compile(r"\bTestRunner\b|\bproptest! *\(")
PART = re.compile(r"^(?:#\[cfg\(test\)\]|mod tests\b)", re.M)
HUNK = re.compile(r"^@@ -\S+ \+(\d+)(?:,(\d+))? @@", re.M)


def spans(text, pattern):
    """What each match opens, by where it starts and ends: with a brace as far in as it began."""
    for m in pattern.finditer(text):
        end = re.compile(rf"^{m[1]}\}}", re.M).search(text, m.end())
        yield m, m.start(), end.start() if end else len(text)


def within(text):
    """The laws of a file."""
    blocks = [(a, b) for _, a, b in spans(text, BLOCK)]
    return [m[2] for m, a, b in spans(text, TEST) if any(x <= a <= y for x, y in blocks) or MADE_UP.search(text, a, b)]


def tests_from(path, text):
    """The line where the tests of a file begin. One with laws and no part for tests is all tests, and says so only where
    it is named (`#[cfg(test)] mod name;`): `proptest` is there in no other build."""
    part = None if "/tests/" in path else PART.search(text)
    # A change that only takes the first lines out is at line 0.
    return text.count("\n", 0, part.start()) + 1 if part else 0


def of_change(at, base, files):
    """By path, the laws of each file that differs between two trees of the repository at `at`. A source file counts
    from where its tests begin."""
    git = lambda *a: subprocess.run(["git", *a], cwd=at, check=True, capture_output=True, text=True).stdout
    found = {}
    diff = git("diff", "--no-ext-diff", "-M", "-U0", base, files, "--", "crates/*.rs")
    for part in re.split(r"^diff --git ", diff, flags=re.M)[1:]:
        if not (to := re.search(r"^\+\+\+ (?:\w/)?(crates/\S+)$", part, re.M)):
            continue
        text = git("show", f"{files}:{to[1]}")
        last = max((int(m[1]) + max(0, int(m[2] or 1) - 1) for m in HUNK.finditer(part)), default=0)
        if last >= tests_from(to[1], text) and (laws := within(text)):
            found[to[1]] = laws
    return found
