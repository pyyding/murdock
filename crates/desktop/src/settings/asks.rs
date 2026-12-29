//! Whom every new pull request of a repository asks, set here only where the host has no list.

use gpui::{AnyElement, App, Context, Div, SharedString, Stateful, Window, div, prelude::*, px};
use murdock_core::config::{Config, DefaultReviewer, RepoRef};
use murdock_core::forge::{Member, ProviderKind};
use murdock_core::stack::asked::{self, By, ToAsk};

use super::Settings;
use crate::app::{Load, Main, move_to};
use crate::icon::Icon;
use crate::menu::{self, Item, Menu};
use crate::off::Off;
use crate::popup::Place;
use crate::settings::widgets::*;
use crate::theme::Theme;
use crate::ui::*;

const SHOWN: usize = 6;

pub struct Asks {
    repo: RepoRef,
    read: Load<Read>,
}

impl Asks {
    pub(super) fn is_of(&self, repo: &RepoRef) -> bool {
        self.repo.same(repo)
    }
}

struct Read {
    to_ask: ToAsk,
    /// Everyone who can be asked, without the one who asks.
    members: Result<Vec<Member>, String>,
}

impl Settings {
    fn set_here<'a>(&'a self, repo: &RepoRef) -> &'a [DefaultReviewer] {
        self.picker.picked(repo).map_or(&[], |p| &p.default_reviewers)
    }

    pub(super) fn asks_line(&self, repo: &RepoRef, t: &Theme, cx: &mut Context<Main>) -> Option<Control> {
        let names: Vec<&str> = self.set_here(repo).iter().map(|r| r.name.as_str()).collect();
        if names.is_empty() {
            return None;
        }
        let target = repo.clone();
        let id = SharedString::from(format!("asks-{}-{}", repo.workspace, repo.repo));
        let host = repo.provider.map_or("the host", |k| k.label());
        let says =
            format!("Reviewers set here, for where {host} has none: {}", murdock_core::text::and(&names));
        Some(meta_link(t, id, says).on_click(
            cx.listener(move |this, _, window, cx| this.edit_asks(Some(target.clone()), window, cx)),
        ))
    }

    pub(super) fn asks_hover(
        &self,
        repo: &RepoRef,
        group: SharedString,
        cx: &mut Context<Main>,
    ) -> Option<Stateful<Div>> {
        let editing = self.asks.as_ref().is_some_and(|a| a.repo.same(repo));
        if repo.is_local() || editing || !self.set_here(repo).is_empty() {
            return None;
        }
        let target = repo.clone();
        let id = format!("{}-{}", repo.workspace, repo.repo);
        Some(
            div()
                .id(SharedString::from(format!("asks-add-{id}")))
                .flex_none()
                // harmless: opens a form.
                .invisible()
                .group_hover(group, |s| s.visible())
                .child(
                    button(SharedString::from(format!("asks-btn-{id}")), "Default reviewers…")
                        .small()
                        .tooltip("Who a new pull request asks: the host's own list, or one set here where it has none")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.edit_asks(Some(target.clone()), window, cx)
                        })),
                ),
        )
    }

    pub(super) fn asks_form(&self, repo: &RepoRef, t: &Theme, cx: &mut Context<Main>) -> Option<Div> {
        let asks = self.asks.as_ref().filter(|a| a.repo.same(repo))?;
        let host = repo.provider.map_or("the host", |k| k.label());
        let form = div().flex().flex_col().gap_2().px_3().pt_2().pb_3();
        let close = button("asks-close", "Done")
            .small()
            .on_click(cx.listener(|this, _, window, cx| this.edit_asks(None, window, cx)));
        let read = match &asks.read {
            Load::Loading => {
                return Some(form.child(note(t, format!("Asking {host}…"))).child(button_line(close)));
            }
            Load::Failed(e) => {
                return Some(form.child(banner(t, Tone::Danger, e.clone())).child(button_line(close)));
            }
            Load::Ready(read) => read,
        };
        let theirs = match &read.to_ask.by {
            By::Host if read.to_ask.people.is_empty() => {
                Some(format!("{host} has default reviewers here, and you are the only one."))
            }
            By::Host => Some(format!(
                "{host} has default reviewers here, and a new pull request asks them: {}. Change them on {host}.",
                read.to_ask.names()
            )),
            _ => None,
        };
        let set = self.set_here(repo);
        let mut chips = div().flex().flex_wrap().items_center().gap_2();
        for (ix, r) in set.iter().enumerate() {
            let id = r.id.clone();
            chips = chips.child(
                button(SharedString::from(format!("asks-off-{ix}")), r.name.clone())
                    .small()
                    .outlined()
                    .trailing(Icon::Close)
                    .tooltip(format!("Take {} off the list set here", r.name))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_asks(&id, None, cx))),
            );
        }
        if let Some(theirs) = theirs {
            let unused = format!("Set here, and not used while {host} has its own:");
            return Some(
                form.child(note(t, theirs))
                    .when(!set.is_empty(), |d| d.child(note(t, unused)).child(chips))
                    .child(button_line(close)),
            );
        }
        let says = match &read.members {
            Err(e) => Some(format!("The people here could not be read: {e}")),
            Ok(_) if self.asks_input.read(cx).text(cx).trim().is_empty() => None,
            Ok(_) => self.asks_found(cx).is_empty().then(|| "Nobody else matches".to_string()),
        };
        // grid: as high as the field it hangs at, and as far up as the gap under that.
        let at = div().absolute().bottom(px(4.)).h(px(28.)).w_full().child(self.asks_spot.measures());
        let menu = div().relative().h_0().child(at).children(self.asks_menu(t, cx));
        let why = match &read.to_ask.by {
            By::Unread(e) => format!("{host} did not say whom it asks: {e}. Whoever is set here is asked."),
            _ => format!("{host} has no default reviewers here, so whoever is set here is asked."),
        };
        Some(
            form.child(note(t, why))
                .when(!set.is_empty(), |d| d.child(chips))
                .child(field("Ask on every new pull request", &self.asks_input).draw(t).child(menu))
                .children(says.map(|s| note(t, s)))
                .child(button_line(close)),
        )
    }
}

impl Settings {
    /// Those who can be asked and whose name has what is written in it.
    fn asks_found(&self, cx: &App) -> Vec<Member> {
        let Some(Asks { repo, read: Load::Ready(Read { members: Ok(all), .. }) }) = &self.asks else {
            return Vec::new();
        };
        let typed = self.asks_input.read(cx).text(cx).trim().to_string();
        if typed.is_empty() {
            return Vec::new();
        }
        let set = self.set_here(repo);
        let found = Member::find(all, &typed, all.len()).into_iter();
        found.filter(|m| !set.iter().any(|r| r.id == m.id)).take(SHOWN).cloned().collect()
    }

    fn asks_menu(&self, t: &Theme, cx: &App) -> Option<AnyElement> {
        let (menu, found) = self.asks_menu.drawn(cx)?;
        let rows = found.iter().enumerate().map(|(ix, m)| {
            let face = avatar(t, &m.name, 18., face_of(m.avatar.as_deref()).as_ref()).into_any_element();
            let lit = menu.lit() == Some(ix);
            menu.item(ix, menu::row(t, ("asks-choice", ix), Some(face), m.name.clone(), lit))
        });
        Some(menu::hung(t, menu, menu::body(t).child(menu::rows(menu).children(rows))))
    }
}

impl Main {
    /// The people found hang at the field as a menu, for as long as there are any.
    pub(super) fn asks_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::frames::notify(cx);
        let Some(s) = &mut self.settings else { return };
        let found = s.asks_found(cx);
        if found.is_empty() {
            s.asks_menu.shut(cx);
            return;
        }
        let menu = s.asks_menu.menu().cloned();
        let input = s.asks_input.read(cx).focus_handle.clone();
        let menu = menu.unwrap_or_else(|| {
            let picks = move_to(cx, |this: &mut Main, ix: usize, _, cx| {
                let found = this.settings.as_ref().and_then(|s| s.asks_menu.get()?.get(ix).cloned());
                if let Some(who) = found {
                    this.set_asks(&who.id, Some(&who), cx);
                }
            });
            Menu::open(Place::By(s.asks_spot.clone()), window, cx, picks).searched(input)
        });
        menu.wrote(true);
        menu.lists(found.iter().map(|m| Item::new(m.id.clone())).collect());
        s.asks_menu.open(menu, found, cx);
    }

    pub(crate) fn edit_asks(&mut self, repo: Option<RepoRef>, window: &mut Window, cx: &mut Context<Self>) {
        let session = repo.as_ref().and_then(|r| self.session_for(r));
        let Some(s) = &mut self.settings else { return };
        s.asks_input.update(cx, |input, cx| input.set_text("", cx));
        s.asks = None;
        s.asks_menu.shut(cx);
        crate::frames::notify(cx);
        let Some(repo) = repo else { return self.leave_field(window, cx) };
        let Some(session) = session.filter(|s| s.forge.kind() != ProviderKind::Local) else {
            let why = format!("{} has no account yet, so nobody can be asked", repo.full_name());
            s.asks = Some(Asks { repo, read: Load::Failed(why) });
            return;
        };
        window.focus(&s.asks_input.read(cx).focus_handle.clone(), cx);
        s.asks = Some(Asks { repo: repo.clone(), read: Load::Loading });
        cx.spawn(async move |this, cx| {
            let of = repo.clone();
            let read = move || {
                let forge = session.forge.as_ref();
                let me = forge.my_id();
                let members = forge.members().map_err(|e| format!("{e:#}")).map(|mut all| {
                    all.retain(|m| Some(&m.id) != me.as_ref());
                    all
                });
                Read { to_ask: asked::by_default(&of, forge), members }
            };
            let read = cx.background_executor().off(read).await;
            this.update(cx, |this, cx| {
                this.with_settings(|s| {
                    if let Some(a) = s.asks.as_mut().filter(|a| a.repo.same(&repo)) {
                        a.read = Load::Ready(read);
                    }
                });
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn add_first_ask(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.settings else { return };
        if let Some(who) = s.asks_found(cx).into_iter().next() {
            self.set_asks(&who.id, Some(&who), cx);
        }
    }

    fn set_asks(&mut self, id: &str, add: Option<&Member>, cx: &mut Context<Self>) {
        let Some(s) = &mut self.settings else { return };
        let Some(repo) = s.asks.as_ref().map(|a| a.repo.clone()) else { return };
        let Some(p) = s.picker.picked(&repo) else { return };
        let mut now = p.default_reviewers.clone();
        now.retain(|r| r.id != id);
        now.extend(add.map(|m| DefaultReviewer { id: m.id.clone(), name: m.name.clone() }));
        s.asks_input.update(cx, |input, cx| input.set_text("", cx));
        s.asks_menu.shut(cx);
        let shows = |cfg: &mut Config| {
            if let Some(p) = cfg.repos.iter_mut().find(|p| p.repo.same(&repo)) {
                p.default_reviewers = now.clone();
            }
        };
        self.show_ahead(shows, cx);
        let write = move || Config::write_repo_reviewers(&repo, &now);
        self.save_and_reread(write, cx, |this, wrote, cx| match wrote {
            Ok(_) => this.reread_default_reviewers(cx),
            Err(e) => this.fail_with("saving the default reviewers", &e),
        });
    }
}
