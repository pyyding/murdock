//! Shared machinery for oracle files (`docs/oracle.md`). Registers no law of its own.
//!
//! An oracle file is `tests/oracle_<area>_<what>.rs` and holds laws only: each `proptest!`
//! block states one promise, the decision it comes from, and checks production against an
//! independent reference. Replay: a failure prints its seed and the shrunk input, and proptest
//! writes it to `<file>.proptest-regressions` beside the test, which is committed — the case runs first, every time,
//! from then on. `MURDOCK_CASES=20000` runs a longer campaign, of which a slow law takes the part it
//! takes of the usual number, and one with a number of its own keeps it. `PROPTEST_CASES=20000` gives every law that many, the slow ones too:
//! proptest puts it over what a law works out. `PROPTEST_RNG_SEED=N` replays one.

use proptest::test_runner::Config;

/// Every law's campaign: enough cases to reach the rare shapes on each `cargo test`, quick
/// enough that `scripts/check.sh` does not notice. `MURDOCK_CASES` overrides it.
pub fn config() -> Config {
    let asked = std::env::var("MURDOCK_CASES").or_else(|_| std::env::var("PROPTEST_CASES"));
    Config { cases: asked.ok().and_then(|c| c.parse().ok()).unwrap_or(2048), ..Config::default() }
}

/// The laws' own sameness, apart from the app's: twelve characters name a commit, fewer name nothing.
#[allow(dead_code)] // The laws of what is sent ask it.
pub fn one_commit(a: Option<&str>, b: Option<&str>) -> bool {
    let (a, b) = (a.unwrap_or_default(), b.unwrap_or_default());
    let n = a.len().min(b.len());
    n >= 12 && a[..n] == b[..n]
}
