use super::{Main, toasts::ToastAct};
use crate::off::Off;
use crate::{
    icon::Icon,
    ring::{self, Filling},
    theme::Theme,
    typo::{Role, Typeset},
    ui::{Button, Tip, Tips, Tone, button, raised},
};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Div, SharedString, Window, div, px};
use std::process::{Child, ExitStatus};
use std::{path::PathBuf, time::Duration, time::Instant};

use crate::released::{self, Found};
use crate::update::{self, Commit};
use murdock_core::update::{News, Updater};

const FIRST_LOOK: Duration = Duration::from_secs(15);
const LOOK_EVERY: Duration = Duration::from_secs(15 * 60);
const RELEASE_EVERY: Duration = Duration::from_secs(4 * 60 * 60);
const PLACE_EVERY: Duration = Duration::from_secs(60);
const WORKS_AFTER: Duration = Duration::from_secs(30);
const RUN_POLL: Duration = Duration::from_millis(500);
const LISTED: usize = 12;
/// Longer than an icon takes to give way to the next: after it the button has the next one alone.
const SWAPPED: Duration = Duration::from_millis(400);

async fn ended(mut child: Child, clock: &gpui::BackgroundExecutor) -> std::io::Result<ExitStatus> {
    loop {
        match child.try_wait()? {
            Some(status) => return Ok(status),
            None => clock.timer(RUN_POLL).await,
        }
    }
}

#[derive(Default)]
pub(super) struct Updates {
    source: Option<PathBuf>,
    pub(super) behind: Vec<Commit>,
    step: Step,
    /// Round the icon while it runs, and as it leaves after.
    ring: Option<Filling>,
    /// The icon that gave way last and when, and how many have.
    swap: Option<(Icon, Instant)>,
    swaps: u64,
    built: Option<String>,
    newer: bool,
    release: Option<(semver::Version, Vec<News>)>,
}

#[derive(Default, Clone, PartialEq)]
pub(super) enum Step {
    #[default]
    Offer,
    Running,
    Restart,
    Restarting,
    Failed(Vec<String>),
}

impl Step {
    fn icon(&self) -> Icon {
        match self {
            Step::Offer | Step::Running => Icon::Pull,
            Step::Restart | Step::Restarting => Icon::Restart,
            Step::Failed(_) => Icon::Failed,
        }
    }

    /// The button in this step: one box and one icon in its middle whatever the step, and what it says is its tooltip.
    pub(super) fn way(&self) -> Button {
        let way = button("new-version", "").icon(self.icon()).small();
        match self {
            Step::Offer | Step::Restart => way.tone(Tone::Accent),
            Step::Running | Step::Restarting => way.busy(true),
            Step::Failed(_) => way.tone(Tone::Danger),
        }
    }
}

impl Updates {
    /// The one way from step to step, so that the ring and the icon follow it.
    pub(super) fn goes(&mut self, step: Step, cx: &App) {
        let now = cx.background_executor().now();
        match (self.step == Step::Running, step == Step::Running) {
            (false, true) => self.ring = Some(Filling::new(now)),
            (true, false) => self.ring.iter_mut().for_each(|ring| ring.ends(now)),
            _ => {}
        }
        if self.on_offer() && self.step.icon() != step.icon() {
            self.swap = Some((self.step.icon(), now));
            self.swaps += 1;
        }
        self.step = step;
    }

    /// Whether there is anything to say, and so a button.
    fn on_offer(&self) -> bool {
        !self.behind.is_empty() || self.release.is_some() || self.step != Step::Offer
    }

    /// How much of the new version has come.
    pub(super) fn reached(&mut self, says: &released::Says, cx: &App) {
        if let (Some((got, whole)), Step::Running, Some(ring)) = (says.got, &self.step, &mut self.ring) {
            ring.reached(got, whole, cx.background_executor().now());
        }
    }

    pub(super) fn start_updates(&mut self, cx: &mut Context<Main>) {
        if let Ok(updater) = released::updater() {
            self.watch_releases(updater, cx);
            return;
        }
        let Some((checkout, built)) = update::source() else { return };
        self.source = Some(checkout.clone());
        cx.spawn(async move |this, cx| {
            let mut wait = FIRST_LOOK;
            loop {
                cx.background_executor().timer(wait).await;
                wait = LOOK_EVERY;
                if !released::from_checkout() {
                    continue;
                }
                let Ok(base) = this.update(cx, |this, _| {
                    this.updates.built.clone().unwrap_or_else(|| built.clone())
                }) else {
                    break;
                };
                let (checkout, built) = (checkout.clone(), base);
                let found =
                    cx.background_executor().off(move || { update::behind(&checkout, &built) }).await;
                let alive = this.update(cx, |this, cx| match found {
                    Ok(behind) => {
                        if behind.len() != this.updates.behind.len() {
                            tracing::info!(target: "murdock::ui", behind = behind.len(), "update check");
                        }
                        if this.updates.step == Step::Restart && !behind.is_empty() {
                            tracing::info!(target: "murdock::ui", behind = behind.len(), "update: newer than the build");
                            this.updates.goes(Step::Offer, cx);
                            this.updates.newer = true;
                        }
                        if this.updates.built.is_none() || this.updates.newer {
                            this.updates.behind = behind;
                        }
                        crate::frames::notify(cx);
                    }
                    Err(e) => tracing::warn!(target: "murdock::ui", "update check: {e:#}"),
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn watch_releases(&mut self, updater: &'static Updater, cx: &mut Context<Main>) {
        cx.spawn(async move |this, cx| {
            let clock = cx.background_executor().clone();
            let mut waited = Duration::ZERO;
            while !crate::boot::done() && waited < WORKS_AFTER {
                clock.timer(RUN_POLL).await;
                waited += RUN_POLL;
            }
            let (from, put_back) = clock.off(move || (updater.proven(), updater.put_back())).await;
            this.update(cx, |this, cx| this.said_updated(updater, from, put_back, cx)).ok();
            clock.timer(FIRST_LOOK).await;
            let mut since = RELEASE_EVERY;
            loop {
                let due = since >= RELEASE_EVERY;
                let Ok(busy) = this.update(cx, |this, _| this.updates.step == Step::Running) else { break };
                if !busy {
                    let found = clock
                        .off(move || match due {
                            true => released::look(updater, released::auto(), false),
                            false => Ok(released::in_place(updater).unwrap_or(Found::Nothing)),
                        })
                        .await;
                    let told = this.update(cx, |this, cx| this.updates.looked(found, due, cx));
                    if told.is_err() {
                        break;
                    }
                }
                since = if due { PLACE_EVERY } else { since + PLACE_EVERY };
                clock.timer(PLACE_EVERY).await;
            }
        })
        .detach();
    }

    /// What the app found by itself, which is old news once the person has asked for the version meanwhile.
    fn looked(&mut self, found: anyhow::Result<Found>, due: bool, cx: &mut Context<Main>) {
        match found {
            _ if self.step == Step::Running => {}
            Ok(Found::Nothing) if !due => {}
            Ok(found) => self.found(found, cx),
            Err(e) => {
                tracing::warn!(target: "murdock::update", "looking for a new version: {e:#}");
                released::say("The last look for a new version did not get through");
            }
        }
    }

    fn found(&mut self, found: Found, cx: &mut Context<Main>) {
        match found {
            Found::Nothing => {
                self.goes(Step::Offer, cx);
                self.release = None;
                released::say_found("This is the newest version".into(), false, &[]);
            }
            Found::Offer(offer) => {
                released::say_found(format!("{} is out", offer.version), false, &offer.news);
                self.goes(Step::Offer, cx);
                self.release = Some((offer.version, offer.news));
            }
            Found::Ready { version, news } => {
                let known = self.release.clone().filter(|(v, n)| *v == version && !n.is_empty());
                let (version, news) = known.unwrap_or((version, news));
                let line = format!("{version} is ready and goes in when you quit or restart");
                released::say_found(line, true, &news);
                if self.step != Step::Restart {
                    tracing::info!(target: "murdock::update", "a new version is ready");
                }
                self.goes(Step::Restart, cx);
                self.release = Some((version, news));
            }
        }
        crate::frames::notify(cx);
    }

    /// While it runs: how far it is, and the window again only when that changed.
    fn watch_progress(cx: &mut Context<Main>) {
        cx.spawn(async move |this, cx| {
            let mut told = released::Says::default();
            loop {
                cx.background_executor().timer(ring::ASKED).await;
                let going = this.update(cx, |this, cx| {
                    let says = released::says();
                    if says != told {
                        this.updates.reached(&says, cx);
                        told = says;
                        crate::frames::notify(cx);
                    }
                    this.updates.step == Step::Running
                });
                if !going.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn fails(&mut self, why: Vec<String>, cx: &mut Context<Main>) {
        self.goes(Step::Failed(why), cx);
        crate::frames::notify(cx);
    }

    fn get_release(&mut self, updater: &'static Updater, cx: &mut Context<Main>) {
        released::say("Getting the new version");
        self.goes(Step::Running, cx);
        crate::frames::notify(cx);
        Self::watch_progress(cx);
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().off(move || released::look(updater, true, true)).await;
            this.update(cx, |this, cx| match found {
                Ok(found) => this.updates.found(found, cx),
                Err(e) => {
                    tracing::warn!(target: "murdock::update", "getting the new version: {e:#}");
                    released::say(format!("The update did not get through: {e:#}"));
                    this.updates.fails(vec![format!("{e:#}")], cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn restart_into_release(&mut self, updater: &'static Updater, cx: &mut Context<Main>) {
        if updater.ready().is_some()
            && let Err(e) = updater.swap()
        {
            tracing::warn!(target: "murdock::update", "putting the update in place: {e:#}");
            return self.fails(vec![format!("{e:#}")], cx);
        }
        self.goes(Step::Restarting, cx);
        crate::frames::notify(cx);
        cx.set_restart_path(match cfg!(target_os = "macos") {
            true => updater.unit().to_path_buf(),
            false => updater.program(),
        });
        cx.restart();
    }

    pub(in crate::app) fn run_update(&mut self, cx: &mut Context<Main>) {
        if let Ok(updater) = released::updater() {
            return self.get_release(updater, cx);
        }
        let Some(checkout) = self.source.clone() else { return };
        tracing::info!(target: "murdock::ui", behind = self.behind.len(), "update");
        let child = match update::start(&checkout) {
            Ok(child) => child,
            Err(e) => return self.fails(vec![format!("{e:#}")], cx),
        };
        self.goes(Step::Running, cx);
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let status = ended(child, cx.background_executor()).await;
            this.update(cx, |this, cx| {
                let step = match status {
                    Ok(s) if s.success() => {
                        tracing::info!(target: "murdock::ui", "update built; waiting for the restart");
                        if let Some(checkout) = &this.updates.source {
                            this.updates.built = update::head(checkout);
                        }
                        this.updates.newer = false;
                        Step::Restart
                    }
                    Ok(s) => {
                        tracing::warn!(target: "murdock::ui", "update failed: {s}");
                        Step::Failed(update::tail(4))
                    }
                    Err(e) => Step::Failed(vec![format!("{e}")]),
                };
                this.updates.goes(step, cx);
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(in crate::app) fn restart_for_update(&mut self, cx: &mut Context<Main>) {
        if let Ok(updater) = released::updater() {
            return self.restart_into_release(updater, cx);
        }
        let Some(checkout) = self.source.clone() else { return };
        tracing::info!(target: "murdock::ui", "update: restart");
        let child = match update::restart(&checkout) {
            Ok(child) => child,
            Err(e) => return self.fails(vec![format!("{e:#}")], cx),
        };
        self.goes(Step::Restarting, cx);
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let status = ended(child, cx.background_executor()).await;
            this.update(cx, |this, cx| match status {
                Ok(s) if s.success() => cx.quit(),
                Ok(_) => this.updates.fails(update::tail(4), cx),
                Err(e) => this.updates.fails(vec![format!("{e}")], cx),
            })
            .ok();
        })
        .detach();
    }

    /// The button for a new version, or None while there is nothing to say.
    pub(super) fn update_button(&self, t: &Theme, cx: &mut Context<Main>) -> Option<AnyElement> {
        if (released::updater().is_err() && !released::from_checkout()) || !self.on_offer() {
            return None;
        }
        let way = match self.step {
            Step::Restart => {
                self.step.way().on_click(cx.listener(|this, _, _, cx| this.restart_to_update(cx)))
            }
            _ => self.step.way().on_click(cx.listener(|this, _, _, cx| this.updates.run_update(cx))),
        };
        let now = cx.background_executor().now();
        let swap = self.swap.filter(|(_, at)| now.saturating_duration_since(*at) < SWAPPED);
        let way = match swap {
            Some((from, _)) => way.swap_from(from, self.swaps),
            None => way,
        };
        let ring = self.ring.as_ref().and_then(|ring| ring.draw(t, now, cx.reduce_motion()));
        let card =
            |head: &str| div().id("new-version-card").child(ringed(way.spoken(head.to_string()), ring));
        Some(match &self.release {
            Some((version, news)) if !matches!(self.step, Step::Failed(_)) => {
                let tip = self.release_tip(version, news);
                let card = card(&tip.head);
                let build = move |window: &mut Window, _: &mut App| {
                    let t = *Theme::of(window);
                    (raised(&t), tip.says(&t))
                };
                crate::hover::tip(card, false, build).into_any_element()
            }
            _ => {
                let (head, rows) = self.tells();
                card(&head).tip(Tip::of(head).rows(rows)).into_any_element()
            }
        })
    }

    fn release_tip(&self, version: &semver::Version, news: &[News]) -> ReleaseTip {
        let name = murdock_core::brand::NAME;
        let (head, about) = match &self.step {
            Step::Offer => (format!("{name} {version} is out"), "Press to get it".to_string()),
            Step::Running => {
                (format!("{name} {version}"), released::says().line.unwrap_or_else(|| "Getting it".into()))
            }
            Step::Restarting => (format!("{name} {version}"), "Starting it".into()),
            _ => (
                format!("{name} {version} is ready"),
                "Press to restart into it. It also goes in when you quit.".into(),
            ),
        };
        ReleaseTip { head: head.into(), about: about.into(), news: news.to_vec() }
    }

    /// The tooltip where no release is known: what the button does, and the commits, or why it stopped.
    fn tells(&self) -> (String, Vec<String>) {
        let n = self.behind.len();
        let head = match &self.step {
            Step::Offer => match (n, self.newer) {
                (1, true) => {
                    "1 more commit on main since the build — get it instead of restarting".to_string()
                }
                (n, true) => {
                    format!("{n} more commits on main since the build — get them instead of restarting")
                }
                (1, false) => "1 new commit on main".to_string(),
                (n, false) => format!("{n} new commits on main"),
            },
            Step::Running if released::updater().is_ok() => {
                released::says().line.unwrap_or_else(|| "Looking for a new version".into())
            }
            Step::Running => "Getting and building the latest main".to_string(),
            Step::Restarting => "Restarting".to_string(),
            Step::Restart => "Built — restart to run it".to_string(),
            Step::Failed(why) => {
                return ("The update stopped; click to try again".to_string(), why.clone());
            }
        };
        let mut rows: Vec<String> =
            self.behind.iter().take(LISTED).map(|c| format!("{}  {}", c.sha, c.subject)).collect();
        if n > LISTED {
            rows.push(format!("and {} more", n - LISTED));
        }
        (head, rows)
    }
}

/// The ring over the button, round the middle of it.
pub(super) fn ringed(way: Button, ring: Option<impl IntoElement>) -> Div {
    let over = ring.map(|ring| {
        div().absolute().inset_0().flex().items_center().justify_center().child(ring.into_any_element())
    });
    div().relative().child(way).children(over)
}

pub(super) struct ReleaseTip {
    pub(super) head: SharedString,
    pub(super) about: SharedString,
    pub(super) news: Vec<News>,
}

// grid: wide enough that a note is one line or two.
const TIP_W: f32 = 380.;

impl ReleaseTip {
    pub(super) fn says(&self, t: &Theme) -> Div {
        let (mut left, mut versions) = (LISTED, Vec::new());
        for n in &self.news {
            if left == 0 {
                break;
            }
            let name = (self.news.len() > 1).then(|| n.version.to_string());
            versions.push(crate::settings::notes(t, name, &n.notes[..n.notes.len().min(left)]));
            left = left.saturating_sub(n.notes.len());
        }
        let all: usize = self.news.iter().map(|n| n.notes.len()).sum();
        let more = (all > LISTED).then(|| format!("and {} more in Settings › Updates", all - LISTED));
        div()
            .w(px(TIP_W))
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().typeset(t, Role::Label).child(self.head.clone()))
                    .child(div().typeset(t, Role::SmallMuted).child(self.about.clone())),
            )
            .children(versions)
            .children(more.map(|m| div().typeset(t, Role::SmallMuted).child(m)))
    }
}

impl Main {
    fn said_updated(
        &mut self,
        updater: &Updater,
        from: Option<semver::Version>,
        put_back: Option<semver::Version>,
        cx: &mut Context<Self>,
    ) {
        use murdock_core::{brand::NAME, notice::Tone};
        let now = updater.running();
        if let Some(bad) = put_back {
            self.notice(Tone::Warning, format!("{NAME} {bad} did not start, so {now} is back"));
        } else if from.is_some() {
            self.notice_with(Tone::Success, format!("{NAME} is now {now}"), Some(ToastAct::WhatsNew));
        } else {
            return;
        }
        crate::frames::notify(cx);
    }

    fn look_for_release(&mut self, updater: &'static Updater, cx: &mut Context<Self>) {
        if self.updates.step == Step::Running {
            return;
        }
        let was = self.updates.step.clone();
        self.note("looking for a new version…");
        released::say("Looking for a new version…");
        self.updates.goes(Step::Running, cx);
        crate::frames::notify(cx);
        Updates::watch_progress(cx);
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().off(move || released::look(updater, true, true)).await;
            this.update(cx, |this, cx| match found {
                Ok(found) => {
                    this.answer(match &found {
                        Found::Nothing => format!("{} is the newest version", updater.running()),
                        Found::Offer(offer) => format!("{} is out", offer.version),
                        Found::Ready { version, .. } => format!("{version} is ready — restart to run it"),
                    });
                    this.updates.found(found, cx);
                }
                Err(e) => {
                    this.updates.goes(was, cx);
                    released::say(format!("The last look did not get through: {e:#}"));
                    this.fail(format!("looking for a new version: {e:#}"));
                    crate::frames::notify(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn restart_to_update(&mut self, cx: &mut Context<Self>) {
        if self.may_leave(cx) {
            self.updates.restart_for_update(cx);
        }
    }

    pub(crate) fn pick_auto_update(&mut self, on: bool, cx: &mut Context<Self>) {
        let wrote = murdock_core::config::Config::write_auto_update(on);
        if let Ok(cfg) = murdock_core::config::Config::load() {
            released::load_auto(&cfg.ui);
        }
        let said = format!("automatic updates {}", if on { "on" } else { "off" });
        self.after_config_write(wrote, said, cx);
    }

    pub(crate) fn pick_updates_from_checkout(&mut self, on: bool, cx: &mut Context<Self>) {
        let wrote = murdock_core::config::Config::write_updates_from_checkout(on);
        if let Ok(cfg) = murdock_core::config::Config::load() {
            released::load_auto(&cfg.ui);
        }
        let said = format!("updates come from {}", if on { "the checkout" } else { "releases" });
        self.after_config_write(wrote, said, cx);
    }

    pub(crate) fn check_updates_now(&mut self, cx: &mut Context<Self>) {
        if let Ok(updater) = released::updater() {
            return self.look_for_release(updater, cx);
        }
        let source = update::source().filter(|_| released::from_checkout());
        let Some((checkout, built)) = source else {
            self.answer(match released::updater() {
                Err(why) if murdock_core::update::built::RELEASE => why.to_string(),
                _ if !released::from_checkout() => {
                    "updates come from releases, and this build is from a checkout".to_string()
                }
                _ => "this build has no source checkout to update from".to_string(),
            });
            crate::frames::notify(cx);
            return;
        };
        let built = self.updates.built.clone().unwrap_or(built);
        self.note("checking for updates…");
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().off(move || update::behind(&checkout, &built)).await;
            this.update(cx, |this, cx| {
                match found {
                    Ok(behind) if behind.is_empty() => this.answer("up to date"),
                    Ok(behind) => {
                        let n = behind.len();
                        if this.updates.built.is_none() || this.updates.newer {
                            this.updates.behind = behind;
                        }
                        // Where something else stands in the corner, the button is not there to be named.
                        let place = match this.corner_free() {
                            true => " — the button for it is in the bottom left corner",
                            false => "",
                        };
                        this.answer(format!("{n} new commit{}{place}", murdock_core::text::plural(n)));
                    }
                    Err(e) => this.fail(format!("checking for updates: {e:#}")),
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn an_icon_gives_way_only_to_another_that_was_there(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut updates = Updates::default();
            updates.goes(Step::Restart, cx);
            assert!(updates.swap.is_none(), "found ready: the button comes with its icon");

            let behind = vec![Commit { sha: "72e4ffd".into(), subject: "One more".into() }];
            let mut updates = Updates { behind, ..Default::default() };
            updates.goes(Step::Running, cx);
            assert!(updates.swap.is_none(), "it stays the download");
            updates.goes(Step::Restart, cx);
            assert_eq!((updates.swap.map(|(from, _)| from), updates.swaps), (Some(Icon::Pull), 1));
            updates.goes(Step::Restarting, cx);
            assert_eq!(updates.swaps, 1);
        });
    }

    #[test]
    fn what_was_looked_for_before_does_not_stop_a_download() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            let (main, cx, ..) = crate::app::detail::read::follows_writes::page_up(cx);
            main.update(cx, |m, cx| {
                m.updates.goes(Step::Running, cx);
                m.updates.looked(Ok(Found::Nothing), true, cx);
                assert!(m.updates.step == Step::Running, "the ring stays while it loads");
                m.updates.goes(Step::Offer, cx);
            });
        });
    }

    #[test]
    fn a_failure_says_why() {
        let step = Step::Failed(vec!["the disk is full".into()]);
        let (head, why) = Updates { step, ..Default::default() }.tells();
        assert!(head.contains("try again"), "{head}");
        assert_eq!(why, ["the disk is full"]);
    }
}
