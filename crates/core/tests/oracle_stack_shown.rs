//! Law: after any order of acts with git, the command line and the host, the stacks in the window are those of
//! `stack`: around each branch of the record the list has in one group, over and under it, the branches the command
//! names, and its page says that it is in a stack exactly when the command does.
//!
//! Source: the owner, 2026-12-30, after a stack that `stack` showed and the window did not; `docs/stacking-model.md` 21.
//! Domain: up to five branches with one commit or more than `MAX_STACK_RUN`, put on trunk or on each other, moved to
//! another parent with branches on them, deleted here, pushed, with pull requests of mine and a teammate's.
//! Reference: `stack::stack_of`, which reads the record and nothing of the host.
//! Production path: the rows (`Session::branch_states_over`), their groups (`forge::stack_order`), a page's stack
//! (`stack::offers::stack_line`).
//! Prove it rejects: it fails with the length of a branch, or two that sit on it, taken before what the record says,
//! and with a long one that was adopted cut in one of the two alone.
//! Held apart: a stack with a branch that is on origin or in a pull request and not here; a pull request on the host
//! that makes a circle with the record; a branch the settings or the host name as a base (**Open** in `docs/oracle.md`).

mod oracle;
mod support;

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, ProviderKind, stack_order};
use murdock_core::session::Session;
use murdock_core::stack::{BranchInfo, Store, adopt, offers, stack_of, state::MAX_STACK_RUN, track};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use support::*;

const BRANCHES: usize = 5;

#[derive(Debug, Clone)]
enum Act {
    /// With plain git, from trunk (0) or from another branch.
    Cut {
        new: usize,
        from: usize,
        long: bool,
    },
    Commits {
        on: usize,
        long: bool,
    },
    Track {
        branch: usize,
        parent: usize,
    },
    Push(usize),
    Opens {
        branch: usize,
        onto: usize,
    },
    MateOpens(usize),
    Deletes(usize),
}

fn acts() -> impl Strategy<Value = Vec<Act>> {
    let (one, any_of) = (|| 1..=BRANCHES, || 0..=BRANCHES);
    let act = prop_oneof![
        3 => (one(), any_of(), any::<bool>()).prop_map(|(new, from, long)| Act::Cut { new, from, long }),
        1 => (one(), any::<bool>()).prop_map(|(on, long)| Act::Commits { on, long }),
        5 => (one(), any_of()).prop_map(|(branch, parent)| Act::Track { branch, parent }),
        1 => one().prop_map(Act::Push),
        2 => (one(), any_of()).prop_map(|(branch, onto)| Act::Opens { branch, onto }),
        1 => one().prop_map(Act::MateOpens),
        1 => one().prop_map(Act::Deletes),
    ];
    // A stack to begin with, or most acts name a branch that is not there.
    let first = (any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(a, b, by_hand)| {
        let cut = |new, long| Act::Cut { new, from: new - 1, long };
        let put = |branch| match by_hand {
            true => Act::Track { branch, parent: branch - 1 },
            false => Act::Opens { branch, onto: branch - 1 },
        };
        vec![cut(1, a), put(1), cut(2, b), put(2), cut(3, false)]
    });
    (first, prop::collection::vec(act, 1..9)).prop_map(|(first, more)| [first, more].concat())
}

fn name(n: usize) -> String {
    if n == 0 { "main".into() } else { format!("b{n}") }
}

/// Commits on `branch` from `from`, in one go: a process for each would be thousands.
fn commits(work: &Path, branch: &str, from: &str, long: bool, made: &mut usize) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let (mut said, mut on) = (String::new(), sh(work, &["rev-parse", from]));
    for _ in 0..if long { MAX_STACK_RUN + 2 } else { 1 } {
        *made += 1;
        write!(
            said,
            "commit refs/heads/{branch}\nmark :{made}\ncommitter T <t@example.com> {now} +0000\ndata 1\nx\n\
             from {on}\nM 100644 inline f{made}\ndata 1\nx\n"
        )
        .unwrap();
        on = format!(":{made}");
    }
    let file = work.parent().unwrap().join("said");
    std::fs::write(&file, said).unwrap();
    let mut import = std::process::Command::new("git");
    import.arg("-C").arg(work).args(["fast-import", "--quiet"]).stdin(std::fs::File::open(&file).unwrap());
    assert!(import.status().unwrap().success());
}

/// The `known` branches in the group that `branch` is in, over it and under it, and itself.
fn around(rows: &[BranchInfo], known: &BTreeSet<String>, branch: &str) -> BTreeSet<String> {
    let mut group: Vec<&BranchInfo> = Vec::new();
    for (depth, row) in stack_order(rows) {
        if depth == 0 {
            if group.iter().any(|r| r.branch == branch) {
                break;
            }
            group.clear();
        }
        group.push(row);
    }
    let of = |b: &str| group.iter().find(|r| r.branch == b && known.contains(b)).copied();
    let mut found = BTreeSet::new();
    let mut under = of(branch);
    while let Some(row) = under.filter(|r| found.insert(r.branch.clone())) {
        under = row.parent.as_deref().and_then(of);
    }
    let mut over = vec![branch.to_string()];
    while let Some(b) = over.pop() {
        let on_it = group.iter().filter(|r| r.parent.as_ref() == Some(&b) && known.contains(&r.branch));
        for row in on_it {
            if found.insert(row.branch.clone()) {
                over.push(row.branch.clone());
            }
        }
    }
    found
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 32).max(16), ..oracle::config() })]

    #[test]
    fn the_window_shows_the_stacks_the_command_line_shows(acts in acts()) {
        own_home();
        let (_dir, work, git) = repo();
        let forge = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        let session = Session::over((*git).clone(), forge.clone()).unwrap();
        let mut made = 0;
        let here = |n: usize| git.branch_exists(&name(n));
        let mut sits: BTreeMap<String, String> = BTreeMap::new();
        for (at, act) in acts.iter().enumerate() {
            let circle = |of: usize, on: usize| {
                let up = std::iter::successors(Some(name(on)), |b| sits.get(b).cloned()).take(BRANCHES + 1);
                up.into_iter().any(|b| b == name(of))
            };
            match *act {
                Act::Cut { new, from, long } if !here(new) && here(from) && new != from => {
                    commits(&work, &name(new), &name(from), long, &mut made);
                }
                Act::Commits { on, long } if here(on) => {
                    commits(&work, &name(on), &name(on), long, &mut made);
                }
                Act::Track { branch, parent } if here(branch) && here(parent) && !circle(branch, parent) => {
                    // One it refuses changes nothing.
                    track(&git, &name(branch), &name(parent)).ok();
                }
                Act::Push(n) if here(n) => {
                    sh(&work, &["push", "-q", "-u", "origin", &name(n)]);
                }
                Act::Opens { branch, onto } if here(branch) && !circle(branch, onto) => {
                    forge.create_pr(&opens(&name(branch), &name(onto))).ok();
                }
                Act::MateOpens(onto) if here(onto) => {
                    forge.open_as("Mate", &format!("mate{at}"), &name(onto));
                }
                Act::Deletes(n) if here(n) => {
                    sh(&work, &["branch", "-qD", &name(n)]);
                }
                _ => continue,
            }
            // As a refresh does with a pull request of mine.
            adopt(&git, forge.as_ref()).unwrap();
            let (rows, _) = session.branch_states_over(Some(&session.refs().unwrap())).unwrap();
            sits = rows.iter().filter_map(|r| Some((r.branch.clone(), r.parent.clone()?))).collect();
            let store = Store::load(&git).unwrap();
            let known: BTreeSet<String> =
                store.branches.keys().filter(|b| git.branch_exists(b)).cloned().collect();
            for b in &known {
                let said: BTreeSet<String> =
                    stack_of(&git, &store, b).unwrap().into_iter().map(|e| e.branch).collect();
                if !said.is_subset(&known) {
                    continue;
                }
                prop_assert_eq!(&around(&rows, &known, b), &said, "around {} after {:?}", b, &acts[..=at]);
                let rows: Vec<&BranchInfo> = rows.iter().collect();
                let line = offers::stack_line(&rows, b);
                if line.iter().any(|r| (1..=BRANCHES).any(|n| name(n) == r.branch && !here(n))) {
                    continue;
                }
                let page = line.iter().filter(|r| known.contains(&r.branch)).count() > 1;
                prop_assert_eq!(page, said.len() > 1, "the page of {} after {:?}", b, &acts[..=at]);
            }
        }
    }
}
