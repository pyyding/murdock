//! The repository every stack test runs against: `main` with one file, pushed to a bare
//! `origin`, plus the stack shapes the tests build on top of it.

#![allow(dead_code)] // Each test file uses the shapes it needs and no more.

mod calls;
mod program;
mod python;
pub mod reach;
pub mod tool;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub use calls::*;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{PrState, ProviderKind};
use murdock_core::git::Git;
use murdock_core::git::journal::Recording;
use murdock_core::stack::asked::{Asks, By, ToAsk};
use murdock_core::stack::{BranchInfo, BranchState, Store, Yes, branch_states, push_branch_with, track};
pub use program::write_program;
pub use python::python;

/// A person's yes under the names that are right.
pub fn allow(root: &Path) -> anyhow::Result<murdock_core::intel::exact::Repository> {
    use murdock_core::intel::exact;
    exact::allow(root, &exact::around(root))
}

pub fn sh(dir: &Path, args: &[&str]) -> String {
    sh_with(dir, args, &[])
}

fn sh_with(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.email=t@example.com", "-c", "user.name=t"])
        .env("GIT_EDITOR", "true")
        .envs(env.iter().copied())
        .args(args)
        .output()
        .unwrap();
    // How it ended and both that it said: a signal leaves no words, and some refusals are on stdout alone.
    let said = |of: &[u8]| String::from_utf8_lossy(of).trim().to_string();
    let (err, words) = (said(&out.stderr), said(&out.stdout));
    assert!(out.status.success(), "git {args:?}: {}, stderr {err:?}, stdout {words:?}", out.status);
    words
}

/// Whether git went well, for what may fail.
pub fn git_ok(dir: &Path, args: &[&str]) -> bool {
    Command::new("git").arg("-C").arg(dir).args(args).output().unwrap().status.success()
}

/// Git's own, which stops on the clash.
pub fn begin(at: &Path, args: &[&str]) {
    assert!(!git_ok(at, args), "{args:?} clashes");
}

/// Every branch of the repository at `dir`, with its commit.
pub fn tips(dir: &Path) -> BTreeMap<String, String> {
    let all = sh(dir, &["for-each-ref", "--format=%(refname:strip=2) %(objectname)", "refs/heads"]);
    all.lines().filter_map(|l| l.split_once(' ')).map(|(b, at)| (b.into(), at.into())).collect()
}

/// The same as git lists it.
pub fn heads(dir: &Path) -> String {
    sh(dir, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"])
}

/// The home of this program's tests, made on the first call and never the user's.
pub fn own_home() -> &'static PathBuf {
    static HOME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    HOME.get_or_init(|| {
        let home = tempfile::tempdir().unwrap().keep();
        // SAFETY: every test asks for its home before it reads the environment.
        unsafe { std::env::set_var("HOME", &home) };
        home
    })
}

/// The same, where a build that is waited for is looked at again at once.
pub fn own_home_that_waits_for_no_build() {
    static POLLS: std::sync::Once = std::sync::Once::new();
    own_home();
    let polls = format!("{}BUILDS_POLL_MS", murdock_core::brand::ENV_PREFIX);
    // SAFETY: as above.
    POLLS.call_once(|| unsafe { std::env::set_var(polls, "1") });
}

/// Git's own record of origin's copy of `branch`, as it would be had each line been written `minutes` ago.
pub fn pushed_ago(dir: &Path, branch: &str, minutes: u64) {
    let log = dir.join(".git/logs/refs/remotes/origin").join(branch);
    let line = |l: &str| {
        let (who, said) = l.split_once('\t').unwrap();
        let at = who.rsplit(' ').nth(1).unwrap();
        let then = (at.parse::<u64>().unwrap() - minutes * 60).to_string();
        format!("{}\t{said}\n", who.replace(at, &then))
    };
    let then: String = std::fs::read_to_string(&log).unwrap().lines().map(line).collect();
    std::fs::write(&log, then).unwrap();
}

/// What a plan says of every branch here where nobody is asked to review it.
pub fn asks_nobody(git: &Git) -> Asks {
    let nobody = ToAsk { people: Vec::new(), by: By::Nobody };
    let mut asks = Asks::default();
    asks.extend(git.local_branches().unwrap().into_iter().map(|b| (b, nobody.clone())));
    asks
}

/// Whom the plan of a push of everything asks, with what it links.
pub fn asks_as_planned(git: &Git, forge: &dyn murdock_core::forge::Forge) -> Asks {
    murdock_core::stack::plan::push_all(git, forge).unwrap().asks
}

pub fn commit(dir: &Path, file: &str, content: &str, msg: &str) {
    stage(dir, file, content);
    sh(dir, &["commit", "-q", "-m", msg]);
}

/// A commit dated `when` (anything `git` reads as a date). The **committer** date is what
/// Murdock ages a branch by, and only the environment sets that one.
pub fn commit_dated(dir: &Path, file: &str, content: &str, msg: &str, when: &str) {
    stage(dir, file, content);
    let dates = [("GIT_COMMITTER_DATE", when), ("GIT_AUTHOR_DATE", when)];
    sh_with(dir, &["commit", "-q", "-m", msg], &dates);
}

/// The repository with no record of what is done to it, as a test looks at that itself.
pub fn unkept(at: &Path) -> Recording {
    Recording::unkept(Git::open(at).unwrap())
}

/// `main` with one file, pushed to a bare origin.
pub fn repo() -> (tempfile::TempDir, std::path::PathBuf, Recording) {
    static MADE: Made = Made::new();
    MADE.copy(|tmp| {
        let origin = tmp.join("origin.git");
        let work = tmp.join("work");
        // `ref_tables.rs` runs other files' tests in repositories that keep their refs in tables, and
        // GIT_DEFAULT_REF_FORMAT=reftable runs all of them so, with every repository a test makes itself.
        let here = if env!("CARGO_CRATE_NAME") == "ref_tables" { "reftable" } else { "files" };
        let refs = std::env::var("GIT_DEFAULT_REF_FORMAT").unwrap_or(here.into());
        // A third of the test programs have IDs of 64 digits, and GIT_DEFAULT_HASH=sha256 gives them to all. Git's own
        // default stays, as it does for a person who has one such repository among others.
        let long = env!("CARGO_CRATE_NAME").bytes().map(u32::from).sum::<u32>().is_multiple_of(3);
        let ids = std::env::var("GIT_DEFAULT_HASH").unwrap_or(if long { "sha256" } else { "sha1" }.into());
        let ids = format!("--object-format={ids}");
        std::fs::create_dir(&work).unwrap();
        // By the environment: a git before 2.45 has files alone, and refuses the option even for those.
        let kept = [("GIT_DEFAULT_REF_FORMAT", refs.as_str())];
        sh_with(tmp, &["init", "-q", "--bare", "-b", "main", &ids, origin.to_str().unwrap()], &kept);
        sh_with(&work, &["init", "-q", "-b", "main", &ids], &kept);
        assert_eq!(
            refs == "reftable",
            work.join(".git/reftable").is_dir(),
            "this git keeps no refs in tables"
        );
        // Murdock's own rebases commit with the repository's identity, not the machine's.
        sh(&work, &["config", "user.email", "test@example.com"]);
        sh(&work, &["config", "user.name", "Test"]);
        commit(&work, "a.txt", "one\n", "init");
        sh(&work, &["remote", "add", "origin", origin.to_str().unwrap()]);
        sh(&work, &["push", "-q", "-u", "origin", "main"]);
        sh(&work, &["remote", "set-head", "origin", "main"]);
    })
}

/// A `work` and its `origin.git`, made by git once in a test program and written out again from memory for
/// every case after: making one is some twenty processes, and the laws ask for thousands.
pub struct Made(std::sync::OnceLock<(String, Vec<Entry>)>);

/// A path under the folder, its mode, and what is there.
type Entry = (std::path::PathBuf, u32, Kept);

enum Kept {
    Folder,
    File(Vec<u8>),
    Link(std::path::PathBuf),
}

impl Made {
    pub const fn new() -> Self {
        Self(std::sync::OnceLock::new())
    }

    /// A `repo()` with `more` done to it, kept the same way.
    pub fn repo(
        &self,
        more: impl FnOnce(&Path, &Recording),
    ) -> (tempfile::TempDir, std::path::PathBuf, Recording) {
        self.copy(|tmp| {
            let (from, work, git) = repo();
            more(&work, &git);
            for part in ["work", "origin.git"] {
                std::fs::rename(from.path().join(part), tmp.join(part)).unwrap();
            }
            let origin = tmp.join("origin.git");
            sh(&tmp.join("work"), &["remote", "set-url", "origin", origin.to_str().unwrap()]);
        })
    }

    /// `make` is given an empty folder, and says where it is nowhere but in `work`'s configuration.
    fn copy(&self, make: impl FnOnce(&Path)) -> (tempfile::TempDir, std::path::PathBuf, Recording) {
        let (made_at, entries) = self.0.get_or_init(|| {
            let tmp = tempfile::tempdir().unwrap();
            make(tmp.path());
            let mut entries = Vec::new();
            read_under(tmp.path(), Path::new(""), &mut entries);
            (tmp.path().to_str().unwrap().to_string(), entries)
        });
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("work");
        let config = Path::new("work/.git/config");
        for (path, mode, kept) in entries {
            let at = tmp.path().join(path);
            match kept {
                Kept::Folder => std::fs::create_dir(&at).unwrap(),
                Kept::Link(to) => {
                    std::os::unix::fs::symlink(to, &at).unwrap();
                    continue;
                }
                Kept::File(text) if path == config => {
                    let text = std::str::from_utf8(text).unwrap();
                    std::fs::write(&at, text.replace(made_at, tmp.path().to_str().unwrap())).unwrap();
                }
                Kept::File(bytes) => std::fs::write(&at, bytes).unwrap(),
            }
            // not started: what git made, and it runs no hook of it
            std::fs::set_permissions(&at, std::os::unix::fs::PermissionsExt::from_mode(*mode)).unwrap();
        }
        // The index knows each file by its inode and times, which are new.
        sh(&work, &["update-index", "-q", "--refresh"]);
        let git = unkept(&work);
        (tmp, work, git)
    }
}

fn read_under(root: &Path, at: &Path, out: &mut Vec<Entry>) {
    for e in std::fs::read_dir(root.join(at)).unwrap() {
        let e = e.unwrap();
        let path = at.join(e.file_name());
        let meta = e.path().symlink_metadata().unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
        let kept = match meta.file_type() {
            t if t.is_dir() => Kept::Folder,
            t if t.is_symlink() => Kept::Link(std::fs::read_link(e.path()).unwrap()),
            _ => Kept::File(std::fs::read(e.path()).unwrap()),
        };
        out.push((path.clone(), mode, kept));
        if meta.is_dir() {
            read_under(root, &path, out);
        }
    }
}

/// Make the bare `origin` refuse every push, so a test can prove a push did not happen: the
/// hook only runs on receive, leaving `ls-remote` and `fetch` working.
pub fn refuse_pushes(origin: &Path) {
    let hook = origin.join("hooks").join("pre-receive");
    write_hook(&hook, "#!/bin/sh\necho 'origin refused the push' >&2\nexit 1\n");
}

/// Install a `pre-push` hook in the work repository and return the file it appends to: a
/// line per invocation, then the ref lines git handed it on stdin.
pub fn record_pre_push(work: &Path) -> std::path::PathBuf {
    let log = work.join("pre-push.log");
    let body = format!("#!/bin/sh\necho '== run' >> {0}\ncat >> {0}\n", log.display());
    write_hook(&work.join(".git").join("hooks").join("pre-push"), &body);
    log
}

pub fn reject_in_pre_push(work: &Path) {
    let body = "#!/bin/sh\ncat > /dev/null\necho 'pre-push: eslint failed.' >&2\nexit 1\n";
    write_hook(&work.join(".git").join("hooks").join("pre-push"), body);
}

pub fn write_hook(at: &Path, body: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    write_program(at, body);
}

/// main ← feat-a (a.txt) ← feat-b (b.txt), both tracked; leaves feat-b checked out.
pub fn two_level(work: &Path, git: &Recording) {
    sh(work, &["checkout", "-q", "-b", "feat-a"]);
    commit(work, "a.txt", "one\ntwo\n", "a: add two");
    sh(work, &["checkout", "-q", "-b", "feat-b"]);
    commit(work, "b.txt", "bee\n", "b: add bee");
    track(git, "feat-a", "main").unwrap();
    track(git, "feat-b", "feat-a").unwrap();
}

/// `two_level`, both of them open pull requests at a host of that kind.
pub fn pushed(host: ProviderKind) -> (tempfile::TempDir, PathBuf, Recording, FakeForge) {
    let (t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(host);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    (t, work, git, forge)
}

/// The rows as they are now.
pub fn infos(git: &Git, forge: &FakeForge) -> Vec<BranchInfo> {
    branch_states(git, forge, &Store::load(git).unwrap(), &[]).unwrap()
}

/// The row of `branch` as it is now.
pub fn row(git: &Git, forge: &FakeForge, branch: &str) -> Option<BranchInfo> {
    infos(git, forge).into_iter().find(|i| i.branch == branch)
}

pub fn states(git: &Recording, forge: &FakeForge) -> Vec<(String, String, BranchState)> {
    infos(git, forge).into_iter().map(|i| (i.branch, i.parent.unwrap_or_default(), i.state)).collect()
}

/// The first bytes of a picture or a recording, by its name, with a tag behind.
pub fn bytes(name: &str, tag: &str) -> Vec<u8> {
    let head: &[u8] = if name.ends_with(".mp4") { b"\0\0\0\x18ftypisom" } else { b"\x89PNG\r\n\x1a\n" };
    [head, tag.as_bytes()].concat()
}

pub fn stage(dir: &Path, file: &str, content: &str) {
    std::fs::write(dir.join(file), content).unwrap();
    sh(dir, &["add", file]);
}

pub fn file_at(dir: &Path, rev: &str, file: &str) -> String {
    sh(dir, &["show", &format!("{rev}:{file}")])
}

/// main ← feat-a (adds greek lines) ← feat-b (shouts beta) ← feat-c (c.txt); feat-c out.
pub fn greek(work: &Path, git: &Recording, top: bool) {
    commit(work, "a.txt", "x\n", "main: x");
    sh(work, &["checkout", "-q", "-b", "feat-a"]);
    commit(work, "a.txt", "x\nalpha\nbeta\ngamma\n", "a: greek");
    sh(work, &["checkout", "-q", "-b", "feat-b"]);
    commit(work, "a.txt", "x\nalpha\nBETA\ngamma\n", "b: shout beta");
    track(git, "feat-a", "main").unwrap();
    track(git, "feat-b", "feat-a").unwrap();
    if top {
        sh(work, &["checkout", "-q", "-b", "feat-c"]);
        commit(work, "c.txt", "sea\n", "c: sea");
        track(git, "feat-c", "feat-b").unwrap();
    }
}

/// Somebody commits `late.txt` in the checkout at `at` while a push from `work` is on its way.
pub fn commits_while_it_pushes(work: &Path, at: &Path) {
    let body = format!(
        "#!/bin/sh\ncat > /dev/null\nunset $(git rev-parse --local-env-vars)\ncd '{}'\necho late > late.txt\ngit add late.txt\ngit commit -q -m late",
        at.display()
    );
    write_hook(&work.join(".git/hooks/pre-push"), &body);
}

/// main ← alpha ← beta ← gamma ← delta, and sigma on alpha beside beta. Each commit has a file of its own,
/// named as its subject; `commits` says how many each has.
pub const FAMILY: [(&str, &str); 5] =
    [("alpha", "main"), ("beta", "alpha"), ("gamma", "beta"), ("delta", "gamma"), ("sigma", "alpha")];

pub fn family(work: &Path, git: &Recording, commits: [usize; 5]) {
    for ((branch, parent), n) in FAMILY.into_iter().zip(commits) {
        sh(work, &["checkout", "-q", "-b", branch, parent]);
        (1..=n).for_each(|i| adds(work, &format!("{branch}-{i}")));
        track(git, branch, parent).unwrap();
    }
    sh(work, &["checkout", "-q", "main"]);
}

pub fn adds(at: &Path, name: &str) {
    commit(at, name, name, name);
}

/// Somebody takes the newest commit off `branch` on origin.
pub fn takes_off(origin: &Path, branch: &str) {
    sh(origin, &["update-ref", &format!("refs/heads/{branch}"), &format!("{branch}^")]);
}

/// A push of `branch` by somebody who was told what it puts back there, and said yes.
pub fn puts_back(git: &Recording, branch: &str) -> anyhow::Result<String> {
    let told = murdock_core::stack::plan::back_by(git, None, branch)?;
    push_branch_with(git, None, branch, &Yes { puts_back: &told, ..Yes::default() })
}

/// Somebody puts a commit of their own on `branch` on origin.
pub fn puts_on(origin: &Path, branch: &str, name: &str) {
    let at = origin.parent().unwrap().join(format!("puts-{name}"));
    sh(origin, &["worktree", "add", "-q", "--detach", at.to_str().unwrap(), branch]);
    adds(&at, name);
    let made = sh(&at, &["rev-parse", "HEAD"]);
    sh(origin, &["worktree", "remove", "--force", at.to_str().unwrap()]);
    sh(origin, &["update-ref", &format!("refs/heads/{branch}"), &made]);
}

/// `branch` is deleted as it is now.
pub fn deletes_here(
    git: &Recording,
    forge: &dyn murdock_core::forge::Forge,
    branch: &str,
) -> anyhow::Result<String> {
    murdock_core::stack::delete_seen(git, forge, branch, &git.rev_parse(&format!("refs/heads/{branch}"))?)
}

/// Somebody else's clone of `origin` beside it, called `name`, with `branch` checked out.
pub fn clone_at(origin: &Path, name: &str, branch: &str) -> PathBuf {
    let at = origin.with_file_name(name);
    sh(origin, &["clone", "-q", "-b", branch, ".", at.to_str().unwrap()]);
    at
}

/// Somebody else commits `file` on `branch` in a clone of their own and pushes it. Says which commit that is.
pub fn mate_pushes(origin: &Path, branch: &str, (file, content): (&str, &str), says: &str) -> String {
    let at = clone_at(origin, &format!("mate-{file}"), branch);
    commit(&at, file, content, says);
    sh(&at, &["push", "-q", "origin", branch]);
    sh(&at, &["rev-parse", "HEAD"])
}

/// How `mates_commit` signs as somebody with a name.
pub const CARLA: [&str; 4] = ["-c", "user.name=Carla Mendes", "-c", "user.email=carla@example.com"];

/// Somebody else puts a commit on `branch` on origin that changes no file. Says which it is.
pub fn mates_commit(origin: &Path, branch: &str, says: &str, who: &[&str]) -> String {
    let tree = format!("{branch}^{{tree}}");
    let made = sh(origin, &[who, &["commit-tree", &tree, "-p", branch, "-m", says]].concat());
    sh(origin, &["update-ref", &format!("refs/heads/{branch}"), &made]);
    made
}

/// The host squashes `branch` into trunk and keeps the branch.
pub fn merges(origin: &Path, forge: &FakeForge, branch: &str) {
    let made =
        ["commit-tree", &format!("{branch}^{{tree}}"), "-p", "main", "-m", &format!("Merged {branch}")];
    let made = sh(origin, &made);
    sh(origin, &["update-ref", "refs/heads/main", &made]);
    forge.set_source_commit(branch, &sh(origin, &["rev-parse", branch]));
    forge.set_state(branch, PrState::Merged);
}

/// `branch` is squashed into trunk in the checkout, which goes up; trunk is left checked out.
pub fn squashes_here(work: &Path, branch: &str) {
    sh(work, &["checkout", "-q", "main"]);
    sh(work, &["merge", "-q", "--squash", branch]);
    sh(work, &["commit", "-q", "-m", &format!("Merged in {branch} (pull request #1)")]);
    sh(work, &["push", "-q", "origin", "main"]);
}

/// Somebody rewrites the newest commit of `branch` in the checkout, to another text of the same file.
pub fn amends(work: &Path, branch: &str, subject: &str) {
    sh(work, &["checkout", "-q", branch]);
    let file = sh(work, &["diff", "--name-only", "HEAD^", "HEAD"]);
    let file = file.lines().next().unwrap();
    let was = std::fs::read_to_string(work.join(file)).unwrap();
    std::fs::write(work.join(file), format!("{was} amended")).unwrap();
    sh(work, &["commit", "-q", "-a", "--amend", "-m", subject]);
    sh(work, &["checkout", "-q", "main"]);
}

/// `branch` is deleted on origin, which is heard of here, and made there again without its newest commit.
pub fn made_again(work: &Path, origin: &Path, branch: &str) {
    let (name, less) = (format!("refs/heads/{branch}"), sh(origin, &["rev-parse", &format!("{branch}^")]));
    sh(origin, &["update-ref", "-d", &name]);
    sh(work, &["fetch", "-q", "--prune", "origin"]);
    sh(origin, &["update-ref", &name, &less]);
}

/// `family` in a clone of its own, tracked as it is.
pub fn clones(origin: &Path, at: &Path) -> Recording {
    // The one it is made on is written down here in another way than the rest.
    sh(origin, &["clone", "-q", "-b", "sigma", ".", at.to_str().unwrap()]);
    sh(at, &["config", "user.email", "test@example.com"]);
    sh(at, &["config", "user.name", "Test"]);
    let git = unkept(at);
    for (branch, parent) in FAMILY {
        sh(at, &["checkout", "-q", branch]);
        track(&git, branch, parent).unwrap();
    }
    sh(at, &["checkout", "-q", "main"]);
    git
}

/// Does `push`, which origin takes or does not. Its answer is lost and origin cannot be asked.
pub fn unheard(work: &Path, takes: bool, push: impl FnOnce() -> anyhow::Result<()>) {
    let origin = std::path::PathBuf::from(sh(work, &["remote", "get-url", "--push", "origin"]));
    let (aside, answer) = (origin.with_extension("aside"), origin.with_extension("answer"));
    let takes = if takes { "git receive-pack --stateless-rpc \"$1\"" } else { "cat" };
    let says = "#!/bin/sh\ngit receive-pack --advertise-refs \"$1\"\n";
    write_hook(&answer, &format!("{says}{takes} > /dev/null\nmv \"$1\" {}\nexit 1\n", aside.display()));
    sh(work, &["config", "remote.origin.receivepack", answer.to_str().unwrap()]);
    push().unwrap();
    std::fs::rename(&aside, &origin).unwrap();
    sh(work, &["config", "--unset", "remote.origin.receivepack"]);
}
