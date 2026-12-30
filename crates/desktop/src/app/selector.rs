//! Which repositories the list reads: the button in the strip, its menu, and what a pick does. Over a page the
//! button is two: the name goes to the list of that repository, and the caret opens the menu.

pub(super) use super::place::{ConnectionScope, Place};
use super::{Main, OrGone, menu::MenuFor, top::More};
use crate::menu::{Item, Menu};
use crate::off::Off;
use crate::pictures::still;
use crate::typo::{Role, Size, Typeset};
use crate::{
    icon::{self, Icon},
    settings::Section,
    theme::Theme,
    ui::{Tip, Tips, button, meta, spinner_small},
};
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Div, ElementId, FontWeight, MouseButton, ObjectFit, SharedString,
    Stateful, Window, div, px,
};
use murdock_core::{
    config::{Config, RepoRef},
    forge::directory::RepoSummary,
    session::Session,
    trace::timed,
};
use murdock_kit::order::{self, Along, Picks};
use std::{collections::HashSet, sync::Arc};

pub(crate) const ITEM_H: f32 = 28.;
const LOGO: f32 = icon::SIZE;
/// The caret of the picker over a page, a button of its own.
const CARET_W: f32 = 22.;
const MENU_W: f32 = 424.;
const END_MENU_W: f32 = 264.;

#[derive(Clone)]
pub(super) struct Repository {
    pub(super) repo: RepoRef,
    pub(super) session: Option<usize>,
    pub(super) directory: Option<(String, RepoSummary)>,
}

impl crate::app::Repos {
    pub(super) fn connection_id(&self, ix: usize) -> Option<String> {
        self[ix].session.account()
    }

    pub(in crate::app) fn in_scope(&self, ix: usize, scope: Option<&ConnectionScope>) -> bool {
        let s = &self[ix].session;
        match scope {
            None => true,
            Some(ConnectionScope::Local) => s.repo.is_local(),
            Some(ConnectionScope::Connection(id)) => self.connection_id(ix).as_ref() == Some(id),
        }
    }
}

/// Where the window was as the menu of the repositories was drawn last while it was up: its rows are marked by it.
pub(super) struct Stands {
    pub(super) place: Place,
    front: Option<usize>,
    scope: Option<ConnectionScope>,
}

impl Main {
    pub(super) fn visible_repos(&self) -> Vec<usize> {
        (0..self.repos.len())
            .filter(|&ix| self.repos.in_scope(ix, self.nav.connection_scope.as_ref()))
            .collect()
    }

    pub(super) fn repositories(&self) -> Vec<Repository> {
        self.repositories_in(self.nav.connection_scope.as_ref())
    }

    pub(super) fn repositories_in(&self, scope: Option<&ConnectionScope>) -> Vec<Repository> {
        let mut entries: Vec<_> = (0..self.repos.len())
            .filter(|&ix| self.repos.in_scope(ix, scope))
            .map(|ix| self.opened(ix))
            .collect();
        for group in &self.catalog.directory {
            if !match scope {
                None => true,
                Some(ConnectionScope::Connection(id)) => group.connection == *id,
                Some(ConnectionScope::Local) => true,
            } {
                continue;
            }
            for summary in &group.repos {
                if scope == Some(&ConnectionScope::Local) && !summary.repo.is_local() {
                    continue;
                }
                if entries.iter().any(|r| r.repo.same(&summary.repo)) {
                    continue;
                }
                entries.push(Repository {
                    repo: summary.repo.clone(),
                    session: None,
                    directory: Some((group.connection.clone(), summary.clone())),
                });
            }
        }
        entries.sort_by_key(|r| (r.repo.repo.to_ascii_lowercase(), r.repo.workspace.to_ascii_lowercase()));
        entries
    }

    fn opened(&self, ix: usize) -> Repository {
        Repository { repo: self.repos[ix].session.repo.clone(), session: Some(ix), directory: None }
    }

    /// The repository of the open page, which History stands over as well.
    fn front_repo(&self) -> Option<usize> {
        self.active.and_then(|ix| self.tabs.get(ix)).map(|tab| tab.key.repo())
    }

    /// The place the picker names: the open page's repository where it stands over a page, else the list's.
    fn stands_now(&self) -> Stands {
        let (place, front) = (self.place_shown(), self.front_repo());
        Stands { place, front, scope: self.nav.connection_scope.clone() }
    }

    pub(super) fn place_shown(&self) -> Place {
        match self.front_repo() {
            Some(ix) => Place::repo(ix),
            None => self.nav.place.clone(),
        }
    }

    /// Which of `repos` each connection has, in the order of the connections and then in their own. Those of no
    /// connection that is listed come last, under no name.
    pub(super) fn grouped(&self, repos: Vec<usize>) -> Vec<(Option<ConnectionScope>, Vec<usize>)> {
        let mut groups: Vec<(Option<ConnectionScope>, Vec<usize>)> = self
            .nav
            .connections
            .iter()
            .map(|c| (Some(ConnectionScope::Connection(c.id())), vec![]))
            .collect();
        groups.extend([(Some(ConnectionScope::Local), vec![]), (None, vec![])]);
        let last = groups.len() - 1;
        for ix in repos {
            let at = match self.repos.connection_id(ix).map(ConnectionScope::Connection) {
                Some(id) => groups.iter().position(|(g, _)| g.as_ref() == Some(&id)).unwrap_or(last),
                None => last - 1,
            };
            groups[at].1.push(ix);
        }
        for (_, repos) in &mut groups {
            repos.sort_by_cached_key(|&ix| self.home.order.rank(&self.repos[ix].session.repo));
        }
        groups
    }

    pub(super) fn in_order(&self, repos: Vec<usize>) -> Vec<usize> {
        self.grouped(repos).into_iter().flat_map(|(_, repos)| repos).collect()
    }

    pub(super) fn pick_connection(&mut self, scope: Option<ConnectionScope>, cx: &mut Context<Self>) {
        if scope != self.nav.connection_scope {
            self.scope_to(scope, cx);
        }
        self.set_place(Place::ALL, cx);
    }

    pub(super) fn scope_to(&mut self, scope: Option<ConnectionScope>, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "list of the connection: {scope:?}");
        self.nav.connection_scope = scope;
        self.home.list_filter.alone = None;
        self.keep_place();
        self.home.scroll.set_offset(gpui::Point::default());
        self.who.me = None;
        self.who.identity_asked = None;
        self.rerank(cx);
        self.ask_identity(cx);
    }

    pub(super) fn ask_identity(&mut self, cx: &mut Context<Self>) {
        self.ask_pictures(cx);
        if self.who.identity_asked.is_some() {
            return;
        }
        let first = self.home.top.first().copied().or_else(|| self.visible_repos().first().copied());
        let Some(session) = first.map(|ix| self.repos[ix].session.clone()) else {
            return;
        };
        self.who.identity_asked = Some(session.clone());
        let asked = session.clone();
        cx.spawn(async move |this, cx| {
            let (me, logo) = cx
                .background_executor()
                .off(move || {
                    let me = timed("whoami", || session.forge.me());
                    let logo = timed("workspace picture", || session.forge.workspace_picture());
                    murdock_core::forge::avatar::fetch(
                        me.as_ref().and_then(|p| p.avatar.clone()).into_iter().chain(logo.clone()),
                    );
                    (me, logo.map(|url| (session.repo.workspace.clone(), url)))
                })
                .await;
            this.update(cx, |this, cx| {
                this.who.is_me(&asked, me);
                if let Some((ws, url)) = logo {
                    this.who.logos.insert(ws.to_ascii_lowercase(), url);
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    pub(super) fn ask_pictures(&mut self, cx: &mut Context<Self>) {
        self.ask_pictures_of(self.home.top.clone(), cx);
    }

    pub(super) fn ask_pictures_of(&mut self, repos: Vec<usize>, cx: &mut Context<Self>) {
        for ix in repos {
            let session = self.repos[ix].session.clone();
            let key = session.repo.full_name().to_ascii_lowercase();
            if !self.who.pictures_asked.insert(key.clone()) {
                continue;
            }
            cx.spawn(async move |this, cx| {
                let picture = cx
                    .background_executor()
                    .off(move || {
                        let own = session.git.as_ref().and_then(|git| {
                            timed("repository favicon", || murdock_core::favicon::find(git.root()))
                        });
                        own.or_else(|| {
                            let url = timed("repository picture", || session.forge.repository_picture())?;
                            murdock_core::forge::avatar::fetch([url.clone()]);
                            murdock_core::forge::avatar::cached(&url)
                        })
                    })
                    .await;
                this.update(cx, |this, cx| {
                    if let Some(path) = picture {
                        this.who.repo_logos.insert(key, Arc::from(path));
                        crate::frames::notify(cx);
                    }
                })
                .or_gone();
            })
            .detach();
        }
    }

    pub(super) fn set_favourite(&mut self, repo: RepoRef, starred: bool, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", repo = %repo.full_name(), starred, "repository favourite");
        murdock_core::config::star(&mut self.home.favourites, &repo, starred);
        self.rerank(cx);
        let of = repo.clone();
        self.save_list(
            move || Config::write_favourite(&of, starred),
            cx,
            move |this, wrote, _| match wrote {
                Ok(_) => murdock_core::config::star(&mut this.prefs.ui.favourites, &repo, starred),
                Err(e) => this.fail(format!("saving repository favourite failed: {e:#}")),
            },
        );
    }

    fn repository_row(
        &self,
        t: &Theme,
        entry: &Repository,
        top: bool,
        stands: &Stands,
        pointed: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let repo = entry.repo.clone();
        let count = entry.session.filter(|_| top).and_then(|ix| self.home.counts.get(ix).copied());
        let picture: Option<Arc<std::path::Path>> =
            top.then(|| self.who.repo_logos.get(&repo.full_name().to_ascii_lowercase()).cloned()).flatten();
        let context = self.on_context(cx);
        let context_repo = repo.clone();
        let key = format!("pick-repo-{}", key_of(&repo));
        let lit = match entry.session {
            Some(ix) if stands.place.has(ix) => Lit::On,
            Some(ix) if stands.front == Some(ix) => Lit::Near,
            _ => Lit::Off,
        };
        let workspace = (!top).then(|| {
            div()
                .flex_shrink_0()
                .max_w(px(90.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .typeset(t, Role::Meta)
                .child(repo.workspace_label().to_string())
        });
        let mark = crate::ui::repo_mark(&repo.repo, picture.as_ref(), icon::SIZE);
        let row = side_row(t, SharedString::from(key), Some(mark), repo.repo.clone(), count, lit, pointed);
        let row = match self.boxed(entry) {
            Some(ix) => row.children(workspace).child(self.box_of(t, ix, cx)),
            None => row.child(crate::menu::tick(t, lit == Lit::On)).children(workspace),
        };
        row.tip(repo.full_name()).on_mouse_down(MouseButton::Right, move |ev, window, cx| {
            cx.stop_propagation();
            context(&(MenuFor::Repo(context_repo.clone()), ev.position), window, cx);
        })
    }

    /// The one a box in the menu adds or takes out: any that is open, while the list it changes is in sight.
    fn boxed(&self, entry: &Repository) -> Option<usize> {
        entry.session.filter(|_| self.at_home())
    }

    /// As high as its row and wider than it is drawn, so a press near it is not one on the name.
    fn box_of(&self, t: &Theme, ix: usize, cx: &mut Context<Self>) -> crate::ui::Control {
        let repo = &self.repos[ix].session.repo;
        let id = format!("tick-{}", key_of(repo));
        let seen = id.clone();
        let hit = div().id(SharedString::from(id)).debug_selector(move || seen);
        let hit = hit.flex().flex_none().items_center().justify_center().h_full();
        // grid: the box stands where the other rows have their tick.
        let hit = hit.w(px(icon::SIZE + 16.)).mx(px(-8.));
        crate::ui::tick_box(t, hit, self.nav.place.has(ix), repo.full_name())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.tick(ix, cx)))
    }

    /// Home, to the list of the place that the strip names. It is as it was left where that is the one it shows.
    fn go_to_list(&mut self, cx: &mut Context<Self>) {
        match self.place_shown() {
            place if place == self.nav.place => self.switch_tab(None, cx),
            place => self.set_place(place, cx),
        }
    }

    /// Which they are, where the picker only says how many: a line each, as far as a tooltip goes.
    fn names_of(&self, place: &Place) -> Vec<String> {
        const MOST: usize = 12;
        if place.chosen().len() < 2 {
            return Vec::new();
        }
        let names = self.in_order(place.chosen().to_vec()).into_iter().map(|ix| self.repos.repo_label(ix));
        let mut names: Vec<String> = names.collect();
        let more = names.len().saturating_sub(MOST);
        names.truncate(MOST);
        names.extend((more > 0).then(|| format!("and {more} more")));
        names
    }

    /// No wider than `most`.
    pub(super) fn place_picker(&self, t: &Theme, most: f32, cx: &mut Context<Self>) -> AnyElement {
        let ink = t.text_muted;
        let place = self.place_shown();
        let mark = match (place.chosen(), &self.nav.connection_scope) {
            ([ix], _) => {
                let repo = self.repos.get(*ix).map(|r| &r.session.repo);
                let picture = repo.and_then(|r| self.who.repo_logos.get(&r.full_name().to_ascii_lowercase()));
                Some(crate::ui::repo_mark(repo.map_or("", |r| r.repo.as_str()), picture, icon::SIZE))
            }
            ([], Some(ConnectionScope::Connection(id))) => {
                Some(logo(t, id, self.who.connection_picture(id).as_ref()))
            }
            ([], Some(ConnectionScope::Local)) => Some(icon::draw(Icon::Folder, ink).into_any_element()),
            _ => None,
        };
        let label = self.name_of(&place).unwrap_or_else(|| "All repositories".to_string());
        let expired = !self.notices.shown_expired().is_empty();
        let wanting = !expired
            && murdock_core::forge::access::wanting().iter().any(|id| match &self.nav.connection_scope {
                Some(ConnectionScope::Connection(c)) => c == id,
                Some(ConnectionScope::Local) => false,
                None => self.nav.connections.iter().any(|c| &c.id() == id),
            });
        let offline = self.notices.is_offline();
        let read = self.home.list_read_at.as_ref().filter(|_| self.at_home()).map(|at| {
            let again =
                super::shortcut("refresh").map(|k| format!(" · {} reads it again", crate::keys::pretty(&k)));
            format!("Read {}{}", crate::when::ago(at), again.unwrap_or_default())
        });
        let name = gpui::SharedString::from(label.clone());
        let home = self.at_home();
        let up = self.home.more.is_up() && !self.home.end_open();
        let part = |id: &'static str, says: SharedString| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(gpui::Role::Button)
                .aria_label(says)
                .flex()
                .items_center()
                .h(px(crate::theme::STRIP_ITEM_H))
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(crate::ui::column_hover(t)))
        };
        let opens = cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_picker(window, cx));
        let names = part("place-picker", name.clone())
            .gap_2()
            .flex_shrink(1.)
            // Its picture, and at home its caret: the name gives way first.
            .min_w(px(LOGO + 12. + if home { icon::SIZE_SM + 16. } else { 0. }))
            .overflow_hidden()
            .px_1p5()
            .children(mark)
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(t.text)
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .when(expired, |d| d.child(crate::ui::dot(t.warning)))
            .when(wanting, |d| d.child(crate::ui::hollow(t.warning)))
            .when(offline, |d| d.child(crate::ui::meta(t, "Offline").flex_none()));
        let away = "Offline: the host can't be reached, so the list is the last read. It reads again when the host answers";
        if home {
            let says = if offline { away } else { "Choose which repositories the list reads" };
            let names_of = self.names_of(&place);
            let names = names
                .max_w(px(most))
                .when(up, |d| d.bg(t.ghost_selected))
                .child(icon::draw(Icon::Switch, t.text_muted).size(px(icon::SIZE_SM)))
                .tip(Tip::of(says).rows(names_of.into_iter().chain(read)));
            let button = crate::ui::control(t, names).stands(&self.home.picker).raises(0., t.text);
            return button.named(gpui::Role::Button, Some(name)).on_click(opens).into_any_element();
        }
        let says = match (offline, place.one()) {
            (true, _) => away.to_string(),
            (false, None) => "Open the list".to_string(),
            (false, Some(_)) => format!("Open the list of {name}"),
        };
        let names = crate::ui::control(t, names.tip(says)).named(gpui::Role::Button, Some(name));
        let names = names.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.go_to_list(cx)));
        let says = "Choose another repository";
        let caret = part("place-menu", says.into())
            .flex_none()
            .justify_center()
            .w(px(CARET_W))
            .when(up, |d| d.bg(t.ghost_selected))
            .child(icon::draw(Icon::Unfolded, t.text_muted).size(px(icon::SIZE_SM)))
            .tip(says);
        let caret = crate::ui::control(t, caret).stands(&self.home.picker).raises(0., t.text);
        let caret = caret.named(gpui::Role::Button, Some(says.into())).on_click(opens);
        let both = div().flex().items_center().max_w(px(most)).gap(px(1.)); // grid: one button, in two.
        // Its name is cut before what stands beside it gives way.
        let both = both.flex_shrink(1000.);
        if self.path().is_some() {
            return both.min_w(px(LOGO + 12.)).child(names).into_any_element();
        }
        let both = both.min_w(px(LOGO + 12. + 1. + CARET_W));
        both.child(names).child(caret).into_any_element()
    }

    /// What the menu lists, whatever is chosen: each connection's, and those of none.
    fn picker_groups(&self) -> Vec<(Option<ConnectionScope>, Vec<Repository>)> {
        let mut listed = self.listed();
        // The open page's own, also when it is none of the list's.
        listed.extend(self.front_repo().filter(|ix| !listed.contains(ix)));
        let mut groups = self.grouped(listed);
        groups.retain(|(scope, repos)| match scope {
            Some(ConnectionScope::Connection(_)) => true,
            Some(local) => !repos.is_empty() || self.nav.connection_scope.as_ref() == Some(local),
            None => !repos.is_empty(),
        });
        let opened = |repos: Vec<usize>| repos.into_iter().map(|ix| self.opened(ix)).collect();
        groups.into_iter().map(|(scope, repos)| (scope, opened(repos))).collect()
    }

    fn expired_line(
        &self,
        t: &Theme,
        i: usize,
        e: murdock_core::forge::expiry::Expired,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (says, fix, id, said) = (e.says(), e.fix(), e.connection, e.said);
        div()
            .id(("token-expired", i))
            .flex()
            .items_center()
            .gap_2()
            .h(px(ITEM_H))
            .flex_shrink_0()
            .px_1p5()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(crate::ui::column_hover(t)))
            .child(crate::ui::dot(t.warning))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(t.text_muted)
                    .child(says),
            )
            .child(div().flex_none().text_color(t.warning).child(fix))
            .child({
                let id = id.clone();
                button(("token-expired-hide", i), "")
                    .icon(Icon::Close)
                    .small()
                    .tooltip("Hide this until the token changes; it stays unasked until then")
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.notices.hid_expired.insert(id.clone());
                        crate::frames::notify(cx);
                    }))
            })
            .tip(format!("The host refused it: {said}"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.shut_picker(cx);
                this.update_token(id.clone(), window, cx)
            }))
    }

    pub(super) fn picker_picks(&self, more: &More, cx: &gpui::App) -> Vec<Pick> {
        let mut picks = Vec::new();
        let one = |entry, indent, group| Pick::Repo { entry: Box::new(entry), top: true, indent, group };
        if !more.query.trim().is_empty() {
            for entry in self.picker_matches(more).into_iter().take(super::top::MORE_SHOWN) {
                let top = entry.session.is_some() && more.lists(&entry.repo);
                picks.push(Pick::Repo { entry: Box::new(entry), top, indent: false, group: 0 });
            }
        } else if more.end {
            let behind = self.repo_row(cx).map(|row| row.menu).unwrap_or_default();
            picks.extend(behind.into_iter().map(|ix| one(self.opened(ix), false, 0)));
        } else {
            picks.push(Pick::All);
            let groups = self.picker_groups();
            let headed = groups.len() > 1;
            for (g, (scope, entries)) in groups.into_iter().enumerate() {
                let head = scope.filter(|_| headed).map(|scope| Pick::Connection(g, scope));
                let indent = head.is_some();
                picks.extend(head);
                picks.extend(entries.into_iter().map(|entry| one(entry, indent, g)));
            }
        }
        if !more.end {
            picks.push(Pick::Add);
        }
        picks
    }

    /// Cmd or Ctrl was held: what has a box is ticked and the menu stays. Anything else is taken as it is.
    pub(super) fn tick_pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        match &pick {
            Pick::Repo { entry, .. } if let Some(ix) = self.boxed(entry) => self.tick(ix, cx),
            _ => self.take_pick(pick, window, cx),
        }
    }

    pub(super) fn take_pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        match pick {
            Pick::All => {
                self.shut_picker(cx);
                self.pick_connection(None, cx)
            }
            Pick::Connection(_, scope) => {
                self.shut_picker(cx);
                self.pick_connection(Some(scope), cx)
            }
            Pick::Repo { entry, top: true, .. } => {
                if let Some(ix) = entry.session {
                    self.shut_picker(cx);
                    self.set_place(Place::repo(ix), cx)
                }
            }
            Pick::Repo { entry, top: false, .. } => self.pick_more(entry.session, entry.directory, cx),
            Pick::Add => {
                self.shut_picker(cx);
                self.open_settings(None, window, cx);
                self.show_settings(Section::Connection, cx)
            }
        }
    }

    /// `order` puts it in order by dragging, as the one at its place among those that can be.
    fn picker_row(
        &self,
        t: &Theme,
        menu: &Menu,
        (n, pick): (usize, &Pick),
        stands: &Stands,
        order: Option<(&order::List, usize)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pointed = menu.lit() == Some(n);
        let row = match pick {
            Pick::All => {
                let everything = stands.place == Place::ALL && stands.scope.is_none();
                let total: usize = self.listed().iter().filter_map(|&ix| self.home.counts.get(ix)).sum();
                side_item(
                    t,
                    "place-all",
                    Some(crate::menu::mark(t, Icon::Stacks)),
                    "All repositories",
                    Some(total),
                    Lit::from(everything),
                    pointed,
                )
                .tip("Every connection's top repositories")
            }
            Pick::Connection(g, scope) => self.connection_row(t, *g, scope, stands, pointed, cx),
            Pick::Repo { entry, top, indent, .. } => {
                let row = self.repository_row(t, entry, *top, stands, pointed, cx);
                if *indent {
                    div().id(("picker-indent", n)).pl(px(PICKER_INDENT)).flex().flex_col().child(row)
                } else {
                    row
                }
            }
            Pick::Add => side_item(
                t,
                "picker-add",
                Some(crate::menu::mark(t, Icon::Plus)),
                "Add a connection",
                None,
                Lit::Off,
                pointed,
            ),
        };
        if let (Some((list, at)), Pick::Repo { entry, .. }) = (order, pick) {
            let held = list.held() == Some(at);
            let seen = format!("menu-{}", key_of(&entry.repo));
            let row = menu.stands(n, row).debug_selector(move || seen);
            // raised: in the hand.
            let row = row.when(held, |d| d.rounded_md().bg(t.elevated).shadow_md());
            return list.item(at, key_of(&entry.repo), row).into_any_element();
        }
        menu.item(n, row).into_any_element()
    }

    fn connection_row(
        &self,
        t: &Theme,
        g: usize,
        scope: &ConnectionScope,
        stands: &Stands,
        pointed: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let lit = stands.place == Place::ALL && stands.scope.as_ref() == Some(scope);
        let (name, mark) = match scope {
            ConnectionScope::Connection(id) => {
                (id.clone(), logo(t, id, self.who.connection_picture(id).as_ref()))
            }
            ConnectionScope::Local => {
                ("Local".to_string(), icon::draw(Icon::Folder, t.text_muted).into_any_element())
            }
        };
        let in_flight: usize = self
            .picker_groups()
            .into_iter()
            .filter(|(s, _)| s.as_ref() == Some(scope))
            .flat_map(|(_, rows)| rows)
            .filter_map(|r| r.session.and_then(|ix| self.home.counts.get(ix)))
            .sum();
        let wanting = match scope {
            ConnectionScope::Connection(id) => {
                murdock_core::forge::access::wanting_said(id).map(|said| (id.clone(), said))
            }
            ConnectionScope::Local => None,
        };
        side_item(t, ("picker-connection", g), Some(mark), name, Some(in_flight), Lit::from(lit), pointed)
            .children(wanting.map(|(id, said)| {
                crate::ui::hollow(t.warning)
                    .id(("picker-connection-wants", g))
                    .cursor_pointer()
                    .tip(said)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let conn = this.nav.connections.iter().find(|c| c.id() == id).cloned();
                        this.shut_picker(cx);
                        this.open_settings(None, window, cx);
                        this.edit_connection(conn, cx);
                    }))
            }))
            .tip("Read this connection's repositories alone")
    }

    /// The menu's repositories, each put in order inside its connection.
    fn menu_order(&self, menu: &Menu, listed: &[Pick], cx: &mut Context<Self>) -> order::List {
        let repos = listed.iter().filter(|p| p.group().is_some());
        let picks: Vec<Pick> = repos.cloned().collect();
        let repo = |p: &Pick| match p {
            Pick::Repo { entry, .. } => Some(entry.repo.clone()),
            _ => None,
        };
        let groups = picks.chunk_by(|a, b| a.group() == b.group());
        let refs: Vec<Vec<RepoRef>> = groups.map(|g| g.iter().filter_map(repo).collect()).collect();
        self.order_of("menu-order", Along::Down, refs, cx).scrolls(&menu.scroll()).picks(
            Picks::OnClick,
            move_to(cx, move |this, pick: order::Pick, window, cx| {
                let taken = picks[pick.ix].clone();
                match pick.held.secondary(cx) {
                    true => this.tick_pick(taken, window, cx),
                    false => this.take_pick(taken, window, cx),
                }
            }),
        )
    }

    /// Repositories that a drag puts in order, each inside its group.
    pub(super) fn order_of(
        &self,
        id: &'static str,
        along: Along,
        groups: Vec<Vec<RepoRef>>,
        cx: &mut Context<Self>,
    ) -> order::List {
        let lens: Vec<usize> = groups.iter().map(Vec::len).collect();
        order::List::new(
            id,
            along,
            lens,
            move_to(cx, move |this, mut mv: order::Move, _, cx| {
                for group in &groups {
                    if mv.from < group.len() {
                        return this.put_in_order(group, mv, cx);
                    }
                    (mv.from, mv.to) = (mv.from - group.len(), mv.to - group.len());
                }
            }),
        )
    }

    /// The repositories known here that the menu does not list until they are searched for.
    pub(super) fn unlisted(&self, listed: &[Pick]) -> usize {
        let here: HashSet<usize> = listed.iter().filter_map(Pick::session).collect();
        let opened = |r: &RepoRef| self.repos.iter().any(|open| open.session.repo.same(r));
        // Two connections may both reach one.
        let mut held = HashSet::new();
        let of_host =
            self.catalog.directory.iter().flat_map(|group| &group.repos).filter(|r| !opened(&r.repo));
        let of_host = of_host.filter(|r| held.insert(r.repo.full_name().to_lowercase()));
        of_host.count() + self.repos.len() - here.len()
    }

    pub(super) fn picker_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, more) = self.home.more.drawn(cx)?;
        let stands = self.home.more_stands.shows(menu.is_up(), || Some(self.stands_now()))?;
        let searching = !more.query.trim().is_empty();
        let mut rows = crate::menu::rows(menu).max_h(px(PICKER_H));
        for (i, e) in self.notices.shown_expired().into_iter().enumerate() {
            rows = rows.child(self.expired_line(t, i, e, cx));
        }
        let picks = self.picker_picks(more, cx);
        menu.lists(picks.iter().map(Pick::item).collect());
        let (listed, foot) = picks.split_at(picks.len() - usize::from(!more.end));
        let order = (!searching && !more.end).then(|| self.menu_order(menu, listed, cx));
        let mut at = 0;
        let mut under: Option<(usize, Div)> = None;
        for (n, pick) in listed.iter().enumerate() {
            let repo = pick.group().is_some();
            let order = order.as_ref().filter(|_| repo).map(|o| (o, at));
            let el = self.picker_row(t, menu, (n, pick), &stands, order, cx);
            at += usize::from(repo);
            // Those of one connection stand in one column, which is what a drag keeps to.
            let one = || div().flex().flex_col().gap(px(crate::menu::GAP));
            under = match (pick.group(), under.take()) {
                (Some(group), Some((of, column))) if of == group => Some((group, column.child(el))),
                (group, before) => {
                    rows = rows.children(before.map(|(_, column)| column));
                    match group {
                        Some(group) => Some((group, one().child(el))),
                        None => {
                            rows = rows.child(el);
                            None
                        }
                    }
                }
            };
        }
        rows = rows.children(under.map(|(_, column)| column));
        let foot = foot.first().map(|pick| {
            div().flex_none().pt_2().child(self.picker_row(t, menu, (listed.len(), pick), &stands, None, cx))
        });
        if searching {
            let found = self.picker_matches(more).len();
            if found == 0 && !self.catalog.directory_loading && self.catalog.directory_error.is_none() {
                rows = rows.child(div().px_1p5().py_2().child(meta(t, "No repository matches")));
            }
            let hidden = found.saturating_sub(super::top::MORE_SHOWN);
            rows = rows.children(crate::menu::more(t, hidden, "narrow"));
            if self.catalog.directory_loading {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_1p5()
                        .py_2()
                        .child(spinner_small(t.text_muted))
                        .child(meta(t, "Loading repositories")),
                );
            }
            if let Some(error) = &self.catalog.directory_error {
                rows = rows.child(
                    button("retry-repositories", "Retry loading repositories")
                        .small()
                        .tooltip(error.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.load_directory(cx))),
                );
            }
        }
        let unlisted = if searching || more.end { 0 } else { self.unlisted(listed) };
        let body = crate::menu::body(t)
            .w(px(if more.end { END_MENU_W } else { MENU_W }))
            .child(crate::menu::search(t, more.input.clone()))
            .child(rows)
            .children(crate::menu::more(t, unlisted, "find").map(|says| says.flex_none()))
            .children(foot);
        Some(crate::menu::hung(t, menu, body))
    }
}

#[derive(Clone)]
pub(super) enum Pick {
    All,
    Connection(usize, ConnectionScope),
    /// `group`: which of `picker_groups` it is of, inside which a drag moves it.
    Repo {
        entry: Box<Repository>,
        top: bool,
        indent: bool,
        group: usize,
    },
    Add,
}

impl Pick {
    fn group(&self) -> Option<usize> {
        match self {
            Pick::Repo { group, .. } => Some(*group),
            _ => None,
        }
    }

    pub(super) fn session(&self) -> Option<usize> {
        match self {
            Pick::Repo { entry, .. } => entry.session,
            _ => None,
        }
    }

    /// Its name is its own, so the light stays on it wherever it stands.
    pub(super) fn item(&self) -> Item {
        Item::new(match self {
            Pick::All => "All repositories".into(),
            Pick::Connection(_, scope) => format!("{scope:?}"),
            Pick::Repo { entry, .. } => format!("{:?} {}", entry.repo.provider, entry.repo.full_name()),
            Pick::Add => "Add a connection".into(),
        })
    }

    pub(super) fn is_current(&self, main: &Main) -> bool {
        match self {
            Pick::All => main.place_shown() == Place::ALL && main.nav.connection_scope.is_none(),
            Pick::Connection(_, scope) => {
                main.place_shown() == Place::ALL && main.nav.connection_scope.as_ref() == Some(scope)
            }
            Pick::Repo { entry, .. } => entry.session.is_some_and(|ix| main.place_shown().has(ix)),
            Pick::Add => false,
        }
    }
}

pub(super) fn key_of(repo: &RepoRef) -> SharedString {
    format!("{:?}-{}-{}", repo.provider, repo.workspace, repo.repo).into()
}

/// What `does` does, for one who hears of it without the app at hand.
pub(crate) fn move_to<E: 'static>(
    cx: &Context<Main>,
    does: impl Fn(&mut Main, E, &mut Window, &mut Context<Main>) + 'static,
) -> impl Fn(E, &mut Window, &mut gpui::App) + 'static {
    let me = cx.entity();
    move |ev, window, cx| me.update(cx, |this, cx| does(this, ev, window, cx))
}

const PICKER_H: f32 = 420.;
const PICKER_INDENT: f32 = 14.;

pub(super) fn logo(t: &Theme, name: &str, picture: Option<&Arc<std::path::Path>>) -> AnyElement {
    let initial = name.chars().find(|c| c.is_alphanumeric()).unwrap_or('?').to_uppercase().to_string();
    let placeholder = move |t: &Theme| {
        div()
            .w(px(LOGO))
            .h(px(LOGO))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .bg(t.element_hover)
            .type_size(Size::Meta)
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text_muted)
            .child(initial.clone())
    };
    let Some(path) = picture else { return placeholder(t).into_any_element() };
    let theme = *t;
    still(path.clone())
        .w(px(LOGO))
        .h(px(LOGO))
        .flex_shrink_0()
        .rounded_md()
        .opacity(0.7)
        .object_fit(ObjectFit::Cover)
        .with_fallback(move || placeholder(&theme).into_any_element())
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Lit {
    Off,
    Near,
    On,
}

impl From<bool> for Lit {
    fn from(on: bool) -> Lit {
        if on { Lit::On } else { Lit::Off }
    }
}

pub(super) fn side_item(
    t: &Theme,
    id: impl Into<ElementId>,
    mark: Option<AnyElement>,
    label: impl Into<SharedString>,
    count: Option<usize>,
    lit: Lit,
    pointed: bool,
) -> Stateful<Div> {
    side_row(t, id, mark, label, count, lit, pointed).child(crate::menu::tick(t, lit == Lit::On))
}

/// The same up to what stands at its end.
fn side_row(
    t: &Theme,
    id: impl Into<ElementId>,
    mark: Option<AnyElement>,
    label: impl Into<SharedString>,
    count: Option<usize>,
    lit: Lit,
    pointed: bool,
) -> Stateful<Div> {
    crate::menu::row(t, id, mark, label, pointed)
        .border_1()
        .border_color(if lit == Lit::Near {
            // tone: a step under the selected fill.
            t.ghost_selected.opacity(0.7)
        } else {
            gpui::transparent_black()
        })
        .children(count.filter(|&n| n > 0).map(|n| div().typeset(t, Role::Meta).child(n.to_string())))
}

impl super::state::Who {
    /// Who the host of `asked` says the person is.
    fn is_me(&mut self, asked: &Arc<Session>, me: Option<murdock_core::forge::Person>) {
        if self.identity_asked.as_ref().is_some_and(|now| Arc::ptr_eq(now, asked)) {
            self.me = me;
        }
    }

    pub(super) fn connection_picture(&self, id: &str) -> Option<Arc<std::path::Path>> {
        self.logos
            .get(&id.to_ascii_lowercase())
            .and_then(|url| murdock_core::forge::avatar::cached(url))
            .map(Arc::from)
    }
}

impl super::state::Home {
    pub(super) fn end_open(&self) -> bool {
        self.more.get().is_some_and(|more| more.end)
    }

    pub(super) fn is_favourite(&self, repo: &RepoRef) -> bool {
        self.favourites.iter().any(|r| r.same(repo))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn an_answer_of_the_connection_before_does_not_say_who_i_am(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, _, dir) = crate::app::ops::asked_merge_wiring::window(cx);
        main.update(cx, |m, _| {
            let now = m.repos[0].session.clone();
            let git = murdock_core::git::Git::open(dir.path()).unwrap();
            let before = Arc::new(Session::over(git, now.forge.clone()).unwrap());
            let person = |name: &str| Some(murdock_core::forge::Person { name: name.into(), avatar: None });
            m.who.identity_asked = Some(now.clone());
            m.who.is_me(&now, person("Ada"));
            m.who.is_me(&before, None);
            assert_eq!(m.who.me.as_ref().map(|p| p.name.as_str()), Some("Ada"));
        });
    }
}
