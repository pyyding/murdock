//! One look at a repository: what is read of it for one answer to a person, such as what a merge does with each of its
//! ticks on and off. Within one the same question starts git once, as git's own start is most of what a question costs
//! (20 ms on some Macs), and all of it is of the moment it was first asked. A branch that moves meanwhile is shown
//! where it was, and what goes by that is refused as for any other that moved since (`stack::effect::Agreed`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::{Arc, Mutex, MutexGuard};

use super::Snapshot;
use super::moved::after_settings;
use crate::trace::Attached;

/// The checkout it was asked in, or the repository where it is of no checkout, and in which words, with what it was
/// given to read.
type Asked = (PathBuf, Vec<String>, String);

#[derive(Default)]
pub struct Heard {
    said: HashMap<Asked, Output>,
    refs: HashMap<PathBuf, Arc<Snapshot>>,
}

pub(crate) type Look = Arc<Mutex<Heard>>;

thread_local! {
    static NOW: RefCell<Option<Look>> = const { RefCell::new(None) };
}

/// `read` as one look, or as part of the one that is going on.
pub fn one<T>(read: impl FnOnce() -> T) -> T {
    let _on = now().is_none().then(|| attach(Look::default()));
    read()
}

pub(crate) fn now() -> Option<Look> {
    NOW.with(|n| n.borrow().clone())
}

/// For a thread that reads for another one.
pub(crate) fn attach(look: Look) -> Attached<Look> {
    Attached::to(&NOW, Some(look))
}

fn held(look: &Look) -> MutexGuard<'_, Heard> {
    look.lock().unwrap_or_else(|e| e.into_inner())
}

/// What git said to these words, by `ask` where nobody asked yet. What may change anything ends what was heard so far.
pub(super) fn said<E>(
    git: &super::Git,
    args: &[&str],
    (env, stdin): (&[(&str, &str)], &str),
    ask: impl FnOnce() -> Result<Output, E>,
) -> Result<Output, E> {
    let Some(look) = now() else { return ask() };
    if !reads(args) {
        let out = ask();
        *held(&look) = Heard::default();
        return out;
    }
    let words = env.iter().map(|(name, is)| format!("{name}={is}")).chain(args.iter().map(|a| a.to_string()));
    let at = if of_a_checkout(args) { git.root() } else { git.git_common_dir() };
    let asked = (at.to_path_buf(), words.collect(), stdin.to_string());
    if let Some(out) = held(&look).said.get(&asked) {
        return Ok(out.clone());
    }
    let out = ask()?;
    // Who waits for the index asks again.
    if !super::index_locked(&String::from_utf8_lossy(&out.stderr)) {
        held(&look).said.insert(asked, out.clone());
    }
    Ok(out)
}

/// The refs of the repository at `common`, by `read` where nobody asked yet.
pub(super) fn refs(common: &Path, read: impl FnOnce() -> Option<Arc<Snapshot>>) -> Option<Arc<Snapshot>> {
    let Some(look) = now() else { return read() };
    if let Some(refs) = held(&look).refs.get(common) {
        return Some(refs.clone());
    }
    let refs = read()?;
    held(&look).refs.insert(common.to_path_buf(), refs.clone());
    Some(refs)
}

/// Something was changed, or may have been.
pub(super) fn ends() {
    if let Some(look) = now() {
        *held(&look) = Heard::default();
    }
}

/// Whether another worktree of the repository may have another answer.
fn of_a_checkout(args: &[&str]) -> bool {
    let index = ["config", "diff", "diff-index", "ls-files", "read-tree", "status", "update-index"];
    after_settings(args).first().is_none_or(|what| index.contains(what))
        || args.iter().any(|a| a.contains("HEAD") || a.contains('@'))
}

/// Whether git says the same to these words until somebody changes something. One not named here is taken to change it.
/// What makes an object is among them: the same words make the same one, and no ref has it.
pub(super) fn reads(args: &[&str]) -> bool {
    match after_settings(args) {
        ["worktree", "list", ..] | ["remote", "get-url", ..] | ["reflog", "show", ..] => true,
        ["update-index", "-q", "--refresh"] | ["config", _] => true,
        ["config", how, ..] => how.starts_with("--get"),
        ["read-tree", rest @ ..] => rest.contains(&"-n"),
        [what, ..] => matches!(
            *what,
            "cat-file"
                | "cherry"
                | "commit-tree"
                | "diff"
                | "diff-index"
                | "diff-tree"
                | "for-each-ref"
                | "log"
                | "ls-files"
                | "ls-remote"
                | "ls-tree"
                | "merge-base"
                | "merge-tree"
                | "patch-id"
                | "rev-list"
                | "rev-parse"
                | "show"
                | "status"
        ),
        [] => false,
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use proptest::prelude::*;

    use super::super::tests::{sh, temp_repo};
    use super::super::{Git, not_a_rev};
    use super::*;
    use crate::trace::{Flow, Outcome};

    #[test]
    fn a_look_starts_git_once_for_a_question_and_ends_with_a_change() {
        let (dir, git) = temp_repo();
        let flow = Flow::start("test", "look");
        let cost = || flow.cost().git();
        let first = one(|| {
            let was = git.message_of("HEAD").unwrap();
            let asked = cost();
            assert_eq!(
                (one(|| git.message_of("HEAD").unwrap()), cost()),
                (was, asked),
                "one in it is the same"
            );
            let beside = crate::work::each("git", 2, &[()], |()| git.message_of("HEAD").is_ok());
            assert_eq!((beside.len(), cost()), (1, asked), "so is what another thread reads for it");
            let at = git.refs().unwrap().heads;
            sh(dir.path(), &["branch", "-q", "somebody-elses"]);
            assert_eq!(git.refs().unwrap().heads, at, "all of it is of one moment");
            git.run(&super::super::args!["branch", "mine"]).unwrap();
            assert!(
                git.branch_exists("mine") && git.branch_exists("somebody-elses"),
                "until this changes something"
            );
            cost()
        });
        git.message_of("HEAD").unwrap();
        assert_eq!(cost(), first + 1, "nothing is held after it");
        flow.end(Outcome::Ok);
    }

    /// What waits for somebody else's index gets it, in a look too.
    #[test]
    fn what_the_index_was_held_for_is_asked_again() {
        let (dir, git) = temp_repo();
        let lock = dir.path().join(".git/index.lock");
        std::fs::write(&lock, "").unwrap();
        let release = crate::work::spawn("git", move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            std::fs::remove_file(lock).unwrap();
        });
        one(|| git.run(&super::super::args!["read-tree", "-m", "-u", "-n", "HEAD", "HEAD"])).unwrap();
        release.join().unwrap();
    }

    /// What happens to a repository with two checkouts, each in the one or the other.
    #[derive(Debug, Clone)]
    enum Act {
        Commit(usize),
        Stage(usize, u8),
        /// `spare`, which no checkout has, goes to where one of them is, or a commit before.
        Move(usize, bool),
        Drop,
        /// Commits come and no ref moves.
        Bring,
    }

    fn acts() -> impl Strategy<Value = Vec<Act>> {
        let act = prop_oneof![
            (0..2usize).prop_map(Act::Commit),
            (0..2usize, any::<u8>()).prop_map(|(at, n)| Act::Stage(at, n)),
            (0..2usize, any::<bool>()).prop_map(|(at, back)| Act::Move(at, back)),
            Just(Act::Drop),
            Just(Act::Bring),
        ];
        proptest::collection::vec(act, 1..7)
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..Default::default() })]

        /// Law: whatever is kept of what git said, in a look or until a ref moves, is what git says now, in each
        /// checkout, whoever changed something. In a look it is this app that does.
        #[test]
        fn what_is_kept_is_what_git_says(acts in acts(), looks in any::<bool>()) {
            let (dir, git) = temp_repo();
            let other = tempfile::tempdir().unwrap();
            let (from, _) = temp_repo();
            sh(from.path(), &["commit", "-q", "--allow-empty", "-m", "Brought"]);
            let brought = Command::new("git").arg("-C").arg(from.path()).args(["rev-parse", "HEAD"]).output().unwrap();
            let brought = String::from_utf8(brought.stdout).unwrap().trim().to_string();
            for set in [["config", "user.name", "t"], ["config", "user.email", "t@example.com"]] {
                sh(dir.path(), &set);
            }
            let two = other.path().join("two");
            sh(dir.path(), &["worktree", "add", "-q", "-b", "two", two.to_str().unwrap()]);
            let at = [git, Git::open(&two).unwrap()];
            let go = || {
                same(&at, &brought);
                for act in &acts {
                    let run = |n: usize, args: &[&str]| match looks {
                        true => drop(at[n].output_of(&args.iter().map(|a| not_a_rev(*a)).collect::<Vec<_>>(), "")),
                        false => drop(Command::new("git").arg("-C").arg(at[n].root()).args(args).output().unwrap()),
                    };
                    match act {
                        Act::Commit(n) => run(*n, &["commit", "-q", "--allow-empty", "-m", "More"]),
                        Act::Stage(n, what) => {
                            std::fs::write(at[*n].root().join("file"), what.to_string()).unwrap();
                            run(*n, &["add", "file"]);
                        }
                        Act::Move(n, back) => {
                            run(*n, &["branch", "-f", "spare", if *back { "HEAD~1" } else { "HEAD" }]);
                        }
                        Act::Drop => run(0, &["branch", "-D", "spare"]),
                        Act::Bring => run(0, &["fetch", "-q", "--no-write-fetch-head", from.path().to_str().unwrap(), &brought]),
                    }
                    same(&at, &brought);
                }
            };
            if looks { one(go) } else { go() }
        }
    }

    /// Asked twice, so that what is kept is what answers.
    fn same(at: &[Git; 2], brought: &str) {
        let of_checkouts: [&[&str]; 6] = [
            &["rev-parse", "HEAD"],
            &["log", "--format=%H %s", "@"],
            &["status", "--porcelain"],
            &["ls-files", "-s"],
            &["diff", "--cached", "--name-only"],
            &["for-each-ref"],
        ];
        let of_refs: [&[&str]; 6] = [
            &["rev-parse", "--verify", "-q", "spare^{commit}"],
            &["rev-list", "main", "--not", "two"],
            &["reflog", "show", "--format=%H %gs", "refs/heads/two", "--"],
            &["rev-parse", "--verify", "-q", "refs/heads/two@{1}"],
            &["cat-file", "-t", brought],
            &["rev-list", brought, "main"],
        ];
        fn words<'a>(args: &[&'a str]) -> Vec<super::super::Arg<'a>> {
            args.iter().map(|a| not_a_rev(*a)).collect()
        }
        for git in at.iter().chain(at) {
            let raw =
                |args: &[&str]| Command::new("git").arg("-C").arg(git.root()).args(args).output().unwrap();
            let ask = |args: &[&str], stands: bool| match stands {
                true => git.standing(&words(args), "").unwrap(),
                false => git.output_of(&words(args), "").unwrap(),
            };
            for (args, stands) in
                of_checkouts.map(|a| (a, false)).into_iter().chain(of_refs.map(|a| (a, true)))
            {
                let (kept, now) = (ask(args, stands), raw(args));
                assert_eq!((kept.status.code(), kept.stdout), (now.status.code(), now.stdout), "{args:?}");
            }
            for (one, all) in [("main", "two"), ("two", "main"), ("main", "spare"), ("spare", "two")] {
                let now = raw(&["merge-base", "--is-ancestor", one, all]).status.success();
                assert_eq!(git.is_ancestor(one, all), now, "{one} under {all}");
            }
        }
    }
}
