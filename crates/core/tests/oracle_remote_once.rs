//! Law: a write happens at most once for its key, whatever the connection does: every time the
//! phone sends it again — at once, while the first is still running, or long after — it hears what
//! the first one was told, and a key sent with something else in it is refused and writes nothing.
//!
//! Source: `docs/mobile.md`, "A write happens once".
//! Domain: three keys from two phones, each sent one to four times from threads of their own, some
//! with another body, some whose write panics. A daemon may restart between any two
//! sends; it cannot say how an old key ended, so it says that and writes nothing.
//! Reference: a count per (phone, key) kept by the write itself.
//! Production path: `remote::phone::once::Once::run`, around every `POST` the phone makes.
//! Prove it rejects: `without_the_key_it_would_run_twice`.

mod oracle;

use std::collections::HashMap;
use std::sync::Mutex;

use murdock_core::remote::http::Response;
use murdock_core::remote::phone::once::Once;
use proptest::prelude::*;

#[derive(Debug, Clone)]
struct Send {
    phone: usize,
    key: usize,
    /// The body is the key's own, or another one.
    other: bool,
}

fn sends() -> impl Strategy<Value = Vec<Send>> {
    let one = (0usize..2, 0usize..3, prop::bool::weighted(0.15)).prop_map(|(phone, key, other)| Send {
        phone,
        key,
        other,
    });
    prop::collection::vec(one, 1..14)
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 256, ..oracle::config() })]

    #[test]
    fn a_key_writes_once(sends in sends(), panics in 0usize..6) {
        std::panic::set_hook(Box::new(|_| {}));
        let once = Once::default();
        let wrote: Mutex<HashMap<(usize, usize), u32>> = Mutex::default();
        let answers: Vec<(Send, Response)> = std::thread::scope(|scope| {
            let all: Vec<_> = sends
                .iter()
                .map(|s| {
                    let (once, wrote) = (&once, &wrote);
                    murdock_core::work::spawn_scoped(scope, "oracle_remote_once", move || {
                        let body = format!("{}{}", s.key, if s.other { "!" } else { "" });
                        once.run(&format!("phone{}", s.phone), &format!("k{}", s.key), body.as_bytes(), || {
                            let n = {
                                let mut w = wrote.lock().unwrap_or_else(|e| e.into_inner());
                                let n = w.entry((s.phone, s.key)).or_default();
                                *n += 1;
                                *n
                            };
                            std::thread::yield_now();
                            assert!(s.key != panics, "the write fell over");
                            Response::json(200, &format!("{}:{body}:{n}", s.phone))
                        })
                    })
                })
                .collect();
            sends.iter().cloned().zip(all.into_iter().map(|t| t.join().unwrap())).collect()
        });
        let _ = std::panic::take_hook();
        let wrote = wrote.into_inner().unwrap_or_else(|e| e.into_inner());
        prop_assert!(wrote.values().all(|n| *n == 1), "{wrote:?}");
        for (s, a) in &answers {
            // Everyone who sent the same thing was told the same thing; whoever sent another
            // under a used key was refused, or was first and then the rest were.
            let same = |x: &Send| x.phone == s.phone && x.key == s.key && x.other == s.other;
            prop_assert!(answers.iter().filter(|(x, _)| same(x)).all(|(_, b)| a == b));
        }
        for (phone, key) in wrote.keys() {
            let told: Vec<_> = answers
                .iter()
                .filter(|(x, a)| x.phone == *phone && x.key == *key && a.status != 400)
                .map(|(x, _)| x.other)
                .collect();
            prop_assert!(!told.is_empty() && told.windows(2).all(|w| w[0] == w[1]), "one body went through");
        }
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 128, ..oracle::config() })]

    /// The same across restarts: each key writes once, whichever daemon hears it.
    #[test]
    fn a_restart_runs_no_key_again(
        steps in prop::collection::vec((0usize..3, prop::bool::weighted(0.3)), 1..16),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("keys");
        let mut once = Once::kept_in(file.clone());
        let wrote: std::cell::RefCell<HashMap<usize, u32>> = Default::default();
        let mut here: std::collections::HashSet<usize> = Default::default();
        for (key, restart) in steps {
            if restart {
                once = Once::kept_in(file.clone());
                here.clear();
            }
            let known = wrote.borrow().contains_key(&key);
            let a = once.run("phone", &format!("k{key}"), b"", || {
                *wrote.borrow_mut().entry(key).or_default() += 1;
                here.insert(key);
                Response::json(200, &())
            });
            prop_assert_eq!(wrote.borrow()[&key], 1);
            // Told apart from a refusal exactly when another daemon ran it.
            prop_assert_eq!(a.status == 200, !known || here.contains(&key));
        }
    }
}

#[test]
fn without_the_key_it_would_run_twice() {
    let once = Once::default();
    let n = std::cell::Cell::new(0);
    for key in ["a", "b"] {
        once.run("phone", key, b"same", || {
            n.set(n.get() + 1);
            Response::json(200, &())
        });
    }
    assert_eq!(n.get(), 2);
    assert_eq!(once.run("phone", " ", b"", || unreachable!()).status, 400, "no key, no write");
}
