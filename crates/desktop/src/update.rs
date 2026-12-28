use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::{Context as _, Result, bail};
use murdock_core::brand;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
}

pub fn source() -> Option<(PathBuf, String)> {
    static SOURCE: std::sync::OnceLock<Option<(PathBuf, String)>> = std::sync::OnceLock::new();
    SOURCE.get_or_init(find_source).clone()
}

fn find_source() -> Option<(PathBuf, String)> {
    if crate::instance::name().is_some() || murdock_core::update::built::RELEASE {
        return None;
    }
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?.to_path_buf();
    if !checkout.join(".git").is_dir() || !checkout.join("scripts/update.sh").is_file() {
        return None;
    }
    let built = crate::BUILD.commit;
    (!built.is_empty()).then(|| (checkout, built.into()))
}

fn git(checkout: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(checkout)
        .env("PATH", murdock_core::login_path::path())
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    cmd
}

pub fn behind(checkout: &Path, built: &str) -> Result<Vec<Commit>> {
    let fetch = murdock_core::trace::timed("update: fetch origin main", || {
        git(checkout).args(["fetch", "--quiet", "origin", "main"]).output()
    })
    .context("git fetch")?;
    if !fetch.status.success() {
        bail!("git fetch origin main: {}", String::from_utf8_lossy(&fetch.stderr).trim());
    }
    let log = git(checkout)
        .args(["log", "--format=%h%x00%s", &format!("{built}..origin/main")])
        .output()
        .context("git log")?;
    if !log.status.success() {
        bail!("git log {built}..origin/main: {}", String::from_utf8_lossy(&log.stderr).trim());
    }
    Ok(parse_log(&String::from_utf8_lossy(&log.stdout)))
}

pub fn head(checkout: &Path) -> Option<String> {
    let out = git(checkout).args(["rev-parse", "--short", "HEAD"]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn parse_log(out: &str) -> Vec<Commit> {
    out.lines()
        .filter_map(|line| {
            let (sha, subject) = line.split_once('\0')?;
            Some(Commit { sha: sha.into(), subject: subject.into() })
        })
        .collect()
}

pub fn log_file() -> Option<PathBuf> {
    Some(crate::logging::log_path()?.with_file_name(format!("{}-update.log", brand::ID)))
}

pub fn start(checkout: &Path) -> Result<Child> {
    script(checkout, "scripts/update.sh", &["--no-restart"], false)
}

pub fn restart(checkout: &Path) -> Result<Child> {
    script(checkout, "scripts/restart.sh", &[], true)
}

fn script(checkout: &Path, path: &str, args: &[&str], append: bool) -> Result<Child> {
    let log = log_file().context("no log directory")?;
    let out = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(&log)
        .with_context(|| format!("open {}", log.display()))?;
    let mut cmd = Command::new("sh");
    cmd.arg(checkout.join(path))
        .args(args)
        .current_dir(checkout)
        .env("PATH", murdock_core::login_path::path())
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd.spawn().with_context(|| format!("start {path}"))
}

pub fn tail(lines: usize) -> Vec<String> {
    let text = log_file().and_then(|p| murdock_core::trace::read_to_string(p).ok()).unwrap_or_default();
    last_lines(&text, lines)
}

fn last_lines(text: &str, n: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].iter().map(|l| l.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_reads_as_commits() {
        let commits = parse_log("72e4ffd\0Merged in fix/x (pull request #157)\n3eeb891\0Merged in feat/y\n");
        assert_eq!(commits.len(), 2);
        assert_eq!(
            commits[0],
            Commit { sha: "72e4ffd".into(), subject: "Merged in fix/x (pull request #157)".into() }
        );
    }

    #[test]
    fn the_tail_skips_blank_lines() {
        assert_eq!(last_lines("a\n\nb\nc\n\n", 2), vec!["b", "c"]);
        assert_eq!(last_lines("", 3), Vec::<String>::new());
    }
}
