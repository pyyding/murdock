use super::{
    FileAction, Handler, LineDrag, Load, Main, MenuFor, OrGone, Pane, StepAction,
    code::Strikes,
    tabs::{Closed, Shut},
};
use crate::off::Off;
use crate::{
    change::{Change, DiffRow, Outside, RowAct, ch_w, listed_at},
    diffview::{Column, Side},
    page::{self, PageData, PageHandlers, page_item},
    scroll,
    theme::Theme,
    ui::{Tone, button, empty_state},
};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, CursorStyle, Div, Pixels, Point, ScrollEvent, SharedString, Window,
    div,
};
use murdock_core::config::Config;
use murdock_core::git::Git;
use murdock_kit::{dialog, list::Step};
use std::{collections::HashSet, rc::Rc, sync::Arc};

pub(super) const DIFF_PAD: f32 = 12.;

/// The number of a line, and the text it was counted in: the same file has another where it was pushed to since.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Counted {
    pub no: u32,
    pub of: Text,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Text {
    /// As a page read at this commit has it, or on disk as it is now.
    Page(Option<String>),
    /// What a page of uncommitted work showed of it, with the numbers: nothing else has that text once it is edited.
    Shown(Vec<(u32, SharedString)>),
    /// On disk, in the checkout there.
    Disk(std::path::PathBuf),
}

impl Counted {
    /// Its number in the file `now` as `rev` has it, or that of the line in its place where it is gone. The number it
    /// has where either text cannot be read. `path`: of the file it was counted in.
    pub(super) fn at(&self, path: &str, git: &Git, rev: Option<&str>, now: &str) -> u32 {
        let Ok(now) = git.show_file(rev, now) else { return self.no };
        let read = match &self.of {
            Text::Page(rev) => git.show_file(rev.as_deref(), path).ok(),
            Text::Disk(root) => murdock_core::intel::deps::plain::text(&root.join(path)).ok(),
            Text::Shown(_) => None,
        };
        let (was, at): (Vec<&str>, _) = match (&self.of, &read) {
            (Text::Shown(lines), _) => (
                lines.iter().map(|(_, l)| l.as_ref()).collect(),
                lines.iter().position(|(no, _)| *no == self.no),
            ),
            (_, Some(read)) => (read.lines().collect(), (self.no as usize).checked_sub(1)),
            (_, None) => return self.no,
        };
        let now: Vec<&str> = now.lines().collect();
        let Some(at) = at.filter(|at| *at < was.len()) else { return self.no };
        let (Ok(to) | Err(to)) = murdock_core::text::Moves::of(&was, &now).now(at);
        to.min(now.len().saturating_sub(1)) as u32 + 1
    }
}

impl super::state::OnScreen {
    pub(super) fn fill_pane(&mut self, fill: bool) {
        if self.along_to_a_commit().is_some() && self.front().is_none() {
            self.takes_along.as_mut().into_iter().for_each(|along| along.code = fill);
            return;
        }
        if let Some((c, view)) = self.front()
            && c.is_commit()
        {
            if fill {
                view.ide.panes = view.panes.clone();
                view.ide.code = view.code_scroll.clone();
                view.ide.files = view.files_scroll.clone();
                view.ide.across = view.code_across.clone();
                view.ide.focused = view.focused_ide.is_some();
                view.column = Column::Files;
            } else {
                view.panes = view.ide.panes.clone();
                view.code_scroll = view.ide.code.clone();
                view.files_scroll = view.ide.files.clone();
                view.code_across = view.ide.across.clone();
                view.focused_ide = view.ide.focused.then_some(0);
                view.column = Column::Steps;
            }
            self.set_pane(Pane::Files);
            return;
        }
        if fill {
            if let Some((_, view)) = self.front() {
                if !view.files_pane {
                    view.overview_at = Some(view.overview.offset());
                }
                view.column = Column::Files;
            } else {
                // Its page is not read yet, and is gone back to from its top.
                self.detail_view.overview_at = Some(Point::default());
            }
            self.set_pane(Pane::Files);
            return;
        }
        self.set_pane(Pane::Overview);
        if let Some(at) = self.detail_view.overview_at.take() {
            self.detail_view.overview.set_offset(at);
        }
    }
}

impl crate::app::state::OnScreen {
    /// Takes the person to the code, with nothing of it covered.
    pub(super) fn show_code(&mut self) {
        if self.pane != Pane::Files {
            self.fill_pane(true);
        }
        if self.list_is_over() {
            self.nav.on = None;
        }
    }

    pub(super) fn open_files(&mut self, cx: &mut Context<Main>) {
        self.fill_pane(true);
        crate::frames::notify(cx);
    }
}

/// What stands in the place of the code where there is none.
fn bare_says(c: &Change) -> &'static str {
    if c.is_commit() { "No files changed in this commit" } else { "No files changed" }
}

/// The longest a second press takes to be the other half of a double click.
const TWO_PRESSES: std::time::Duration = std::time::Duration::from_millis(500);

impl Main {
    fn keep_sizes(&mut self, cx: &mut Context<Self>) {
        let (list, width) = page::dragged_sizes();
        let write = move || Config::write_layout(list, width);
        self.save_quietly(Some("layout"), "remembering the layout".into(), write, cx);
    }

    /// Where the person is. An answer that lands once they are elsewhere moves nothing.
    pub(super) fn stands(&self) -> (Option<super::DetailKey>, Pane, bool) {
        (self.reading.detail_key.clone(), self.reading.pane, self.covered())
    }

    /// The branch whose checkout has the files of the page in front.
    pub(super) fn page_branch(&self) -> Option<String> {
        match self.reading.detail_key.as_ref()?.change() {
            super::tabs::ChangeKey::Uncommitted { branch, .. } => Some(branch),
            _ => match self.reading.detail()? {
                Load::Ready(c) => c.branch().map(str::to_string),
                _ => None,
            },
        }
    }

    /// Opens the checkout that the page in front is read from.
    pub(super) fn page_git(&self) -> Option<impl FnOnce() -> anyhow::Result<Git> + Send + use<>> {
        let (session, key) = (self.detail_session()?, self.reading.detail_key.clone()?);
        Some(move || key.git(&session))
    }

    pub(super) fn expand_hunk(&mut self, file: usize, hunk: usize, above: bool, cx: &mut Context<Self>) {
        self.expands(file, cx, move |this, text| this.grow_hunk(file, hunk, above, text));
    }

    /// Reads the whole of a file of the page in front, for `lays` to show more of it.
    fn expands(&mut self, file: usize, cx: &mut Context<Self>, lays: impl FnOnce(&mut Self, &str) + 'static) {
        let Some(git) = self.page_git() else { return };
        let Some(Load::Ready(change)) = self.reading.detail() else { return };
        let Some(src) = &change.source else { return };
        let Some(path) = src.diff.files.get(file).map(|f| f.path.clone()) else { return };
        let rev = src.rev.clone();
        let is = self.is_file(file, &rev, &path);
        cx.spawn(async move |this, cx| {
            let text = cx.background_executor().off(move || git()?.show_file(rev.as_deref(), &path)).await;
            this.update(cx, |this, cx| {
                match text {
                    Ok(_) if !is(this) => return,
                    Ok(text) => lays(this, &text),
                    Err(e) => this.fail(format!("expand failed: {e:#}")),
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// Whether the page in front still has the file there, in the same read of it: a later one may have it
    /// elsewhere, or with other lines.
    fn is_file(&self, file: usize, rev: &Option<String>, path: &str) -> impl Fn(&Self) -> bool + use<> {
        let (key, rev, path) = (self.reading.detail_key.clone(), rev.clone(), path.to_string());
        move |now: &Self| {
            let Some(Load::Ready(c)) = now.reading.detail() else { return false };
            let there = |s: &crate::change::Source| {
                s.rev == rev && s.diff.files.get(file).is_some_and(|f| f.path == path)
            };
            now.reading.detail_key == key && c.source.as_ref().is_some_and(there)
        }
    }

    /// More lines over or under a hunk, of its file's `text`.
    pub(super) fn grow_hunk(&mut self, file: usize, hunk: usize, above: bool, text: &str) {
        let Some((c, view)) = self.reading.front_mut() else { return };
        let before = c.rows.clone();
        if c.expand(file, hunk, above, text) {
            view.rows_grown(c, &before, above);
            self.rows_moved(&before);
        }
    }

    pub(super) fn browse(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some((c, view)) = self.reading.front_mut() else { return };
        if c.browse.on == on {
            return;
        }
        if !on || c.browse.repo.is_some() {
            c.browse.on = on;
            view.tabs_switched(c);
            crate::frames::notify(cx);
            return;
        }
        let Some(git) = self.page_git() else { return };
        let Some(Load::Ready(change)) = self.reading.detail() else { return };
        let rev = change.read_at().map(str::to_string);
        let read = rev.clone();
        let key = self.reading.detail_key.clone();
        cx.spawn(async move |this, cx| {
            let listed = cx.background_executor().off(move || git()?.list_files(rev.as_deref())).await;
            this.update(cx, |this, cx| {
                match listed {
                    Ok(_) if this.reading.detail_key != key => {}
                    // The page was read again meanwhile, at another commit.
                    Ok(_) if this.reading.front().is_some_and(|(c, _)| c.read_at() != read.as_deref()) => {
                        return this.browse(on, cx);
                    }
                    Ok(paths) => {
                        let Some((c, view)) = this.reading.front_mut() else { return };
                        c.browse.repo = Some(Arc::new(paths.into_iter().map(SharedString::from).collect()));
                        c.browse.on = true;
                        view.tabs_switched(c);
                    }
                    Err(e) => this.fail(format!("listing the repository failed: {e:#}")),
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// `line`: of the file as the page has it now.
    pub(super) fn open_path(&mut self, path: String, line: Option<u32>, cx: &mut Context<Self>) {
        let Some(Load::Ready(change)) = self.reading.detail() else { return };
        let of = Text::Page(change.read_at().map(str::to_string));
        self.open_counted(path, line.map(|no| Counted { no, of }), cx);
    }

    /// Opens a file at a line that was found in a text of it, wherever that line stands on the page.
    pub(super) fn open_counted(&mut self, path: String, found: Option<Counted>, cx: &mut Context<Self>) {
        if self.reading.on_repo().is_some() {
            return self.open_in_repo(path, found, cx);
        }
        let Some(Load::Ready(change)) = self.reading.detail() else { return };
        let rev = change.read_at().map(str::to_string);
        let here = Text::Page(rev.clone());
        if let Some(line) = found.clone().filter(|line| line.of != here) {
            let Some(git) = self.page_git() else { return };
            let from = self.stands();
            cx.spawn(async move |this, cx| {
                let (path, no) = cx
                    .background_executor()
                    .off(move || {
                        let no = git().map_or(line.no, |git| line.at(&path, &git, rev.as_deref(), &path));
                        (path, no)
                    })
                    .await;
                this.update(cx, |this, cx| {
                    if this.stands() == from {
                        this.open_counted(path, Some(Counted { no, of: here }), cx);
                    }
                })
                .or_gone();
            })
            .detach();
            return;
        }
        let line = found.as_ref().map(|line| line.no);
        if let Some(file) = change.file_list.iter().position(|f| f.path.as_ref() == path) {
            let row = change.row_at_line(file, line);
            let short = line.is_some() && row == change.file_list[file].row && !change.is_outside(file);
            if !short {
                self.goto_row(row, cx);
                return;
            }
            let Some(git) = self.page_git() else { return };
            self.reading.show_code();
            let from = self.stands();
            let is = self.is_file(file, &rev, &path);
            let asked = path.clone();
            cx.spawn(async move |this, cx| {
                let text =
                    cx.background_executor().off(move || git()?.show_file(rev.as_deref(), &path)).await;
                this.update(cx, |this, cx| {
                    if this.stands() != from {
                        return;
                    }
                    // The page was read again meanwhile.
                    if !is(this) {
                        return this.open_counted(asked, found, cx);
                    }
                    if let Ok(text) = text {
                        this.lay_front(|c| c.expand_all(file, &text));
                    }
                    let Some((c, _)) = this.reading.front() else { return };
                    let row = c.row_at_line(file, line);
                    this.goto_row(row, cx);
                })
                .or_gone();
            })
            .detach();
            return;
        }
        let Some(git) = self.page_git() else { return };
        let from = self.stands();
        let (read_at, asked) = (rev.clone(), path.clone());
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .off(move || {
                    let (git, rev) = (git()?, rev.as_deref());
                    match git.show_file(rev, &path) {
                        Ok(text) => Ok(Some(Outside::new(Some(git.root()), &path, &text))),
                        Err(_)
                            if listed_at(&git, rev)
                                .is_some_and(|all| !all.iter().any(|f| f.as_ref() == path)) =>
                        {
                            Ok(None)
                        }
                        Err(e) => Err(e),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                match read {
                    Ok(_) if this.stands() != from => {}
                    Ok(_) if this.reading.front().is_some_and(|(c, _)| c.read_at() != read_at.as_deref()) => {
                        return this.open_counted(asked, found, cx);
                    }
                    Ok(None) => {
                        let at = read_at.map_or(String::new(), |_| " at the commit this page shows".into());
                        this.answer(format!("{asked} is not in the repository{at}"));
                    }
                    Ok(Some(file)) => {
                        let over_page = this.reading.pane != Pane::Files;
                        if over_page {
                            this.reading.fill_pane(true);
                        }
                        if let Some((_, view)) = this.reading.front()
                            && (over_page || view.column != Column::Files)
                        {
                            view.opens_over(&file.path);
                        }
                        let Some((c, view)) = this.reading.front_mut() else { return };
                        let file = c.open_outside(file);
                        view.rows_changed(c);
                        let row = c.row_at_line(file, line);
                        this.goto_row(row, cx);
                    }
                    Err(e) => this.fail(format!("opening the file failed: {e:#}")),
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// Brings the tab of a file back that the page may not have any more: false where it is open.
    pub(super) fn read_closed(&mut self, file: Shut, cx: &mut Context<Self>) -> bool {
        let Some(key) = self.reading.detail_key.clone() else { return false };
        let Some((change, view)) = self.reading.front() else { return false };
        let there = change.file_called(&file.path, file.base.as_ref());
        if there.is_some_and(|there| view.ide.pane().is_some_and(|p| p.open.contains(&there))) {
            return false;
        }
        let other = there.map(|there| change.file_list[there].path.clone()).or(file.base.clone());
        let rev = change.read_at().map(str::to_string);
        let Some(git) = self.page_git() else { return false };
        let (read_at, asked) = (rev.clone(), file.clone());
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .off(move || {
                    let (git, rev) = (git()?, rev.as_deref());
                    let now = Outside::read(&git, rev, &file.path, other.as_ref(), || listed_at(&git, rev));
                    let no = file.line.map(|line| line.at(&file.counted_in, &git, rev, &now.path));
                    anyhow::Ok((now, no))
                })
                .await;
            this.update(cx, |this, cx| {
                let (now, no) = match read {
                    Ok(read) => read,
                    Err(e) => return this.fail(format!("opening the file failed: {e:#}")),
                };
                let elsewhere = this.reading.detail_key.as_ref() != Some(&key) || this.covered();
                let Some((c, view)) = this.reading.front_mut().filter(|_| !elsewhere) else {
                    return this.remember_closed(Closed::File { key, file: asked });
                };
                // The page was read again meanwhile.
                if c.read_at() != read_at.as_deref() {
                    this.read_closed(asked, cx);
                    return;
                }
                let file = c.open_outside(now);
                view.rows_changed(c);
                let row = c.row_at_line(file, no);
                this.goto_row(row, cx);
                this.reading.detail_view.tab_back(asked.tab.at);
            })
            .or_gone();
        })
        .detach();
        true
    }

    pub(super) fn ide_tabs(&mut self, delta: Option<isize>, cx: &mut Context<Self>) {
        if let Some(Load::Ready(c)) = self.reading.detail()
            && self.editor_filling(c)
        {
            self.reading.detail_view.ide.focused = true;
        }
        let Some((c, view)) = self.reading.front() else { return };
        match delta {
            Some(d) => view.cycle_tab(d, c),
            None => {
                if let Some(closed) = view.close_tab(c) {
                    self.remember_file(closed);
                }
            }
        }
        crate::frames::notify(cx);
    }

    pub(super) fn editor_filling(&self, _: &Change) -> bool {
        self.code_in_front()
            && self.reading.detail_view.column != Column::Steps
            && self.reading.detail_view.ide.pane().is_some_and(|p| p.active.is_some())
    }

    pub(super) fn expand_in_view(&mut self, above: bool, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some((file, hunk)) = self.reading.hunk_in_view(c) else { return };
        self.expand_hunk(file, hunk, above, cx);
    }

    pub(super) fn expand_whole_file(&mut self, cx: &mut Context<Self>) {
        let Some(Load::Ready(change)) = self.reading.detail() else { return };
        let Some(file) = self.reading.detail_view.current_file(change) else { return };
        self.expand_file(file, cx);
    }

    pub(super) fn expand_file(&mut self, file: usize, cx: &mut Context<Self>) {
        self.expands(file, cx, move |this, text| {
            this.lay_front(|c| c.expand_all(file, text));
        });
    }

    pub(super) fn on_step(&self, cx: &mut Context<Self>) -> Handler<StepAction> {
        Arc::new(cx.listener(move |this, act: &StepAction, window, cx| {
            match act {
                StepAction::FindStep(step, delta) => return this.find_step(*step, *delta, cx),
                StepAction::FindClose(step) => return this.close_find(*step, window, cx),
                StepAction::FindToggle(step, opt) => return this.find_toggle(*step, *opt, cx),
                _ => {}
            }
            let Some((c, view)) = this.reading.front() else { return };
            match act {
                StepAction::Fill => this.reading.fill_pane(true),
                StepAction::OpenFile { step, file } => {
                    view.open_file(*step, *file, c);
                    view.press_on(Side::Tree, *step, c);
                }
                StepAction::Browse { whole_repo } => this.browse(*whole_repo, cx),
                StepAction::OpenPath(path) => this.open_path(path.to_string(), None, cx),
                StepAction::CloseFile { step, file } => {
                    if let Some(closed) = view.close_file(*step, *file, c) {
                        this.remember_file(closed);
                    }
                }
                StepAction::ToggleDir { step, row } => view.toggle_dir(*step, *row, c),
                StepAction::PickTab { step, file } => view.pick_tab(*step, *file, c),
                StepAction::MoveTab { step, to } => view.move_tab(*step, *to, c),
                StepAction::Focus(step) => view.press_on(Side::Code, *step, c),
                StepAction::Pressed(_) => view.pressed(),
                StepAction::Grab { grip, at } => this.grab_edge(*grip, *at, cx),
                StepAction::Released { step, inside } => match view.released() {
                    Some(press) if *inside => this.shows_editor_after(press, *step, cx),
                    _ => return,
                },
                StepAction::ResetSize(grip) => {
                    page::reset_size(*grip);
                    this.keep_sizes(cx);
                }
                StepAction::FindStep(..) | StepAction::FindClose(_) | StepAction::FindToggle(..) => {}
            }
            crate::frames::notify(cx);
        }))
    }

    /// Of a page that shows only some of the editor, a press on it brings the rest: once no second press can follow,
    /// which is meant for what the first one was on.
    fn shows_editor_after(&self, press: usize, step: usize, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TWO_PRESSES).await;
            this.update(cx, |this, cx| {
                let Some((c, view)) = this.reading.front() else { return };
                if view.press_was_last(press) && view.focused_ide == Some(step) {
                    view.show_editor(c);
                    crate::frames::notify(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn grab_edge(&mut self, grip: page::Grip, at: (i32, i32), cx: &mut Context<Self>) {
        let view = &self.reading.detail_view;
        let sizes = page::dragged_sizes();
        let width = match grip {
            page::Grip::Width => page::editor_shown(f32::from(view.page.bounds().size.width)),
            page::Grip::FileList => page::explorer_w(),
        };
        let start = (at.0, width as i32);
        let (me, back, kept) = (cx.entity(), cx.entity(), cx.entity());
        let moved = move |to: Point<Pixels>, _: &mut Window, cx: &mut App| {
            let before = page::dragged_sizes();
            let x = f32::from(to.x) as i32;
            match grip {
                page::Grip::FileList => page::resize_explorer(start, x),
                page::Grip::Width => page::resize_editor(start, x),
            }
            if page::dragged_sizes() != before {
                me.update(cx, |_, cx| crate::frames::notify(cx));
            }
        };
        let put_back = move |_: &mut Window, cx: &mut App| {
            page::put_sizes(sizes);
            back.update(cx, |_, cx| crate::frames::notify(cx));
        };
        crate::drag::Carry::new("editor's edge", CursorStyle::ResizeLeftRight, moved)
            .dropped(move |_, cx| kept.update(cx, |this, cx| this.keep_sizes(cx)))
            .begin(put_back);
    }

    /// The page of a commit, which the files on their own take what they share from.
    fn page_data(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> (PageData, PageHandlers) {
        let view = &self.reading.detail_view;
        let handlers = PageHandlers {
            step: self.on_step(cx),
            file: Arc::new(cx.listener(move |this, act: &FileAction, _, cx| {
                match act {
                    FileAction::Expand { file, hunk, above } => this.expand_hunk(*file, *hunk, *above, cx),
                    FileAction::ExpandFile { file } => this.expand_file(*file, cx),
                }
                crate::frames::notify(cx);
            })),
            line: Arc::new(
                cx.listener(|this, row: &usize, window, cx| this.open_composer(Some(*row), window, cx)),
            ),
            resolve: Arc::new(cx.listener(|this, row: &usize, _, cx| this.toggle_resolved(*row, cx))),
            own: Arc::new(cx.listener(|this, &(row, act): &(usize, RowAct), window, cx| {
                this.own_row(row, act, window, cx)
            })),
            drag: Arc::new(cx.listener(|this, act: &LineDrag, window, cx| this.line_drag(*act, window, cx))),
            text: self.on_select(cx),
            menu: self.on_context(cx),
            peek: self.on_peek(cx),
        };
        let room = self.composer_room(c, t, cx);
        let span = self.code.drag.or(self.code.lines).or(room.as_ref().and_then(|r| r.on));
        let pushed = c.pushed(&self.push_view(self.reading.detail_repo().unwrap_or_default(), c));
        let data = PageData {
            model: view.page_model.clone(),
            panes: view.panes.clone(),
            focused: view.focused_ide,
            browsing: c.browse.on,
            on_tabs: self.on_tabs(),
            switch: self.window.switch.clone(),
            tab_scroll: view.tab_scroll.clone(),
            rows: c.rows.clone(),
            row_file: c.row_file.clone(),
            highlights: c.highlights.clone(),
            code_scroll: view.code_scroll.clone(),
            files_scroll: view.files_scroll.clone(),
            code_across: view.code_across.clone(),
            ch: ch_w(cx),
            room,
            films: self.comment_films(c, t, cx),
            span: span.map(|(a, b)| (a.min(b), a.max(b))),
            lit: Arc::new(HashSet::new()),
            struck: view.struck_rows.clone(),
            commentable: c.pr.is_some(),
            expandable: c.source.is_some(),
            fills: false,
            marks: self.commit_marks(),
            bare: bare_says(c),
            in_repo: None,
            at: None,
            answer: None,
            in_tree: self.keys_in_tree(),
            statuses: false,
            sel: self.code.selection,
            finds: view.find_lit(c),
            link: self.code.link_over.clone(),
            pushed,
            page_w: self.reading.page_w,
            message: view.message.clone(),
            // Out of sight it is not laid out, and is higher than the window.
            head_h: Rc::new(std::cell::Cell::new(Pixels::MAX)),
        };
        (data, handlers)
    }

    pub(super) fn render_page(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (data, handlers) = self.page_data(c, t, cx);
        let (data, handlers) = (Rc::new(data), Rc::new(handlers));
        let scrollbar = scroll::bar(t, &self.reading.detail_view.page, scroll::PAGE_BAR);
        let mut culled = self.reading.detail_view.page_culled();
        // What is selected is copied as it is drawn.
        let reads = data.sel.is_some_and(|s| s.column == crate::select::column::COMMIT);
        for (item, gone) in data.model.items.iter().zip(&mut culled) {
            let kept = match item {
                page::PageItem::Ide(step) => data.room.as_ref().is_some_and(|room| room.over.step == *step),
                page::PageItem::Head => reads,
            };
            if kept {
                *gone = None;
            }
        }
        let item = |ix| match culled.get(ix).copied().flatten() {
            Some(h) => div().h(h).flex_shrink_0().into_any_element(),
            None => page_item(t, &data, &handlers, ix),
        };
        let page = div()
            .id("page")
            .flex()
            .flex_col()
            .flex_1()
            .overflow_y_hidden()
            .track_scroll(&self.reading.detail_view.page)
            .children((0..data.model.items.len()).map(item));
        let sheet = div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .rounded(gpui::px(page::IDE_RADIUS))
            .bg(t.editor)
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                this.reading.detail_view.scroll_page(ev, window.line_height(), ch_w(cx));
                cx.stop_propagation();
                crate::frames::notify(cx);
            }))
            .child(div().flex().flex_col().flex_1().min_w_0().child(crate::scroll::page(page)))
            .child(scrollbar);
        div().flex().flex_col().flex_1().min_h_0().child(sheet)
    }

    /// Whether the keyboard stands in the list of files, and on the open one only once a key was pressed.
    fn keys_in_tree(&self) -> Option<bool> {
        (self.reading.detail_view.side() == Side::Tree && self.keys_here()).then_some(self.window.by_keys)
    }

    /// Whether the keyboard stands on the tabs. Space is a space in a field.
    fn on_tabs(&self) -> bool {
        self.reading.detail_view.side() == Side::Tabs && self.keys_here()
    }

    /// The page has the keyboard: no field, no button and nothing over it does.
    pub(super) fn keys_here(&self) -> bool {
        self.window.bare_keys && self.window.on_page && self.top_layer().is_none()
    }

    pub(super) fn change_page(
        &self,
        c: &Change,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (Rc<PageData>, Rc<PageHandlers>) {
        let view = &self.reading.detail_view;
        let (data, handlers) = self.page_data(c, t, cx);
        let data = PageData {
            model: view.ide.model.clone(),
            fills: true,
            in_repo: c.repo.is_some().then(|| page::InRepo {
                front: c.front_in_repo(),
                ground: (self.reading.pane == Pane::Overview).then_some(t.background),
                find: Arc::new(cx.listener(|this, _: &(), window, cx| this.find_in_repo(window, cx))),
            }),
            at: self.line_at(),
            answer: self.answer_in_code(c),
            // Beside a README the keys read the text.
            in_tree: self.keys_in_tree().filter(|_| self.reading.pane == Pane::Files),
            panes: view.ide.panes.clone(),
            focused: view.ide.focused.then_some(0),
            tab_scroll: view.ide.tabs.clone(),
            statuses: true,
            code_scroll: view.ide.code.clone(),
            files_scroll: view.ide.files.clone(),
            code_across: view.ide.across.clone(),
            lit: view.lit.clone(),
            ..data
        };
        (Rc::new(data), Rc::new(handlers))
    }

    pub(super) fn render_diff(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Div {
        let view = &self.reading.detail_view;
        if view.column == Column::Steps {
            return self.render_page(c, t, cx);
        }
        let (data, handlers) = self.change_page(c, t, cx);
        let code = t.code();
        let card = match view.ide.section() {
            Some(s) => page::editor(code, &data, &handlers, s, 0).into_any_element(),
            None => empty_state(t, bare_says(c), None, None).into_any_element(),
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .children(self.choosing_strip(t, cx))
            .child(card)
            .children(self.exact_ask(t, cx))
            .when(!view.struck.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_1()
                        .px_2()
                        .pt_2()
                        .children(self.strike_button(cx))
                        .children(self.cancel_strikes_button(cx)),
                )
            })
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                this.reading.detail_view.scroll_ide(ev, window.line_height(), ch_w(cx));
                cx.stop_propagation();
                crate::frames::notify(cx);
            }))
    }

    pub(super) fn goto_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.reading.show_code();
        let Some((_, view)) = self.reading.front() else { return };
        if view.column == Column::Steps {
            self.reading.fill_pane(true);
        }
        let Some((c, view)) = self.reading.front() else { return };
        view.reveal(row, c);
        crate::frames::notify(cx);
    }

    pub(super) fn strike_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.reading.detail_view.struck.len();
        let (_, _, what) = self.code.strikes.as_ref()?;
        let files = self.reading.detail_view.struck_files();
        let across = match files {
            0 | 1 => String::new(),
            f => format!(" across {f} files"),
        };
        let (label, tip) = match what {
            Strikes::Amend => (
                format!("Amend · {n}"),
                format!("Delete all {n} struck lines{across} and fold them into the branch's last commit"),
            ),
            Strikes::Save => {
                (format!("Save · {n}"), format!("Delete all {n} struck lines{across} from the files"))
            }
        };
        Some(
            button("apply-strikes", label)
                .outlined()
                .small()
                .tone(Tone::Accent)
                .on_code()
                .tooltip(tip)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.apply_strikes(cx)))
                .into_any_element(),
        )
    }

    pub(super) fn cancel_strikes_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.code.strikes.as_ref()?;
        Some(
            button("cancel-strikes", "Cancel")
                .small()
                .on_code()
                .tooltip(format!(
                    "Put every struck line back; {} brings them again",
                    super::pressing("undo-strike")
                ))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_strikes(cx)))
                .into_any_element(),
        )
    }
}

/// The way round by Tab. Between the list of files and the code it goes there and back; the other way it goes from the
/// file tabs over Changes and Files to the buttons of the page.
impl Main {
    fn on_switch(&self, window: &Window) -> bool {
        self.code_in_front() && self.window.switch.is_focused(window)
    }

    pub(super) fn go_on_by_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lists = self.reading.front().is_some_and(|(c, view)| view.has_files(c));
        if lists && self.on_switch(window) && dialog::top(window).is_none() {
            self.leave_control(window, cx);
            self.reading.keys_to(Side::Tree);
            crate::frames::notify(cx);
        } else if !self.reads_code(window) || !self.swap_pane(cx) {
            dialog::step(false, window, cx);
        }
    }

    pub(super) fn go_back_by_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reads_code(window) {
            if self.reading.stand_on_tabs(cx) {
                return;
            }
            // A page that has no such switch, or not in sight, has other buttons before its code.
            if self.window.switch.is_rendered(window) {
                window.focus(&self.window.switch, cx);
                return crate::frames::notify(cx);
            }
        }
        if self.on_switch(window) {
            self.reading.detail_view.rest();
        }
        dialog::step(true, window, cx);
    }

    /// An arrow to either side: along what stands side by side, and in the list of files into a folder and out of it.
    pub(super) fn go_aside(&mut self, on: bool, window: &Window, cx: &mut Context<Self>) {
        match self.on_switch(window) {
            true => self.browse(on, cx),
            false => self.reading.go_aside(on, cx),
        }
    }

    /// The menu a right press on the file raises, for the keyboard.
    pub(super) fn menu_of_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.reads_code(window) {
            return;
        }
        let Some((c, view)) = self.reading.front() else { return };
        let on = match view.side() {
            Side::Tree => view.row_under_keys(c),
            Side::Tabs => view.tab_under_keys(c),
            Side::Page | Side::Code => None,
        };
        if let Some((step, file, at)) = on {
            let items = self.menu_items(MenuFor::StepFile(step, file));
            self.raise_menu(at, items, window, cx);
        }
    }
}

impl super::state::OnScreen {
    pub(super) fn keys_to(&mut self, side: Side) {
        if let Some((c, view)) = self.front() {
            view.stand(side, c);
        }
    }

    pub(super) fn rows_in_front(&self, c: &Change) -> &[usize] {
        let view = &self.detail_view;
        view.showing_rows(0, c).unwrap_or_default()
    }

    pub(super) fn hunk_in_view(&self, c: &Change) -> Option<(usize, usize)> {
        let top = self.detail_view.top_row(c);
        let heading = |(at, row): (usize, &usize)| match c.rows.get(*row) {
            Some(DiffRow::Hunk { file, hunk, .. }) => Some((at, (*file, *hunk))),
            _ => None,
        };
        let mut headings = self.rows_in_front(c).iter().enumerate().filter_map(heading);
        let first = headings.next()?;
        Some(headings.take_while(|(at, _)| *at <= top).last().unwrap_or(first).1)
    }

    /// Whether there is a list of files and code to go to.
    pub(super) fn swap_pane(&mut self, cx: &mut Context<Main>) -> bool {
        let Some((c, view)) = self.front().filter(|(c, view)| view.has_files(c)) else { return false };
        let to = match view.side() {
            Side::Tree | Side::Tabs => Side::Code,
            Side::Page | Side::Code => Side::Tree,
        };
        view.stand(to, c);
        crate::frames::notify(cx);
        true
    }

    /// Whether there are tabs, and the keyboard was not on them already.
    pub(super) fn stand_on_tabs(&mut self, cx: &mut Context<Main>) -> bool {
        let Some((c, view)) = self.front() else { return false };
        if view.side() == Side::Tabs || !view.has_open(c) {
            return false;
        }
        view.stand(Side::Tabs, c);
        crate::frames::notify(cx);
        true
    }

    pub(super) fn go_aside(&mut self, on: bool, cx: &mut Context<Main>) {
        let Some((c, view)) = self.front() else { return };
        match view.side() {
            Side::Tabs => view.step_tab(if on { 1 } else { -1 }, c),
            _ => return self.fold_here(on, cx),
        }
        crate::frames::notify(cx);
    }

    pub(super) fn step_tree(&mut self, step: Step, cx: &mut Context<Main>) {
        let Some((c, view)) = self.front() else { return };
        view.step_tree(step, c);
        crate::frames::notify(cx);
    }

    pub(super) fn step_code(&mut self, step: Step, cx: &mut Context<Main>) {
        let Some((c, view)) = self.front() else { return };
        view.step_code(step, c);
        crate::frames::notify(cx);
    }

    pub(super) fn step_text(&mut self, step: Step, cx: &mut Context<Main>) {
        let Some((c, view)) = self.front() else { return };
        view.step_text(step, c);
        crate::frames::notify(cx);
    }

    pub(super) fn fold_here(&mut self, open: bool, cx: &mut Context<Main>) {
        let Some((c, view)) = self.front() else { return };
        if view.side() == Side::Tree {
            let unread = view.fold_cursor(open, c);
            self.reads(unread, cx);
        }
    }

    pub(super) fn toggle_here(&mut self, cx: &mut Context<Main>) {
        let Some((c, view)) = self.front() else { return };
        if view.side() == Side::Tree {
            let unread = view.enter_row(c);
            self.reads(unread, cx);
        }
    }

    /// Opens the file at `unread`, which the list of files has and the change has not.
    fn reads(&mut self, unread: Option<SharedString>, cx: &mut Context<Main>) {
        if let Some(path) = unread {
            // On a repository's page the file is a page of its own, and the keys go through the list there.
            if self.on_repo().is_none() {
                self.keys_to(Side::Code);
            }
            let main = cx.entity().downgrade();
            cx.defer(move |cx| {
                main.update(cx, |main, cx| main.open_path(path.to_string(), None, cx)).ok();
            });
        }
        crate::frames::notify(cx);
    }

    pub(super) fn step_file(&mut self, delta: isize, cx: &mut Context<Main>) {
        let Some((c, view)) = self.front() else { return };
        view.step_file(delta, c);
        crate::frames::notify(cx);
    }

    pub(super) fn show_pane(&mut self, pane: Pane, cx: &mut Context<Main>) {
        self.set_pane(pane);
        crate::frames::notify(cx);
    }

    pub(super) fn light_box(&mut self, row: usize, cx: &mut Context<Main>) {
        let Some((c, view)) = self.front() else { return };
        let rows = c.box_rows(row);
        view.lit = Arc::new(rows.into_iter().collect());
        crate::frames::notify(cx);
    }

    pub(super) fn jump_to_top(&mut self, cx: &mut Context<Main>) {
        self.detail_view.overview.scroll_to_top_of_item(0);
        crate::frames::notify(cx);
    }
}
