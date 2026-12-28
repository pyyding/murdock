//! What a change touches, and what else in the repository writes those names down.
//!
//! Two questions, in that order. First: which declaration does each changed line sit in —
//! answered from the parse trees of both sides of every changed file, so a method that was
//! deleted is still named. Second: where else is that declaration's name written — answered
//! from the index, over the whole repository, and deliberately **outside** the change's own
//! files, because a diff already shows those and the caller nobody remembers is elsewhere.
//!
//! The second answer is a name match. It is not a compiler's answer: an overload, a shadowed
//! local and an unrelated class with the same method name all come back, and a call through
//! an interface whose implementation changed does not. Every count here is reported so a
//! reader can see which one they are looking at.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::index::{Index, Mention, Shown};
use super::lang::Lang;
use super::symbols::{self, Kind, Symbol};
use crate::git::Git;
use crate::review::{Diff, FileDiff, FileStatus, LineKind, Scope};

/// A name written in more files than this is not read: `get`, `id` and `value` would cost
/// hundreds of file reads for an answer nobody can use as it stands. The count and the command
/// that asks anyway are reported instead, so a common name is a deferred question and not a
/// blind spot.
const READ_BUDGET: usize = 60;
/// Places listed for one name before the rest become a count.
const PER_NAME: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Added,
    Removed,
    Edited,
}

impl Change {
    pub fn label(self) -> &'static str {
        match self {
            Change::Added => "added",
            Change::Removed => "removed",
            Change::Edited => "edited",
        }
    }
}

/// A declaration a changed line sits in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Touched {
    pub path: String,
    /// `BookService.reload`, the containers included.
    pub qualified: String,
    /// The last part on its own: the name the rest of the repository writes.
    pub name: String,
    pub kind: Kind,
    pub how: Change,
    /// 1-based line of the declaration on the side it exists.
    pub line: u32,
    /// The change touched the line the name is written on — the signature, in every language
    /// here. A caller of a declaration whose signature moved is worth more than a caller of one
    /// whose body changed, and this is the deterministic half of telling those apart.
    pub signature: bool,
    /// The hunks whose changed lines land in it.
    pub hunks: Vec<String>,
    /// Its changed lines that hold code, each on its side: (on the new side, 1-based number).
    #[serde(skip)]
    pub lines: Vec<(bool, u32)>,
}

/// One changed name and every place that writes it, the change's own hunks excepted.
///
/// A **lead**, not a caller list. These are the places that write the same word. Which of them
/// refer to the declaration that changed, and whether their assumptions still hold, is the
/// question they are handed over to answer — not one this module has answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lead {
    pub name: String,
    /// The changed declarations this name belongs to, `BookService.reload (removed)`.
    pub of: Vec<String>,
    pub sites: Vec<Mention>,
    /// Places past `PER_NAME` that were counted rather than listed.
    pub more: usize,
    /// Files writing this name, and files indexed: what rarity is computed from, and what says
    /// whether a hit is distinctive or a word everybody uses.
    pub frequency: (usize, usize),
    /// Set when the name was too common to read; the command that reads it anyway.
    pub expand: Option<String>,
}

/// What the answer does and does not cover. A review that reads the list without reading this
/// is reading a promise nobody made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Coverage {
    pub indexed_files: usize,
    pub parsed: usize,
    pub reused: usize,
    pub files_read: usize,
    pub index_ms: u128,
    /// Files the index holds empty because their parse ran past its budget: names in them are
    /// not found, which the answer has to say.
    pub skipped: usize,
    /// What the index describes: the worktree, named by the branch it is on.
    pub worktree: String,
    /// Set when the change is not what the worktree holds — a pull request on another branch.
    /// The mentions are then from a different revision than the diff.
    pub revision_gap: Option<String>,
    /// With a gap, the change's own files that read differently in the worktree than at the
    /// revision: empty means the code the walk starts from is the change's, as it was.
    pub revision_drift: Vec<String>,
    /// Files of the change nothing was read from, each with why.
    pub unread: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Impact {
    pub scope: Scope,
    pub touched: Vec<Touched>,
    pub leads: Vec<Lead>,
    pub coverage: Coverage,
}

/// The whole answer for one change: build or refresh the index, read both sides of every
/// changed file, and look the changed names up across the repository.
pub fn impact(git: &Git, diff: &Diff, rev: Option<&str>, index: &Index) -> Impact {
    let mut coverage = Coverage {
        indexed_files: index.files.len(),
        parsed: index.stats.parsed,
        reused: index.stats.reused,
        index_ms: index.stats.ms,
        skipped: index.stats.skipped,
        worktree: git.current_branch().unwrap_or_else(|_| "(detached)".into()),
        ..Coverage::default()
    };
    if let Some(rev) = rev {
        let head = git.rev_parse("HEAD").unwrap_or_default();
        if git.rev_parse(rev).unwrap_or_default() != head {
            coverage.revision_gap = Some(rev.to_string());
            // Code the index reads: a changelog moving on says nothing of the walk.
            let paths: Vec<&str> =
                diff.files.iter().map(|f| f.path.as_str()).filter(|p| index.files.contains_key(*p)).collect();
            coverage.revision_drift = git.changed_since(rev, &paths).unwrap_or_default();
        }
    }
    let mut touched: Vec<Touched> = Vec::new();
    for file in &diff.files {
        match touched_in(git, rev, file) {
            Ok(found) => touched.extend(found),
            Err(why) => coverage.unread.push((file.path.clone(), why)),
        }
    }
    let leads = leads_for(index, git.root(), &touched, &shown_by(diff), &mut coverage);
    Impact { scope: diff.scope.clone(), touched, leads, coverage }
}

/// The lines of each changed file the diff already puts in front of the reader. A mention
/// inside one of these is not evidence — it is the diff.
pub fn shown_by(diff: &Diff) -> Shown {
    let mut out = Shown::new();
    for file in &diff.files {
        let ranges: Vec<(u32, u32)> = file
            .hunks
            .iter()
            // `@@ -a,b +c,0 @@` shows the lines around c and adds none; one line is its extent.
            .map(|h| (h.new_start, h.new_start + h.new_count.max(1) - 1))
            .collect();
        for path in [Some(file.path.clone()), file.old_path.clone()].into_iter().flatten() {
            out.entry(path).or_default().extend(ranges.iter().copied());
        }
    }
    out
}

/// The declarations one changed file's hunks land in, on both of its sides.
fn touched_in(git: &Git, rev: Option<&str>, file: &FileDiff) -> Result<Vec<Touched>, String> {
    if file.binary {
        return Err("binary".into());
    }
    let Some(lang) = Lang::of_path_in(git.root(), &file.path) else {
        return Err("no grammar for this extension".into());
    };
    if !Lang::declares(lang) {
        return Err(format!("{} declares nothing this reads", lang.name()));
    }
    let new_text = match file.status {
        FileStatus::Deleted => String::new(),
        _ => git.show_file(rev, &file.path).map_err(|e| format!("unreadable: {e:#}"))?,
    };
    let new_lines: Vec<&str> = new_text.lines().collect();
    let old_text = file.old_side(&new_lines).join("\n");
    let new = symbols::parse(lang, &new_text).symbols;
    let old = symbols::parse(lang, &old_text).symbols;
    // A qualified name that exists on only one side is the declaration this change adds or
    // removes; one on both sides that a hunk lands in is edited.
    let new_names: BTreeSet<String> = (0..new.len()).map(|ix| symbols::qualified(&new, ix)).collect();
    let old_names: BTreeSet<String> = (0..old.len()).map(|ix| symbols::qualified(&old, ix)).collect();

    let mut hit: BTreeMap<(String, bool), Touched> = BTreeMap::new();
    for hunk in &file.hunks {
        for line in &hunk.lines {
            let (side, symbols_of, no) = match line.kind {
                LineKind::Added => (true, &new, line.new_no),
                LineKind::Removed => (false, &old, line.old_no),
                LineKind::Context => continue,
            };
            let Some(no) = no else { continue };
            let Some(ix) = symbols::at_line(symbols_of, no) else { continue };
            let sym = &symbols_of[ix];
            let qualified = symbols::qualified(symbols_of, ix);
            let how = match (new_names.contains(&qualified), old_names.contains(&qualified)) {
                (true, false) => Change::Added,
                (false, true) => Change::Removed,
                _ => Change::Edited,
            };
            let on_name = no == sym.line;
            let entry = hit.entry((qualified.clone(), side)).or_insert_with(|| Touched {
                path: file.path.clone(),
                name: sym.name.clone(),
                qualified,
                kind: sym.kind,
                how,
                line: sym.line,
                signature: false,
                hunks: Vec::new(),
                lines: Vec::new(),
            });
            entry.signature |= on_name;
            if !blank_or_comment(&line.text) {
                entry.lines.push((side, no));
            }
            if !entry.hunks.contains(&hunk.id) {
                entry.hunks.push(hunk.id.clone());
            }
        }
    }
    // An edited declaration is hit on both sides; keep one of it, the new side's, with the lines
    // of both.
    let mut out: Vec<Touched> = Vec::new();
    for ((qualified, side), mut item) in hit {
        if let Some(at) = out.iter().position(|t| t.qualified == qualified) {
            if !side {
                out[at].lines.extend(item.lines);
                continue;
            }
            item.lines.extend(out.remove(at).lines);
        }
        out.push(item);
    }
    out.sort_by(|a, b| (a.line, &a.qualified).cmp(&(b.line, &b.qualified)));
    Ok(out)
}

/// Whether a line holds no code: empty, or only a comment.
pub(crate) fn blank_or_comment(text: &str) -> bool {
    let t = text.trim();
    t.is_empty() || ["//", "/*", "*", "#"].iter().any(|c| t.starts_with(c)) && !t.starts_with("#[")
}

fn leads_for(
    index: &Index,
    root: &std::path::Path,
    touched: &[Touched],
    shown: &Shown,
    coverage: &mut Coverage,
) -> Vec<Lead> {
    // One lookup per distinct name, however many declarations carry it.
    let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in touched {
        if t.kind == Kind::Impl || t.name.len() < 2 {
            continue;
        }
        by_name.entry(t.name.clone()).or_default().push(format!("{} ({})", t.qualified, t.how.label()));
    }
    let mut frequency: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut wanted: Vec<String> = Vec::new();
    for name in by_name.keys() {
        let freq = index.frequency(name);
        frequency.insert(name.clone(), freq);
        if freq.0 > 0 && freq.0 <= READ_BUDGET {
            wanted.push(name.clone());
        }
    }
    let found = index.mentions_of(root, &wanted, shown);
    coverage.files_read = found.files_read;
    let mut out: Vec<Lead> = by_name
        .into_iter()
        .map(|(name, of)| {
            let mut sites = found.found.get(&name).cloned().unwrap_or_default();
            let more = sites.len().saturating_sub(PER_NAME);
            sites.truncate(PER_NAME);
            let freq = frequency.get(&name).copied().unwrap_or_default();
            let expand = (freq.0 > READ_BUDGET).then(|| format!("{} intel uses {name}", crate::brand::CLI));
            Lead { name, of, sites, more, frequency: freq, expand }
        })
        .filter(|l| !l.sites.is_empty() || l.expand.is_some())
        .collect();
    // Narrowest first: a name written in three places is a lead, one written in eighty is
    // background, and a reader who runs out of patience should run out of it at the bottom.
    out.sort_by_key(|l| (l.expand.is_some(), l.sites.len() + l.more, l.name.clone()));
    out
}

/// Where a declaration of `name` lives, straight out of the index — `murdock intel uses` prints
/// these above the mentions so a reader can tell the one from the many.
pub fn declarations<'a>(index: &'a Index, name: &str) -> Vec<(&'a str, &'a Symbol, String)> {
    let mut out = Vec::new();
    for (path, ix) in index.declared(name) {
        let Some((path, entry)) = index.files.get_key_value(&**path) else { continue };
        let ix = *ix as usize;
        out.push((path.as_str(), &entry.symbols[ix], symbols::qualified(&entry.symbols, ix)));
    }
    out.sort_by_key(|(path, sym, _)| (*path, sym.line));
    out
}
