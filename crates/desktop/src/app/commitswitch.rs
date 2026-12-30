//! The commits of the pull request in front, or of the one the commit in front is of: a step to the one before and the
//! one after it in the strip, as in a stack, and one menu of them all, with all their changes together first.

use super::detail::side::{build_icon, build_tone};
use super::stackswitch::{ALL, Before, Ids, Stepper, Way};
use super::tabs::DetailKey;
use super::{Load, Main, Pane, selector::move_to};
use crate::change::{Change, left_out};
use crate::icon;
use crate::menu::{self, Item, Menu, Shown};
use crate::popup::{self, Spot};
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{Tip, Tips, Tone, key_ring, pill};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, FontWeight, ScrollHandle, Stateful, Window, div,
    px,
};
use murdock_core::forge::{BuildState, RanOn, build_summary};
use murdock_core::{git::same_commit, session::CommitRow, text::plural};
use murdock_kit::control;
use std::{cell::OnceCell, collections::BTreeSet};

#[derive(Default)]
pub(super) struct State {
    pub(super) menu: Shown<()>,
    /// The one that was in front as the menu was up.
    here: popup::Kept<Option<usize>>,
    spot: Spot,
    keys: OnceCell<FocusHandle>,
}

impl State {
    /// The keyboard's place on what says which commit is in front.
    fn keys(&self, cx: &App) -> FocusHandle {
        self.keys.get_or_init(|| cx.focus_handle()).clone()
    }
}

/// The commits of a pull request, and which of them is in front.
struct Line<'a> {
    repo: usize,
    /// The page they are listed for, which has all their changes.
    of: DetailKey,
    page: &'a Change,
    /// None where all their changes are in front.
    here: Option<usize>,
    /// The oldest first.
    all: &'a [CommitRow],
}

/// What goes along to the next commit, or to all of them: the file that is read, where that one has it too, and
/// whether its code has the window.
pub(super) struct Along {
    to: DetailKey,
    file: Option<File>,
    pub(super) code: bool,
}

/// Its name, and the one it had before the commit.
type File = (gpui::SharedString, Option<gpui::SharedString>);

/// The file that was read, on a commit that does not have it: it goes on to the next one, unless another was opened.
pub(super) struct Missed {
    on: DetailKey,
    file: File,
    /// What the commit shows in its place.
    shows: Option<usize>,
}

const COMMITS: Ids = Ids {
    slot: "commits-slot",
    whole: "commits-switch",
    previous: "commit-previous",
    menu: "commits-menu",
    sign: "commits-sign",
    number: "commits-number",
    of: "commits-of",
    next: "commit-next",
};

const CHOOSE: &str = "Choose a commit or all changes";

const MENU_W: f32 = 560.;
/// Between it and the edges of a narrow window.
const MENU_MARGIN: f32 = 8.;
const ROW_H: f32 = 44.;
/// The commits in sight. More of them scroll, unless only a few would be left out.
const SEEN: usize = 8;
/// Drawn beyond those in sight, at both ends.
const AHEAD: usize = 6;

impl Along {
    fn to_a_commit(&self) -> bool {
        matches!(self.to, DetailKey::Commit { .. })
    }
}

impl super::state::OnScreen {
    /// What was taken along to the page in front and is not laid on it yet.
    pub(super) fn along_in_front(&self) -> Option<&Along> {
        self.takes_along.as_ref().filter(|along| self.detail_key.as_ref() == Some(&along.to))
    }

    /// The same, to a commit.
    pub(super) fn along_to_a_commit(&self) -> Option<&Along> {
        self.along_in_front().filter(|along| along.to_a_commit())
    }

    /// Once what was gone to is read.
    pub(super) fn lays_along(&mut self) {
        if self.along_in_front().is_none() || self.front().is_none() {
            return;
        }
        let commit = self.along_to_a_commit().is_some();
        let Some(Along { to, file, code }) = self.takes_along.take() else { return };
        if commit {
            self.set_pane(Pane::Files);
            let Some((_, view)) = self.front() else { return };
            let fills = view.column == crate::diffview::Column::Files;
            if fills != code {
                self.fill_pane(code);
            }
        }
        let Some((c, view)) = self.front() else { return };
        let Some(file) = file else { return };
        match c.file_called(&file.0, file.1.as_ref()) {
            Some(file) => view.comes_with(file, c),
            None => self.missed = Some(Missed { on: to, file, shows: view.current_file(c) }),
        }
    }

    /// The file that is read. Pressed on before the page was, it is still the one of the page before.
    fn file_taken(&mut self) -> Option<File> {
        match self.along_in_front() {
            Some(was) => was.file.clone(),
            None => self.file_in_front(),
        }
    }

    fn file_in_front(&mut self) -> Option<File> {
        let on = self.detail_key.clone();
        let missed = self.missed.as_ref().filter(|missed| Some(&missed.on) == on.as_ref());
        let missed = missed.map(|missed| (missed.file.clone(), missed.shows));
        let (c, view) = self.front()?;
        let shows = view.current_file(c);
        if let Some((file, _)) = missed.filter(|(_, first)| *first == shows) {
            return Some(file);
        }
        let file = shows.filter(|file| !c.is_outside(*file))?;
        Some((c.file_list[file].path.clone(), c.base_of(file)))
    }
}

impl Line<'_> {
    fn front(&self) -> Option<&CommitRow> {
        self.all.get(self.here?)
    }

    /// The menu's items: all of them together, then each. Two of one title are told apart by their commit.
    fn items(&self) -> Vec<Item> {
        let each = |row: &CommitRow| Item::new(format!("{} {}", row.commit.message.subject, row.commit.sha));
        std::iter::once(Item::new(ALL)).chain(self.all.iter().map(each)).collect()
    }
}

/// How the builds that ran on this very commit went, where the page of its pull request has read any.
fn built(c: &Change, sha: &str) -> Option<BuildState> {
    let on = |ran: &RanOn| matches!(ran, RanOn::Commit(on) if on == sha || same_commit(on, sha));
    let its: Vec<_> = c.builds.iter().filter(|b| b.ran_on.as_ref().is_some_and(on)).cloned().collect();
    build_summary(&its).map(|(_, state)| state).filter(|state| *state != BuildState::Unknown)
}

fn built_says(state: BuildState) -> &'static str {
    match state {
        BuildState::Passed => "Builds passed",
        BuildState::Failed => "Build failed",
        BuildState::Running => "Builds running",
        BuildState::Stopped => "Build stopped",
        BuildState::Unknown => "Build status unknown",
    }
}

impl Main {
    /// None on a page without its code, and on a commit that was come to from elsewhere.
    fn commits_line(&self) -> Option<Line<'_>> {
        if self.covered() {
            return None;
        }
        let key = self.reading.detail_key.as_ref()?;
        let of = match key {
            DetailKey::Commit { .. } => self.above_of(key)?,
            DetailKey::Pr { .. } | DetailKey::Draft { .. } if self.on_code_page() => key.clone(),
            _ => return None,
        };
        let page = self.held_page(&of)?;
        let all = page.commits.as_slice();
        if all.is_empty() || self.is_trunk(key.repo(), page) {
            return None;
        }
        let here = match key {
            DetailKey::Commit { sha, .. } => {
                let is = |row: &CommitRow| row.commit.sha == *sha || same_commit(&row.commit.sha, sha);
                Some(all.iter().position(is)?)
            }
            _ => None,
        };
        Some(Line { repo: key.repo(), of, page, here, all })
    }

    pub(super) fn commits_in_front(&self) -> bool {
        self.commits_line().is_some()
    }

    /// The short hash of the commit in front and its title, known before it is read.
    pub(super) fn commit_named(&self) -> Option<(String, String)> {
        let line = self.commits_line();
        let read = match self.reading.detail() {
            Some(Load::Ready(c)) => c.commit.as_ref(),
            _ => None,
        };
        let commit = line.as_ref().and_then(|line| Some(&line.front()?.commit)).or(read)?;
        Some((commit.short().to_string(), commit.message.subject.clone()))
    }

    /// Whether the commit in front came since the page was last read, and whether the host lacks it.
    pub(super) fn commit_marks(&self) -> (bool, bool) {
        let line = self.commits_line();
        let marks = line.as_ref().and_then(|line| Some(self.marks_of(line, line.front()?)));
        marks.unwrap_or_default()
    }

    fn marks_of(&self, line: &Line, row: &CommitRow) -> (bool, bool) {
        (line.page.is_new(row), line.page.commit_unpushed(row, &self.push_view(line.repo, line.page)))
    }

    /// The next one and the one before.
    pub(super) fn commits_beside(&self) -> Vec<String> {
        let Some((line, here)) = self.commits_line().and_then(|line| line.here.map(|here| (line, here)))
        else {
            return Vec::new();
        };
        let beside = [here.checked_add(1), here.checked_sub(1)];
        beside.into_iter().filter_map(|at| Some(line.all.get(at?)?.commit.sha.clone())).collect()
    }

    /// Before a frame is drawn.
    pub(super) fn settle_commit_switch(&mut self, cx: &App) {
        self.nav.commits.menu.sweep(cx);
        // Left before it was read, it takes nothing along when it is come to again.
        if self.reading.along_in_front().is_none() {
            self.reading.takes_along = None;
        }
        if self.reading.missed.as_ref().is_some_and(|on| self.reading.detail_key.as_ref() != Some(&on.on)) {
            self.reading.missed = None;
        }
    }

    /// A press on the number of them. After a key's the keyboard is on what says which one is in front, and back on
    /// the page on that number again, as after every button that opens a page.
    pub(super) fn press_count(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.open_first_commit(cx);
        if matches!(ev, ClickEvent::Keyboard(_)) && self.commits_in_front() {
            window.focus(&self.nav.commits.keys(cx), cx);
        }
    }

    /// To the oldest commit of the page in front, from its top and with its first file, however it was left.
    pub(super) fn open_first_commit(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.reading.detail_repo() else { return };
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(first) = c.commits.first() else { return };
        self.go_in_place(DetailKey::Commit { repo, sha: first.commit.sha.clone() }, cx);
        if self.on_code_page() {
            self.reading.fill_pane(false);
        }
        if let Some((c, view)) = self.reading.front() {
            view.rest();
            view.to_top();
            if c.diff_files() > 0 {
                view.comes_with(0, c);
            }
        }
        crate::frames::notify(cx);
    }

    /// To another of them, in the place of the one in front: no step of the way back. From all their changes it is one.
    pub(super) fn go_to_commit(&mut self, at: usize, cx: &mut Context<Self>) {
        if self.nav.commits.menu.shut(cx) {
            crate::frames::notify(cx);
        }
        let Some(line) = self.commits_line().filter(|line| line.here != Some(at)) else { return };
        let Some(row) = line.all.get(at) else { return };
        let to = DetailKey::Commit { repo: line.repo, sha: row.commit.sha.clone() };
        let beside = line.here.is_some();
        let was = self.reading.along_to_a_commit().map(|was| was.code);
        let code = was.unwrap_or_else(|| self.on_code_page());
        let file = self.reading.file_taken();
        self.reading.takes_along = Some(Along { to: to.clone(), file, code });
        if beside {
            self.swap_to(to, cx);
            self.sheds_commits();
        } else {
            self.go_in_place(to, cx);
        }
        // Read before, it does not land again.
        self.reading.lays_along();
        self.prefetch_around(cx);
        crate::frames::notify(cx);
    }

    /// From one of them to the code of the page they are of, a step up the path.
    fn go_to_all_changes(&mut self, cx: &mut Context<Self>) {
        if self.nav.commits.menu.shut(cx) {
            crate::frames::notify(cx);
        }
        let Some(of) = self.commits_line().filter(|line| line.here.is_some()).map(|line| line.of) else {
            return;
        };
        let file = self.reading.file_taken();
        self.climb_to(Some(of), cx);
        self.reading.open_files(cx);
        let to = self.reading.detail_key.clone();
        self.reading.takes_along = to.map(|to| Along { to, file, code: true });
        self.reading.lays_along();
    }

    fn step_commit(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(here) = self.commits_line().and_then(|line| line.here) else { return };
        let to = if on { here.checked_add(1) } else { here.checked_sub(1) };
        let Some(to) = to else { return };
        self.go_to_commit(to, cx);
        let ends = self.commits_line().is_some_and(|line| to == if on { line.all.len() - 1 } else { 0 });
        // The arrow is off now, and the keyboard would be on nothing.
        if ends && control::by_keys(window) && control::here(window) {
            window.focus(&self.nav.commits.keys(cx), cx);
        }
    }

    fn toggle_commit_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::frames::notify(cx);
        if self.nav.commits.menu.shut(cx) {
            return;
        }
        let Some(line) = self.commits_line() else { return };
        let chosen = line.here.map_or(0, |here| here + 1);
        let takes = move_to(cx, |this: &mut Main, item: usize, _, cx| match item.checked_sub(1) {
            Some(at) => this.go_to_commit(at, cx),
            None => this.go_to_all_changes(cx),
        });
        let place = popup::Place::By(self.nav.commits.spot.clone());
        let menu = Menu::open(place, window, cx, takes).starts_at(Some(chosen)).holds(window, cx);
        self.nav.commits.menu.open(menu, (), cx);
    }

    fn commit_stepper(&self, cx: &App) -> Option<Stepper<'_>> {
        let line = self.commits_line()?;
        let title = |at: Option<usize>| Some(line.all.get(at?)?.commit.message.subject.clone());
        let beside = |on: bool| line.here.and_then(|h| if on { h.checked_add(1) } else { h.checked_sub(1) });
        let way = |on: bool, name: &'static str, end: &'static str| {
            let to = title(beside(on));
            let says = to.clone().map_or_else(|| Tip::of(end), |title| Tip::of(name).rows([title]));
            Way { goes: to.is_some(), name, says }
        };
        Some(Stepper {
            ids: &COMMITS,
            before: Before::Word("Commit"),
            here: line.here,
            of: line.all.len(),
            says: match line.here {
                Some(here) => format!("Commit {} of {}", here + 1, line.all.len()).into(),
                None => ALL.into(),
            },
            more: match title(line.here) {
                Some(title) => format!("{title}. {CHOOSE}").into(),
                None => CHOOSE.into(),
            },
            tip: CHOOSE,
            back: way(false, "Previous commit", "This is the first commit"),
            on: way(true, "Next commit", "This is the last commit"),
            open: self.nav.commits.menu.is_up(),
            spot: &self.nav.commits.spot,
            keys: Some(self.nav.commits.keys(cx)),
            step: Main::step_commit,
            menu: Main::toggle_commit_menu,
        })
    }

    /// Where one commit is in front: the control in the strip.
    pub(super) fn commit_switch(&self, lead: f32, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let stepper = self.commit_stepper(cx).filter(|of| of.here.is_some())?;
        Some(self.stepper(&stepper, lead, 0., t, cx))
    }

    /// Where all of them are: its button, and how wide it is.
    pub(super) fn all_changes_switch(&self, t: &Theme, cx: &mut Context<Self>) -> Option<(Div, f32)> {
        let stepper = self.commit_stepper(cx).filter(|of| of.here.is_none())?;
        let w = self.stepper_w(&stepper, cx);
        Some((self.stepper(&stepper, 0., 0., t, cx).flex_none(), w))
    }

    pub(super) fn commit_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, _) = self.nav.commits.menu.drawn(cx)?;
        let mut line = self.commits_line()?;
        line.here = *self.nav.commits.here.shows(menu.is_up(), || Some(line.here))?;
        menu.lists(line.items());
        let len = line.all.len() + 1;
        let seen = if left_out(SEEN, line.all.len()) == 0 { len } else { SEEN + 1 };
        let marks = line.all.iter().any(|row| built(line.page, &row.commit.sha).is_some());
        let rows = menu::rows(menu).max_h(px(high(seen))).aria_label("Commits");
        let mut rows = rows.when_some(menu.keys(), |rows, keys| rows.track_focus(&keys));
        let mut from = 0;
        for item in rows_drawn(&menu.scroll(), seen, len, menu.lit()) {
            let lit = (menu.lit() == Some(item)).then(|| menu.keyed());
            let el = self.commit_menu_row(&line, item, lit, marks, t);
            let el = el.when(lit.is_some() && menu.is_up(), |el| el.aria_active_descendant());
            rows = rows.children(room_of(from..item)).child(menu.item(item, el));
            from = item + 1;
        }
        let rows = rows.children(room_of(from..len));
        let w = MENU_W.min(self.reading.window_w - 2. * MENU_MARGIN);
        Some(menu::hung(t, menu, menu::body(t).w(px(w)).child(rows)))
    }

    /// `lit`: it is, and whether by a key. `marks`: some of them have a mark of their builds, whose room each has.
    fn commit_menu_row(
        &self,
        line: &Line,
        item: usize,
        lit: Option<bool>,
        marks: bool,
        t: &Theme,
    ) -> Stateful<Div> {
        let keyed = lit == Some(true);
        let at = item.checked_sub(1);
        let here = line.here == at;
        let row = at.and_then(|at| line.all.get(at));
        let title = row.map_or(ALL, |row| &row.commit.message.subject).to_string();
        let under = match row {
            Some(CommitRow { commit, .. }) => {
                format!("{} · {} · {}", commit.short(), commit.author, crate::when::short(&commit.date))
            }
            None => {
                let (commits, files) = (line.all.len(), line.page.files);
                format!("{commits} commit{} · {files} file{}", plural(commits), plural(files))
            }
        };
        let (new, unpushed) = row.map(|row| self.marks_of(line, row)).unwrap_or_default();
        let build = row.and_then(|row| built(line.page, &row.commit.sha));
        let status = [new.then_some("new"), unpushed.then_some("not pushed"), build.map(built_says)];
        let status: Vec<_> = status.into_iter().flatten().collect();
        let spoken = match (at, row) {
            (Some(at), Some(CommitRow { commit, .. })) => {
                let (place, when) = (at + 1, crate::when::short(&commit.date));
                let first = format!("{title}, commit {place} of {}", line.all.len());
                let rest = [commit.short().to_string(), commit.author.clone(), when.to_string()];
                let status = status.iter().map(|says| says.to_string());
                [first].into_iter().chain(rest).chain(status).collect::<Vec<_>>().join(", ")
            }
            _ => format!("{title}, {}", under.replace(" · ", ", ")),
        };
        let status = status.join(" · ");
        let tip = row.map(|row| {
            let when = format!("{} · {}", row.commit.author, crate::when::exact(&row.commit.date));
            Tip::of(title.clone()).rows([when, status].into_iter().filter(|says| !says.is_empty())).beside()
        });
        let cut = || div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();
        let words = div()
            .flex()
            .flex_col()
            .child(cut().when(here, |d| d.font_weight(FontWeight::MEDIUM)).child(title.clone()))
            .child(cut().typeset(t, Role::Small).text_color(t.text_muted).child(under.clone()));
        let build = marks.then(|| {
            let sign = build.map(|state| icon::draw(build_icon(state), build_tone(state).color(t)));
            div().flex_none().w(px(icon::SIZE)).children(sign.map(|sign| sign.size(px(icon::SIZE))))
        });
        menu::row_with(
            t,
            ("commits-menu-row", item),
            Some(menu::tick(t, here).into_any_element()),
            words,
            lit.is_some(),
        )
        .role(gpui::Role::MenuItemRadio)
        .debug_selector(move || format!("commits-menu-row-{item}"))
        .h(px(ROW_H))
        .aria_label(spoken)
        .aria_toggled(here.into())
        .when(new, |d| d.child(pill("new", Tone::Accent)))
        .when(unpushed, |d| d.child(pill("not pushed", Tone::Warning)))
        .children(build)
        .when_some(tip, |d, tip| d.tip_where(tip, keyed))
        .when(keyed, |d| d.relative().child(key_ring(t).rounded_md()))
    }
}

/// `rows` of the menu with what parts them.
fn high(rows: usize) -> f32 {
    rows as f32 * (ROW_H + menu::GAP) - menu::GAP
}

/// Those of `len` in sight and a few beyond, and the lit one wherever it is: the menu brings it into view.
fn rows_drawn(scroll: &ScrollHandle, seen: usize, len: usize, lit: Option<usize>) -> BTreeSet<usize> {
    let down = (-f32::from(scroll.offset().y)).max(0.) / (ROW_H + menu::GAP);
    let first = (down as usize).min(len.saturating_sub(seen));
    let drawn = first.saturating_sub(AHEAD)..(first + seen + 1 + AHEAD).min(len);
    drawn.chain(lit.filter(|lit| *lit < len)).collect()
}

/// The room of rows that are not drawn.
fn room_of(rows: std::ops::Range<usize>) -> Option<Div> {
    (!rows.is_empty()).then(|| div().flex_none().h(px(high(rows.len()))))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::app::{
        Layer, Load, Read,
        keyboard::tests::{Still, as_the_window},
        stackswitch::tests::{self as stack, drawn, press},
        steps,
    };
    use gpui::{Entity, TestAppContext, VisualTestContext, size};
    use murdock_core::forge::Build;
    use proptest::prelude::*;

    const PARTS: &[&str] =
        &["commits-switch", "commit-previous", "commits-menu", "commits-number", "commits-of", "commit-next"];

    fn key(n: usize) -> DetailKey {
        DetailKey::Commit { repo: 0, sha: steps::commit(n).commit.sha }
    }

    /// Commit `n` changes each of these files.
    pub(in crate::app) fn page_of(n: usize, files: &[&str]) -> crate::change::Change {
        let one = |f: &&str| {
            format!("diff --git a/{f} b/{f}\n--- a/{f}\n+++ b/{f}\n@@ -1,1 +1,1 @@\n-b\n+commit {n}\n")
        };
        let mut c = crate::page::tests::commit_of(&files.iter().map(one).collect::<String>());
        c.commit.as_mut().unwrap().sha = steps::commit(n).commit.sha;
        c
    }

    /// The page of a pull request of `of` commits, each that is read as `read` has it.
    pub(in crate::app) fn shows_page(
        main: &Entity<Main>,
        cx: &mut VisualTestContext,
        of: usize,
        read: &dyn Fn(usize) -> Option<crate::change::Change>,
    ) {
        stack::shows(main, cx, &stack::stack(2), 0);
        main.update(cx, |m, cx| {
            let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
            c.commits = (0..of).map(steps::commit).collect();
            let read = (0..of).filter_map(|n| Some((key(n), read(n)?, std::time::Instant::now())));
            m.reading.kept.extend(read);
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
    }

    /// Of a pull request of `of` commits the one at `at` is in front, come to by the number of them on its page and,
    /// where it is not the first, the menu. Each `read` says of is read, and changes those files.
    fn shows(
        main: &Entity<Main>,
        cx: &mut VisualTestContext,
        of: usize,
        at: usize,
        read: &dyn Fn(usize) -> Option<Vec<&'static str>>,
    ) {
        shows_page(main, cx, of, &|n| read(n).map(|files| page_of(n, &files)));
        press(cx, "commits-pill");
        if at > 0 {
            by_menu(cx, at);
        }
    }

    /// Each is there to be read, also again.
    fn can_be_read(main: &Entity<Main>, cx: &mut VisualTestContext, of: usize) {
        main.update(cx, |m, _| (0..of).for_each(|n| m.reading.keep(key(n), page_of(n, &["a.rs", "b.rs"]))));
    }

    /// To the commit at `at` by the menu, whose first row is all changes.
    fn by_menu(cx: &mut VisualTestContext, at: usize) {
        press(cx, "commits-menu");
        press(cx, nth("commits-menu-row", at + 1));
    }

    fn all(_: usize) -> Option<Vec<&'static str>> {
        Some(vec!["a.rs", "b.rs"])
    }

    pub(in crate::app) fn front(main: &Entity<Main>, cx: &VisualTestContext) -> Option<usize> {
        main.read_with(cx, |m, _| m.commits_line().and_then(|line| line.here))
    }

    fn file(main: &Entity<Main>, cx: &VisualTestContext) -> Option<String> {
        main.read_with(cx, |m, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { return None };
            Some(c.file_list[m.reading.detail_view.current_file(c)?].path.to_string())
        })
    }

    /// With no other test dragging the list of files wider meanwhile.
    fn at_one_width(test: fn(&mut TestAppContext)) {
        let _sizes = crate::page::SIZES.lock().unwrap_or_else(|held| held.into_inner());
        as_the_window(test);
    }

    /// The name of a part that is there more than once.
    fn nth(part: &str, n: usize) -> &'static str {
        format!("{part}-{n}").leak()
    }

    /// The law: of 2 to 12 commits each arrow goes one step, `>` to the newer one, and at an end nowhere. No part of
    /// the control or of the editor moves on the way, on the page as over its code, and the code stays the code.
    fn steps_one(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        for (of, w, code) in [(2, 1440., false), (5, 900., true), (9, 700., false), (12, 2560., true)] {
            cx.simulate_resize(size(px(w), px(900.)));
            shows(&main, cx, of, 0, &all);
            if code {
                main.update(cx, |m, cx| m.reading.open_files(cx));
                cx.run_until_parked();
            }
            let frame: &[&str] = if code { &["files-grip"] } else { &["files-grip", "width-grip"] };
            let mut still = Still::of(&[PARTS, frame].concat());
            let up = (0..of).map(|n| (n, "commit-next"));
            let down = (0..of).rev().map(|n| (n, "commit-previous"));
            for (n, arrow) in up.chain(down) {
                let when = format!("{n} of {of} at {w}, code {code}");
                assert_eq!(front(&main, cx), Some(n), "{when}");
                assert_eq!(main.read_with(cx, |m, _| m.on_code_page()), code, "{when}");
                still.holds(cx, &when);
                press(cx, arrow);
            }
            assert_eq!(front(&main, cx), Some(0));
        }
    }

    #[test]
    fn an_arrow_goes_one_commit_and_no_part_moves() {
        at_one_width(steps_one);
    }

    /// The menu goes to each, and its keys start at the one in front. Escape goes nowhere.
    fn lists(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        for (from, to) in (0..3).flat_map(|from| (0..3).map(move |to| (from, to))) {
            shows(&main, cx, 3, from, &all);
            by_menu(cx, to);
            assert_eq!(front(&main, cx), Some(to), "by the menu");

            shows(&main, cx, 3, from, &all);
            press(cx, "commits-menu");
            assert_eq!(main.read_with(cx, |m, _| m.top_layer()), Some(Layer::Dropdown));
            let (key, times) = if to < from { ("up", from - to) } else { ("down", to - from) };
            (0..times).for_each(|_| cx.simulate_keystrokes(key));
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert_eq!(front(&main, cx), Some(to), "by the keys");
            assert!(main.read_with(cx, |m, _| !m.nav.commits.menu.is_up()));

            press(cx, "commits-menu");
            cx.simulate_keystrokes("down escape");
            cx.run_until_parked();
            assert_eq!(front(&main, cx), Some(to));
        }
    }

    #[test]
    fn the_menu_goes_to_each_commit() {
        as_the_window(lists);
    }

    /// However many steps were made, by arrow or by the menu, the mouse's back and the strip's arrow are one step from the
    /// pull request, and what was behind that is behind it still.
    fn back(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        for ways in [
            &["commit-next"][..],
            &["commit-next", "commit-next", "commit-previous", "commit-next"],
            &["3", "0", "commit-next", "0"],
        ] {
            for up in [false, true] {
                shows(&main, cx, 4, 1, &all);
                ways.iter().for_each(|way| match way.parse() {
                    Ok(at) => by_menu(cx, at),
                    Err(_) => press(cx, way),
                });
                main.update_in(cx, |m, window, cx| match up {
                    true => m.go_up(window, cx),
                    false => m.page_back(window, cx),
                });
                cx.run_until_parked();
                let key = main.read_with(cx, |m, _| m.reading.detail_key.clone());
                assert_eq!(key, Some(DetailKey::Pr { repo: 0, id: 101 }), "{ways:?}, up {up}");
                main.update(cx, |m, cx| m.climb_to(None, cx));
                assert!(main.read_with(cx, |m, _| m.at_home()));
            }
        }
    }

    #[test]
    fn a_step_to_another_commit_is_no_step_of_the_way_back() {
        as_the_window(back);
    }

    /// The file in front stays there where the commit has it, alone in the tabs, and else its own first one is. So
    /// too where the commit is read only after the press, or after more than one, and the code has the window.
    fn stays(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        let files = |n: usize| match n {
            0 | 1 => vec!["a.rs", "b.rs", "c.rs"],
            2 => vec!["b.rs", "c.rs"],
            _ => vec!["a.rs"],
        };
        for (later, code) in [(false, false), (false, true), (true, false), (true, true)] {
            shows(&main, cx, 4, 0, &|n| (!later || n == 0).then(|| files(n)));
            main.update(cx, |m, cx| {
                if code {
                    m.reading.open_files(cx);
                }
                let (c, view) = m.reading.front().unwrap();
                view.open_file(0, 1, c);
            });
            cx.run_until_parked();
            let mut still = Still::of(PARTS);
            still.holds(cx, "before");
            press(cx, "commit-next");
            if later {
                main.update(cx, |m, cx| {
                    m.reading.detail = Some(Read::new());
                    assert!(m.reading.along_in_front().is_some());
                    crate::frames::notify(cx);
                });
                cx.run_until_parked();
                still.holds(cx, "while it is read");
                assert_eq!(main.read_with(cx, |m, _| m.on_code_page()), code);
            } else {
                assert_eq!(file(&main, cx).as_deref(), Some("b.rs"));
            }
            press(cx, "commit-next");
            if later {
                main.update(cx, |m, cx| {
                    m.reading.detail = Some(Read::new());
                    assert!(m.reading.along_in_front().is_some());
                    m.deliver(&key(2), Ok(page_of(2, &files(2))), cx);
                });
                cx.run_until_parked();
            }
            let when = format!("later {later}, code {code}");
            assert_eq!(file(&main, cx).as_deref(), Some("b.rs"), "{when}");
            assert_eq!(main.read_with(cx, |m, _| m.on_code_page()), code, "{when}");
            still.holds(cx, &when);
            if !later {
                by_menu(cx, 0);
                by_menu(cx, 1);
                main.update(cx, |m, _| {
                    let (c, view) = m.reading.front().unwrap();
                    view.open_file(0, 2, c);
                });
                press(cx, "commit-next");
                assert_eq!(file(&main, cx).as_deref(), Some("c.rs"), "one that was read before, {when}");
                press(cx, "commit-next");
                assert_eq!(file(&main, cx).as_deref(), Some("a.rs"), "it has no c.rs, {when}");
                press(cx, "commit-previous");
                assert_eq!(file(&main, cx).as_deref(), Some("c.rs"), "past one without it, {when}");
                by_menu(cx, 0);
                main.update(cx, |m, _| {
                    let (c, view) = m.reading.front().unwrap();
                    view.open_file(0, 0, c);
                });
                press(cx, "commit-next");
                press(cx, "commit-next");
                assert_eq!(file(&main, cx).as_deref(), Some("c.rs"), "it has no a.rs, {when}");
                main.update(cx, |m, _| {
                    let (c, view) = m.reading.front().unwrap();
                    view.open_file(0, 0, c);
                });
                press(cx, "commit-previous");
                assert_eq!(file(&main, cx).as_deref(), Some("b.rs"), "another was opened, {when}");
            }
        }
    }

    #[test]
    fn the_file_in_front_stays_in_front() {
        as_the_window(stays);
    }

    /// Alone in its pull request a commit has the menu, for all changes, and no arrows. One come to from elsewhere has
    /// its hash in the path and neither.
    fn alone(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        shows(&main, cx, 1, 0, &all);
        drawn(cx, "commits-menu");
        assert!(cx.debug_bounds("commit-next").is_none() && cx.debug_bounds("path-here").is_none());
        shows(&main, cx, 3, 0, &all);
        drawn(cx, "commit-next");
        assert!(cx.debug_bounds("path-here").is_none(), "the control stands in its place");
        main.update(cx, |m, cx| {
            m.reading.keep(key(7), page_of(7, &["a.rs"]));
            m.go_in_place(key(7), cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("commits-switch").is_none(), "not one of its commits");
        drawn(cx, "path-here");
    }

    #[test]
    fn a_commit_alone_has_no_arrows() {
        as_the_window(alone);
    }

    /// One that was left before it was read is come to later as any other.
    fn left(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        shows(&main, cx, 3, 0, &|n| (n == 0).then(|| vec!["a.rs", "b.rs"]));
        main.update(cx, |m, cx| m.reading.open_files(cx));
        press(cx, "commit-next");
        assert!(main.read_with(cx, |m, _| m.reading.along_in_front().is_some()));
        main.update_in(cx, |m, window, cx| m.page_back(window, cx));
        cx.run_until_parked();
        assert!(main.read_with(cx, |m, _| m.reading.takes_along.is_none()));
    }

    #[test]
    fn a_commit_left_before_it_was_read_takes_nothing_along() {
        as_the_window(left);
    }

    /// The editor stands where it stood on a commit that changes no file, on the page and over the code.
    fn bare(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        for code in [false, true] {
            shows(&main, cx, 4, 0, &|n| Some(if n == 1 { vec![] } else { vec!["a.rs"] }));
            if code {
                main.update(cx, |m, cx| m.reading.open_files(cx));
                cx.run_until_parked();
            }
            let mut still = Still::of(&[PARTS, &["files-grip"]].concat());
            for n in [0, 1, 2, 1, 0] {
                by_menu(cx, n);
                assert_eq!(front(&main, cx), Some(n), "code {code}");
                still.holds(cx, format!("{n}, code {code}"));
            }
        }
    }

    #[test]
    fn a_commit_of_no_files_keeps_the_editor() {
        at_one_width(bare);
    }

    /// The law: every row of the menu is as high as the next, all of them are in sight unless more than three would
    /// be left out, the one in front and the lit one always are, and no more are drawn than that takes. Whatever
    /// their number, the menu's first row and the page under it stand in one place. That of one alone is further left,
    /// as it has no arrow before it.
    fn sizes(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        for w in [1280., 1440., 2560.] {
            cx.simulate_resize(size(px(w), px(900.)));
            let mut still = Still::of(&["commits-menu-row-0", "files-grip"]);
            for of in [1, 5, 8, 9, 10, 11, 12, 60] {
                let when = format!("{of} at {w}");
                shows(&main, cx, of, 0, &all);
                press(cx, "commits-menu");
                still.stood.take_if(|_| of == 5);
                still.holds(cx, &when);
                let rows = |cx: &mut VisualTestContext| {
                    (0..=of)
                        .filter_map(|n| Some((n, cx.debug_bounds(nth("commits-menu-row", n))?)))
                        .collect::<Vec<_>>()
                };
                let all_up = rows(cx);
                assert!(all_up.iter().all(|(_, row)| row.size.height == px(ROW_H)), "{when}");
                let seen = if of > 11 { SEEN } else { of };
                let view =
                    main.read_with(cx, |m, cx| m.nav.commits.menu.drawn(cx).unwrap().0.scroll().bounds());
                let sees = |row: &gpui::Bounds<gpui::Pixels>| {
                    row.top() >= view.top() - px(0.5) && row.bottom() <= view.bottom() + px(0.5)
                };
                assert_eq!(all_up.iter().filter(|(_, row)| sees(row)).count(), seen + 1, "{when}");
                for (key, lit) in [("end", of), ("up", of - 1), ("home", 0)] {
                    cx.simulate_keystrokes(key);
                    cx.run_until_parked();
                    for _ in 0..2 {
                        cx.update(|window, cx| window.simulate_next_frame(cx));
                        cx.run_until_parked();
                    }
                    let up = rows(cx);
                    assert!(up.len() <= seen + 2 * AHEAD + 3, "{} drawn, {when}", up.len());
                    let row =
                        up.iter().find(|(n, _)| *n == lit).unwrap_or_else(|| panic!("no {lit}, {when}"));
                    assert!(sees(&row.1), "{lit} after {key}: {:?} in {view:?}, {when}", row.1);
                }
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
            }
        }
    }

    #[test]
    fn the_menu_shows_what_it_has_room_for() {
        at_one_width(sizes);
    }

    /// Only the last ones stepped through stay open.
    fn many(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        shows(&main, cx, 60, 0, &all);
        let open = |cx: &mut VisualTestContext| main.read_with(cx, |m, _| m.tabs.len());
        let before = open(cx);
        for n in 0..60 {
            assert_eq!(front(&main, cx), Some(n));
            assert!(open(cx) <= before + crate::app::tabs::KEPT + 1, "{} open at {n}", open(cx));
            press(cx, "commit-next");
        }
        main.update_in(cx, |m, window, cx| m.page_back(window, cx));
        cx.run_until_parked();
        let key = main.read_with(cx, |m, _| m.reading.detail_key.clone());
        assert_eq!(key, Some(DetailKey::Pr { repo: 0, id: 101 }));
    }

    #[test]
    fn many_commits_keep_few_pages() {
        as_the_window(many);
    }

    /// A build is told of the commit it ran on, by its whole hash or a long start of it, and of no other.
    #[test]
    fn a_build_is_told_of_its_own_commit() {
        let mut c = crate::change::tests::pr_change(Vec::new());
        let on = |state, ran_on| Build { ran_on, ..Build::new("test", state) };
        let sha = |n: usize| steps::commit(n).commit.sha;
        c.builds = vec![
            on(BuildState::Passed, Some(RanOn::Commit(sha(1)))),
            on(BuildState::Failed, Some(RanOn::Commit(sha(1)))),
            on(BuildState::Passed, Some(RanOn::Commit(sha(2)))),
            on(BuildState::Failed, Some(RanOn::Merge(sha(3)))),
            on(BuildState::Failed, None),
            on(BuildState::Unknown, Some(RanOn::Commit(sha(4)))),
        ];
        let says: Vec<_> = (0..5).map(|n| built(&c, &sha(n))).collect();
        assert_eq!(says, [None, Some(BuildState::Failed), Some(BuildState::Passed), None, None]);
    }

    #[derive(Debug, Clone, Copy)]
    enum Act {
        Count,
        Commit(usize),
        AllChanges,
        Step(bool),
        Expand,
        Collapse,
        Up,
        Back,
        Forward,
        /// The page in front is read again.
        Again,
    }

    /// What is in front: the page or a commit of it, whether its code has the window, and the commit Forward goes to.
    #[derive(Debug, Clone, Copy, PartialEq, Default)]
    struct At {
        commit: Option<usize>,
        code: bool,
        ahead: Option<usize>,
    }

    const OF: usize = 4;

    impl At {
        fn then(self, act: Act) -> At {
            let At { commit, code, .. } = self;
            let to = |n: usize, code| At { commit: Some(n), code, ahead: None };
            match act {
                Act::Count if commit.is_none() && !code => to(0, false),
                Act::Commit(n) if (commit.is_some() || code) && commit != Some(n) => to(n, code),
                Act::AllChanges if commit.is_some() => At { commit: None, code: true, ahead: commit },
                Act::Step(on) => {
                    match commit.and_then(|n| if on { n.checked_add(1) } else { n.checked_sub(1) }) {
                        Some(n) if n < OF => to(n, code),
                        _ => self,
                    }
                }
                Act::Expand => At { code: true, ..self },
                Act::Collapse => At { code: false, ..self },
                Act::Up | Act::Back if code => At { code: false, ..self },
                Act::Up | Act::Back if commit.is_some() => At { commit: None, code: false, ahead: commit },
                Act::Forward if commit.is_none() && self.ahead.is_some() => {
                    At { commit: self.ahead, code: false, ahead: None }
                }
                _ => self,
            }
        }
    }

    fn acts() -> impl Strategy<Value = Vec<Act>> {
        let act = prop_oneof![
            4 => Just(Act::Count),
            4 => (0..OF).prop_map(Act::Commit),
            3 => Just(Act::AllChanges),
            4 => any::<bool>().prop_map(Act::Step),
            2 => Just(Act::Expand),
            1 => Just(Act::Collapse),
            2 => Just(Act::Up),
            2 => Just(Act::Back),
            3 => Just(Act::Forward),
            1 => Just(Act::Again),
        ];
        prop::collection::vec(act, 1..30)
    }

    /// The law: however a person goes between a pull request, all its changes and its commits, a commit is one step
    /// from the page it is of, all its changes are that page's code, and Forward finds the commit that was left.
    fn goes_round(cx: &mut TestAppContext, acts: &[Act]) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        shows(&main, cx, OF, 0, &all);
        main.update(cx, |m, cx| m.climb_to(Some(DetailKey::Pr { repo: 0, id: 101 }), cx));
        cx.run_until_parked();
        let mut at = At { ahead: Some(0), ..At::default() };
        for (n, act) in acts.iter().enumerate() {
            let there = at.commit.is_some() || at.code;
            can_be_read(&main, cx, OF);
            match *act {
                Act::Count if !there => press(cx, "commits-pill"),
                Act::Commit(to) if there => by_menu(cx, to),
                Act::AllChanges if there => {
                    press(cx, "commits-menu");
                    press(cx, "commits-menu-row-0");
                }
                Act::Step(on) if at.commit.is_some() => {
                    press(cx, if on { "commit-next" } else { "commit-previous" })
                }
                Act::Expand => main.update(cx, |m, cx| m.reading.open_files(cx)),
                Act::Collapse => main.update(cx, |m, cx| {
                    m.reading.fill_pane(false);
                    crate::frames::notify(cx)
                }),
                // From the page both lead to the list.
                Act::Up if there => main.update_in(cx, |m, window, cx| m.go_up(window, cx)),
                Act::Back if there => main.update_in(cx, |m, window, cx| m.page_back(window, cx)),
                Act::Forward => main.update(cx, |m, cx| m.page_forward(cx)),
                Act::Again if at.commit.is_some() => main.update(cx, |m, cx| {
                    let front = m.reading.detail_key.clone().unwrap();
                    m.reading.rereading = Some(front.clone());
                    m.deliver(&front, Ok(page_of(at.commit.unwrap(), &["a.rs", "b.rs"])), cx)
                }),
                _ => {}
            }
            cx.run_until_parked();
            at = at.then(*act);
            let when = format!("{n}: {act:?} of {acts:?}");
            main.read_with(cx, |m, _| {
                let pr = DetailKey::Pr { repo: 0, id: 101 };
                let now = at.commit.map_or(pr.clone(), key);
                assert_eq!(m.reading.detail_key.as_ref(), Some(&now), "{when}");
                assert_eq!(m.on_code_page(), at.code, "{when}");
                let way: Vec<_> = m.way().into_iter().map(|(_, key)| key).collect();
                assert_eq!(way, at.commit.map(|_| pr).into_iter().collect::<Vec<_>>(), "{when}");
                let line = m.commits_line().map(|line| line.here);
                assert_eq!(line, (at.commit.is_some() || at.code).then_some(at.commit), "{when}");
            });
        }
    }

    #[test]
    fn a_commit_is_one_step_from_its_page() {
        let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig::with_cases(24));
        let ran = runner.run(&acts(), |acts| {
            as_the_window(|cx| goes_round(cx, &acts));
            Ok(())
        });
        ran.unwrap();
    }

    /// The file that is read goes along to all changes and from there to a commit.
    fn file_goes(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        shows(&main, cx, 3, 0, &all);
        main.update(cx, |m, cx| {
            let of = DetailKey::Pr { repo: 0, id: 101 };
            let commits = (0..3).map(steps::commit).collect();
            let mut whole = page_of(0, &["a.rs", "b.rs", "c.rs"]);
            (whole.commit, whole.commits) = (None, commits);
            whole.pr = m.held_page(&of).unwrap().pr.clone();
            m.climb_to(Some(of.clone()), cx);
            m.deliver(&of, Ok(whole), cx);
        });
        cx.run_until_parked();
        can_be_read(&main, cx, 3);
        press(cx, "commits-pill");
        main.update(cx, |m, _| {
            let (c, view) = m.reading.front().unwrap();
            view.open_file(0, 1, c);
        });
        press(cx, "commits-menu");
        press(cx, "commits-menu-row-0");
        assert_eq!((front(&main, cx), file(&main, cx).as_deref()), (None, Some("b.rs")));
        by_menu(cx, 2);
        assert_eq!((front(&main, cx), file(&main, cx).as_deref()), (Some(2), Some("b.rs")));
        assert!(main.read_with(cx, |m, _| m.on_code_page()));
        main.update_in(cx, |m, window, cx| {
            m.go_up(window, cx);
            m.go_up(window, cx);
        });
        cx.run_until_parked();
        can_be_read(&main, cx, 3);
        press(cx, "commits-pill");
        assert_eq!((front(&main, cx), file(&main, cx).as_deref()), (Some(0), Some("a.rs")), "from its start");
    }

    #[test]
    fn the_file_goes_along_to_all_changes() {
        as_the_window(file_goes);
    }

    /// What is not committed is in no diff of the page, and is come to from there also where that is empty.
    fn not_committed(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        shows(&main, cx, 2, 0, &all);
        for files in [0, 3] {
            main.update(cx, |m, cx| {
                m.climb_to(Some(DetailKey::Pr { repo: 0, id: 101 }), cx);
                let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
                (c.files, c.uncommitted) = (files, 2);
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            press(cx, "side-words code-uncommitted");
            let key = main.read_with(cx, |m, _| m.reading.detail_key.clone());
            assert!(matches!(key, Some(DetailKey::Uncommitted { repo: 0, .. })), "{key:?} of {files}");
        }
    }

    #[test]
    fn what_is_not_committed_is_one_press_away() {
        as_the_window(not_committed);
    }

    /// Once one is in front, the one after it and the one before are read.
    #[gpui::test]
    fn the_commits_beside_are_read_ahead(cx: &mut TestAppContext) {
        let (main, cx, _, _, dir) = crate::app::detail::read::follows_writes::page_up(cx);
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=ann", "-c", "user.email=ann@example.com"];
            let out = std::process::Command::new("git").args(who).args(args).current_dir(dir.path()).output();
            String::from_utf8(out.unwrap().stdout).unwrap().trim().to_string()
        };
        let shas: Vec<String> = (0..5)
            .map(|n| {
                git(&["commit", "-q", "--allow-empty", "-m", &format!("c{n}")]);
                git(&["rev-parse", "HEAD"])
            })
            .collect();
        stack::shows(&main, cx, &stack::stack(2), 0);
        let key = |n: usize| DetailKey::Commit { repo: 0, sha: shas[n].clone() };
        main.update(cx, |m, cx| {
            let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
            c.commits = (0..5).map(steps::commit).collect();
            c.commits.iter_mut().zip(&shas).for_each(|(row, sha)| row.commit.sha = sha.clone());
            m.go_in_place(key(2), cx);
        });
        let held = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.executor().advance_clock(crate::app::tabs::PREFETCH_WAIT);
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                (0..5).filter(|n| m.reading.kept.iter().any(|(k, ..)| *k == key(*n))).collect::<Vec<_>>()
            })
        };
        assert_eq!(held(cx), [1, 3]);
        main.update(cx, |m, cx| m.go_to_commit(3, cx));
        assert!(main.read_with(cx, |m, _| matches!(m.reading.detail(), Some(Load::Ready(_)))), "at once");
        assert_eq!(held(cx), [1, 4], "the one just left stays open as it was");
    }
}
