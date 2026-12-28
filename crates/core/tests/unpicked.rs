//! Local pull requests made in a checkout the app does not read (`unpicked`): noted once per
//! checkout, said until the repository is picked or passed by, and never about one a person
//! hid — hidden is their no.

use murdock_core::config::Config;
use murdock_core::git::scan;
use murdock_core::unpicked::{forget_in, note_in, pending_in};

mod support;
use support::*;

#[test]
fn a_local_pull_request_outside_every_picked_repository_is_noted_until_it_is_picked_or_hidden() {
    let (t, work, git) = repo();
    let file = t.path().join("unpicked.json");
    let none = Config::default();

    let noted = note_in(&file, &none, &git, "feat-a").unwrap().expect("nothing reads this checkout");
    assert_eq!(noted.branch, "feat-a");
    note_in(&file, &none, &git, "feat-b").unwrap();
    let pending = pending_in(&file, &none);
    assert_eq!(pending.len(), 1, "one note per checkout: {pending:?}");
    assert_eq!(pending[0].branch, "feat-b", "the latest local pull request is the one named");

    let repo = scan::checkout_at(&work).unwrap().repo;
    let entry = |hidden: bool| {
        Config::parse(&format!(
            "[[repos]]\nworkspace = {:?}\nrepo = {:?}\npath = {:?}\nhidden = {hidden}\n",
            repo.workspace,
            repo.repo,
            work.display().to_string()
        ))
        .unwrap()
    };
    assert!(pending_in(&file, &entry(false)).is_empty(), "picked: the list reads it now");
    assert!(pending_in(&file, &entry(true)).is_empty(), "hidden is a person's no, not an oversight");
    assert!(note_in(&file, &entry(true), &git, "feat-c").unwrap().is_none(), "and is not noted again");

    forget_in(&file, &noted.path).unwrap();
    assert!(pending_in(&file, &none).is_empty());
}

/// A worktree of a picked clone is read with it: the list reads the clone's branches and store,
/// which every worktree of it shares. So a local pull request made in one (an agent's worktree)
/// is in the list, and nothing says otherwise — also where `origin` names no host Murdock knows,
/// so the repository cannot be matched by name. Another clone of it is not.
#[test]
fn a_worktree_of_a_picked_clone_is_read_with_it() {
    let (t, work, _git) = repo();
    let file = t.path().join("unpicked.json");
    let tree = t.path().join("agents").join("t3-abc");
    sh(&work, &["worktree", "add", "-q", "-b", "feat-w", tree.to_str().unwrap(), "main"]);
    let in_tree = murdock_core::git::Git::open(&tree).unwrap();
    // Picked as a host's repository, which a file `origin` does not name.
    let picked = Config::parse(&format!(
        "[[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"billing-api\"\npath = {:?}\n",
        work.display().to_string()
    ))
    .unwrap();
    assert!(note_in(&file, &picked, &in_tree, "feat-w").unwrap().is_none(), "the list reads this worktree");
    assert!(pending_in(&file, &picked).is_empty());

    // Another clone of the same repository has refs and a store of its own, which the list does
    // not read, whatever its name.
    let other = t.path().join("scratch");
    sh(t.path(), &["clone", "-q", work.to_str().unwrap(), other.to_str().unwrap()]);
    let in_other = murdock_core::git::Git::open(&other).unwrap();
    assert!(note_in(&file, &picked, &in_other, "feat-o").unwrap().is_some(), "a second clone is not read");
}

#[test]
fn notes_made_at_the_same_moment_all_stay() {
    let (t, work, _git) = repo();
    let file = t.path().join("unpicked.json");
    let clones: Vec<_> = (0..8)
        .map(|n| {
            let at = t.path().join(format!("clone-{n}"));
            sh(t.path(), &["clone", "-q", work.to_str().unwrap(), at.to_str().unwrap()]);
            murdock_core::git::Git::open(&at).unwrap()
        })
        .collect();
    for _ in 0..10 {
        let _ = std::fs::remove_file(&file);
        std::thread::scope(|s| {
            for git in &clones {
                murdock_core::work::spawn_scoped(s, "note", || {
                    note_in(&file, &Config::default(), git, "feat").unwrap()
                });
            }
        });
        assert_eq!(pending_in(&file, &Config::default()).len(), clones.len());
    }
}
