//! Law: what a branch is called changes nothing about what is read of it or done to it.
//!
//! Source: here (`docs/oracle.md`, 2026-12-14): a name a person chose is a branch's name, and
//! never a file, a tag, a commit's short hash or an option.
//! Domain: two stacked branches, each named like a plain word, with a slash, a dot or an `@`, with a
//! dash in front, like one of git's options, like the short hash of another commit, or like a ref git
//! looks for first (`stash`); maybe with a file or a folder of that name in the repository; maybe
//! with a tag of that name at another commit, and one called like trunk. One path has `...` and `~` in it. Held apart: a branch
//! called `origin/…`, `HEAD`, or forty or sixty-four hex digits (`docs/oracle.md`, Open).
//! Reference: the same repository, commit for commit, with two branches of plain names no file or tag
//! has. Both give the same hashes, since every date is the same.
//! Production path: every read and write of `git::Git` that takes a revision, and over it the
//! stack's (track, push, restack, pull, fold, delete) and the app's own load of a local PR.
//! Prove it rejects: `the_check_sees_another_commit`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex, Once, OnceLock};

use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::Git;
use murdock_core::git::grep::{Grep, Stop};
use murdock_core::git::journal::Recording;
use murdock_core::review::Diff;
use murdock_core::session::Session;
use murdock_core::stack;
use proptest::prelude::*;
use support::{commit, deletes_here, own_home, sh};

static ENV: Once = Once::new();

fn own_env() {
    ENV.call_once(|| {
        own_home();
        // SAFETY: set once, before any case of this binary reads the environment.
        unsafe {
            std::env::set_var("GIT_AUTHOR_DATE", "2026-12-01T10:00:00Z");
            std::env::set_var("GIT_COMMITTER_DATE", "2026-12-01T10:00:00Z");
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Word,
    Slash,
    Dot,
    At,
    Dash,
    Option,
    Hash,
    Special,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum There {
    Nothing,
    File,
    Folder,
}

#[derive(Debug, Clone, Copy)]
struct Called {
    shape: Shape,
    there: There,
    tag: bool,
}

fn called() -> impl Strategy<Value = Called> {
    use Shape::*;
    (
        prop::sample::select(vec![Word, Word, Slash, Dot, At, Dash, Option, Hash, Special]),
        prop::sample::select(vec![There::Nothing, There::File, There::Folder]),
        any::<bool>(),
    )
        .prop_map(|(shape, there, tag)| Called { shape, there, tag })
}

/// The name of branch `i`, given the commit whose hash it may be called after.
fn name(c: Called, i: usize, root: &str) -> String {
    match c.shape {
        Shape::Word => ["notes", "docs"][i].into(),
        Shape::Slash => format!("feat/w{i}"),
        Shape::Dot => format!("release-1.{i}"),
        Shape::At => format!("w@{i}"),
        Shape::Dash => format!("-w{i}"),
        Shape::Option => ["--all", "--detach"][i].into(),
        Shape::Hash => root[..[7, 12][i]].into(),
        Shape::Special => ["stash", "ORIG_HEAD"][i].into(),
    }
}

/// What was seen, each with what was asked, and with the branches' names written `A` and `B`.
struct Seen<'a> {
    names: &'a [String; 2],
    all: Vec<(String, String)>,
}

impl Seen<'_> {
    fn plain(&self, name: &str) -> String {
        let full =
            [("refs/heads/", ""), ("refs/remotes/origin/", "origin/"), ("origin/", "origin/"), ("", "")];
        for (before, after) in full {
            for (n, to) in self.names.iter().zip(["A", "B"]) {
                if name.strip_prefix(before) == Some(n.as_str()) {
                    return format!("{after}{to}");
                }
            }
        }
        for (before, after) in &full[..2] {
            if let Some(rest) = name.strip_prefix(before) {
                return format!("{after}{rest}");
            }
        }
        name.to_string()
    }

    fn note(&mut self, asked: impl Into<String>, got: impl std::fmt::Debug) {
        self.all.push((asked.into(), format!("{got:?}")));
    }

    /// The answer, or that there was none. An error is what the plain name's twin must get too.
    fn got<T: std::fmt::Debug>(&mut self, asked: impl Into<String>, r: anyhow::Result<T>) {
        let asked = asked.into();
        match r {
            Ok(t) => self.note(asked, t),
            Err(e) => {
                if std::env::var_os("NAMES_SHOW").is_some() {
                    eprintln!("{:?} {asked}: {e:#}", self.names);
                }
                self.note(asked, "an error");
            }
        }
    }

    fn named(&mut self, asked: impl Into<String>, r: anyhow::Result<Vec<String>>) {
        let r = r.map(|all| {
            let mut all: Vec<String> = all.iter().map(|n| self.plain(n)).collect();
            all.sort();
            all
        });
        self.got(asked, r);
    }

    fn refs(&mut self, asked: &str, dir: &Path) {
        self.refs_by("objectname", asked, dir);
    }

    /// Where every branch is. `by` is its commit, or its tree once a merge commit names the branches.
    fn refs_by(&mut self, by: &str, asked: &str, dir: &Path) {
        let format = format!("--format=%(refname) %({by})");
        let all = sh(dir, &["for-each-ref", &format, "refs/heads", "refs/remotes"]);
        let all = all.lines().map(|l| {
            let (n, sha) = l.split_once(' ').unwrap();
            format!("{} {sha}", self.plain(n))
        });
        let mut all: Vec<String> = all.collect();
        all.sort();
        self.note(asked, all);
        let head = std::fs::read_to_string(dir.join(".git/HEAD")).unwrap_or_default();
        let head = self.plain(head.trim().strip_prefix("ref: ").unwrap_or(head.trim()));
        self.note(format!("{asked}: HEAD"), head);
        if dir.join(".git").exists() {
            self.note(format!("{asked}: tree"), sh(dir, &["status", "--porcelain"]));
        }
    }
}

fn drawn(d: Diff) -> Vec<String> {
    d.files
        .iter()
        .map(|f| format!("{} {:?}", f.path, f.hunks.iter().map(|h| &h.id).collect::<Vec<_>>()))
        .collect()
}

/// Build the repository with its branches called `names`, read and write it every way, and say
/// what was seen. `tags` are the names that are a tag too.
fn run(names: &[String; 2], files: &[(String, There)], tags: &[String]) -> Seen<'static> {
    own_env();
    let names: &'static [String; 2] = Box::leak(Box::new(names.clone()));
    let (a, b) = (names[0].as_str(), names[1].as_str());
    let mut seen = Seen { names, all: Vec::new() };
    let (t, work, _) = support::repo();
    let origin = t.path().join("origin.git");
    let root = sh(&work, &["rev-parse", "refs/heads/main"]);
    let lines: Vec<String> = (0..30).map(|i| format!("line {i}")).collect();
    for (name, there) in files {
        match there {
            There::Nothing => {}
            There::File => {
                std::fs::create_dir_all(work.join(name).parent().unwrap()).unwrap();
                std::fs::write(work.join(name), "a file\n").unwrap();
            }
            There::Folder => {
                std::fs::create_dir_all(work.join(name)).unwrap();
                std::fs::write(work.join(name).join("inner.txt"), "a file\n").unwrap();
            }
        }
    }
    let dots = work.join("app/[...slug]");
    std::fs::create_dir_all(&dots).unwrap();
    std::fs::write(dots.join("page~1.txt"), "a page\n").unwrap();
    sh(&work, &["add", "-A"]);
    commit(&work, "shared.txt", &lines.join("\n"), "trunk: shared");
    let branch = |name: &str| {
        sh(&work, &["update-ref", &format!("refs/heads/{name}"), "HEAD"]);
        sh(&work, &["symbolic-ref", "HEAD", &format!("refs/heads/{name}")]);
    };
    branch(a);
    commit(&work, "a1.txt", "a1\n", "a: one");
    commit(&work, "a2.txt", "a2\n", "a: two");
    branch(b);
    commit(&work, "b1.txt", "b1\n", "b: one");
    for tag in tags {
        sh(&work, &["update-ref", &format!("refs/tags/{tag}"), &root]);
    }
    if names.iter().any(|n| n == "stash") {
        sh(&work, &["update-ref", "refs/stash", &root]);
    }
    if names.iter().any(|n| n == "ORIG_HEAD") {
        std::fs::write(work.join(".git/ORIG_HEAD"), format!("{root}\n")).unwrap();
    }
    sh(&work, &["push", "-q", "origin", "refs/heads/main:refs/heads/main"]);
    let git = Recording::unkept(Git::open(&work).unwrap());

    // Reads, before anything is pushed.
    let a_tip = sh(&work, &["rev-parse", &format!("refs/heads/{a}")]);
    for (n, who) in [(a, "A"), (b, "B")] {
        seen.got(format!("rev_parse {who}"), git.rev_parse(n));
        seen.got(format!("rev_parse {who}^"), git.rev_parse(&format!("{n}^")));
        seen.got(format!("rev_parse {who}~1"), git.rev_parse(&format!("{n}~1")));
        seen.got(format!("tree_of {who}"), git.tree_of(n));
        seen.got(format!("message_of {who}"), git.message_of(n));
        seen.got(format!("head_message_of {who}"), git.head_message_of(n));
        seen.got(format!("commit_of {who}"), git.commit_of(n));
        seen.got(format!("commit_date {who}"), git.commit_date(n));
        seen.got(format!("parents {who}"), git.parents(n));
        seen.got(format!("subjects_of {who}"), git.subjects_of(n));
        seen.got(format!("count_reachable {who}"), git.count_reachable(n));
        seen.got(format!("holds {who}"), git.holds(n));
        seen.got(format!("holds_each {who}"), git.holds_each(&[n]).and_then(|mut v| v.remove(0)));
        seen.got(format!("fork_point {who}"), git.fork_point(n));
        seen.note(format!("fork_points {who}"), git.fork_points(&[(n, 1)]));
        seen.got(format!("unique_commits {who}"), git.unique_commits(n, "main"));
        seen.got(format!("list_files {who}"), git.list_files(Some(n)));
        seen.got(format!("show_file {who}"), git.show_file(Some(n), "a1.txt"));
        seen.got(format!("show_file {who}, dots"), git.show_file(Some(n), "app/[...slug]/page~1.txt"));
        seen.got(format!("blame_line {who}"), git.blame_line(n, "a1.txt", 1));
        seen.got(
            format!("grep_text {who}"),
            git.grep_text("a1", Grep::default(), Some(n), 9, &Stop::default()),
        );
        seen.got(format!("changed_since {who}"), git.changed_since(n, &["a1.txt", "b1.txt"]));
        seen.got(format!("diff_commit {who}"), git.diff_target(n).map(drawn));
        seen.got(format!("diff main..{who}"), git.diff_target(&format!("main..{n}")).map(drawn));
        seen.got(format!("diff main...{who}"), git.diff_target(&format!("main...{n}")).map(drawn));
        seen.got(format!("would_conflict {who}"), git.would_conflict("main", n));
        seen.got(format!("is_merged_into {who}"), git.is_merged_into(n, "main", &root));
        seen.got(format!("landed_prefix {who}"), git.landed_prefix(n, "main", &root));
        seen.got(format!("merge_base {who}"), git.merge_base("main", n));
        let newest = git.newest(n);
        seen.got(format!("newest {who}"), git.rev_parse(&newest));
        seen.note(format!("branch_exists {who}"), git.branch_exists(n));
        let d = git
            .detached(
                n,
                &format!("names-{who}-{}", t.path().file_name().unwrap().to_string_lossy()),
                "to look",
            )
            .map(|d| {
                let at = Git::open(&d.dir).unwrap().rev_parse("HEAD").unwrap();
                drop(d);
                at
            });
        seen.got(format!("detached {who}"), d);
    }
    seen.got("log_between", git.log_between(a, b));
    seen.got("commits_between", git.commits_between(a, b));
    seen.got("commits", git.commits(a, b));
    seen.got("subjects", git.subjects(a, b));
    seen.got("diff A..B", git.diff_range(a, b).map(drawn));
    seen.note("is_ancestor", (git.is_ancestor(a, b), git.is_ancestor(b, a)));
    seen.named("containing_each", git.containing_each(&[&a_tip]).map(|mut v| v.remove(0)));
    seen.named("branches_holding", git.branches_holding(&a_tip).map(|s| s.into_iter().collect()));
    for (what, got) in [
        ("ahead_of_all", git.ahead_of_all("main")),
        ("one by one", git.clone().as_old(Some(0)).ahead_of_all("main")),
    ] {
        let got =
            got.map(|m| m.iter().map(|(n, c)| format!("{}={c}", seen.plain(n))).collect::<BTreeSet<_>>());
        seen.got(what, got);
    }
    let over = git.ahead_of_all(a).map(|m| m.values().sum::<usize>());
    seen.got("ahead_of_all A", over);
    seen.got("same_commits", git.same_commits(a, b));
    seen.got("line_map", git.line_map(a, b).map(|_| ()));

    // The stack over it, and what the app opens.
    seen.got("track A", stack::track(&git, a, "main").map(|t| t.base));
    seen.got("track B", stack::track(&git, b, a).map(|t| t.base));
    let open = Session::over(Git::clone(&git), Arc::new(FakeForge::new(ProviderKind::Bitbucket))).unwrap();
    let infos = stack::branch_states(&git, &*open.forge, &stack::Store::load(&git).unwrap(), &[]);
    let rows = infos.map(|rows| {
        let row = |r: &stack::BranchInfo| {
            let parent = r.parent.as_deref().map(|p| seen.plain(p));
            (seen.plain(&r.branch), parent, format!("{:?}", r.state))
        };
        rows.iter().map(row).collect::<BTreeSet<_>>()
    });
    seen.got("the list", rows);
    for (n, who) in [(a, "A"), (b, "B")] {
        let draft = open
            .load_draft(n, None)
            .map(|d| (drawn(d.diff), d.commits.iter().map(|c| c.commit.sha.clone()).collect::<Vec<_>>()));
        seen.got(format!("load_draft {who}"), draft);
    }
    seen.refs("read", &work);

    // Writes: both pushed, then trunk moves and the two are put back on it.
    for (n, who) in [(a, "A"), (b, "B")] {
        seen.got(format!("push {who}"), support::push_branch(&git, n).map(|_| ()));
        seen.note(format!("pushed_from_here {who}"), {
            let tip = git.rev_parse(n).unwrap_or_default();
            git.was_at(n, &tip) && git.pushed_from_here(n, &tip)
        });
        seen.got(format!("remote_heads {who}"), git.remote_heads("origin", &[n]).map(|m| m.get(n).cloned()));
    }
    seen.refs("pushed, here", &work);
    seen.refs("pushed, there", &origin);
    let pr = |sha: Option<&str>| git.diff_pull_request("origin", 7, b, a, sha, None).map(|c| drawn(c.diff));
    seen.got("pull request", pr(None));
    let b_tip = sh(&work, &["rev-parse", &format!("refs/heads/{b}")]);
    seen.got("pull request at its head", pr(Some(&b_tip)));
    seen.got("pull request at a short head", pr(Some(&b_tip[..12])));
    seen.note("reads_landed", git.reads_landed("origin", a, Some(&a_tip[..12]), &b_tip));
    let tips = git.remote_tips("main").map(|v| {
        let of = |(t, n): &(murdock_core::git::BranchTip, _)| {
            format!("{}={n}", seen.plain(&format!("origin/{}", t.branch)))
        };
        v.iter().map(of).collect::<BTreeSet<_>>()
    });
    seen.got("remote_tips", tips);

    seen.got("checkout main", git.checkout("main"));
    commit(&work, "trunk.txt", "moved\n", "trunk: moved");
    seen.got("restack", support::restack(&git, a).map(|r| matches!(r, stack::Restacked::Done(_))));
    seen.refs("restacked", &work);
    for (n, who) in [(a, "A"), (b, "B")] {
        seen.got(format!("push {who} again"), support::push_branch(&git, n).map(|_| ()));
    }
    seen.refs("pushed again, there", &origin);

    // Somebody else's commit comes down, by name.
    let old = git.rev_parse("HEAD~1").unwrap();
    seen.got("checkout A", git.checkout(a));
    sh(&work, &["update-ref", &format!("refs/heads/{b}"), &format!("refs/heads/{a}")]);
    seen.got("advance B", git.advance(b, &format!("origin/{b}")));
    seen.refs("advanced", &work);
    seen.got("rebase_onto", git.rebase_onto(&old, "main", b).map(|r| format!("{r:?}").len() < 8));
    seen.refs("rebased", &work);
    seen.got("merge_in", git.checkout(b).and_then(|_| git.merge_in(&git.rev_parse(a)?)));
    seen.refs_by("tree", "merged in", &work);
    let says = git.message_of(b).unwrap_or_default();
    seen.note("merged in: says", says.replacen(&format!("into {b}"), "into B", 1));
    seen.got("replay", git.replay("main", a, b).map(|r| format!("{r:?}").len()));

    let before = git.tips();
    seen.got("checkout main again", git.checkout("main"));
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    seen.got("delete B", deletes_here(&git, &forge, b).map(|_| ()));
    seen.refs_by("tree", "deleted", &work);
    let undone = git.written_since(&before, &["main".into()]).and_then(|w| match w.undo {
        Some(u) => u.apply(&git).map(|_| ()),
        None => anyhow::bail!("nothing to undo"),
    });
    seen.got("undo", undone);
    seen.refs_by("tree", "undone", &work);
    seen.got("copy", git.copy(&[a, b]).and_then(|c| Ok((c.git.rev_parse(a)?, c.git.tree_of(b)?))));
    seen.refs("at the end, there", &origin);
    seen
}

/// What the plain pair reads in a repository with these files. It is the same every time (every date
/// is the same, and `the_check_sees_another_commit` holds two plain pairs to it), so each set of files
/// is read once, whichever case asks first.
fn plain_reads(files: &[(String, There)]) -> Vec<(String, String)> {
    type Read = Arc<OnceLock<Vec<(String, String)>>>;
    type Files = Vec<(String, There)>;
    static READ: Mutex<Vec<(Files, Read)>> = Mutex::new(Vec::new());
    // A name with nothing there is in no repository: only the files that exist tell two apart.
    let there: Vec<_> = files.iter().filter(|(_, there)| *there != There::Nothing).cloned().collect();
    let read = {
        let mut all = READ.lock().unwrap();
        match all.iter().find(|(of, _)| *of == there) {
            Some((_, read)) => read.clone(),
            None => {
                all.push((there, Read::default()));
                all.last().unwrap().1.clone()
            }
        }
    };
    read.get_or_init(|| run(&["plain-one".into(), "plain-two".into()], files, &[]).all).clone()
}

fn check(one: Called, two: Called, main_tag: bool) -> Result<(), TestCaseError> {
    own_env();
    let called = [one, two];
    // The first commit is the same in every case, whatever files there are.
    let (_t, work, _) = support::repo();
    let root = sh(&work, &["rev-parse", "refs/heads/main"]);
    let names = [name(one, 0, &root), name(two, 1, &root)];
    let files: Vec<(String, There)> = names.iter().cloned().zip(called.iter().map(|c| c.there)).collect();
    let mut tags: Vec<String> =
        names.iter().zip(&called).filter(|(_, c)| c.tag).map(|(n, _)| n.clone()).collect();
    if main_tag {
        tags.push("main".into());
    }
    let want = plain_reads(&files);
    let got = run(&names, &files, &tags);
    let off: Vec<String> = want
        .iter()
        .zip(&got.all)
        .filter(|(w, g)| w != g)
        .map(|((asked, w), (_, g))| format!("{asked}\n  plain:  {w}\n  called: {g}"))
        .collect();
    prop_assert!(off.is_empty(), "{names:?}, tags {tags:?}:\n{}", off.join("\n"));
    Ok(())
}

/// Every one of them, side by side: one is a second of waiting for git.
fn check_each(all: &[(Called, Called, bool)]) -> Vec<String> {
    std::thread::scope(|s| {
        let runs = all.iter().map(|&(one, two, main_tag)| {
            murdock_core::work::spawn_scoped(s, "oracle_git_names", move || check(one, two, main_tag))
        });
        let runs: Vec<_> = runs.collect();
        let ends = all.iter().zip(runs).map(|(c, r)| r.join().unwrap().map_err(|e| format!("{c:?}: {e}")));
        ends.filter_map(Result::err).collect()
    })
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 8, ..oracle::config() })]

    #[test]
    fn a_branch_is_read_and_moved_the_same_whatever_it_is_called(
        five in prop::collection::vec((called(), called(), any::<bool>()), 5),
    ) {
        let off = check_each(&five);
        prop_assert!(off.is_empty(), "{}", off.join("\n\n"));
    }
}

/// Each shape on its own, so one that breaks is named even when the campaign stops at another.
#[test]
fn every_shape_of_a_name_once() {
    use Shape::*;
    let mut all = Vec::new();
    for shape in [Word, Slash, Dot, At, Dash, Option, Hash, Special] {
        for (there, tag) in
            [(There::Nothing, false), (There::File, false), (There::Folder, false), (There::Nothing, true)]
        {
            let c = Called { shape, there, tag };
            all.push((c, c, tag));
        }
    }
    let off: Vec<String> = all.chunks(8).flat_map(check_each).collect();
    assert!(off.is_empty(), "{}", off.join("\n\n"));
}

/// The comparison catches a reading of another commit, and knows a name under every prefix.
#[test]
fn the_check_sees_another_commit() {
    own_env();
    let plain = ["plain-one".to_string(), "plain-two".to_string()];
    let files = [("notes".to_string(), There::File)];
    let (one, two) = (run(&plain, &files, &[]), run(&["x".into(), "y".into()], &files, &[]));
    for (one, two) in one.all.iter().zip(&two.all) {
        assert_eq!(one, two, "two plain pairs read the same");
    }
    for (asked, got) in &one.all {
        assert!(!got.contains("an error"), "{asked} of a plain name");
    }
    let swapped = run(&["y".into(), "x".into()], &[("notes".to_string(), There::Folder)], &[]);
    assert_ne!(one.all, swapped.all);
}

/// What a refused name is told says what is wrong with it: something is said of exactly the names git refuses.
/// Every one or two of git's awkward pieces is tried alone and inside a word.
#[test]
fn a_name_is_faulted_exactly_when_git_refuses_it() {
    let (_tmp, _work, git) = support::repo();
    let pieces = [
        "a", "É", " ", "\t", "~", "^", ":", "?", "*", "[", "\\", ".", "..", "/", "-", "@", "{", "}", "]",
        "'", ".lock", "HEAD",
    ];
    let mut names = vec![String::new()];
    for one in pieces {
        names.extend([one.to_string(), format!("b{one}b")]);
        for two in pieces {
            names.extend([format!("{one}{two}"), format!("b{one}{two}b")]);
        }
    }
    let share = names.len().div_ceil(8);
    std::thread::scope(|all| {
        for names in names.chunks(share) {
            let git = &git;
            murdock_core::work::spawn_scoped(all, "oracle_git_names", move || {
                for name in names {
                    let why = stack::rename::unfit(name);
                    assert_eq!(why.is_none(), git.is_branch_name(name), "{name:?}: {why:?}");
                }
            });
        }
    });
}
