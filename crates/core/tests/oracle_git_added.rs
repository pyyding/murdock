//! Law: what a push of a rewritten branch brings besides is the commits that were made since, by title and in order:
//! none that was only rebased, reworded or amended, and none of trunk's.
//!
//! Source: `docs/stacking-model.md` 22 (a press names the commits that go up with it).
//! Domain: one to four pushed commits, each kept, reworded, amended or dropped, on trunk as it was or moved, and up to
//! three made since; each written in a second of its own, or all in one where none is dropped (one that took the place
//! of a dropped one within its second is told apart by nothing).
//! Reference: the commits the test made last.
//! Production path: `Git::commits_added`, behind the rows' words and a push's plan.
//! Prove it rejects: with commits told apart by their change alone, one amended commit fails it.

mod oracle;
mod support;

use murdock_core as _;

use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Fate {
    Kept,
    Reworded,
    Amended,
    Dropped,
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 32).max(24), ..oracle::config() })]
    #[test]
    fn what_was_made_since_a_push_is_new_and_nothing_else(
        fates in prop::collection::vec(
            prop::sample::select(vec![Fate::Kept, Fate::Reworded, Fate::Amended, Fate::Dropped]), 1..5),
        moved: bool,
        at_once: bool,
        since in 0..4usize,
    ) {
        let gone = |f: &Fate| *f == Fate::Dropped && !at_once;
        let (_t, work, git) = repo();
        let writes = |name: &str, at: usize| {
            std::fs::write(work.join(name), name).unwrap();
            sh(&work, &["add", name]);
            let when = format!("{} +0000", 1_790_000_000 + if at_once { 0 } else { at });
            sh(&work, &["commit", "-q", "-m", name, "--date", &when]);
        };
        sh(&work, &["checkout", "-q", "-b", "was", "main"]);
        for n in 0..fates.len() {
            writes(&format!("c{n}"), n);
        }
        sh(&work, &["checkout", "-q", "main"]);
        if moved {
            adds(&work, "trunk");
        }
        sh(&work, &["checkout", "-q", "-b", "now", "main"]);
        for (n, fate) in fates.iter().enumerate().filter(|(_, f)| !gone(f)) {
            sh(&work, &["cherry-pick", &format!("was~{}", fates.len() - 1 - n)]);
            if *fate == Fate::Amended {
                std::fs::write(work.join(format!("c{n}")), "said better").unwrap();
            }
            if *fate != Fate::Kept {
                sh(&work, &["commit", "-q", "-a", "--amend", "-m", &format!("c{n} said better")]);
            }
        }
        let made: Vec<String> = (0..since).map(|n| format!("since{n}")).collect();
        made.iter().enumerate().for_each(|(n, name)| writes(name, fates.len() + n));
        prop_assert_eq!(git.commits_added("was", "now", &["main"]).unwrap(), made);
    }
}
