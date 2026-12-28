//! Law: a branch links to exactly the T3 threads that made it, the one that last committed on it
//! first: every branch of a stack one thread built links to that thread, also after it moved on
//! to the next, and a branch never links to a thread that did not make it.
//!
//! Source: `ui-flow.md` "T3 Code"; `t3.rs`'s module doc; here, 2026-12-15
//! (every pull request a thread built links to it, not only one of them; and the review of that
//! change). A thread made a branch when it committed on it in its
//! worktree while it had the worktree (`commit`, `--amend`, a merge that is not a fast-forward),
//! or when the branch is the one T3 recorded for it, or the one the worktree has checked out now
//! and the thread is the worktree's latest. Threads that committed on the branch come first, by
//! their last commit there; then the others, by when T3 last saw them busy.
//! Domain: one to three worktrees, each with a thread, doing in turn: start a branch, check out
//! another worktree's branch, commit, amend, merge trunk, fast-forward to trunk, rebase onto
//! trunk, reset to trunk, rename its branch, commit on a detached HEAD, hand the worktree to a new
//! thread; trunk moving in the main checkout between. Every step a second of its own, and each
//! thread last busy at a time drawn apart from its commits. Held apart: a branch renamed in
//! another worktree than the one that committed on it (the first one's reflog still says the old
//! name); a name used again for another branch after the first was deleted (both threads made
//! "it"); `track`'s record, which the unit tests in `t3.rs` hold.
//! Reference: `Model` follows each worktree's branch, its threads and the commits they made from
//! the steps alone, without reading git.
//! Second law: a thread's link, read the way T3 Code reads it (its `promptLinks.ts`: two parts after
//! `t3code://threads/`, each decoded once), names that computer and that thread, whatever is in the ids;
//! and it holds only what T3 leaves unescaped, so no text around it cuts it short.
//! Source: 2026-12-28, ids of delegated threads hold `:` and `%3A`.
//! Production path: `t3::Threads::from_parts` and `of`, behind the T3 thread rows on a pull
//! request's page, Open in T3 Code in a row's menu, and `murdock t3 thread`.
//! Prove it rejects: `the_check_sees_a_branch_only_looked_at`.

mod oracle;
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use murdock_core::t3::{Row, Threads, record_built};
use proptest::prelude::*;
use support::{own_home, sh};

/// When everything starts, in seconds since 1970; step `n` happens at `T0 + 10 n`.
const T0: i64 = 1_800_000_000;

/// `git` in `dir` at second `when`: the reflog line it writes carries that time.
fn git_at(dir: &Path, when: i64, args: &[&str]) -> bool {
    let date = format!("@{when} +0000");
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.email=t@example.com", "-c", "user.name=t"])
        .env("GIT_EDITOR", "true")
        .env("GIT_COMMITTER_DATE", &date)
        .env("GIT_AUTHOR_DATE", &date)
        .args(args)
        .output()
        .unwrap()
        .status
        .success()
}

fn git(dir: &Path, when: i64, args: &[&str]) {
    assert!(git_at(dir, when, args), "git {args:?} in {}", dir.display());
}

fn iso(secs: i64) -> String {
    chrono::DateTime::from_timestamp(secs, 0).unwrap().to_rfc3339()
}

#[derive(Debug, Clone)]
enum Step {
    /// `checkout -b` a new branch where the worktree is.
    Start,
    /// Check out the `n`th branch no worktree has checked out.
    Switch(usize),
    Commit,
    Amend,
    MergeTrunk,
    /// `merge --ff-only` trunk, where it can.
    FastForward,
    Rebase,
    Reset,
    Rename,
    Detach,
    /// A new thread takes the worktree over.
    Handoff,
    /// Trunk gets a commit in the main checkout.
    TrunkMoves,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => Just(Step::Start),
        2 => (0..4usize).prop_map(Step::Switch),
        4 => Just(Step::Commit),
        1 => Just(Step::Amend),
        1 => Just(Step::MergeTrunk),
        2 => Just(Step::FastForward),
        1 => Just(Step::Rebase),
        1 => Just(Step::Reset),
        1 => Just(Step::Rename),
        1 => Just(Step::Detach),
        1 => Just(Step::Handoff),
        2 => Just(Step::TrunkMoves),
    ]
}

/// A thread, from the steps alone.
struct Kept {
    worktree: usize,
    created: i64,
    updated: i64,
    recorded: String,
    /// Each branch it committed on, and when it last did.
    made: BTreeMap<String, i64>,
}

/// What each worktree and thread did, from the steps alone.
#[derive(Default)]
struct Model {
    /// Each worktree's branch, `None` while detached.
    on: Vec<Option<String>>,
    /// Each worktree's thread now: the latest made in it.
    owner: Vec<usize>,
    threads: Vec<Kept>,
    /// Which worktrees ever had a branch checked out: a rename of one another had is held apart.
    seen_by: BTreeMap<String, BTreeSet<usize>>,
}

impl Model {
    /// The threads that made `branch`: those that committed on it, the last to commit first, then
    /// the others by when they were last busy.
    fn expected(&self, branch: &str) -> Vec<usize> {
        let mut v: Vec<((bool, i64), usize)> = (0..self.threads.len())
            .filter_map(|t| {
                let k = &self.threads[t];
                let now = self.owner[k.worktree] == t && self.on[k.worktree].as_deref() == Some(branch);
                let made = k.made.get(branch).copied();
                (made.is_some() || k.recorded == branch || now)
                    .then(|| ((made.is_some(), made.unwrap_or(k.updated)), t))
            })
            .collect();
        v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        v.into_iter().map(|(_, t)| t).collect()
    }
}

struct Run {
    _tmp: tempfile::TempDir,
    common: PathBuf,
    threads: Threads,
    model: Model,
    branches: BTreeSet<String>,
}

fn id(t: usize) -> String {
    format!("thread-{t:02}")
}

fn run(steps: &[(usize, Step)], count: usize, busy: &[i64]) -> Run {
    own_home();
    let (tmp, work, _git) = support::repo();
    let mut model = Model::default();
    let mut wts: Vec<PathBuf> = Vec::new();
    let mut branches: BTreeSet<String> = BTreeSet::from(["main".to_string()]);
    // When thread `t` was last busy: apart from every step's second.
    let updated = |t: usize| T0 + 10 * busy.get(t % busy.len().max(1)).copied().unwrap_or(0) + 5;
    // An amend of trunk's first commit would start a history of its own.
    support::commit(&work, "b.txt", "two\n", "second");
    for w in 0..count {
        let wt = tmp.path().join(format!("wt{w}"));
        let b = format!("t3/{w}");
        git(&work, T0, &["worktree", "add", "-q", "-b", &b, wt.to_str().unwrap(), "main"]);
        wts.push(wt);
        model.on.push(Some(b.clone()));
        model.owner.push(w);
        model.threads.push(Kept {
            worktree: w,
            created: T0 - 100,
            updated: updated(w),
            recorded: b.clone(),
            made: BTreeMap::new(),
        });
        model.seen_by.entry(b.clone()).or_default().insert(w);
        branches.insert(b);
    }
    for (n, (w, s)) in steps.iter().enumerate() {
        let n = n + 1;
        let now = T0 + 10 * n as i64;
        let w = w % count;
        let wt = &wts[w];
        let on = model.on[w].clone();
        let owner = model.owner[w];
        match s {
            Step::Start => {
                let b = format!("b{n}");
                git(wt, now, &["checkout", "-q", "-b", &b]);
                model.seen_by.entry(b.clone()).or_default().insert(w);
                branches.insert(b.clone());
                model.on[w] = Some(b);
            }
            Step::Switch(i) => {
                let busy: BTreeSet<String> =
                    model.on.iter().flatten().cloned().chain(["main".into()]).collect();
                let free: Vec<&String> = branches.iter().filter(|b| !busy.contains(*b)).collect();
                if let Some(b) = free.get(i % free.len().max(1)).map(|b| b.to_string()) {
                    git(wt, now, &["checkout", "-q", &b]);
                    model.seen_by.entry(b.clone()).or_default().insert(w);
                    model.on[w] = Some(b);
                }
            }
            Step::Commit | Step::Amend => {
                std::fs::write(wt.join(format!("f{n}")), "x").unwrap();
                git(wt, now, &["add", "."]);
                let msg = format!("c{n}");
                let mut args = vec!["commit", "-q", "--allow-empty", "-m", &msg];
                if matches!(s, Step::Amend) {
                    args.push("--amend");
                }
                git(wt, now, &args);
                if let Some(b) = on {
                    model.threads[owner].made.insert(b, now);
                }
            }
            Step::MergeTrunk => {
                let head = sh(wt, &["rev-parse", "HEAD"]);
                git(wt, now, &["merge", "-q", "--no-ff", "--no-edit", "main"]);
                // An up-to-date merge writes no commit.
                if sh(wt, &["rev-parse", "HEAD"]) != head
                    && let Some(b) = on
                {
                    model.threads[owner].made.insert(b, now);
                }
            }
            Step::FastForward => {
                // Moves the branch to trunk's commits, which nobody made here; refused where
                // the branch has its own.
                git_at(wt, now, &["merge", "-q", "--ff-only", "main"]);
            }
            Step::Rebase => {
                // Only on a branch: a detached rebase has no branch to return to.
                if on.is_some() {
                    git(wt, now, &["rebase", "-q", "main"]);
                }
            }
            Step::Reset => git(wt, now, &["reset", "-q", "--hard", "main"]),
            Step::Rename => {
                let own = on.as_ref().is_some_and(|b| model.seen_by[b] == BTreeSet::from([w]));
                if let (true, Some(old)) = (own, on) {
                    let new = format!("r{n}");
                    git(wt, now, &["branch", "-m", &new]);
                    // The worktree's reflog says it for every thread that had the worktree, and
                    // T3 follows a rename of a thread's own branch.
                    for k in model.threads.iter_mut().filter(|k| k.worktree == w) {
                        if let Some(at) = k.made.remove(&old) {
                            k.made.insert(new.clone(), at);
                        }
                        if k.recorded == old {
                            k.recorded = new.clone();
                        }
                    }
                    model.seen_by.remove(&old);
                    model.seen_by.entry(new.clone()).or_default().insert(w);
                    branches.remove(&old);
                    branches.insert(new.clone());
                    model.on[w] = Some(new);
                }
            }
            Step::Detach => {
                git(wt, now, &["checkout", "-q", "--detach"]);
                model.on[w] = None;
            }
            Step::Handoff => {
                let t = model.threads.len();
                model.threads.push(Kept {
                    worktree: w,
                    created: now,
                    updated: updated(t),
                    recorded: on.unwrap_or_default(),
                    made: BTreeMap::new(),
                });
                model.owner[w] = t;
            }
            Step::TrunkMoves => {
                std::fs::write(work.join(format!("m{n}")), "x").unwrap();
                git(&work, now, &["add", "."]);
                git(&work, now, &["commit", "-q", "-m", &format!("trunk {n}")]);
            }
        }
    }
    let rows = model.threads.iter().enumerate().map(|(t, k)| Row {
        id: id(t),
        title: format!("Thread {t}"),
        worktree: wts[k.worktree].clone(),
        branch: k.recorded.clone(),
        created: iso(k.created),
        updated: iso(k.updated),
        ..Row::default()
    });
    let threads = Threads::from_parts("env", rows, []);
    let common = work.join(".git");
    Run { _tmp: tmp, common, threads, model, branches }
}

fn check(r: &Run) -> Result<(), TestCaseError> {
    for b in &r.branches {
        let want: Vec<String> = r.model.expected(b).into_iter().map(id).collect();
        let got: Vec<&str> = r.threads.of(&r.common, b).iter().map(|t| t.id.as_str()).collect();
        prop_assert_eq!(got, want, "branch {}", b);
    }
    Ok(())
}

fn steps() -> impl Strategy<Value = (usize, Vec<(usize, Step)>, Vec<i64>)> {
    (1..=3usize, prop::collection::vec((0..3usize, step()), 1..16), prop::collection::vec(0..18i64, 1..6))
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_branch_links_to_exactly_the_threads_that_made_it_last_committer_first(
        (count, steps, busy) in steps(),
    ) {
        check(&run(&steps, count, &busy))?;
    }
}

/// The link to a thread `id` of the computer `env`.
fn link(env: &str, id: &str) -> String {
    let tmp = tempfile::tempdir().unwrap();
    record_built(tmp.path(), "b", id).unwrap();
    let row = Row { id: id.into(), ..Row::default() };
    Threads::from_parts(env, [row], [tmp.path().to_path_buf()]).newest(tmp.path(), "b").unwrap().link.clone()
}

/// The computer and the thread T3 Code opens for `link`.
fn opened(link: &str) -> Option<(String, String)> {
    let (env, id) = link.strip_prefix("t3code://threads/")?.split_once('/')?;
    let plain = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || "_-%".contains(c));
    let read = |s: &str| murdock_core::text::decode_whole(s).filter(|_| plain(s));
    Some((read(env)?, read(id)?))
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_link_opens_the_thread_it_is_for(
        env in "[a-z0-9:%/?#. ~-]{1,12}|\\PC{1,8}",
        id in "(thread|mcp|command%3A|%25|[:%/?#. ~]|[a-z0-9]){1,8}|\\PC{1,12}",
    ) {
        prop_assert_eq!(opened(&link(&env, &id)), Some((env, id)));
    }
}

/// The first is T3 Code's own example (`promptLinks.test.ts`).
#[test]
fn a_link_is_written_as_t3_code_writes_it() {
    assert_eq!(link("env-1", "mcp:1"), "t3code://threads/env-1/mcp%3A1");
    assert_eq!(
        link("env-1", "thread:delegated-task:command%3Amcp%3A1"),
        "t3code://threads/env-1/thread%3Adelegated-task%3Acommand%253Amcp%253A1"
    );
}

/// One thread builds a stack of three and moves on each time: all three link to it.
#[test]
fn a_stack_built_in_one_thread_links_every_branch_to_it() {
    use Step::*;
    let r = run(&[(0, Start), (0, Commit), (0, Start), (0, Commit), (0, Start), (0, Commit)], 1, &[0]);
    for b in ["b1", "b3", "b5"] {
        assert_eq!(r.threads.of(&r.common, b).len(), 1, "{b}");
    }
    check(&r).unwrap();
}

/// The cases the reviews found, each once: a fast-forward makes nothing, a thread busy in its chat
/// later does not come before the one that committed later, a thread that only has the branch
/// checked out never comes before one that committed on it, and a new thread in a worktree does
/// not take over what the one before it made.
#[test]
fn a_fast_forward_a_late_chat_and_a_handed_over_worktree() {
    use Step::*;
    let r = run(&[(0, Start), (1, TrunkMoves), (0, FastForward)], 2, &[0]);
    assert!(r.threads.of(&r.common, "b1").len() == 1, "only the worktree's thread, by its HEAD");
    check(&r).unwrap();
    // Thread 1 committed on b1 after thread 0, and was busy before 0 was.
    let r =
        run(&[(0, Start), (0, Commit), (0, Detach), (1, Switch(0)), (1, Commit), (1, Detach)], 2, &[17, 0]);
    assert_eq!(
        r.threads.of(&r.common, "b1").iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        [id(1), id(0)]
    );
    check(&r).unwrap();
    // Thread 1 only has b1 checked out, and was busy after thread 0 committed on it.
    let r = run(&[(0, Start), (0, Commit), (0, Detach), (1, Switch(0))], 2, &[0, 17]);
    assert_eq!(
        r.threads.of(&r.common, "b1").iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        [id(0), id(1)]
    );
    check(&r).unwrap();
    // The new thread is given the worktree on b3, before anything was made there.
    let r = run(&[(0, Start), (0, Commit), (0, Start), (0, Handoff), (0, Commit)], 1, &[0]);
    assert_eq!(r.threads.of(&r.common, "b1").iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [id(0)]);
    assert_eq!(r.threads.of(&r.common, "b3").iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [id(1)]);
    check(&r).unwrap();
}

/// The check notices a thread that only looked at a branch being linked to it.
#[test]
fn the_check_sees_a_branch_only_looked_at() {
    use Step::*;
    let mut r = run(&[(0, Start), (0, Commit), (1, Start), (0, Switch(0))], 2, &[0]);
    assert!(check(&r).is_ok());
    // Thread 1 now "made" b1, which it never touched: the check must refuse.
    r.model.threads[1].made.insert("b1".into(), T0);
    assert!(check(&r).is_err());
}
