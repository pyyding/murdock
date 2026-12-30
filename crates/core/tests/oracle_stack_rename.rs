//! Law: a rename never loses a local pull request, a parent link or a child's stacking, and an
//! undo puts everything back as it was (`stack::rename`).
//!
//! Source: decided 2026-12-17: a branch can be renamed, after an agent re-tracked
//! five local pull requests by hand onto their renamed parents; `docs/stacking-model.md`
//! decision 32.
//! Domain: one to five branches over trunk, each stacked on trunk or an earlier one, tracked or
//! not, with a title, a description, an artifact, a hidden offer and a linked worktree or none; a hop
//! between two of them and the parent new local pull requests open onto, or none; any one renamed
//! to a fresh name, with a slash or not.
//! Three tests, a third of a run each, by where the renamed branch is checked out: here, in a
//! linked worktree, nowhere.
//! Reference: everything read before, with the old name written as the new one by hand
//! (`expected`); after the undo, the same reads equal to the first.
//! Production path: `stack::rename::{plan, run}`, then `Git::written_since` and `Undo::apply`, what
//! `murdock rename` and `murdock undo` (and the app's Rename and its toast's Undo) run.
//! A second law, on each host: renaming a branch origin and the host have keeps its pull
//! request's text, destination, draft and reviewers on a new one from the new name, points what
//! was onto the old name at it, closes the old one with one note and leaves the old name nowhere;
//! a failure at any step, the host's answer lost or refused, is finished by running it again, to
//! the same end with one open pull request and one note, and with the commit a teammate pushed to
//! the old name meanwhile on the new one. A test for each host, a third of a run each, drawn anew
//! every run.
//! Prove it rejects: `the_reference_sees_a_lost_child`.

mod oracle;
mod support;

use murdock_core::forge::fake::opens;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::git::Git;
use murdock_core::git::journal::{self, By, Recording, Way};
use murdock_core::progress::{CHECKING, Progress, State};
use murdock_core::review::kept_files;
use murdock_core::stack::asked;
use murdock_core::stack::deed::Changed;
use murdock_core::stack::rename::{Plan, plan, run};
use murdock_core::stack::{Hop, PrField, Store, Tracked, dismiss_offer, set_pr_text, submit_all, track};
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use support::*;

#[derive(Debug, Clone)]
struct Branch {
    /// The branch it sits on: `None` for trunk, else an earlier one's index.
    on: Option<usize>,
    tracked: bool,
    titled: bool,
    described: bool,
    artifact: bool,
    dismissed: bool,
    worktree: bool,
}

fn branch(i: usize) -> impl Strategy<Value = Branch> {
    let on = if i == 0 { Just(None).boxed() } else { prop::option::of(0..i).boxed() };
    (on, prop::array::uniform6(any::<bool>())).prop_map(|(on, f)| Branch {
        on,
        tracked: f[0],
        titled: f[1],
        described: f[2],
        artifact: f[3],
        dismissed: f[4],
        worktree: f[5],
    })
}

#[derive(Debug, Clone)]
struct World {
    branches: Vec<Branch>,
    hop: Option<(prop::sample::Index, prop::sample::Index)>,
    opens_onto: Option<prop::sample::Index>,
}

fn world(least: usize) -> impl Strategy<Value = World> {
    let branches = (least..=5usize).prop_flat_map(|n| (0..n).map(branch).collect::<Vec<_>>());
    (
        branches,
        prop::option::of(any::<(prop::sample::Index, prop::sample::Index)>()),
        prop::option::of(any::<prop::sample::Index>()),
    )
        .prop_map(|(branches, hop, opens_onto)| World { branches, hop, opens_onto })
}

fn name(i: usize) -> String {
    format!("b{i}")
}

/// Everything the law speaks of, read with plain git and the files themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Read {
    tips: BTreeMap<String, String>,
    head: String,
    store: Store,
    files: BTreeMap<String, String>,
    worktrees: BTreeMap<String, String>,
}

fn read(work: &Path, git: &Git) -> Read {
    let dir = git.git_common_dir().join(murdock_core::brand::ID);
    let mut files = BTreeMap::new();
    walk(&dir, &dir.join("assets"), &mut files);
    let mut worktrees = BTreeMap::new();
    for entry in sh(work, &["worktree", "list", "--porcelain"]).split("\n\n").skip(1) {
        let path = entry.lines().find_map(|l| l.strip_prefix("worktree ")).unwrap_or_default();
        let branch = entry.lines().find_map(|l| l.strip_prefix("branch refs/heads/")).unwrap_or_default();
        worktrees.insert(path.to_string(), branch.to_string());
    }
    Read {
        tips: tips(work),
        head: sh(work, &["symbolic-ref", "--short", "HEAD"]),
        store: Store::load(git).unwrap(),
        files,
        worktrees,
    }
}

fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = f.path();
        if path.is_dir() {
            walk(root, &path, out);
        } else if path.extension().is_some_and(|e| e == "json") {
            let key = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            out.insert(key, std::fs::read_to_string(&path).unwrap());
        }
    }
}

/// `before` with `from` called `to`, written out by hand.
fn expected(before: &Read, git: &Git, from: &str, to: &str) -> Read {
    let swap = |b: &str| if b == from { to.to_string() } else { b.to_string() };
    let mut out = before.clone();
    out.tips = before.tips.iter().map(|(b, s)| (swap(b), s.clone())).collect();
    out.head = swap(&before.head);
    out.store.branches = before
        .store
        .branches
        .iter()
        .map(|(b, t)| {
            let mut t: Tracked = t.clone();
            t.parent = swap(&t.parent);
            (swap(b), t)
        })
        .collect();
    out.store.dismissed = before.store.dismissed.iter().map(|(b, at)| (swap(b), at.clone())).collect();
    out.store.kept = before.store.kept.iter().map(|(b, pr)| (swap(b), *pr)).collect();
    out.store.hop = before.store.hop.as_ref().map(|h| Hop { from: swap(&h.from), to: swap(&h.to) });
    out.store.opens_onto = before.store.opens_onto.as_deref().map(swap);
    let root = git.git_common_dir().join(murdock_core::brand::ID);
    let rel = |p: PathBuf| p.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
    let (was, is) =
        (rel(kept_files::list_file(git, from).unwrap()), rel(kept_files::list_file(git, to).unwrap()));
    out.files = before
        .files
        .iter()
        .map(|(k, v)| (if *k == was { is.clone() } else { k.clone() }, v.clone()))
        .collect();
    out.worktrees = before.worktrees.iter().map(|(p, b)| (p.clone(), swap(b))).collect();
    out
}

/// The world: trunk, then each branch with a commit of its own on the one it sits on.
fn build(work: &Path, git: &Recording, w: &World) {
    let all = &w.branches;
    for (i, b) in all.iter().enumerate() {
        let on = b.on.map(name).unwrap_or_else(|| "main".into());
        sh(work, &["checkout", "-q", "-b", &name(i), &on]);
        commit(work, &format!("{}.txt", name(i)), &format!("{i}\n"), &format!("{}: work", name(i)));
        if b.tracked || b.titled || b.described {
            track(git, &name(i), &on).unwrap();
        }
        if b.titled {
            set_pr_text(git, &name(i), &on, PrField::Title, &format!("Does {i}")).unwrap();
        }
        if b.described {
            set_pr_text(git, &name(i), &on, PrField::Description, &format!("Why {i}\n\nand how")).unwrap();
        }
        if b.artifact {
            let shot = work.parent().unwrap().join(format!("shot-{i}.png"));
            std::fs::write(&shot, format!("picture {i}")).unwrap();
            kept_files::add(git, &name(i), &shot, Some("before"), false).unwrap();
        }
        if b.dismissed {
            dismiss_offer(git, &name(i)).unwrap();
        }
    }
    let n = all.len();
    if w.hop.is_some() || w.opens_onto.is_some() {
        let mut store = Store::load(git).unwrap();
        // Where that goes a kept one goes too.
        store.kept = w.hop.map(|(a, _)| (name(a.index(n)), 7)).into_iter().collect();
        store.hop = w.hop.map(|(a, b)| Hop { from: name(a.index(n)), to: name(b.index(n)) });
        store.opens_onto = w.opens_onto.map(|o| name(o.index(n)));
        store.save(git, "the world's hop and new parent").unwrap();
    }
}

/// Each branch marked for one gets a linked worktree, but the one checked out here.
fn worktrees(work: &Path, w: &World) {
    let here = sh(work, &["symbolic-ref", "--short", "HEAD"]);
    for (i, b) in w.branches.iter().enumerate() {
        if b.worktree && name(i) != here {
            let path = work.parent().unwrap().join(format!("wt-{i}"));
            sh(work, &["worktree", "add", "-q", path.to_str().unwrap(), &name(i)]);
        }
    }
}

/// Where the renamed branch is checked out: a test for each, so that every run has all three.
#[derive(Debug, Clone, Copy)]
enum Out {
    Here,
    /// In a linked worktree, with another branch checked out here.
    Linked,
    Nowhere,
}

#[derive(Debug, Clone)]
struct Local {
    w: World,
    /// The branch renamed, and the one checked out here.
    pick: usize,
    at: usize,
    slash: bool,
}

fn local(out: Out) -> impl Strategy<Value = Local> {
    let least = if matches!(out, Out::Here) { 1 } else { 2 };
    (world(least), any::<prop::sample::Index>(), any::<prop::sample::Index>(), any::<bool>()).prop_map(
        move |(mut w, pick, other, slash)| {
            let n = w.branches.len();
            let pick = pick.index(n);
            let at = match out {
                Out::Here => pick,
                Out::Linked | Out::Nowhere => (pick + 1 + other.index(n - 1)) % n,
            };
            if !matches!(out, Out::Here) {
                w.branches[pick].worktree = matches!(out, Out::Linked);
            }
            Local { w, pick, at, slash }
        },
    )
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 16, ..oracle::config() })]

    #[test]
    fn a_rename_of_the_branch_checked_out_here_keeps_everything_and_undo_puts_it_back(c in local(Out::Here)) {
        local_law(&c)?;
    }

    #[test]
    fn a_rename_of_a_branch_in_a_linked_worktree_keeps_everything_and_undo_puts_it_back(c in local(Out::Linked)) {
        local_law(&c)?;
    }

    #[test]
    fn a_rename_of_a_branch_not_checked_out_keeps_everything_and_undo_puts_it_back(c in local(Out::Nowhere)) {
        local_law(&c)?;
    }
}

fn local_law(c: &Local) -> Result<(), TestCaseError> {
    let w = &c.w;
    let (_t, work, git) = repo();
    build(&work, &git, w);
    let from = name(c.pick);
    let to = if c.slash { format!("team/{from}-renamed") } else { format!("{from}-renamed") };
    sh(&work, &["checkout", "-q", &name(c.at)]);
    worktrees(&work, w);
    let before = read(&work, &git);
    let tips = git.tips();

    let p = plan(&git, None, &from, &to).unwrap();
    prop_assert!(!p.reaches_host());
    let done = run(&git, None, &p, false).unwrap();
    prop_assert!(done.stopped.is_none(), "{:?}", done);
    prop_assert_eq!(read(&work, &git), expected(&before, &git, &from, &to), "renamed {} to {}", from, to);

    let undo = git.written_since(&tips, &["main".into()]).unwrap().undo.expect("a way back");
    undo.check(&git).unwrap();
    undo.apply(&git).unwrap();
    prop_assert_eq!(read(&work, &git), before, "the undo of {} to {}", from, to);
    Ok(())
}

/// One thing that goes wrong during a run, put in before it.
#[derive(Debug, Clone, Copy)]
enum Fail {
    /// Origin refuses the push of the new name.
    Push,
    /// Origin takes the push and the answer is lost.
    LostPush,
    /// Origin refuses to delete the old name.
    Delete,
    /// The host refuses the call, or makes it and the answer is lost.
    Call(&'static str, bool),
    /// The stack cannot be written here: the rename stops after the branch is renamed.
    Store,
}

impl Fail {
    fn kind(self) -> String {
        match self {
            Fail::Push => "push refused".into(),
            Fail::LostPush => "push lost".into(),
            Fail::Delete => "delete refused".into(),
            Fail::Call(call, true) => format!("{call} lost"),
            Fail::Call(call, false) => format!("{call} refused"),
            Fail::Store => "store here".into(),
        }
    }
}

const CALLS: [&str; 5] = ["create_pr", "set_reviewers", "update_pr_destination", "comment", "decline"];

fn fail() -> impl Strategy<Value = Fail> {
    prop_oneof![
        1 => Just(Fail::Push),
        1 => Just(Fail::LostPush),
        1 => Just(Fail::Delete),
        1 => Just(Fail::Store),
        8 => (prop::sample::select(CALLS.to_vec()), any::<bool>()).prop_map(|(c, lost)| Fail::Call(c, lost)),
        // A lost answer from linking the stack cannot be told from a refusal; only refused.
        1 => Just(Fail::Call("link_stack", false)),
    ]
}

/// What a teammate does while the rename runs: just before the host is asked `call`.
#[derive(Debug, Clone, Copy)]
enum Teammate {
    /// Opens a pull request onto the old name.
    Pr,
    /// Pushes a commit to the old name on origin.
    Push,
}

const BEFORE: [&str; 6] =
    ["create_pr", "set_reviewers", "update_pr_destination", "comments", "decline", "list_open_prs"];

#[derive(Debug, Clone)]
struct HostCase {
    kind: ProviderKind,
    depth: usize,
    /// Which branch is renamed, taken modulo the depth.
    pick: usize,
    draft: bool,
    reviewed: bool,
    slash: bool,
    cached: bool,
    stacks: bool,
    fails: Vec<Fail>,
    teammate: Option<(Teammate, &'static str)>,
}

fn host_case(kind: ProviderKind) -> impl Strategy<Value = HostCase> {
    (
        2..=4usize,
        0..4usize,
        prop::array::uniform5(any::<bool>()),
        prop::collection::vec(fail(), 0..=3),
        prop::option::of((
            prop_oneof![Just(Teammate::Pr), Just(Teammate::Push)],
            prop::sample::select(BEFORE.to_vec()),
        )),
    )
        .prop_map(move |(depth, pick, f, fails, teammate)| HostCase {
            kind,
            depth,
            pick,
            draft: f[0],
            reviewed: f[1],
            slash: f[2],
            cached: f[3],
            stacks: f[4],
            fails,
            teammate,
        })
}

/// A pre-receive hook on the bare origin that runs `then` once, on the first push that deletes
/// `branch` (`deletes`) or the first that puts it. Any other push, a teammate's to another branch,
/// passes it by.
fn once(origin: &Path, branch: &str, deletes: bool, then: &str) {
    let hook = origin.join("hooks").join("pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    let want = if deletes { "yes" } else { "no" };
    let script = format!(
        "#!/bin/sh\nlines=$(cat)\nmine=$(echo \"$lines\" | while read old new name; do \
         [ \"$name\" = refs/heads/{branch} ] || continue; \
         case \"$new\" in *[!0]*) echo no;; *) echo yes;; esac; done)\n\
         case \"$mine\" in *{want}*) ;; *) exit 0;; esac\nrm -f \"$0\"\n{then}\n"
    );
    support::write_program(&hook, &script);
}

/// Which kinds of failure fired in a case, so a seeded case whose own kind did not fails it.
type Fired = BTreeSet<String>;

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 32, ..oracle::config() })]

    #[test]
    fn a_rename_on_github_keeps_the_pull_request_and_finishes_after_any_failure(c in host_case(ProviderKind::GitHub)) {
        host_law(&c, &mut Fired::default()).map_err(TestCaseError::fail)?;
    }

    #[test]
    fn a_rename_on_gitlab_keeps_the_pull_request_and_finishes_after_any_failure(c in host_case(ProviderKind::GitLab)) {
        host_law(&c, &mut Fired::default()).map_err(TestCaseError::fail)?;
    }

    #[test]
    fn a_rename_on_bitbucket_keeps_the_pull_request_and_finishes_after_any_failure(c in host_case(ProviderKind::Bitbucket)) {
        host_law(&c, &mut Fired::default()).map_err(TestCaseError::fail)?;
    }
}

/// Each kind of failure, and each thing a teammate does, on a case where it must fire: the same
/// cases every run, so what the law reaches does not hang on the draw.
#[test]
fn each_kind_of_failure_fires_on_a_case_of_its_own() {
    for (i, (c, kind)) in seeded().into_iter().enumerate() {
        let mut fired = Fired::default();
        host_law(&c, &mut fired).unwrap_or_else(|e| panic!("seeded case {i}, {c:?}: {e}"));
        assert!(fired.contains(&kind), "{kind} did not fire on its own case {c:?}: {fired:?}");
    }
}

/// One case for every kind of failure and teammate, with what must fire on it: a stack of three
/// with the first renamed, reviewers asked and the host linking stacks, so every call is made.
fn seeded() -> Vec<(HostCase, String)> {
    let mut fails =
        vec![Fail::Push, Fail::LostPush, Fail::Delete, Fail::Store, Fail::Call("link_stack", false)];
    for call in CALLS {
        fails.extend([Fail::Call(call, true), Fail::Call(call, false)]);
    }
    let kinds = [ProviderKind::GitHub, ProviderKind::GitLab, ProviderKind::Bitbucket];
    let case = |i: usize, fails: Vec<Fail>, teammate| HostCase {
        kind: kinds[i % kinds.len()],
        depth: 3,
        pick: 0,
        draft: false,
        reviewed: true,
        slash: i % 2 == 1,
        cached: i.is_multiple_of(2),
        stacks: true,
        fails,
        teammate,
    };
    let mut out: Vec<(HostCase, String)> =
        fails.iter().enumerate().map(|(i, f)| (case(i, vec![*f], None), f.kind())).collect();
    let n = out.len();
    out.push((case(n, vec![], Some((Teammate::Pr, "create_pr"))), "teammate pr".into()));
    out.push((case(n + 1, vec![], Some((Teammate::Push, "create_pr"))), "teammate push".into()));
    out
}

/// Cases the campaign found, run every time. A teammate's push to the old name met the hook
/// that stood for origin refusing our push of the new one, which this run did not make
/// (2026-12-17).
#[test]
fn a_teammate_push_is_not_taken_for_ours() {
    let c = HostCase {
        kind: ProviderKind::GitHub,
        depth: 2,
        pick: 0,
        draft: false,
        reviewed: true,
        slash: false,
        cached: false,
        stacks: false,
        fails: vec![Fail::Call("create_pr", false), Fail::Push],
        teammate: Some((Teammate::Push, "set_reviewers")),
    };
    host_law(&c, &mut Fired::default()).unwrap();
}

/// A run after one that posted its note, with the decline refused both times (2026-12-17).
#[test]
fn a_run_after_one_that_left_its_note() {
    let c = HostCase {
        kind: ProviderKind::GitHub,
        depth: 3,
        pick: 0,
        draft: false,
        reviewed: false,
        slash: false,
        cached: false,
        stacks: false,
        fails: vec![Fail::Call("decline", false), Fail::Delete, Fail::Call("decline", false)],
        teammate: Some((Teammate::Push, "update_pr_destination")),
    };
    host_law(&c, &mut Fired::default()).unwrap();
}

/// The second law. What fails on the way: the host refuses, or makes the write and loses the answer; origin refuses or
/// loses a push; the stack here is not written. What a teammate does meanwhile: a pull request onto the old name, or a
/// push to it. The upstream ends under the new name too.
/// A run that moved a ref here is written down, with no way back when it wrote to the host or deleted the old
/// name there, and only where it tried to. One that moved none is not written down, whatever it told the host.
/// Noting a push whose answer was lost is what a fetch does: no record, unless the host was told more.
fn host_law(c: &HostCase, fired: &mut Fired) -> Result<(), String> {
    macro_rules! check {
        ($cond:expr, $($why:tt)+) => { if !$cond { return Err(format!($($why)+)); } };
    }
    let (t, work, git) = repo();
    let names: Vec<String> = (0..c.depth).map(name).collect();
    for (i, b) in names.iter().enumerate() {
        let on = if i == 0 { "main".to_string() } else { names[i - 1].clone() };
        sh(&work, &["checkout", "-q", "-b", b, &on]);
        commit(&work, &format!("{b}.txt"), "x\n", &format!("{b}: work"));
        track(&git, b, &on).unwrap();
    }
    sh(&work, &["checkout", "-q", "main"]);
    let fake = Arc::new(FakeForge::new(c.kind));
    if c.stacks {
        fake.links_stacks();
    }
    let cached = Cached::new(fake.clone());
    let forge: &dyn Forge = if c.cached { &cached } else { fake.as_ref() };
    submit_all(&git, forge, &asks_as_planned(&git, forge)).unwrap();
    let k = c.pick % c.depth;
    let from = names[k].clone();
    let to = if c.slash { format!("team/{from}") } else { format!("{from}-renamed") };
    let old = fake.pr(&from);
    if c.draft {
        fake.set_draft(&from, true);
    }
    let member = fake.members().unwrap().into_iter().find(|m| m.id != "me");
    if c.reviewed
        && let Some(m) = &member
    {
        fake.set_reviewers(old.id, &[m.id.as_str()]).unwrap();
    }
    let old = fake.get_pr(old.id).unwrap();
    let child = names.get(k + 1).map(|c| fake.pr(c).id);
    let store_before = Store::load(&git).unwrap();
    let origin = t.path().join("origin.git");
    let on_origin = |b: &str| !sh(&work, &["ls-remote", "origin", &format!("refs/heads/{b}")]).is_empty();

    let first = plan(&git, Some(forge), &from, &to).map_err(|e| format!("{e:#}"))?;
    check!(first.replaces().is_some(), "the open pull request is replaced");
    check!(run(&git, Some(forge), &first, false).is_err(), "not without --replace-pr");
    check!(first.loss().is_some_and(|l| l.contains("comment")), "the loss is said first");

    let theirs = Arc::new(Mutex::new(None::<u64>));
    let came = Arc::new(AtomicBool::new(false));
    if let Some((who, call)) = c.teammate {
        let (fake, theirs, came) = (fake.clone(), theirs.clone(), came.clone());
        let (from, origin) = (from.clone(), origin.clone());
        fake.clone().before_next(call, 1, move || {
            came.store(true, Ordering::SeqCst);
            match who {
                Teammate::Pr => {
                    *theirs.lock().unwrap() = Some(fake.open_as("Teammate Two", "their-work", &from))
                }
                Teammate::Push => {
                    mate_pushes(&origin, &from, ("theirs.txt", "theirs\n"), "theirs");
                }
            }
        });
    }

    let no_store = git.git_common_dir().join("hooks/reference-transaction");
    let hook = origin.join("hooks").join("pre-receive");
    let mut pending: Vec<(Fail, usize)> = Vec::new();
    let mut done = false;
    let mut fails = c.fails.iter().copied();
    for round in 0..12 {
        let p = match plan(&git, Some(forge), &from, &to) {
            Ok(p) => p,
            Err(e) if format!("{e:#}").contains(&format!("`pull {from}` first")) => {
                sh(&work, &["fetch", "-q", "origin"]);
                sh(&work, &["branch", "-f", &from, &format!("origin/{from}")]);
                continue;
            }
            Err(e) => return Err(format!("round {round}: the plan refused: {e:#}")),
        };
        let fail = fails.next();
        match fail {
            Some(Fail::Push) => once(&origin, &to, false, "echo 'no pushes' >&2; exit 1"),
            Some(Fail::LostPush) => once(
                &origin,
                &to,
                false,
                "echo \"$lines\" | while read old new name; do env -u GIT_QUARANTINE_PATH git update-ref \"$name\" \"$new\"; done\necho 'the answer was lost' >&2; exit 1",
            ),
            Some(Fail::Delete) => once(&origin, &from, true, "echo 'no deletes' >&2; exit 1"),
            Some(Fail::Store) => write_hook(
                &no_store,
                &format!(
                    "#!/bin/sh\n[ \"$1\" = prepared ] && grep -q ' {}$' && exit 1\nexit 0\n",
                    murdock_core::brand::DATA_REF
                ),
            ),
            Some(f @ Fail::Call(call, lost)) => {
                fake.refuse_next(call, 1, if lost { "lost" } else { "the host said no" });
                pending.push((f, fake.calls(call)));
            }
            None => {}
        }
        let writes = fake.writes().len();
        let had_from = on_origin(&from);
        let refs = |of: &str| {
            let all = sh(&work, &["for-each-ref", of]);
            all.lines()
                .filter(|l| !l.contains("\trefs/murdock/undo/"))
                .map(|l| format!("{l}\n"))
                .collect::<String>()
        };
        let (ours, origins) = (|| refs("refs/heads") + &refs("refs/murdock"), || refs("refs/remotes"));
        let (ours_before, origins_before) = (ours(), origins());
        let shown = [p.does(), p.plain()].concat().join("\n");
        let id = |w: &str| w.len() >= 7 && w.bytes().all(|b| b.is_ascii_hexdigit());
        check!(!shown.split(|c: char| !c.is_alphanumeric()).any(id), "a commit is named: {shown}");
        check!(p.deeds().iter().all(|d| shown.contains(&format!("#{}", d.pr))), "one is not named: {shown}");
        let progress = Progress::planned(p.does());
        let (out, record) = {
            let _on = progress.attach();
            journal::recorded(&git, By::Command, "a rename", |git| run(git, Some(forge), &p, true)).unwrap()
        };
        if fail.is_none() && !came.load(Ordering::SeqCst) && out.as_ref().is_ok_and(|r| r.stopped.is_none()) {
            let ran: Vec<_> = progress
                .snapshot()
                .1
                .into_iter()
                .filter(|s| s.title != CHECKING)
                .map(|s| (s.title, s.state))
                .collect();
            let said: Vec<_> = p.does().into_iter().map(|title| (title, State::Done)).collect();
            check!(ran == said, "it said {said:?} and did {ran:?}");
        }
        let no_way = matches!(&record.entry, Some(e) if matches!(e.way, Way::None(_)));
        match fail {
            Some(f @ (Fail::Push | Fail::LostPush | Fail::Delete)) if !hook.exists() => {
                fired.insert(f.kind());
            }
            Some(Fail::Store) if out.as_ref().is_ok_and(|r| r.describe().contains("renaming it here")) => {
                fired.insert(Fail::Store.kind());
            }
            _ => {}
        }
        let _ = std::fs::remove_file(&hook);
        let _ = std::fs::remove_file(&no_store);
        pending.retain(|(f, at)| match f {
            Fail::Call(call, _) if fake.calls(call) > *at => {
                fired.insert(f.kind());
                false
            }
            _ => true,
        });
        let r = match out {
            Ok(r) => r,
            Err(e) if e.is::<Changed>() || format!("{e:#}").contains(&format!("`pull {from}` first")) => {
                check!(
                    fake.writes().len() == writes && ours() == ours_before,
                    "refused, and it wrote: {e:#}"
                );
                continue;
            }
            Err(e) => return Err(format!("round {round}: the run refused: {e:#}")),
        };
        let wrote = fake.writes().len() > writes;
        let deleted = had_from && !on_origin(&from);
        let noted = origins() != origins_before;
        let must = ours() != ours_before || (c.cached && noted && wrote);
        check!(
            if record.entry.is_some() { must || noted } else { !must },
            "round {round}: {:?}, wrote {:?}, deleted {deleted}: {r:?}",
            record.entry,
            &fake.writes()[writes..]
        );
        check!(
            !c.cached
                || record.entry.is_none()
                || no_way == (wrote || deleted)
                || (no_way && r.stopped.is_some()),
            "round {round}: {:?}, wrote {:?}, deleted {deleted}: {r:?}",
            record.entry,
            &fake.writes()[writes..]
        );
        let said = p.told(r.clone()).done.join("\n");
        check!(!said.split(|c: char| !c.is_alphanumeric()).any(id), "a commit is told: {said}");
        if r.stopped.is_none() {
            check!(said.starts_with(&format!("Renamed {from} to {to}")), "it is not told first: {said}");
            done = true;
            break;
        }
    }
    check!(done, "no run finished");
    if came.load(Ordering::SeqCst) {
        let who = if matches!(c.teammate, Some((Teammate::Pr, _))) { "teammate pr" } else { "teammate push" };
        fired.insert(who.into());
    }

    let open: Vec<_> = fake
        .list_open_prs()
        .unwrap()
        .into_iter()
        .filter(|p| p.source_branch == from || p.source_branch == to)
        .collect();
    check!(open.len() == 1, "one open pull request: {open:?}");
    let new = fake.get_pr(open[0].id).unwrap();
    check!(new.source_branch == to, "from {to}: {new:?}");
    check!(
        (&new.title, &new.description, &new.destination_branch, new.draft)
            == (&old.title, &old.description, &old.destination_branch, old.draft),
        "the text, destination and draft: {new:?}"
    );
    let ids = |p: &murdock_core::forge::PullRequest| {
        p.reviewers.iter().filter_map(|r| r.id.clone()).collect::<Vec<_>>()
    };
    let later = old.draft && c.kind.tells_on_drafts();
    let waits: Vec<_> = asked::waiting(&git, &new).unwrap().into_iter().map(|m| m.id).collect();
    let (now, once_ready) = if later { (vec![], ids(&old)) } else { (ids(&old), vec![]) };
    check!((ids(&new), &waits) == (now, &once_ready), "the reviewers asked, and kept: {new:?}, {waits:?}");
    check!(fake.get_pr(old.id).unwrap().state == PrState::Declined, "#{} is declined", old.id);
    let notes = fake.comments_of(old.id).into_iter().filter(|c| c.body.contains("continues in")).count();
    check!(notes == 1, "one note on #{}, not {notes}", old.id);
    let theirs = *theirs.lock().unwrap();
    for id in child.into_iter().chain(theirs) {
        let dest = fake.get_pr(id).unwrap().destination_branch;
        check!(dest == to, "#{id} goes to {to}, not {dest}");
    }
    let tip = sh(&work, &["rev-parse", &to]);
    check!(git.remote_tip("origin", &to) == Some(tip.clone()), "origin has {to} at {tip}");
    if came.load(Ordering::SeqCst) && matches!(c.teammate, Some((Teammate::Push, _))) {
        let kept = sh(&work, &["log", "--format=%s", &to]).lines().any(|l| l == "theirs");
        check!(kept, "the commit a teammate pushed to {from} is on {to}");
    }
    // A full ref: a bare name also matches `team/b0`'s ending.
    check!(!on_origin(&from), "origin has no {from}");
    check!(
        sh(&work, &["config", &format!("branch.{to}.merge")]) == format!("refs/heads/{to}"),
        "{to} pulls from origin's {to}"
    );
    let store = Store::load(&git).unwrap();
    check!(store.branches.len() == store_before.branches.len(), "no local pull request lost");
    check!(store.get(&to).unwrap().parent == store_before.get(&from).unwrap().parent, "the parent kept");
    let upstream = store.get(&to).unwrap().upstream.clone().map(|u| (u.branch, u.head));
    check!(upstream == Some((to.clone(), tip.clone())), "the upstream is {to} at {tip}: {upstream:?}");
    for c in store_before.children(&from) {
        check!(store.get(&c).unwrap().parent == to, "{c} stacked on {to}");
    }
    check!(store.get(&from).is_none(), "nothing left under {from}");
    Ok(())
}

/// One branch `a` on trunk, pushed with its pull request open.
fn pushed(kind: ProviderKind) -> (tempfile::TempDir, PathBuf, Recording, FakeForge) {
    let (t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "a"]);
    commit(&work, "a.txt", "a\n", "a: work");
    track(&git, "a", "main").unwrap();
    sh(&work, &["checkout", "-q", "main"]);
    let forge = FakeForge::new(kind);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    (t, work, git, forge)
}

/// Someone else's pull request is not renamed out from under them: refused, nothing changed.
#[test]
fn another_persons_pull_request_is_refused() {
    let (_t, work, git, forge) = pushed(ProviderKind::GitHub);
    forge.set_author("a", "Teammate One");
    let e = plan(&git, Some(&forge), "a", "b").unwrap_err();
    assert!(format!("{e:#}").contains("Teammate One"), "{e:#}");
    assert!(git.branch_exists("a"));
    assert!(sh(&work, &["ls-remote", "origin", "refs/heads/b"]).is_empty());
}

/// Two open pull requests from one branch: which one moves is not guessed.
#[test]
fn a_second_open_pull_request_is_refused() {
    let (_t, _work, git, forge) = pushed(ProviderKind::Bitbucket);
    let first = forge.pr("a");
    forge.set_state("a", PrState::Declined);
    let req = murdock_core::forge::CreatePr { title: "again".into(), ..opens("a", "main") };
    forge.create_pr(&req).unwrap();
    forge.set_state("a", PrState::Open);
    assert_eq!(forge.get_pr(first.id).unwrap().state, PrState::Open);
    let e = plan(&git, Some(&forge), "a", "b").unwrap_err();
    assert!(format!("{e:#}").contains("2 pull requests are open from a"), "{e:#}");
}

/// A teammate's push after the plan was shown: the run refuses before it writes anything.
#[test]
fn a_push_to_origin_after_the_plan_stops_the_run() {
    let (t, work, git, forge) = pushed(ProviderKind::GitLab);
    let p = plan(&git, Some(&forge), "a", "b").unwrap();
    mate_pushes(&t.path().join("origin.git"), "a", ("b.txt", "b\n"), "a: theirs");
    let e = run(&git, Some(&forge), &p, true).expect_err("refused");
    assert!(format!("{e:#}").contains("`pull a` first"), "{e:#}");
    assert!(git.branch_exists("a"));
    assert!(sh(&work, &["ls-remote", "origin", "refs/heads/b"]).is_empty());
    assert_eq!(forge.pr("a").state, PrState::Open);
}

/// The card names the commits that were never pushed, for the new pull request. One made after it was drawn does
/// not go up on that yes.
#[test]
fn a_commit_made_after_the_card_does_not_go_up_unseen() {
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let new = |p: &Plan| p.news.clone();
    assert_eq!(new(&plan(&git, Some(&forge), "a", "b").unwrap()), [""; 0], "all of it is there");
    let commits = |says: &str| {
        sh(&work, &["checkout", "-q", "a"]);
        commit(&work, says, "x\n", says);
        sh(&work, &["checkout", "-q", "main"]);
    };
    commits("Say what is new");
    let p = plan(&git, Some(&forge), "a", "b").unwrap();
    let says = "The new pull request gets your new commit: Say what is new";
    assert_eq!(new(&p), [says]);
    assert!(p.plain().contains(&format!("{says}.")) && p.steps().contains(&says.to_string()), "{p:?}");
    commits("Made since");
    let (writes, origin) = (forge.writes().len(), || sh(&work, &["ls-remote", "origin"]));
    let before = origin();
    let e = run(&git, Some(&forge), &p, true).unwrap_err();
    assert!(e.is::<Changed>(), "{e:#}");
    assert_eq!((forge.writes().len(), origin()), (writes, before), "nothing went");
    let p = plan(&git, Some(&forge), "a", "b").unwrap();
    assert_eq!(new(&p), ["The new pull request gets your new commits: Made since · Say what is new"]);
    assert!(run(&git, Some(&forge), &p, true).unwrap().stopped.is_none());
    assert_eq!(sh(&work, &["log", "-1", "--format=%s", "origin/b"]), "Made since");
}

/// What nobody has to agree to is taken as it is at the press, and one that merged meanwhile is not called closed.
#[test]
fn a_rename_takes_the_text_of_the_press_and_stops_where_the_old_one_merged() {
    let (_t, work, git, forge) = pushed(ProviderKind::GitHub);
    let forge = Arc::new(forge);
    let p = plan(&git, Some(forge.as_ref()), "a", "b").unwrap();
    forge.update_pr_text(p.replaces().unwrap().id, Some("Said better"), None).unwrap();
    let host = forge.clone();
    forge.before_next("create_pr", 1, move || host.set_state("a", PrState::Merged));
    let r = run(&git, Some(forge.as_ref()), &p, true).unwrap();
    assert!(r.describe().contains("merged while this ran"), "{r:?}");
    assert_eq!(forge.pr("b").title, "Said better");
    assert!(!sh(&work, &["ls-remote", "origin", "refs/heads/a"]).is_empty(), "the old name stays");
}

/// Names git cannot hold side by side are refused before anything is written, here and on origin.
#[test]
fn a_name_inside_another_is_refused() {
    let (_t, work, git, forge) = pushed(ProviderKind::GitHub);
    let e = plan(&git, Some(&forge), "a", "a/x").unwrap_err();
    assert!(format!("{e:#}").contains("one inside the other"), "{e:#}");
    sh(&work, &["push", "-q", "origin", "main:refs/heads/team/x"]);
    let e = plan(&git, Some(&forge), "a", "team").unwrap_err();
    assert!(format!("{e:#}").contains("origin has a branch called team/x"), "{e:#}");
}

/// A branch that was pushed is not renamed here alone while origin cannot be asked.
#[test]
fn an_unreachable_origin_holds_a_pushed_branch() {
    let (_t, work, git, forge) = pushed(ProviderKind::GitHub);
    sh(&work, &["remote", "set-url", "origin", "/nowhere/at/all.git"]);
    let e = plan(&git, Some(&forge), "a", "b").unwrap_err();
    assert!(format!("{e:#}").contains("origin cannot be asked"), "{e:#}");
    assert!(git.branch_exists("a"));
}

/// A run stopped after the note went up leaves it to the next run, which posts no second one.
#[test]
fn a_run_stopped_at_closing_posts_one_note_in_all() {
    let (_t, _work, git, forge) = pushed(ProviderKind::GitLab);
    let old = forge.pr("a");
    forge.refuse_next("decline", 1, "the host said no");
    let first = run(&git, Some(&forge), &plan(&git, Some(&forge), "a", "b").unwrap(), true).unwrap();
    assert!(first.stopped.is_some(), "{first:?}");
    let again = run(&git, Some(&forge), &plan(&git, Some(&forge), "a", "b").unwrap(), true).unwrap();
    assert!(again.stopped.is_none(), "{:?}", again);
    let notes = forge.comments_of(old.id).into_iter().filter(|c| c.body.contains("continues in")).count();
    assert_eq!(notes, 1);
    assert_eq!(forge.get_pr(old.id).unwrap().state, PrState::Declined);
}

/// The reference is not the code under test: a rename that dropped a child's link would fail.
#[test]
fn the_reference_sees_a_lost_child() {
    let (_t, work, git) = repo();
    let plain = Branch {
        on: None,
        tracked: true,
        titled: true,
        described: false,
        artifact: false,
        dismissed: false,
        worktree: false,
    };
    let w = World {
        branches: vec![plain.clone(), Branch { on: Some(0), titled: false, ..plain }],
        hop: None,
        opens_onto: None,
    };
    build(&work, &git, &w);
    let before = read(&work, &git);
    let want = expected(&before, &git, "b0", "x");
    sh(&work, &["branch", "-m", "b0", "x"]);
    let mut store = Store::load(&git).unwrap();
    let t = store.branches.remove("b0").unwrap();
    store.branches.insert("x".into(), t);
    store.save(&git, "a rename that forgets the child").unwrap();
    assert_ne!(read(&work, &git), want, "b1 still says b0");
}

/// A teammate's push to the old name after the old pull request was closed: the old name is not
/// deleted under it, and once it is pulled the next run moves the new name on and finishes.
#[test]
fn a_push_to_the_old_name_before_it_goes_is_pulled_and_the_rename_finished() {
    let (t, work, git, forge) = pushed(ProviderKind::GitHub);
    let origin = t.path().join("origin.git");
    let p = plan(&git, Some(&forge), "a", "b").unwrap();
    // The first is the plan made again at the press.
    forge.before_next("list_open_prs", 2, move || {
        mate_pushes(&origin, "a", ("theirs.txt", "theirs\n"), "a: theirs");
    });
    let old = forge.pr("a");
    let first = run(&git, Some(&forge), &p, true).unwrap();
    assert!(first.stopped.is_some(), "the old name moved under the delete: {:?}", first);
    assert_eq!(forge.get_pr(old.id).unwrap().state, PrState::Declined);
    let e = plan(&git, Some(&forge), "a", "b").unwrap_err();
    assert!(format!("{e:#}").contains("`pull a` first"), "{e:#}");
    sh(&work, &["fetch", "-q", "origin"]);
    sh(&work, &["branch", "-f", "a", "origin/a"]);
    let p = plan(&git, Some(&forge), "a", "b").unwrap();
    assert!(p.steps()[0].starts_with("origin's b moves on"), "{:?}", p.steps());
    let done = run(&git, Some(&forge), &p, true).unwrap();
    assert!(done.stopped.is_none(), "{:?}", done);
    let tip = sh(&work, &["rev-parse", "b"]);
    assert_eq!(git.remote_tip("origin", "b"), Some(tip.clone()));
    assert!(sh(&work, &["ls-remote", "origin", "refs/heads/a"]).is_empty());
    assert_eq!(sh(&work, &["log", "-1", "--format=%s", "b"]), "a: theirs");
}
