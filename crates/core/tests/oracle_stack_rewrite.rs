//! Law: a push replaces commits on trunk or a base only with a person's yes; without it the push
//! is refused as `RewritesShared`, and origin and the stack's record keep what they had. A branch
//! of my own, or a push that only adds, is never asked.
//!
//! Source: `docs/stacking-model.md` decision 7, "Shared branches" (2026-12-06) — the lease keeps
//! a teammate's new commits but not history they already pulled, so replacing commits on trunk
//! or a base needs the app's question answered, a name typed at a terminal, or `--rewrite`.
//! Domain: trunk, a base named in `[[repos]] bases` (tracked or not), or a branch of my own, pushed once; then
//! here a commit on top or the last commit amended; then `push_branch` or `push_over`, with or
//! without the yes for that branch.
//! Reference: whether the push would replace commits (the amend) on a shared branch (not mine)
//! without the yes.
//! Production path: `stack::push_branch_with` and `stack::push_over_rewriting` →
//! `upload`, `upload_over` → `guard_shared`, the path every push of the app and the CLI takes.
//! Prove it rejects: `the_check_sees_a_rewrite`.

mod oracle;
mod support;

use std::path::Path;

use murdock_core::stack::{RewritesShared, Store, Yes, push_branch_with, push_over_rewriting, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Trunk,
    Base,
    Mine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Here {
    CommitOnTop,
    Amend,
}

#[derive(Debug, Clone, Copy)]
enum Push {
    Branch,
    Over,
}

/// Name `bases` as this checkout's in `[[repos]]`, the user's own list.
fn bases_here(git: &murdock_core::git::journal::Recording, bases: &[&str]) {
    let repo = git.repository().unwrap();
    let dir = murdock_core::brand::config_dir().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let mut text = toml::to_string(&repo).unwrap();
    text = format!(
        "[[repos]]\n{text}bases = [{}]\n",
        bases.iter().map(|b| format!("\"{b}\"")).collect::<Vec<_>>().join(", ")
    );
    std::fs::write(dir.join("config.toml"), text).unwrap();
}

fn origin_tip(origin: &Path, branch: &str) -> String {
    sh(origin, &["rev-parse", "--verify", &format!("refs/heads/{branch}")])
}

/// What the law says of one push: refused exactly when it would replace commits on a shared
/// branch nobody said yes to.
fn refused_by_law(kind: Kind, here: Here, yes: bool) -> bool {
    kind != Kind::Mine && here == Here::Amend && !yes
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn trunk_and_bases_are_rewritten_only_with_a_yes(
        kind in prop_oneof![Just(Kind::Trunk), Just(Kind::Base), Just(Kind::Mine)],
        here in prop_oneof![Just(Here::CommitOnTop), Just(Here::Amend)],
        push in prop_oneof![Just(Push::Branch), Just(Push::Over)],
        yes in any::<bool>(),
        tracked in any::<bool>(),
    ) {
        own_home();
        let (t, work, git) = repo();
        let origin = t.path().join("origin.git");
        let branch = match kind {
            Kind::Trunk => "main",
            Kind::Base => "test",
            Kind::Mine => "feat",
        };
        if kind != Kind::Trunk {
            sh(&work, &["checkout", "-q", "-b", branch]);
            commit(&work, &format!("{branch}.txt"), "1\n", &format!("{branch}: first"));
            sh(&work, &["push", "-q", "-u", "origin", branch]);
        }
        if kind == Kind::Mine || (kind == Kind::Base && tracked) {
            track(&git, branch, "main").unwrap();
        }
        bases_here(&git, if kind == Kind::Base { &["test"] } else { &[] });
        sh(&work, &["checkout", "-q", branch]);
        match here {
            Here::CommitOnTop => commit(&work, "more.txt", "more\n", "more"),
            Here::Amend => {
                std::fs::write(work.join("amended.txt"), "amended\n").unwrap();
                sh(&work, &["add", "-A"]);
                sh(&work, &["commit", "-q", "--amend", "--no-edit"]);
            }
        }
        let before = origin_tip(&origin, branch);
        let local = sh(&work, &["rev-parse", branch]).trim().to_string();
        let recorded = Store::load(&git).unwrap().get(branch).cloned();
        // A yes for some other branch is not a yes for this one.
        let ok: Vec<String> = if yes { vec![branch.to_string()] } else { vec!["elsewhere".to_string()] };
        let pushed = match push {
            Push::Branch => push_branch_with(&git, None, branch, &Yes { rewrite: &ok, ..Yes::default() }),
            Push::Over => push_over_rewriting(&git, branch, &ok),
        };
        let refused = pushed.as_ref().err().and_then(|e| e.downcast_ref::<RewritesShared>()).is_some();
        prop_assert_eq!(refused, refused_by_law(kind, here, yes), "{:?} {:?} {:?} yes={}: {:?}", kind, here, push, yes, pushed.as_ref().err());
        if refused {
            prop_assert_eq!(origin_tip(&origin, branch), before, "a refused rewrite left origin as it was");
            prop_assert_eq!(Store::load(&git).unwrap().get(branch).cloned(), recorded, "a refused rewrite left the record as it was");
        }
        if pushed.is_ok() {
            prop_assert_eq!(origin_tip(&origin, branch), local, "a push that went is what is here");
        }
    }
}

/// The law's check catches a rewrite of trunk that went through without a yes: a plain
/// `git push --force` replaces origin's commit, which the refusal side of the law forbids.
#[test]
fn the_check_sees_a_rewrite() {
    own_home();
    let (t, work, _git) = repo();
    let origin = t.path().join("origin.git");
    let before = origin_tip(&origin, "main");
    std::fs::write(work.join("amended.txt"), "amended\n").unwrap();
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-q", "--amend", "--no-edit"]);
    sh(&work, &["push", "-q", "--force", "origin", "main"]);
    assert!(refused_by_law(Kind::Trunk, Here::Amend, false));
    assert_ne!(origin_tip(&origin, "main"), before, "the check must see origin moved");
}
