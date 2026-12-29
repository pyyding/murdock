use super::Main;
use super::picking::Picking;
use crate::field::{InputEvent, TextField};
use crate::off::Off;
use crate::select;
use crate::settings::widgets::{Problem, field, problem_banner};
use crate::typo::{Role, Typeset};
use crate::{
    icon::{self, Icon},
    theme::Theme,
    ui::{DialogWidth, Modal, Tone, button, dialog},
};
use gpui::prelude::*;
use gpui::{ClickEvent, Context, Entity, Subscription, Window, div, px};
use murdock_core::brand::{self, NAME};
use murdock_core::config::{Config, Connection, ProviderAuth};
use murdock_core::forge::{ProviderKind, registry};
use murdock_core::session::repositories::connect_account;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Step {
    Connect,
    Repos,
}

pub(super) struct Onboarding {
    pub(super) step: Step,
    email: Entity<TextField>,
    token: Entity<TextField>,
    kind: ProviderKind,
    checking: bool,
    error: Option<Problem>,
    details: bool,
    pub(super) picking: Picking,
    pub(super) bring: Option<super::bring::Bringing>,
    /// The host and the name there.
    signed_in: Option<(String, String)>,
    _subs: Vec<Subscription>,
}

fn marker() -> Option<PathBuf> {
    brand::config_dir().map(|d| d.join("onboarded"))
}

pub(super) fn seen() -> bool {
    marker().is_some_and(|m| m.exists())
}

pub(super) fn remember() {
    if let Some(m) = marker() {
        let _ = std::fs::create_dir_all(m.parent().unwrap_or(&m));
        let _ = std::fs::write(&m, chrono::Local::now().to_rfc3339());
    }
}

fn connected() -> bool {
    Config::load().is_ok_and(|c| !c.connections().is_empty())
}

pub(super) fn git_email() -> Option<String> {
    let out = std::process::Command::new("git").args(["config", "--global", "user.email"]).output().ok()?;
    let email = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!email.is_empty() && !email.contains("noreply")).then_some(email)
}

/// The whole window: the app's name over `page`, and beside it which `step` this is.
pub(super) fn frame(t: &Theme, step: Option<String>, page: gpui::Div) -> gpui::Div {
    div()
        .size_full()
        .bg(t.background)
        .flex()
        .flex_col()
        .items_center()
        .child(super::window_grip().w_full().h(px(40.)).flex_none())
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w(px(DialogWidth::Medium.px()))
                .pt_8()
                .pb_10()
                .gap_8()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(gpui::img("appicon/small.png").size(px(24.)).rounded_md()) // glyph: the app's mark at a heading's height
                        .child(div().typeset(t, Role::Heading).child(NAME))
                        .child(div().flex_1())
                        .children(step.map(|says| {
                            div().typeset(t, Role::SmallMuted).child(crate::select::label(says))
                        })),
                )
                .child(page),
        )
}

impl Main {
    pub(super) fn maybe_onboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if seen()
            || std::env::var_os("MURDOCK_NO_ONBOARDING").is_some()
            || (brand::rehearsed() && murdock_core::forge::fake::team().is_none())
        {
            return;
        }
        let configured = Config::load().is_ok_and(|c| !c.repos.is_empty());
        if !connected() && !configured {
            self.start_onboarding(window, cx);
        }
    }

    pub(crate) fn open_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "onboarding");
        self.drop_settings();
        self.start_onboarding(window, cx);
    }

    fn start_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let email = cx.new(|cx| TextField::new("you@example.com", cx).single_line());
        if let Some(mine) = git_email() {
            email.update(cx, |f, cx| f.set_text(&mine, cx));
        }
        let token = cx.new(|cx| TextField::new("paste the token", cx).single_line().password());
        let subs = [&email, &token]
            .into_iter()
            .map(|f| {
                cx.subscribe(f, |this, _, ev: &InputEvent, cx| match ev {
                    InputEvent::Submit => this.onboarding_connect(cx),
                    InputEvent::Cancel => this.close_onboarding(cx),
                    InputEvent::Changed | InputEvent::Complete(_) => {}
                })
            })
            .collect();
        let step = if connected() { Step::Repos } else { Step::Connect };
        window.focus(&email.read(cx).focus_handle.clone(), cx);
        self.onboarding = Some(Onboarding {
            step,
            email,
            token,
            kind: ProviderKind::Bitbucket,
            checking: false,
            error: None,
            details: false,
            picking: Picking::new(window, cx),
            bring: None,
            signed_in: None,
            _subs: subs,
        });
        if step == Step::Repos {
            self.ask_sources(cx);
        }
        crate::frames::notify(cx);
    }

    pub(super) fn close_onboarding(&mut self, cx: &mut Context<Self>) {
        self.drop_bringing();
        if self.onboarding.take().is_some() {
            tracing::info!(target: "murdock::ui", connected = connected(), "onboarding closed");
            if connected() {
                remember();
            }
        }
        crate::frames::notify(cx);
    }

    pub(super) fn back_to_connect(&mut self, cx: &mut Context<Self>) {
        if let Some(o) = self.onboarding.as_mut() {
            o.step = Step::Connect;
        }
        crate::frames::notify(cx);
    }

    fn onboarding_connect(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.onboarding.as_mut() else { return };
        if o.checking || o.step != Step::Connect {
            return;
        }
        let read = |f: &Entity<TextField>, cx: &Context<Self>| {
            Some(f.read(cx).text(cx).trim().to_string()).filter(|s| !s.is_empty())
        };
        let kind = o.kind;
        let info = registry::info(kind);
        let (email, token) = (read(&o.email, cx).filter(|_| info.needs_email), read(&o.token, cx));
        if token.is_none() || (info.needs_email && email.is_none()) {
            o.error = Some(match info.needs_email {
                true => "Fill in the account email and the token".to_string().into(),
                false => "Paste the token".to_string().into(),
            });
            crate::frames::notify(cx);
            return;
        }
        o.checking = true;
        o.error = None;
        crate::frames::notify(cx);
        let conn = Connection {
            name: None,
            provider: kind,
            auth: ProviderAuth { token, email, host: None },
            root: None,
            workspaces: Vec::new(),
            tracker: None,
            artifacts: None,
            downloads: None,
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .off(move || {
                    let connected = connect_account(&conn, None, None).map_err(|e| Problem::from(&e))?;
                    Ok::<_, Problem>(connected.identity.name)
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(o) = this.onboarding.as_mut() else { return };
                o.checking = false;
                match result {
                    Ok(name) => {
                        tracing::info!(target: "murdock::ui", "onboarding: connected");
                        o.signed_in = Some((info.label.to_string(), name));
                        o.step = Step::Repos;
                        remember();
                        this.reconnect(cx, |this, _, cx| this.ask_sources(cx));
                    }
                    Err(e) => o.error = Some(e),
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn onboarding_layer(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let o = self.onboarding.as_ref()?;
        let page = match (&o.bring, o.step) {
            (Some(b), _) => self.bring_page(b, t, cx),
            (None, Step::Connect) => self.onboarding_connect_step(o, t, cx),
            (None, Step::Repos) => self.picking_step(&o.picking, o.signed_in.as_ref(), t, cx),
        };
        let step = o.bring.is_none().then(|| format!("Step {} of 2", o.step as usize + 1));
        let screen = frame(t, step, page);
        Some(Modal::new(crate::layer::OVER_DIALOG, gpui::transparent_black(), screen, div).still())
    }

    fn onboarding_connect_step(&self, o: &Onboarding, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let info = registry::info(o.kind);
        let hosts = div().flex().gap_3().children(registry::PROVIDERS.iter().enumerate().map(|(i, p)| {
            let kind = p.kind;
            let on = kind == o.kind;
            crate::ui::control(t, div().id(("onboard-host", i)))
                .named(gpui::Role::RadioButton, Some(p.label.into()))
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .py_4()
                .rounded_lg()
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .when(on, |d| d.bg(t.ghost_selected))
                .cursor_pointer()
                .hover(|d| d.bg(t.ghost_hover))
                .children(Icon::brand(p.label).map(|i| {
                    div()
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon::brand_mark(i, t.text)) // glyph: a host's mark at tile size
                }))
                .child(div().text_color(if on { t.text } else { t.text_muted }).child(p.label))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(o) = this.onboarding.as_mut() {
                        o.kind = kind;
                        o.error = None;
                    }
                    crate::frames::notify(cx);
                }))
        }));
        let scopes = div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1p5()
            .child(div().typeset(t, Role::SmallMuted).child(select::read(info.token_hint())))
            .children(
                info.scope_note().map(|n| div().typeset(t, Role::SmallMuted).child(select::read_ticked(n))),
            )
            .when(!info.scope_search().is_empty(), |d| {
                let search = gpui::SharedString::from(info.scope_search());
                d.child(
                    button("onboard-scopes", "Copy scope names")
                        .small()
                        .outlined()
                        .icon(Icon::Copy)
                        .tooltip(search.clone())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.copy_text("the token scopes", search.to_string(), cx)
                        })),
                )
            });
        let token_page = info.token_url;
        dialog("onboard", DialogWidth::Medium)
            .title("Connect where your code lives")
            .about(format!(
                "{NAME} reads your pull requests, reviewers and builds with a token. It is kept in your system keychain and sent only to {}.",
                info.label
            ))
            .child(super::bring::screens::way_in(t, &self.bring_press(cx)))
            .child(hosts)
            .when(info.needs_email, |d| {
                d.child(
                    field("Account email", &o.email)
                        .hint(format!("The email you sign in to {} with; the token signs in as it", info.label))
                        .draw(t),
                )
            })
            .child(
                field("Token", &o.token)
                    .action(
                        button("onboard-token-page", "Create a token")
                            .small()
                            .tone(Tone::Accent)
                            .tooltip(token_page)
                            .on_click(move |_, _, cx| cx.open_url(token_page)),
                    )
                    .hint_element(scopes)
                    .draw(t),
            )
            .children(o.error.as_ref().map(|p| {
                let again = button("onboard-again", "Try again")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.onboarding_connect(cx)));
                problem_banner(
                    t,
                    p,
                    o.details,
                    Some(again),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(o) = this.onboarding.as_mut() {
                            o.details = !o.details;
                        }
                        crate::frames::notify(cx);
                    }),
                )
            }))
            .lead(button("onboard-local", "Open a local repository").small().on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    this.close_onboarding(cx);
                    this.open_local_form(window, cx);
                },
            )))
            .action(
                button("onboard-later", "Not now")
                    .small()
                    .outlined()
                    .shortcut("back")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_onboarding(cx))),
            )
            .action(
                button("onboard-connect", if o.checking { "Checking…" } else { "Connect" })
                    .small()
                    .primary()
                    .kbd("enter")
                    .pressed(o.checking)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.onboarding_connect(cx))),
            )
            .page(t)
    }
}
