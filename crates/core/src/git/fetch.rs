//! Fetches that write refs, one at a time for each ref. Two at once both read where a ref is, and git refuses
//! the one that writes second. In another process, or typed by a person, one is waited for by git itself, and
//! where it wrote first this one is asked again.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use anyhow::Result;

use super::{Arg, Git, args, not_a_rev};

type Turns = HashMap<(PathBuf, String), Arc<Mutex<()>>>;

static TURNS: LazyLock<Mutex<Turns>> = LazyLock::new(Default::default);

/// The turn of each ref these write, in one order, so that two never wait for each other.
fn turns(repo: &Path, refspecs: &[String]) -> Vec<Arc<Mutex<()>>> {
    let refs: BTreeSet<&str> = refspecs.iter().filter_map(|spec| Some(spec.split_once(':')?.1)).collect();
    let mut turns = TURNS.lock().unwrap_or_else(|e| e.into_inner());
    refs.into_iter().map(|r| turns.entry((repo.into(), r.into())).or_default().clone()).collect()
}

/// How long git waits for each lock on a ref that somebody else holds. By itself it waits a tenth of a second.
const PATIENCE_MS: &str = "2000";
const PATIENT: [(&str, &str); 2] =
    [("core.filesRefLockTimeout", PATIENCE_MS), ("reftable.lockTimeout", PATIENCE_MS)];
/// A host that sends nothing for half a minute is given up.
const GIVES_UP: [(&str, &str); 2] = [("http.lowSpeedLimit", "1"), ("http.lowSpeedTime", "30")];
const SSH_ASKS_NOBODY: &str =
    "-o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=10 -o ServerAliveCountMax=3";
const TRIES: usize = 3;

/// Somebody else wrote the ref between git's look at it and its own write.
fn overtaken(said: &str) -> bool {
    said.contains("cannot lock ref")
        && (said.contains("but expected") || said.contains("reference already exists"))
}

/// The remote has no branch of the name that was asked for. In git's words.
#[derive(Debug)]
pub struct NotThere(String);

impl std::fmt::Display for NotThere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotThere {}

/// One side names its objects with SHA-1 and the other with SHA-256: what git says to a fetch, to one over its
/// older protocol, and to a push.
pub(super) fn formats_differ(said: &str) -> bool {
    said.contains("mismatched algorithms")
        || said.contains("does not support this repository's object format")
        || said.contains("does not support this repository's hash algorithm")
}

/// The settings as git reads them from the environment, after those that are there: in its words they would be
/// in what a person reads when it fails.
fn settings(all: &[(&str, &str)]) -> Vec<(String, String)> {
    let there: usize = std::env::var("GIT_CONFIG_COUNT").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    let mut env = vec![("GIT_CONFIG_COUNT".to_string(), (there + all.len()).to_string())];
    for (nth, (key, value)) in (there..).zip(all) {
        env.push((format!("GIT_CONFIG_KEY_{nth}"), key.to_string()));
        env.push((format!("GIT_CONFIG_VALUE_{nth}"), value.to_string()));
    }
    env
}

impl Git {
    pub fn fetch_branch(&self, remote: &str, branch: &str) -> Result<()> {
        self.fetch_branches(remote, &[branch])
    }

    pub fn fetch_branches(&self, remote: &str, branches: &[&str]) -> Result<()> {
        let to_remote = |b: &&str| format!("+refs/heads/{b}:refs/remotes/{remote}/{b}");
        self.fetch(remote, branches.iter().map(to_remote).collect())
    }

    pub(super) fn fetch(&self, from: &str, refspecs: Vec<String>) -> Result<()> {
        self.fetch_with(&[], from, refspecs)
    }

    pub(super) fn fetch_with(&self, how: &[&'static str], from: &str, refspecs: Vec<String>) -> Result<()> {
        self.fetch_in(settings(&PATIENT), how, from, refspecs)
    }

    fn fetch_in(
        &self,
        env: Vec<(String, String)>,
        how: &[&'static str],
        from: &str,
        refspecs: Vec<String>,
    ) -> Result<()> {
        let turns = turns(&self.common_dir, &refspecs);
        let _mine: Vec<_> = turns.iter().map(|turn| turn.lock().unwrap_or_else(|e| e.into_inner())).collect();
        let mut words = args!["fetch", "--quiet", "--no-write-fetch-head"].to_vec();
        words.extend(how.iter().map(|word| Arg::from(*word)));
        words.push(not_a_rev(from));
        words.extend(refspecs.into_iter().map(not_a_rev));
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mut left = TRIES;
        let format = if self.is_store { self.object_format()? } else { String::new() };
        loop {
            left -= 1;
            match self.exec(&words, &env, None) {
                Err(e) if left > 0 && self.is_store && formats_differ(&e.to_string()) => {
                    self.begin_again_unlike(&format)?;
                }
                Err(e) if left > 0 && overtaken(&e.to_string()) => {
                    tracing::info!(target: "murdock::git", "somebody else moved a ref meanwhile; fetching again");
                }
                Err(e) if e.to_string().contains("couldn't find remote ref") => {
                    return Err(NotThere(format!("{e:#}")).into());
                }
                out => return out.map(drop),
            }
        }
    }

    /// What git said, after what to do where it is that this clone and the one asked have other formats.
    pub(super) fn explained(&self, said: String) -> String {
        if !formats_differ(&said) {
            return said;
        }
        // From the file: a git started here would come back to this where it fails.
        let config = std::fs::read_to_string(self.common_dir.join("config")).unwrap_or_default();
        let is_long = config.to_ascii_lowercase().contains("objectformat = sha256");
        let (here, there) = if is_long { ("SHA-256", "SHA-1") } else { ("SHA-1", "SHA-256") };
        format!(
            "The other repository names its commits with {there} and this clone with {here}, and git cannot mix \
             them. Clone it again; an empty one takes git 2.41 or later.\n{said}"
        )
    }

    /// Makes this store anew, empty and in the object format that is not `format`, unless another fetch did already.
    /// Git changes the format of no repository, and what the host has in the other one is under other names.
    fn begin_again_unlike(&self, format: &str) -> Result<()> {
        static ONE: Mutex<()> = Mutex::new(());
        let _mine = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if self.object_format()? != format {
            return Ok(());
        }
        let other = if format == "sha1" { "sha256" } else { "sha1" };
        tracing::info!(target: "murdock::git", "{} is made anew in {other}, as its origin is", self.root.display());
        let beside = self.root.join(format!("anew-{}", uuid::Uuid::new_v4().simple()));
        let made = || {
            let path = not_a_rev(beside.display().to_string());
            self.run(&args!["init", "--quiet", not_a_rev(format!("--object-format={other}")), path])?;
            let url = self.remote_url("origin")?;
            Git::open(&beside)?.run(&args!["remote", "add", "origin", not_a_rev(url)])?;
            std::fs::rename(&self.git_dir, beside.join("was"))?;
            anyhow::Ok(std::fs::rename(beside.join(".git"), &self.git_dir)?)
        };
        let made = made();
        let _ = std::fs::remove_dir_all(&beside);
        made
    }

    /// For a fetch that nobody waits for: it asks nobody anything, and ends where the host says nothing.
    fn unattended(&self) -> Vec<(String, String)> {
        let mut env = settings(&[PATIENT, GIVES_UP].concat());
        let theirs = std::env::var("GIT_SSH_COMMAND").ok();
        let ssh = theirs.or_else(|| self.run(&args!["config", "--get", "core.sshCommand"]).ok());
        let ssh = ssh.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "ssh".into());
        env.push(("GIT_SSH_COMMAND".into(), format!("{} {SSH_ASKS_NOBODY}", ssh.trim())));
        env.push(("GIT_TERMINAL_PROMPT".into(), "0".into()));
        env.push(("GCM_INTERACTIVE".into(), "never".into()));
        env
    }

    /// The files on the trunk of the repository at `url`, of which there is no clone here. One fetch of their names
    /// alone: no history and none of their text. Nobody asked for it, so git asks nobody for a password. `into` is a folder of this call's own, and is gone after it.
    pub fn trunk_files_of(url: &str, into: &Path) -> Result<Vec<String>> {
        let read = || {
            let git = Self::object_store(into, url)?;
            let how = ["--depth=1", "--filter=blob:none", "--no-tags"];
            git.fetch_in(git.unattended(), &how, "origin", vec!["+HEAD:refs/remotes/origin/trunk".into()])?;
            git.list_files(Some("refs/remotes/origin/trunk"))
        };
        let files = read();
        let _ = std::fs::remove_dir_all(into);
        files
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{sh, temp_repo};
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// A repository, and one beside it that is its origin and writes a line for each time it is asked.
    struct Pair {
        dir: tempfile::TempDir,
        origin: tempfile::TempDir,
        git: Git,
    }

    impl Pair {
        fn new() -> Self {
            let ((dir, git), (origin, _)) = (temp_repo(), temp_repo());
            sh(origin.path(), &["branch", "feat"]);
            let asked = origin.path().join("asked");
            let script = origin.path().join("upload-pack");
            std::fs::write(
                &script,
                format!("#!/bin/sh\necho >>'{}'\nexec git-upload-pack \"$@\"\n", asked.display()),
            )
            .unwrap();
            let pack = format!("sh '{}'", script.display());
            sh(dir.path(), &["config", "remote.origin.uploadpack", &pack]);
            sh(dir.path(), &["remote", "set-url", "origin", &origin.path().display().to_string()]);
            let it = Self { dir, origin, git };
            it.fetch().unwrap();
            it
        }

        /// A teammate's push of both branches.
        fn pushed(&self) {
            sh(self.origin.path(), &["commit", "-q", "--allow-empty", "-m", "theirs"]);
            sh(self.origin.path(), &["branch", "-f", "feat", "main"]);
        }

        fn fetch(&self) -> Result<()> {
            // Another handle each time, as two sessions of one repository have.
            Git::open(self.dir.path())?.fetch_branches("origin", &["feat", "main"])
        }

        fn asked(&self) -> usize {
            std::fs::read_to_string(self.origin.path().join("asked")).unwrap().lines().count()
        }

        fn has_all(&self) -> bool {
            let theirs = Git::open(self.origin.path()).unwrap().rev_parse("main").unwrap();
            ["feat", "main"].iter().all(|b| self.git.remote_tip("origin", b).as_deref() == Some(&theirs))
        }

        fn lock(&self) -> PathBuf {
            self.dir.path().join(".git/refs/remotes/origin/main.lock")
        }
    }

    #[test]
    fn two_at_once_both_end_well_and_ask_once_each() {
        let pair = Pair::new();
        for _ in 0..10 {
            pair.pushed();
            let before = pair.asked();
            std::thread::scope(|s| {
                let both = [0, 1].map(|_| crate::work::spawn_scoped(s, "git", || pair.fetch()));
                both.into_iter().for_each(|one| one.join().unwrap().unwrap());
            });
            assert!(pair.has_all());
            assert_eq!(pair.asked(), before + 2);
        }
    }

    #[test]
    fn one_that_is_slow_holds_up_no_other_branch() {
        let pair = Pair::new();
        pair.pushed();
        let slow = turns(&pair.git.common_dir, &["+refs/heads/feat:refs/remotes/origin/feat".into()]);
        let _out = slow[0].lock().unwrap();
        pair.git.fetch_branch("origin", "main").unwrap();
    }

    /// Theirs takes no turn with ours.
    #[test]
    fn one_beside_a_persons_own_ends_well() {
        let pair = Pair::new();
        let words = ["fetch", "-q", "origin", "+refs/heads/*:refs/remotes/origin/*"];
        for _ in 0..10 {
            pair.pushed();
            std::thread::scope(|s| {
                let theirs = crate::work::spawn_scoped(s, "git", || {
                    let _ = Command::new("git").arg("-C").arg(pair.dir.path()).args(words).output();
                });
                pair.fetch().unwrap();
                theirs.join().unwrap();
            });
            assert!(pair.has_all());
        }
    }

    #[test]
    fn a_lock_that_is_let_go_soon_is_waited_for_with_one_request() {
        let pair = Pair::new();
        pair.pushed();
        let before = pair.asked();
        std::fs::write(pair.lock(), "").unwrap();
        std::thread::scope(|s| {
            crate::work::spawn_scoped(s, "git", || {
                std::thread::sleep(Duration::from_millis(500));
                std::fs::remove_file(pair.lock()).unwrap();
            });
            pair.fetch().unwrap();
        });
        assert!(pair.has_all());
        assert_eq!(pair.asked(), before + 1);
    }

    #[test]
    fn a_lock_that_stays_is_told_and_left_and_so_is_a_host_that_is_away() {
        let pair = Pair::new();
        pair.pushed();
        std::fs::write(pair.lock(), "").unwrap();
        let before = pair.asked();
        let why = pair.fetch().unwrap_err().to_string();
        assert!(
            why.starts_with("git fetch --quiet --no-write-fetch-head origin ") && why.contains("main.lock"),
            "{why}"
        );
        assert!(pair.lock().exists(), "somebody's lock is theirs");
        assert_eq!(pair.asked(), before + 1);
        std::fs::remove_file(pair.lock()).unwrap();

        sh(pair.dir.path(), &["remote", "set-url", "origin", "/nowhere/at/all"]);
        let start = Instant::now();
        assert!(pair.fetch().is_err());
        assert!(start.elapsed() < Duration::from_secs(2), "told at once");
    }

    #[test]
    fn a_fetch_nobody_waits_for_asks_nobody() {
        let (dir, git) = temp_repo();
        let ssh = dir.path().join("ssh");
        std::fs::write(&ssh, "#!/bin/sh\nfor w; do echo \"$w\"; done >\"$0.asked\"\nexit 1\n").unwrap();
        sh(dir.path(), &["config", "core.sshCommand", &format!("sh '{}' -p 7", ssh.display())]);
        let refspecs = vec!["+HEAD:refs/remotes/origin/trunk".to_string()];
        git.fetch_in(git.unattended(), &[], "git@nowhere.invalid:a/b.git", refspecs).unwrap_err();
        let asked = std::fs::read_to_string(dir.path().join("ssh.asked")).unwrap();
        assert!(asked.starts_with("-p\n7\n-o\nBatchMode=yes\n"), "{asked}");
    }

    /// A window takes a change of the file for a fetch of somebody else's, and git writes it for one that fails too.
    #[test]
    fn ours_leaves_the_file_of_the_last_fetch_alone_and_a_persons_own_writes_it() {
        let pair = Pair::new();
        let file = pair.dir.path().join(".git/FETCH_HEAD");
        assert!(!file.exists(), "one of ours wrote it");
        let stamp = || super::super::repo_stamp(&pair.dir.path().join(".git"), &pair.git.common_dir);
        let before = stamp();
        pair.pushed();
        pair.fetch().unwrap();
        assert!(pair.has_all() && !file.exists());
        let ours = stamp();
        assert!(ours.remote_moved(&before), "what ours moved is seen by its refs");

        sh(pair.dir.path(), &["fetch", "-q", "origin"]);
        assert!(stamp().remote_moved(&ours), "a person's own is seen");
        let (theirs, said) = (stamp(), std::fs::read(&file).unwrap());
        sh(pair.dir.path(), &["remote", "set-url", "origin", "/nowhere/at/all"]);
        assert!(pair.fetch().is_err());
        assert!(!stamp().remote_moved(&theirs), "one that fails");
        assert_eq!(std::fs::read(&file).unwrap(), said);
    }

    /// `a` and `a/b` cannot both be there, however often it is asked.
    #[test]
    fn only_a_ref_that_moved_meanwhile_is_asked_for_again() {
        assert!(overtaken("error: cannot lock ref 'refs/remotes/origin/a': is at 1 but expected 2"));
        assert!(overtaken("error: cannot lock ref 'refs/remotes/origin/a': reference already exists"));
        assert!(!overtaken(
            "error: cannot lock ref 'refs/remotes/origin/a/b': 'refs/remotes/origin/a' exists"
        ));
        assert!(!overtaken("fatal: unable to access 'https://host/': Could not resolve host"));
    }
}
