//! Law: the sync after a merge on the host runs where checkouts have uncommitted work. Every piece
//! of it — staged, unstaged, staged with more on top, deleted, untracked, ignored, a file marked
//! skip-worktree or assume-unchanged, a link replaced by a file, a repository of its own, a file
//! taken out with `git rm`, renamed with `git mv`, made executable or told to git with `add -N` — is
//! byte for byte as it was, and nothing outside the repository is written. Every branch moves as the
//! same sync moves it from clean checkouts, but a checked-out one whose move would change or write
//! over a file of that work: it stays exactly where it was, with what stacks on it, and the report
//! names it and a file of that work, as the answer it asked for before moving anything and not as
//! git's refusal of a move it tried. A file written again with the same bytes is no work. The report
//! says no other branch stayed. The dry run before it changes nothing and says the same branches
//! stay; an undo after it puts every branch and checkout back, and origin, with the work as it was.
//! Once the work is put aside, Sync again leaves every branch where the clean sync put it.
//!
//! Source: decided 2026-12-15: uncommitted changes in the main checkout do not stop what follows a
//! merge, and none of them is lost; `docs/stacking-model.md`
//! decisions 29, 30 and 31.
//! Domain: 2–4 branches each writing its own file, one of the roots squash-merged onto `main` on
//! the host, mostly with a teammate's commit on `main` before it (a new file that is ignored here,
//! or a change to `a.txt`); `main` tracks a link to a file outside the repository; the checkout on
//! `main`, on the merged branch, on a branch stacked on it or anywhere, a quarter of a run each;
//! in half the cases another branch out in a linked worktree with work of its own; one to three
//! pieces of work in each, on `a.txt`, the teammate's file, an ignored file nothing tracks, the link, a
//! branch's file, a new file or a repository of its own.
//! Held apart: a rebase going on (sync refuses it); a submodule.
//! Reference: the same history built again with clean checkouts and synced, compared by what each
//! branch holds (every file's blob) and its subjects, never by commit ids; the clash is worked out
//! from the files of the branch before and after that clean sync.
//! Production path: `stack::sync`, run after Merge in the app, on the phone and by `murdock sync`;
//! `stack::rehearse::rehearse_sync` (`sync --dry-run`); `Undo::apply` (`murdock undo`).
//! Prove it rejects: `the_work_check_sees_lost_work`.
//!
//! Law: the plan of a merge says that a branch stays where it is if and only if the merge and the sync after it leave
//! that branch where a clean checkout's would move it, and names a file of the work that keeps it. Of a checkout with
//! no such work it says nothing. Source: found 2026-12-28, where a plan spoke of uncommitted
//! edits and there were none. Same domain, with a squash or a merge commit, a quarter of the checkouts clean.
//! Reference: the same history merged and synced from clean checkouts. Production path:
//! `stack::effect::after_merge`, read by the window, the phone and `murdock merge`; `stack::sync_after_merge`.
//! Prove it rejects: `the_plan_check_sees_a_line_too_many_and_one_too_few`.

mod oracle;
mod support;

use murdock_core::forge::fake::opens;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use murdock_core::flow::Report;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, MergeRequest, MergeStrategy, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::stack::effect::{Effect, There, after_merge};
use murdock_core::stack::rehearse::rehearse_sync;
use murdock_core::stack::{Store, branch_states, sync, sync_after_merge, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Unstaged,
    Staged,
    /// Staged, then changed again: `MM`.
    StagedMore,
    Delete,
    New,
    SkipWorktree,
    AssumeUnchanged,
    /// Written again with the same bytes: no work, but the index no longer knows the file is as it was.
    Touched,
    /// `git rm`: a deletion that is staged.
    Removed,
    /// `git mv` to `PATH.moved`.
    Renamed,
    /// Made executable.
    Mode,
    /// `git add -N`: git is told of a new file and nothing of it is staged.
    IntentToAdd,
}

impl Kind {
    /// What it comes to on a path where it cannot be done: an edit of a tracked file, a new file elsewhere.
    fn on(self, tracked: bool, plain: bool) -> Kind {
        use Kind::*;
        match (self, tracked) {
            (Staged | StagedMore, _) | (Delete, true) | (IntentToAdd, false) => self,
            (SkipWorktree | AssumeUnchanged | Touched | Removed | Renamed | Mode, true) if plain => self,
            (_, true) => Unstaged,
            (_, false) => New,
        }
    }
}

#[derive(Debug, Clone)]
struct Shape {
    /// Each branch's parent, `None` for `main`.
    parent: Vec<Option<usize>>,
    /// The root that merges.
    k: usize,
    /// A teammate's commit on `main` first: `Some(true)` adds `t.txt`, `Some(false)` changes `a.txt`.
    teammate: Option<bool>,
    /// A branch out in a linked worktree.
    tree: Option<usize>,
}

struct Built {
    t: tempfile::TempDir,
    work: PathBuf,
    origin: PathBuf,
    git: Recording,
    forge: FakeForge,
}

impl Built {
    fn tree(&self) -> PathBuf {
        self.t.path().join("tree")
    }

    fn merge(&self, k: usize, strategy: MergeStrategy) {
        let branch = format!("b{k}");
        let head = Some(sh(&self.work, &["rev-parse", &branch]));
        let req = MergeRequest { strategy, close_source_branch: true, head, ..Default::default() };
        self.forge.merge(self.forge.pr(&branch).id, &req).unwrap();
    }
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|j| format!("b{j}")).collect()
}

/// The history of `shape` up to the merge on the host, checked out on `on`. `main` ignores `t.txt`
/// and `*.local` and tracks `link`, a link to `outside`. `made` keeps it up to the pull requests, so
/// the second one of a case is the first one's copy.
fn build(shape: &Shape, on: &str, outside: &Path, made: &Made) -> Built {
    let built = open(shape, on, outside, made);
    built.merge(shape.k, MergeStrategy::Squash);
    built
}

/// The same with nothing merged yet.
fn open(shape: &Shape, on: &str, outside: &Path, made: &Made) -> Built {
    let n = shape.parent.len();
    let names = names(n);
    let of = |j: usize| shape.parent[j].map_or("main".to_string(), |p| names[p].clone());
    let (t, work, git) = made.repo(|work, git| {
        std::fs::write(work.join(".gitignore"), "t.txt\n*.local\n").unwrap();
        std::os::unix::fs::symlink(outside, work.join("link")).unwrap();
        sh(work, &["add", ".gitignore", "link"]);
        sh(work, &["commit", "-q", "-m", "ignores and a link"]);
        sh(work, &["push", "-q", "origin", "main"]);
        for (j, name) in names.iter().enumerate() {
            sh(work, &["checkout", "-q", "-b", name, &of(j)]);
            commit(work, &format!("{name}.txt"), &format!("b{j}\n"), &format!("b{j}: its file"));
            track(git, name, &of(j)).unwrap();
        }
        for name in &names {
            sh(work, &["push", "-q", "origin", name]);
        }
        if let Some(new_file) = shape.teammate {
            sh(work, &["checkout", "-q", "-b", "teammate", "main"]);
            match new_file {
                true => {
                    std::fs::write(work.join("t.txt"), "theirs\n").unwrap();
                    sh(work, &["add", "-f", "t.txt"]);
                    sh(work, &["commit", "-q", "-m", "teammate: t"]);
                }
                false => commit(work, "a.txt", "one\ntheirs\n", "teammate: a"),
            }
            sh(work, &["push", "-q", "origin", "teammate:main"]);
            sh(work, &["checkout", "-q", "main"]);
            sh(work, &["branch", "-q", "-D", "teammate"]);
        }
    });
    let origin = t.path().join("origin.git");
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.moves_refs(&origin);
    for (j, name) in names.iter().enumerate() {
        forge.create_pr(&opens(name, &of(j))).unwrap();
        forge.set_source_commit(name, &sh(&work, &["rev-parse", name]));
    }
    sh(&work, &["checkout", "-q", on]);
    let built = Built { t, work, origin, git, forge };
    if let Some(j) = shape.tree.filter(|j| names[*j] != on) {
        sh(&built.work, &["worktree", "add", "-q", built.tree().to_str().unwrap(), &names[j]]);
    }
    built
}

/// Do one piece of work at `path` in the checkout at `dir`, and say the kind it came to there.
fn work_on(dir: &Path, path: &str, kind: Kind, i: usize) -> Kind {
    if path == "nest" {
        std::fs::create_dir_all(dir.join("nest")).unwrap();
        sh(&dir.join("nest"), &["init", "-q"]);
        std::fs::write(dir.join("nest/own.txt"), format!("own {i}\n")).unwrap();
        return Kind::New;
    }
    let file = dir.join(path);
    let meta = file.symlink_metadata().ok();
    let tracked = meta.is_some() && !sh(dir, &["ls-files", "--", path]).is_empty();
    // Written as a file of its own: never through a link.
    let put = |text: String| {
        if file.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
            std::fs::remove_file(&file).unwrap();
        }
        std::fs::write(&file, text).unwrap();
    };
    let kind = kind.on(tracked, meta.as_ref().is_some_and(|m| m.is_file()));
    match kind {
        Kind::Unstaged => put(format!("mine {i}\n")),
        Kind::New => put(format!("untracked {i}\n")),
        Kind::Delete => std::fs::remove_file(&file).unwrap(),
        Kind::Staged => {
            put(format!("staged {i}\n"));
            sh(dir, &["add", "-f", path]);
        }
        Kind::StagedMore => {
            put(format!("staged {i}\n"));
            sh(dir, &["add", "-f", path]);
            put(format!("staged {i}\nand more\n"));
        }
        Kind::SkipWorktree => {
            sh(dir, &["update-index", "--skip-worktree", path]);
            put(format!("skipped {i}\n"));
        }
        Kind::AssumeUnchanged => {
            sh(dir, &["update-index", "--assume-unchanged", path]);
            put(format!("assumed {i}\n"));
        }
        Kind::Touched => touch(&file),
        Kind::Removed => drop(sh(dir, &["rm", "-q", path])),
        Kind::Renamed => drop(sh(dir, &["mv", path, &format!("{path}.moved")])),
        Kind::Mode => {
            use std::os::unix::fs::PermissionsExt;
            // not started: a change of mode
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Kind::IntentToAdd => {
            put(format!("meant {i}\n"));
            sh(dir, &["add", "-f", "-N", path]);
        }
    }
    kind
}

/// The same bytes written again, a little later: git's own `status` would see that nothing changed
/// and note it, so the law does this again before every run of production.
fn touch(file: &Path) {
    let was = file.metadata().unwrap().modified().unwrap();
    std::fs::write(file, std::fs::read(file).unwrap()).unwrap();
    let again = std::fs::File::options().write(true).open(file).unwrap();
    again.set_modified(was + std::time::Duration::from_secs(3)).unwrap();
}

/// Every file of `rev` by its blob, which reads the same in any repository.
fn files(dir: &Path, rev: &str) -> BTreeMap<String, String> {
    sh(dir, &["ls-tree", "-r", rev])
        .lines()
        .filter_map(|l| {
            let (meta, path) = l.split_once('\t')?;
            Some((path.to_string(), meta.split_whitespace().nth(2)?.to_string()))
        })
        .collect()
}

/// What a branch is, in words that do not depend on when its commits were made: its files and subjects.
type Held = (BTreeMap<String, String>, String);

/// What every branch at `dir` is. A commit is read once, wherever it is found again: its id is what it holds.
fn held(dir: &Path) -> BTreeMap<String, Held> {
    thread_local!(static READ: RefCell<HashMap<String, Held>> = RefCell::default());
    let read = |id: &str| (files(dir, id), sh(dir, &["log", "--format=%s", id]));
    READ.with_borrow_mut(|known| {
        tips(dir)
            .into_iter()
            .map(|(b, id)| (b, known.entry(id).or_insert_with_key(|id| read(id)).clone()))
            .collect()
    })
}

fn branches(dir: &Path) -> BTreeSet<String> {
    tips(dir).into_keys().collect()
}

fn changed(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> BTreeSet<String> {
    a.keys().chain(b.keys()).filter(|p| a.get(*p) != b.get(*p)).cloned().collect()
}

/// Git's answer, its first line's leading space and all.
fn raw(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A checkout's uncommitted work: what `status` says of each path, ignored ones included, and of
/// each file marked not to be looked at; with the bytes in the tree, where a link points, and what
/// the index holds of every path it names.
type Work = Vec<(String, Option<Vec<u8>>, Option<PathBuf>, Option<String>)>;

fn work_of(dir: &Path) -> Work {
    let status = raw(
        dir,
        &["status", "--porcelain=v1", "--untracked-files=all", "--ignored=matching", "--no-renames"],
    );
    let marked = raw(dir, &["ls-files", "-v"]);
    let lines = status.lines().map(|l| (l.to_string(), l[3..].to_string())).chain(
        marked
            .lines()
            .filter(|l| l.starts_with('S') || l.starts_with(|c: char| c.is_ascii_lowercase()))
            .map(|l| (l.to_string(), l[2..].to_string())),
    );
    lines
        .map(|(line, path)| {
            let at = dir.join(path.trim_end_matches('/'));
            let staged = std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["show", &format!(":{path}")])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
            (line, std::fs::read(&at).ok(), std::fs::read_link(&at).ok(), staged)
        })
        .collect()
}

/// The paths a checkout's work is on.
fn paths(work: &Work) -> BTreeSet<String> {
    work.iter()
        .map(|(l, ..)| match l.starts_with(|c: char| c == 'S' || c.is_ascii_lowercase()) {
            true => l[2..].to_string(),
            false => l[3..].trim_end_matches('/').to_string(),
        })
        .collect()
}

fn said(report: &Report) -> String {
    let mut all = report.done.join("\n");
    for l in &report.left {
        all.push_str(&format!("\n{}", l.says));
    }
    if let Some(s) = &report.stopped {
        all.push('\n');
        all.push_str(&s.reason);
    }
    all
}

/// The branches a report says stayed behind for the work in their checkout, each with the reason
/// given, read from the sentences of `Git::advance`, `delete_merged` and `left_reason`.
fn stays(report: &Report) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in said(report).lines() {
        let kept = line.split_once(" stays where it is: ");
        let trunk = line.split_once(" was not updated: ");
        let left =
            line.split(". ").filter_map(|s| s.split_once(" is not restacked: it is checked out, and "));
        for (b, why) in kept.into_iter().chain(trunk).chain(left) {
            out.insert(b.to_string(), why.to_string());
        }
    }
    out
}

/// Everything a run could move, here and on origin.
fn refs(b: &Built) -> String {
    sh(&b.work, &["for-each-ref", "--format=%(refname) %(objectname)"]) + &sh(&b.origin, &["for-each-ref"])
}

/// Where the checkout is. Each of the four tests has it in one place, so every run has all four.
#[derive(Debug, Clone, Copy)]
enum Place {
    Main,
    /// On the merged branch.
    Merged,
    /// On a branch stacked on the merged one, where the shape has one.
    Above,
    /// On `main` or any branch, another stack's too.
    Any,
}

/// The branches and the merge, mostly after a teammate's commit: no branch above the merged one is
/// held back without it.
fn shape() -> impl Strategy<Value = Shape> {
    (
        prop::collection::vec(prop_oneof![5 => Just(1usize), 1 => Just(2), 1 => Just(9)], 2..=4),
        any::<prop::sample::Index>(),
        prop::option::weighted(0.85, any::<bool>()),
    )
        .prop_map(|(back, k, teammate)| {
            let parent: Vec<Option<usize>> =
                back.iter().enumerate().map(|(j, d)| j.checked_sub(*d)).collect();
            let roots: Vec<usize> = (0..parent.len()).filter(|j| parent[*j].is_none()).collect();
            Shape { k: roots[k.index(roots.len())], parent, teammate, tree: None }
        })
}

fn kind() -> impl Strategy<Value = Kind> {
    prop_oneof![
        3 => Just(Kind::Unstaged),
        2 => Just(Kind::Staged),
        2 => Just(Kind::StagedMore),
        2 => Just(Kind::Delete),
        2 => Just(Kind::New),
        2 => Just(Kind::SkipWorktree),
        2 => Just(Kind::AssumeUnchanged),
        1 => Just(Kind::Touched),
        1 => Just(Kind::Removed),
        1 => Just(Kind::Renamed),
        1 => Just(Kind::Mode),
        1 => Just(Kind::IntentToAdd),
    ]
}

/// One case: the history, where the checkout is, and the work in it and in the linked worktree.
#[derive(Debug, Clone)]
struct Case {
    shape: Shape,
    /// `main` or a branch.
    on: String,
    /// Each piece's path and kind; a path named twice takes the first.
    wanted: Vec<(String, Kind)>,
    in_tree: Vec<(String, Kind)>,
}

impl Case {
    /// The branch in the linked worktree, where there is one.
    fn tree(&self) -> Option<String> {
        self.shape.tree.map(|j| format!("b{j}")).filter(|b| *b != self.on)
    }
}

fn case(place: Place) -> impl Strategy<Value = Case> {
    let pieces = || prop::collection::vec((any::<prop::sample::Index>(), kind()), 1..=3);
    let tree = prop::option::weighted(0.5, any::<prop::sample::Index>());
    (shape(), any::<prop::sample::Index>(), tree, pieces(), pieces()).prop_map(
        move |(mut shape, at, tree, wanted, in_tree)| {
            let parent = shape.parent.clone();
            let n = parent.len();
            let root = |mut j: usize| {
                while let Some(below) = parent[j] {
                    j = below;
                }
                j
            };
            let stacked: Vec<usize> = (0..n).filter(|j| parent[*j].is_some()).collect();
            let on = match place {
                Place::Main => "main".to_string(),
                Place::Above if !stacked.is_empty() => {
                    let on = stacked[at.index(stacked.len())];
                    shape.k = root(on);
                    format!("b{on}")
                }
                Place::Merged | Place::Above => format!("b{}", shape.k),
                Place::Any => match at.index(n + 1) {
                    0 => "main".to_string(),
                    j => format!("b{}", j - 1),
                },
            };
            // The linked worktree: any branch, and twice as likely one above the merged, which moves.
            let mut trees: Vec<usize> = (0..n).collect();
            trees.extend(stacked.iter().filter(|j| root(**j) == shape.k));
            shape.tree = tree.map(|i| trees[i.index(trees.len())]);
            // The files a teammate's commit touches, three times as likely as another: a move meets
            // work only there and on the merged branch's own file.
            let mut pool: Vec<String> =
                ["a.txt", "a.txt", "a.txt", "t.txt", "t.txt", "t.txt"].map(String::from).to_vec();
            pool.extend(["x.local", "new.txt", "link", "nest"].map(String::from));
            pool.extend(names(n).iter().map(|b| format!("{b}.txt")));
            let named = |pieces: Vec<(prop::sample::Index, Kind)>| {
                pieces.into_iter().map(|(p, kind)| (pool[p.index(pool.len())].clone(), kind)).collect()
            };
            Case { on, wanted: named(wanted), in_tree: named(in_tree), shape }
        },
    )
}

// The 64 cases of a run, in four tests that run side by side.
proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 16, ..oracle::config() })]

    #[test]
    fn uncommitted_work_on_main_survives_a_sync_and_holds_back_only_its_own_branch(case in case(Place::Main)) {
        law(&case)?;
    }

    #[test]
    fn uncommitted_work_on_the_merged_branch_survives_a_sync_and_holds_back_only_its_own_branch(
        case in case(Place::Merged),
    ) {
        law(&case)?;
    }

    #[test]
    fn uncommitted_work_above_the_merged_branch_survives_a_sync_and_holds_back_only_its_own_branch(
        case in case(Place::Above),
    ) {
        law(&case)?;
    }

    #[test]
    fn uncommitted_work_anywhere_survives_a_sync_and_holds_back_only_its_own_branch(case in case(Place::Any)) {
        law(&case)?;
    }
}

/// The branches the plan says stay, each with why, and what it says is on them.
fn plan_says(notes: &[String]) -> BTreeMap<String, (String, Vec<String>)> {
    let said = notes.iter().filter_map(|n| n.split_once(" stays where it is"));
    said.map(|(b, rest)| {
        let (with, why) = rest.split_once(": ").unwrap();
        let with = with.strip_prefix(", with ").and_then(|w| w.strip_suffix(" on it")).unwrap_or_default();
        let with =
            with.replace(" and ", ", ").split(", ").filter(|b| !b.is_empty()).map(String::from).collect();
        (b.to_string(), (why.to_string(), with))
    })
    .collect()
}

fn told(notes: &[String]) -> BTreeSet<String> {
    plan_says(notes).into_iter().flat_map(|(b, (_, with))| with.into_iter().chain([b])).collect()
}

#[test]
fn the_plan_check_sees_a_line_too_many_and_one_too_few() {
    let set = |all: &[&str]| all.iter().map(|b| b.to_string()).collect::<BTreeSet<_>>();
    let line =
        "b1 stays where it is, with b2 and b3 on it: you have uncommitted changes in a.txt".to_string();
    assert_eq!(told(&[line]), set(&["b1", "b2", "b3"]));
    let calms = "Your uncommitted edits stay as they are: a branch here whose move would touch them is left where it is, and said";
    assert_eq!(told(&[calms.into()]), set(&[]), "it names none");
}

fn the_plan_says_what_stays(
    case: &Case,
    strategy: MergeStrategy,
    clean_here: bool,
) -> Result<(), TestCaseError> {
    let Case { shape, on, wanted, in_tree } = case;
    let merged = format!("b{}", shape.k);
    let out = tempfile::tempdir().unwrap();
    let outside = out.path().join("outside.txt");
    std::fs::write(&outside, "not the repository's\n").unwrap();
    let made = Made::new();
    let runs = |b: &Built| {
        let infos = branch_states(&b.git, &b.forge, &Store::load(&b.git).unwrap(), &[]).unwrap();
        let open = b.forge.list_open_prs().unwrap();
        let on = (&*b.git, &b.forge as &dyn Forge, There::Goes);
        let after = after_merge(on, &open, &infos, &[&merged], strategy, &[]).unwrap();
        b.merge(shape.k, strategy);
        let report = sync_after_merge(&b.git, &b.forge, &after.agreed, true).unwrap();
        (after, report)
    };
    let clean = open(shape, on, &outside, &made);
    let (after, report) = runs(&clean);
    prop_assert!(report.stopped.is_none(), "the clean sync stopped: {report:?}");
    prop_assert!(plan_says(&after.notes).is_empty(), "nothing is edited: {:?}", after.notes);

    let dirty = open(shape, on, &outside, &made);
    let was = tips(&dirty.work);
    let mut works = BTreeMap::new();
    let tree = case.tree();
    let places = [(on.clone(), dirty.work.clone(), wanted)].into_iter().filter(|_| !clean_here);
    for (branch, dir, wanted) in places.chain(tree.map(|b| (b, dirty.tree(), in_tree))) {
        let mut done: Vec<&String> = Vec::new();
        for (i, (path, kind)) in wanted.iter().enumerate() {
            if !done.contains(&path) {
                work_on(&dir, path, *kind, i);
                done.push(path);
            }
        }
        works.insert(branch, (paths(&work_of(&dir)), dir));
    }
    let (after, report) = runs(&dirty);
    let says = plan_says(&after.notes);
    let (now, want, now_at) = (held(&dirty.work), held(&clean.work), tips(&dirty.work));
    let stayed: BTreeSet<String> =
        now.iter().filter(|(b, h)| want.get(*b) != Some(*h)).map(|(b, _)| b.clone()).collect();
    prop_assert!(stayed.iter().all(|b| was[b] == now_at[b]), "one went elsewhere: {report:?}");
    prop_assert_eq!(&told(&after.notes), &stayed, "{:?}: {:?}", after, report);
    for (b, (why, _)) in &says {
        let (files, dir) = &works[b];
        prop_assert!(files.iter().any(|f| why.contains(f.as_str())), "no file of {b}'s work in {why}");
        prop_assert_eq!(why.contains(dir.to_str().unwrap()), *dir != dirty.work, "{}", why);
    }
    // And no line of the plan promises to move one of them.
    for b in &stayed {
        let moves = |e: &Effect| match e {
            Effect::Restack { branch, .. } | Effect::Delete { branch } | Effect::BringUp { branch } => {
                branch == b
            }
            _ => false,
        };
        prop_assert!(!after.effects.iter().any(moves), "{} is promised to move: {:?}", b, after);
    }
    Ok(())
}

fn strategy() -> impl Strategy<Value = MergeStrategy> {
    prop_oneof![2 => Just(MergeStrategy::Squash), 1 => Just(MergeStrategy::MergeCommit)]
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 16, ..oracle::config() })]

    #[test]
    fn a_merge_plan_says_a_branch_stays_if_and_only_if_it_does_from_main(
        case in case(Place::Main), way in strategy(), clean in prop::bool::weighted(0.25),
    ) {
        the_plan_says_what_stays(&case, way, clean)?;
    }

    #[test]
    fn a_merge_plan_says_a_branch_stays_if_and_only_if_it_does_from_the_merged_branch(
        case in case(Place::Merged), way in strategy(), clean in prop::bool::weighted(0.25),
    ) {
        the_plan_says_what_stays(&case, way, clean)?;
    }

    #[test]
    fn a_merge_plan_says_a_branch_stays_if_and_only_if_it_does_from_above(
        case in case(Place::Above), way in strategy(), clean in prop::bool::weighted(0.25),
    ) {
        the_plan_says_what_stays(&case, way, clean)?;
    }

    #[test]
    fn a_merge_plan_says_a_branch_stays_if_and_only_if_it_does_from_anywhere(
        case in case(Place::Any), way in strategy(), clean in prop::bool::weighted(0.25),
    ) {
        the_plan_says_what_stays(&case, way, clean)?;
    }
}

/// The three cases earlier runs found. They were saved as seeds, which made other cases once the
/// generator changed.
fn found() -> Vec<Case> {
    let on_main = |parent: &[Option<usize>], teammate: Option<bool>, path: &str, kind: Kind| Case {
        shape: Shape { parent: parent.to_vec(), k: 0, teammate, tree: None },
        on: "main".to_string(),
        wanted: vec![(path.to_string(), kind)],
        in_tree: Vec::new(),
    };
    vec![
        // The dry run wrote through `link`, made a file here, into the file outside (5ad0ecd07).
        on_main(&[None, Some(0), Some(1)], None, "link", Kind::New),
        // `main` moved and brought back an `a.txt` deleted here, which the teammate had changed (5ad0ecd07).
        on_main(&[None, Some(0)], Some(false), "a.txt", Kind::Delete),
        // `a.txt` marked skip-worktree and edited where the teammate changed it: `main` stays (fe3aff5f3).
        on_main(&[None, Some(0)], Some(false), "a.txt", Kind::SkipWorktree),
    ]
}

#[test]
fn the_cases_earlier_runs_found_still_hold() {
    for case in found() {
        if let Err(e) = law(&case) {
            panic!("{case:?}: {e}");
        }
    }
}

fn law(case: &Case) -> Result<(), TestCaseError> {
    let Case { shape, on, wanted, in_tree } = case;
    let n = shape.parent.len();
    let names = names(n);
    let tb = case.tree();
    let out = tempfile::tempdir().unwrap();
    let outside = out.path().join("outside.txt");
    std::fs::write(&outside, "not the repository's\n").unwrap();

    // The reference: the same history, synced from clean checkouts.
    let made = Made::new();
    let clean = build(shape, on, &outside, &made);
    let before_clean = held(&clean.work);
    let report_clean = sync(&clean.git, &clean.forge).unwrap();
    prop_assert!(report_clean.stopped.is_none(), "the clean sync stopped: {report_clean:?}");
    let (after_clean, origin_clean) = (held(&clean.work), held(&clean.origin));

    let dirty = build(shape, on, &outside, &made);
    let before = held(&dirty.work);
    prop_assert_eq!(&before, &before_clean, "the two builds differ");
    let tips_before = support::tips(&dirty.work);

    // The work, each piece on its own path.
    let each = |dir: &Path, wanted: &[(String, Kind)]| {
        let mut done = Vec::new();
        for (i, (path, kind)) in wanted.iter().enumerate() {
            if !done.iter().any(|(p, _)| p == path) {
                done.push((path.clone(), work_on(dir, path, *kind, i)));
            }
        }
        done
    };
    let tree_dir = dirty.tree();
    let mut rewritten = Vec::new();
    for (dir, wanted) in [(&dirty.work, wanted)].into_iter().chain(tb.as_ref().map(|_| (&tree_dir, in_tree)))
    {
        let again = each(dir, wanted).into_iter().filter(|(_, kind)| *kind == Kind::Touched);
        rewritten.extend(again.map(|(path, _)| dir.join(path)));
    }
    // Git notes that such a file is as it was whenever the law asks for a status.
    let rewrite = || rewritten.iter().filter(|file| file.is_file()).for_each(|file| touch(file));
    let work_before = work_of(&dirty.work);
    let tree_before = tb.as_ref().map(|_| work_of(&tree_dir));
    let (refs_before, origin_before) = (refs(&dirty), sh(&dirty.origin, &["for-each-ref"]));
    let unchanged = |what: &str| -> Result<(), TestCaseError> {
        prop_assert_eq!(work_of(&dirty.work), work_before.clone(), "{}: the work here changed", what);
        if let Some(t) = &tree_before {
            prop_assert_eq!(&work_of(&tree_dir), t, "{}: the work in the worktree changed", what);
        }
        prop_assert_eq!(
            std::fs::read_to_string(&outside).unwrap(),
            "not the repository's\n",
            "{}: written outside",
            what
        );
        Ok(())
    };

    // Which branches the work holds back, worked out from the clean sync: the branch out in a
    // checkout, where its work is on a file the move changes or adds; and what stacks on it,
    // but on the merged branch, whose stack moved onto `main` with the merge.
    let goes = |b: &str| match after_clean.contains_key(b) {
        true => b.to_string(),
        false => "main".to_string(),
    };
    let stack = |b: &str| -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let Some(j) = names.iter().position(|x| x == b).filter(|j| *j != shape.k) else { return out };
        let mut above = vec![j];
        while let Some(x) = above.pop() {
            for c in (0..n).filter(|c| shape.parent[*c] == Some(x)) {
                out.insert(names[c].clone());
                above.push(c);
            }
        }
        out
    };
    // The paths of each checkout's work that its move meets.
    let mut clash: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let meets = |work: &Work, to: &str, b: &str| -> BTreeSet<String> {
        paths(work).intersection(&changed(&before[b].0, &after_clean[to].0)).cloned().collect()
    };
    clash.insert(on.clone(), meets(&work_before, &goes(on), on));
    if let (Some(b), Some(w)) = (&tb, &tree_before) {
        clash.insert(b.clone(), if after_clean.contains_key(b) { meets(w, b, b) } else { BTreeSet::new() });
    }
    let clashing: Vec<String> =
        [Some(on), tb.as_ref()].into_iter().flatten().filter(|b| !clash[*b].is_empty()).cloned().collect();
    let mut left: BTreeSet<String> = clashing.iter().cloned().collect();
    for c in &clashing {
        left.extend(stack(c));
    }
    // Said: each that is not held back already by being stacked on another.
    let named: BTreeSet<&String> =
        clashing.iter().filter(|c| !clashing.iter().any(|o| stack(o).contains(*c))).collect();

    // Each branch a report says stayed, and no other, with a file of the work in its way. The reason
    // is the answer asked for before the move, not git's own refusal of a move that was tried.
    let names_those_left = |report: &Report, what: &str| -> Result<(), TestCaseError> {
        let stays = stays(report);
        prop_assert_eq!(
            stays.keys().collect::<BTreeSet<_>>(),
            named.clone(),
            "{} says these stay; {:?}",
            what,
            report
        );
        for (b, why) in &stays {
            prop_assert!(
                clash[b].iter().any(|path| why.contains(path.as_str())),
                "{what} names no file of {b}'s work: {why}"
            );
            prop_assert!(!why.contains("error:"), "{what} tried to move {b}: {why}");
        }
        Ok(())
    };

    // 1. The dry run changes nothing, and names what the sync will leave.
    rewrite();
    let rehearsal = rehearse_sync(&dirty.git, &dirty.forge);
    prop_assert!(rehearsal.is_ok(), "the dry run failed: {:?}", rehearsal.err());
    unchanged("the dry run")?;
    prop_assert_eq!(refs(&dirty), refs_before.clone(), "the dry run moved a ref");
    names_those_left(&rehearsal.unwrap().report, "the dry run")?;

    let before = dirty.git.tips();
    rewrite();
    let report = sync(&dirty.git, &dirty.forge).unwrap();

    // 2. All the work is as it was, and nothing outside was written.
    unchanged("the sync")?;

    // 3. What is held back stays exactly where it was and is said; nothing else stops it.
    for b in &left {
        prop_assert_eq!(
            sh(&dirty.work, &["rev-parse", b]),
            tips_before[b].clone(),
            "{} moved; {:?}",
            b,
            report
        );
    }
    let head = sh(&dirty.work, &["symbolic-ref", "--short", "HEAD"]);
    let want_head =
        if left.contains(on) { on.clone() } else { sh(&clean.work, &["symbolic-ref", "--short", "HEAD"]) };
    prop_assert_eq!(head, want_head, "checked out; {:?}", report);
    names_those_left(&report, "the sync")?;
    if left.is_empty() {
        prop_assert!(report.stopped.is_none(), "stopped with nothing in the way: {report:?}");
    }

    // 4. Everything else moved as the clean sync moved it, here and on origin.
    let mut want: BTreeSet<String> = after_clean.keys().cloned().collect();
    want.extend(left.iter().cloned());
    prop_assert_eq!(branches(&dirty.work), want, "branches; {:?}", report);
    let (now, now_there) = (held(&dirty.work), held(&dirty.origin));
    for (b, h) in &after_clean {
        if !left.contains(b) {
            prop_assert_eq!(now.get(b), Some(h), "{} is not where the clean sync put it; {:?}", b, report);
        }
    }
    for (b, h) in origin_clean.iter().filter(|(b, _)| !left.contains(*b)) {
        prop_assert_eq!(now_there.get(b), Some(h), "origin/{}; {:?}", b, report);
    }

    // 5. An undo puts it all back, here and on origin, with the work as it was. No work in this
    // domain is in its way: a checkout that followed its branch can follow it back.
    if let Some(undo) = dirty.git.written_since(&before, &[]).unwrap().undo {
        rewrite();
        if let Err(e) = undo.apply(&dirty.git) {
            prop_assert!(false, "the undo refused: {:#}", e);
        }
        unchanged("the undo")?;
        prop_assert_eq!(tips(&dirty.work), tips_before.clone(), "the undo did not put every branch back");
        prop_assert_eq!(sh(&dirty.work, &["symbolic-ref", "--short", "HEAD"]), on.clone());
        prop_assert_eq!(
            sh(&dirty.origin, &["for-each-ref"]),
            origin_before,
            "the undo did not put origin back"
        );
        // The sync once more, so that what follows starts where it left off.
        rewrite();
        let again = sync(&dirty.git, &dirty.forge).unwrap();
        for b in &left {
            prop_assert_eq!(
                sh(&dirty.work, &["rev-parse", b]),
                tips_before[b].clone(),
                "{} moved the second time; {:?}",
                b,
                again
            );
        }
    }

    // 6. With the work put aside, Sync again finishes it: every branch it left catches up, and
    // all of it is where the clean sync put it.
    put_aside(&dirty.work);
    if tb.is_some() {
        put_aside(&tree_dir);
    }
    let last = sync(&dirty.git, &dirty.forge).unwrap();
    prop_assert!(last.stopped.is_none(), "Sync again stopped: {last:?}");
    prop_assert_eq!(
        branches(&dirty.work),
        after_clean.keys().cloned().collect::<BTreeSet<_>>(),
        "branches after Sync again; {:?}",
        last
    );
    let (now, now_there) = (held(&dirty.work), held(&dirty.origin));
    for (b, h) in &after_clean {
        prop_assert_eq!(now.get(b), Some(h), "{} did not catch up; {:?}", b, last);
    }
    for (b, h) in &origin_clean {
        prop_assert_eq!(now_there.get(b), Some(h), "origin/{} did not catch up; {:?}", b, last);
    }
    prop_assert_eq!(
        sh(&dirty.work, &["symbolic-ref", "--short", "HEAD"]),
        sh(&clean.work, &["symbolic-ref", "--short", "HEAD"]),
        "checked out after Sync again; {:?}",
        last
    );
    Ok(())
}

/// The work of the checkout at `dir` thrown away, as somebody who committed it elsewhere or put it
/// aside leaves it: nothing uncommitted, nothing ignored, nothing marked.
fn put_aside(dir: &Path) {
    for l in raw(dir, &["ls-files", "-v"]).lines() {
        // One flag a call: git keeps only the last of them.
        if l.starts_with('S') {
            sh(dir, &["update-index", "--no-skip-worktree", &l[2..]]);
        } else if l.starts_with(|c: char| c.is_ascii_lowercase()) {
            sh(dir, &["update-index", "--no-assume-unchanged", &l[2..]]);
        }
    }
    sh(dir, &["reset", "-q", "--hard"]);
    sh(dir, &["clean", "-qffdx"]);
}

/// A run that threw work away is what the law is for: the check says so, of each kind.
#[test]
fn the_work_check_sees_lost_work() {
    let out = tempfile::tempdir().unwrap();
    let outside = out.path().join("outside.txt");
    std::fs::write(&outside, "x\n").unwrap();
    let shape = Shape { parent: vec![None, Some(0)], k: 0, teammate: Some(true), tree: None };
    let b = build(&shape, "b1", &outside, &Made::new());
    work_on(&b.work, "b1.txt", Kind::StagedMore, 0);
    work_on(&b.work, "t.txt", Kind::New, 1);
    work_on(&b.work, "a.txt", Kind::SkipWorktree, 2);
    let before = work_of(&b.work);
    // Staged work unstaged, as `reset --keep` leaves it.
    sh(&b.work, &["reset", "-q", "--", "b1.txt"]);
    assert_ne!(work_of(&b.work), before, "staged work lost");
    work_on(&b.work, "b1.txt", Kind::StagedMore, 0);
    assert_eq!(work_of(&b.work), before);
    // An ignored file written over.
    std::fs::write(b.work.join("t.txt"), "theirs\n").unwrap();
    assert_ne!(work_of(&b.work), before, "an ignored file written over");
    std::fs::write(b.work.join("t.txt"), "untracked 1\n").unwrap();
    // A file marked skip-worktree written over.
    std::fs::write(b.work.join("a.txt"), "one\n").unwrap();
    assert_ne!(work_of(&b.work), before, "a skip-worktree file written over");
}
