use gpui::{Context, Div, div, prelude::*};
use murdock_core::forge::registry::{self, PROVIDERS};
use murdock_core::tracker::{self, TRACKERS};

use super::{Section, Settings};
use crate::app::Main;
use crate::settings::widgets::*;
use crate::theme::Theme;
use crate::ui::*;

impl Settings {
    pub(super) fn connection_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let info = registry::info(self.kind);
        let adding = self.editing.is_none();
        let host = self.kind.to_string();
        let title = match &self.editing {
            Some(id) if *id == host => id.clone(),
            Some(id) => format!("{id} · {host}"),
            None => Section::Connection.title().to_string(),
        };
        let mut pane = pane().child(pane_header(t, title, Section::Connection.about()));

        if adding {
            let mut hosts = card().heading("Host");
            for p in PROVIDERS {
                let kind = p.kind;
                let on = kind == self.kind;
                let id = ("provider", kind as usize);
                let says = [super::widgets::mark(p.label, t), titled(t, p.label, "")];
                hosts = hosts.row(
                    pick_row(t, id, on, p.label).children(says).when(on, |r| r.child(tick(t))).on_click(
                        cx.listener(move |this, _, _, cx| this.with_settings(|s| s.pick_provider(kind, cx))),
                    ),
                );
            }
            pane = pane.child(hosts.draw(t));
        }

        if adding {
            pane = pane.child(self.computers_card(t, cx));
        }

        let mut form = div().flex().flex_col().gap_4();
        form = form.child(field("Name", &self.name).draw(t));
        if info.needs_email {
            form = form.child(field("Account email", &self.email).draw(t));
        }
        form = form.child(
            field("Token", &self.token)
                .action(token_page("token-page", info.token_url))
                .hint_element(scopes_hint(
                    t,
                    "token-scopes",
                    info.token_hint(),
                    info.scope_note(),
                    info.scope_search(),
                    copy_label(info.kind),
                    cx,
                ))
                .draw(t),
        );
        form = form.child(
            field("Directory", &self.root)
                .action(browse(&self.root, "connection-root-browse", cx))
                .hint("Clones under it are found by their origin")
                .draw(t),
        );
        pane = pane.child(form);

        let mut actions = div().flex().items_center().gap_2();
        actions = actions.child(
            button("connect", if adding { "Connect" } else { "Save" })
                .primary()
                .kbd("enter")
                .pressed(self.checking)
                .disabled_because((!self.connection(cx).auth.has_token()).then_some("Paste the token first"))
                .on_click(cx.listener(|this, _, window, cx| this.connect_provider(window, cx))),
        );
        if let Some(id) = self.editing.clone()
            && !self.checking
            && murdock_core::forge::expiry::all()
                .iter()
                .any(|e| e.connection == id || e.connection.starts_with(&format!("{id} ")))
        {
            actions = actions.child(
                button("connection-retry", "Try again")
                    .tooltip("Ask the host again with the saved token; nothing is sent until you press this")
                    .on_click(cx.listener(move |this, _, _, cx| this.retry_connection(&id, cx))),
            );
        }
        if let Some(id) = self.editing.clone()
            && !self.checking
        {
            let armed = self.removing.as_deref() == Some(id.as_str());
            actions = actions.child(div().flex_1()).child(
                button("connection-remove", if armed { "Remove — sure?" } else { "Remove" })
                    .tone(Tone::Danger)
                    .tooltip("Forget this connection; the repositories and their clones stay")
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_connection(id.clone(), cx))),
            );
        }
        pane = pane.child(actions);

        pane = match &self.outcome {
            None => pane,
            Some(Err(p)) => {
                let again = button("connect-again", "Try again")
                    .on_click(cx.listener(|this, _, window, cx| this.connect_provider(window, cx)));
                pane.child(problem_banner(t, p, self.details, Some(again), cx.listener(Self::turn_details)))
            }
            Some(Ok(msg)) => {
                pane.child(banner(t, Tone::Success, msg.clone()).child(
                    button("outcome-repos", "Pick repositories").small().on_click(
                        cx.listener(|this, _, _, cx| this.show_settings(Section::Repositories, cx)),
                    ),
                ))
            }
        };
        if let Some(id) = self.editing.clone() {
            pane = pane.children(self.files_card(&id, t, cx));
            pane = pane.child(access_card(t, self.kind, &id));
        }
        pane.child(self.tracker_form(t, cx))
    }

    fn computers_card(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let bring = button("bring", "Bring it over…")
            .small()
            .on_click(cx.listener(|this, _, window, cx| this.open_bring(window, cx)));
        let on = self.sends_setup;
        card()
            .heading("Your other computers")
            .row(
                row(t, "bring-over", false)
                    .child(titled(
                        t,
                        "A setup from another computer",
                        "Accounts with their tokens, repositories and settings, after a yes there",
                    ))
                    .child(bring),
            )
            .row(
                switch_row(
                    t,
                    "sends-setup",
                    on,
                    "Your other computers can ask for this one's",
                    "Only your own, over Tailscale, and nothing goes before you say yes here",
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick_sends_setup(!on, cx))),
            )
            .draw(t)
    }

    fn tracker_form(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let mut picks = card().heading("Tasks");
        let none = self.tracker.is_none();
        picks = picks.row(
            pick_row(t, "tracker-none", none, "None")
                .child(super::widgets::mark("", t))
                .child(titled(t, "None", ""))
                .when(none, |r| r.child(tick(t)))
                .on_click(cx.listener(|this, _, _, cx| this.with_settings(|s| s.pick_tracker(None, cx)))),
        );
        for (i, info) in TRACKERS.iter().enumerate() {
            let kind = info.kind;
            let on = self.tracker == Some(kind);
            picks = picks.row(
                pick_row(t, ("tracker", i), on, kind.to_string())
                    .child(super::widgets::mark(&kind.to_string(), t))
                    .child(titled(t, kind.to_string(), ""))
                    .when(on, |r| r.child(tick(t)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.with_settings(|s| s.pick_tracker(Some(kind), cx))
                    })),
            );
        }
        let mut out = div().flex().flex_col().gap_4().pt_2().child(picks.draw(t));
        let Some(kind) = self.tracker else { return out };
        let info = tracker::info(kind);
        out = out.child(field("Site", &self.tracker_site).hint(info.site_hint).draw(t));
        let conn = self.connection(cx);
        let known = conn.atlassian_email(&self.connections);
        let own = self.field_text(&self.tracker_email, cx).is_some() || self.tracker_other_email;
        out = match known {
            Some(email) if !own => out.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(note(
                        t,
                        format!(
                            "{kind} signs in as {email}, the Atlassian account of your Bitbucket connection."
                        ),
                    )))
                    .child(button("tracker-other-email", "Use another email").small().outlined().on_click(
                        cx.listener(|this, _, window, cx| {
                            this.with_settings(|s| s.tracker_other_email = true);
                            if let Some(s) = &this.settings {
                                window.focus(&s.tracker_email.read(cx).focus_handle.clone(), cx);
                            }
                            crate::frames::notify(cx);
                        }),
                    )),
            ),
            _ => out.child(
                field(format!("{kind} account email"), &self.tracker_email)
                    .hint(match known {
                        Some(email) => format!("Empty signs in as {email}, your Bitbucket connection's."),
                        None => "The Atlassian account of the token.".to_string(),
                    })
                    .draw(t),
            ),
        };
        out = out.child(
            field(format!("{kind} token"), &self.tracker_token)
                .action(token_page("tracker-token-page", info.token_url))
                .hint_element(scopes_hint(
                    t,
                    "tracker-scopes",
                    info.scopes,
                    None,
                    info.scope_search,
                    "Copy scope names",
                    cx,
                ))
                .draw(t),
        );
        out.child(
            div().flex().child(
                button("tracker-save", if self.editing.is_none() { "Connect" } else { "Save" })
                    .small()
                    .primary()
                    .pressed(self.checking)
                    .disabled_because(
                        (!self.connection(cx).auth.has_token()).then_some("Paste the host's token first"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.connect_provider(window, cx))),
            ),
        )
    }
}

fn token_page(id: &'static str, url: &'static str) -> Button {
    button(id, "Open the token page")
        .small()
        .tone(Tone::Accent)
        .tooltip(url)
        .on_click(move |_, _, cx| cx.open_url(url))
}

/// **Browse…** beside a directory field: the system's own folder dialog fills it.
pub(super) fn browse(
    target: &gpui::Entity<crate::field::TextField>,
    id: &'static str,
    cx: &mut Context<Main>,
) -> Button {
    let target = target.clone();
    button(id, "Browse…")
        .small()
        .tone(Tone::Accent)
        .tooltip("Pick the folder in the system's dialog")
        .on_click(cx.listener(move |this, _, _, cx| this.browse_folder(target.clone(), cx)))
}

fn copy_label(kind: murdock_core::forge::ProviderKind) -> &'static str {
    match kind {
        murdock_core::forge::ProviderKind::GitLab => "Copy permissions",
        _ => "Copy scope names",
    }
}

fn access_card(t: &Theme, kind: murdock_core::forge::ProviderKind, id: &str) -> Div {
    use murdock_core::forge::ProviderKind;
    use murdock_core::forge::access::{self, Status};
    let known = access::of(id);
    let rows = access::matrix(kind, id, None);
    let mut c = card().heading("What the token may do");
    let mut missing = 0;
    for (i, (action, status)) in rows.iter().enumerate() {
        let need = action.need();
        let (about, mark) = match status {
            Status::Granted => {
                (need.what.to_string(), pill("yes", Tone::Success).icon(crate::icon::Icon::Check))
            }
            Status::Untried => (need.what.to_string(), pill("not tried yet", Tone::Neutral).no_dot()),
            Status::Missing(m) => {
                missing += 1;
                (
                    format!("{}. Add {}", access::why(kind, *action, m), access::fix(kind, *action, m)),
                    pill("missing", Tone::Danger),
                )
            }
        };
        c = c.row(
            row(t, ("access", i), false)
                .child(titled(t, need.label, about))
                .child(div().flex_shrink_0().child(command(t, action.scope(kind))))
                .child(div().flex_shrink_0().child(mark)),
        );
    }
    let says = match (&known.scopes, kind) {
        (Some(s), _) => format!("The host says this token has: {}.", s.join(", ")),
        (None, ProviderKind::GitHub | ProviderKind::GitLab) => format!(
            "{} does not say what a fine-grained token may do, so an action is known once it has been \
             tried: refused once in a repository, its button there is disabled for an hour, or until the \
             token is saved again.",
            kind.label()
        ),
        (None, _) => "The host has not said which scopes this token has yet.".to_string(),
    };
    let roles: Vec<String> = known.roles.iter().map(|(r, role)| format!("{} on {r}", role.label())).collect();
    let says = match roles.is_empty() {
        true => says,
        false => format!("{says} Your access: {}.", roles.join(", ")),
    };
    let info = registry::info(kind);
    let mut foot = div().flex().items_start().gap_2().child(div().flex_1().min_w_0().child(note(t, says)));
    if missing > 0 {
        foot = foot.child(token_page("access-token-page", info.token_url));
    }
    div().flex().flex_col().gap_2().pt_2().child(c.draw(t)).child(foot)
}

fn scopes_hint(
    t: &Theme,
    id: &'static str,
    scopes: impl Into<gpui::SharedString>,
    about: Option<String>,
    search: impl Into<gpui::SharedString>,
    label: &'static str,
    cx: &mut Context<Main>,
) -> gpui::AnyElement {
    let says = note(t, scopes);
    let search = search.into();
    if search.is_empty() {
        return says.into_any_element();
    }
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap_1p5()
        .child(says)
        .children(about.map(|n| note(t, n)))
        .child(
            button(id, label)
                .small()
                .outlined()
                .icon(crate::icon::Icon::Copy)
                .tooltip(search.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.copy_text("the token scopes", search.to_string(), cx);
                    crate::frames::notify(cx);
                })),
        )
        .into_any_element()
}
