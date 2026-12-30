//! The stack of the pull request in front, in the strip: one step down it, one up it, and a menu of all of it.

use super::detail::rail::{Standing, numbered};
use super::selector::move_to;
use super::tabs::{ChangeKey, DetailKey};
use super::{Load, Main, Pane, Reading};
use crate::icon::{self, Icon};
use crate::menu::{self, Item, Menu, Shown};
use crate::popup::{self, Spot};
use crate::select;
use crate::theme::{STRIP_ITEM_H, Theme};
use crate::typo::{Role, Size, Typeset};
use crate::ui::{Tip, Tips, control};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, ClickEvent, Context, Div, FocusHandle, FontWeight, SharedString,
    Stateful, Window, canvas, div, px, size,
};
use murdock_core::stack::BranchInfo;

const ARROW_W: f32 = 24.;
/// From the repository to it.
pub(super) const LEAD: f32 = 8.;
const LINE_W: f32 = 1.;
/// In the place of the number where every commit is in front.
pub(super) const ALL: &str = "All changes";
const PAD: f32 = 8.;
const GAP: f32 = 6.;
const WORDS_GAP: f32 = 4.;
const MENU_W: f32 = 440.;
const MENU_H: f32 = 420.;
/// The most that how one stands takes from its title.
const SAYS_W: f32 = 190.;

#[derive(Default)]
pub(super) struct State {
    pub(super) menu: Shown<()>,
    /// What the menu lists: choosing another turns the page, and the stack in front with it.
    listed: popup::Kept<Line>,
    spot: Spot,
    /// This page came up before its repository was read. Its strip keeps the control's room until it is known to
    /// have no stack, and where it has one for as long as it is up.
    held: Option<DetailKey>,
    /// Whether that was still so as of the last frame.
    pub(super) unread: bool,
    /// The stack as last read. It stands while the rows are read again after a write.
    last: Option<Line>,
}

/// Where the page in front stands.
#[derive(Clone)]
pub(super) struct Line {
    repo: usize,
    here: usize,
    /// What lands first is the first.
    all: Vec<BranchInfo>,
    /// Where more than one stands on the one in front, those that `all` does not go on with.
    besides: Vec<BranchInfo>,
}

impl Line {
    pub(super) fn all(&self) -> &[BranchInfo] {
        &self.all
    }

    /// The menu's items, as they stand in it.
    fn listed(&self) -> impl Iterator<Item = &BranchInfo> {
        self.all.iter().chain(&self.besides)
    }

    fn forks(&self) -> bool {
        !self.besides.is_empty()
    }

    fn step(&self, up: bool) -> Option<&BranchInfo> {
        let at = if up { self.here.checked_add(1) } else { self.here.checked_sub(1) };
        self.all.get(at?)
    }
}

/// One step back, one on, and a menu of all there are: the strip's control of a stack, and of the commits of a pull
/// request (`commitswitch`).
pub(super) struct Stepper<'a> {
    pub(super) ids: &'static Ids,
    pub(super) before: Before,
    /// From 0. None where all of them are in front: then there is one button, which says so.
    pub(super) here: Option<usize>,
    pub(super) of: usize,
    /// What a screen reader says of its middle, and the tooltip there.
    pub(super) says: SharedString,
    /// What it says after that.
    pub(super) more: SharedString,
    pub(super) tip: &'static str,
    pub(super) back: Way,
    pub(super) on: Way,
    pub(super) open: bool,
    pub(super) spot: &'a Spot,
    /// The keyboard's place on its middle, for who puts it there.
    pub(super) keys: Option<FocusHandle>,
    pub(super) step: fn(&mut Main, bool, &mut Window, &mut Context<Main>),
    pub(super) menu: fn(&mut Main, &mut Window, &mut Context<Main>),
}

/// What stands before the number, and goes first where it gets tight.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Before {
    Sign(Icon),
    Word(&'static str),
}

/// The names of its parts.
pub(super) struct Ids {
    pub(super) slot: &'static str,
    pub(super) whole: &'static str,
    pub(super) previous: &'static str,
    pub(super) menu: &'static str,
    pub(super) sign: &'static str,
    pub(super) number: &'static str,
    pub(super) of: &'static str,
    pub(super) next: &'static str,
}

/// An arrow. At an end it goes nowhere.
pub(super) struct Way {
    pub(super) goes: bool,
    pub(super) name: &'static str,
    pub(super) says: Tip,
}

const STACK: Ids = Ids {
    slot: "stack-slot",
    whole: "stack-switch",
    previous: "stack-previous",
    menu: "stack-menu",
    sign: "stack-sign",
    number: "stack-number",
    of: "stack-of",
    next: "stack-next",
};

/// What it shows, the most first. A narrow strip takes from it in this order, once the names in it are cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shape {
    Whole,
    /// Without what stands before the number.
    Plain,
    /// The menu alone, which goes everywhere the arrows go.
    Menu,
}

impl Shape {
    const ALL: [Shape; 3] = [Shape::Whole, Shape::Plain, Shape::Menu];
}

/// The room of each of its words, 0 for one that is not there.
#[derive(Clone, Copy, Default)]
struct Words {
    before: f32,
    number: f32,
    of: f32,
    /// That of the sign a menu opens by.
    caret: f32,
    arrows: f32,
}

impl Words {
    fn middle(self, shape: Shape) -> f32 {
        let before = if shape == Shape::Whole { self.before } else { 0. };
        2. * PAD + before + self.number + self.of + self.caret
    }

    fn whole(self, shape: Shape) -> f32 {
        self.middle(shape) + if shape == Shape::Menu { 0. } else { self.arrows }
    }
}

fn named(info: &BranchInfo) -> String {
    match numbered(info) {
        Some(id) => format!("#{id} {}", info.title),
        None => info.title.clone(),
    }
}

/// The first of these that fits in the width it is given, each with its own. Where none does, none is drawn.
fn widest(of: Vec<(f32, AnyElement)>) -> impl IntoElement {
    let fits = canvas(
        move |bounds, window, cx| {
            // A layout's shares leave less than half a pixel over.
            let fits = |(w, _): &(f32, AnyElement)| px(*w) <= bounds.size.width + px(0.5);
            let (w, mut el) = of.into_iter().find(fits)?;
            let room = size(px(w), bounds.size.height).map(AvailableSpace::Definite);
            el.layout_as_root(room, window, cx);
            el.prepaint_at(bounds.origin, window, cx);
            Some(el)
        },
        |_, el, window, cx| {
            el.into_iter().for_each(|mut el| el.paint(window, cx));
        },
    );
    fits.size_full()
}

impl Main {
    /// The branch of the pull request in front, as the list has it: known before the page is read.
    fn branch_in_front(&self) -> Option<(usize, String)> {
        match self.reading.detail_key.as_ref()?.change() {
            ChangeKey::Draft { repo, branch } => Some((repo, branch)),
            ChangeKey::Pr { repo, id } => {
                let is = |i: &&BranchInfo| i.pr.as_ref().is_some_and(|p| p.id == id);
                let listed =
                    self.home.branches(repo).into_iter().flatten().find(is).map(|i| i.branch.clone());
                let read = || match self.reading.detail()? {
                    Load::Ready(c) => c.branch().map(str::to_string),
                    _ => None,
                };
                listed.or_else(read).map(|branch| (repo, branch))
            }
            _ => None,
        }
    }

    pub(super) fn stack_in_front(&self) -> Option<Line> {
        if self.covered() {
            return None;
        }
        self.stack_read().or_else(|| {
            let line = self.nav.stack.last.as_ref().filter(|line| self.read_again(line.repo))?;
            let front = self.reading.detail_key.as_ref()?;
            let here = line.all.iter().position(|i| self.home.key_of_info(line.repo, i) == *front)?;
            let besides = if here == line.here { line.besides.clone() } else { Vec::new() };
            Some(Line { here, besides, ..line.clone() })
        })
    }

    fn read_again(&self, repo: usize) -> bool {
        self.repos.get(repo).is_some_and(|r| r.read.reading == Reading::OutdatedByWrite)
    }

    /// Whether it is not known yet what of this repository is a stack.
    pub(super) fn stacks_unread(&self, repo: usize) -> bool {
        let read = self.repos.get(repo).map(|r| &r.read.state);
        matches!(self.home.rows(), Load::Loading) || matches!(read, Some(Load::Loading))
    }

    /// The same of the change in front.
    pub(super) fn stack_unread(&self) -> bool {
        self.reading.detail_key.as_ref().is_some_and(|key| {
            let one = matches!(key.change(), ChangeKey::Pr { .. } | ChangeKey::Draft { .. });
            one && self.stacks_unread(key.repo())
        })
    }

    fn stack_read(&self) -> Option<Line> {
        let (repo, branch) = self.branch_in_front()?;
        let all = self.chain_shown(repo, &branch);
        let here = all.iter().position(|i| i.branch == branch).filter(|_| all.len() > 1)?;
        let mut besides = self.home.ways_on(repo, &branch);
        besides.retain(|way| all.iter().all(|i| i.branch != way.branch));
        Some(Line { repo, here, all, besides })
    }

    /// Before a frame is drawn.
    pub(super) fn settle_stack_switch(&mut self, cx: &App) {
        let unread = self.stack_unread();
        let line = self.stack_in_front();
        let front = self.reading.detail_key.as_ref();
        let again = front.is_some_and(|key| self.read_again(key.repo()));
        let alone = !unread && !again && line.is_none();
        let stack = &mut self.nav.stack;
        stack.last = line;
        stack.unread = unread;
        stack.menu.sweep(cx);
        match unread {
            true => stack.held = front.cloned(),
            false => drop(stack.held.take_if(|held| alone || Some(&*held) != front)),
        }
    }

    /// To another of the stack, in the place of the one in front: from its page to its page, and from its code to its
    /// code. No step of the way back.
    fn switch_to(&mut self, repo: usize, info: BranchInfo, cx: &mut Context<Self>) {
        if self.nav.stack.menu.shut(cx) {
            crate::frames::notify(cx);
        }
        self.switch_to_key(self.home.key_of_info(repo, &info), cx);
    }

    pub(super) fn switch_to_key(&mut self, to: DetailKey, cx: &mut Context<Self>) {
        let pane = self.reading.pane;
        if self.reading.detail_key.as_ref() == Some(&to) {
            return;
        }
        self.swap_to(to, cx);
        match pane {
            Pane::Files => self.reading.open_files(cx),
            pane => {
                self.collapse_code();
                self.reading.show_pane(pane, cx)
            }
        }
    }

    pub(super) fn step_in_stack(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.stack_in_front() else { return };
        if up && line.forks() {
            return self.toggle_stack_menu(window, cx);
        }
        if let Some(to) = line.step(up).cloned() {
            self.switch_to(line.repo, to, cx);
        }
    }

    fn toggle_stack_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::frames::notify(cx);
        if self.nav.stack.menu.shut(cx) {
            return;
        }
        let Some(line) = self.stack_in_front() else { return };
        let takes = move_to(cx, |this: &mut Main, ix: usize, _, cx| {
            let Some(line) = this.stack_in_front() else { return };
            if let Some(info) = line.listed().nth(ix).cloned() {
                this.switch_to(line.repo, info, cx);
            }
        });
        let place = popup::Place::By(self.nav.stack.spot.clone());
        let menu = Menu::open(place, window, cx, takes).starts_at(Some(line.here));
        self.nav.stack.menu.open(menu, (), cx);
    }

    /// As wide at every place: the number has the room of the widest one there.
    fn words_of(&self, before: Before, here: Option<usize>, of: usize, cx: &App) -> Words {
        let w = |text: String| self.word_w(&text.into(), cx);
        let caret = GAP + icon::SIZE_SM;
        let (before, caret) = match before {
            Before::Sign(_) => (icon::SIZE + GAP, 0.),
            Before::Word(word) if here.is_some() => (w(word.into()) + WORDS_GAP, caret),
            Before::Word(_) => return Words { of: w(ALL.into()), caret, ..Words::default() },
        };
        Words {
            before,
            number: (1..=of).map(|n| w(n.to_string())).fold(0., f32::max) + WORDS_GAP,
            of: w(format!("of {of}")),
            caret,
            arrows: if of > 1 { 2. * (ARROW_W + LINE_W) } else { 0. },
        }
    }

    pub(super) fn stack_switch(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let line = self.stack_in_front();
        let kept = self.nav.stack.held.is_some() && self.nav.stack.held == self.reading.detail_key;
        // Room for a stack of up to 99.
        let room = if kept {
            self.words_of(Before::Sign(Icon::Stacks), Some(0), 99, cx).whole(Shape::Whole)
        } else {
            0.
        };
        let Some(line) = line else { return kept.then(|| slot(STACK.slot, LEAD, room)) };
        let next = match line.step(true) {
            Some(_) if line.forks() => {
                Tip::of(format!("{} stand on this one: choose one", line.besides.len() + 1))
            }
            Some(to) => Tip::of("Next in the stack").rows([named(to)]),
            None => Tip::of("This is the last of the stack: nothing stands on it"),
        };
        let previous = match line.step(false) {
            Some(to) => Tip::of("Previous in the stack").rows([named(to)]),
            None => Tip::of("This is the first of the stack: it lands first"),
        };
        let stepper = Stepper {
            ids: &STACK,
            before: Before::Sign(Icon::Stacks),
            here: Some(line.here),
            of: line.all.len(),
            says: format!("{} of {} in the stack", line.here + 1, line.all.len()).into(),
            more: "The pull requests of this stack".into(),
            tip: "The pull requests of this stack",
            back: Way { goes: line.step(false).is_some(), name: "Previous in the stack", says: previous },
            on: Way { goes: line.step(true).is_some(), name: "Next in the stack", says: next },
            open: self.nav.stack.menu.is_up(),
            spot: &self.nav.stack.spot,
            keys: None,
            step: Main::step_in_stack,
            menu: Main::toggle_stack_menu,
        };
        Some(self.stepper(&stepper, LEAD, room, t, cx))
    }

    /// `lead` is what it keeps free before it, and `room` the least it is given where there is any.
    pub(super) fn stepper(
        &self,
        of: &Stepper,
        lead: f32,
        room: f32,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let words = self.words_of(of.before, of.here, of.of, cx);
        let shapes = Shape::ALL.map(|shape| (words.whole(shape), of.shaped(shape, words, t, cx)));
        slot(of.ids.slot, lead, words.whole(Shape::Whole).max(room)).child(widest(shapes.into()))
    }

    /// How wide it is whole.
    pub(super) fn stepper_w(&self, of: &Stepper, cx: &App) -> f32 {
        self.words_of(of.before, of.here, of.of, cx).whole(Shape::Whole)
    }

    pub(super) fn stack_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, _) = self.nav.stack.menu.drawn(cx)?;
        let line = &*self.nav.stack.listed.shows(menu.is_up(), || self.stack_in_front())?;
        let item = |i: &BranchInfo| Item::new(format!("{} {}", i.title, i.branch));
        menu.lists(line.listed().map(item).collect());
        let number = |i: &BranchInfo| numbered(i).map(|id| SharedString::from(format!("#{id}")));
        let numbers = line.listed().filter_map(number).map(|n| self.word_w(&n, cx)).fold(0., f32::max);
        let mut rows = menu::rows(menu).max_h(px(MENU_H));
        for (ix, info) in line.listed().enumerate() {
            if ix == line.all.len() {
                let on = format!("Also on {}", number(&line.all[line.here]).unwrap_or("this one".into()));
                let head = div().px_2().pt_2().pb_1().typeset(t, Role::SmallMuted).child(select::label(on));
                rows = rows.child(head);
            }
            let standing = self.standing_in_stack(line.repo, info);
            let place = Row { ix, here: ix == line.here, lit: menu.lit() == Some(ix), numbers };
            rows = rows.child(menu.item(ix, stack_row(t, place, number(info), info, standing)));
        }
        Some(menu::hung(t, menu, menu::body(t).w(px(MENU_W)).child(rows)))
    }
}

fn slot(name: &'static str, lead: f32, w: f32) -> Div {
    let slot = div().debug_selector(move || name.into()).flex_shrink(1.).min_w_0().w(px(lead + w));
    slot.h(px(STRIP_ITEM_H)).pl(px(lead))
}

impl Stepper<'_> {
    fn shaped(&self, shape: Shape, words: Words, t: &Theme, cx: &mut Context<Main>) -> AnyElement {
        let edge = || div().flex_none().w(px(LINE_W)).h_full().bg(t.border);
        let whole = self.ids.whole;
        let joined = div()
            .debug_selector(move || whole.into())
            .relative()
            .flex()
            .items_center()
            .size_full()
            .type_size(Size::Body);
        // The outline lies over its parts, whose fills go to its edge.
        let outline = div().absolute().inset_0().rounded_md().border_1();
        let outline = outline.border_color(if self.open { t.border_focused } else { t.border });
        let arrows = shape != Shape::Menu && words.arrows > 0.;
        joined
            .when(arrows, |d| d.child(self.arrow(false, t, cx)).child(edge()))
            .child(self.middle(shape, words, t, cx))
            .when(arrows, |d| d.child(edge()).child(self.arrow(true, t, cx)))
            .child(outline)
            .into_any_element()
    }

    fn middle(&self, shape: Shape, words: Words, t: &Theme, cx: &mut Context<Main>) -> AnyElement {
        let (ids, menu) = (self.ids, self.menu);
        let seen = |name: &'static str| div().debug_selector(move || name.into()).flex_none();
        let number = self.here.map(|here| {
            let number = seen(ids.number).w(px(words.number - WORDS_GAP)).flex().justify_end();
            number.mr(px(WORDS_GAP)).child((here + 1).to_string())
        });
        let rest = if self.here.is_some() { format!("of {}", self.of) } else { ALL.into() };
        let before = (shape == Shape::Whole && self.here.is_some()).then_some(self.before);
        let before = before.map(|before| match before {
            Before::Sign(sign) => {
                seen(ids.sign).mr(px(GAP)).child(icon::draw(sign, t.text_muted).size(px(icon::SIZE)))
            }
            Before::Word(word) => seen(ids.sign).mr(px(WORDS_GAP)).child(word),
        });
        let caret = (words.caret > 0.)
            .then(|| icon::draw(Icon::Unfolded, t.text_muted).size(px(icon::SIZE_SM)).ml(px(GAP)));
        let middle = part(t, ids.menu, self.says.clone())
            .w(px(words.middle(shape)))
            .whitespace_nowrap()
            .text_color(t.text)
            .when(self.open, |d| d.bg(t.ghost_selected))
            .children(before)
            .children(number)
            .child(seen(ids.of).w(px(words.of)).child(rest))
            .children(caret)
            .tip(self.tip);
        control(t, middle)
            .stands(self.spot)
            .raises(0., t.text)
            .named(gpui::Role::Button, Some(self.says.clone()))
            .described(self.more.clone())
            .expanded(self.open)
            .when_some(self.keys.as_ref(), |middle, keys| middle.focus(keys))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| menu(this, window, cx)))
            .into_any_element()
    }

    fn arrow(&self, on: bool, t: &Theme, cx: &mut Context<Main>) -> AnyElement {
        let step = self.step;
        let (id, way, sign) = match on {
            true => (self.ids.next, &self.on, Icon::ChevronRight),
            false => (self.ids.previous, &self.back, Icon::ChevronLeft),
        };
        let ink = if way.goes { t.text_muted } else { t.text_disabled };
        let arrow = part(t, id, way.name.into())
            .w(px(ARROW_W))
            .when(!way.goes, |d| d.cursor_default())
            .child(icon::draw(sign, ink).size(px(icon::SIZE)))
            .tip(way.says.clone());
        control(t, arrow)
            .off(!way.goes)
            .named(gpui::Role::Button, Some(way.name.into()))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| step(this, on, window, cx)))
            .into_any_element()
    }
}

struct Row {
    ix: usize,
    here: bool,
    lit: bool,
    /// The widest number's.
    numbers: f32,
}

fn stack_row(
    t: &Theme,
    row: Row,
    number: Option<SharedString>,
    info: &BranchInfo,
    standing: Standing,
) -> Stateful<Div> {
    let ink = standing.tone.color(t);
    let sign = icon::draw(standing.sign, ink).size(px(icon::SIZE)).flex_none();
    let says: SharedString = murdock_core::notice::capitalised(&standing.says).into();
    let mark = div().flex().flex_none().items_center().gap_2().child(sign);
    let mark = mark.when(row.numbers > 0., |d| {
        let number = div().whitespace_nowrap().font_weight(FontWeight::NORMAL).children(number.clone());
        d.child(number.w(px(row.numbers)).text_color(t.text_muted))
    });
    let spoken = [number, Some(info.title.clone().into()), Some(says.clone())];
    let mut spoken = spoken.into_iter().flatten().map(String::from).collect::<Vec<_>>().join(", ");
    if row.here {
        spoken.push_str(", the one in front");
    }
    let title = div().id("title").child(info.title.clone()).tip_when_cut(info.title.clone());
    menu::row_with(t, ("stack-row", row.ix), Some(mark.into_any_element()), title, row.lit)
        .debug_selector(move || format!("stack-row-{}", row.ix))
        .when(row.here, |d| d.bg(t.ghost_selected).font_weight(FontWeight::MEDIUM))
        .aria_label(spoken)
        .aria_selected(row.here)
        .child(
            div()
                .flex_none()
                .max_w(px(SAYS_W))
                .truncate()
                .typeset(t, Role::Small)
                .font_weight(FontWeight::NORMAL)
                .text_color(ink)
                .child(says.clone()),
        )
}

/// One of the control's buttons.
fn part(t: &Theme, id: &'static str, name: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(name)
        .debug_selector(move || id.into())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h_full()
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.bg(crate::ui::column_hover(t)))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::app::{
        Layer, Read,
        detail::{rail::Standing, read::follows_writes::page_up},
        keyboard::tests::{Still, as_the_window, later},
        list::tests::info,
        selector::Place,
        tabs::KEPT,
    };
    use crate::ui::Tone;
    use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext};
    use murdock_core::forge::{Forge as _, PrState, Reviewer};
    use murdock_core::stack::{BranchState, Word, stands};

    const PARTS: &[&str] = &[
        "stack-switch",
        "stack-previous",
        "stack-menu",
        "stack-sign",
        "stack-number",
        "stack-of",
        "stack-next",
    ];

    fn open() -> BranchState {
        BranchState::Open { approved: false, draft: false }
    }

    /// `n` pull requests, each on the one before: `s1`, #101, lands first.
    pub(in crate::app) fn stack(n: u64) -> Vec<BranchInfo> {
        let one = |n: u64| {
            let onto = if n == 1 { "main".to_string() } else { format!("s{}", n - 1) };
            BranchInfo { state: open(), ..info(&format!("s{n}"), &onto, Some(100 + n), "2026-01-01") }
        };
        (1..=n).map(one).collect()
    }

    /// These are the list's, and the page of the one at `at` is in front.
    pub(in crate::app) fn shows(
        main: &Entity<Main>,
        cx: &mut VisualTestContext,
        infos: &[BranchInfo],
        at: usize,
    ) {
        main.update_in(cx, |m, window, cx| {
            m.settings = None;
            m.switch_tab(None, cx);
            m.tabs.clear();
            m.nav.place = Place::repo(0);
            m.repos[0].read = Read::held(Load::Ready(infos.to_vec()));
            m.rebuild_list();
            read(m, infos);
            m.open_key(m.home.key_of_info(0, &infos[at]), cx);
            window.focus(&m.focus.clone(), cx);
        });
        cx.run_until_parked();
    }

    /// The page of each of these is read.
    fn read(m: &mut Main, infos: &[BranchInfo]) {
        m.reading.kept.clear();
        for info in infos {
            let mut c = crate::change::tests::pr_change(Vec::new());
            c.pr = info.pr.clone();
            let key = m.home.key_of_info(0, info);
            m.reading.kept.push((key, c, std::time::Instant::now()));
        }
    }

    fn front(main: &Entity<Main>, cx: &mut VisualTestContext) -> String {
        main.read_with(cx, |m, _| m.branch_in_front().expect("a pull request in front").1)
    }

    pub(in crate::app) fn drawn(cx: &mut VisualTestContext, part: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(part).unwrap_or_else(|| panic!("no {part}"))
    }

    pub(in crate::app) fn press(cx: &mut VisualTestContext, part: &'static str) {
        let at = drawn(cx, part).center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }

    fn menu_up(main: &Entity<Main>, cx: &mut VisualTestContext) -> bool {
        main.read_with(cx, |m, _| m.nav.stack.menu.is_up())
    }

    /// The law: in a stack of 2 to 12 each arrow goes one step, and at an end nowhere. No part of the control
    /// moves or changes its size on the way, so the next press needs no other place, on a page as over its code. In a window so narrow that the
    /// repository's name is cut, it stands where that ends.
    fn steps(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        for (of, w, pane) in (2..=12u64).flat_map(|n| {
            let wide = if n % 2 == 0 { (1440., Pane::Files) } else { (900., Pane::Overview) };
            [(n, 1440., Pane::Overview), (n, wide.0, wide.1)]
        }) {
            cx.simulate_resize(size(px(w), px(900.)));
            shows(&main, cx, &stack(of), 0);
            main.update(cx, |m, cx| {
                if pane == Pane::Files {
                    m.reading.open_files(cx)
                }
            });
            cx.run_until_parked();
            let mut still = Still::of(PARTS);
            let up = (1..of).map(|n| (n, "stack-next")).chain([(of, "stack-next")]);
            let down = (1..=of).rev().map(|n| (n, "stack-previous"));
            for (n, arrow) in up.chain(down) {
                let when = format!("{n} of {of}, {pane:?} at {w}");
                assert_eq!(front(&main, cx), format!("s{n}"), "{when}");
                assert_eq!(main.read_with(cx, |m, _| m.reading.pane), pane, "{when}");
                still.holds(cx, &when);
                main.update(cx, |m, _| read(m, &stack(of)));
                press(cx, arrow);
            }
            assert_eq!(front(&main, cx), "s1");
            assert!(!menu_up(&main, cx));
        }
    }

    #[test]
    fn an_arrow_goes_one_step_and_no_part_moves() {
        as_the_window(steps);
    }

    /// The law: whatever the window's width, nothing in the strip lies on anything else or goes past its edge,
    /// and a wider one never shows less of the control.
    fn widths(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        const OVER_PAGE: &[&str] = &[
            "button back",
            "place-picker",
            "place-menu",
            "stack-switch",
            "button code",
            "button window-close",
        ];
        const OVER_CODE: &[&str] =
            &["place-picker", "place-menu", "stack-switch", "code-of", "button code", "button shrink-window"];
        for (pane, row, from) in [(Pane::Overview, OVER_PAGE, 340), (Pane::Files, OVER_CODE, 270)] {
            shows(&main, cx, &stack(12), 9);
            main.update(cx, |m, cx| {
                if pane == Pane::Files {
                    m.reading.open_files(cx)
                }
            });
            let mut most = 0;
            for w in (from..=1500).step_by(10) {
                cx.simulate_resize(size(px(w as f32), px(900.)));
                cx.run_until_parked();
                let row: Vec<_> = row.iter().filter_map(|p| Some((p, cx.debug_bounds(p)?))).collect();
                for two in row.windows(2) {
                    assert!(two[0].1.right() <= two[1].1.left(), "{two:?} at {w}");
                }
                let last = row.last().expect("the strip");
                assert!(last.1.right() <= px(w as f32), "{last:?} at {w}");
                let shown = PARTS.iter().filter(|p| cx.debug_bounds(p).is_some()).count();
                assert!(shown >= most, "{shown} parts at {w}, and {most} in a narrower one");
                most = shown;
            }
            assert_eq!(most, PARTS.len());
        }
    }

    #[test]
    fn the_strip_holds_together_at_every_width() {
        as_the_window(widths);
    }

    /// The menu has the whole stack in the card's order. Each is gone to by the pointer and by the keys, which
    /// start at the one in front, and Escape goes nowhere.
    fn menu(cx: &mut TestAppContext) {
        const ROWS: [&str; 4] = ["stack-row-0", "stack-row-1", "stack-row-2", "stack-row-3"];
        let (main, cx, _, _, _dir) = page_up(cx);
        let infos = stack(4);
        for (from, to) in (0..4).flat_map(|from| (0..4).map(move |to| (from, to))) {
            shows(&main, cx, &infos, from);
            press(cx, "stack-menu");
            assert!(ROWS.windows(2).all(|two| { drawn(cx, two[0]).bottom() <= drawn(cx, two[1]).top() }));
            assert!(cx.debug_bounds("stack-row-4").is_none());
            later(cx, 300);
            let stood = ROWS.map(|row| drawn(cx, row));
            press(cx, ROWS[to]);
            assert_eq!(ROWS.map(|row| drawn(cx, row)), stood, "it goes as it was");
            let marks =
                main.read_with(cx, |m, _| m.nav.stack.listed.shows(false, || None).map(|line| line.here));
            assert_eq!(marks, Some(from), "and marks the page it was opened on");
            assert_eq!((front(&main, cx), menu_up(&main, cx)), (format!("s{}", to + 1), false));

            shows(&main, cx, &infos, from);
            press(cx, "stack-menu");
            let (key, times) = if to < from { ("up", from - to) } else { ("down", to - from) };
            (0..times).for_each(|_| cx.simulate_keystrokes(key));
            assert!(menu_up(&main, cx));
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert_eq!((front(&main, cx), menu_up(&main, cx)), (format!("s{}", to + 1), false));

            shows(&main, cx, &infos, from);
            press(cx, "stack-menu");
            assert_eq!(main.read_with(cx, |m, _| m.top_layer()), Some(Layer::Dropdown));
            cx.simulate_keystrokes("down escape");
            cx.run_until_parked();
            assert_eq!((front(&main, cx), menu_up(&main, cx)), (format!("s{}", from + 1), false));
        }
    }

    #[test]
    fn the_menu_goes_to_each_of_the_stack() {
        as_the_window(menu);
    }

    /// Two stand on the second: the arrow asks which, and both are in the menu. From either the way down is one.
    fn fork(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        let other = BranchInfo { state: open(), ..info("other", "s2", Some(200), "2026-01-01") };
        let infos: Vec<_> = stack(3).into_iter().chain([other]).collect();
        for (row, to) in [("stack-row-2", "s3"), ("stack-row-3", "other")] {
            shows(&main, cx, &infos, 1);
            press(cx, "stack-next");
            assert_eq!((front(&main, cx).as_str(), menu_up(&main, cx)), ("s2", true), "it guesses nothing");
            press(cx, row);
            let gone = front(&main, cx);
            press(cx, "stack-previous");
            // The list's order says which of the two its line goes on with.
            assert_eq!((gone.as_str(), front(&main, cx).as_str()), (to, "s2"));
        }
    }

    #[test]
    fn a_fork_asks_which_way() {
        as_the_window(fork);
    }

    /// A switch is no step: back after some is what was there before the first, and the arrow is the list. A row of
    /// the card is a step. Of the pages that were left each stands as it did.
    fn back(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        shows(&main, cx, &stack(3), 0);
        let front = |main: &Entity<Main>, cx: &VisualTestContext| {
            main.read_with(cx, |m, _| m.branch_in_front().map(|(_, branch)| branch))
        };
        let ready = |m: &Main| matches!(m.reading.detail(), Some(Load::Ready(_)));
        let infos = stack(3);
        // So low that a page scrolls.
        cx.simulate_resize(gpui::size(px(1000.), px(160.)));
        for by_card in [false, true] {
            shows(&main, cx, &infos, 0);
            if by_card {
                main.update(cx, |m, cx| m.open_in_place(0, infos[1].clone(), cx));
            }
            let down = gpui::point(px(0.), px(-40.));
            main.update(cx, |m, _| {
                assert!(ready(m));
                m.reading.detail_view.overview.set_offset(down)
            });
            cx.run_until_parked();
            let stands = |cx: &VisualTestContext, at| {
                main.read_with(cx, |m, _| ready(m) && m.reading.detail_view.overview.offset() == at)
            };
            assert!(stands(cx, down));
            for arrow in ["stack-next", "stack-next", "stack-previous", "stack-next"] {
                press(cx, arrow);
                assert!(main.read_with(cx, |m, _| ready(m)), "{arrow}");
            }
            let first = if by_card { "stack-previous" } else { "stack-previous stack-previous" };
            first.split(' ').for_each(|arrow| press(cx, arrow));
            assert!(stands(cx, down), "by the card: {by_card}");
            press(cx, "stack-next");
            if !by_card {
                press(cx, "stack-next");
            }
            assert_eq!(front(&main, cx).as_deref(), Some("s3"));
            main.update_in(cx, |m, window, cx| m.page_back(window, cx));
            assert!(!by_card || main.read_with(cx, |m, _| ready(m)));
            assert_eq!(front(&main, cx).as_deref(), by_card.then_some("s1"), "by the card: {by_card}");
            if by_card {
                press(cx, "stack-next");
                press(cx, "button back");
            }
            assert!(main.read_with(cx, |m, _| m.at_home()));
        }
        // One that stood open in a tab of its own is not brought up by closing the one in its place either.
        shows(&main, cx, &infos, 0);
        for at in [1, 0, 1] {
            main.update(cx, |m, cx| m.open_key(m.home.key_of_info(0, &infos[at]), cx));
            cx.run_until_parked();
        }
        press(cx, "stack-previous");
        main.update(cx, |m, cx| m.close_active_tab(cx));
        assert_eq!(front(&main, cx), None);
        main.update_in(cx, |m, window, cx| {
            m.open_key(m.home.key_of_info(0, &infos[0]), cx);
            m.reading.open_files(cx);
            m.tabs.retain(|tab| tab.key == m.home.key_of_info(0, &infos[0]));
            m.active = Some(0);
            m.reading.kept.clear();
            m.step_in_stack(true, window, cx);
            assert!(!ready(m) && m.reading.pane == Pane::Files);
            m.reading.detail_view.overview.set_offset(gpui::point(px(0.), px(-200.)));
            m.reading.fill_pane(false);
            assert_eq!(m.reading.detail_view.overview.offset(), gpui::Point::default());
        });
    }

    #[test]
    fn a_switch_is_no_step_of_the_way_back() {
        as_the_window(back);
    }

    /// However many commits are read ahead, the stack stays read: a press on an arrow draws a page.
    #[gpui::test]
    fn commits_read_ahead_put_out_no_pull_request(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        main.update(cx, |m, _| {
            read(m, &stack(4));
            for n in 0..25 {
                let key = DetailKey::Commit { repo: 0, sha: format!("{n:07}") };
                m.reading.keep(key, crate::change::tests::pr_change(Vec::new()));
            }
            let is = |(k, ..): &&(DetailKey, _, _)| matches!(k, DetailKey::Pr { .. });
            assert_eq!((m.reading.kept.iter().filter(is).count(), m.reading.kept.len()), (4, KEPT));
        });
    }

    /// To and fro at any pace draws no page being read: the one just left is read ahead at once, the others
    /// after a wait.
    #[gpui::test]
    fn the_page_just_left_is_read_again_at_once(cx: &mut TestAppContext) {
        let (main, cx, fake, _, dir) = page_up(cx);
        let who = ["-c", "user.name=ann", "-c", "user.email=ann@example.com"];
        for args in [
            &["commit", "-q", "--allow-empty", "-m", "one"][..],
            &["branch", "s1"],
            &["branch", "s2"],
            &["branch", "s3"],
            &["remote", "add", "origin", "."],
            &["fetch", "-q", "origin"],
        ] {
            crate::app::line_written_on::git(dir.path(), &[&who[..], args].concat(), "");
        }
        let mut infos = stack(3);
        for i in &mut infos {
            let id = fake.open_as("ann", &i.branch, &i.parent.clone().unwrap_or("main".into()));
            i.pr = Some(murdock_core::forge::PullRequest { id, ..i.pr.clone().unwrap() });
        }
        shows(&main, cx, &infos, 1);
        let keys: Vec<_> =
            main.read_with(cx, |m, _| infos.iter().map(|i| m.home.key_of_info(0, i)).collect());
        // Only the one the step goes to is still held.
        main.update(cx, |m, cx| {
            m.reading.kept.retain(|(k, ..)| *k == keys[2]);
            m.open_in_place(0, infos[2].clone(), cx);
        });
        cx.run_until_parked();
        let held = |cx: &mut VisualTestContext| -> Vec<bool> {
            main.read_with(cx, |m, _| {
                keys.iter().map(|key| m.reading.kept.iter().any(|(k, ..)| k == key)).collect()
            })
        };
        assert_eq!(held(cx), [false, true, false]);
        cx.executor().advance_clock(crate::app::tabs::PREFETCH_WAIT);
        cx.run_until_parked();
        assert_eq!(held(cx), [true, true, false]);
    }

    /// Over the code one goes to code, also where that is not read yet: the strip is the code's from the press on.
    fn unread(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        shows(&main, cx, &stack(3), 0);
        main.update(cx, |m, cx| m.reading.open_files(cx));
        cx.run_until_parked();
        let mut still =
            Still::of(&["stack-switch", "stack-next", "code-of", "button code", "button shrink-window"]);
        still.holds(cx, "read");
        press(cx, "stack-next");
        main.update(cx, |m, cx| {
            m.reading.detail = Some(Read::new());
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        assert_eq!(front(&main, cx), "s2");
        still.holds(cx, "while it is read");
        main.read_with(cx, |m, _| assert!(m.on_code_page() && !m.goes_back()));
    }

    #[test]
    fn code_not_read_yet_has_the_strip_of_code() {
        as_the_window(unread);
    }

    /// A page that came up before the list was read keeps the control's room: what stands after it in the strip is
    /// where it was once the stack is known.
    fn late(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        for (n, at) in [(2, 0), (12, 9)] {
            shows(&main, cx, &stack(n), at);
            main.update(cx, |m, cx| {
                m.reading.open_files(cx);
                m.repos[0].read = Read::new();
                m.rebuild_list();
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("stack-switch").is_none(), "the stack is not known");
            let mut after = Still::of(&["stack-slot", "code-of", "button code"]);
            after.holds(cx, "not read");
            main.update(cx, |m, cx| {
                m.repos[0].read = Read::held(Load::Ready(stack(n)));
                m.rebuild_list();
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("stack-switch").is_some());
            after.holds(cx, "read");
        }
    }

    #[test]
    fn the_strip_does_not_jump_as_the_stack_is_read() {
        as_the_window(late);
    }

    /// The same with another repository read before this one, which then says that the list is there. What is read
    /// ahead around the page waits for its own.
    fn after_another(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        cx.simulate_resize(size(px(1000.), px(900.)));
        shows(&main, cx, &stack(4), 1);
        main.update(cx, |m, cx| {
            m.prefs.repos = merges_stacks(m, true);
            let session = m.repos[0].session.clone();
            let read = Read::held(Load::Ready(Vec::new()));
            m.repos.push(crate::app::Repo { read, ..crate::app::Repo::of(session) });
            m.home.top = vec![0, 1];
            m.repos[0].read = Read::new();
            m.rebuild_list();
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        let mut still = Still::of(&["stack-slot", "button code", "button merge", "button more"]);
        still.holds(cx, "the other is read");
        main.update(cx, |m, cx| {
            m.prefetch_selected(cx);
            m.repos[0].read = Read::held(Load::Ready(stack(4)));
            m.rebuild_list();
            m.reading.prefetch = None;
            m.prefetch_selected(cx);
            assert!(m.reading.prefetch.is_some(), "its neighbours are not read ahead");
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("stack-switch").is_some());
        still.holds(cx, "its own is read");
    }

    #[test]
    fn another_repository_read_first_moves_nothing() {
        as_the_window(after_another);
    }

    pub(in crate::app) fn merges_stacks(m: &Main, on: bool) -> Vec<murdock_core::config::PickedRepo> {
        use murdock_core::config::{PickedRepo, StackMergePrefs};
        let repo = m.repos[0].session.repo.clone();
        let stack_merge = Some(StackMergePrefs { on, ..Default::default() });
        vec![PickedRepo { stack_merge, ..PickedRepo::of(repo) }]
    }

    /// One that turns out to have no stack gives the room back the moment that is read.
    fn lone(cx: &mut TestAppContext) {
        let (main, cx, _, _, _dir) = page_up(cx);
        shows(&main, cx, &stack(1), 0);
        let mut known = Still::of(&["place-menu", "code-of", "button code"]);
        main.update(cx, |m, cx| m.reading.open_files(cx));
        cx.run_until_parked();
        known.holds(cx, "known from the start");
        let mut lists = |read: Read<Vec<BranchInfo>>| {
            main.update(cx, |m, cx| {
                m.repos[0].read = read;
                m.rebuild_list();
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            cx.debug_bounds("stack-slot").is_some()
        };
        assert!(lists(Read::new()), "it may have a stack");
        assert!(!lists(Read::held(Load::Ready(stack(1)))), "an empty gap");
        known.holds(cx, "once the list says so");
    }

    #[test]
    fn no_stack_leaves_no_gap() {
        as_the_window(lone);
    }

    /// The law: whatever Merge says, and however it is drawn, no button of the strip moves or changes its size: on
    /// each page of a stack, while the list is read, once it can be merged, while its card is up, and while the list
    /// is read again after a write, from page to page. What it says stands in its middle.
    fn merge_words(cx: &mut TestAppContext) {
        use murdock_core::forge::rules::{Answer, MergeRules};
        const STRIP: &[&str] = &[
            "button back",
            "place-picker",
            "place-menu",
            "stack-previous",
            "stack-menu",
            "stack-next",
            "button code",
            "button merge",
            "button more",
            "button window-close",
        ];
        let (main, cx, _, _, _dir) = page_up(cx);
        let middle = |cx: &mut VisualTestContext, still: &mut Still, when: String| {
            still.holds(cx, &when);
            let [button, says] =
                ["button merge", "says merge"].map(|p| cx.debug_bounds(p).unwrap().center().x);
            assert!((button - says).abs() <= px(1.), "its words stand at {says}, and it at {button}, {when}");
            let [button, says] =
                ["button merge", "says merge"].map(|p| cx.debug_bounds(p).unwrap().size.width);
            assert!(button - says < px(48.), "{button} wide for words of {says}, {when}");
        };
        for on in [true, false] {
            main.update(cx, |m, _| m.prefs.repos = merges_stacks(m, on));
            for w in [600., 700., 800., 1000., 1440.] {
                cx.simulate_resize(size(px(w), px(900.)));
                let mut still = Still::of(STRIP);
                for at in 0..4 {
                    shows(&main, cx, &stack(4), at);
                    middle(cx, &mut still, format!("{} of 4 at {w}, stack merges {on}", at + 1));
                    let id = 101 + at as u64;
                    main.update(cx, |m, cx| {
                        let ready = Answer::of(Some(MergeRules::default()));
                        m.reading.rules.retain(|(of, _)| *of != (0, id));
                        let held = crate::app::state::RulesHeld { answer: Some(ready), ..Default::default() };
                        m.reading.rules.push(((0, id), held));
                        crate::frames::notify(cx);
                    });
                    cx.run_until_parked();
                    middle(cx, &mut still, format!("ready, {} of 4 at {w}", at + 1));
                    main.update(cx, |m, cx| m.open_merge_preview(cx));
                    cx.run_until_parked();
                    middle(cx, &mut still, format!("its card is up, {} of 4 at {w}", at + 1));
                    main.update(cx, |m, cx| {
                        m.running.merge.shut();
                        m.repos[0].read.reading = Reading::OutdatedByWrite;
                        m.rebuild_list();
                        crate::frames::notify(cx);
                    });
                    cx.run_until_parked();
                    middle(cx, &mut still, format!("read again, {} of 4 at {w}", at + 1));
                    if !on {
                        continue; // The card that sets stack merges up lies over it.
                    }
                    main.update(cx, |m, _| read(m, &stack(4)));
                    let (arrow, to) = if at < 3 { ("stack-next", at + 2) } else { ("stack-previous", at) };
                    press(cx, arrow);
                    assert_eq!(front(&main, cx), format!("s{to}"));
                    middle(cx, &mut still, format!("read again, from {} to {to} at {w}", at + 1));
                }
            }
        }
    }

    #[test]
    fn nothing_moves_as_merge_changes_its_words() {
        as_the_window(merge_words);
    }

    /// The merge rules of the pull requests one step away are asked for once, ahead: their page has them as it
    /// comes up. Those further away are not asked for.
    #[gpui::test]
    fn the_rules_of_the_neighbours_are_read_ahead_once(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        let mut infos = stack(5);
        for i in &mut infos {
            let id = fake.open_as("me", &i.branch, &i.parent.clone().unwrap_or("main".into()));
            let pr = fake.get_pr(id).unwrap();
            i.pr = Some(pr);
        }
        let ids: Vec<u64> = infos.iter().map(|i| i.pr.as_ref().unwrap().id).collect();
        let before = fake.calls("merge_rules");
        shows(&main, cx, &infos, 1);
        let known = |cx: &mut VisualTestContext| -> Vec<bool> {
            let has = |m: &Main, id| m.rules_held(0, id).is_some_and(|h| h.answer.is_some());
            main.read_with(cx, |m, _| ids.iter().map(|id| has(m, *id)).collect())
        };
        let waits = |cx: &mut VisualTestContext| {
            cx.executor().advance_clock(crate::app::tabs::PREFETCH_WAIT);
            cx.run_until_parked();
        };
        waits(cx);
        assert_eq!(known(cx), [true, true, true, false, false]);
        assert_eq!(fake.calls("merge_rules") - before, 3);
        for (arrow, all) in [
            ("stack-previous", 3),
            ("stack-next", 3),
            ("stack-next", 4),
            ("stack-previous", 4),
            ("stack-next", 4),
        ] {
            press(cx, arrow);
            waits(cx);
            assert_eq!(fake.calls("merge_rules") - before, all, "after {arrow}");
        }
        assert_eq!(known(cx), [true, true, true, true, false]);
    }

    /// Every way one can stand. A sign says what the colour says, and what the home list calls approved, merged, a
    /// draft or in need of a restack is called that here.
    fn words(cx: &mut TestAppContext) {
        let theirs = |draft| BranchState::Theirs { author: "ann".into(), review_requested: false, draft };
        let mine = |approved, draft| BranchState::Open { approved, draft };
        let person = |approved, changes_requested| Reviewer {
            id: None,
            name: "bo".into(),
            approved,
            changes_requested,
            asked_again: false,
            is_me: false,
            avatar: None,
        };
        let made = |state: BranchState, approved: bool, changes: bool| {
            let mut one = info("s1", "main", Some(101), "2026-01-01");
            let pr = one.pr.as_mut().unwrap();
            pr.author_is_me = !matches!(state, BranchState::Theirs { .. });
            pr.draft = matches!(
                state,
                BranchState::Open { draft: true, .. } | BranchState::Theirs { draft: true, .. }
            );
            pr.state = if state == BranchState::Merged { PrState::Merged } else { PrState::Open };
            (pr.approvals, pr.reviewers) = (approved.into(), vec![person(approved, changes)]);
            BranchInfo { state, ..one }
        };
        let local = |state| BranchInfo { pr: None, state, ..info("s1", "main", None, "2026-01-01") };
        let all = [
            (made(mine(false, false), false, false), Some("open · waiting for review"), Word::Waiting),
            (made(mine(true, false), true, false), Some("approved"), Word::Merge),
            (made(mine(false, false), false, true), Some("changes requested"), Word::Fix),
            (made(mine(false, true), false, false), Some("draft"), Word::Draft),
            (made(theirs(false), true, false), Some("approved"), Word::Approved),
            (made(theirs(false), false, false), None, Word::Waiting),
            (made(theirs(true), false, false), Some("draft"), Word::Draft),
            (made(BranchState::NeedsUpdate, false, false), Some("needs restack"), Word::Restack),
            (made(BranchState::Merged, true, false), Some("merged"), Word::Merged),
            (local(BranchState::Local { commits: 1 }), Some("local · 1 commit"), Word::Local),
        ];
        let (main, _, _, _, _dir) = page_up(cx);
        main.read_with(cx, |m, _| {
            let mut seen: Vec<(Icon, String, Tone)> = Vec::new();
            for (info, says, word) in &all {
                let Standing { tone, sign, says: said } = m.standing_in_stack(0, info);
                if let Some(says) = says {
                    assert_eq!(said, *says);
                }
                let one = std::slice::from_ref(info);
                assert_eq!(stands(one).unwrap().word, *word, "the list's word for {said}");
                assert_eq!(said == "approved", tone == Tone::Success, "{said}");
                seen.push((sign, said, tone));
            }
            for (n, (sign, said, tone)) in seen.iter().enumerate() {
                let mut alike = seen[..n].iter().filter(|(i, s, _)| (i, s) == (sign, said));
                assert!(alike.all(|(.., t)| t == tone), "only the colour parts {said}");
            }
        });
    }

    #[test]
    fn one_stands_in_the_menu_as_in_the_card_and_the_list() {
        as_the_window(words);
    }
}
