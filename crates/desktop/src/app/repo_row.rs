//! The row of repositories in the strip over the list: All, then each by its name. What is lit is what the list
//! is of: a press chooses one alone, and one with Cmd or Ctrl held adds it or takes it out. As many as fit have a
//! place, the first in the person's own order (`top.rs`); the rest stand behind "+5", and one of those that was
//! chosen stands after it. "+5" is lit while it has more that are.

use super::place::{RESTS, Rest};
use super::selector::{ConnectionScope, Place, key_of, logo, move_to};
use super::{Main, OrGone, window_grip};
use crate::icon;
use crate::theme::{SANS, STRIP_ITEM_H, Theme};
use crate::typo::{Role, Size, Typeset};
use crate::ui::{Tip, Tips};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Modifiers, Pixels, Point, SharedString, Stateful, Task,
    Window, div, px,
};
use murdock_core::config::RepoRef;
use murdock_kit::order::{self, Along, Picks};
use std::{cell::RefCell, collections::HashMap};

/// Where the row starts if the list does not start further in: past the longest words of the picker.
const PICKER_ROOM: f32 = 196.;
/// What is kept free between the picker and the row.
pub(super) const APART: f32 = 12.;
/// Kept free for "+18" and one that was chosen from behind it.
const END: f32 = 176.;
/// More names than this is a search, not a glance.
const MOST: usize = 12;
const CHIP_W: f32 = 208.;
const PAD: f32 = 8.;
const GAP: f32 = 7.;
const BETWEEN: f32 = 2.;
/// After the connection's own name.
const PARTED: f32 = 8.;

#[derive(Default)]
pub(super) struct State {
    /// The last one chosen that had no place.
    visitor: Option<RepoRef>,
    /// What the last press was on, which a double click ends on.
    pressed: Option<Light>,
    stepping: Option<Stepping>,
    ticking: Rest,
    /// Where the pointer was as a key moved the light: the ring is there until it moves.
    ring: Option<Point<Pixels>>,
    widths: RefCell<HashMap<SharedString, f32>>,
    #[cfg(test)]
    pub(super) config: Option<std::path::PathBuf>,
}

/// The light ran ahead of the list, which follows it once the keys rest.
struct Stepping {
    to: Light,
    _follows: Task<()>,
}

impl State {
    /// The list is where the light is.
    pub(super) fn settle(&mut self) {
        (self.stepping, self.ticking) = (None, None);
    }

    /// One was added or taken out: it is no first press of two, and no key's.
    pub(super) fn ticks(&mut self) {
        (self.pressed, self.ring) = (None, None);
    }

    pub(super) fn rests(&mut self, until: Task<()>) {
        self.ticking = Some(until);
    }
}

/// What is lit, and the list under it: a place, within a connection or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Light {
    place: Place,
    scope: Option<ConnectionScope>,
}

/// What stands in the row, in this window.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Row {
    pub(super) at: f32,
    /// Those with a place, connection by connection.
    places: Vec<Vec<usize>>,
    /// How many have none.
    more: usize,
    /// Those, for the menu under the count, and a visitor that is listed since it was chosen.
    pub(super) menu: Vec<usize>,
    visitor: Option<usize>,
    /// How many are chosen and stand nowhere in the row.
    hidden: usize,
    /// Whose those of one name are, each said after it.
    whose: HashMap<usize, SharedString>,
}

impl Row {
    fn named(&self) -> impl Iterator<Item = usize> + '_ {
        self.places.iter().flatten().copied()
    }
}

/// How many of `widths` fit before `end`, from the first on.
fn fit(widths: impl IntoIterator<Item = f32>, at: f32, end: f32) -> usize {
    let mut at = at;
    let fits = widths.into_iter().take(MOST).take_while(|w| {
        at += w + BETWEEN;
        at <= end
    });
    fits.count()
}

impl Main {
    fn light(&self) -> Light {
        match &self.home.row.stepping {
            Some(stepping) => stepping.to.clone(),
            None => Light { place: self.nav.place.clone(), scope: self.nav.connection_scope.clone() },
        }
    }

    /// `None` where the list is not in front, and where one repository is all there is.
    pub(super) fn repo_row(&self, cx: &App) -> Option<Row> {
        self.at_home().then(|| self.row_at_home(cx)).flatten()
    }

    /// The same while a page is in front, whose strip has no row.
    fn row_at_home(&self, cx: &App) -> Option<Row> {
        if self.nothing_connected() || self.onboarding.is_some() {
            return None;
        }
        let light = self.light();
        let scope = light.scope.as_ref();
        let mut listed = self.listed();
        let whose = self.whose(&listed);
        listed.retain(|&ix| self.repos.in_scope(ix, scope));
        if listed.len() < 2 && scope.is_none() {
            return None;
        }
        let window = self.reading.window_w;
        let start = super::home::trigger_left(self.window.fullscreen);
        let at = ((window - self.home_w()) / 2. + super::list::ROW_GUTTER).max(start + PICKER_ROOM + APART);
        let repo = |ix: usize| &self.repos[ix].session.repo;
        let settled: Vec<usize> =
            listed.iter().copied().filter(|&ix| !self.home.listed.came(repo(ix))).collect();
        let mut from = at + self.chip_w(&"All".into(), None, false, cx) + BETWEEN;
        if let Some(scope) = scope {
            from += self.chip_w(&name_of(scope), None, true, cx) + BETWEEN + PARTED;
        }
        let end = window - self.ways_w() - END;
        let widths = settled.iter().map(|&ix| self.repo_chip_w(ix, whose.get(&ix), cx));
        let places = &settled[..fit(widths, from, end)];
        let mut lit = light.place.chosen().to_vec();
        let visited = |ix: &usize| self.home.row.visitor.as_ref().is_some_and(|v| repo(*ix).same(v));
        lit.sort_by_key(|ix| !visited(ix));
        lit.retain(|ix| !places.contains(ix));
        let visitor = lit.iter().chain(listed.iter().filter(|ix| visited(ix)));
        let visitor = visitor.copied().find(|ix| !places.contains(ix));
        let hidden = lit.len().saturating_sub(1);
        let menu: Vec<usize> = listed.iter().copied().filter(|ix| !places.contains(ix)).collect();
        let came = visitor.filter(|&ix| self.home.listed.came(repo(ix)));
        let more = menu.len() - usize::from(came.is_some_and(|ix| menu.contains(&ix)));
        let groups = self.grouped(places.to_vec()).into_iter().map(|(_, repos)| repos);
        Some(Row {
            at,
            places: groups.filter(|g| !g.is_empty()).collect(),
            more,
            menu,
            visitor,
            hidden,
            whose,
        })
    }

    /// One that is chosen and has no place stands at the row's end, until the next such.
    pub(super) fn visit(&mut self, ix: usize, cx: &App) {
        // What stands there is asked as the row will be: at home, with it lit.
        let places: Vec<usize> = self.row_at_home(cx).map(|row| row.named().collect()).unwrap_or_default();
        if !places.contains(&ix) {
            self.home.row.visitor = self.repos.get(ix).map(|r| r.session.repo.clone());
        }
    }

    /// The window's own way at the strip's right: its close, which a Mac draws itself.
    pub(super) fn ways_w(&self) -> f32 {
        // One over: in a window of a broken width it is drawn on whole pixels.
        const WAY: f32 = icon::SIZE + 2. * crate::ui::BUTTON_PAD + 1.;
        let close = if cfg!(target_os = "macos") { 0. } else { WAY + super::home::SHEET_GAP };
        2. * super::home::SHEET_GAP + close
    }

    /// Two of one name: each says whose it is.
    fn whose(&self, listed: &[usize]) -> HashMap<usize, SharedString> {
        let of = |ix: usize| &self.repos[ix].session.repo;
        let mut named: HashMap<String, Vec<usize>> = HashMap::new();
        for &ix in listed {
            named.entry(of(ix).repo.to_ascii_lowercase()).or_default().push(ix);
        }
        let mut whose = HashMap::new();
        for same in named.into_values().filter(|same| same.len() > 1) {
            let workspace = |ix: usize| of(ix).workspace_label().to_string();
            let apart = same.iter().all(|&ix| same.iter().all(|&o| o == ix || workspace(o) != workspace(ix)));
            for ix in same {
                let by = if apart { None } else { self.repos.connection_id(ix) };
                whose.insert(ix, by.unwrap_or_else(|| workspace(ix)).into());
            }
        }
        whose
    }

    fn repo_chip_w(&self, ix: usize, whose: Option<&SharedString>, cx: &App) -> f32 {
        let name: SharedString = self.repos.repo_label(ix).into();
        self.chip_w(&name, whose, true, cx)
    }

    /// How wide this is in the strip.
    pub(super) fn word_w(&self, text: &SharedString, cx: &App) -> f32 {
        *self.home.row.widths.borrow_mut().entry(text.clone()).or_insert_with(|| {
            let run = gpui::TextRun {
                len: text.len(),
                font: crate::theme::font(SANS),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaper = gpui::WindowTextSystem::new(cx.text_system().clone());
            let line = shaper.shape_line(text.clone(), px(Role::Body.size()), &[run], None);
            f32::from(line.width).ceil()
        })
    }

    /// Set, not left to the layout: how many fit is known before any is drawn.
    fn chip_w(&self, name: &SharedString, whose: Option<&SharedString>, marked: bool, cx: &App) -> f32 {
        let wide = |text: &SharedString| self.word_w(text, cx);
        let mark = if marked { icon::SIZE + GAP } else { 0. };
        (2. * PAD + mark + wide(name) + whose.map_or(0., |w| GAP + wide(w))).min(CHIP_W)
    }

    fn go_to(&mut self, to: Light, cx: &mut Context<Self>) {
        if to.scope != self.nav.connection_scope {
            self.scope_to(to.scope, cx);
        }
        self.set_place(to.place, cx);
    }

    /// A name was pressed. The lit one goes one step back: to its connection if one is chosen, else to All. A
    /// double click ends on what it began on, whatever stands under its second press.
    fn choose(&mut self, to: Light, clicks: usize, cx: &mut Context<Self>) {
        self.home.row.ring = None;
        if clicks > 1
            && let Some(first) = self.home.row.pressed.clone()
        {
            return self.go_to(first, cx);
        }
        self.home.row.pressed = Some(to.clone());
        let lit = self.light() == to;
        self.go_to(if lit { to.back() } else { to }, cx);
    }

    /// The name of `ix` was pressed: alone it is chosen, with Cmd or Ctrl held it is one more, or one less.
    fn press_name(&mut self, ix: usize, clicks: usize, held: Modifiers, cx: &mut Context<Self>) {
        if held.secondary(cx) {
            return self.tick(ix, cx);
        }
        self.choose(Light { place: Place::repo(ix), scope: self.light().scope }, clicks, cx)
    }

    /// The light goes to the name beside it, through all that the row and its menu have. From several it goes on
    /// from the last of them that way, to one alone. The list follows at once, or while a key is held down once it
    /// rests.
    pub(super) fn step_row(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.repo_row(cx) else { return };
        let light = self.light();
        let within = |place| Light { place, scope: light.scope.clone() };
        let mut all = vec![Light { place: Place::ALL, scope: None }];
        all.extend(light.scope.is_some().then(|| within(Place::ALL)));
        all.extend(row.named().chain(row.menu.iter().copied()).map(|ix| within(Place::repo(ix))));
        let lit = |one: &Light| *one == light || one.place.one().is_some_and(|ix| light.place.has(ix));
        let at = if by < 0 { all.iter().position(lit) } else { all.iter().rposition(lit) }.unwrap_or(0);
        let to = at.saturating_add_signed(by).min(all.len() - 1);
        // by hand: nothing is placed there, it is what the pointer must leave.
        self.home.row.ring = Some(window.mouse_position());
        crate::frames::notify(cx);
        if all[to] == light {
            return;
        }
        let to = all.swap_remove(to);
        let rested = self.home.row.stepping.is_none();
        if rested {
            self.go_to(to.clone(), cx);
        } else if let Some(ix) = to.place.one() {
            self.visit(ix, cx);
        }
        let rest = cx.background_executor().timer(RESTS);
        let follows = cx.spawn(async move |this, cx| {
            rest.await;
            this.update(cx, |this, cx| this.steps_rest(cx)).or_gone();
        });
        self.home.row.stepping = Some(Stepping { to, _follows: follows });
    }

    pub(super) fn steps_rest(&mut self, cx: &mut Context<Self>) {
        let Some(stepping) = self.home.row.stepping.take() else { return };
        // A page was opened before the keys came to rest, and stays.
        if !self.at_home() {
            return;
        }
        if stepping.to != self.light() {
            self.go_to(stepping.to, cx);
        }
        crate::frames::notify(cx);
    }

    pub(super) fn render_repo_row(&self, row: &Row, t: &Theme, cx: &mut Context<Self>) -> Div {
        let light = self.light();
        let ring = self.home.row.ring.is_some();
        let chip = |id: SharedString, w: f32, lit: bool| chip(t, id, w, lit, ring);
        let everything = Light { place: Place::ALL, scope: None };
        let all = chip("row-all".into(), self.chip_w(&"All".into(), None, false, cx), light == everything)
            .aria_label("All repositories")
            .child("All")
            .tip("Every repository")
            .on_click(chooses(everything, cx));
        let connection = light.scope.as_ref().map(|scope| {
            let to = Light { place: Place::ALL, scope: Some(scope.clone()) };
            let (name, lit) = (name_of(scope), light == to);
            let mark = match scope {
                ConnectionScope::Connection(id) => logo(t, id, self.who.connection_picture(id).as_ref()),
                ConnectionScope::Local => crate::menu::mark(t, icon::Icon::Folder),
            };
            chip("row-connection".into(), self.chip_w(&name, None, true, cx), lit)
                .mr(px(PARTED))
                .aria_label(name.clone())
                .child(dimmed(t, mark, lit))
                .child(words(name.clone()))
                .tip(format!("Every repository of {name}"))
                .on_click(chooses(to, cx))
        });

        let order = self.row_order(row, cx);
        let lit = |ix: usize| light.place.has(ix);
        let mut n = 0;
        let mut groups = Vec::new();
        for places in &row.places {
            let mut group = div().flex().flex_none().gap(px(BETWEEN));
            for &ix in places {
                let held = order.held() == Some(n);
                let one = self
                    .repo_chip(t, row, ix, lit(ix), held, cx)
                    // raised: in the hand.
                    .when(held, |d| d.bg(t.elevated).text_color(t.text).shadow_md());
                group = group.child(order.item(n, key_of(&self.repos[ix].session.repo), one));
                n += 1;
            }
            groups.push(group);
        }
        let end = (row.more > 0).then(|| {
            let open = self.home.end_open();
            let says = match row.hidden {
                0 => format!("{} more", row.more),
                chosen => format!("{} more, {chosen} of them chosen", row.more),
            };
            let label: SharedString = format!("+{}", row.more).into();
            let chip = chip("row-more".into(), self.chip_w(&label, None, false, cx), open || row.hidden > 0)
                .aria_label(says.clone())
                .child(label)
                .when(!open, |d| d.tip(says));
            let opens = cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_menu(true, window, cx));
            crate::popup::raises(chip, &self.home.end, 0., t.text, || true, opens)
        });
        let visitor = row.visitor.map(|ix| {
            let picks = move_to(cx, move |this, ev: ClickEvent, _, cx| {
                this.press_name(ix, ev.click_count(), ev.modifiers(), cx)
            });
            // What is kept free holds most names, and the longest are cut at the window's own ways.
            let chip = self.repo_chip(t, row, ix, lit(ix), false, cx).flex_shrink(1.).min_w_0();
            chip.on_click(move |ev, window, cx| picks(ev.clone(), window, cx))
        });
        div()
            .relative()
            .flex()
            .flex_shrink(1.)
            .min_w_0()
            .items_center()
            .h_full()
            .gap(px(BETWEEN))
            // What is free between the names moves the window, as the rest of the strip does.
            .child(window_grip().absolute().inset_0())
            .type_size(Size::Body)
            .child(all)
            .children(connection)
            .children(groups)
            .children(end)
            .children(visitor)
    }

    fn repo_chip(&self, t: &Theme, row: &Row, ix: usize, lit: bool, held: bool, cx: &App) -> Stateful<Div> {
        let repo = &self.repos[ix].session.repo;
        let picture = self.who.repo_logos.get(&repo.full_name().to_ascii_lowercase());
        let mark = crate::ui::repo_mark(&repo.repo, picture, icon::SIZE);
        let whose = row.whose.get(&ix);
        let w = self.repo_chip_w(ix, whose, cx);
        let whose = whose.cloned().map(|whose| div().flex_none().text_color(t.text_placeholder).child(whose));
        let id = format!("row-{}", key_of(repo));
        chip(t, id.into(), w, lit, self.home.row.ring.is_some())
            .aria_label(repo.full_name())
            .child(dimmed(t, mark, lit || held))
            .child(words(repo.repo.clone().into()))
            .children(whose)
            .tip(Tip::of(repo.full_name()).rows([format!(
                "{} {}",
                crate::keys::pretty("secondary-click"),
                if lit { "takes it out" } else { "adds it" }
            )]))
    }

    /// The names with a place, each put in order inside its connection.
    fn row_order(&self, row: &Row, cx: &mut Context<Self>) -> order::List {
        let refs = row.places.iter().map(|group| self.repo_refs(group)).collect();
        let names: Vec<usize> = row.named().collect();
        self.order_of("row-order", Along::Across, refs, cx).picks(
            Picks::OnClick,
            move_to(cx, move |this, pick: order::Pick, _, cx| {
                this.press_name(names[pick.ix], pick.clicks, pick.held, cx)
            }),
        )
    }

    /// The menu under "+4" goes where the count does: a wider window has a place for all of them.
    pub(super) fn shut_lost_menu(&mut self, cx: &App) {
        if self.home.end_open() && self.repo_row(cx).is_none_or(|row| row.more == 0) {
            self.home.more.shut(cx);
        }
    }

    /// The pointer moved, and the ring with the keys is gone.
    pub(super) fn pointer_moved(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.home.row.ring.is_some_and(|was| was != at) {
            self.home.row.ring = None;
            crate::frames::notify(cx);
        }
    }
}

impl Light {
    fn back(self) -> Light {
        let scope = self.scope.filter(|_| !self.place.is_all());
        Light { place: Place::ALL, scope }
    }
}

fn chooses(to: Light, cx: &Context<Main>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let me = cx.entity();
    move |ev, _, cx| me.update(cx, |this, cx| this.choose(to.clone(), ev.click_count(), cx))
}

fn name_of(scope: &ConnectionScope) -> SharedString {
    match scope {
        ConnectionScope::Connection(id) => id.clone().into(),
        ConnectionScope::Local => "Local".into(),
    }
}

const CHIP: &str = "row-chip";

fn chip(t: &Theme, id: SharedString, w: f32, lit: bool, ring: bool) -> Stateful<Div> {
    let seen = id.clone();
    div()
        .id(id)
        .group(CHIP)
        .debug_selector(move || seen.to_string())
        .block_mouse_except_scroll()
        .role(gpui::Role::Button)
        .aria_selected(lit)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(GAP))
        .w(px(w))
        .h(px(STRIP_ITEM_H))
        .px(px(PAD))
        .rounded_lg()
        .whitespace_nowrap()
        .cursor_pointer()
        .text_color(if lit { t.text } else { t.text_muted })
        .when(lit, |d| d.bg(t.ghost_selected))
        // On the lit one too: gpui follows the pointer only where there is a style for it, and the name would
        // stay bright after another is chosen.
        .hover(|s| s.bg(if lit { t.ghost_selected } else { crate::ui::column_hover(t) }).text_color(t.text))
        // tone: a step over the chosen fill, until the button is let go. Nothing shows through one in the hand.
        .active(|s| s.bg(t.background.blend(t.text.opacity(0.17))).text_color(t.text))
        .when(lit && ring, |d| {
            d.child(div().absolute().inset_0().rounded_lg().border_1().border_color(t.border_focused))
        })
}

fn words(name: SharedString) -> Div {
    div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(name)
}

/// The picture of one that is not chosen is at half strength, until the pointer is on its name.
fn dimmed(t: &Theme, mark: AnyElement, lit: bool) -> Div {
    let rest = if t.background.l < 0.5 { 0.5 } else { 0.6 };
    // harmless: a picture on its name, which is what is pressed.
    div().flex_none().opacity(if lit { 1. } else { rest }).group_hover(CHIP, |s| s.opacity(1.)).child(mark)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{GRIPPED, Load, Repo, home, selector::Pick};
    use crate::held::tests::down;
    use gpui::{Bounds, Entity, Modifiers, TestAppContext, VisualTestContext, point, size};
    use murdock_core::config::{Config, Connection, PickedRepo, ProviderAuth};
    use murdock_core::forge::{Forge, ProviderKind, fake::FakeForge};
    use murdock_core::{git::Git, session::Session};
    use proptest::prelude::*;
    use proptest::sample::Index;
    use std::{sync::Arc, time::Duration};

    #[derive(Debug, Clone)]
    enum Act {
        /// A press on one of the names in the row, the visitor too.
        Press(Index),
        Double(Index),
        /// A press on one of them with Cmd or Ctrl held.
        Tick(Index),
        /// A press on the box of one in the menu.
        MenuTick(Index),
        All,
        /// Any repository there is, as the menu's search finds it.
        Choose(Index),
        Connection(Index),
        /// A name in the row is carried so far, and let go or put back.
        Drag(Index, f32, bool),
        /// One in the menu.
        MenuDrag(Index, f32, bool),
        Keys(isize),
        Width(f32),
        Restart,
        /// The repositories are read again: in another order, and perhaps without one of them, or after a time
        /// that none could be opened.
        Reconnect(Index, Option<Index>, bool),
    }

    fn acts() -> impl Strategy<Value = Vec<Act>> {
        let ix = any::<Index>;
        let act = prop_oneof![
            3 => ix().prop_map(Act::Press),
            1 => ix().prop_map(Act::Double),
            5 => ix().prop_map(Act::Tick),
            3 => ix().prop_map(Act::MenuTick),
            1 => Just(Act::All),
            3 => ix().prop_map(Act::Choose),
            2 => ix().prop_map(Act::Connection),
            4 => (ix(), -900f32..900., prop::bool::weighted(0.75)).prop_map(|(a, b, c)| Act::Drag(a, b, c)),
            3 => (ix(), -300f32..300., prop::bool::weighted(0.75)).prop_map(|(a, b, c)| Act::MenuDrag(a, b, c)),
            2 => (-5isize..6).prop_map(Act::Keys),
            1 => (900f32..2600.).prop_map(Act::Width),
            1 => Just(Act::Restart),
            2 => (ix(), prop::option::of(ix()), any::<bool>()).prop_map(|(a, b, c)| Act::Reconnect(a, b, c)),
        ];
        prop::collection::vec(act, 1..12)
    }

    const HOSTS: [&str; 3] = ["acme", "northstar", "orbit"];

    fn connections() -> Vec<Connection> {
        let conn = |name: &str| Connection {
            name: Some(name.into()),
            provider: ProviderKind::Bitbucket,
            auth: ProviderAuth { token: Some("made-up".into()), email: None, host: None },
            root: None,
            workspaces: Vec::new(),
            artifacts: None,
            downloads: None,
            tracker: None,
        };
        HOSTS.map(conn).into()
    }

    /// One read through the connection of its workspace.
    fn session(dir: &std::path::Path, repo: &RepoRef) -> Session {
        let fake = FakeForge::new(ProviderKind::Bitbucket);
        fake.open_as("ann", "work", "main");
        let forge: Arc<dyn Forge> = Arc::new(fake);
        let mut session = Session::over(Git::open(dir).unwrap(), forge).unwrap();
        let picked = PickedRepo { connection: Some(repo.workspace.clone()), ..PickedRepo::of(repo.clone()) };
        session.repo = repo.clone();
        session.config = Config { connections: connections(), repos: vec![picked], ..Default::default() };
        session
    }

    /// A window over made-up repositories, `lens` of each connection, the names as long as `long` says. Of
    /// the connections the window knows the first `known`.
    fn up<'a>(
        cx: &'a mut TestAppContext,
        lens: &[usize],
        known: usize,
        long: &[usize],
    ) -> (Entity<Main>, &'a mut VisualTestContext, tempfile::TempDir) {
        cx.update(|cx| {
            crate::field::init(cx);
        });
        let (main, cx): (_, &mut VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let dir = tempfile::tempdir().unwrap();
        let mut git = std::process::Command::new("git");
        assert!(git.args(["init", "-q", "-b", "main"]).current_dir(dir.path()).status().unwrap().success());
        let mut repos = Vec::new();
        for n in 0..*lens.iter().max().unwrap() {
            for (c, _) in lens.iter().enumerate().filter(|(_, len)| n < **len) {
                let name = format!("r{}-{}", repos.len(), "x".repeat(long[repos.len() % long.len()]));
                let provider = Some(ProviderKind::Bitbucket);
                repos.push(RepoRef { provider, workspace: HOSTS[c].into(), repo: name });
            }
        }
        main.update(cx, |m, cx| {
            m.home.row.config = Some(dir.path().join("config.toml"));
            (m.settings, m.onboarding) = (None, None);
            crate::released::load_auto(&Default::default());
            read(m, dir.path(), &repos, &connections()[..known], cx);
        });
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        settle(cx);
        (main, cx, dir)
    }

    /// These repositories are read, as after a start or a change in Settings.
    fn read(
        m: &mut Main,
        dir: &std::path::Path,
        repos: &[RepoRef],
        known: &[Connection],
        cx: &mut Context<Main>,
    ) {
        let sessions = repos.iter().map(|r| session(dir, r)).collect();
        let mut config = Config { connections: known.to_vec(), ..Default::default() };
        config.ui.order = m.home.order.clone();
        let opened = murdock_core::session::Opened { sessions, problems: Vec::new() };
        m.connect_with(crate::app::Connected { opened: Ok(opened), config, history: Vec::new() }, cx)
            .unwrap();
        crate::frames::notify(cx);
    }

    type Groups = Vec<Vec<RepoRef>>;

    /// What the selector's menu lists, connection by connection.
    fn menu(main: &Entity<Main>, cx: &VisualTestContext) -> Groups {
        main.read_with(cx, |m, _| {
            m.grouped(m.listed()).into_iter().map(|(_, repos)| m.repo_refs(&repos)).collect()
        })
    }

    fn row(main: &Entity<Main>, cx: &VisualTestContext) -> Option<Row> {
        main.read_with(cx, |m, cx| m.repo_row(cx))
    }

    fn bounds(cx: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
        // gpui keeps what a test asks for by the name it was drawn under, for the life of the test.
        cx.debug_bounds(Box::leak(id.to_string().into_boxed_str())).unwrap_or_else(|| panic!("{id} is drawn"))
    }

    fn chip_at(main: &Entity<Main>, cx: &mut VisualTestContext, ix: usize) -> Bounds<Pixels> {
        let id = main.read_with(cx, |m, _| format!("row-{}", key_of(&m.repos[ix].session.repo)));
        bounds(cx, &id)
    }

    /// Carries what is at `from` by `by`, and lets it go or puts it back.
    fn carry(cx: &mut VisualTestContext, from: Point<Pixels>, by: Point<Pixels>, drops: bool) {
        let left = gpui::MouseButton::Left;
        cx.simulate_mouse_move(from, None, Modifiers::none());
        cx.simulate_mouse_down(from, left, Modifiers::none());
        for part in [0.3, 1.] {
            cx.simulate_mouse_move(from + by * part, left, Modifiers::none());
            cx.run_until_parked();
        }
        if !drops {
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_mouse_up(from + by, left, Modifiers::none());
        cx.run_until_parked();
    }

    fn settle(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        for _ in 0..2 {
            cx.executor().advance_clock(Duration::from_millis(400));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
    }

    /// One group of `after` is `before`'s with one taken out and put in elsewhere, or nothing changed. It went
    /// `far` enough to pass the one beside it, if there was one: -1 is to the front, 0 is not so far.
    fn one_moved(before: &Groups, after: &Groups, it: &RepoRef, far: isize) {
        let without = |groups: &Groups| -> Groups {
            groups.iter().map(|g| g.iter().filter(|r| !r.same(it)).cloned().collect()).collect()
        };
        assert_eq!(without(before), without(after), "all others stand as they did");
        for (was, is) in before.iter().zip(after) {
            assert_eq!(was.len(), is.len(), "it stays with its connection");
            let at = |group: &[RepoRef]| group.iter().position(|r| r.same(it));
            let (Some(from), Some(to)) = (at(was), at(is)) else { continue };
            match far {
                1 => assert!(to > from || from + 1 == was.len(), "it went on: {from} {to}"),
                -1 => assert!(to < from || from == 0, "it went to the front: {from} {to}"),
                _ => {}
            }
        }
    }

    /// Nothing that was listed moved or went, and what came in stands last in its connection. `went` is
    /// true of another connection's list and of another start, which need not list the same ones.
    fn stands(before: &Groups, after: &Groups, named: &[RepoRef], went: bool) {
        for (was, is) in before.iter().zip(after) {
            let left: Vec<&RepoRef> = was.iter().filter(|r| is.iter().any(|i| i.same(r))).collect();
            assert!(went || left.len() == was.len(), "a name went: {was:?} {is:?}");
            let stayed: Vec<&RepoRef> = is.iter().filter(|r| was.iter().any(|w| w.same(r))).collect();
            assert_eq!(left, stayed, "a name moved");
            // One that has a place in the order already, from a time it was listed, is back there.
            let known: Vec<&RepoRef> =
                is.iter().filter(|r| was.iter().chain(named).any(|w| w.same(r))).collect();
            if !went {
                assert_eq!(is[..known.len()].iter().collect::<Vec<_>>(), known, "a new one stands last");
            }
        }
    }

    fn does(main: &Entity<Main>, cx: &mut VisualTestContext, dir: &std::path::Path, act: &Act) {
        let (before, was, gripped) = (menu(main, cx), row(main, cx), GRIPPED.get());
        let named: Vec<RepoRef> = main.read_with(cx, |m, _| m.home.order.named().to_vec());
        let scope = main.read_with(cx, |m, _| m.nav.connection_scope.clone());
        let light = main.read_with(cx, |m, _| m.light());
        let shown: Vec<usize> = was.iter().flat_map(|r| r.named().chain(r.visitor)).collect();
        let within = |place| Light { place, scope: scope.clone() };
        let far = |by: f32, past: f32| if by.abs() > past { by.signum() as isize } else { 0 };
        let mut dragged = None;
        let mut want = None;
        match act {
            Act::Press(ix) | Act::Double(ix) if !shown.is_empty() => {
                let ix = shown[ix.index(shown.len())];
                let at = chip_at(main, cx, ix).center();
                cx.simulate_click(at, Modifiers::none());
                let to = within(Place::repo(ix));
                want = Some(if light == to { light.clone().back() } else { to.clone() });
                if matches!(act, Act::Double(_)) {
                    let (button, modifiers) = (gpui::MouseButton::Left, Modifiers::none());
                    for ev in [
                        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                            button,
                            position: at,
                            modifiers,
                            click_count: 2,
                            first_mouse: false,
                        }),
                        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                            button,
                            position: at,
                            modifiers,
                            click_count: 2,
                        }),
                    ] {
                        cx.update(|window, cx| window.dispatch_event(ev, cx));
                    }
                    want = Some(to);
                }
            }
            Act::Tick(ix) if !shown.is_empty() => {
                let ix = shown[ix.index(shown.len())];
                let at = chip_at(main, cx, ix).center();
                let held = cx.update(|_, cx| Modifiers::secondary_key(cx));
                cx.simulate_click(at, held);
                want = Some(within(ticked(&light.place, ix)));
            }
            Act::MenuTick(ix) => {
                main.update_in(cx, |m, window, cx| m.toggle_picker(window, cx));
                settle(cx);
                let all: Vec<RepoRef> = before.iter().flatten().cloned().collect();
                let repo = all[ix.index(all.len())].clone();
                let ix = main.read_with(cx, |m, _| m.repos.iter().position(|r| r.session.repo.same(&repo)));
                let (ix, id) = (ix.unwrap(), format!("tick-{}", key_of(&repo)));
                want = Some(light.clone());
                if let Some(at) =
                    cx.debug_bounds(Box::leak(id.into_boxed_str())).filter(|at| at.bottom() < px(400.))
                {
                    cx.simulate_click(at.center(), Modifiers::none());
                    settle(cx);
                    let place = ticked(&light.place, ix);
                    let inside = main.read_with(cx, |m, _| m.repos.in_scope(ix, scope.as_ref()));
                    let boxes = main.read_with(cx, |m, cx| {
                        let picks = m.picker_picks(m.home.more.get().expect("the menu stays"), cx);
                        let current = picks.iter().filter(|p| p.is_current(m)).filter_map(Pick::session);
                        Place::of(current)
                    });
                    assert_eq!(boxes, place, "the menu says the same");
                    want = Some(Light { place, scope: scope.clone().filter(|_| inside) });
                }
                main.update(cx, |m, cx| m.shut_picker(cx));
            }
            Act::All if was.is_some() => {
                let at = bounds(cx, "row-all").center();
                cx.simulate_click(at, Modifiers::none());
                want = Some(Light { place: Place::ALL, scope: None });
            }
            Act::Choose(ix) => {
                let ix = ix.index(main.read_with(cx, |m, _| m.repos.len()));
                main.update(cx, |m, cx| m.set_place(Place::repo(ix), cx));
                let inside = main.read_with(cx, |m, _| m.repos.in_scope(ix, scope.as_ref()));
                want = Some(Light { place: Place::repo(ix), scope: scope.clone().filter(|_| inside) });
            }
            Act::Connection(n) => {
                let ids =
                    main.read_with(cx, |m, _| m.nav.connections.iter().map(|c| c.id()).collect::<Vec<_>>());
                if !ids.is_empty() {
                    let to = Some(ConnectionScope::Connection(ids[n.index(ids.len())].clone()));
                    main.update(cx, |m, cx| m.pick_connection(to.clone(), cx));
                    want = Some(Light { place: Place::ALL, scope: to });
                }
            }
            Act::Drag(ix, by, drops) if was.as_ref().is_some_and(|r| r.named().count() > 0) => {
                let names: Vec<usize> = was.as_ref().unwrap().named().collect();
                let ix = names[ix.index(names.len())];
                let from = chip_at(main, cx, ix).center();
                if by.abs() > 4. {
                    carry(cx, from, point(px(*by), px(2.)), *drops);
                    let repo = main.read_with(cx, |m, _| m.repos[ix].session.repo.clone());
                    // One cannot go past the last that has a place.
                    let last = was.iter().flat_map(|r| &r.places).any(|g| g.last() == Some(&ix));
                    dragged = drops.then(|| (repo, if last && *by > 0. { 0 } else { far(*by, CHIP_W) }));
                    want = Some(light);
                }
            }
            Act::MenuDrag(ix, by, drops) => {
                main.update_in(cx, |m, window, cx| m.toggle_picker(window, cx));
                settle(cx);
                let all: Vec<RepoRef> = before.iter().flatten().cloned().collect();
                let repo = all[ix.index(all.len())].clone();
                // Two presses where the list is longer than the menu is would be another test.
                let at = cx.debug_bounds(Box::leak(format!("menu-{}", key_of(&repo)).into_boxed_str()));
                if let Some(at) = at.filter(|at| at.bottom() < px(400.) && by.abs() > 4.) {
                    carry(cx, at.center(), point(px(2.), px(*by)), *drops);
                    dragged = drops.then(|| (repo, far(*by, 60.)));
                    main.read_with(cx, |m, _| assert!(m.home.more.is_up(), "the menu stays"));
                }
                main.update(cx, |m, cx| m.shut_picker(cx));
                want = Some(light);
            }
            Act::Keys(n) => {
                for _ in 0..n.abs() {
                    down(cx, if *n < 0 { "left" } else { "right" }, false);
                }
                let place = main.read_with(cx, |m, _| m.light().place);
                assert!(*n == 0 || was.is_none() || place.chosen().len() < 2, "the keys go to one alone");
            }
            Act::Width(w) => {
                cx.simulate_resize(size(px(*w), px(900.)));
                want = Some(light);
            }
            Act::Restart => main.update(cx, |m, cx| {
                m.home.listed = Default::default();
                m.home.top.clear();
                let file = m.home.row.config.clone().unwrap();
                let text = std::fs::read_to_string(file).unwrap_or_default();
                m.home.order = Config::parse(&text).unwrap().ui.order;
                m.home.row.visitor = None;
                (m.nav.place, m.nav.connection_scope) = (Place::ALL, None);
                m.nav.kept = serde_json::from_str(&serde_json::to_string(&m.nav.kept).unwrap()).unwrap();
                m.place_is_back();
                m.rank_top(cx);
                m.read_new(cx);
                m.rebuild_list();
                crate::frames::notify(cx);
                want = Some(light);
            }),
            Act::Reconnect(from, out, fails) => {
                let mut repos: Vec<RepoRef> =
                    main.read_with(cx, |m, _| m.repos.iter().map(|r| r.session.repo.clone()).collect());
                let lit: Vec<RepoRef> = light.place.chosen().iter().map(|&ix| repos[ix].clone()).collect();
                // Where none could be opened, nothing but the config still knows an order.
                let at = if *fails { 0 } else { from.index(repos.len()) };
                repos.rotate_left(at);
                if let Some(out) = out.filter(|_| repos.len() > 2) {
                    repos.remove(out.index(repos.len()));
                }
                main.update(cx, |m, cx| {
                    let known = m.nav.connections.clone();
                    if *fails {
                        read(m, dir, &[], &[], cx);
                        assert!(m.nav.place.is_all());
                    }
                    read(m, dir, &repos, &known, cx)
                });
                let is = |r: &Repo| lit.iter().any(|lit| lit.same(&r.session.repo));
                let at = main.read_with(cx, |m, _| {
                    (0..m.repos.len()).filter(|&ix| is(&m.repos[ix])).collect::<Vec<_>>()
                });
                want = Some(Light { place: Place::of(at), scope: scope.clone() });
            }
            _ => {}
        }
        settle(cx);
        assert_eq!(GRIPPED.get(), gripped, "no name moves the window");
        let after = menu(main, cx);
        match &dragged {
            Some((it, far)) => {
                one_moved(&before, &after, it, *far);
                let now = main.read_with(cx, |m, _| m.home.order.named().to_vec());
                let new = before.iter().flatten().filter(|r| !named.iter().any(|n| n.same(r)));
                let stood: Vec<RepoRef> = named.iter().chain(new).cloned().collect();
                assert!(before != after || now == stood || now == named, "what went nowhere is written so");
            }
            None => {
                let same = main.read_with(cx, |m, _| m.nav.connection_scope == scope);
                stands(&before, &after, &named, !same || matches!(act, Act::Restart | Act::Reconnect(..)))
            }
        }
        if let Some(want) = want {
            assert_eq!(main.read_with(cx, |m, _| m.light()), want, "what is lit");
        }
        let now = row(main, cx);
        if let (Some(was), Some(now)) = (&was, &now)
            && !matches!(
                act,
                Act::Width(_) | Act::Restart | Act::Reconnect(..) | Act::MenuDrag(..) | Act::Drag(..)
            )
            && main.read_with(cx, |m, _| m.nav.connection_scope == scope)
        {
            assert_eq!(was.places, now.places, "no press moves a name");
        }
        looks(main, cx, &after);
    }

    /// `ix` in it, or out of it.
    fn ticked(place: &Place, ix: usize) -> Place {
        let others = place.chosen().iter().copied().filter(|r| *r != ix);
        Place::of(others.chain((!place.has(ix)).then_some(ix)))
    }

    /// The list and the selector are of what is lit. Each of these repositories has one pull request.
    fn one_answer(main: &Entity<Main>, cx: &mut VisualTestContext) {
        main.read_with(cx, |m, _| {
            let (Load::Ready(shown), Load::Ready(rows)) = (m.home.shown(), m.home.rows()) else {
                panic!("the list is read")
            };
            // The list shows the first few of a long group, and counts the others.
            let seen = shown.iter().filter(|r| !r.branches().is_empty());
            let seen: Vec<usize> = seen.filter_map(super::super::list::Row::repo).collect();
            let cut = shown.iter().any(|r| matches!(r, super::super::list::Row::All(_)));
            let rows =
                rows.iter().filter(|r| !r.branches().is_empty()).filter_map(super::super::list::Row::repo);
            let place = m.light().place;
            let of = if place.is_all() { Place::of(m.home.top.iter().copied()) } else { place.clone() };
            assert_eq!(Place::of(rows), of, "the list is of what is lit");
            assert!(seen.iter().all(|ix| of.has(*ix)), "and shows nothing else");
            assert!(cut || Place::of(seen.iter().copied()) == of, "one that is not shown is counted");
            let says = m.place_name();
            match place.chosen() {
                [] => assert_eq!(says, m.light().scope.as_ref().map(|s| name_of(s).to_string())),
                [ix] => assert_eq!(says, Some(m.repos.repo_label(*ix))),
                several => assert_eq!(says, Some(format!("{} repositories", several.len()))),
            }
        });
    }

    /// The row as it stands: the menu's order from its start, and all of it on the window.
    fn looks(main: &Entity<Main>, cx: &mut VisualTestContext, menu: &Groups) {
        one_answer(main, cx);
        let Some(row) = row(main, cx) else { return };
        let (light, window) = main.read_with(cx, |m, _| (m.light(), m.reading.window_w));
        let names = main.read_with(cx, |m, _| m.repo_refs(&row.named().collect::<Vec<_>>()));
        let settled: Vec<RepoRef> = main.read_with(cx, |m, _| {
            let inside = |r: &&RepoRef| {
                let of = light.scope.as_ref().map(name_of);
                of.is_none_or(|of| of == r.workspace) && !m.home.listed.came(r)
            };
            menu.iter().flatten().filter(inside).cloned().collect()
        });
        assert_eq!(names, settled[..names.len()], "the row stands in the menu's order");
        assert!(names.len() <= MOST);
        let seen = |ix: &usize| row.named().chain(row.visitor).any(|r| r == *ix);
        let hidden: Vec<usize> = light.place.chosen().iter().copied().filter(|ix| !seen(ix)).collect();
        assert_eq!(hidden.len(), row.hidden, "what is lit is seen, or lights the count");
        assert!(
            row.visitor.is_none_or(|ix| hidden.is_empty() || light.place.has(ix)),
            "one of them stands there"
        );
        assert!(hidden.iter().all(|ix| row.menu.contains(ix)), "and its menu lists the rest");
        assert!(row.visitor.is_none_or(|ix| row.menu.contains(&ix)), "the menu goes on listing it");
        assert!(row.more <= row.menu.len() && row.more + 1 >= row.menu.len());
        let mut before = bounds(cx, "row-all");
        let mut chips: Vec<_> = light.scope.iter().map(|_| bounds(cx, "row-connection")).collect();
        chips.extend(row.named().map(|ix| chip_at(main, cx, ix)).collect::<Vec<_>>());
        chips.extend((row.more > 0).then(|| bounds(cx, "row-more")));
        chips.extend(row.visitor.map(|ix| chip_at(main, cx, ix)));
        for chip in chips {
            assert!(chip.left() >= before.right(), "{chip:?} lies on the one before: {before:?}");
            before = chip;
        }
        // A Mac draws the window's close itself.
        let close = cx.debug_bounds("button window-close");
        let ways = close.map_or(px(window), |close| close.left()) - 2. * px(home::SHEET_GAP);
        assert!(before.right() <= ways, "it ends before the window's own ways: {before:?} {ways:?}");
        let kept = px(window - main.read_with(cx, |m, _| m.ways_w()));
        assert!(kept <= ways, "what it is promised is there: {kept:?} {ways:?}");
        assert!(close.is_none_or(|close| close.right() < px(window)), "and these stay on the window");
        let mut grips = |x: Pixels| {
            let was = GRIPPED.get();
            cx.simulate_click(point(x, before.center().y), Modifiers::none());
            GRIPPED.get() - was
        };
        assert_eq!(grips(px(row.at) - px(4.)), 1, "what is free before the names moves the window");
        if before.right() + px(4.) < ways {
            assert_eq!(grips(before.right() + px(4.)), 1, "and what is free after them");
        }
    }

    /// The law of the row: whatever is pressed, chosen, stepped to, dragged, put back or made narrow, the row
    /// stands in the menu's order from its start, only a drag moves a name and only inside its connection, a
    /// press takes none away, and what is lit is seen and is what was asked for, after another start too. The row,
    /// the selector and the list are always of the same repositories, and never of none.
    #[test]
    fn the_row_is_the_menus_order_and_only_a_drag_changes_it() {
        let config = ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() };
        let lens = prop::collection::vec(1..7usize, 1..4);
        let long = prop::collection::vec(0..30usize, 1..6);
        let held = proptest::test_runner::TestRunner::new(config).run(
            &(lens, 0..=HOSTS.len(), long, 900f32..2600., acts()),
            |(lens, known, long, width, acts)| {
                crate::app::keyboard::tests::as_the_window(|cx| {
                    let (main, cx, dir) = up(cx, &lens, known, &long);
                    cx.simulate_resize(size(px(width), px(900.)));
                    settle(cx);
                    let listed = menu(&main, cx);
                    looks(&main, cx, &listed);
                    acts.iter().for_each(|act| does(&main, cx, dir.path(), act));
                });
                Ok(())
            },
        );
        held.unwrap_or_else(|why| panic!("{why}"));
    }

    /// Nine of one connection: seven are listed, and in this window not all of them have a place.
    fn nine(does: impl Fn(&Entity<Main>, &mut VisualTestContext) + Send + Sync + 'static) {
        crate::app::keyboard::tests::as_the_window(move |cx| {
            let (main, cx, _dir) = up(cx, &[9], 1, &[12]);
            cx.simulate_resize(size(px(1200.), px(900.)));
            settle(cx);
            does(&main, cx);
        });
    }

    #[test]
    fn a_page_opened_before_the_keys_rest_stays() {
        nine(|main, cx| {
            down(cx, "right", false);
            down(cx, "right", false);
            main.update(cx, |m, _| m.history.history_view = true);
            settle(cx);
            assert!(main.read_with(cx, |m, _| m.history.history_view));
        });
    }

    #[test]
    fn the_menu_of_the_rest_is_gone_once_all_have_a_place() {
        nine(|main, cx| {
            main.update_in(cx, |m, window, cx| m.toggle_menu(true, window, cx));
            settle(cx);
            assert!(main.read_with(cx, |m, _| m.home.end_open()));
            cx.simulate_resize(size(px(2600.), px(900.)));
            settle(cx);
            assert!(!main.read_with(cx, |m, _| m.dropdown_open()));
        });
    }

    #[test]
    fn one_that_was_asked_for_is_listed_among_the_others() {
        nine(|main, cx| {
            assert_eq!(menu(main, cx)[0].len(), 7);
            main.update(cx, |m, cx| {
                let repo = m.repos[8].session.repo.clone();
                m.home.listed.welcome(&repo);
                m.rerank(cx);
                assert!(m.listed().contains(&8) && !m.home.listed.came(&repo));
            });
        });
    }

    /// One press with the pointer, the second of two when `clicks` says so.
    fn press(cx: &mut VisualTestContext, at: Point<Pixels>, modifiers: Modifiers, clicks: usize) {
        let (button, first_mouse) = (gpui::MouseButton::Left, false);
        cx.simulate_event(gpui::MouseDownEvent {
            button,
            position: at,
            modifiers,
            click_count: clicks,
            first_mouse,
        });
        cx.simulate_event(gpui::MouseUpEvent { button, position: at, modifiers, click_count: clicks });
        cx.run_until_parked();
    }

    fn chosen(main: &Entity<Main>, cx: &VisualTestContext) -> Vec<usize> {
        main.read_with(cx, |m, _| m.nav.place.chosen().to_vec())
    }

    #[test]
    fn every_quick_press_with_the_key_held_counts() {
        nine(|main, cx| {
            let of = row(main, cx).unwrap().places[0].clone();
            let (first, second) = (chip_at(main, cx, of[0]).center(), chip_at(main, cx, of[1]).center());
            let held = cx.update(|_, cx| Modifiers::secondary_key(cx));
            press(cx, first, Modifiers::none(), 1);
            for (clicks, want) in [(1, &of[..2]), (2, &of[..1]), (3, &of[..2])] {
                press(cx, second, held, clicks);
                assert_eq!(chosen(main, cx), want);
            }
            press(cx, first, Modifiers::none(), 2);
            assert_eq!(chosen(main, cx), of[..1], "nor is it the first press of a double click");
        });
    }

    #[test]
    fn enter_chooses_one_and_with_the_key_held_ticks_it() {
        nine(|main, cx| {
            main.update_in(cx, |m, window, cx| m.toggle_picker(window, cx));
            settle(cx);
            // Under All repositories and the connection.
            cx.simulate_keystrokes("down down");
            for (keys, ticked) in
                [("secondary-enter", 1), ("down secondary-enter", 2), ("secondary-enter", 1)]
            {
                cx.simulate_keystrokes(keys);
                crate::held::tests::up(cx, "enter");
                settle(cx);
                assert!(main.read_with(cx, |m, _| m.home.more.is_up()), "the menu stays");
                assert_eq!(chosen(main, cx).len(), ticked);
            }
            cx.simulate_keystrokes("secondary-enter");
            crate::held::tests::up(cx, "enter");
            cx.simulate_keystrokes("enter");
            settle(cx);
            assert_eq!(chosen(main, cx).len(), 1);
            assert!(!main.read_with(cx, |m, _| m.home.more.is_up()));
        });
    }

    #[test]
    fn the_menu_counts_the_repositories_it_does_not_list() {
        nine(|main, cx| {
            main.update_in(cx, |m, window, cx| m.toggle_picker(window, cx));
            settle(cx);
            main.read_with(cx, |m, cx| {
                let picks = m.picker_picks(m.home.more.get().expect("the menu is up"), cx);
                let listed = picks.iter().filter_map(Pick::session).count();
                assert!(listed < m.repos.len());
                assert_eq!(listed + m.unlisted(&picks), m.repositories_in(None).len());
            });
        });
    }

    #[test]
    fn a_tick_after_a_search_keeps_the_words_and_the_rows() {
        nine(|main, cx| {
            main.update_in(cx, |m, window, cx| m.toggle_picker(window, cx));
            settle(cx);
            cx.simulate_input("r");
            settle(cx);
            let found = |cx: &mut VisualTestContext| {
                main.read_with(cx, |m, cx| {
                    let more = m.home.more.get().expect("the menu stays");
                    let picks = m.picker_picks(more, cx);
                    (more.query.clone(), picks.iter().filter_map(Pick::session).collect::<Vec<_>>())
                })
            };
            let was = found(cx);
            let last = *was.1.last().unwrap();
            assert!(!main.read_with(cx, |m, _| m.listed().contains(&last)), "one that is not listed");
            let id = main.read_with(cx, |m, _| format!("tick-{}", key_of(&m.repos[last].session.repo)));
            let at = bounds(cx, &id).center();
            cx.simulate_click(at, Modifiers::none());
            settle(cx);
            assert_eq!(chosen(main, cx), [last]);
            assert!(main.read_with(cx, |m, _| m.listed().contains(&last)), "it is listed from here on");
            assert_eq!(found(cx), was, "no row moves from under the pointer");
        });
    }

    #[test]
    fn one_taken_off_the_list_leaves_the_others_chosen() {
        nine(|main, cx| {
            main.update(cx, |m, cx| {
                m.pick_connection(Some(ConnectionScope::Connection(HOSTS[0].into())), cx);
                for ix in 0..3 {
                    m.tick(ix, cx);
                }
                for left in [&[0, 2][..], &[2], &[]] {
                    let gone = [1, 0, 2][2 - left.len()];
                    m.remove_from_top(m.repos[gone].session.repo.clone(), cx);
                    assert_eq!(m.nav.place.chosen(), left);
                }
                assert!(m.nav.connection_scope.is_some(), "none of them left is one step back");
            });
        });
    }

    #[test]
    fn a_connection_without_repositories_opens_on_an_empty_list() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            let (main, cx, dir) = up(cx, &[2], 2, &[4]);
            let none = ConnectionScope::Connection(HOSTS[1].into());
            main.update(cx, |m, cx| {
                m.pick_connection(Some(none.clone()), cx);
                let repos = m.repo_refs(&[0, 1]);
                m.nav.connection_scope = None;
                m.home.boot = Some("Reading 2 repositories".into());
                read(m, dir.path(), &repos, &connections()[..2], cx);
            });
            settle(cx);
            main.read_with(cx, |m, _| {
                assert_eq!(m.nav.connection_scope, Some(none), "as it was left");
                assert!(m.home.boot.is_none() && matches!(m.home.shown(), Load::Ready(_)));
            });
        });
    }

    /// Ten repositories, each with a host of its own that counts what it is asked.
    fn ten(does: impl Fn(&Entity<Main>, &[Arc<FakeForge>], &mut VisualTestContext) + Send + Sync + 'static) {
        crate::app::keyboard::tests::as_the_window(move |cx| {
            let (main, cx, dir) = up(cx, &[10], 1, &[4]);
            let hosts: Vec<_> = (0..10).map(|_| Arc::new(FakeForge::new(ProviderKind::Bitbucket))).collect();
            main.update(cx, |m, cx| {
                for (ix, host) in hosts.iter().enumerate() {
                    let mut session = session(dir.path(), &m.repos[ix].session.repo.clone());
                    session.forge = host.clone();
                    m.repos.get_mut(ix).unwrap().session = Arc::new(session);
                    m.join(ix, cx);
                }
                m.rerank(cx);
                m.refresh(cx);
            });
            settle(cx);
            does(&main, &hosts, cx);
        });
    }

    #[test]
    fn what_is_on_its_way_for_others_is_not_shown() {
        ten(|main, _, cx| {
            main.update(cx, |m, cx| {
                m.set_view(crate::app::filter::View::Merged, cx);
                m.tick(0, cx);
                m.read_chosen(cx);
                m.tick(1, cx);
            });
            cx.run_until_parked();
            assert!(main.read_with(cx, |m, _| matches!(m.home.shown(), Load::Loading)));
            settle(cx);
            assert!(main.read_with(cx, |m, _| matches!(m.home.shown(), Load::Ready(_))));
        });
    }

    /// The tags are of the ones that are ticked: at once where theirs were read before, else once the hand rests.
    #[test]
    fn a_tick_changes_the_tags() {
        ten(|main, _, cx| {
            let root = main.read_with(cx, |m, _| m.repos[0].session.git().unwrap().root().to_path_buf());
            let commit = "-c user.name=A -c user.email=a@example.invalid commit -q --allow-empty -m One";
            for args in [commit, "tag v1"] {
                let mut git = std::process::Command::new("git");
                assert!(git.args(args.split(' ')).current_dir(&root).status().unwrap().success(), "{args}");
            }
            // Before the hand rests, and after.
            let ticked = |cx: &mut VisualTestContext, ix| {
                let of = |cx: &VisualTestContext| {
                    main.read_with(cx, |m, _| match m.home.shown() {
                        Load::Ready(rows) => {
                            let mut of: Vec<usize> =
                                (0..rows.len()).filter_map(|ix| Some(m.home.tag_at(ix)?.0)).collect();
                            of.sort_unstable();
                            Some(of)
                        }
                        _ => None,
                    })
                };
                main.update(cx, |m, cx| m.tick(ix, cx));
                cx.run_until_parked();
                let at_once = of(cx);
                settle(cx);
                (at_once, of(cx))
            };
            main.update(cx, |m, cx| m.tick(0, cx));
            main.update(cx, |m, cx| m.set_view(crate::app::filter::View::Tags, cx));
            settle(cx);
            assert_eq!(ticked(cx, 1), (None, Some(vec![0, 1])));
            assert_eq!(ticked(cx, 0), (Some(vec![1]), Some(vec![1])));
            assert_eq!(ticked(cx, 0), (Some(vec![0, 1]), Some(vec![0, 1])));
        });
    }

    #[test]
    fn one_taken_off_the_list_is_out_of_what_a_host_is_asked() {
        ten(|main, hosts, cx| {
            main.update(cx, |m, cx| {
                m.set_view(crate::app::filter::View::Merged, cx);
                (0..2).for_each(|ix| m.tick(ix, cx));
            });
            settle(cx);
            let asked = || [hosts[0].calls("list_prs"), hosts[1].calls("list_prs")];
            let was = asked();
            main.update(cx, |m, cx| m.remove_from_top(m.repos[1].session.repo.clone(), cx));
            settle(cx);
            assert_eq!(asked(), [was[0] + 1, was[1]]);
        });
    }

    #[test]
    fn one_nothing_was_read_of_is_not_called_empty() {
        nine(|main, cx| {
            let unread = |cx: &VisualTestContext| main.read_with(cx, |m, _| m.chosen_unread());
            let ix = main.read_with(cx, |m, _| (0..9).find(|ix| m.repos[*ix].read.untouched())).unwrap();
            main.update(cx, |m, cx| m.tick(ix, cx));
            assert!(unread(cx));
            settle(cx);
            assert!(!unread(cx));
        });
    }

    /// Ten ticks in a row ask each host once, when the hand rests, and one more tick asks each once again. In
    /// flight, where all of them are read already, a tick asks nothing.
    #[test]
    fn a_tick_asks_no_host_twice() {
        ten(|main, hosts, cx| {
            let asked = |call: Option<&str>| -> Vec<usize> {
                hosts.iter().map(|h| call.map_or_else(|| h.calls_in_all(), |call| h.calls(call))).collect()
            };
            let ticks = |cx: &mut VisualTestContext, of: std::ops::Range<usize>| {
                main.update(cx, |m, cx| of.for_each(|ix| m.tick(ix, cx)));
            };
            let before = asked(None);
            ticks(cx, 0..10);
            settle(cx);
            assert_eq!(asked(None), before, "in flight");
            ticks(cx, 0..10);
            main.update(cx, |m, cx| m.set_view(crate::app::filter::View::Merged, cx));
            settle(cx);
            let start = asked(Some("list_prs"));
            let since = || -> Vec<usize> {
                asked(Some("list_prs")).iter().zip(&start).map(|(now, was)| now - was).collect()
            };
            ticks(cx, 0..10);
            cx.executor().advance_clock(RESTS - Duration::from_millis(1));
            cx.run_until_parked();
            assert_eq!(since(), [0; 10], "nothing before the hand rests");
            settle(cx);
            assert_eq!(since(), [1; 10]);
            ticks(cx, 9..10);
            settle(cx);
            assert_eq!(since(), [2, 2, 2, 2, 2, 2, 2, 2, 2, 1]);
        });
    }

    #[test]
    fn the_one_at_the_end_stays_when_another_is_chosen_from_a_page() {
        nine(|main, cx| {
            let (first, last) = row(main, cx).map(|r| (r.places[0][0], r.menu[0])).unwrap();
            main.update(cx, |m, cx| m.set_place(Place::repo(last), cx));
            main.update(cx, |m, _| m.history.history_view = true);
            main.update(cx, |m, cx| m.set_place(Place::repo(first), cx));
            settle(cx);
            assert_eq!(row(main, cx).unwrap().visitor, Some(last));
        });
    }
}
