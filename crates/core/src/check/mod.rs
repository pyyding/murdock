//! Run the analysers the repository already has, and report only what **this change** caused.
//!
//! Murdock does not analyse code. It runs the tool you already run (a linter, a type checker,
//! semgrep) and does the one thing none of them do: runs it on the **base** as well as the head
//! and subtracts. A repository with four thousand standing warnings answers "is this clean?" with
//! a wall nobody reads; it answers "what did this change break?" with a list, usually a short one.
//!
//! That subtraction is the whole product here. Everything else is parsing somebody's output.
//!
//! What comes back is **fact, not lead**: a type error is a type error, unlike a name match.
//! What it costs is a second checkout and a second run of the tool.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::git::Git;
use crate::review::{Diff, FileStatus};

mod parse;
pub use parse::Format;

/// One analyser, as the config names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checker {
    /// The shell command. `{files}` is replaced by the change's files that exist in the
    /// revision being checked — without it the tool runs over the whole repository, which is
    /// correct but usually far slower.
    pub command: String,
    #[serde(default)]
    pub format: Format,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Finding {
    pub path: String,
    pub line: u32,
    /// The rule's own name, as the tool prints it.
    pub rule: String,
    pub message: String,
    pub severity: String,
}

impl Finding {
    /// What makes two findings "the same one" across revisions. Deliberately **not** the line:
    /// a change shifts every line below it, and a warning that moved down four lines is the
    /// same warning. Two identical findings in one file are two entries, so a change that adds
    /// a third is still seen.
    fn identity(&self) -> (&str, &str, &str) {
        (self.path.as_str(), self.rule.as_str(), self.message.as_str())
    }
}

/// A finding the change introduced, with the hunk it lands in when it lands in one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Introduced {
    #[serde(flatten)]
    pub finding: Finding,
    /// The hunk id this sits in, when the line is one the change touched. Absent means the
    /// change caused it somewhere it did not edit — which is the interesting kind.
    pub hunk: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub checker: String,
    pub introduced: Vec<Introduced>,
    /// What it removed — worth a line, never a complaint.
    pub fixed: usize,
    pub base_total: usize,
    pub head_total: usize,
    pub base_ms: u128,
    pub head_ms: u128,
    /// Set when the tool failed on one side; the report is then not a subtraction and says so.
    pub failed: Option<String>,
}

/// Run `checker` against both sides of `diff` and report what the change introduced.
///
/// `base` and `head` are revisions. The base is checked in a temporary worktree this function
/// owns and removes; the user's own worktrees and dirty files are never touched.
pub fn run(
    git: &Git,
    name: &str,
    checker: &Checker,
    diff: &Diff,
    base: &str,
    head: Option<&str>,
) -> Result<Report> {
    let files: Vec<String> = diff.files.iter().map(|f| f.path.clone()).collect();
    let old_files: Vec<String> =
        diff.files.iter().map(|f| f.old_path.clone().unwrap_or_else(|| f.path.clone())).collect();

    let (head_findings, head_ms, head_err) = match head {
        // The working tree is the head: check it where it stands rather than copying it.
        None => at_path(git.root(), checker, &files)?,
        Some(rev) => in_worktree(git, rev, checker, &files)?,
    };
    let (mut base_findings, base_ms, base_err) = in_worktree(git, base, checker, &old_files)?;
    // Told under the name the file has now, a renamed file's findings meet their like.
    let renamed: BTreeMap<&str, &str> = (diff.files.iter())
        .filter(|f| f.status == FileStatus::Renamed)
        .filter_map(|f| Some((f.old_path.as_deref()?, f.path.as_str())))
        .collect();
    for f in &mut base_findings {
        if let Some(now) = renamed.get(f.path.as_str()) {
            f.path = now.to_string();
        }
    }

    let mut standing: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for f in &base_findings {
        let (p, r, m) = f.identity();
        *standing.entry((p.into(), r.into(), m.into())).or_default() += 1;
    }
    let mut introduced: Vec<Introduced> = Vec::new();
    for f in head_findings.iter() {
        let (p, r, m) = f.identity();
        let key = (p.to_string(), r.to_string(), m.to_string());
        match standing.get_mut(&key) {
            Some(n) if *n > 0 => *n -= 1,
            _ => introduced.push(Introduced { hunk: hunk_at(diff, &f.path, f.line), finding: f.clone() }),
        }
    }
    introduced.sort_by(|a, b| {
        (&a.finding.path, a.finding.line, &a.finding.rule).cmp(&(
            &b.finding.path,
            b.finding.line,
            &b.finding.rule,
        ))
    });
    let fixed = standing.values().sum();

    Ok(Report {
        checker: name.to_string(),
        introduced,
        fixed,
        base_total: base_findings.len(),
        head_total: head_findings.len(),
        base_ms,
        head_ms,
        failed: head_err.or(base_err),
    })
}

/// The hunk covering `line` of `path` on the new side, if the change touched it there.
fn hunk_at(diff: &Diff, path: &str, line: u32) -> Option<String> {
    let file = diff.files.iter().find(|f| f.path == path)?;
    file.hunks
        .iter()
        .find(|h| {
            let first = h.new_start;
            line >= first && line < first + h.new_count.max(1)
        })
        .map(|h| h.id.clone())
}

/// A temporary worktree at `rev`, the checker run inside it, and the worktree removed. App
/// owned throughout: `--detach` so no branch is claimed, and a name nobody else uses.
fn in_worktree(
    git: &Git,
    rev: &str,
    checker: &Checker,
    files: &[String],
) -> Result<(Vec<Finding>, u128, Option<String>)> {
    // Unique per call, not per process: the app runs several checkers, and two of them
    // checking the same revision must not share — or remove — one directory.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nth = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tree =
        git.detached(rev, &format!("check-{}-{nth}-{}", std::process::id(), rev_tag(rev)), "to check it")?;
    at_path(&tree.dir, checker, files)
}

fn rev_tag(rev: &str) -> String {
    rev.chars().filter(|c| c.is_ascii_alphanumeric()).take(12).collect()
}

/// Run the command in `dir` and parse what it prints. A tool that exits non-zero has usually
/// just found something — that is what a linter does — so the exit status is not an error by
/// itself; output that will not parse at all is, and so is a failure in which no line could be read.
fn at_path(dir: &Path, checker: &Checker, files: &[String]) -> Result<(Vec<Finding>, u128, Option<String>)> {
    let present: Vec<String> = files.iter().filter(|f| dir.join(f).exists()).cloned().collect();
    if checker.command.contains("{files}") && present.is_empty() {
        return Ok((Vec::new(), 0, None));
    }
    let command = checker.command.replace("{files}", &shell_join(&present));
    let started = std::time::Instant::now();
    let out = Command::new("sh")
        .arg("-c")
        .arg(&command)
        .current_dir(dir)
        .env("PATH", crate::login_path::path())
        .output()
        .with_context(|| format!("running check `{command}`"))?;
    let ms = started.elapsed().as_millis();
    let stdout = String::from_utf8_lossy(&out.stdout);
    tracing::debug!(target: "murdock::check", ms, "check in {}", dir.display());
    let failed = |why: String| {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let said = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
        Ok((Vec::new(), ms, Some(format!("{why}; the tool said: {}", crate::text::truncate(said, 200)))))
    };
    match checker.format.parse(&stdout) {
        Ok(found) if found.is_empty() && checker.format == Format::Lines && !out.status.success() => {
            failed(format!("it failed ({}) and printed no `path:line: message`", out.status))
        }
        Ok(found) => Ok((found, ms, None)),
        Err(e) => failed(e.to_string()),
    }
}

fn shell_join(files: &[String]) -> String {
    files.iter().map(|f| crate::text::shell_word(f)).collect::<Vec<_>>().join(" ")
}

/// The two revisions a target compares, as the checker needs them: a base to subtract and a
/// head, where `None` means the working tree as it stands.
pub fn sides(git: &Git, target: &str) -> Result<(String, Option<String>)> {
    let target = target.trim();
    match target {
        "staged" | "unstaged" | "uncommitted" => Ok((git.rev_parse("HEAD")?, None)),
        _ => {
            if let Some((base, head)) = target.split_once("...") {
                Ok((git.merge_base(base, head)?, Some(head.to_string())))
            } else if let Some((base, head)) = target.split_once("..") {
                Ok((base.to_string(), Some(head.to_string())))
            } else {
                Ok((format!("{target}^"), Some(target.to_string())))
            }
        }
    }
}
