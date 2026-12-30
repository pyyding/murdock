//! A stack that merges into a branch that is not trunk: what follows it here, and what is told of what stays.

use std::path::PathBuf;

use murdock_core::config::Commits;
use murdock_core::flow::Report;
use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, MergeStrategy, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::effect::{Agreed, after_plan};
use murdock_core::stack::said::Landed;
use murdock_core::stack::{merge, sync, sync_after_merge, track};

mod support;
use support::*;

struct World {
    t: tempfile::TempDir,
    work: PathBuf,
    git: Recording,
    forge: FakeForge,
}

/// test ← typed-api ← error-changes, and test ← event-scope ← event-list, all open. `typed-api` is in a worktree and
/// this checkout is on main, where AGENTS.md and CLAUDE.md are in no commit and origin's main brings its own.
fn world() -> World {
    own_home_that_waits_for_no_build();
    let (t, work, git) = repo();
    sh(&work, &["push", "-q", "origin", "main:refs/heads/test"]);
    sh(&work, &["fetch", "-q", "origin"]);
    sh(&work, &["branch", "-q", "test", "origin/test"]);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.set_strategies(&[MergeStrategy::Squash]);
    let stack = [
        ("typed-api", "test"),
        ("error-changes", "typed-api"),
        ("event-scope", "test"),
        ("event-list", "event-scope"),
    ];
    for (b, onto) in stack {
        sh(&work, &["checkout", "-q", "-b", b, onto]);
        adds(&work, b);
        sh(&work, &["push", "-qu", "origin", b]);
        track(&git, b, onto).unwrap();
        let pr = forge.create_pr(&opens(b, onto)).unwrap();
        forge.set_head(pr.id, &sh(&work, &["rev-parse", b]));
    }
    forge.moves_refs(&t.path().join("origin.git"));
    sh(&work, &["checkout", "-q", "main"]);
    sh(&work, &["worktree", "add", "-q", t.path().join("wt").to_str().unwrap(), "typed-api"]);
    let origin = t.path().join("origin.git");
    for file in ["AGENTS.md", "CLAUDE.md"] {
        mate_pushes(&origin, "main", (file, "theirs\n"), file);
        std::fs::write(work.join(file), "mine\n").unwrap();
    }
    World { t, work, git, forge }
}

impl World {
    /// The merge of the lower stack, and what follows it, by what the card said before event-scope merged.
    fn merges(&self) -> (Report, Report, Agreed) {
        let rows = infos(&self.git, &self.forge);
        let plan = merge::plan_as(&self.git, &self.forge, &rows, "error-changes", Commits::One).unwrap();
        assert_eq!((plan.trunk.as_str(), plan.steps.len()), ("test", 2), "{:?}", plan.stop);
        let after = after_plan(&self.git, &self.forge, &rows, &plan).unwrap();
        assert!(!after.notes.iter().any(|n| n.starts_with("main ")), "nothing of trunk: {:?}", after.notes);
        let mut agreed = after.agreed;
        let earlier = self.forge.pr("event-scope").id;
        self.forge.merge(earlier, &Default::default()).unwrap();
        agreed.tips.remove("event-scope");
        agreed.tips.remove("event-list");
        let ran = merge::run(&self.git, &self.forge, &plan).unwrap();
        let synced = merge::sync_after(&self.git, &self.forge, &ran, &agreed).unwrap();
        (ran, synced, agreed)
    }

    fn at(&self, rev: &str) -> String {
        sh(&self.work, &["rev-parse", rev])
    }
}

fn left(report: &Report) -> Vec<String> {
    report.left.iter().map(|l| l.says.clone()).collect()
}

#[test]
fn a_merge_into_another_base_is_told_as_one_that_worked() {
    let w = world();
    let main = w.at("main");
    let (ran, synced, _) = w.merges();
    assert!(!ran.is_partial() && !synced.is_partial(), "{:?} {:?}", ran.lines(), synced.lines());
    let stays = [
        "typed-api stays: it is open in another worktree. Remove that, then sync",
        "event-scope merged earlier and is still here",
    ];
    assert_eq!(left(&synced), stays);
    let clean: Vec<bool> = synced.left.iter().map(|l| l.cleans).collect();
    assert_eq!(clean, [false, true]);
    assert!(w.git.branch_exists("typed-api") && w.git.branch_exists("event-scope"));
    assert!(!w.git.branch_exists("error-changes"));

    assert_eq!(w.at("main"), main, "trunk has nothing to do with it");
    let origin = w.t.path().join("origin.git");
    assert_eq!(w.at("test"), sh(&origin, &["rev-parse", "test"]), "the base has what merged");
    assert_eq!(
        w.at("origin/main"),
        sh(&origin, &["rev-parse", "main"]),
        "what sits on trunk may move onto it"
    );
    assert_eq!(std::fs::read_to_string(w.work.join("AGENTS.md")).unwrap(), "mine\n");

    let said = Landed::all(vec![1, 2], "test").says(Some(&synced));
    assert_eq!(said.title, "Merged #1 and #2 into test");
    let detail = said.detail.unwrap();
    assert_eq!(detail, stays.join(". "), "what went as planned is on the page");

    let asked = sync(&w.git, &w.forge).unwrap();
    assert!(!asked.is_partial(), "{:?}", asked.lines());
    let trunk = "main was not updated: AGENTS.md and CLAUDE.md in your checkout are not in git, and main now brings \
                 its own. Move them away, then sync";
    assert!(left(&asked).iter().any(|l| l == trunk), "{:?}", asked.lines());
    assert!(!w.git.branch_exists("event-scope"), "the clean-up took it: {:?}", asked.lines());
}

/// The base is what this merge is about, so why it could not follow is said, and it is no failure either.
#[test]
fn a_base_that_cannot_follow_says_why() {
    let w = world();
    for file in ["AGENTS.md", "CLAUDE.md"] {
        std::fs::remove_file(w.work.join(file)).unwrap();
    }
    sh(&w.work, &["checkout", "-q", "test"]);
    std::fs::write(w.work.join("typed-api"), "mine\n").unwrap();
    let was = w.at("test");
    let (_, synced, _) = w.merges();
    assert!(!synced.is_partial(), "{:?}", synced.lines());
    let says = "test was not updated: typed-api in your checkout is not in git, and test now brings its own. Move \
                it away, then pull test";
    assert!(left(&synced).iter().any(|l| l == says), "{:?}", synced.lines());
    assert_eq!(w.at("test"), was);
}

/// What broke still stops it, beside what is left on purpose.
#[test]
fn what_breaks_after_a_merge_is_a_failure_still() {
    let w = world();
    let (_, _, agreed) = w.merges();
    sh(&w.work, &["checkout", "-q", "-b", "above", "typed-api"]);
    adds(&w.work, "above");
    sh(&w.work, &["push", "-qu", "origin", "above"]);
    track(&w.git, "above", "typed-api").unwrap();
    let pr = w.forge.create_pr(&opens("above", "typed-api")).unwrap();
    w.forge.set_head(pr.id, &w.at("above"));
    let mut agreed = agreed;
    agreed.tips.insert("above".into(), w.at("above"));
    w.forge.refuse_next("update_pr_destination", 1, "the host said no");
    let synced = sync_after_merge(&w.git, &w.forge, &agreed, true).unwrap();
    let why = synced.stopped.as_ref().map(|s| s.describe()).unwrap_or_default();
    assert!(why.contains("the host said no"), "{:?}", synced.lines());
    assert_eq!(w.forge.pr("typed-api").state, PrState::Merged);
}
