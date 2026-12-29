use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Bounds, Entity, Pixels, Point, ScrollEvent, ScrollHandle, ScrollStrategy, Size, UniformListScrollHandle,
    point, px,
};
use murdock_core::review::again::LineNo;
use murdock_core::review::edit::Pick;
use murdock_kit::list::{List, Step};

use crate::change::{Change, DiffRow, Struck};
use crate::find::{Find, Hit};
use crate::history::History;
use crate::long_line::{NOTE_COLUMNS, columns};
use crate::moved::Moved;
use crate::page::{self, PageModel, StepPane};
use crate::scroll::{self, Editor, Wheel};
use crate::theme::{DIFF_ROW_H, PROSE_LINE};

/// The lines an arrow goes.
const NUDGE: f32 = 4.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The page of text over a commit's code, which the keys scroll. A page with code alone has none.
    Page,
    Tree,
    Tabs,
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Files,
    Steps,
}

pub struct ChangeIde {
    pub model: Arc<PageModel>,
    pub panes: Vec<StepPane>,
    pub code: Vec<UniformListScrollHandle>,
    pub files: Vec<ScrollHandle>,
    pub tabs: Vec<crate::page::TabScroll>,
    pub across: Vec<Rc<Cell<Pixels>>>,
    pub wheel: Wheel,
    pub focused: bool,
    pub find: Option<Find>,
    pub other_tree: Option<(HashSet<usize>, Option<usize>)>,
    nowhere: ScrollHandle,
}

impl ChangeIde {
    fn of(model: PageModel) -> Self {
        Self {
            panes: model.panes(),
            model: Arc::new(model),
            code: vec![UniformListScrollHandle::new()],
            files: vec![ScrollHandle::new()],
            tabs: vec![Default::default()],
            across: vec![Rc::new(Cell::new(px(0.)))],
            wheel: Wheel::default(),
            focused: false,
            find: None,
            other_tree: None,
            nowhere: ScrollHandle::new(),
        }
    }

    fn empty() -> Self {
        Self::of(PageModel::empty())
    }

    fn new(change: &Change) -> Self {
        Self::of(PageModel::of_section(page::change_section(change)))
    }

    pub fn section(&self) -> Option<&page::Section> {
        self.model.sections.first()
    }

    pub fn pane(&self) -> Option<&StepPane> {
        self.panes.first()
    }

    pub fn active(&self) -> Option<usize> {
        self.panes.first()?.active
    }

    fn editor(&self, ch: Pixels) -> Option<Editor> {
        let code = self.code.first()?.0.borrow().base_handle.clone();
        let list = self.files.first()?.clone();
        let (tree, seen) = (list.bounds(), code.bounds());
        Some(Editor {
            step: 0,
            card: Bounds::from_corners(
                tree.origin.min(&seen.origin),
                tree.bottom_right().max(&seen.bottom_right()),
            ),
            files: tree,
            ends_page: false,
            code,
            list,
            across: self.across.first()?.clone(),
            across_max: page::across(&self.model, &self.panes, &self.code, &self.across, 0, ch).max,
        })
    }
}

pub struct DiffView {
    pub files_pane: bool,
    /// Whether the code was in front, ever.
    pub code_seen: bool,
    side: Side,
    pub ide: ChangeIde,
    pub overview: ScrollHandle,
    /// How far down the page its title ends, as it was last drawn.
    pub title_end: std::rc::Rc<std::cell::Cell<Option<f32>>>,
    pub overview_at: Option<Point<Pixels>>,
    pub page: ScrollHandle,
    /// A commit's message, where it stands beside the code.
    pub message: ScrollHandle,
    pub page_model: Arc<PageModel>,
    page_measured: std::cell::Cell<Option<(usize, Size<Pixels>)>>,
    pub code_scroll: Vec<UniformListScrollHandle>,
    pub files_scroll: Vec<ScrollHandle>,
    pub tab_scroll: Vec<crate::page::TabScroll>,
    pub code_across: Vec<Rc<Cell<Pixels>>>,
    pub wheel: Wheel,
    pub panes: Vec<StepPane>,
    pub focused_ide: Option<usize>,
    /// A press on an editor is not over. What it is on stays under the pointer until it is.
    pressed: bool,
    presses: usize,
    pub finds: Vec<Option<Find>>,
    pub column: Column,
    opened_over: Option<gpui::SharedString>,
    pub lit: Arc<HashSet<usize>>,
    pub struck: HashSet<Struck>,
    pub struck_rows: Arc<HashSet<usize>>,
    strikes: History<HashSet<Struck>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftOutside {
    pub closed: ClosedFile,
    pub was_opened_over: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClosedFile {
    pub on_page: bool,
    pub step: usize,
    pub file: usize,
    pub at: usize,
}

const STRIKE_DEPTH: usize = 200;

impl DiffView {
    pub fn new() -> Self {
        Self {
            files_pane: false,
            code_seen: false,
            side: Side::Page,
            ide: ChangeIde::empty(),
            overview: ScrollHandle::new(),
            title_end: Default::default(),
            overview_at: None,
            page: ScrollHandle::new(),
            message: ScrollHandle::new(),
            page_model: Arc::new(PageModel::empty()),
            page_measured: std::cell::Cell::new(None),
            code_scroll: Vec::new(),
            files_scroll: Vec::new(),
            tab_scroll: Vec::new(),
            code_across: Vec::new(),
            wheel: Wheel::default(),
            panes: Vec::new(),
            focused_ide: None,
            pressed: false,
            presses: 0,
            finds: Vec::new(),
            column: Column::Files,
            opened_over: None,
            lit: Arc::new(HashSet::new()),
            struck: HashSet::new(),
            struck_rows: Arc::new(HashSet::new()),
            strikes: History::new(STRIKE_DEPTH),
        }
    }

    /// Where the keyboard stands, while no button and no field has it.
    pub fn side(&self) -> Side {
        let page = self.files_pane && self.column == Column::Steps;
        if self.side == Side::Page && !page { Side::Tree } else { self.side }
    }

    /// The keyboard goes there by a press on it.
    pub fn press_on(&mut self, side: Side, step: usize, change: &Change) {
        self.side = side;
        self.focus_ide(step, change);
    }

    pub fn pressed(&mut self) {
        self.presses += 1;
        self.pressed = true;
    }

    /// The press on an editor that is over now, if there was one.
    pub fn released(&mut self) -> Option<usize> {
        std::mem::take(&mut self.pressed).then_some(self.presses)
    }

    pub fn press_was_last(&self, press: usize) -> bool {
        self.presses == press
    }

    /// The keyboard goes there by a key. From a page of text the code comes into sight.
    pub fn stand(&mut self, side: Side, change: &Change) {
        self.press_on(side, self.step(change), change);
        self.show_editor(change);
    }

    /// Where it stands before a key took it anywhere.
    pub fn rest(&mut self) {
        self.side = Side::Page;
    }

    /// The editor whose list and code the keys go through.
    fn step(&self, change: &Change) -> usize {
        self.focused_ide.filter(|_| self.on_page(change)).unwrap_or(0)
    }

    /// The page was drawn as it is. Where another page's editor stood says nothing of this one's.
    fn page_drawn(&self) -> bool {
        self.page_measured.get().is_some_and(|(of, _)| of == Arc::as_ptr(&self.page_model) as usize)
    }

    /// The page as it was last drawn has a commit's message beside the code.
    fn message_beside(&self) -> bool {
        self.page_model.beside(self.page.bounds().size.width.into()).is_some()
    }

    /// Before a frame that draws the page `page_w` wide. Where the message goes from beside the code to over it,
    /// code that was read stays in sight.
    pub fn page_is(&self, page_w: f32) {
        let read = || self.side != Side::Page || self.code_scroll.iter().any(|code| top_of(code) > 0);
        if self.page_drawn() && self.message_beside() && self.page_model.beside(page_w).is_none() && read() {
            self.page.scroll_to_bottom();
        }
    }

    pub fn show_editor(&self, change: &Change) {
        if self.pressed || !self.page_drawn() {
            return;
        }
        let step = self.step(change);
        let is = |item: &page::PageItem| matches!(item, page::PageItem::Ide(at) if *at == step);
        let at = self.page_model.items.iter().position(is).filter(|_| self.on_page(change));
        let Some(bounds) = at.and_then(|at| self.page.bounds_for_item(at)) else { return };
        let (view, offset) = (self.page.bounds(), self.page.offset());
        if view.size.height > Pixels::ZERO {
            let stands = |at: Pixels| f32::from(at - view.top());
            let to = murdock_kit::list::bring(
                stands(bounds.top())..stands(bounds.bottom()),
                -f32::from(offset.y),
                view.size.height.into(),
            );
            if to != -f32::from(offset.y) {
                self.page.set_offset(point(offset.x, px(-to)));
            }
        }
    }

    pub fn has_files(&self, change: &Change) -> bool {
        self.section(self.step(change), change).is_some_and(|s| !s.tree.is_empty())
    }

    /// The editor the keys go through has a tab in front.
    pub fn has_open(&self, change: &Change) -> bool {
        self.tabs(self.step(change), change).is_some_and(|pane| pane.active.is_some())
    }

    pub fn toggle_strike(&mut self, change: &Change, a: usize, b: usize) -> usize {
        let picked: Vec<Struck> = (a..=b).filter_map(|ix| change.line_at(ix)).collect();
        if picked.is_empty() {
            return 0;
        }
        let out = !picked.iter().all(|line| self.struck.contains(line));
        let mut struck = self.struck.clone();
        let moved = picked
            .into_iter()
            .filter(|line| match out {
                true => struck.insert(line.clone()),
                false => struck.remove(line),
            })
            .count();
        self.take(change, struck);
        moved
    }

    pub fn cancel_strikes(&mut self, change: &Change) -> usize {
        let moved = self.struck.len();
        if moved > 0 {
            self.take(change, HashSet::new());
        }
        moved
    }

    pub fn undo_strike(&mut self, change: &Change) -> Option<usize> {
        let before = self.strikes.undo(self.struck.clone())?;
        Some(self.put(change, before))
    }

    pub fn redo_strike(&mut self, change: &Change) -> Option<usize> {
        let after = self.strikes.redo(self.struck.clone())?;
        Some(self.put(change, after))
    }

    fn take(&mut self, change: &Change, struck: HashSet<Struck>) {
        self.strikes.record(std::mem::take(&mut self.struck));
        self.struck = struck;
        self.restruck(change);
    }

    fn put(&mut self, change: &Change, struck: HashSet<Struck>) -> usize {
        let moved = self.struck.symmetric_difference(&struck).count();
        self.struck = struck;
        self.restruck(change);
        moved
    }

    pub fn forget_strikes(&mut self) {
        self.struck.clear();
        self.struck_rows = Arc::new(HashSet::new());
        self.strikes.clear();
    }

    pub fn restruck(&mut self, change: &Change) {
        let mut rows = HashSet::new();
        let mut live = HashSet::new();
        let numbers = self.struck.iter().map(|line| line.no);
        // The names of all lines of a long diff take a while to make.
        let near = numbers.clone().min().unwrap_or(u32::MAX)..=numbers.max().unwrap_or(0);
        for (ix, row) in change.rows.iter().enumerate() {
            if let DiffRow::Line { new_no: Some(no), .. } = row
                && near.contains(no)
                && let Some(line) = change.line_at(ix)
                && self.struck.contains(&line)
            {
                rows.insert(ix);
                live.insert(line);
            }
        }
        self.struck = live;
        self.struck_rows = Arc::new(rows);
    }

    pub fn struck_files(&self) -> usize {
        self.struck.iter().map(|line| &line.path).collect::<HashSet<_>>().len()
    }

    pub fn picks(&self) -> Vec<Pick> {
        let mut out: Vec<Pick> =
            self.struck.iter().map(|line| Pick { path: line.path.to_string(), new_no: line.no }).collect();
        out.sort();
        out
    }

    pub fn reset(&mut self, change: &Change) {
        self.restruck(change);
        self.ide = ChangeIde::new(change);
        self.rebuild_page(change);
        self.opened_over = None;
        self.lit = Arc::new(HashSet::new());
        self.column = if change.is_commit() { Column::Steps } else { Column::Files };
    }

    /// The change was read again: all that was set on it goes to where that stands now. What is on the screen stays
    /// there, before all `first`.
    pub fn reread(&mut self, moved: &Moved, first: Option<usize>) {
        let change = moved.now;
        for find in self.finds.iter_mut().chain(std::iter::once(&mut self.ide.find)).flatten() {
            find.hits.carry(moved);
        }
        self.strikes_moved(moved);
        self.lit = Arc::new(moved.lit(&self.lit));

        let model = PageModel::of_section(page::change_section(change));
        if let (Some(was), Some(now)) = (self.ide.model.sections.first(), model.sections.first()) {
            let scrolls = (&self.ide.code[0], &*self.ide.across[0], &self.ide.files[0]);
            pane_moved(&mut self.ide.panes[0], moved, (was, now), scrolls, first);
            self.ide.other_tree = self.ide.other_tree.take().map(|(folded, cursor)| {
                let (was, now) = (&was.files, &now.files);
                let trees = [page::other_tree(moved.before(), was), page::other_tree(change, now)];
                tree_moved((&trees[0], &trees[1]), &folded, cursor, moved)
            });
            self.ide.model = Arc::new(model);
        } else {
            let (find, focused) = (self.ide.find.take(), self.ide.focused);
            self.ide = ChangeIde { find, focused, ..ChangeIde::of(model) };
        }

        let model = PageModel::build(change);
        if model.sections.len() != self.page_model.sections.len() {
            return self.rebuild_page(change);
        }
        for (ix, (was, now)) in self.page_model.sections.iter().zip(&model.sections).enumerate() {
            let scrolls = (&self.code_scroll[ix], &*self.code_across[ix], &self.files_scroll[ix]);
            pane_moved(&mut self.panes[ix], moved, (was, now), scrolls, first);
        }
        self.page_model = Arc::new(model);
    }

    /// Struck lines stay struck, and what an undo brings back is struck where it stands now.
    fn strikes_moved(&mut self, moved: &Moved) {
        let mut known: HashMap<Struck, Option<Struck>> = HashMap::new();
        let mut now = |line: &Struck| {
            let stands = || {
                let file = moved.was_at(&line.path)?;
                let moves = moved.lines(file)?;
                let at = moves
                    .was
                    .iter()
                    .position(|l| l.no == LineNo::New(line.no) && l.text == line.text.as_ref())?;
                let LineNo::New(no) = moves.now[moves.now(at).ok()?].no else { return None };
                let path = moved.now.file_list[moved.file(file)?].path.clone();
                Some(Struck { path, no, text: line.text.clone() })
            };
            known.entry(line.clone()).or_insert_with(stands).clone()
        };
        let mut all = |struck: &mut HashSet<Struck>| *struck = struck.iter().filter_map(&mut now).collect();
        all(&mut self.struck);
        self.strikes.each(all);
        self.restruck(moved.now);
    }

    pub fn opens_over(&mut self, path: &str) {
        self.opened_over = Some(path.to_string().into());
    }

    /// The file in front, where the change does not touch it: it was opened from a link or a search.
    pub fn outside(&self, change: &Change) -> Option<usize> {
        // All of a repository's page is no change.
        let in_front = || self.ide.active().filter(|f| change.is_outside(*f) && change.repo.is_none());
        (!self.on_page(change)).then(in_front).flatten()
    }

    pub fn leave_outside(&mut self, change: &Change) -> Option<LeftOutside> {
        let file = self.outside(change)?;
        let alone = self.ide.pane().is_some_and(|p| p.open == [file]);
        let was_opened_over =
            self.opened_over.take_if(|p| *p == change.file_list[file].path).is_some() && alone;
        self.close_file(0, file, change).map(|closed| LeftOutside { closed, was_opened_over })
    }

    pub fn rebuild_page(&mut self, change: &Change) {
        let model = PageModel::build(change);
        self.panes = model.panes();
        self.code_scroll = model.sections.iter().map(|_| UniformListScrollHandle::new()).collect();
        self.files_scroll = model.sections.iter().map(|_| ScrollHandle::new()).collect();
        self.tab_scroll = model.sections.iter().map(|_| Default::default()).collect();
        self.code_across = model.sections.iter().map(|_| Rc::new(Cell::new(px(0.)))).collect();
        self.wheel = Wheel::default();
        self.focused_ide = None;
        self.finds = model.sections.iter().map(|_| None).collect();
        self.page_model = Arc::new(model);
        self.to_top();
    }

    /// A commit's page as it is opened.
    pub fn to_top(&self) {
        self.page.set_offset(Point::default());
        self.message.set_offset(Point::default());
    }

    /// The files somebody has open. The first one of the change has a tab before anybody looked at the code.
    pub fn tabs_open(&self) -> HashSet<usize> {
        let panes = self.panes.iter().chain(&self.ide.panes).filter(|_| self.code_seen);
        panes.flat_map(|pane| pane.open.iter().copied()).collect()
    }

    pub fn on_page(&self, _: &Change) -> bool {
        self.files_pane && self.column == Column::Steps
    }

    fn pane_mut(&mut self, step: usize, change: &Change) -> Option<&mut StepPane> {
        match self.on_page(change) {
            true => self.panes.get_mut(step),
            false => self.ide.panes.first_mut(),
        }
    }

    /// How far the code of an editor is scrolled, down and across.
    fn scrolls(
        &self,
        step: usize,
        change: &Change,
    ) -> (Option<&UniformListScrollHandle>, Option<&Rc<Cell<Pixels>>>) {
        match self.on_page(change) {
            true => (self.code_scroll.get(step), self.code_across.get(step)),
            false => (self.ide.code.first(), self.ide.across.first()),
        }
    }

    fn rewind_code(&self, step: usize, change: &Change) {
        let (code, across) = self.scrolls(step, change);
        let place = self
            .tabs(step, change)
            .and_then(|p| p.kept.get(&p.active?).copied())
            .unwrap_or((Point::default(), px(0.)));
        if let Some(handle) = code {
            handle.0.borrow().base_handle.set_offset(place.0);
        }
        if let Some(across) = across {
            across.set(place.1);
        }
    }

    fn keep_place(&mut self, step: usize, change: &Change) {
        let (code, across) = self.scrolls(step, change);
        let place = (
            code.map(|h| h.0.borrow().base_handle.offset()).unwrap_or_default(),
            across.map(|a| a.get()).unwrap_or(px(0.)),
        );
        if let Some(pane) = self.pane_mut(step, change)
            && let Some(active) = pane.active
        {
            pane.kept.insert(active, place);
        }
    }

    pub fn open_file(&mut self, step: usize, file: usize, change: &Change) {
        self.opens(step, file, change);
        self.rest();
        self.focus_ide(step, change);
        self.show_editor(change);
    }

    fn opens(&mut self, step: usize, file: usize, change: &Change) {
        let row = self.section(step, change).and_then(|s| page::row_of_file(s, file));
        self.keep_place(step, change);
        if let Some(pane) = self.pane_mut(step, change) {
            pane.open(file);
            pane.cursor = row.or(pane.cursor);
        }
        self.rewind_code(step, change);
    }

    /// Puts `file` in front as the change comes up, in the place of what stands there by itself. The keyboard stays
    /// where it is.
    pub fn comes_with(&mut self, file: usize, change: &Change) {
        let row = self.section(0, change).and_then(|s| s.tree.iter().position(|n| n.file == Some(file)));
        self.keep_place(0, change);
        if let Some(pane) = self.pane_mut(0, change) {
            pane.pass(file);
            pane.cursor = row.or(pane.cursor);
        }
        self.rewind_code(0, change);
    }

    pub fn close_file(&mut self, step: usize, file: usize, change: &Change) -> Option<ClosedFile> {
        let on_page = self.on_page(change);
        self.keep_place(step, change);
        let at = self.pane_mut(step, change).and_then(|pane| pane.close(file));
        self.rewind_code(step, change);
        Some(ClosedFile { on_page, step, file, at: at? })
    }

    pub fn reopen_file(&mut self, closed: &ClosedFile, change: &Change) -> bool {
        let ClosedFile { on_page, step, file, at } = *closed;
        if on_page != self.on_page(change)
            || self.section(step, change).is_none_or(|s| file >= s.files.len())
            || self.tabs(step, change).is_none_or(|p| p.open.contains(&file))
        {
            return false;
        }
        self.keep_place(step, change);
        if let Some(pane) = self.pane_mut(step, change) {
            pane.reopen(file, at);
        }
        self.rest();
        self.focus_ide(step, change);
        self.rewind_code(step, change);
        self.show_editor(change);
        true
    }

    /// The line that stood at the top of a file when its tab was closed.
    pub fn closed_at(&self, closed: &ClosedFile, change: &Change) -> Option<u32> {
        let (pane, section) = match closed.on_page {
            true => (self.panes.get(closed.step)?, self.page_model.sections.get(closed.step)?),
            false => (self.ide.pane()?, self.ide.section()?),
        };
        let rows = &section.files.get(closed.file)?.rows;
        let top = row_at(pane.kept.get(&closed.file)?.0.y);
        rows.get(top..)?.iter().find_map(|row| match &change.rows[*row] {
            DiffRow::Line { new_no, .. } => *new_no,
            _ => None,
        })
    }

    /// Whether it is known how far a file outside the page's own editors is read.
    pub fn has_place(&self, file: usize) -> bool {
        self.ide.pane().is_some_and(|pane| pane.kept.contains_key(&file))
    }

    /// Puts the tab of the file in front where it stood before it was closed.
    pub fn tab_back(&mut self, at: usize) {
        if let Some(pane) = self.ide.panes.first_mut()
            && let Some(file) = pane.active
        {
            pane.open.retain(|f| *f != file);
            pane.open.insert(at.min(pane.open.len()), file);
        }
    }

    pub fn toggle_dir(&mut self, step: usize, row: usize, change: &Change) {
        if let Some(pane) = self.pane_mut(step, change) {
            pane.toggle(row);
            pane.cursor = Some(row);
        }
        self.side = Side::Tree;
        self.focus_ide(step, change);
    }

    pub fn pick_tab(&mut self, step: usize, file: usize, change: &Change) {
        self.keep_place(step, change);
        if self.tabs(step, change).and_then(|p| p.active) != Some(file) {
            self.open_file(step, file, change);
        }
        self.focus_ide(step, change);
    }

    pub fn move_tab(&mut self, step: usize, to: murdock_kit::order::Move, change: &Change) {
        if let Some(pane) = self.pane_mut(step, change) {
            to.make(&mut pane.open);
        }
        self.focus_ide(step, change);
    }

    pub fn focus_ide(&mut self, step: usize, change: &Change) {
        match self.on_page(change) {
            true => self.focused_ide = Some(step),
            false => self.ide.focused = true,
        }
    }

    fn tab_target(&self, change: &Change) -> Option<usize> {
        let step = match self.on_page(change) {
            true => self.focused_ide?,
            false => self.ide.focused.then_some(0)?,
        };
        self.tabs(step, change).filter(|p| p.active.is_some()).map(|_| step)
    }

    pub fn section(&self, step: usize, change: &Change) -> Option<&page::Section> {
        match self.on_page(change) {
            true => self.page_model.sections.get(step),
            false => self.ide.section(),
        }
    }

    fn tabs(&self, step: usize, change: &Change) -> Option<&StepPane> {
        match self.on_page(change) {
            true => self.panes.get(step),
            false => self.ide.pane(),
        }
    }

    pub fn has_tabs(&self, change: &Change) -> bool {
        self.tab_target(change).is_some()
    }

    /// Along the tabs as they stand, and no further than the last.
    pub fn step_tab(&mut self, delta: isize, change: &Change) {
        let Some(step) = self.tab_target(change) else { return };
        let next = self.tabs(step, change).and_then(|p| {
            let at = p.open.iter().position(|f| Some(*f) == p.active)?;
            p.open.get(at.checked_add_signed(delta)?).copied()
        });
        if let Some(file) = next {
            self.open_file(step, file, change);
            self.side = Side::Tabs;
        }
    }

    pub fn cycle_tab(&mut self, delta: isize, change: &Change) {
        let Some(step) = self.tab_target(change) else { return };
        self.keep_place(step, change);
        if let Some(pane) = self.pane_mut(step, change) {
            pane.cycle(delta);
        }
        self.rewind_code(step, change);
        self.show_editor(change);
    }

    pub fn settle_tabs(&mut self, change: &Change) -> bool {
        let Some(step) = self.tab_target(change) else { return false };
        self.pane_mut(step, change).is_some_and(|pane| pane.settle())
    }

    pub fn close_tab(&mut self, change: &Change) -> Option<ClosedFile> {
        let step = self.tab_target(change)?;
        let file = self.tabs(step, change).and_then(|p| p.active)?;
        self.close_file(step, file, change)
    }

    pub fn scroll_page(&mut self, ev: &ScrollEvent, line_height: Pixels, ch: Pixels) {
        let editors = page::editors(self, ch);
        self.wheel.scroll(ev, line_height, &self.page, &editors);
    }

    pub fn page_culled(&self) -> Vec<Option<Pixels>> {
        let n = self.page_model.items.len();
        let view = self.page.bounds();
        let key = (Arc::as_ptr(&self.page_model) as usize, view.size);
        if self.page_measured.replace(Some(key)) != Some(key) || view.size.height <= Pixels::ZERO {
            return vec![None; n];
        }
        let top = view.top() - self.page.offset().y;
        let (from, to) = (top - view.size.height, top + view.size.height * 2.);
        (0..n)
            .map(|ix| match self.page.bounds_for_item(ix) {
                Some(b) if b.bottom() < from || b.top() > to => Some(b.size.height),
                _ => None,
            })
            .collect()
    }

    pub fn reveal(&mut self, row: usize, change: &Change) {
        let Some(file) = change.row_file.get(row).copied().flatten() else { return };
        self.open_ide(file, false);
        let Some(at) =
            self.ide.section().and_then(|s| s.files.get(file)?.rows.iter().position(|r| *r == row))
        else {
            return;
        };
        if let Some(code) = self.ide.code.first() {
            code.scroll_to_item_strict(at, ScrollStrategy::Top);
        }
    }

    pub fn show_line(&mut self, row: usize, change: &Change) {
        self.column = Column::Files;
        self.reveal(row, change);
    }

    fn open_ide(&mut self, file: usize, passing: bool) {
        let opened = self.ide.active() == Some(file);
        let row = self.ide.section().and_then(|s| page::row_of_file(s, file));
        if let Some(pane) = self.ide.panes.first_mut() {
            match passing {
                true => pane.pass(file),
                false => pane.open(file),
            }
            pane.cursor = row.or(pane.cursor);
        }
        if !opened {
            if let Some(code) = self.ide.code.first() {
                code.0.borrow().base_handle.set_offset(Point::default());
            }
            if let Some(across) = self.ide.across.first() {
                across.set(px(0.));
            }
        }
    }

    pub fn jump(&mut self, file: usize) {
        self.open_ide(file, false);
    }

    pub fn read_files(&self, change: &Change) -> Vec<gpui::SharedString> {
        let (Some(pane), Some(section)) = (self.tabs(0, change), self.section(0, change)) else {
            return Vec::new();
        };
        pane.history().into_iter().filter_map(|f| Some(section.files.get(f)?.path.clone())).collect()
    }

    pub fn current_file(&self, change: &Change) -> Option<usize> {
        self.tabs(0, change).and_then(|p| p.active)
    }

    pub fn step_file(&mut self, delta: isize, change: &Change) {
        if self.on_page(change) {
            return;
        }
        let Some(section) = self.ide.section() else { return };
        let order: Vec<usize> =
            section.tree.iter().filter_map(|n| n.file).filter(|f| !change.is_outside(*f)).collect();
        if order.is_empty() {
            return;
        }
        let at = self.current_file(change).and_then(|f| order.iter().position(|o| *o == f));
        let next = match at {
            Some(at) => at.saturating_add_signed(delta).min(order.len() - 1),
            None if delta > 0 => 0,
            None => return,
        };
        self.open_ide(order[next], true);
    }

    /// The rows of the list of files that show, and which of them the keys are on.
    fn tree_walk(&self, change: &Change) -> Option<(Vec<usize>, usize)> {
        let step = self.step(change);
        let (section, pane) = (self.section(step, change)?, self.tabs(step, change)?);
        let rows = page::shown_rows(&section.tree, pane);
        let at = page::stands_at(section, pane, &rows)?;
        Some((rows, at))
    }

    fn files_list(&self, change: &Change) -> Option<&ScrollHandle> {
        match self.on_page(change) {
            true => self.files_scroll.get(self.step(change)),
            false => self.ide.files.first(),
        }
    }

    pub fn step_tree(&mut self, step: Step, change: &Change) {
        let Some((rows, at)) = self.tree_walk(change) else { return };
        let seen = self.files_list(change).map_or(0., |h| f32::from(h.bounds().size.height));
        let list = List { len: rows.len(), lands: &|_| true, stands: &page::tree_row_stands, seen };
        if let Some(next) = list.step(Some(at), step) {
            self.land_on(next, &rows, change);
        }
    }

    /// The row the keys are on, where it is in sight: what a menu of it hangs at, and its file.
    pub fn row_under_keys(&self, change: &Change) -> Option<(usize, usize, Point<Pixels>)> {
        let (step, (rows, at)) = (self.step(change), self.tree_walk(change)?);
        let file = self.section(step, change)?.tree.get(rows[at])?.file?;
        let list = self.files_list(change)?;
        let down = list.offset().y + px(page::tree_row_stands(at).end);
        let down = down.max(px(0.)).min(list.bounds().size.height);
        Some((step, file, list.bounds().origin + point(px(page::TREE_PAD), down)))
    }

    /// The same for the tab in front.
    pub fn tab_under_keys(&self, change: &Change) -> Option<(usize, usize, Point<Pixels>)> {
        let step = self.tab_target(change)?;
        let pane = self.tabs(step, change)?;
        let at = pane.open.iter().position(|f| Some(*f) == pane.active)?;
        let tabs = if self.on_page(change) { self.tab_scroll.get(step)? } else { self.ide.tabs.first()? };
        let tab = tabs.handle.bounds_for_item(at)? + tabs.handle.offset();
        Some((step, pane.active?, tab.bottom_left()))
    }

    /// The keys of a list, in the code.
    pub fn step_code(&self, step: Step, change: &Change) {
        let Some(code) = self.code_handle(change) else { return };
        self.show_editor(change);
        let base = code.0.borrow().base_handle.clone();
        steps(&base, top_of(&code) as f32 * DIFF_ROW_H, DIFF_ROW_H, step);
    }

    /// The same keys on a page of text. One that ends in code goes on into it, as under the wheel, and so does a
    /// commit's message beside its code. Code there that was scrolled already is what is read.
    pub fn step_text(&self, step: Step, change: &Change) {
        let steps_page = |page: &ScrollHandle| steps(page, -f32::from(page.offset().y), PROSE_LINE, step);
        let code = self.code_handle(change).filter(|_| self.on_page(change));
        let Some(code) = code.map(|code| code.0.borrow().base_handle.clone()) else {
            return steps_page(&self.overview);
        };
        // Under a title too long for the window the page scrolls, also a wide one.
        let beside =
            self.message_beside() && !scroll::room(&self.page, px(-1.)) && !scroll::room(&self.page, px(1.));
        let text = if beside { &self.message } else { &self.page };
        let to_end = matches!(step, Step::First | Step::Last);
        let (read, more) = (scroll::room(&code, px(1.)), scroll::room(text, px(-1.)));
        let codes = match beside {
            true => read || step.on() && !more,
            // Only at the page's end is the code in sight.
            false => !more && (step.on() || read),
        };
        if to_end || codes {
            self.step_code(step, change);
        }
        if to_end || !codes {
            steps_page(text);
        }
    }

    /// Opens a folder or goes into it, and into the code of a file. The other way it shuts one, or goes to what it
    /// is in. The path of a file the change has not, which is still to be read, is given back.
    #[must_use]
    pub fn fold_cursor(&mut self, open: bool, change: &Change) -> Option<gpui::SharedString> {
        let (rows, at) = self.tree_walk(change)?;
        let (row, step) = (rows[at], self.step(change));
        let section = self.section(step, change)?;
        let node = section.tree.get(row)?;
        let (folder, span) = (!node.leaf, node.span);
        let folded = self.tabs(step, change).is_some_and(|p| p.folded.contains(&row));
        let parent = page::parent_row(&section.tree, row);
        match (open, folder, folded) {
            (true, true, true) | (false, true, false) => {
                if let Some(pane) = self.pane_mut(step, change) {
                    pane.toggle(row);
                }
            }
            // It is open, so the row after it is the first one in it.
            (true, true, false) if span > 0 => self.land_on(at + 1, &rows, change),
            (true, false, _) => return self.read_row(row, change),
            (false, _, _) => {
                if let Some(next) = parent.and_then(|p| rows.iter().position(|r| *r == p)) {
                    self.land_on(next, &rows, change);
                }
            }
            _ => {}
        }
        None
    }

    /// Enter: a folder opens or shuts, and of a file the code has the keys. Gives back what `fold_cursor` does.
    #[must_use]
    pub fn enter_row(&mut self, change: &Change) -> Option<gpui::SharedString> {
        let (rows, at) = self.tree_walk(change)?;
        let (row, step) = (rows[at], self.step(change));
        let folder = self.section(step, change).and_then(|s| s.tree.get(row)).is_some_and(|n| !n.leaf);
        if !folder {
            return self.read_row(row, change);
        }
        if let Some(pane) = self.pane_mut(step, change) {
            pane.toggle(row);
        }
        None
    }

    /// Into the code of the file at `row`, whose tab may have been closed since the keys came to it.
    fn read_row(&mut self, row: usize, change: &Change) -> Option<gpui::SharedString> {
        let step = self.step(change);
        let node = self.section(step, change)?.tree.get(row)?;
        let Some(file) = node.file else { return Some(node.path.clone()) };
        self.land_file(step, file, change);
        self.stand(Side::Code, change);
        None
    }

    fn land_file(&mut self, step: usize, file: usize, change: &Change) {
        if !self.on_page(change) {
            self.open_ide(file, false);
        } else if self.current_file(change) != Some(file) {
            self.opens(step, file, change);
        }
    }

    fn land_on(&mut self, at: usize, rows: &[usize], change: &Change) {
        let Some(&row) = rows.get(at) else { return };
        let step = self.step(change);
        if let Some(pane) = self.pane_mut(step, change) {
            pane.cursor = Some(row);
        }
        if let Some(files) = self.files_list(change) {
            page::reveal_tree_row(files, at);
        }
        self.show_editor(change);
        if let Some(file) = self.section(step, change).and_then(|s| s.tree.get(row)?.file) {
            self.land_file(step, file, change);
        }
    }

    pub fn tabs_switched(&mut self, change: &Change) {
        if change.is_commit() {
            self.page_model = Arc::new(PageModel::build(change));
            if let (Some(section), Some(pane)) = (self.page_model.sections.first(), self.panes.first_mut()) {
                pane.folded = page::shut_at_first(&section.tree);
                pane.cursor = None;
            }
        }
        self.ide.model = Arc::new(PageModel::of_section(page::change_section(change)));
        let Some(section) = self.ide.model.sections.first() else { return };
        let Some(pane) = self.ide.panes.first_mut() else { return };
        let mine = (std::mem::take(&mut pane.folded), pane.cursor);
        let (mut folded, cursor) = match self.ide.other_tree.replace(mine) {
            Some(kept) => kept,
            None => (page::shut_at_first(&section.tree), None),
        };
        let here = pane.active.and_then(|f| section.tree.iter().position(|n| n.file == Some(f)));
        if let Some(row) = here {
            page::uncover(&section.tree, row, &mut folded);
        }
        pane.folded = folded;
        pane.cursor = here.or(cursor);
        if let (Some(row), Some(files)) = (here, self.ide.files.first()) {
            let shown = page::shown_rows(&section.tree, pane);
            if let Some(at) = shown.iter().position(|r| *r == row) {
                page::reveal_tree_row(files, at);
            }
        }
    }

    pub fn rows_changed(&mut self, change: &Change) {
        self.restruck(change);
        self.ide.model = Arc::new(PageModel::of_section(page::change_section(change)));
        self.page_model = Arc::new(PageModel::build(change));
    }

    /// The rows were laid out anew, with the same lines. What is on the screen stays there, before all `first`.
    pub fn rows_laid(&mut self, change: &Change, before: &[DiffRow], first: Option<usize>) {
        self.laid(change, before, |moved, was, now, (down, seen)| moved.stands(was, now, down, seen, first));
    }

    /// More lines are shown over a hunk, or under one.
    pub fn rows_grown(&mut self, change: &Change, before: &[DiffRow], above: bool) {
        self.laid(change, before, |moved, was, now, (down, seen)| match above {
            true => down + now.len().saturating_sub(was.len()) as f32 * crate::theme::DIFF_ROW_H,
            false => moved.grown_under(was, now, down, seen),
        });
    }

    fn laid(&mut self, change: &Change, before: &[DiffRow], stands: impl Stands) {
        if std::ptr::eq(before, change.rows.as_slice()) {
            return self.rows_changed(change);
        }
        let moved = Moved::laid(before, change);
        let model = PageModel::of_section(page::change_section(change));
        let sections = self.ide.model.sections.iter().zip(&model.sections);
        for ((pane, code), sections) in self.ide.panes.iter_mut().zip(&self.ide.code).zip(sections) {
            places_moved(pane, &moved, sections, code, &stands);
        }
        self.ide.model = Arc::new(model);
        let model = PageModel::build(change);
        let sections = self.page_model.sections.iter().zip(&model.sections);
        for ((pane, code), sections) in self.panes.iter_mut().zip(&self.code_scroll).zip(sections) {
            places_moved(pane, &moved, sections, code, &stands);
        }
        self.page_model = Arc::new(model);
        self.restruck(change);
        self.lit = Arc::new(moved.lit(&self.lit));
    }

    pub fn depth_of(&self, change: &Change, row: usize, step: usize) -> Option<f32> {
        let at = self.showing_rows(step, change)?.iter().position(|r| *r == row)?;
        Some(at as f32 * crate::theme::DIFF_ROW_H)
    }

    pub fn scrolled(&self, change: &Change) -> f32 {
        self.code_handle(change).map_or(0., |code| -f32::from(code.0.borrow().base_handle.offset().y))
    }

    pub fn shift(&self, change: &Change, by: f32) {
        let handle = match (self.files_pane, self.code_handle(change)) {
            (false, _) => self.overview.clone(),
            (true, Some(code)) => code.0.borrow().base_handle.clone(),
            (true, None) => return,
        };
        let at = handle.offset();
        handle.set_offset(point(at.x, (at.y - px(by)).min(px(0.))));
    }

    pub fn rows_refit(&mut self, change: &Change, at: &[usize]) {
        let top = self.showing_rows(0, change).and_then(|r| r.get(self.top_row(change)).copied());
        self.rows_changed(change);
        let lit = self.lit.iter().filter_map(|&r| at.get(r).copied());
        self.lit = Arc::new(lit.flat_map(|r| change.box_rows(r).into_iter().chain([r])).collect());
        let top = top.and_then(|r| at.get(r));
        if let (Some(code), Some(row)) = (self.code_handle(change), top)
            && let Some(ix) = self.showing_rows(0, change).and_then(|r| r.iter().position(|r| r == row))
        {
            code.scroll_to_item_strict(ix, ScrollStrategy::Top);
        }
    }

    pub fn top_row(&self, change: &Change) -> usize {
        self.code_top(0, self.on_page(change))
    }

    /// The rows of the file in front that are seen whole.
    pub fn rows_in_sight(&self, change: &Change) -> std::ops::Range<usize> {
        let top = self.top_row(change);
        let seen = self
            .code_handle(change)
            .map_or(0., |code| f32::from(code.0.borrow().base_handle.bounds().size.height) / DIFF_ROW_H);
        top..top + (seen as usize).max(1)
    }

    /// Scrolls no further than it takes to see a row of the file in front with some more past it.
    pub fn bring_line(&self, at: usize, change: &Change) {
        const PAST: usize = 3;
        let Some(code) = self.code_handle(change) else { return };
        let code = code.0.borrow().base_handle.clone();
        let row = at.saturating_sub(PAST) as f32 * DIFF_ROW_H..(at + 1 + PAST) as f32 * DIFF_ROW_H;
        let end = f32::from(code.max_offset().y);
        hold(&code, |down, seen| murdock_kit::list::bring(row, down, seen).min(end));
    }

    pub fn code_handle(&self, change: &Change) -> Option<UniformListScrollHandle> {
        match self.on_page(change) {
            true => self.code_scroll.first().cloned(),
            false => self.ide.code.first().cloned(),
        }
    }

    pub fn showing_rows(&self, step: usize, change: &Change) -> Option<&[usize]> {
        let file = self.tabs(step, change)?.active?;
        Some(&self.section(step, change)?.files.get(file)?.rows)
    }

    pub fn can_find(&self, step: usize, change: &Change) -> bool {
        self.active_file(step, change).is_some()
    }

    fn active_file(&self, step: usize, change: &Change) -> Option<usize> {
        self.tabs(step, change)?.active
    }

    pub fn find_at(&self, step: usize, change: &Change) -> Option<&Find> {
        match self.on_page(change) {
            true => self.finds.get(step)?.as_ref(),
            false => self.ide.find.as_ref(),
        }
    }

    fn find_mut(&mut self, step: usize, change: &Change) -> Option<&mut Find> {
        match self.on_page(change) {
            true => self.finds.get_mut(step)?.as_mut(),
            false => self.ide.find.as_mut(),
        }
    }

    pub fn open_find(&mut self, step: usize, find: Find, change: &Change) {
        if self.find_at(step, change).is_some() {
            return;
        }
        match self.on_page(change) {
            true => {
                if let Some(slot) = self.finds.get_mut(step) {
                    *slot = Some(find);
                }
            }
            false => self.ide.find = Some(find),
        }
    }

    pub fn close_find(&mut self, step: usize, change: &Change) {
        match self.on_page(change) {
            true => {
                if let Some(slot) = self.finds.get_mut(step) {
                    *slot = None;
                }
            }
            false => self.ide.find = None,
        }
    }

    pub fn find_inputs(&self, change: &Change) -> Vec<(usize, Entity<crate::field::TextField>)> {
        match self.on_page(change) {
            true => self
                .finds
                .iter()
                .enumerate()
                .filter_map(|(step, f)| Some((step, f.as_ref()?.input.clone())))
                .collect(),
            false => self.ide.find.as_ref().map(|f| (0, f.input.clone())).into_iter().collect(),
        }
    }

    pub fn find_lit(&self, change: &Change) -> Vec<Option<crate::find::Lit>> {
        match self.on_page(change) {
            true => self.finds.iter().map(|f| f.as_ref().map(Find::lit)).collect(),
            false => vec![self.ide.find.as_ref().map(Find::lit)],
        }
    }

    /// The open search with the file it is over and the row at the top of the screen.
    fn finding<R>(
        &mut self,
        step: usize,
        change: &Change,
        does: impl FnOnce(&mut Find, Option<crate::find::Over>, usize) -> R,
    ) -> Option<R> {
        let on_page = self.on_page(change);
        let mut find = match on_page {
            true => self.finds.get_mut(step)?.take()?,
            false => self.ide.find.take()?,
        };
        let file = self.active_file(step, change).and_then(|f| self.section(step, change)?.files.get(f));
        let done = does(&mut find, file.map(|f| (&f.path, &f.rows[..])), self.code_top(step, on_page));
        match on_page {
            true => self.finds[step] = Some(find),
            false => self.ide.find = Some(find),
        }
        Some(done)
    }

    pub fn search(&mut self, step: usize, query: &str, change: &Change) -> Option<Hit> {
        self.finding(step, change, |find, over, top| {
            find.hits.search(query, find.opts, over, &change.rows, top)
        })?
    }

    pub fn find_toggle(&mut self, step: usize, opt: crate::find::Opt, change: &Change) -> Option<Hit> {
        let find = self.find_mut(step, change)?;
        find.opts.flip(opt);
        let query = find.hits.query.clone();
        self.search(step, &query, change)
    }

    pub fn find_step(&mut self, step: usize, delta: isize, change: &Change) -> Option<Hit> {
        self.finding(step, change, |find, over, top| {
            let query = find.hits.query.clone();
            find.hits.search(&query, find.opts, over, &change.rows, top);
            find.hits.step(delta, over, &change.rows)
        })?
    }

    pub fn reveal_hit(&mut self, step: usize, hit: &Hit, change: &Change, ch: Pixels) {
        let on_page = self.on_page(change);
        let Some(file) = self.tabs(step, change).and_then(|p| p.active) else { return };
        let Some(block) = self.section(step, change).and_then(|s| s.files.get(file)) else { return };
        let Some(at) = block.rows.iter().position(|r| *r == hit.row) else { return };
        let (code, cell) = self.scrolls(step, change);
        let Some(code) = code.cloned() else { return };
        code.scroll_to_item(at, ScrollStrategy::Center);
        let Some(cell) = cell.cloned() else { return };
        let Some((text, cut)) = change.rows.get(hit.row).and_then(|r| match r {
            DiffRow::Line { text, .. } => Some((text.shown().clone(), text.is_cut())),
            _ => None,
        }) else {
            return;
        };
        let view = match on_page {
            true => {
                page::across(&self.page_model, &self.panes, &self.code_scroll, &self.code_across, step, ch)
            }
            false => page::across(&self.ide.model, &self.ide.panes, &self.ide.code, &self.ide.across, 0, ch),
        }
        .view;
        // The note beside a line that is shown in part stands over the end of the code.
        let note = if cut { ch * NOTE_COLUMNS as f32 } else { px(0.) };
        let start = text.get(..hit.range.start).map_or(0, columns);
        let end = text.get(..hit.range.end).map_or(start, columns);
        cell.set(across_to(cell.get(), ch * start as f32, ch * (end - start) as f32, (view - note).max(ch)));
    }

    fn code_top(&self, step: usize, on_page: bool) -> usize {
        let handle = match on_page {
            true => self.code_scroll.get(step),
            false => self.ide.code.first(),
        };
        handle.map(top_of).unwrap_or(0)
    }

    pub fn scroll_overview(&mut self, ev: &ScrollEvent, line_height: Pixels) {
        self.ide.wheel.scroll(ev, line_height, &self.overview, &[]);
    }

    /// The files of a repository's page under the pointer, else the page beside them.
    pub fn scroll_beside_files(&mut self, ev: &ScrollEvent, line_height: Pixels, ch: Pixels) {
        let files: Vec<Editor> = self.ide.editor(ch).into_iter().collect();
        self.ide.wheel.scroll(ev, line_height, &self.overview, &files);
    }

    pub fn scroll_ide(&mut self, ev: &ScrollEvent, line_height: Pixels, ch: Pixels) {
        let Some(editor) = self.ide.editor(ch) else { return };
        let nowhere = self.ide.nowhere.clone();
        self.ide.wheel.scroll(ev, line_height, &nowhere, &[editor]);
    }
}

/// Scrolls to where `stands` says, of how far down it is and how high.
fn hold(scroll: &ScrollHandle, stands: impl FnOnce(f32, f32) -> f32) {
    let at = scroll.offset();
    let (down, seen) = (-f32::from(at.y), f32::from(scroll.bounds().size.height));
    let to = stands(down, seen);
    if to != down {
        scroll.set_offset(point(at.x, px(-to)));
    }
}

/// How far down a file is to stand, by its rows then and now, how far down it stood, and how much of it is seen.
trait Stands: Fn(&Moved, &[usize], &[usize], (f32, f32)) -> f32 {}
impl<F: Fn(&Moved, &[usize], &[usize], (f32, f32)) -> f32> Stands for F {}

/// Each file of the tabs is put where it is to stand.
fn places_moved(
    pane: &mut StepPane,
    moved: &Moved,
    (was, now): (&page::Section, &page::Section),
    code: &UniformListScrollHandle,
    to: &impl Stands,
) {
    let code = code.0.borrow().base_handle.clone();
    let seen = f32::from(code.bounds().size.height);
    let stands = |file: usize, down: f32| match (
        was.files.get(file),
        moved.file(file).and_then(|file| now.files.get(file)),
    ) {
        (Some(was), Some(now)) => to(moved, &was.rows, &now.rows, (down, seen)),
        _ => down,
    };
    for (file, (at, _)) in pane.kept.iter_mut() {
        at.y = px(-stands(*file, -f32::from(at.y)));
    }
    if let Some(file) = pane.active {
        hold(&code, |down, _| stands(file, down));
    }
}

/// The tabs, with each file at the line it was read to, and the list of files as it was.
fn pane_moved(
    pane: &mut StepPane,
    moved: &Moved,
    (was, now): (&page::Section, &page::Section),
    (code, across, list): (&UniformListScrollHandle, &Cell<Pixels>, &ScrollHandle),
    first: Option<usize>,
) {
    let trees = (&was.tree[..], &now.tree[..]);
    let (folded, cursor) = tree_moved(trees, &pane.folded, pane.cursor, moved);
    tree_stands(list, trees, (&pane.folded, &folded), moved);
    if was.files.is_empty() {
        *pane = StepPane { folded, cursor, ..StepPane::first(now) };
        return;
    }
    let stands = |moved: &Moved, was: &[usize], now: &[usize], (down, seen): (f32, f32)| {
        moved.stands(was, now, down, seen, first)
    };
    places_moved(pane, moved, (was, now), code, &stands);
    let next = pane.carried(moved.files(), |file| moved.file(file));
    if next.active != pane.active.and_then(|file| moved.file(file))
        && let Some(file) = next.active
    {
        let (at, side) = next.kept.get(&file).copied().unwrap_or_default();
        code.0.borrow().base_handle.set_offset(at);
        across.set(side);
    }
    *pane = StepPane { folded, cursor, ..next };
}

type Trees<'a> = (&'a [page::FileRow], &'a [page::FileRow]);

/// The folders folded and the row the keys stand on.
fn tree_moved(
    (was, now): Trees,
    folded: &HashSet<usize>,
    cursor: Option<usize>,
    moved: &Moved,
) -> (HashSet<usize>, Option<usize>) {
    let stands = |row: usize| page::row_moved(was, now, row, |file| moved.file(file));
    let cursor = cursor.and_then(|row| murdock_kit::list::kept(row, was.len(), stands));
    (page::folds_moved(was, now, folded), cursor)
}

/// The row at the top of the list of files stays where it is.
fn tree_stands(
    scroll: &ScrollHandle,
    (was, now): Trees,
    folded: (&HashSet<usize>, &HashSet<usize>),
    moved: &Moved,
) {
    if scroll.offset().y >= px(0.) {
        return;
    }
    let shown = |tree: &[page::FileRow], folded: &HashSet<usize>| {
        page::shown_rows(tree, &StepPane { folded: folded.clone(), ..StepPane::default() })
    };
    let (before, after) = (shown(was, folded.0), shown(now, folded.1));
    hold(scroll, |down, _| {
        let first = before.iter().enumerate().skip_while(|(at, _)| page::tree_row_stands(*at).end <= down);
        let mut there = first.filter_map(|(at, row)| {
            let row = page::row_moved(was, now, *row, |file| moved.file(file))?;
            let to = after.iter().position(|r| *r == row)?;
            Some((down + page::tree_row_stands(to).start - page::tree_row_stands(at).start).max(0.))
        });
        there.next().unwrap_or(down)
    });
}

pub fn across_to(at: Pixels, x: Pixels, w: Pixels, view: Pixels) -> Pixels {
    let air = (view / 4.).min(px(80.));
    let left = -at;
    if x < left {
        return -((x - air).max(px(0.)));
    }
    if x + w > left + view {
        return -((x + w + air - view).max(px(0.)));
    }
    at
}

/// Where `step` takes what is read, from `from` down it: an arrow nudges it, and a page leaves a line of the last one.
pub fn steps(scroll: &ScrollHandle, from: f32, line: f32, step: Step) {
    let (at, end) = (scroll.offset(), f32::from(scroll.max_offset().y));
    let page = (f32::from(scroll.bounds().size.height) - line).max(line);
    let by = if matches!(step, Step::Next | Step::Back) { NUDGE * line } else { page };
    let down = match step {
        Step::First => 0.,
        Step::Last => end,
        _ if step.on() => from + by,
        _ => from - by,
    };
    scroll.set_offset(point(at.x, px(-down.min(end).max(0.))));
}

/// The row at the top of an editor's code. A `uniform_list`'s `logical_scroll_top` is only
/// kept for a list scrolled by item and reads 0 otherwise, so the row is read off the offset:
/// every row of the code is `DIFF_ROW_H` tall.
pub fn top_of(h: &UniformListScrollHandle) -> usize {
    row_at(h.0.borrow().base_handle.offset().y)
}

fn row_at(y: Pixels) -> usize {
    (-f32::from(y) / crate::theme::DIFF_ROW_H).round().max(0.) as usize
}

#[cfg(test)]
mod tests {
    use murdock_core::review::{Scope, parse};

    use super::*;
    use crate::change::tests::local_pr;
    use crate::session::{Docs, DraftDetail};

    const DIFF: &str = "\
diff --git a/dir/a.rs b/dir/a.rs
--- a/dir/a.rs
+++ b/dir/a.rs
@@ -1,2 +1,2 @@
-one
+ONE
 two
diff --git a/b.rs b/b.rs
--- a/b.rs
+++ b/b.rs
@@ -1,1 +1,1 @@
-b
+B
";

    fn change() -> Change {
        Change::from_local_pr(DraftDetail::of(local_pr(), parse(DIFF, Scope::Staged), Docs::default()))
    }

    fn view(change: &Change) -> DiffView {
        let mut view = DiffView::new();
        view.reset(change);
        view.files_pane = true;
        view
    }

    /// The keys of the list of files on paper, which knows of a row only how deep it is and whether it is a file.
    struct Paper {
        rows: Vec<(usize, bool)>,
        shut: HashSet<usize>,
        at: usize,
    }

    impl Paper {
        fn inside(&self, row: usize) -> Option<usize> {
            (0..row).rev().find(|up| self.rows[*up].0 < self.rows[row].0)
        }

        fn shows(&self, row: usize) -> bool {
            std::iter::successors(self.inside(row), |up| self.inside(*up)).all(|up| !self.shut.contains(&up))
        }

        /// Whether the code has the keys now.
        fn hears(&mut self, key: Key) -> bool {
            let (at, folder) = (self.at, !self.rows[self.at].1);
            let shut = self.shut.contains(&at);
            let shown: Vec<usize> = (0..self.rows.len()).filter(|row| self.shows(*row)).collect();
            let next = shown.iter().copied().find(|row| *row > at).unwrap_or(at);
            match key {
                Key::Goes(Step::Next) => self.at = next,
                Key::Goes(Step::First) => self.at = 0,
                Key::Goes(Step::Last) => self.at = *shown.last().unwrap(),
                Key::Goes(_) => self.at = shown.iter().copied().rfind(|row| *row < at).unwrap_or(0),
                Key::Enter | Key::Right if !folder => return true,
                Key::Enter | Key::Right if shut => drop(self.shut.remove(&at)),
                Key::Right => self.at = next,
                Key::Enter => drop(self.shut.insert(at)),
                Key::Left if folder && !shut => drop(self.shut.insert(at)),
                Key::Left => self.at = self.inside(at).unwrap_or(at),
            }
            false
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Key {
        Goes(Step),
        Right,
        Left,
        Enter,
    }

    const KEYS: [Key; 9] = [
        Key::Goes(Step::Next),
        Key::Goes(Step::Next),
        Key::Goes(Step::Back),
        Key::Goes(Step::First),
        Key::Goes(Step::Last),
        Key::Right,
        Key::Left,
        Key::Left,
        Key::Enter,
    ];

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig { cases: 128, failure_persistence: None, ..Default::default() })]

        /// The law: on a commit's page as over the code alone, the keys of the list of files land where the rules
        /// say, fold what they say and go into the code of the file they are on. Each row knows its place in its
        /// folder, which is what is told of it.
        #[test]
        fn the_keys_of_the_list_of_files_do_as_on_paper(
            paths in proptest::collection::btree_set("([abc]/){0,3}[fgh]", 1..9),
            keys in proptest::collection::vec(0..KEYS.len(), 1..30),
            on_page: bool,
        ) {
            let diff: String = paths.iter()
                .map(|p| format!("diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n@@ -1,1 +1,1 @@\n-a\n+b\n"))
                .collect();
            let c = if on_page {
                page::tests::commit_of(&diff)
            } else {
                Change::from_local_pr(DraftDetail::of(local_pr(), parse(&diff, Scope::Staged), Docs::default()))
            };
            let mut view = view(&c);
            view.stand(Side::Tree, &c);
            let tree = view.section(0, &c).unwrap().tree.clone();
            let mut paper = Paper {
                rows: tree.iter().map(|row| (row.depth, row.leaf)).collect(),
                shut: HashSet::new(),
                at: tree.iter().position(|row| row.file == Some(0)).unwrap(),
            };
            for (row, node) in tree.iter().enumerate() {
                let beside: Vec<_> = (0..tree.len()).filter(|other| paper.inside(*other) == paper.inside(row)).collect();
                let place = beside.iter().position(|other| *other == row).unwrap() + 1;
                proptest::prop_assert_eq!(node.among, (place, beside.len()), "{}", node.path);
            }
            for key in keys.into_iter().map(|ix| KEYS[ix]) {
                let unread = match key {
                    Key::Goes(step) => {
                        view.step_tree(step, &c);
                        None
                    }
                    Key::Right => view.fold_cursor(true, &c),
                    Key::Left => view.fold_cursor(false, &c),
                    Key::Enter => view.enter_row(&c),
                };
                proptest::prop_assert_eq!(unread, None, "each is a file of the change");
                let code = paper.hears(key);
                proptest::prop_assert_eq!(view.side() == Side::Code, code, "{:?}", key);
                let (rows, at) = view.tree_walk(&c).unwrap();
                proptest::prop_assert_eq!(rows[at], paper.at, "{:?}", key);
                proptest::prop_assert_eq!(&view.tabs(0, &c).unwrap().folded, &paper.shut, "{:?}", key);
                if let Some(file) = tree[paper.at].file {
                    proptest::prop_assert_eq!(view.current_file(&c), Some(file), "{:?}", key);
                }
                view.stand(Side::Tree, &c);
            }
        }
    }

    #[test]
    fn escape_closes_a_file_from_outside_the_change_and_no_other() {
        let mut c = change();
        let outside = |p: &str| crate::change::Outside::new(None, p, "fn one() {}\n");
        let (one, two) = (c.open_outside(outside("lib/one.rs")), c.open_outside(outside("lib/two.rs")));
        let mut v = view(&c);
        assert_eq!(v.leave_outside(&c), None, "a file of the change stays");
        let before = v.ide.active();
        for f in [one, two] {
            v.reveal(c.file_list[f].row, &c);
        }
        assert_eq!(v.leave_outside(&c).map(|l| (l.closed.file, l.was_opened_over)), Some((two, false)));
        assert_eq!(v.ide.active(), Some(one), "the file read before it, outside the change too");
        assert_eq!(v.leave_outside(&c).map(|l| (l.closed.file, l.was_opened_over)), Some((one, false)));
        assert_eq!(v.ide.active(), before);
        assert_eq!(v.leave_outside(&c), None);
        let first = before.unwrap();
        v.close_file(0, first, &c);
        v.reveal(c.file_list[one].row, &c);
        assert_eq!(v.leave_outside(&c).map(|l| l.was_opened_over), Some(false));
        assert_eq!(v.ide.active(), None);
        v.opens_over("lib/one.rs");
        v.reveal(c.file_list[one].row, &c);
        assert_eq!(v.leave_outside(&c).map(|l| l.was_opened_over), Some(true));
        v.reveal(c.file_list[one].row, &c);
        assert_eq!(v.leave_outside(&c).map(|l| l.was_opened_over), Some(false));
        v.opens_over("lib/one.rs");
        v.reveal(c.file_list[one].row, &c);
        v.reveal(c.file_list[first].row, &c);
        v.reveal(c.file_list[one].row, &c);
        assert_eq!(v.leave_outside(&c).map(|l| l.was_opened_over), Some(false));
        assert_eq!(v.ide.active(), Some(first));
    }

    #[test]
    fn a_change_read_again_under_an_open_view_does_not_take_the_column() {
        let before = change();
        let mut view = view(&before);
        assert_eq!(view.column, Column::Files);
        let landed = change();
        view.reread(&Moved::read(&before, &landed), None);
        assert_eq!(view.column, Column::Files);
    }

    #[test]
    fn a_change_opens_on_its_first_file_and_a_click_in_the_column_opens_any_other() {
        let c = change();
        let mut view = view(&c);
        assert_eq!(view.column, Column::Files);
        assert_eq!(view.current_file(&c), Some(0));
        view.jump(1);
        assert_eq!(view.current_file(&c), Some(1));
        assert_eq!(view.ide.pane().map(|p| p.open.clone()), Some(vec![0, 1]));
    }

    #[test]
    fn the_change_pages_editor_is_the_changes_own_whatever_the_files_pane_holds() {
        let c = change();
        let mut view = view(&c);
        assert_eq!(view.column, Column::Files);
        view.column = Column::Steps;
        assert!(view.on_page(&c), "which is the one place the page is drawn");

        view.files_pane = false;
        assert!(!view.on_page(&c), "the change page reads the change in one editor of its own");
        view.open_file(0, 1, &c);
        assert_eq!(view.ide.pane().map(|p| p.open.clone()), Some(vec![0, 1]));
        assert_eq!(view.current_file(&c), Some(1));
    }

    #[test]
    fn next_file_follows_the_tree_in_one_tab() {
        let diff = ["src/a/x.rs", "tests/t.rs", "src/b/y.rs"]
            .map(|p| format!("diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n@@ -1,1 +1,1 @@\n-a\n+b\n"))
            .concat();
        let c =
            Change::from_local_pr(DraftDetail::of(local_pr(), parse(&diff, Scope::Staged), Docs::default()));
        let path = |f: Option<usize>| f.map(|f| c.file_list[f].path.to_string());
        let mut view = view(&c);
        assert_eq!(path(view.current_file(&c)).as_deref(), Some("src/a/x.rs"));
        view.step_file(1, &c);
        assert_eq!(path(view.current_file(&c)).as_deref(), Some("src/b/y.rs"));
        view.step_file(1, &c);
        assert_eq!(path(view.current_file(&c)).as_deref(), Some("tests/t.rs"));
        view.step_file(-1, &c);
        assert_eq!(path(view.current_file(&c)).as_deref(), Some("src/b/y.rs"));
        assert_eq!(view.ide.pane().map(|p| p.open.len()), Some(1), "one tab walked the change");
        let x = c.file_list.iter().position(|f| f.path.as_ref() == "src/a/x.rs").unwrap();
        view.jump(x);
        view.step_file(1, &c);
        view.step_file(1, &c);
        assert_eq!(path(view.current_file(&c)).as_deref(), Some("tests/t.rs"));
        assert_eq!(view.ide.pane().map(|p| p.open.len()), Some(2));
        view.jump(x);
        view.step_file(1, &c);
        assert_eq!(path(view.current_file(&c)).as_deref(), Some("src/b/y.rs"));
        assert_eq!(view.ide.pane().map(|p| p.open.len()), Some(2), "the passing tab moved on");
    }

    #[test]
    fn a_line_link_over_the_page_shows_the_code() {
        let c = change();
        let mut view = view(&c);
        view.column = Column::Steps;
        assert!(view.on_page(&c));
        let row = c.hunk_rows["b.rs:staged:h1"].start;
        view.show_line(row, &c);
        assert!(!view.on_page(&c), "the page is no longer what is drawn");
        assert_eq!(view.current_file(&c), Some(1));
    }

    #[test]
    fn a_match_off_the_edge_of_the_editor_pushes_the_code_sideways() {
        let (view, w) = (px(400.), px(10.));
        assert_eq!(across_to(px(0.), px(30.), w, view), px(0.));
        assert_eq!(across_to(px(-100.), px(150.), w, view), px(-100.));
        let at = across_to(px(0.), px(500.), w, view);
        assert!(at < px(-110.) && at >= px(-210.), "{at:?}");
        assert!(f32::from(px(500.) + w) <= f32::from(-at + view), "the match is on screen now");
        assert_eq!(across_to(px(-300.), px(20.), w, view), px(0.));
        let at = across_to(px(-300.), px(200.), w, view);
        assert!(at > px(-200.) && at <= px(-120.), "{at:?}");
    }

    #[test]
    fn revealing_a_row_opens_the_file_it_is_in() {
        let c = change();
        let mut view = view(&c);
        let row = c.hunk_rows["b.rs:staged:h1"].start;
        view.reveal(row, &c);
        assert_eq!(view.current_file(&c), Some(1));
        view.reveal(usize::MAX, &c);
        assert_eq!(view.current_file(&c), Some(1));
    }
}
