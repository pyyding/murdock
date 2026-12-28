use std::collections::{BTreeMap, HashMap};

use anyhow::Result;

use super::read::{FILE_LINES, Reading};
use super::wire::*;
use super::{no, text};
use crate::fuzzy::{Field, Query, rank};
use crate::highlight;
use crate::intel::click::{Click, Patience, Pressed};
use crate::intel::exact::Says;
use crate::intel::index::{Index, Mention};
use crate::intel::peek::Declaration;
use crate::intel::symbols::Shape;
use crate::review::LineKind;
use crate::session::Session;

const FOUND: usize = 100;
const USES: usize = 60;
/// Declarations, or places where the word is all there is to go by.
const DECLARED: usize = crate::intel::peek::MAX;

fn head(r: &Reading) -> &str {
    r.head().unwrap_or("HEAD")
}

pub(super) fn tree(s: &Session, r: &Reading, dir: &str, find: Option<&str>) -> Result<TreeView> {
    let all = s.review_git()?.list_files(Some(head(r)))?;
    let changed: HashMap<&str, _> = r.diff.files.iter().map(|f| (f.path.as_str(), f)).collect();
    let row = |path: &str| {
        let f = changed.get(path);
        let lines = |k| f.map_or(0, |f| f.lines_of(k)) as u32;
        TreeRow {
            path: path.into(),
            name: path.rsplit('/').next().unwrap_or(path).into(),
            files: 0,
            changed: f.is_some(),
            added: lines(LineKind::Added),
            removed: lines(LineKind::Removed),
        }
    };
    let query = Query::new(find.unwrap_or_default());
    if !query.is_empty() {
        let hits = rank(&query, &all, FOUND + 1, |r, p| r.fit(&[Field::Path(p)]));
        let note = (hits.len() > FOUND).then(|| format!("The first {FOUND}. Type more to narrow it."));
        return Ok(TreeView { rows: hits.iter().take(FOUND).map(|(ix, _)| row(&all[*ix])).collect(), note });
    }
    let dir = dir.trim_matches('/');
    let under = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let mut folders: BTreeMap<&str, TreeRow> = BTreeMap::new();
    let mut files = Vec::new();
    for path in &all {
        let Some(rest) = path.strip_prefix(&under) else { continue };
        match rest.split_once('/') {
            None => files.push(row(path)),
            Some((name, _)) => {
                let f = folders.entry(name).or_insert_with(|| TreeRow {
                    path: format!("{under}{name}"),
                    name: name.into(),
                    files: 0,
                    changed: false,
                    added: 0,
                    removed: 0,
                });
                f.files += 1;
                f.changed |= changed.contains_key(path.as_str());
            }
        }
    }
    if folders.is_empty() && files.is_empty() {
        return Err(no(404, format!("there is no folder {dir} here")));
    }
    Ok(TreeView { rows: folders.into_values().chain(files).collect(), note: None })
}

pub(super) fn source(s: &Session, r: &Reading, path: &str) -> Result<FileView> {
    let git = s.review_git()?;
    let text = git
        .show_file(Some(head(r)), path)
        .map_err(|_| no(404, format!("there is no {path} at the change's head")))?;
    let mut out = FileView { path: path.into(), rev: r.rev.clone(), hunks: vec![], note: None };
    if text.contains('\0') || text.contains('\u{fffd}') {
        out.note = Some("This is not a text file.".into());
        return Ok(out);
    }
    let colors = highlight::Lang::of_path_in(git.root(), path)
        .map(|l| highlight::highlight(l, &text))
        .unwrap_or_default();
    let added: std::collections::HashSet<u32> = r
        .diff
        .files
        .iter()
        .filter(|f| f.path == path)
        .flat_map(|f| f.hunks.iter().flat_map(|h| &h.lines))
        .filter(|l| l.kind == LineKind::Added)
        .filter_map(|l| l.new_no)
        .collect();
    let total = text.lines().count();
    let lines: Vec<LineView> = text
        .lines()
        .take(FILE_LINES)
        .enumerate()
        .map(|(i, l)| {
            let n = i as u32 + 1;
            LineView {
                side: if added.contains(&n) { Side::Added } else { Side::Same },
                old: None,
                new: Some(n),
                runs: text::runs(l, colors.get(i), &[]),
                unpushed: false,
            }
        })
        .collect();
    out.note = match total {
        0 => Some("The file is empty.".into()),
        n if n > FILE_LINES => {
            Some(format!("The first {FILE_LINES} of {n} lines. The rest are on your computer."))
        }
        _ => None,
    };
    if !lines.is_empty() {
        out.hunks.push(HunkView { id: "whole".into(), context: String::new(), lines });
    }
    Ok(out)
}

pub(super) fn blame(
    s: &Session,
    r: &Reading,
    path: &str,
    new: Option<u32>,
    old: Option<u32>,
) -> Result<BlameView> {
    let git = s.review_git()?;
    let head = head(r);
    let (rev, path, line) = match (new, old) {
        (Some(n), _) => (head.to_string(), path.to_string(), n),
        (None, Some(n)) => {
            let rev = match r.destination() {
                Some(base) => git.merge_base(&git.newest(base), head)?,
                None => format!("{head}^"),
            };
            let was = r.diff.files.iter().find(|f| f.path == path).and_then(|f| f.old_path.clone());
            (rev, was.unwrap_or_else(|| path.to_string()), n)
        }
        _ => return Err(no(400, "which line? line or old")),
    };
    let c = git
        .blame_line(&rev, &path, line)
        .map_err(|e| no(404, format!("git does not say who wrote that line: {e:#}")))?;
    Ok(BlameView {
        sha: c.short().to_string(),
        subject: c.message.subject.clone(),
        body: c.message.body.clone(),
        author: c.author,
        date: c.date,
    })
}

/// The yes to the languages' own tools is given at the computer, whose files they read.
fn of_the_tool(says: &Says) -> String {
    match says {
        Says::Asks { title, .. } => {
            format!("{title}’s own tool can say more. It needs a yes on the computer, on this name there.")
        }
        Says::Fetching { title, .. } | Says::Missing { title, .. } => {
            format!("{title}’s own tool is not on the computer yet.")
        }
        Says::Lacks { why, .. } => format!("{why}, so names are looked up without its own tool."),
        Says::Reading { title } => {
            format!("{title}’s own tool is still reading the project. Ask again in a moment.")
        }
        Says::Silent { title, how } => format!("{title}’s own tool on the computer {how}."),
    }
}

fn as_a_line(d: &Declaration) -> Mention {
    let text = d.text.get(d.line.saturating_sub(d.start) as usize).map_or("", |line| line.trim());
    Mention {
        path: d.path.clone(),
        line: d.line,
        symbol: None,
        text: text.to_string(),
        shape: Shape::Text,
        in_changed_file: false,
    }
}

pub(super) fn peek(s: &Session, r: &Reading, name: &str, from: &str, line: Option<u32>) -> Result<PeekView> {
    let git = s.git_for(&r.branch).or_else(|_| s.git().cloned())?;
    let mut pressed = Pressed { rev: Some(head(r).to_string()), ..Pressed::named(name, Some(from)) };
    if let Some(line) = line {
        pressed = pressed.at(&git, line, None);
    }
    let mut click = Click::new(git.clone(), pressed, Patience::ONCE);
    let (index, unread) = Index::for_name(&git, None, name, Some(from), &Default::default())?;
    let found = click.whole(&index);
    let mut uses = click.uses(&index, &found);
    if index.waiting > 0 {
        // The answer stands without the rest, which the next name asked for finds read.
        crate::work::spawn("index", move || {
            if let Err(e) = unread.finish(index) {
                tracing::warn!(target: "murdock::intel", "the code index was not finished: {e:#}");
            }
        });
    }
    uses.sort_by(|a, b| (a.path != from, &a.path, a.line).cmp(&(b.path != from, &b.path, b.line)));
    let mut cut = (uses.len() > USES).then(|| format!("The first {USES} of {} uses.", uses.len()));
    if found.places.is_some() {
        // The likeliest are read in full and the others are a line each, in their order.
        uses = found.found.iter().skip(DECLARED).map(as_a_line).collect();
        cut = (found.more > 0).then(|| format!("{} more are not listed.", found.more));
    }
    let tool = found.tool.as_ref().map(of_the_tool);
    let notes = found.nothing.iter().cloned().chain(found.by_word()).chain(tool).chain(cut);
    let notes: Vec<String> = notes.collect();
    let note = (!notes.is_empty()).then(|| notes.join(" "));
    let declared = found.found.iter().take(DECLARED).map(|d| {
        let colors = d.lang.map(|lang| highlight::highlight(lang, &d.text.join("\n"))).unwrap_or_default();
        let lines = d.text.iter().enumerate().map(|(i, l)| LineView {
            side: Side::Same,
            old: None,
            new: Some(d.start + i as u32),
            runs: text::runs(l, colors.get(i), &[]),
            unpushed: false,
        });
        DeclaredRow {
            name: d.qualified.clone(),
            place: d.place(),
            why: d.why.label().into(),
            path: d.library.is_none().then(|| d.path.clone()),
            line: d.line,
            lines: lines.collect(),
        }
    });
    let uses = uses.iter().take(USES).map(|m| UseRow {
        path: m.path.clone(),
        line: m.line,
        within: m.symbol.clone(),
        text: m.text.clone(),
    });
    Ok(PeekView { declared: declared.collect(), uses: uses.collect(), note })
}
