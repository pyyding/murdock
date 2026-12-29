use crate::off::Off;
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, div, px};
use murdock_core::config::Config;
use murdock_core::unpicked::{self, Unpicked};

use super::Main;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{button, raised};

// grid: two buttons and a repository's name on a line.
const NOTICE_W: f32 = 300.;

impl Main {
    pub(super) fn read_unpicked(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().off(unpicked::pending).await;
            this.update(cx, |this, cx| {
                if this.home.unpicked != found {
                    this.home.unpicked = found;
                    crate::frames::notify(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn track_unpicked(&mut self, u: Unpicked, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", repo = %u.repo.full_name(), "track the repository a local pull request was made in");
        let of = u.clone();
        let write = move || Config::pick_repo(&of.picked(&Config::load()?, false));
        self.save(write, cx, move |this, wrote, cx| match wrote {
            Ok(_) => {
                this.let_unpicked_go(&u, cx);
                this.answer(format!("tracking {}: its pull requests are in the list", u.name()));
                this.after_pick(cx);
            }
            Err(e) => this.fail(format!("tracking {} failed: {e:#}", u.name())),
        });
    }

    fn never_unpicked(&mut self, u: Unpicked, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", repo = %u.repo.full_name(), "never track the repository");
        let of = u.clone();
        let write = move || {
            Config::pick_repo(&of.picked(&Config::load()?, false))?;
            Config::hide_repo(&of.repo)
        };
        self.save(write, cx, move |this, wrote, cx| match wrote {
            Ok(_) => {
                this.let_unpicked_go(&u, cx);
                this.answer(format!("not tracking {}; Settings › Repositories shows it again", u.name()));
            }
            Err(e) => this.fail(format!("passing {} by failed: {e:#}", u.name())),
        });
    }

    fn let_unpicked_go(&mut self, u: &Unpicked, cx: &mut Context<Self>) {
        self.home.unpicked.retain(|n| n.path != u.path);
        let path = u.path.clone();
        self.save(move || unpicked::forget(&path), cx, move |_, wrote, _| {
            if let Err(e) = wrote {
                tracing::warn!(target: "murdock::ui", "forgetting the note on an untracked repository: {e:#}");
            }
        });
    }

    pub(super) fn unpicked_notice(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let u = self.home.unpicked.last()?.clone();
        let more = self.home.unpicked.len() - 1;
        let name = u.name();
        let (track, never, close) = (u.clone(), u.clone(), u.clone());
        let card = raised(t)
            .id("unpicked-notice")
            .occlude()
            .w(px(NOTICE_W))
            .max_w_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .typeset(t, Role::Label)
                            .child(crate::select::read(format!("A local pull request in {name}, which isn't tracked"))),
                    )
                    .child(button("unpicked-close", "").icon(Icon::Close).small().tooltip("Not now").on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.let_unpicked_go(&close, cx);
                            crate::frames::notify(cx);
                        }),
                    )),
            )
            .child(div().typeset(t, Role::SmallMuted).child(crate::select::read(format!(
                "{} is a local pull request in {}, a checkout the list does not read. Track the repository \
                 to see its pull requests here.{}",
                u.branch,
                u.place(),
                match more {
                    0 => String::new(),
                    n => format!(" ({n} more like it after this one.)"),
                }
            ))))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        button("unpicked-track", "Track it")
                            .primary()
                            .small()
                            .tooltip(format!("Pick {name} at this checkout; the list reads it from now on"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.track_unpicked(track.clone(), cx)
                            })),
                    )
                    .child(
                        button("unpicked-never", "Never here")
                            .small()
                            .tooltip(format!(
                                "Hide {name}: this is not asked again, and Settings › Repositories can show it"
                            ))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.never_unpicked(never.clone(), cx)
                            })),
                    ),
            );
        Some(div().absolute().top_2().right_2().left_2().flex().justify_end().child(card).into_any_element())
    }
}
