use crate::off::Off;
use crate::select;
use gpui::{Context, Div, Entity, SharedString, Subscription, Task, Window, div, prelude::*, px};
use murdock_core::config::{Config, Connection, RepoRef};
use murdock_core::forge::{directory, registry};
use std::sync::Arc;

use crate::app::Main;
use crate::field::{InputEvent, TextField};
use crate::icon::{self, Icon};
use crate::settings::widgets::*;
use crate::theme::{ROW_H, Theme};
use crate::ui::*;

const PAUSE: std::time::Duration = std::time::Duration::from_millis(350);

pub struct RemoteSearch {
    pub input: Entity<TextField>,
    pub asked: Option<String>,
    pub loading: bool,
    found: directory::Found,
    adding: Option<RepoRef>,
    pub error: Option<String>,
    task: Option<Task<()>>,
    _typed: Subscription,
}

pub fn hosts(connections: &[Connection]) -> String {
    let mut kinds: Vec<_> = connections.iter().map(|c| registry::info(c.provider).label).collect();
    kinds.dedup();
    match kinds[..] {
        [one] => one.to_string(),
        _ => "your hosts".to_string(),
    }
}

impl RemoteSearch {
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Main>) -> Self {
        let input = cx.new(|cx| TextField::new(placeholder, cx).single_line());
        let typed = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit => this.search_hosts(cx),
            InputEvent::Changed => {
                if this.remote_search().is_some_and(|s| s.asked.is_some()) {
                    this.ask_hosts(PAUSE, cx);
                }
                crate::frames::notify(cx);
            }
            InputEvent::Cancel => {
                if !this.leave_hosts(cx) {
                    this.leave_field(window, cx);
                    crate::frames::notify(cx);
                }
            }
            InputEvent::Complete(_) => {}
        });
        RemoteSearch {
            input,
            asked: None,
            loading: false,
            found: Default::default(),
            adding: None,
            error: None,
            task: None,
            _typed: typed,
        }
    }

    pub fn query(&self, cx: &gpui::App) -> String {
        self.input.read(cx).text(cx).trim().to_string()
    }

    pub fn results(
        &self,
        t: &Theme,
        hosts: &str,
        listed: impl Fn(&RepoRef) -> bool,
        added: impl Fn(&RepoRef) -> bool,
        wanted: Option<&(RepoRef, u64)>,
        cx: &mut Context<Main>,
    ) -> Option<Div> {
        let asked = self.asked.as_ref()?;
        let mut list = card().heading(match asked.is_empty() {
            true => format!("Last changed on {hosts}"),
            false => format!("On {hosts}"),
        });
        let rows: Vec<_> = self.found.repos.iter().filter(|(_, r)| !listed(&r.repo)).collect();
        for e in self.found.errors.iter().chain(&self.error) {
            list = list.row(
                row(t, SharedString::from(format!("remote-error-{e}")), false).child(note(t, e.clone())),
            );
        }
        if rows.is_empty() && self.loading {
            return Some(list.row(skeleton_list(t, 3, ROW_H, "settings-remote")).draw(t));
        }
        if rows.is_empty() && self.found.errors.is_empty() {
            let says = match (asked.is_empty(), self.found.repos.is_empty()) {
                (_, false) => "All it found are added already".to_string(),
                (true, _) => "No repositories you are a member of".to_string(),
                (false, _) => format!("No repository there is called “{asked}”"),
            };
            list = list.row(row(t, "remote-none", false).child(note(t, says)));
        }
        for (accounts, r) in rows {
            let key = format!("remote-{}-{}", accounts[0], r.repo.full_name());
            let picture: Option<Arc<std::path::Path>> =
                r.avatar.as_deref().and_then(murdock_core::forge::avatar::cached).map(Arc::from);
            let wanted = wanted.filter(|(w, _)| w.same(&r.repo)).map(|(_, id)| *id);
            let end = if self.adding.as_ref().is_some_and(|a| a.same(&r.repo)) {
                div().flex().items_center().gap_2().child(spinner(t.text_muted)).child(meta(t, "Adding"))
            } else if added(&r.repo) {
                div().flex().items_center().gap_1().child(tick(t)).child(meta(t, "Added"))
            } else {
                let opens = wanted.is_some();
                let says = match wanted {
                    Some(id) => format!("Add and open #{id}"),
                    None => "Add".into(),
                };
                // Where several accounts read it, which one is to is for a person to say.
                div().flex().gap_2().children(accounts.iter().map(|account| {
                    let (connection, summary) = (account.clone(), r.clone());
                    let (id, says) = match accounts.len() {
                        1 => (format!("{key}-add"), says.clone()),
                        _ => (format!("{key}-add-{account}"), format!("{says} through {account}")),
                    };
                    button(SharedString::from(id), says)
                        .small()
                        .outlined()
                        .disabled_because(self.adding.is_some().then_some("Another one is being added"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.add_found(connection.clone(), summary.clone(), opens, cx)
                        }))
                }))
            };
            list = list.row(
                row(t, SharedString::from(key), false)
                    .child(repo_mark(&r.repo.repo, picture.as_ref(), icon::SIZE))
                    .child(named(t, &r.repo).flex_1())
                    .child(end.flex_none()),
            );
        }
        if self.found.more {
            list = list
                .row(row(t, "remote-more", false).child(note(t, "There are more. Type more of the name")));
        }
        Some(list.draw(t))
    }

    pub fn press(&self, hosts: &str, cx: &mut Context<Main>) -> Button {
        button("search-hosts", format!("Search {hosts}"))
            .outlined()
            .icon(Icon::Search)
            .kbd("enter")
            .pressed(self.loading)
            .on_click(cx.listener(|this, _, _, cx| this.search_hosts(cx)))
    }
}

pub fn named(t: &Theme, repo: &RepoRef) -> Div {
    let whole = if repo.is_local() { repo.repo.clone() } else { repo.full_name() };
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(
            div()
                .id(SharedString::from(format!("repo-name-{whole}")))
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(t.text)
                .tip(whole)
                .child(select::read(repo.repo.clone()).pressed()),
        )
        .child(
            div()
                .flex_none()
                // scale: a workspace beside a repository's name
                .max_w(px(160.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(match repo.is_local() {
                    true => meta(t, "this computer"),
                    false => meta(t, select::read(repo.workspace.clone()).pressed().beside()),
                }),
        )
}

impl Main {
    fn remote_search(&mut self) -> Option<&mut RemoteSearch> {
        self.settings.as_mut().map(|s| &mut s.remote)
    }

    pub(crate) fn search_hosts(&mut self, cx: &mut Context<Self>) {
        let Ok(cfg) = Config::load() else { return };
        if !cfg.connections().is_empty() {
            self.ask_hosts(std::time::Duration::ZERO, cx);
        }
    }

    fn ask_hosts(&mut self, pause: std::time::Duration, cx: &mut Context<Self>) {
        let Some(search) = self.remote_search() else { return };
        let query = search.query(cx);
        search.loading = true;
        search.error = None;
        search.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let asked = query.clone();
            let found = cx
                .background_executor()
                .off(move || { Config::load().map(|cfg| directory::search(&cfg, &asked)) })
                .await;
            this.update(cx, |this, cx| {
                let Some(search) = this.remote_search() else { return };
                search.loading = false;
                match found {
                    Ok(found) => {
                        tracing::info!(target: "murdock::ui", repositories = found.repos.len(), errors = found.errors.len(), "hosts searched");
                        search.found = found;
                        search.asked = Some(query);
                    }
                    Err(e) => search.error = Some(format!("{e:#}")),
                }
                crate::frames::notify(cx);
            })
            .ok();
        }));
        let Some(search) = self.remote_search() else { return };
        if search.asked.is_none() {
            search.asked = Some(String::new());
        }
        crate::frames::notify(cx);
    }

    fn leave_hosts(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(search) = self.remote_search() else { return false };
        if search.query(cx).is_empty() && search.asked.is_none() {
            return false;
        }
        let input = search.input.clone();
        (search.asked, search.task, search.loading, search.error) = (None, None, false, None);
        search.found = Default::default();
        input.update(cx, |f, cx| f.set_text("", cx));
        crate::frames::notify(cx);
        true
    }

    fn add_found(
        &mut self,
        connection: String,
        summary: directory::RepoSummary,
        opens: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(search) = self.remote_search() {
            search.adding = Some(summary.repo.clone());
            search.error = None;
        }
        self.open_directory(connection, summary, !opens, cx);
    }

    pub(crate) fn added_found(&mut self, repo: &RepoRef, failed: Option<String>) {
        let search = self.remote_search();
        if let Some(search) = search.filter(|s| s.adding.as_ref().is_some_and(|a| a.same(repo))) {
            search.adding = None;
            search.error = failed;
        }
        self.with_settings(|s| s.config_changed());
    }
}
