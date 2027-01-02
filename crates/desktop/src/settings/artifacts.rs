use gpui::{Context, Div, SharedString, div, prelude::*, px};
use murdock_core::artifact_files::goes::{self, Fix, Goes, Why};
use murdock_core::artifact_files::setup;
use murdock_core::brand::Guide;
use murdock_core::config::{Config, Connection};

use super::{Section, Settings, html};
use crate::app::Main;
use crate::icon::Icon;
use crate::off::Off;
use crate::select;
use crate::settings::widgets::*;
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{Button, Tips as _, Tone, button, tick_box};

const WHAT_IT_DOES: [&str; 3] = [
    "Paste the prompt into Claude Code, Codex or another agent.",
    "Your agent asks where pictures should go and who may see them.",
    "It shows you a plan. After your yes, it sets it up and tries one picture.",
];

pub(crate) const PUT_IN_DOWNLOADS: &str = "Put them in the repository's Downloads";

pub(crate) fn files_row(connection: &str) -> SharedString {
    format!("artifacts-{connection}").into()
}

impl Main {
    pub(crate) fn copy_artifacts_prompt(&mut self, connection: &str, cx: &mut Context<Self>) {
        let command = match self.settings.as_mut() {
            Some(s) => {
                s.prompt_copied = Some(connection.to_string());
                s.agent_prompt.command().to_string()
            }
            None => murdock_core::setup::command(),
        };
        self.copy_text("the prompt", setup::prompt(&command, connection), cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn pick_downloads(&mut self, connection: &str, on: bool, cx: &mut Context<Self>) {
        let said =
            format!("{connection}: Downloads for pictures and artifacts {}", if on { "on" } else { "off" });
        let shows = |cfg: &mut Config| {
            if let Some(conn) = cfg.connections.iter_mut().find(|c| c.id() == connection) {
                conn.downloads = Some(on);
            }
        };
        let id = connection.to_string();
        let write = move || Config::write_downloads(&id, on);
        self.save_setting(said, shows, write, cx, |this, cx| this.look_where_files_go(cx));
    }

    /// Asks which workspaces have Downloads, for what Settings says, and has the open page know where its files go.
    pub(crate) fn look_where_files_go(&mut self, cx: &mut Context<Self>) {
        let open = self.detail_session();
        let look = cx.background_executor().off(move || {
            let cfg = murdock_core::config::Config::load().unwrap_or_default();
            let link = murdock_core::artifact_files::browser::linked();
            for conn in cfg.connections() {
                goes::look(&conn, link.as_ref(), &goes::repositories(&cfg, &conn));
            }
            open.map(|s| (s.forge.files_go(), s))
        });
        cx.spawn(async move |this, cx| {
            let found = look.await;
            this.update(cx, |this, cx| {
                if let Some((goes, session)) = found {
                    this.files_go_to(&session, goes);
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    /// What helps where nothing takes files: the token's field, or the connection's row in Artifacts.
    pub(crate) fn fix_button(
        id: &'static str,
        connection: String,
        fix: Fix,
        cx: &mut Context<Self>,
    ) -> Button {
        let (says, tip) = match fix {
            Fix::NewToken => ("New token", "Open this connection's token"),
            Fix::ChoosePlace => ("Choose a place", "Open Settings, under Artifacts"),
        };
        button(id, says).small().outlined().tooltip(tip).on_click(cx.listener(move |this, _, window, cx| {
            match fix {
                Fix::NewToken => this.update_token(connection.clone(), window, cx),
                Fix::ChoosePlace => this.open_artifact_settings(files_row(&connection).into(), window, cx),
            }
        }))
    }
}

impl Settings {
    pub(super) fn goes(&self, conn: &Connection) -> Goes {
        let id = conn.id();
        let workspaces = self.workspaces_of.get(&id).map(Vec::as_slice).unwrap_or_default();
        goes::of(conn, self.browser_link.as_ref(), goes::At::Workspaces(workspaces))
    }

    pub(super) fn artifacts_value(&self) -> SharedString {
        let set = self.connections.iter().filter(|c| self.goes(c).takes()).count();
        match (set, self.connections.len()) {
            (0, _) => "off".into(),
            (s, n) if s == n => "on".into(),
            (s, n) => format!("{s} of {n}").into(),
        }
    }

    pub(super) fn artifacts_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let html = html::MAY_NEED_SETUP.then(|| self.html_part(t, cx));
        self.places(t, cx).children(html)
    }

    fn places(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let docs = Guide::Artifacts.url();
        let mut pane = pane().child(
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    pane_header(t, Section::Artifacts.title(), Section::Artifacts.about()).flex_1().min_w_0(),
                )
                .child(
                    button("artifacts-docs", "How it works")
                        .small()
                        .tone(Tone::Accent)
                        .tooltip(docs.clone())
                        .on_click(move |_, _, cx| cx.open_url(&docs)),
                ),
        );
        if self.connections.is_empty() {
            return pane.child(note(
                t,
                "No connections yet: first add one, an account on Bitbucket, GitHub or GitLab.",
            ));
        }
        let ticks = self.connections.iter().any(|c| self.may_tick(c));
        let mut set = card();
        for conn in &self.connections {
            let id = conn.id();
            let lead = ticks.then(|| match self.may_tick(conn) {
                true => self.downloads_tick(conn, t, cx).into_any_element(),
                false => div().flex_none().w(px(crate::icon::SIZE)).into_any_element(),
            });
            let brand = conn.provider.to_string();
            let says = titled_marked(t, Some(&brand), id.clone(), self.goes(conn).says());
            let row = row(t, files_row(&id), false).children(lead).child(says);
            set = set.row(row.children(self.place_button(conn, cx)));
        }
        let who = ticks
            .then(|| note(t, format!("The tick puts files in the repository's Downloads. {}", goes::WHO)));
        pane = pane.child(div().flex().flex_col().gap_2().child(set.draw(t)).children(who));
        if self.connections.iter().any(|c| self.takes_one(c)) {
            let step = |n: usize, says: &'static str| {
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_none().child(select::read(format!("{n}."))))
                    .child(div().flex_1().min_w_0().child(select::read(says).beside()))
            };
            let steps = WHAT_IT_DOES.iter().enumerate().map(|(i, says)| step(i + 1, says));
            pane = pane.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().typeset(t, Role::Label).child(select::label("Your own place")))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .typeset(t, Role::SmallMuted)
                            .child(select::read(
                                "S3, your server, or anywhere else. Your coding agent sets it up.",
                            ))
                            .children(steps)
                            .when(
                                self.connections.iter().any(|c| self.takes_one(c) && c.artifacts.is_some()),
                                |d| {
                                    d.child(div().pt_1().child(select::read(
                                        "Paste it again to change where pictures go, or to stop.",
                                    )))
                                },
                            ),
                    ),
            );
        }
        pane
    }

    fn takes_one(&self, conn: &Connection) -> bool {
        setup::takes_one(conn, self.from_env.contains(&conn.id()))
    }

    /// Whether the file has an entry to write its Downloads in, and its host has them.
    fn may_tick(&self, conn: &Connection) -> bool {
        goes::has_downloads(conn) && self.takes_one(conn)
    }

    fn downloads_tick(
        &self,
        conn: &Connection,
        t: &Theme,
        cx: &mut Context<Main>,
    ) -> impl IntoElement + use<> {
        let id = conn.id();
        let on = goes::puts_in_downloads(conn, self.browser_link.as_ref());
        let el = div().id(SharedString::from(format!("artifacts-downloads-{id}"))).flex_none().rounded_sm();
        tick_box(t, el.tip(PUT_IN_DOWNLOADS), on, format!("{PUT_IN_DOWNLOADS}: {id}"))
            .on_click(cx.listener(move |this, _, _, cx| this.pick_downloads(&id, !on, cx)))
    }

    /// The one button of a connection's row: a new token where that helps, else the prompt for an own place.
    fn place_button(&self, conn: &Connection, cx: &mut Context<Main>) -> Option<Button> {
        if !self.takes_one(conn) {
            return None;
        }
        let (id, goes) = (conn.id(), self.goes(conn));
        if goes.fix() == Some(Fix::NewToken) {
            return Some(Main::fix_button("artifacts-new-token", id, Fix::NewToken, cx).primary());
        }
        let copied = self.prompt_copied.as_ref() == Some(&id);
        let copy = button(SharedString::from(format!("artifacts-copy-{id}")), "Copy setup prompt")
            .small()
            .icon(if copied { Icon::Check } else { Icon::Copy })
            .spoken(format!("Copy setup prompt for {id}"))
            .tooltip(setup::prompt(self.agent_prompt.command(), &id))
            .on_click(cx.listener(move |this, _, _, cx| this.copy_artifacts_prompt(&id, cx)));
        Some(match &goes {
            Goes::Host(_) => copy,
            // Off is what they chose, so nothing is urged there.
            _ if goes.takes() || matches!(goes.why_not(), Some(Why::Off | Why::Chosen)) => copy.outlined(),
            _ => copy.primary(),
        })
    }

    /// Where the files of the connection that is open go, for its own page: its row in Artifacts.
    pub(super) fn files_card(&self, id: &str, t: &Theme, cx: &mut Context<Main>) -> Option<Div> {
        let conn = self.connections.iter().find(|c| c.id() == id).filter(|c| goes::has_downloads(c))?;
        let (goes, ticks) = (self.goes(conn), self.may_tick(conn));
        let lead = ticks.then(|| self.downloads_tick(conn, t, cx));
        // The tick's own words say the rest where all of it goes there.
        let there = matches!(&goes, Goes::Downloads { free } if free.is_empty());
        let about = if there { goes::WHO.to_string() } else { goes.says() };
        let row = row(t, "connection-files", false)
            .children(lead)
            .child(titled(t, PUT_IN_DOWNLOADS, about))
            .children(self.place_button(conn, cx));
        let card = card().heading("Pictures and artifacts").row(row).draw(t);
        let who = (goes.takes() && !there).then(|| note(t, goes::WHO));
        Some(div().flex().flex_col().gap_2().pt_2().child(card).children(who))
    }
}
