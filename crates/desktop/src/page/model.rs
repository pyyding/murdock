use super::{
    layout::{PROSE_W, is_wide},
    tree::{repo_tree, row_of_file, tree},
};
use crate::{
    change::{CODE_INSET, Change, DiffRow},
    inline::{self, Prose},
    long_line::{NOTE_COLUMNS, columns},
    when,
};
use gpui::{Pixels, Point, SharedString, UniformListScrollHandle, px};
use murdock_core::review::{FileStatus, LineKind};
use std::{cell::Cell, collections::HashSet, rc::Rc, sync::Arc};

pub enum PageItem {
    Head,
    Ide(usize),
}

pub struct FileBlock {
    pub path: SharedString,
    pub name: SharedString,
    pub rows: Vec<usize>,
    pub added: usize,
    pub removed: usize,
    pub widest: usize,
    pub note: Option<SharedString>,
    pub status: FileStatus,
    pub unpushed: bool,
    pub outside: bool,
}

pub struct FileRow {
    pub depth: usize,
    pub label: SharedString,
    pub path: SharedString,
    pub file: Option<usize>,
    pub leaf: bool,
    /// Told from the file next to it by how its name ends.
    pub tail: bool,
    pub shut: bool,
    pub span: usize,
    /// Its place among those in the same folder, from 1, and how many they are.
    pub among: (usize, usize),
    pub added: usize,
    pub removed: usize,
}

pub struct Section {
    pub files: Vec<FileBlock>,
    pub tree: Arc<Vec<FileRow>>,
}

pub struct PageModel {
    pub title: Prose,
    pub eyebrow: SharedString,
    pub sections: Vec<Section>,
    pub items: Vec<PageItem>,
    pub body: Vec<crate::markdown::Block>,
}

#[derive(Debug, Clone, Default)]
pub struct StepPane {
    pub open: Vec<usize>,
    pub active: Option<usize>,
    pub folded: HashSet<usize>,
    pub cursor: Option<usize>,
    pub recent: Vec<usize>,
    pub walk: Option<(Vec<usize>, usize)>,
    pub kept: std::collections::HashMap<usize, (Point<Pixels>, Pixels)>,
    pub passing: Option<usize>,
}

impl StepPane {
    pub fn first(section: &Section) -> Self {
        match section.files.is_empty() {
            true => Self::default(),
            false => Self {
                open: vec![0],
                active: Some(0),
                folded: HashSet::new(),
                cursor: row_of_file(section, 0),
                recent: vec![0],
                walk: None,
                kept: Default::default(),
                passing: Some(0),
            },
        }
    }

    pub fn toggle(&mut self, row: usize) {
        if !self.folded.remove(&row) {
            self.folded.insert(row);
        }
    }

    pub fn open(&mut self, file: usize) {
        if !self.open.contains(&file) {
            self.open.push(file);
        }
        if self.passing == Some(file) {
            self.passing = None;
        }
        self.active = Some(file);
        self.touch(file);
    }

    pub fn pass(&mut self, file: usize) {
        if self.open.contains(&file) {
            self.active = Some(file);
            self.touch(file);
            return;
        }
        match self.passing.and_then(|old| self.open.iter().position(|f| *f == old)) {
            Some(slot) => {
                let old = std::mem::replace(&mut self.open[slot], file);
                self.recent.retain(|f| *f != old);
            }
            None => self.open.push(file),
        }
        self.passing = Some(file);
        self.active = Some(file);
        self.touch(file);
    }

    /// The files' tabs, their order and where each was read to, once `now` says where a file is. A tab whose file
    /// is nowhere is closed: that of a file nobody has looked at yet. Where the one in front is, it is the one read
    /// before it, or in its place the file next to it.
    pub fn carried(&self, files: usize, now: impl Fn(usize) -> Option<usize>) -> Self {
        let all = |was: &[usize]| {
            let mut all: Vec<usize> = Vec::new();
            for file in was.iter().filter_map(|f| now(*f)) {
                if !all.contains(&file) {
                    all.push(file);
                }
            }
            all
        };
        let mut pane = Self {
            open: all(&self.open),
            active: self.active.and_then(&now),
            recent: all(&self.recent),
            walk: self.walk.as_ref().and_then(|(order, at)| {
                let at = now(*order.get(*at)?)?;
                let order = all(order);
                order.iter().position(|f| *f == at).map(|at| (order, at))
            }),
            kept: self.kept.iter().filter_map(|(file, place)| Some((now(*file)?, *place))).collect(),
            passing: self.passing.and_then(&now),
            ..Self::default()
        };
        if let (Some(was), None) = (self.active, pane.active) {
            match pane.recent.iter().chain(&pane.open).copied().next() {
                Some(file) => pane.active = Some(file),
                None => murdock_kit::list::kept(was, files, now).into_iter().for_each(|file| pane.pass(file)),
            }
        }
        pane
    }

    pub(super) fn touch(&mut self, file: usize) {
        self.walk = None;
        self.recent.retain(|f| *f != file);
        self.recent.insert(0, file);
    }

    pub(crate) fn history(&self) -> Vec<usize> {
        let mut order: Vec<usize> = self.recent.iter().copied().filter(|f| self.open.contains(f)).collect();
        if let Some(a) = self.active
            && order.first() != Some(&a)
        {
            order.retain(|f| *f != a);
            order.insert(0, a);
        }
        let rest: Vec<usize> = self.open.iter().copied().filter(|f| !order.contains(f)).collect();
        order.extend(rest);
        order
    }

    pub fn settle(&mut self) -> bool {
        if self.walk.take().is_none() {
            return false;
        }
        if let Some(a) = self.active {
            self.touch(a);
        }
        true
    }

    pub fn close(&mut self, file: usize) -> Option<usize> {
        let at = self.open.iter().position(|f| *f == file)?;
        self.open.remove(at);
        self.recent.retain(|f| *f != file);
        if self.passing == Some(file) {
            self.passing = None;
        }
        self.walk = None;
        if self.active == Some(file) {
            self.active = self
                .recent
                .iter()
                .copied()
                .find(|f| self.open.contains(f))
                .or_else(|| self.open.get(at.saturating_sub(1)).or(self.open.first()).copied());
        }
        Some(at)
    }

    pub fn reopen(&mut self, file: usize, at: usize) {
        if !self.open.contains(&file) {
            self.open.insert(at.min(self.open.len()), file);
        }
        self.active = Some(file);
        self.touch(file);
    }

    pub fn cycle(&mut self, delta: isize) {
        if self.open.is_empty() {
            return;
        }
        let (order, at) = self.walk.take().unwrap_or_else(|| (self.history(), 0));
        let n = order.len() as isize;
        let at = (at as isize + delta).rem_euclid(n) as usize;
        self.active = order.get(at).copied();
        self.walk = Some((order, at));
    }
}

impl PageModel {
    pub fn empty() -> Self {
        Self {
            title: Prose::default(),
            eyebrow: SharedString::default(),
            sections: Vec::new(),
            items: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn of_section(section: Section) -> Self {
        Self { sections: vec![section], ..Self::empty() }
    }

    pub fn build(c: &Change) -> Self {
        match &c.commit {
            Some(commit) => {
                let eyebrow = format!("{} · {} · {}", commit.short(), commit.author, when::ago(&commit.date));
                let mut page = Self::of(commit.message.subject.clone(), eyebrow, vec![change_section(c)]);
                page.body = crate::markdown::blocks(&murdock_core::git::strip_trailers(&commit.message.body));
                page
            }
            None => Self::empty(),
        }
    }

    pub(super) fn of(title: String, eyebrow: String, sections: Vec<Section>) -> Self {
        let mut items = vec![PageItem::Head];
        items.extend((0..sections.len()).map(PageItem::Ide));
        Self { title: inline::parse(&title), eyebrow: eyebrow.into(), sections, items, body: Vec::new() }
    }

    /// How wide a commit's message is beside its code, on a page `page_w` wide. None where it stands over the code,
    /// or there is none.
    pub fn beside(&self, page_w: f32) -> Option<f32> {
        (is_wide(page_w) && !self.body.is_empty()).then(|| (page_w / 4.).min(PROSE_W))
    }

    pub fn panes(&self) -> Vec<StepPane> {
        self.sections.iter().map(StepPane::first).collect()
    }
}

pub(super) fn block(c: &Change, file: usize, rows: Vec<usize>) -> Option<FileBlock> {
    let path = c.file_list.get(file)?.path.clone();
    let count = |kind: LineKind| {
        rows.iter()
            .filter(|r| matches!(c.rows.get(**r), Some(DiffRow::Line { kind: k, .. }) if *k == kind))
            .count()
    };
    let name = path.rsplit_once('/').map_or(path.as_str(), |(_, name)| name).to_string();
    let widest = rows
        .iter()
        .filter_map(|r| match c.rows.get(*r) {
            Some(DiffRow::Line { text, .. }) => {
                Some(columns(text.shown()) + if text.is_cut() { NOTE_COLUMNS } else { 0 })
            }
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let header = c.file_list.get(file).and_then(|e| c.rows.get(e.row));
    let held = match header {
        Some(DiffRow::File { held: true, added, removed, .. }) => Some((*added, *removed)),
        _ => None,
    };
    let note: Option<SharedString> = rows.is_empty().then(|| {
        if held.is_some() {
            return "Not shown: the change is too large".into();
        }
        if let Some(DiffRow::File { old_path: Some(from), path, .. }) = header {
            return format!("Moved from {from} to {path}, unchanged").into();
        }
        match header {
            Some(DiffRow::File { binary: true, .. }) => "Binary file",
            _ => "Nothing changed inside this file",
        }
        .into()
    });
    Some(FileBlock {
        name: name.into(),
        status: c.file_list.get(file)?.status,
        path,
        added: held.map_or_else(|| count(LineKind::Added), |(added, _)| added),
        removed: held.map_or_else(|| count(LineKind::Removed), |(_, removed)| removed),
        widest,
        unpushed: rows.iter().any(|r| matches!(c.rows.get(*r), Some(DiffRow::Line { unpushed: true, .. }))),
        outside: c.is_outside(file) && c.repo.is_none(),
        note: match c.is_outside(file) {
            true => rows.is_empty().then(|| {
                let o = c.browse.outside.get(file - c.diff_files());
                o.and_then(|o| o.note.clone()).unwrap_or_else(|| "Empty file".into())
            }),
            false => note,
        },
        rows,
    })
}

pub fn change_section(c: &Change) -> Section {
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); c.file_list.len()];
    for (ix, file) in c.row_file.iter().enumerate() {
        if matches!(c.rows.get(ix), Some(DiffRow::File { .. })) {
            continue;
        }
        if let Some(rs) = file.and_then(|f| rows.get_mut(f)) {
            rs.push(ix);
        }
    }
    let files: Vec<FileBlock> =
        rows.into_iter().enumerate().filter_map(|(file, rows)| block(c, file, rows)).collect();
    debug_assert_eq!(files.len(), c.file_list.len());
    Section {
        tree: match (&c.repo, &c.browse.repo, c.browse.on) {
            (Some(page), ..) => page.tree.clone(),
            (None, Some(repo), true) => repo_tree(repo, &files).into(),
            _ => tree(&files).into(),
        },
        files,
    }
}

/// The tree the list of files does not show now: the whole repository's, or the change's.
pub fn other_tree(c: &Change, files: &[FileBlock]) -> Vec<FileRow> {
    match (&c.browse.repo, c.browse.on) {
        (Some(repo), false) => repo_tree(repo, files),
        _ => tree(files),
    }
}

pub struct Across {
    pub at: Pixels,
    pub max: Pixels,
    pub view: Pixels,
}

pub(super) fn code_w(widest: usize, ch: Pixels) -> Pixels {
    ch * (widest as f32 + 2.)
}

pub fn across(
    m: &PageModel,
    panes: &[StepPane],
    code: &[UniformListScrollHandle],
    cells: &[Rc<Cell<Pixels>>],
    step: usize,
    ch: Pixels,
) -> Across {
    let view = code
        .get(step)
        .map(|h| h.0.borrow().base_handle.bounds().size.width - px(CODE_INSET))
        .unwrap_or_default()
        .max(px(0.));
    let widest = panes
        .get(step)
        .and_then(|p| p.active)
        .and_then(|f| m.sections.get(step)?.files.get(f))
        .map_or(0, |f| f.widest);
    let content = match widest {
        0 => px(0.),
        n => code_w(n, ch),
    };
    let max = (content - view).max(px(0.));
    let at = cells.get(step).map_or(px(0.), |c| c.get()).clamp(-max, px(0.));
    if let Some(cell) = cells.get(step) {
        cell.set(at);
    }
    Across { at, max, view }
}
