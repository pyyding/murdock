import unittest

from by_path import load

tc = load("thread-crates.py")

LOCK = '[[package]]\nname = "serde"\n\n[[package]]\nname = "{}"\nversion = "1.0.0"\n'


class ThreadCrates(unittest.TestCase):
    def test_a_new_crate_with_threads_of_its_own_fails_until_listed(self):
        lock = tc.locked(LOCK.format("rayon"))
        self.assertTrue(any("rayon starts threads" in b for b in tc.problems(lock, {})))
        self.assertEqual(tc.problems(lock, tc.allowed("rayon: the image decoders\n")), [])

    def test_every_crossbeam_crate_counts(self):
        self.assertTrue(tc.problems(tc.locked(LOCK.format("crossbeam-channel")), {}))

    def test_a_crate_without_threads_needs_no_line(self):
        self.assertEqual(tc.problems(tc.locked(LOCK.format("regex")), {}), [])

    def test_a_line_the_lock_no_longer_needs_fails(self):
        bad = tc.problems(tc.locked(LOCK.format("regex")), tc.allowed("tokio: gone\n"))
        self.assertTrue(any("no longer in Cargo.lock" in b for b in bad))

    def test_a_line_needs_a_reason(self):
        with self.assertRaises(ValueError):
            tc.allowed("tokio\n")

    def test_the_lock_passes(self):
        self.assertEqual(tc.main(), 0)


if __name__ == "__main__":
    unittest.main()
