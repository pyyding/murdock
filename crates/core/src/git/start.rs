//! Which git runs, and the `PATH` it hands to its hooks, filters, `gpg` and credential helpers. Every git of this app
//! is started here.
//!
//! A command typed into a terminal gets what the terminal has, and nothing here touches it. An app opened from the
//! Dock has the `PATH` of no terminal, so it takes that of the login shell (`login_path`). Until the shell has
//! answered, reading goes on with what is known, and a git that may start a program of the person's waits for it.

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{look, moved};
use crate::intel::exact::said;
use crate::login_path;

/// Where a git runs.
#[derive(Clone, Copy)]
pub enum At<'a> {
    Nowhere,
    Folder(&'a Path),
    /// An admin folder without its checkout.
    GitDir(&'a Path),
}

/// A git that is about to be started.
pub fn git<A: AsRef<OsStr>>(at: At, args: &[A]) -> Command {
    let mut cmd = program(|| {
        let args: Vec<_> = args.iter().map(|a| a.as_ref().to_string_lossy()).collect();
        goes_on(&args.iter().map(AsRef::as_ref).collect::<Vec<_>>())
    });
    match at {
        At::Nowhere => &mut cmd,
        At::Folder(root) => cmd.arg("-C").arg(root),
        At::GitDir(dir) => cmd.arg("--git-dir").arg(dir),
    };
    cmd.args(args);
    cmd
}

fn program(goes_on: impl FnOnce() -> bool) -> Command {
    if !login_path::is_asked() {
        return Command::new("git");
    }
    let path = if login_path::has_answered() || goes_on() { login_path::known() } else { login_path::path() };
    // By its whole path: std looks a bare name up in a slower way once the child has a `PATH` of its own.
    let mut cmd = Command::new(found(&path));
    cmd.env("PATH", path);
    cmd
}

/// Whether a git of these words neither talks to a host nor runs a hook, signs or checks files out. One not named here
/// is taken to.
fn goes_on(args: &[&str]) -> bool {
    match moved::after_settings(args) {
        ["ls-remote", ..] | ["cat-file", "--filters", ..] => false,
        ["blame" | "check-ref-format" | "grep" | "hash-object" | "init" | "mktree", ..] => true,
        ["config", "--global", _] | ["remote"] | ["remote", "-v"] | ["symbolic-ref", "-q", ..] => true,
        args => look::reads(args),
    }
}

struct Found {
    path: OsString,
    git: PathBuf,
    /// Only Apple's stand-in was there: looked again then, as the tools may have been installed.
    until: Option<Instant>,
}

/// The git of `path`, looked up once and again when that one is gone.
fn found(path: &OsStr) -> PathBuf {
    static FOUND: Mutex<Option<Found>> = Mutex::new(None);
    let mut last = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(last) = last.as_ref()
        && last.path == path
        && last.until.is_none_or(|until| Instant::now() < until)
        && last.git.is_file()
    {
        return last.git.clone();
    }
    // The system says by itself that there is none.
    let Some(git) =
        std::env::split_paths(path).filter(|d| d.is_absolute()).map(|d| d.join("git")).find(|git| runs(git))
    else {
        return "git".into();
    };
    let (git, until) = match APPLE.filter(|apple| apple.is(&git)).map(|apple| apple.real()) {
        Some(None) => (git, Some(Instant::now() + Duration::from_secs(30))),
        Some(Some(real)) => (real, None),
        None => (git, None),
    };
    tracing::info!(target: "murdock::git", "git is {}", git.display());
    *last = Some(Found { path: path.into(), git: git.clone(), until });
    git
}

fn runs(program: &Path) -> bool {
    program.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// macOS has a program at `/usr/bin/git` that looks up the real one at each start, which takes longer than most
/// questions to git. Where no tools are installed it opens a window that offers them.
struct Apple<'a> {
    stand_in: &'a str,
    /// Says where the tools are, by `DEVELOPER_DIR` too, and never opens that window, as `xcrun` does.
    select: &'a str,
}

const APPLE: Option<Apple> = match cfg!(target_os = "macos") {
    true => Some(Apple { stand_in: "/usr/bin/git", select: "/usr/bin/xcode-select" }),
    false => None,
};

impl Apple<'_> {
    fn is(&self, git: &Path) -> bool {
        git.canonicalize().is_ok_and(|git| git == Path::new(self.stand_in))
    }

    fn real(&self) -> Option<PathBuf> {
        let mut ask = Command::new(self.select);
        ask.arg("--print-path");
        let (_, tools) = said(ask, Duration::from_secs(2), None).filter(|(went_well, _)| *went_well)?;
        let tools = Path::new(tools.trim_end());
        // `DEVELOPER_DIR` may name the app itself.
        let inside = [tools.join("usr/bin/git"), tools.join("Contents/Developer/usr/bin/git")];
        inside.into_iter().find(|git| git.is_absolute() && runs(git))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifact_files::setup::program::write_program;

    #[test]
    fn what_may_start_a_program_of_theirs_waits() {
        for line in [
            "push --porcelain origin a:b",
            "fetch --quiet origin",
            "ls-remote --heads origin",
            "cat-file --filters a:b",
            "clone",
            "-c rebase.updateRefs=false rebase --quiet --onto a -- b c",
            "commit --quiet -m x",
            "merge --ff-only x",
            "checkout --quiet x --",
            "worktree add x",
            "read-tree -m -u a b",
            "update-ref --stdin",
            "remote set-head origin --auto",
            "some-day",
        ] {
            assert!(!goes_on(&line.split(' ').collect::<Vec<_>>()), "{line}");
        }
        for line in [
            "status --porcelain=v2",
            "log -1",
            "config --global user.email",
            "grep -n x",
            "remote get-url origin",
            "symbolic-ref -q HEAD",
            "rev-parse --show-toplevel",
            "worktree list",
        ] {
            assert!(goes_on(&line.split(' ').collect::<Vec<_>>()), "{line}");
        }
    }

    #[test]
    fn the_stand_in_gives_way_to_the_git_of_the_tools() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let at = |name: &str| root.join(name).to_string_lossy().into_owned();
        let (stand_in, select) = (at("usr-bin-git"), at("xcode-select"));
        let apple = Apple { stand_in: &stand_in, select: &select };
        write_program(Path::new(&stand_in), "#!/bin/sh\n");
        let real = |tools: &str, ends: u8| {
            write_program(Path::new(&select), &format!("#!/bin/sh\necho '{tools}'\nexit {ends}\n"));
            apple.real()
        };
        assert!(apple.is(Path::new(&stand_in)) && !apple.is(Path::new(&select)));
        for (tools, inside) in [("CommandLineTools", "usr/bin"), ("Xcode.app", "Contents/Developer/usr/bin")]
        {
            let folder = root.join(tools).join(inside);
            assert_eq!(real(&at(tools), 0), None, "its tools are gone");
            std::fs::create_dir_all(&folder).unwrap();
            write_program(&folder.join("git"), "#!/bin/sh\n");
            assert_eq!(real(&at(tools), 0), Some(folder.join("git")));
        }
        assert_eq!(real("error: no developer tools were found", 2), None);
    }

    #[test]
    fn a_git_that_went_away_is_looked_up_again() {
        let dir = tempfile::tempdir().unwrap();
        let folders = ["first", "second"].map(|name| dir.path().join(name));
        for folder in &folders {
            std::fs::create_dir(folder).unwrap();
            write_program(&folder.join("git"), "#!/bin/sh\n");
        }
        let path = std::env::join_paths(&folders).unwrap();
        assert_eq!(found(&path), folders[0].join("git"));
        std::fs::remove_file(folders[0].join("git")).unwrap();
        assert_eq!(found(&path), folders[1].join("git"));
        std::fs::remove_file(folders[1].join("git")).unwrap();
        assert_eq!(found(&path), Path::new("git"), "the system says that there is none");
    }
}
