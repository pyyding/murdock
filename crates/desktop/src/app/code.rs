use super::diff::{Counted, Text};
use super::menu::MenuAct;
use super::undo;
use super::{Handler, LineDrag, Load, Main, OrGone, Pane, plural, tabs::DetailKey};
use crate::diffview::Side;
use crate::off::Off;
use crate::popup::Popup;
use crate::{
    Copy, SelectAll,
    change::{Change, DiffRow, ch_w, row_said, rows_said_with},
    field::{InputEvent, TextField},
    find::Find,
    moved::Moved,
    peek,
    select::{self, Column, Place, Selection, Spot, Words},
};
use gpui::prelude::*;
use gpui::{App, Context, Pixels, Point, ScrollStrategy, SharedString, Window};
use murdock_core::git::Git;
use murdock_core::intel::click::{Click, First, Patience, Pressed};
use murdock_core::intel::deps::library;
use murdock_core::intel::peek as intel_peek;
use murdock_core::intel::shortcuts::{Lead, Shortcuts};
use murdock_core::review::LineKind;
use murdock_core::{intel::index::Index, review::edit, trace::timed};
use std::{ops::Range, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Strikes {
    Save,
    Amend,
}

/// A longer selection is no word to look for.
const SEED_MOST: usize = 1000;

fn is_line(c: &Change, row: usize) -> bool {
    matches!(c.rows.get(row), Some(DiffRow::Line { .. }))
}

fn path_around(text: &str, at: Range<usize>) -> Option<&str> {
    let pathish = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '@' | '~');
    let start = text[..at.start]
        .char_indices()
        .rev()
        .take_while(|(_, c)| pathish(*c))
        .last()
        .map_or(at.start, |(i, _)| i);
    let end =
        text[at.end..].char_indices().find(|(_, c)| !pathish(*c)).map_or(text.len(), |(i, _)| at.end + i);
    // `'#/lib/x'`, but not the place in `notes.md#top`.
    let hash = text[..start].strip_suffix('#').is_some_and(|before| before.ends_with(['\'', '"', '`']));
    let start = if hash { start - 1 } else { start };
    let token = text[start..end].trim_end_matches('.');
    let named = token.trim_start_matches('.');
    // `.github/x` and `../x` keep their dots, `...rest` and `0..n` do not.
    let token = match token.len() - named.len() {
        0 | 1 => token,
        2 if named.starts_with('/') => token,
        _ => named,
    };
    let is_call = token.starts_with('.') && !token.contains('/') && text[end..].starts_with('(');
    (!is_call && (token.contains('/') || token.contains('.'))).then_some(token)
}

fn file_named<'a>(token: &str, from: Option<&str>, files: impl Iterator<Item = &'a str>) -> Option<usize> {
    let files: Vec<&str> = files.collect();
    let names = |path: &str, want: &str| {
        path == want
            || path.strip_prefix(want).is_some_and(|rest| {
                let rest = rest.strip_prefix("/index").unwrap_or(rest);
                rest.starts_with('.') && !rest.contains('/')
            })
    };
    let pick = |found: Vec<usize>| -> Option<usize> {
        match found.as_slice() {
            [] => None,
            [one] => Some(*one),
            many => {
                let ext = from.and_then(|f| f.rsplit_once('.')).map(|(_, e)| e)?;
                let same: Vec<usize> = many
                    .iter()
                    .copied()
                    .filter(|&i| files[i].rsplit_once('.').is_some_and(|(_, e)| e == ext))
                    .collect();
                match same.as_slice() {
                    [one] => Some(*one),
                    _ => None,
                }
            }
        }
    };
    if let (Some(from), true) = (from, token.starts_with("./") || token.starts_with("../")) {
        let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
        if let Some(want) = murdock_core::text::join(folder, token) {
            let found: Vec<usize> = (0..files.len()).filter(|&i| names(files[i], &want)).collect();
            if let Some(one) = pick(found) {
                return Some(one);
            }
        }
    }
    let wanted: Vec<&str> = token.split('/').filter(|p| !matches!(*p, "" | "." | ".." | "@" | "~")).collect();
    if wanted.is_empty() {
        return None;
    }
    let tail = wanted.join("/");
    let found: Vec<usize> = (0..files.len())
        .filter(|&i| {
            let path = files[i];
            path.match_indices(&tail)
                .any(|(at, _)| (at == 0 || path.as_bytes()[at - 1] == b'/') && names(&path[at..], &tail))
        })
        .collect();
    pick(found)
}

impl peek::Peek {
    /// A line of where it is used, which was read from the files on disk.
    fn counted(&self, no: u32) -> Option<Counted> {
        Some(Counted { no, of: Text::Disk(self.git.as_ref()?.root().to_path_buf()) })
    }

    /// The line of a declaration, in the text it was read in.
    fn declared(&self, d: &intel_peek::Declaration) -> Option<Counted> {
        match &d.rev {
            Some(rev) => Some(Counted { no: d.line, of: Text::Page(Some(rev.clone())) }),
            None => self.counted(d.line),
        }
    }
}

/// Where the file at `path` has the place that was pressed on a page read at `rev`, as it is on disk now.
fn pressed_at(
    git: &Git,
    rev: Option<String>,
    path: &str,
    spot: Option<&intel_peek::Spot>,
    line: Option<u32>,
) -> Option<peek::At> {
    let text = git.show_file(None, path).ok()?;
    let line = line.map(|no| Counted { no, of: Text::Page(rev) }.at(path, git, None, path));
    let same = |spot: &&intel_peek::Spot| {
        let at = line.and_then(|no| text.lines().nth(no as usize - 1));
        at == Some(spot.text.trim_end_matches('\r'))
    };
    let column = spot.filter(same).and_then(|spot| spot.text.get(..spot.column as usize));
    let column = column.map(|before| before.chars().count() as u32 + 1);
    Some(peek::At { path: path.to_string(), line, column })
}

pub(super) fn log_peek(what: &str, found: &[intel_peek::Declaration]) {
    for (i, d) in found.iter().enumerate() {
        tracing::info!(
            target: "murdock::ui",
            "  peek {what} #{i} {} {} {}:{} — {}",
            d.kind.label(),
            d.qualified,
            d.path,
            d.line,
            d.why.label()
        );
    }
}

const NOT_TO_STRIKE: &str =
    "nothing here can be struck out: the branch is checked out nowhere, or is not ours";

impl Main {
    pub(super) fn line_drag(&mut self, act: LineDrag, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            LineDrag::Start { ix, extend, write } => {
                let picked = self.picked_run(extend).filter(|(a, _)| self.same_file(*a, ix));
                let from = picked.filter(|_| extend).map_or(ix, |(a, b)| if ix < a { b } else { a });
                self.code.before = (self.code.selection, self.code.lines.take());
                self.code.at = None;
                self.code.hovered_line = Some(ix);
                self.code.drag = Some((from, ix));
                self.code.writes = write;
                self.code.among = picked.filter(|&(a, b)| write && !extend && (a..=b).contains(&ix));
                crate::frames::notify(cx);
            }
            LineDrag::Over { ix, pressed } => {
                if !pressed {
                    self.code.hovered_line = Some(ix);
                }
                let Some((start, end)) = self.code.drag else { return };
                if !pressed {
                    self.finish_drag(window, cx);
                    return;
                }
                if ix == end {
                    return;
                }
                if self.same_file(start, ix) {
                    self.code.drag = Some((start, ix));
                    crate::frames::notify(cx);
                }
            }
            LineDrag::End => self.finish_drag(window, cx),
            LineDrag::Stop => {
                (self.code.drag, self.code.among) = (None, None);
                (self.code.selection, self.code.lines) = self.code.before;
                crate::frames::notify(cx);
            }
        }
    }

    fn picked_run(&self, on: bool) -> Option<(usize, usize)> {
        let writing = || {
            let Some(Load::Ready(c)) = self.reading.detail() else { return None };
            c.written_on(c.room()?)
        };
        let selected = || self.code.selected_rows().filter(|(a, b)| a < b);
        self.code.lines.or_else(selected).or_else(|| writing().filter(|_| on))
    }

    fn same_file(&self, a: usize, b: usize) -> bool {
        let Some(Load::Ready(c)) = self.reading.detail() else { return false };
        let file = |r: usize| {
            c.rows.get(r).filter(|r| matches!(r, DiffRow::Line { .. }))?;
            c.row_file.get(r).copied().flatten()
        };
        file(a).is_some() && file(a) == file(b)
    }

    pub(super) fn finish_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((start, at)) = self.code.drag.take() else { return };
        crate::frames::notify(cx);
        let among = self.code.among.take();
        let picked = among.is_some() || start != at;
        let (a, b) = match among {
            Some(run) if start == at => run,
            _ => (start.min(at), start.max(at)),
        };
        if self.code.writes {
            return self.comment_on(a, b, picked, window, cx);
        }
        let items = self.line_items(a, b);
        if items.is_empty() {
            return;
        }
        self.code.lines = Some((a, b));
        // by hand: lines picked in the gutter, and the menu is where the picking ended, clear of the
        // line numbers under the pointer, where a press with ⇧ picks the last line.
        let at = window.mouse_position() + gpui::point(gpui::px(24.), gpui::px(0.));
        self.raise_menu(at, items, window, cx);
    }

    /// The keys walk the lines of the code.
    pub(super) fn keys_in_code(&self) -> bool {
        let view = &self.reading.detail_view;
        self.code_in_front()
            && view.side() == Side::Code
            && !self.reading.in_threads()
            && matches!(self.reading.detail(), Some(Load::Ready(c)) if !view.on_page(c))
    }

    /// The line the keys are on, while that shows.
    pub(super) fn line_at(&self) -> Option<usize> {
        self.code.at.filter(|_| self.keys_in_code() && self.keys_here())
    }

    /// The lines that Delete takes out.
    pub(super) fn strike_target(&self) -> Option<(usize, usize)> {
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        self.code.strike_target(self.line_at().filter(|_| self.line_in_sight(c).is_some()))
    }

    /// Where the keys go on from, among the rows of the file: the line they are on, else the one that was pressed.
    /// None where neither is in sight.
    fn line_in_sight(&self, c: &Change) -> Option<usize> {
        let sight = self.reading.detail_view.rows_in_sight(c);
        let rows = self.reading.rows_in_front(c);
        let picked = || self.code.lines.or_else(|| self.code.selected_rows()).map(|(_, end)| end);
        let on = self.code.at.or_else(picked)?;
        rows.iter().position(|row| *row == on).filter(|at| sight.contains(at))
    }

    /// The keys are on a line that is in sight: the one they were on, or the first.
    pub(super) fn stand_on_line(&mut self) -> Option<usize> {
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let rows = self.reading.rows_in_front(c);
        let top = self.reading.detail_view.rows_in_sight(c).start;
        let first = || (top..rows.len()).find(|at| is_line(c, rows[*at]));
        self.code.at = self.line_in_sight(c).or_else(first).map(|at| rows[at]);
        self.code.at
    }

    pub(super) fn step_line(&mut self, on: bool, picks: bool, cx: &mut Context<Self>) {
        crate::frames::notify(cx);
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let (rows, view) = (self.reading.rows_in_front(c), &self.reading.detail_view);
        let from = self.line_in_sight(c);
        if from.is_none() && !picks {
            self.code.lines = None;
            self.stand_on_line();
            return;
        }
        let first = || (view.rows_in_sight(c).start..rows.len()).find(|at| is_line(c, rows[*at]));
        let Some(from) = from.or_else(first) else { return };
        let next = match on {
            true => (from + 1..rows.len()).find(|at| is_line(c, rows[*at])),
            false => (0..from).rev().find(|at| is_line(c, rows[*at])),
        };
        let to = next.unwrap_or(from);
        view.bring_line(to, c);
        let (from, to) = (rows[from], rows[to]);
        let other = self.code.lines.and_then(|(a, b)| match from {
            _ if from == a => Some(b),
            _ if from == b => Some(a),
            _ => None,
        });
        let start = other.unwrap_or(from);
        self.code.lines = (picks && start != to).then(|| (start.min(to), start.max(to)));
        (self.code.at, self.code.hovered_line) = (Some(to), None);
        self.drop_selection();
    }

    /// The key that comments: on the lines picked, else on the one the keys are on. On a page it is of the change.
    pub(super) fn comment_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.covered() {
            return;
        }
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        if c.pr.is_none() {
            self.answer("Comments need a pull request on the host");
            return crate::frames::notify(cx);
        }
        if !self.code_in_front() {
            self.reading.set_pane(Pane::Overview);
            return self.open_composer(None, window, cx);
        }
        let picked = self.picked_run(false).filter(|(a, b)| self.same_file(*a, *b));
        let Some((a, b)) = picked.or_else(|| self.stand_on_line().map(|at| (at, at))) else { return };
        self.reading.keys_to(Side::Code);
        (self.code.lines, self.code.at) = (None, Some(b));
        self.comment_on(a, b, picked.is_some(), window, cx);
    }

    /// Whether there was anywhere to go to.
    pub(super) fn swap_pane(&mut self, cx: &mut Context<Self>) -> bool {
        let swapped = self.reading.swap_pane(cx);
        if self.keys_in_code() {
            self.stand_on_line();
        }
        swapped
    }

    /// The code of the page in front, which a key for the code opens. Whether it was open.
    fn opens_code(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.code_in_front();
        if !open && !self.covered() && matches!(self.reading.detail(), Some(Load::Ready(_))) {
            self.reading.open_files(cx);
        }
        open
    }

    pub(super) fn step_file(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.opens_code(cx) {
            self.reading.step_file(delta, cx);
        }
    }

    /// To the first changed line of the next hunk, or of the one before.
    pub(super) fn step_hunk(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.opens_code(cx);
        if !self.code_in_front() {
            return;
        }
        crate::frames::notify(cx);
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let (rows, view) = (self.reading.rows_in_front(c), &self.reading.detail_view);
        let changed = |at: &usize| matches!(c.rows.get(rows[*at]), Some(DiffRow::Line { kind, .. }) if *kind != LineKind::Context);
        let stops = c.stops(rows).into_iter().map(|at| (at, (at..rows.len()).find(changed).unwrap_or(at)));
        let stops: Vec<(usize, usize)> = stops.collect();
        let sight = view.rows_in_sight(c);
        // A thread over it may put the line gone to below the fold.
        let gone_to = || {
            let mut near = stops.iter().filter(|(at, _)| sight.contains(at));
            near.find(|(_, line)| Some(rows[*line]) == self.code.at).map(|(_, line)| *line)
        };
        let from = self.line_in_sight(c).or_else(gone_to);
        let to = match delta > 0 {
            true => stops.iter().find(|(_, line)| from.map_or(*line >= sight.start, |from| *line > from)),
            false => stops.iter().rev().find(|(_, line)| *line < from.unwrap_or(sight.start)),
        };
        let Some(&(at, line)) = to else { return };
        let line = rows[line];
        if let Some(handle) = view.code_handle(c) {
            handle.scroll_to_item_strict(at, ScrollStrategy::Top);
        }
        self.reading.keys_to(Side::Code);
        (self.code.lines, self.code.at, self.code.hovered_line) = (None, Some(line), None);
        self.drop_selection();
    }

    pub(super) fn strikes_for(&self, d: &Change) -> Option<(usize, String, Strikes)> {
        let (repo, branch, what) = match self.reading.detail_key.as_ref()? {
            DetailKey::Uncommitted { repo, branch } => (*repo, branch.clone(), Strikes::Save),
            DetailKey::Draft { repo, branch, .. } => (*repo, branch.clone(), Strikes::Amend),
            DetailKey::Pr { repo, .. } => {
                let pr = d.pr.as_ref().filter(|p| p.author_is_me)?;
                (*repo, pr.source_branch.clone(), Strikes::Amend)
            }
            DetailKey::Commit { .. }
            | DetailKey::Tag { .. }
            | DetailKey::Repo { .. }
            | DetailKey::Kind { .. } => return None,
        };
        let session = self.repos.session(repo)?;
        let held = session.checked_out().into_iter().any(|(b, _)| b == branch);
        held.then_some((repo, branch, what))
    }

    pub(super) fn strike_picked(&mut self, cx: &mut Context<Self>) {
        if self.delete_picked_picture(cx) {
            return;
        }
        match self.strike_target() {
            Some((a, b)) => self.strike_lines(a, b, cx),
            None if !self.code_in_front() => self.answer("lines are struck out in the code, not here"),
            None if self.code.strikes.is_none() => self.answer(NOT_TO_STRIKE),
            None => self.answer("point at a line, select it, or pick it in the gutter, then press delete"),
        }
    }

    pub(super) fn strike_lines(&mut self, a: usize, b: usize, cx: &mut Context<Self>) {
        if self.code.strikes.is_none() {
            self.answer(NOT_TO_STRIKE);
            return;
        }
        let moved = match self.reading.front() {
            Some((c, view)) => view.toggle_strike(c, a, b),
            None => 0,
        };
        match moved {
            0 => self.answer("nothing in that run is a line of the file: a removed line is already gone"),
            n => {
                self.code.lines = None;
                self.drop_selection();
                self.editing.discarding = false;
                let files = self.reading.detail_view.struck_files();
                let total = self.reading.detail_view.struck.len();
                self.note(match files {
                    0 | 1 => format!("{n} line{} struck out", plural(n)),
                    f => format!("{n} line{} struck out — {total} in {f} files", plural(n)),
                });
            }
        }
        crate::frames::notify(cx);
    }

    pub(super) fn step_strikes(&mut self, forward: bool, cx: &mut Context<Self>) {
        let shown = self.code_in_front();
        let moved = match self.reading.front() {
            Some(_) if !shown => return self.answer("undo and redo are for struck lines, in the code"),
            Some((c, view)) => match forward {
                true => view.redo_strike(c),
                false => view.undo_strike(c),
            },
            None => return,
        };
        match (moved, forward) {
            (Some(n), true) => self.note(format!("{n} line{} struck out again", plural(n))),
            (Some(n), false) => self.note(format!("{n} line{} back", plural(n))),
            (None, true) => self.answer("nothing to strike out again"),
            (None, false) => self.answer("nothing to take back"),
        }
        self.editing.discarding = false;
        crate::frames::notify(cx);
    }

    pub(super) fn cancel_strikes(&mut self, cx: &mut Context<Self>) {
        let moved = match self.reading.front() {
            Some((c, view)) => view.cancel_strikes(c),
            None => return,
        };
        if moved > 0 {
            self.editing.discarding = false;
            self.note(format!("{moved} line{} back", plural(moved)));
        }
        crate::frames::notify(cx);
    }

    pub(super) fn apply_strikes(&mut self, cx: &mut Context<Self>) {
        let Some((repo, branch, what)) = self.code.strikes.clone() else { return };
        let picks = self.reading.detail_view.picks();
        if picks.is_empty() {
            return;
        }
        let built = {
            let Some(Load::Ready(c)) = self.reading.detail() else { return };
            let Some(source) = c.source.as_ref() else { return };
            edit::delete_patch(&source.diff, &picks)
        };
        let patch = match built {
            Ok(patch) => patch,
            Err(e) => return self.fail(format!("the struck lines no longer fit the diff: {e:#}")),
        };
        let Some(session) = self.repos.session(repo) else { return };
        let n = picks.len();
        self.note(format!("deleting {n} line{}…", plural(n)));
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let (done, back) = cx
                .background_executor()
                .off(move || {
                    let strike = || {
                        // Never `git_for`: the clone may have the same lines on another branch.
                        let at = session.checkout_of(&branch);
                        let at = at.ok_or_else(|| format!("{branch} is not checked out any more"))?;
                        let git = Git::open(&at).map_err(|e| format!("no checkout of {branch}: {e:#}"))?;
                        let done = match what {
                            Strikes::Amend => {
                                undo::recorded(&git, format!("strike lines from {branch}"), |git| {
                                    murdock_core::stack::amend(git, &branch, &patch)
                                })
                                .map(|sha| {
                                    format!(
                                        "{n} line{} gone, folded into {}",
                                        plural(n),
                                        murdock_core::forge::artifacts::short(&sha)
                                    )
                                })
                            }
                            Strikes::Save => {
                                git.apply_worktree(&patch).map(|()| format!("{n} line{} deleted", plural(n)))
                            }
                        };
                        done.map_err(|e| format!("could not delete the struck lines: {e:#}"))
                    };
                    (strike(), undo::way_back())
                })
                .await;
            this.update(cx, |this, cx| {
                this.running.way_back = back.map(|entry| (repo, entry));
                match done {
                    Ok(said) => {
                        this.reading.detail_view.forget_strikes();
                        this.editing.discarding = false;
                        this.said_done(repo, said, None, cx);
                        this.reload_detail(cx);
                    }
                    Err(e) => this.fail(e),
                }
                this.running.way_back = None;
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn on_select(&self, cx: &mut Context<Self>) -> Handler<select::Drag> {
        Arc::new(cx.listener(|this, act: &select::Drag, window, cx| {
            match *act {
                select::Drag::Menu(column, spot, at) => {
                    let text = spot.and_then(|spot| this.paragraph(column, spot));
                    let copy = copy_of(None, text.as_deref());
                    let copy =
                        copy.map(|(what, text)| ("Copy".into(), MenuAct::Copy { what: what.into(), text }));
                    return this.raise_menu(at, copy.into_iter().collect(), window, cx);
                }
                select::Drag::Press(column, at, clicks) => {
                    // The line that three presses take may go on after what is read of it.
                    let clicks = if this.is_still_read(column) { clicks.min(2) } else { clicks };
                    let near = this.said_with(column, at.at);
                    (this.code.lines, this.code.at) = (None, None);
                    this.code.selection = Some(Selection::press(column, at, clicks, &near));
                }
                select::Drag::Extend(column, at) => {
                    let near = this.said_with(column, at.at);
                    this.code.lines = None;
                    let kept = this.code.selection.filter(|s| s.column == column);
                    let mut sel = kept.unwrap_or_else(|| Selection::press(column, at, 1, &near));
                    sel.extend(at, &near);
                    sel.dragging = true;
                    this.code.selection = Some(sel);
                }
                select::Drag::To(column, at) => {
                    let near = this.said_with(column, at.at);
                    let held = this.code.selection.as_mut().filter(|s| s.dragging && s.column == column);
                    let Some(sel) = held else { return };
                    sel.extend(at, &near);
                }
                select::Drag::End => {
                    let held = this.code.selection.as_mut().filter(|s| s.dragging);
                    let Some(sel) = held else { return };
                    sel.dragging = false;
                    if let Some(text) = this.selection_text() {
                        murdock_kit::text::offer(&text, cx);
                    }
                }
                select::Drag::Stop => (this.code.selection, this.code.lines) = this.code.before,
            }
            crate::frames::notify(cx);
        }))
    }

    pub(super) fn on_peek(&self, cx: &mut Context<Self>) -> Handler<select::Link> {
        Arc::new(cx.listener(|this, link: &select::Link, _, cx| match link {
            select::Link::Over(column, place, at) => {
                let now = Some((*column, *place, at.clone()));
                if this.code.link_over != now {
                    this.code.link_over = now;
                    crate::frames::notify(cx);
                }
            }
            select::Link::Off => {
                if this.code.link_over.take().is_some() {
                    crate::frames::notify(cx);
                }
            }
            select::Link::Open(_, place, at, point) => this.open_peek(place.line, at.clone(), *point, cx),
        }))
    }

    pub(super) fn on_peek_act(&self, cx: &mut Context<Self>) -> Handler<peek::Act> {
        Arc::new(cx.listener(|this, act: &peek::Act, _, cx| match act {
            peek::Act::Close => this.peeking.close_peek(cx),
            peek::Act::Folder => this.choose_clone(cx),
            peek::Act::Clone => this.clone_for_the_card(cx),
            peek::Act::Pick(ix) => {
                this.peeking.touch();
                this.peeking.pick_peek(*ix, cx)
            }
            peek::Act::Grow(side) => {
                this.peeking.touch();
                this.peeking.grow_peek(*side, cx)
            }
            peek::Act::Ask => this.peeking.say_what_it_is(cx),
            peek::Act::Allow => this.allow_the_tool(cx),
            peek::Act::Exact => this.show_what_the_tool_found(cx),
            peek::Act::Code => this.show_what_the_code_says(cx),
            peek::Act::Fetch => this.fetch_the_code(true, cx),
            peek::Act::Open => {
                let Some(open) = this.peeking.peek.get() else { return };
                let (at, git) = (open.place(), open.git.clone());
                let apart = open.showing().filter(|d| d.rev.is_some()).cloned();
                this.peeking.close_peek(cx);
                let Some(at) = at else { return };
                let (Some(d), Some(git)) = (apart, git) else {
                    return this.open_in_editor(&at.path, at.line, at.column, cx);
                };
                cx.spawn(async move |this, cx| {
                    let line = cx.background_executor().off(move || d.line_on_disk(&git)).await;
                    this.update(cx, |this, cx| this.open_in_editor(&at.path, Some(line), None, cx)).or_gone();
                })
                .detach();
            }
            peek::Act::Use(ix) => {
                let Some((path, line)) = this.peeking.peek.get().and_then(|p| match &p.state {
                    peek::State::Found(f) => f.uses.get(*ix).map(|m| (m.path.clone(), p.counted(m.line))),
                    _ => None,
                }) else {
                    return;
                };
                this.peeking.close_peek(cx);
                this.open_counted(path, line, cx);
            }
            peek::Act::Show => {
                let Some((path, line, found, library)) = this.peeking.peek.get().and_then(|p| {
                    let d = p.showing()?;
                    let library = d.library.as_ref().map(|l| l.file.display().to_string());
                    Some((d.path.clone(), d.line, p.declared(d), library))
                }) else {
                    return;
                };
                this.peeking.close_peek(cx);
                if let Some(file) = library {
                    this.open_in_editor(&file, Some(line), None, cx);
                    return;
                }
                this.open_counted(path.to_string(), found, cx);
            }
        }))
    }

    pub(super) fn open_peek(
        &mut self,
        row: usize,
        at: Range<usize>,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(text) = c.rows.get(row).and_then(row_said).map(|s| s.text) else { return };
        let from = c.row_file.get(row).copied().flatten().map(|f| c.file_list[f].path.to_string());
        let Some(name) = text.get(at.clone()).map(str::to_string).filter(|n| !n.is_empty()) else { return };
        let on = intel_peek::receiver_path(&text, at.start);
        let new_no = |row: usize| match c.rows.get(row) {
            Some(DiffRow::Line { new_no, .. }) => *new_no,
            _ => None,
        };
        let spot = new_no(row).map(|line| intel_peek::Spot {
            line,
            column: at.start as u32,
            text: text.to_string(),
        });
        // For a line taken away, the one in its place.
        let file = |row: usize| c.row_file.get(row).copied().flatten();
        let line = (row..c.rows.len()).take_while(|r| file(*r) == file(row)).find_map(new_no);
        let asked = peek::Asked { name, from, on, spot, line };
        if let Some(token) = path_around(&text, at.clone()).map(str::to_string) {
            let shortcut = token.contains('/') && !token.starts_with('.');
            let from = asked.from.clone().filter(|_| shortcut);
            let Some((from, git)) = from.zip(self.page_git()) else {
                self.follow_path(token, asked, point, cx);
                return;
            };
            let stands = self.stands();
            cx.spawn(async move |this, cx| {
                let written = token.clone();
                let led = cx.background_executor().off(move || {
                    match Shortcuts::new(git().ok()?.root()).lead(&from, &written) {
                        Lead::File { path, .. } => Some(path),
                        _ => None,
                    }
                });
                let led = led.await;
                this.update(cx, |this, cx| match led {
                    _ if this.stands() != stands => {}
                    Some(path) => this.open_counted(path, None, cx),
                    None => this.follow_path(token, asked, point, cx),
                })
                .or_gone();
            })
            .detach();
            return;
        }
        self.peek_name(asked, point, cx);
    }

    /// Opens the file that a path in the code names, or looks the name pressed up where none is.
    fn follow_path(
        &mut self,
        token: String,
        asked: peek::Asked,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let from = asked.from.clone();
        if let Some(file) = file_named(&token, from.as_deref(), c.file_list.iter().map(|f| f.path.as_ref())) {
            let row = c.file_list[file].row;
            self.goto_row(row, cx);
            return;
        }
        if !token.contains('/') {
            self.peek_name(asked, point, cx);
            return;
        }
        let rev = c.source.as_ref().and_then(|s| s.rev.clone());
        let Some(git) = self.page_git() else { return };
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .off(move || {
                    let files = git().ok()?.list_files(rev.as_deref()).ok()?;
                    let i = file_named(&token, from.as_deref(), files.iter().map(String::as_str))?;
                    Some(files[i].clone())
                })
                .await;
            let _ = this.update(cx, |this, cx| match found {
                Some(path) => {
                    tracing::info!(target: "murdock::ui", "open {path} from a path in the code");
                    this.open_path(path, None, cx);
                }
                None => this.peek_name(asked, point, cx),
            });
        })
        .detach();
    }

    pub(super) fn peek_name(&mut self, asked: peek::Asked, point: Point<Pixels>, cx: &mut Context<Self>) {
        let peek::Asked { name, from, on, .. } = &asked;
        tracing::info!(
            target: "murdock::ui",
            "peek `{name}` on {} from {}",
            on.as_deref().unwrap_or("(nothing)"),
            from.as_deref().unwrap_or("(no file)")
        );
        let looking = peek::Peek::looking(name.clone().into());
        self.peeking.peek.open(Popup::open(point.into(), cx), looking, cx);
        self.look_up(asked, cx);
    }

    /// Looks up again what the open card found nothing for. The card stays as it is until there is another answer.
    pub(super) fn ask_the_card_again(&mut self, cx: &mut Context<Self>) {
        let Some(peek::State::Found(found)) = self.peeking.peek.get().map(|p| &p.state) else { return };
        let is_touched = self.peeking.peek.get().is_some_and(|p| p.touched);
        if let Some(asked) = found.asked.clone().filter(|_| !is_touched) {
            self.look_up(asked, cx);
        }
    }

    /// Answers in the card that is up.
    pub(super) fn look_up(&mut self, asked: peek::Asked, cx: &mut Context<Self>) {
        let branch = self.page_branch();
        let Some(session) = self.detail_session() else {
            self.peeking.peek_failed("no repository is open here", cx);
            return;
        };
        if session.git.is_none() && !session.repo.is_local() {
            let repo = session.repo.clone();
            let cloning = self.catalog.cloning.as_ref().is_some_and(|r| r.same(&repo));
            let doing = cloning.then(|| super::no_clone::CLONING.into());
            if let Some(open) = self.peeking.peek.get_mut() {
                open.state = peek::State::NoClone(peek::NoClone { repo, asked, doing, wrong: None });
            }
            crate::frames::notify(cx);
            return;
        }
        let rev = match self.reading.detail() {
            Some(Load::Ready(c)) => c.read_at().map(str::to_string),
            _ => None,
        };
        let landed = self.languages.landed;
        let peek::Asked { name, from, on, spot, line } = asked.clone();
        let git = match branch.as_deref() {
            Some(b) => session.git_for(b),
            None => session.git().cloned(),
        };
        let git = match git {
            Ok(g) => Arc::new(g),
            Err(e) => {
                self.peeking.peek_failed(format!("{e:#}"), cx);
                return;
            }
        };
        let root = git.root().to_path_buf();
        let pressed = Pressed {
            name: name.clone(),
            from: from.clone(),
            on,
            spot: spot.clone(),
            rev: rev.clone(),
            lines: intel_peek::LINES,
        };
        if let Some(open) = self.peeking.peek.get_mut() {
            (open.git, open.pressed) = (Some(git.clone()), Some(pressed.clone()));
        }
        (self.peeking.peek_tool, self.peeking.peek_code) = (None, None);
        let held = self.peeking.index.clone();
        let progress = self.peeking.peek.get().map(|p| p.read.clone()).unwrap_or_default();
        self.peeking.index_used = Some(std::time::Instant::now());
        crate::frames::notify(cx);
        self.peeking.peek_lookup = Some(cx.spawn(async move |this, cx| {
            let of = git.clone();
            let first = cx.background_executor().off(move || {
                timed("peek this file", || {
                    let mut click = Click::new((*of).clone(), pressed, Patience::CARD);
                    let first = click.first();
                    let shown = first.as_ref().and_then(|f| f.peeked.found.first());
                    let body = shown.map(|d| peek::colours(&of, d)).unwrap_or_default();
                    // It has its line from the start, so that nothing moves for it.
                    let code = first.as_ref().and_then(|first| code_of(&first.peeked));
                    (click, first, body, code)
                })
            });
            let (mut click, first, body, code) = first.await;
            if let Some(First { peeked, local, .. }) = first {
                log_peek("this file", &peeked.found);
                let shown = this.update(cx, |this, cx| {
                    if let Some(open) = this.peeking.peek.get_mut() {
                        open.pick = 0;
                        open.state = peek::State::Found(Box::new(peek::Found {
                            peeked,
                            body,
                            searching: !local,
                            uses: Vec::new(),
                            place: None,
                            asked: None,
                            tool: None,
                            code,
                        }));
                    }
                    crate::frames::notify(cx);
                });
                if shown.is_err() || local {
                    return;
                }
            }
            let looked = cx
                .background_executor()
                .off(move || {
                    let index = held.lock().ok().and_then(|mut held| held.take());
                    let index = index.filter(|(at, _)| *at == root).map(|(_, index)| index);
                    let (index, unread) = Index::for_name(&git, index, &name, from.as_deref(), &progress)?;
                    let found = timed("peek", || {
                        let found = click.whole(&index);
                        let place = from.as_deref().filter(|_| found.is_empty());
                        let place = place.and_then(|path| pressed_at(&git, rev, path, spot.as_ref(), line));
                        let body = found.found.first().map(|d| peek::colours(&git, d)).unwrap_or_default();
                        let uses = click.uses(&index, &found);
                        let fetches = found.wants().is_some() && library::may_fetch();
                        let code = code_of(&found);
                        ((found, body, uses, place, code), click, fetches)
                    });
                    // The answer is whole. The rest is read for the next name, behind everything else and whatever
                    // becomes of the card.
                    murdock_core::work::spawn("index", move || {
                        match (unread.finish(index), held.lock()) {
                            (Ok(Some(index)), Ok(mut held)) => *held = Some((root, index)),
                            (Err(e), _) => {
                                tracing::warn!(target: "murdock::ui", "the code index was not finished: {e:#}")
                            }
                            _ => {}
                        }
                        crate::memory::soon();
                    });
                    anyhow::Ok(found)
                })
                .await;
            let (found, click, fetches) = match looked {
                Ok(found) => found,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| this.peeking.peek_failed(format!("{e:#}"), cx));
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                let offers = matches!(found.4, Some(peek::Tool::Offers { .. }));
                let tool = this.tool_of(&found.0, fetches || offers, cx);
                if let Some(open) = this.peeking.peek.get_mut() {
                    let (peeked, body, uses, place, code) = found;
                    log_peek("the repository", &peeked.found);
                    let keep = open.pick.min(peeked.found.len().saturating_sub(1));
                    let is_pick = keep == open.pick;
                    open.pick = keep;
                    // A language that lands meanwhile may know more.
                    let asked = (peeked.found.is_empty() || peeked.places.is_some()).then_some(asked);
                    let whole =
                        peek::Found { peeked, body, searching: false, uses, place, asked, tool, code };
                    let waits = matches!(whole.tool, Some(peek::Tool::Waits { .. })) && click.asked().is_some();
                    let is_pressed = offers && open.has_pressed();
                    let stays = match &mut open.state {
                        peek::State::Found(shown) if is_pick => shown.finish(keep, whole),
                        state => {
                            *state = peek::State::Found(Box::new(whole));
                            false
                        }
                    };
                    let again = keep != 0 && !stays;
                    if waits {
                        this.wait_for_the_tool(click, cx);
                    }
                    if fetches || is_pressed {
                        this.fetch_the_code(is_pressed, cx);
                    }
                    // One came while the name was looked up.
                    if this.languages.landed != landed {
                        this.ask_the_card_again(cx);
                    }
                    if again {
                        this.peeking.pick_peek(keep, cx);
                        return;
                    }
                }
                crate::frames::notify(cx);
            });
        }));
    }

    pub(super) fn copy_selection(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.selection_text().or_else(|| self.picked_text());
        if let Some((what, text)) = copy_of(text, None) {
            self.copy_text(&what, text, cx);
        }
    }

    /// All that is selected in `column`, when anything is; in code, the lines picked in the gutter otherwise.
    pub(super) fn selected_text(&self, column: Column) -> Option<String> {
        let here = self.code.selection.is_some_and(|s| s.column == column);
        let picked = || self.picked_text().filter(|_| select::is_code(column));
        self.selection_text().filter(|_| here).or_else(picked)
    }

    /// What three presses at `spot` would take.
    fn paragraph(&self, column: Column, spot: Spot) -> Option<String> {
        if self.is_still_read(column) {
            return None;
        }
        let near = self.said_with(column, spot.at);
        Some(Selection::press(column, spot, 3, &near).text(near))
    }

    fn picked_text(&self) -> Option<String> {
        let (a, b) = self.code.lines?;
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        crate::change::picked_lines(c, a, b).map(|(_, code, _)| code)
    }

    fn selection_text(&self) -> Option<String> {
        let sel = self.code.selection.filter(|s| !s.is_empty())?;
        if select::is_code(sel.column)
            && let Some(Load::Ready(c)) = self.reading.detail()
        {
            return Some(c.copied(sel));
        }
        Some(sel.text(self.words(sel.column)))
    }

    /// Every text of `column`, in reading order. Of code and of a long list only what shows is drawn, so their texts come from
    /// what is read; all others are drawn whole, and are read as they are drawn.
    fn words(&self, column: Column) -> Words {
        match self.reading.detail() {
            _ if column == select::column::LOG => {
                let lines = self.reports.lines().into_iter().flat_map(|lines| lines.iter());
                lines.enumerate().map(|(i, said)| (i.into(), said.clone())).collect()
            }
            _ if column == select::column::WAITS => {
                let words = self.updates.commits().iter().flat_map(crate::settings::said).collect::<Vec<_>>();
                words.into_iter().enumerate().map(|(i, said)| (i.into(), said)).collect()
            }
            Some(Load::Ready(c)) if select::is_code(column) => {
                let of = |row: &usize| select::column::code_of(&c.row_file, *row) == column;
                let said = |row: usize| Some((row.into(), row_said(&c.rows[row])?));
                (0..c.rows.len()).filter(of).filter_map(said).collect()
            }
            _ => self.cells_of(column).unwrap_or_else(|| murdock_kit::text::words(column)),
        }
    }

    /// The text at `at`, with those it is wrapped on to.
    fn said_with(&self, column: Column, at: Place) -> Words {
        match self.reading.detail() {
            Some(Load::Ready(c)) if select::is_code(column) => rows_said_with(&c.rows, at.line),
            _ => self.line_of(column, at).unwrap_or_else(|| {
                murdock_kit::text::said(column, at).map(|said| (at, said)).into_iter().collect()
            }),
        }
    }

    pub(super) fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        // by hand: which column the pointer is in.
        let pressed = murdock_kit::text::column_at(window.mouse_position());
        let carded = self.dialog().is_some();
        let Some(column) = pressed.filter(|c| !carded || select::column::is_over(*c)).or_else(|| {
            let writing = self.settings.is_some() || self.composer.is_some() || carded;
            let Some(Load::Ready(c)) = self.reading.detail() else { return None };
            let front = self.code_in_front() && !writing;
            let view = front.then_some(&self.reading.detail_view)?;
            let first = view.showing_rows(0, c)?.first()?;
            Some(select::column::code_of(&c.row_file, *first))
        }) else {
            return;
        };
        // All of it is not here to be copied: a part of it would pass for the whole.
        if self.is_still_read(column) {
            return;
        }
        let words = self.words(column);
        let (Some((first, _)), Some((last, said))) = (words.first(), words.last()) else { return };
        let (from, to) = (Spot { at: *first, byte: 0 }, Spot { at: *last, byte: said.text.len() });
        self.code.lines = None;
        self.code.selection = Some(Selection::all(column, from, to));
        crate::frames::notify(cx);
    }

    /// Drops what is selected where the frame just drawn no longer has it: its card is gone, or other texts stand
    /// where its ends were, as after a line more above them.
    pub(super) fn follow_selection(&mut self, cx: &mut Context<Self>) {
        let Some(sel) = self.code.selection.filter(|s| !select::is_code(s.column)) else { return };
        let ends = <[Spot; 2]>::from(sel.ends());
        let says = ends.map(|end| murdock_kit::text::said(sel.column, end.at).map(|said| said.text));
        let was = self.code.in_texts.take().filter(|(of, _)| *of == ends).map(|(_, says)| says);
        let [from, to] = was.unwrap_or_default();
        // An end that is scrolled away in a long list is not drawn, and is what it was when it comes back.
        let moved = |was: &Option<SharedString>, is: &Option<SharedString>| {
            was.as_ref().zip(is.as_ref()).is_some_and(|(was, is)| was != is)
        };
        // The commits that wait may all be scrolled out of sight, and none is drawn then.
        let on_updates =
            self.settings.as_ref().is_some_and(|s| s.section == crate::settings::Section::Updates);
        let away = sel.column == select::column::WAITS && on_updates && !self.updates.commits().is_empty();
        let gone = !away && !select::is_drawn(sel.column);
        if gone || moved(&from, &says[0]) || moved(&to, &says[1]) {
            self.drop_selection();
            return crate::frames::notify(cx);
        }
        let [from_is, to_is] = says;
        self.code.in_texts = Some((ends, [from_is.or(from), to_is.or(to)]));
    }

    pub(super) fn drop_selection(&mut self) {
        self.code.selection = None;
        // What it offers is about rows that may stand elsewhere now.
        if self.menu.is_up() {
            self.menu = Default::default();
        }
    }

    pub(super) fn aim_strikes(&mut self) {
        self.code.strikes = match self.reading.detail() {
            Some(Load::Ready(c)) => self.strikes_for(c),
            _ => None,
        };
    }

    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_settings_search(window, cx) {
            return;
        }
        if self.at_home() {
            self.search_list(window, cx);
            return;
        }
        if !self.code_to_search() {
            self.say("Nothing to search here");
            crate::frames::notify(cx);
            return;
        }
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let step = 0;
        let seed = self.find_seed();
        let open = self.reading.detail_view.find_at(step, c).map(|f| f.input.clone());
        let searchable = self.reading.detail_view.can_find(step, c);
        if let Some(input) = open {
            input.update(cx, |input, cx| {
                if let Some(seed) = &seed {
                    input.set_text(seed, cx);
                }
                input.select_whole(cx);
            });
            window.focus(&input.read(cx).focus_handle.clone(), cx);
            crate::frames::notify(cx);
            return;
        }
        if !searchable {
            self.say("Open a file to search it");
            crate::frames::notify(cx);
            return;
        }
        let input = cx
            .new(|cx| TextField::new("Find", cx).single_line().enter_repeats().looks(crate::field::on_code));
        let events =
            cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, window, cx| match ev {
                InputEvent::Changed => this.find_typed(step, input.read(cx).text(cx).to_string(), cx),
                InputEvent::Submit => this.find_step(step, 1, cx),
                InputEvent::Cancel => this.close_find(step, window, cx),
                InputEvent::Complete(_) => {}
            });
        let find = Find::new(input.clone(), events);
        let Some((c, view)) = self.reading.front() else { return };
        view.open_find(step, find, c);
        if let Some(seed) = seed {
            input.update(cx, |input, cx| {
                input.set_text(&seed, cx);
                input.select_whole(cx);
            });
        }
        window.focus(&input.read(cx).focus_handle.clone(), cx);
        crate::frames::notify(cx);
    }

    /// Puts the code of the page in front, where a search can show what it finds. Says whether there is any.
    pub(super) fn code_to_search(&mut self) -> bool {
        let covered = self.covered()
            || !matches!(self.reading.detail(), Some(Load::Ready(c)) if !c.file_list.is_empty());
        if covered {
            return false;
        }
        self.reading.show_code();
        true
    }

    fn find_seed(&self) -> Option<String> {
        let sel = self.code.selection.filter(|s| !s.is_empty())?;
        let text = self.selection_text().filter(|_| select::is_code(sel.column))?;
        (!text.is_empty() && text.len() <= SEED_MOST && !text.contains('\n')).then_some(text)
    }

    pub(super) fn find_toggle_here(
        &mut self,
        opt: crate::find::Opt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.window.palette_up() {
            self.search_toggle(opt, window, cx);
        } else if let Some(step) = self.find_here(window, cx) {
            self.find_toggle(step, opt, cx);
        }
    }

    /// The code is what the person sees. What is open, picked or struck out in it takes no key anywhere else.
    pub(super) fn code_in_front(&self) -> bool {
        self.reading.pane == Pane::Files
            && matches!(self.reading.detail(), Some(Load::Ready(_)))
            && !self.covered()
    }

    /// Settings or History lies over the page.
    pub(super) fn covered(&self) -> bool {
        self.settings.is_some() || self.history.history_view
    }

    /// The search that is open in the code in front.
    pub(super) fn find_here(&self, window: &Window, cx: &App) -> Option<usize> {
        self.code_in_front().then(|| self.reading.find_here(window, cx)).flatten()
    }

    /// What is picked in the code goes as the code does. The choosing of lines goes with the code, and stays under
    /// what only lies over it.
    pub(super) fn leave_picked(&mut self) {
        if self.code_in_front() {
            return;
        }
        (self.code.lines, self.code.at, self.code.hovered_line) = (None, None, None);
        self.drop_choosing(|this, _| this.reading.pane != Pane::Files);
        if self.code.selection.is_some_and(|s| select::is_code(s.column)) {
            self.code.selection = None;
        }
    }

    pub(super) fn close_find(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((c, view)) = self.reading.front() else { return };
        view.close_find(step, c);
        self.leave_field(window, cx);
        crate::frames::notify(cx);
    }
}

impl super::state::Code {
    /// The lines picked and what is selected in the code, where they stand now.
    pub(super) fn rows_moved(&mut self, moved: &Moved) {
        let both = |(a, b): (usize, usize)| {
            let line = |r: usize| moved.row(r).filter(|r| matches!(moved.now.rows[*r], DiffRow::Line { .. }));
            Some((line(a)?, line(b)?))
        };
        (self.lines, self.drag) = (self.lines.and_then(both), self.drag.and_then(both));
        self.at = self.at.and_then(|at| both((at, at))).map(|(at, _)| at);
        self.hovered_line = None;
        self.link_over = None;
        let Some(sel) = self.selection.filter(|s| select::is_code(s.column)) else { return };
        let (from, to) = sel.ends();
        let ends = moved.row(from.at.line).zip(moved.row(to.at.line)).filter(|(a, b)| a <= b);
        self.selection = ends.map(|(first, _)| {
            let column = select::column::code_of(&moved.now.row_file, first);
            let line = |at: Spot| moved.row(at.at.line).unwrap_or(first);
            let mut sel = sel.moved(|at| Spot { at: line(at).into(), ..at });
            sel.column = column;
            sel
        });
    }

    pub(super) fn selected_rows(&self) -> Option<(usize, usize)> {
        let (from, to) = self.selection.filter(|s| select::is_code(s.column))?.ends();
        Some((from.at.line, to.at.line))
    }
}

impl Main {
    fn find_typed(&mut self, step: usize, query: String, cx: &mut Context<Self>) {
        self.find_moves(step, |c, view| view.search(step, &query, c), cx);
    }

    pub(super) fn find_toggle(&mut self, step: usize, opt: crate::find::Opt, cx: &mut Context<Self>) {
        self.find_moves(step, |c, view| view.find_toggle(step, opt, c), cx);
    }

    pub(super) fn find_step(&mut self, step: usize, delta: isize, cx: &mut Context<Self>) {
        self.find_moves(step, |c, view| view.find_step(step, delta, c), cx);
    }

    /// Goes to the match the find bar stands on now.
    fn find_moves(
        &mut self,
        step: usize,
        moves: impl FnOnce(&Change, &mut crate::diffview::DiffView) -> Option<crate::find::Hit>,
        cx: &mut Context<Self>,
    ) {
        crate::frames::notify(cx);
        let Some((c, view)) = self.reading.front() else { return };
        let Some(hit) = moves(c, view) else { return };
        view.reveal_hit(step, &hit, c, ch_w(cx));
    }
}

impl super::state::OnScreen {
    pub(super) fn sync_finds(&mut self, cx: &mut Context<Main>) {
        let Some((c, view)) = self.front() else { return };
        let bars: Vec<(usize, String)> = view
            .find_inputs(c)
            .into_iter()
            .map(|(step, field)| (step, field.read(cx).text(cx).to_string()))
            .collect();
        for (step, query) in bars {
            let Some((c, view)) = self.front() else { return };
            view.search(step, &query, c);
        }
    }
}

impl super::state::Peeking {
    pub(super) fn close_peek(&mut self, cx: &mut Context<Main>) {
        self.peek.shut(cx);
        crate::frames::notify(cx);
    }

    /// Nobody waits for what a card that was closed still looks for.
    pub(super) fn sweep(&mut self, cx: &gpui::App) {
        self.peek.sweep(cx);
        if !self.peek.is_up() {
            (self.peek_lookup, self.peek_colouring) = (None, None);
            (self.peek_tool, self.peek_code) = (None, None);
        }
    }

    pub(super) fn peek_failed(&mut self, why: impl Into<SharedString>, cx: &mut Context<Main>) {
        if let Some(open) = self.peek.get_mut() {
            open.state = peek::State::Failed(why.into());
        }
        crate::frames::notify(cx);
    }

    pub(super) fn pick_peek(&mut self, ix: usize, cx: &mut Context<Main>) {
        let Some(open) = self.peek.get_mut() else { return };
        if open.pick != ix {
            open.to_the_top();
        }
        let peek::State::Found(found) = &mut open.state else { return };
        let Some(decl) = found.peeked.found.get(ix).cloned() else { return };
        open.pick = ix;
        found.body = Vec::new();
        let Some(git) = open.git.clone() else { return };
        crate::frames::notify(cx);
        self.peek_colouring = Some(cx.spawn(async move |this, cx| {
            let body = cx.background_executor().off(move || peek::colours(&git, &decl)).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = this.peeking.peek.get_mut().filter(|p| p.pick == ix)
                    && let peek::State::Found(found) = &mut open.state
                {
                    found.body = body;
                }
                crate::frames::notify(cx);
            });
        }));
    }
}

impl super::state::Code {
    /// `at` is the line the keys are on, where that shows. A pointer that moved since is on another.
    pub(super) fn strike_target(&self, at: Option<usize>) -> Option<(usize, usize)> {
        if let Some(run) = self.lines {
            return Some(run);
        }
        if self.selection.is_some_and(|s| !s.is_empty()) {
            return self.selected_rows();
        }
        self.hovered_line.or(at).map(|row| (row, row)).or_else(|| self.selected_rows())
    }
}

impl super::state::OnScreen {
    fn find_here(&self, window: &Window, cx: &App) -> Option<usize> {
        let Some(Load::Ready(c)) = self.detail() else { return None };
        let typing = self
            .detail_view
            .find_inputs(c)
            .into_iter()
            .find(|(_, field)| field.read(cx).focus_handle.is_focused(window))
            .map(|(step, _)| step);
        typing.or_else(|| self.detail_view.find_at(0, c).map(|_| 0))
    }
}

impl super::state::Peeking {
    pub(super) fn grow_peek(&mut self, side: intel_peek::Side, cx: &mut Context<Main>) {
        let Some(open) = self.peek.get() else { return };
        let Some(git) = open.git.clone() else { return };
        let ix = open.pick;
        let peek::State::Found(found) = &open.state else { return };
        let Some(d) = found.peeked.found.get(ix).cloned() else { return };
        cx.spawn(async move |this, cx| {
            let of = d.clone();
            let grown =
                cx.background_executor().off(move || intel_peek::grow(&git, &of, side, intel_peek::STEP));
            let Some(grown) = grown.await else { return };
            this.update(cx, |this, cx| {
                let Some(open) = this.peeking.peek.get_mut().filter(|p| p.pick == ix) else { return };
                let peek::State::Found(found) = &mut open.state else { return };
                // Another card, or one that grew meanwhile.
                let Some(shown) = found.peeked.found.get_mut(ix).filter(|shown| **shown == d) else { return };
                let added = d.start.saturating_sub(grown.start) as usize;
                *shown = grown;
                if added > 0 {
                    open.hold_place(added);
                }
                this.peeking.pick_peek(ix, cx);
            })
            .or_gone();
        })
        .detach();
    }
}

/// What Copy takes, from a key or a menu alike: the selection where there is one, all of it,
/// else the line under the pointer. With it, what the answer calls it.
pub(super) fn copy_of(selected: Option<String>, line: Option<&str>) -> Option<(String, String)> {
    if let Some(text) = selected.filter(|t| !t.is_empty()) {
        let what = match text.lines().count() {
            n if n > 1 => format!("{n} lines"),
            _ => "the selection".to_string(),
        };
        return Some((what, text));
    }
    let line = line.filter(|l| !l.trim().is_empty())?;
    Some(("the line".to_string(), line.to_string()))
}

/// What a card says of a library's code, where the person has fetching switched on. Reads their settings.
fn code_of(peeked: &intel_peek::Peeked) -> Option<peek::Tool> {
    peek::Found::code_of(peeked).filter(|_| library::may_fetch())
}

#[cfg(test)]
mod tests {
    use super::{Git, copy_of, file_named, intel_peek, path_around, peek, pressed_at};
    use crate::select::{Selection, Spot, column};

    #[test]
    fn copy_takes_every_line_of_a_selection_over_lines() {
        let rows = ["pub struct RateLimiter {", "    buckets: Buckets,", "}"];
        let said = rows.iter().enumerate().map(|(n, s)| (n.into(), (*s).into()));
        let (from, to) = (Spot { at: 0.into(), byte: 0 }, Spot { at: 2.into(), byte: 1 });
        let sel = Selection::all(column::code(0), from, to);
        let picked = copy_of(Some(sel.text(said)), Some(rows[1]));
        assert_eq!(
            picked,
            Some(("3 lines".into(), rows.join("\n"))),
            "the selection, not the line under the pointer"
        );
    }

    #[test]
    fn copy_with_nothing_selected_takes_the_line_under_the_pointer() {
        assert_eq!(copy_of(None, Some("let a = 1;")), Some(("the line".into(), "let a = 1;".into())));
        assert_eq!(copy_of(Some(String::new()), Some("x")), Some(("the line".into(), "x".into())));
        assert_eq!(copy_of(None, Some("   ")), None, "an empty line offers no Copy");
        assert_eq!(copy_of(Some("one".into()), None), Some(("the selection".into(), "one".into())));
    }

    const FILES: &[&str] = &[
        "src/app/user.service.ts",
        "src/app/user.component.html",
        "src/app/user.component.ts",
        "crates/core/src/lib.rs",
        "README.md",
    ];

    fn click_in(files: &[&'static str], from: Option<&str>, text: &str, word: &str) -> Option<&'static str> {
        let at = text.find(word).unwrap();
        let token = path_around(text, at..at + word.len())?;
        file_named(token, from, files.iter().copied()).map(|i| files[i])
    }

    fn click(text: &str, word: &str) -> Option<&'static str> {
        click_in(FILES, None, text, word)
    }

    #[test]
    fn an_import_opens_the_file_it_names_without_its_extension() {
        assert_eq!(
            click("import { User } from './user.service';", "service"),
            Some("src/app/user.service.ts")
        );
        assert_eq!(
            click("templateUrl: './user.component.html',", "user"),
            Some("src/app/user.component.html")
        );
    }

    #[test]
    fn a_shortcut_of_the_project_is_a_path_and_a_place_in_a_file_is_not() {
        let around = |text: &'static str, word: &str| {
            let at = text.find(word).unwrap();
            path_around(text, at..at + word.len())
        };
        assert_eq!(around("import { x } from '#/lib/x'", "lib"), Some("#/lib/x"));
        assert_eq!(around("import { x } from \"@/lib/x\"", "lib"), Some("@/lib/x"));
        assert_eq!(around("see notes.md#top/x", "top"), Some("top/x"));
    }

    #[test]
    fn a_path_that_starts_with_a_dot_is_opened_and_a_call_on_its_own_line_is_no_path() {
        const DOTTED: &[&str] = &[".github/workflows/ci.yml", "docs/.gitignore", "src/lib.rs"];
        let click = |text: &str, word: &str| click_in(DOTTED, None, text, word);
        assert_eq!(click("see .github/workflows/ci.yml.", "ci"), Some(DOTTED[0]));
        assert_eq!(click("ignored by .gitignore", "gitignore"), Some(DOTTED[1]));
        assert_eq!(click("see docs/.gitignore", "docs"), Some(DOTTED[1]));
        assert_eq!(click("[...src/lib.rs]", "lib"), Some(DOTTED[2]));
        assert_eq!(click("    .lib", "lib"), None);
        assert_eq!(click("    .gitignore(true)", "gitignore"), None, "a call");
    }

    #[test]
    fn the_editor_opens_at_the_letter_that_was_pressed_or_at_the_line_where_it_moved() {
        let dir = tempfile::tempdir().unwrap();
        std::process::Command::new("git").arg("init").arg("-q").arg(dir.path()).status().unwrap();
        std::fs::write(dir.path().join("a.ts"), "let a = 1;\nlet é = zod();\r\n").unwrap();
        let git = Git::open(dir.path()).unwrap();
        let spot = |text: &str| intel_peek::Spot {
            line: 2,
            column: text.find("zod").unwrap() as u32,
            text: text.into(),
        };
        let at = |path: &str, spot: Option<intel_peek::Spot>, line| {
            pressed_at(&git, None, path, spot.as_ref(), line).map(|at: peek::At| (at.line, at.column))
        };
        assert_eq!(at("a.ts", Some(spot("let é = zod();")), Some(2)), Some((Some(2), Some(9))), "in letters");
        assert_eq!(at("a.ts", Some(spot("let b = zod();")), Some(2)), Some((Some(2), None)), "it says other");
        assert_eq!(at("a.ts", None, None), Some((None, None)));
        assert_eq!(at("gone.ts", None, Some(2)), None, "nothing to open");
    }

    #[test]
    fn a_path_must_say_which_file_and_a_plain_word_is_not_a_path() {
        assert_eq!(click("import './user.component';", "component"), None, "the .ts and the .html");
        assert_eq!(click("let user = 1;", "user"), None);
        assert_eq!(click("see crates/core/src/lib.rs", "lib"), Some("crates/core/src/lib.rs"));
        assert_eq!(click("see other/src/lib.rs", "lib"), None, "a folder that does not match");
    }

    #[test]
    fn the_file_asking_breaks_a_tie_by_its_own_extension() {
        let from = Some("src/app/user.module.ts");
        assert_eq!(
            click_in(FILES, from, "import { UserComponent } from './user.component';", "component"),
            Some("src/app/user.component.ts")
        );
    }

    const TS: &[&str] = &[
        "src/billing/index.ts",
        "src/billing/charges.ts",
        "src/lib/stripe.ts",
        "src/lib/stripe-client.ts",
        "src/mylib/stripe.ts",
        "packages/api/src/billing/charges.ts",
    ];

    #[test]
    fn a_folder_import_opens_its_index_and_an_alias_matches_on_the_tail() {
        let click = |text: &str, word: &str| click_in(TS, Some("src/app/checkout.ts"), text, word);
        assert_eq!(click("import { charge } from '../billing';", "billing"), Some("src/billing/index.ts"));
        assert_eq!(
            click("import { stripe } from '@/lib/stripe';", "stripe"),
            None,
            "the binding, not the path"
        );
        assert_eq!(
            click("import s from '@/lib/stripe';", "lib"),
            Some("src/lib/stripe.ts"),
            "`@` is no folder"
        );
        assert_eq!(click("import s from '~/lib/stripe-client';", "client"), Some("src/lib/stripe-client.ts"));
    }

    #[test]
    fn a_relative_import_is_read_from_the_file_it_is_in() {
        let from = Some("packages/api/src/routes/pay.ts");
        assert_eq!(
            click_in(TS, from, "import { create } from '../billing/charges';", "charges"),
            Some("packages/api/src/billing/charges.ts")
        );
        assert_eq!(
            click_in(
                TS,
                Some("src/app/checkout.ts"),
                "import { create } from '../billing/charges';",
                "charges"
            ),
            Some("src/billing/charges.ts")
        );
        assert_eq!(
            click_in(TS, Some("src/app/checkout.ts"), "import x from '../lib/stripe';", "stripe"),
            Some("src/lib/stripe.ts"),
            "and `stripe` is not `stripe-client`"
        );
    }

    #[test]
    fn a_tail_starts_at_a_folder() {
        assert_eq!(
            click_in(TS, None, "see lib/stripe.ts", "stripe"),
            Some("src/lib/stripe.ts"),
            "not mylib/"
        );
    }
}
