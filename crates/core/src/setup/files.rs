use std::path::{Path, PathBuf};

use anyhow::Result;

use super::plan::{Refused, refuse};
use crate::config::{self, home_short};
use crate::git::Git;

const NAMES: [&str; 6] = [
    "AGENTS.md",
    "AGENTS.override.md",
    "CLAUDE.md",
    "CLAUDE.local.md",
    "GEMINI.md",
    "copilot-instructions.md",
];

const SHOWN: usize = 12;

pub fn claude_home() -> Option<PathBuf> {
    said("CLAUDE_CONFIG_DIR").or_else(|| Some(crate::brand::home()?.join(".claude")))
}

pub fn codex_home() -> Option<PathBuf> {
    said("CODEX_HOME").or_else(|| Some(crate::brand::home()?.join(".codex")))
}

fn said(variable: &str) -> Option<PathBuf> {
    let dir = std::env::var_os(variable).map(PathBuf::from).filter(|d| d.is_absolute())?;
    let home = crate::brand::home()?;
    (crate::brand::whose() != crate::brand::Whose::Given || dir.starts_with(&home)).then_some(dir)
}

pub fn personal(agent: &str) -> Option<PathBuf> {
    match agent {
        "claude" => Some(claude_home()?.join("rules").join(format!("{}.md", crate::brand::ID))),
        "codex" => {
            let home = codex_home()?;
            let over = home.join("AGENTS.override.md");
            let used = std::fs::read_to_string(&over).is_ok_and(|t| !t.trim().is_empty());
            Some(if used { over } else { home.join("AGENTS.md") })
        }
        _ => None,
    }
}

pub fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

pub fn imports(text: &str) -> (Vec<&str>, bool) {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let taken: Vec<&str> =
        lines.iter().filter_map(|l| l.strip_prefix('@')).filter(|p| !p.contains(' ')).collect();
    let only = !taken.is_empty() && taken.len() == lines.len();
    (taken, only)
}

pub(super) struct InRepo {
    pub git: Git,
    pub inside: String,
}

pub(super) fn in_repo(path: &Path) -> Option<InRepo> {
    let path = real(path);
    let git = Git::open(path.parent()?).ok()?;
    let inside = path.strip_prefix(real(git.root())).ok()?.to_string_lossy().into_owned();
    git.tracked_paths().ok()?.contains(&inside).then_some(InRepo { git, inside })
}

pub(super) fn found(file: &str) -> Result<PathBuf> {
    let root = std::env::current_dir().ok().and_then(|d| Git::open(&d).ok()).map(|g| g.root().join(file));
    match [Some(absolute(file)), root].into_iter().flatten().find(|p| p.is_file()) {
        Some(path) => Ok(path),
        None => refuse!("there is no file {file}"),
    }
}

pub(super) fn absolute(file: &str) -> PathBuf {
    let path = config::expand_home(Path::new(file));
    std::path::absolute(&path).unwrap_or(path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub shown: String,
    pub notes: Vec<String>,
}

fn about(path: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let n = text.lines().count();
    let mut notes = vec![match n {
        0 => "empty".to_string(),
        _ => format!("{n} line{}", crate::text::plural(n)),
    }];
    if path.is_symlink() {
        notes.push(format!("a link to {}", home_short(&real(path))));
    }
    let (taken, only) = imports(&text);
    if !taken.is_empty() {
        notes.push(format!("{} {}", if only { "only takes in" } else { "takes in" }, taken.join(", ")));
    }
    Some(notes)
}

pub fn of_repository(git: &Git) -> (Vec<Found>, usize) {
    let root = git.root();
    let tracked = git.tracked_paths().unwrap_or_default();
    let named = |p: &String| {
        let name = p.rsplit('/').next().unwrap_or(p);
        NAMES.contains(&name) || (p.contains(".claude/rules/") && p.ends_with(".md"))
    };
    let mut paths: Vec<String> = git.list_files(None).unwrap_or_default().into_iter().filter(named).collect();
    for name in NAMES.iter().map(|n| n.to_string()).chain(NAMES.iter().map(|n| format!(".claude/{n}"))) {
        if !paths.contains(&name) && root.join(&name).is_file() {
            paths.push(name);
        }
    }
    paths.sort_by_key(|p| (p.matches('/').count(), p.clone()));
    let here = |p: &str, name: &str| {
        let dir = p.rsplit_once('/').map_or("", |(d, _)| d);
        root.join(dir).join(name).is_file()
    };
    let all: Vec<Found> = paths
        .iter()
        .filter_map(|p| {
            let mut notes = about(&root.join(p))?;
            notes.insert(0, if tracked.contains(p) { "in git" } else { "not in git" }.into());
            match p.rsplit('/').next().unwrap_or(p) {
                "AGENTS.override.md" if here(p, "AGENTS.md") => {
                    notes.push("Codex reads this INSTEAD of the AGENTS.md beside it".into())
                }
                "CLAUDE.local.md" if here(p, "AGENTS.md") && !here(p, "CLAUDE.md") => {
                    notes.push("with it, Claude Code does not read the AGENTS.md beside it".into())
                }
                _ => {}
            }
            if let Some((dir, _)) = p.rsplit_once('/').filter(|(d, _)| !d.starts_with('.')) {
                notes.push(format!("for {dir}/"));
            }
            Some(Found { path: root.join(p), shown: p.clone(), notes })
        })
        .collect();
    let more = all.len().saturating_sub(SHOWN);
    (all.into_iter().take(SHOWN).collect(), more)
}

pub fn of_person() -> Vec<Found> {
    let mut paths = Vec::new();
    if let Some(home) = crate::brand::home() {
        paths.extend(["AGENTS.md", "CLAUDE.md"].map(|n| home.join(n)));
    }
    if let Some(claude) = claude_home() {
        paths.push(claude.join("CLAUDE.md"));
        let mut rules: Vec<PathBuf> = std::fs::read_dir(claude.join("rules"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
            .collect();
        rules.sort();
        paths.extend(rules);
    }
    if let Some(codex) = codex_home() {
        paths.extend(["AGENTS.override.md", "AGENTS.md"].map(|n| codex.join(n)));
    }
    paths
        .into_iter()
        .filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            if super::lines::has(&text) && super::lines::take(&text).is_ok_and(|t| t.trim().is_empty()) {
                return None;
            }
            let mut notes = about(&path)?;
            notes.insert(0, "yours, for every repository".into());
            Some(Found { shown: home_short(&path), path, notes })
        })
        .collect()
}

pub fn of_team(git: &Git) -> Vec<PathBuf> {
    let root = real(git.root());
    let listed = git.list_files(None).unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for name in ["AGENTS.md", "CLAUDE.md", ".claude/CLAUDE.md"] {
        if !listed.iter().any(|p| p == name) {
            continue;
        }
        let path = real(&root.join(name));
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let dir = path.parent().unwrap_or(&root).to_path_buf();
        let covered = imports(&text).0.iter().any(|i| out.contains(&real(&dir.join(i))));
        if path.starts_with(&root) && !covered && !out.contains(&path) {
            out.push(path);
        }
    }
    if out.is_empty() {
        out.push(root.join("AGENTS.md"));
    }
    out
}
