#!/usr/bin/env python3
"""Fail when Cargo.lock holds a crate that starts threads of its own and thread-crates.txt does
not say why it may.

Every thread the app starts goes through `murdock_core::work` or the desktop's `off`, which size
its stack (clippy refuses the rest). A dependency's own pool is out of their reach: a recursion on
one of its threads gets whatever stack it picked. So each such crate is listed, with what brings it
in, and a new one fails here until someone looks. A listed crate no longer in the lock fails too.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Crates that start threads: pools, runtimes, watchers, parallel walks.
STARTS_THREADS = {
    "async-global-executor", "async-io", "async-process", "async-std", "blocking", "futures-executor",
    "ignore", "jwalk", "notify", "rayon", "rayon-core", "scheduled-thread-pool", "scoped_threadpool",
    "smol", "threadpool", "tokio",
}
PREFIXES = ("crossbeam",)


def starts_threads(name):
    return name in STARTS_THREADS or name.startswith(PREFIXES)


def locked(text):
    return set(re.findall(r'^name = "([^"]+)"$', text, re.M))


def allowed(text):
    out = {}
    for n, line in enumerate(text.splitlines(), 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        name, sep, why = line.partition(":")
        if not sep or not why.strip():
            raise ValueError(f"line {n}: `{line}` gives no reason: write `name: why it may`")
        out[name.strip()] = why.strip()
    return out


def problems(lock, allow):
    bad = []
    for name in sorted(n for n in lock if starts_threads(n) and n not in allow):
        bad.append(f"{name} starts threads of its own, out of reach of `work`'s stack size: avoid it, "
                   f"or list it in scripts/thread-crates.txt with what brings it in and why that is safe")
    for name in sorted(n for n in allow if n not in lock):
        bad.append(f"{name} is listed in scripts/thread-crates.txt but no longer in Cargo.lock: take the line off")
    return bad


def main():
    allow = ROOT / "scripts" / "thread-crates.txt"
    try:
        bad = problems(locked((ROOT / "Cargo.lock").read_text()), allowed(allow.read_text()))
    except ValueError as e:
        bad = [f"{allow}: {e}"]
    for b in bad:
        print(f"thread crates: {b}", file=sys.stderr)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
