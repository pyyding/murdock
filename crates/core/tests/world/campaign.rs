//! `just others TIME` (`scripts/others.py`): a law with its cast for that long, outside the check, counted by kind.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use proptest::prelude::*;
use proptest::sample::Index;
use proptest::strategy::ValueTree;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

use super::judge::{Found, plain};

/// What a law and its judges say of one case.
pub type Judged = Result<Vec<Found>, TestCaseError>;

/// The same as a law of the check takes it.
pub fn holds(judged: Judged) -> Result<(), TestCaseError> {
    let found = judged?;
    let all: Vec<String> = found.iter().map(|f| format!("{}\n{}", f.kind, f.detail)).collect();
    prop_assert!(found.is_empty(), "{}", all.join("\n\n"));
    Ok(())
}

#[derive(Default)]
struct Count {
    cases: usize,
    hit: usize,
    not_drawn: usize,
    /// Each kind with how often, and the first of it: its seed line, the case, and what it was.
    kinds: BTreeMap<String, (usize, String, String)>,
    /// The case each thread is at: its seed line and what was drawn.
    at: BTreeMap<u64, (String, String)>,
}

/// How long a case may still take once the time is up. One that has not ended by then is counted as never ending.
const GRACE: Duration = Duration::from_secs(30);

/// Draws from `cases` for as long as `MURDOCK_OTHERS` says, "SECONDS THREADS FOLDER", and writes what was found there.
/// Each case has a seed of its own, which is one line of the law's `.proptest-regressions`.
pub fn campaign<C: std::fmt::Debug + 'static>(cases: fn() -> BoxedStrategy<C>, law: fn(C) -> Judged) {
    let Ok(set) = std::env::var("MURDOCK_OTHERS") else { return };
    let set: Vec<&str> = set.splitn(3, ' ').collect();
    let [seconds, threads, folder] = set[..] else { panic!("SECONDS THREADS FOLDER, not {set:?}") };
    let (seconds, threads): (u64, u64) = (seconds.parse().unwrap(), threads.parse().unwrap());
    let until = Instant::now() + Duration::from_secs(seconds);
    let from = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
    std::panic::set_hook(Box::new(|_| {}));
    let all: Arc<Mutex<Count>> = Arc::default();
    let run: Vec<_> = (0..threads)
        .map(|t| {
            let all = all.clone();
            murdock_core::work::spawn("others", move || {
                let mut own = [0u8; 32];
                own[..8].copy_from_slice(&from.to_le_bytes());
                own[8..16].copy_from_slice(&t.to_le_bytes());
                let mut seeds = TestRng::from_seed(RngAlgorithm::ChaCha, &own);
                let cases = cases();
                while Instant::now() < until {
                    let mut seed = [0u8; 32];
                    seeds.fill_bytes(&mut seed);
                    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &seed);
                    let mut runner = TestRunner::new_with_rng(Config::default(), rng);
                    let case = cases.new_tree(&mut runner).unwrap().current();
                    let drawn = format!("{case:?}");
                    let hex: String = seed.iter().map(|b| format!("{b:02x}")).collect();
                    all.lock().unwrap().at.insert(t, (format!("cc {hex}"), drawn.clone()));
                    let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| law(case)));
                    let found: Vec<(String, String)> = match went {
                        Ok(Ok(found)) => found.into_iter().map(|f| (f.kind, f.detail)).collect(),
                        Ok(Err(TestCaseError::Reject(_))) => {
                            all.lock().unwrap().not_drawn += 1;
                            continue;
                        }
                        Ok(Err(TestCaseError::Fail(why))) => {
                            vec![(format!("the law's own: {}", plain(&why.to_string())), why.to_string())]
                        }
                        Err(p) => {
                            let said = p.downcast_ref::<String>().cloned();
                            let said = said.or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()));
                            let said = said.unwrap_or_default();
                            vec![(format!("panic: {}", plain(&said)), said)]
                        }
                    };
                    let mut all = all.lock().unwrap();
                    all.cases += 1;
                    all.hit += usize::from(!found.is_empty());
                    let found: BTreeMap<String, String> = found.into_iter().collect();
                    for (kind, detail) in found {
                        let first = || (0, format!("cc {hex}"), format!("{drawn}\n{detail}"));
                        all.kinds.entry(kind).or_insert_with(first).0 += 1;
                    }
                }
                all.lock().unwrap().at.remove(&t);
            })
        })
        .collect();
    while run.iter().any(|r| !r.is_finished()) && Instant::now() < until + GRACE {
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut all = all.lock().unwrap();
    for (seed, drawn) in std::mem::take(&mut all.at).into_values() {
        all.cases += 1;
        all.hit += 1;
        all.kinds.entry("it never ends".into()).or_insert((0, seed, drawn)).0 += 1;
    }
    let mut out = format!(
        "{} cases in {seconds} s on {threads} threads, {} with something found, {} not drawn, {} acts, {} kinds\n",
        all.cases,
        all.hit,
        all.not_drawn,
        super::cast::ACTED.load(std::sync::atomic::Ordering::Relaxed),
        all.kinds.len()
    );
    let mut kinds: Vec<_> = all.kinds.iter().collect();
    kinds.sort_by_key(|(_, (n, ..))| std::cmp::Reverse(*n));
    for (kind, (n, seed, first)) in kinds {
        out += &format!("\n{n:5}  {kind}\n{seed}\n    {}\n", first.replace('\n', "\n    "));
    }
    std::fs::write(format!("{folder}/{}.txt", env!("CARGO_CRATE_NAME")), out).unwrap();
}

/// The index that is `n` of three, and as near as can be of two.
pub fn nth(n: usize) -> Index {
    use proptest::strategy::ValueTree;
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut any = || any::<Index>().new_tree(&mut runner).unwrap().current();
    std::iter::repeat_with(&mut any).find(|i| i.index(3) == n && i.index(2) == n.min(1)).unwrap()
}
