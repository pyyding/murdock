use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::intel::exact::said;

static ASK: AtomicBool = AtomicBool::new(false);
static SHELL: OnceLock<Option<OsString>> = OnceLock::new();

const TIMEOUT: Duration = Duration::from_secs(5);
const MARK: &str = concat!("__", crate::env_var!("PATH__"));

// An app started from Finder or the Dock gets launchd's PATH: /usr/bin:/bin:/usr/sbin:/sbin.
pub fn ask_login_shell() {
    ASK.store(true, Ordering::Relaxed);
    crate::work::spawn("login_path", path);
}

pub fn path() -> OsString {
    let shell = if ASK.load(Ordering::Relaxed) { SHELL.get_or_init(query).as_ref() } else { None };
    merge(shell)
}

pub fn known() -> OsString {
    merge(SHELL.get().and_then(Option::as_ref))
}

/// Whether this is an app that takes the `PATH` of the login shell. A command keeps the one it was given.
pub fn is_asked() -> bool {
    ASK.load(Ordering::Relaxed)
}

/// Or it was given up on.
pub fn has_answered() -> bool {
    SHELL.get().is_some()
}

/// Whether what is `known` is all there is: an app that was started from the Dock misses folders until the shell answered.
pub fn is_sure() -> bool {
    !ASK.load(Ordering::Relaxed) || matches!(SHELL.get(), Some(Some(_)))
}

const COMMON: [&str; 4] = ["~/.local/bin", "~/.cargo/bin", "/opt/homebrew/bin", "/usr/local/bin"];

fn merge(shell: Option<&OsString>) -> OsString {
    let inherited = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    let home = crate::brand::home();
    let common = COMMON.iter().filter_map(|dir| match dir.strip_prefix("~/") {
        Some(rest) => home.as_ref().map(|h| h.join(rest)),
        None => Some(PathBuf::from(dir)),
    });
    let mut dirs: Vec<PathBuf> = Vec::new();
    let shell = shell.map(std::env::split_paths).into_iter().flatten();
    for dir in shell.chain(std::env::split_paths(&inherited)).chain(common) {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).unwrap_or(inherited)
}

fn query() -> Option<OsString> {
    ask(&std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into()))
}

fn ask(shell: &OsStr) -> Option<OsString> {
    let started = Instant::now();
    // zsh reads .zshrc, where installers put ~/.local/bin and nvm, only when it is interactive.
    let mut cmd = Command::new(shell);
    cmd.args(["-l", "-i", "-c", &format!("printf '{MARK}%s{MARK}' \"$PATH\"")]);
    let Some((_, out)) = said(cmd, TIMEOUT, Some(MARK)) else {
        tracing::warn!(target: "murdock", ?shell, "the login shell did not start, or did not say its PATH in {TIMEOUT:?}");
        return None;
    };
    let found = between_marks(&out);
    tracing::info!(target: "murdock::timing", ?shell, found = found.is_some(), ms = started.elapsed().as_millis() as u64, "login shell PATH");
    found.map(OsString::from)
}

fn between_marks(out: &str) -> Option<&str> {
    let (_, rest) = out.split_once(MARK)?;
    let (path, _) = rest.split_once(MARK)?;
    (!path.is_empty()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifact_files::setup::program;

    #[test]
    fn the_path_is_read_past_rc_file_noise() {
        let out = format!("=== .zshrc loaded ===\n{MARK}/a/bin:/usr/bin{MARK}");
        assert_eq!(between_marks(&out), Some("/a/bin:/usr/bin"));
        assert_eq!(between_marks("no marks"), None);
        assert_eq!(between_marks(&format!("{MARK}{MARK}")), None);
    }

    #[test]
    fn a_shell_that_greets_at_length_and_leaves_a_program_running_still_answers() {
        let dir = tempfile::tempdir().unwrap();
        let shell = dir.path().join("shell");
        // A pipe holds 64 KB, and what is left running holds on to it.
        let text = "#!/bin/sh\nhead -c 200000 /dev/zero | tr '\\0' x\nsleep 8 &\nPATH=/of/theirs:$PATH\neval \"$4\"\n";
        program::write_program(&shell, text);
        let began = Instant::now();
        let path = ask(shell.as_os_str()).expect("it said its PATH");
        assert_eq!(std::env::split_paths(&path).next(), Some("/of/theirs".into()));
        assert!(began.elapsed() < Duration::from_secs(4), "{:?}", began.elapsed());
    }

    #[test]
    fn the_shell_path_comes_first_and_nothing_twice() {
        let merged = merge(Some(&"/shell/bin:/usr/bin".into()));
        let dirs: Vec<_> = std::env::split_paths(&merged).collect();
        assert_eq!(dirs[0], PathBuf::from("/shell/bin"));
        assert!(dirs.contains(&PathBuf::from("/opt/homebrew/bin")));
        for dir in &dirs {
            assert_eq!(dirs.iter().filter(|d| *d == dir).count(), 1, "{dir:?} twice");
        }
    }
}
