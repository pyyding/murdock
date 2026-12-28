//! Law: work done for each of many items is done once for each, never for more at once than was said, and answers in the
//! order of the items; a panic is the answer of its item alone, all of it is billed to who asked, and a slow item holds
//! up no other.
//!
//! Source: here, 2026-12-27: items went in groups, and each group waited for its slowest.
//! Domain: up to 40 items, each quick, slow or in a panic, one to nine at once or no limit.
//! Reference: the items themselves; who is at work, counted by the work.
//! Production path: `work::each`, by which git and the hosts are asked about many branches.
//! Prove it rejects: `slow_items_far_apart_run_at_the_same_time` fails with groups.

mod oracle;

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc;
use std::time::Duration;

use murdock_core::trace;
use murdock_core::work::each;
use proptest::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Item {
    Quick,
    Slow,
    Panics,
}

fn item() -> impl Strategy<Value = Item> {
    prop_oneof![6 => Just(Item::Quick), 2 => Just(Item::Slow), 1 => Just(Item::Panics)]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 8).max(16), ..oracle::config() })]

    #[test]
    fn each_item_is_done_once_and_answers_in_its_place(
        items in prop::collection::vec(item(), 0..40),
        at_once in prop_oneof![9 => 1..=9usize, 1 => Just(usize::MAX)],
    ) {
        let all: Vec<(usize, Item)> = items.iter().copied().enumerate().collect();
        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let done: Vec<AtomicUsize> = all.iter().map(|_| AtomicUsize::new(0)).collect();
        let flow = trace::Flow::start("test", "each");
        let asker = trace::current().map(|c| std::sync::Arc::as_ptr(&c) as usize);
        let answers = each("test", at_once, &all, |&(ix, item)| {
            most.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
            done[ix].fetch_add(1, SeqCst);
            if item == Item::Slow {
                std::thread::sleep(Duration::from_micros(300));
            }
            let billed = trace::current().map(|c| std::sync::Arc::as_ptr(&c) as usize);
            now.fetch_sub(1, SeqCst);
            // Said by no panic hook: the law makes many.
            if item == Item::Panics {
                std::panic::resume_unwind(Box::new(ix));
            }
            (ix, billed)
        });
        flow.end(trace::Outcome::Ok);
        prop_assert!(asker.is_some());
        prop_assert_eq!(answers.len(), all.len());
        for ((ix, item), answer) in all.iter().zip(answers) {
            match answer {
                Ok(said) => prop_assert_eq!((said, *item == Item::Panics), ((*ix, asker), false)),
                Err(panic) => {
                    prop_assert_eq!((panic.downcast_ref(), *item), (Some(ix), Item::Panics));
                }
            }
        }
        prop_assert!(done.iter().all(|n| n.load(SeqCst) == 1), "{done:?}");
        prop_assert!(most.load(SeqCst) <= at_once, "{most:?} at once, not {at_once}");
    }
}

/// The first and the last of ten, with two at once: each ends only once the other has begun.
#[test]
fn slow_items_far_apart_run_at_the_same_time() {
    let ((to_last, at_last), (to_first, at_first)) = (mpsc::channel(), mpsc::channel());
    let (at_last, at_first) = (std::sync::Mutex::new(at_last), std::sync::Mutex::new(at_first));
    let met = each("test", 2, &(0..10).collect::<Vec<_>>(), |n| {
        let (tell, hear) = match n {
            0 => (&to_last, &at_first),
            9 => (&to_first, &at_last),
            _ => return true,
        };
        tell.send(()).unwrap();
        hear.lock().unwrap().recv_timeout(Duration::from_secs(20)).is_ok()
    });
    assert!(met.into_iter().all(|m| m.unwrap()), "the last waited for the first to end");
}
