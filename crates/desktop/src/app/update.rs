use super::{Main, toasts::ToastAct};
use crate::off::Off;
use crate::{
    hover::Hover,
    icon::Icon,
    ring::{self, Filling},
    select, settings,
    theme::Theme,
    typo::{Role, Typeset},
    ui::{Button, Tone, button, control_row, hover_card},
};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, Div, FocusHandle, SharedString, Window, div, px};
use std::process::{Child, ExitStatus};
use std::{path::PathBuf, sync::Arc, time::Duration, time::Instant};

use crate::released::{self, Found};
use crate::update::{self, Commit};
use murdock_core::update::{News, Updater};
use murdock_kit::dialog;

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
    pub(super) behind: Arc<[Commit]>,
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

    /// The button in this step: one box and one icon in its middle whatever the step, and what it says is its card.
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

    /// Whether this app is updated from its checkout.
    fn by_checkout() -> bool {
        released::updater().is_err() && released::from_checkout()
    }

    fn has_button(&self) -> bool {
        (released::updater().is_ok() || Self::by_checkout()) && self.on_offer()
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
                            this.updates.behind = behind.into();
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
    pub(super) fn update_button(
        &self,
        at: &UpdateCard,
        t: &Theme,
        cx: &mut Context<Main>,
    ) -> Option<AnyElement> {
        if !self.has_button() {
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
        let says = self.says();
        let way = way.spoken(says.head.to_string()).focus(&at.keys[0]);
        let place = div().id("new-version-card").child(at.hover.owner(0, ringed(way, ring)));
        if at.hover.drawn(cx).is_none() {
            return Some(place.into_any_element());
        }
        // Not one on its way out.
        if at.hover.up().is_some() {
            dialog::card_of(&at.keys[0], &at.keys[1]);
        }
        let more = cx.listener(|this, _: &ClickEvent, window, cx| this.open_updates(window, cx));
        let body = select::page(select::column::card("new-version"), says.draw(t, &at.keys[1], more));
        Some(place.child(hover_card(t, &at.hover, None, "update-card", body)).into_any_element())
    }

    /// The commits that wait, in an app that is updated from its checkout.
    pub(super) fn commits(&self) -> Arc<[Commit]> {
        match Self::by_checkout() {
            true => self.behind.clone(),
            false => Arc::default(),
        }
    }

    fn says(&self) -> Says {
        match &self.release {
            Some((version, news)) if !matches!(self.step, Step::Failed(_)) => self.of_release(version, news),
            _ => self.of_checkout(),
        }
    }

    fn of_release(&self, version: &semver::Version, news: &[News]) -> Says {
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
        Says { head: head.into(), about: vec![about.into()], waits: Waits::News(news.to_vec()) }
    }

    /// Where no release is known: what the button does, and the commits, or why it stopped.
    fn of_checkout(&self) -> Says {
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
                return Says {
                    head: "The update stopped; click to try again".into(),
                    about: why.iter().map(Into::into).collect(),
                    waits: Waits::Commits(Arc::default()),
                };
            }
        };
        Says { head: head.into(), about: Vec::new(), waits: Waits::Commits(self.behind.clone()) }
    }
}

/// The ring over the button, round the middle of it.
pub(super) fn ringed(way: Button, ring: Option<impl IntoElement>) -> Div {
    let over = ring.map(|ring| {
        div().absolute().inset_0().flex().items_center().justify_center().child(ring.into_any_element())
    });
    div().relative().child(way).children(over)
}

/// What the button's card says.
pub(super) struct Says {
    pub(super) head: SharedString,
    pub(super) about: Vec<SharedString>,
    pub(super) waits: Waits,
}

pub(super) enum Waits {
    News(Vec<News>),
    Commits(Arc<[Commit]>),
}

impl Waits {
    fn len(&self) -> usize {
        match self {
            Waits::News(news) => news.iter().map(|n| n.notes.len()).sum(),
            Waits::Commits(commits) => commits.len(),
        }
    }

    /// The first `LISTED` of them.
    fn first(&self, t: &Theme) -> Vec<Div> {
        let news = match self {
            Waits::Commits(commits) if commits.is_empty() => return Vec::new(),
            Waits::Commits(commits) => {
                return vec![settings::commits(t, &commits[..commits.len().min(LISTED)])];
            }
            Waits::News(news) => news,
        };
        let (mut left, mut versions) = (LISTED, Vec::new());
        for n in news {
            if left == 0 {
                break;
            }
            let name = (news.len() > 1).then(|| n.version.to_string());
            versions.push(settings::notes(t, name, &n.notes[..n.notes.len().min(left)]));
            left = left.saturating_sub(n.notes.len());
        }
        versions
    }
}

// grid: wide enough that a note is one line or two.
const CARD_W: f32 = 380.;

impl Says {
    /// `keys` is the keyboard's place on what opens the rest.
    pub(super) fn draw(
        &self,
        t: &Theme,
        keys: &FocusHandle,
        more: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let rest = self.waits.len().saturating_sub(LISTED);
        let words = format!("{rest} more");
        let link = div()
            .id("update-more")
            .debug_selector(|| "update-more".into())
            .role(gpui::Role::Link)
            .aria_label(words.clone())
            .cursor_pointer()
            .typeset(t, Role::Small)
            .text_color(t.text_accent)
            .hover(|s| s.underline());
        let link = control_row(t, link)
            .named(gpui::Role::Link, Some(words.clone().into()))
            .focus(keys)
            .on_click(more)
            .child(words);
        let about = self.about.iter().cloned();
        let about = about.map(|a| div().typeset(t, Role::SmallMuted).child(select::read(a)));
        div()
            // A few words alone are as wide as they are.
            .when(self.waits.len() + self.about.len() > 0, |d| d.w(px(CARD_W)))
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().typeset(t, Role::Label).child(select::read(self.head.clone())))
                    .children(about),
            )
            .children(self.waits.first(t))
            // In a row of its own, so it is no wider than its words.
            .children((rest > 0).then(|| div().flex().child(link)))
    }
}

/// Where the card of the button stands with the pointer and the keyboard.
pub(super) struct UpdateCard {
    hover: Hover,
    /// The keyboard's places: on the button, and on what opens the rest.
    keys: [FocusHandle; 2],
    stood_on: bool,
}

impl UpdateCard {
    pub(super) fn new(cx: &App) -> Self {
        Self { hover: Hover::at_rest(), keys: [cx.focus_handle(), cx.focus_handle()], stood_on: false }
    }

    /// Whether it was up.
    pub(super) fn shut(&self, cx: &App) -> bool {
        self.hover.shut(cx)
    }
}

impl Main {
    /// The card is up while the keyboard is on its button or in it, and goes with the button. The keyboard in a card
    /// that closed goes to the button.
    pub(super) fn update_card_follows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_button = self.has_corner() && self.updates.has_button();
        let UpdateCard { hover, keys: [button, more], stood_on } = &mut self.update_card;
        let on = button.is_focused(window) || more.is_focused(window);
        let was = std::mem::replace(stood_on, on);
        if !has_button || was && !on {
            hover.shut(cx);
        } else if on && !was && hover.up().is_none() {
            hover.asked(0, cx);
        } else if more.is_focused(window) && hover.up().is_none() {
            window.focus(button, cx);
        }
    }

    /// Settings at Updates, where all that waits is.
    pub(super) fn open_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_card.shut(cx);
        self.open_settings(None, window, cx);
        self.show_settings(settings::Section::Updates, cx);
    }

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
                            this.updates.behind = behind.into();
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
    use gpui::Modifiers;

    #[gpui::test]
    fn an_icon_gives_way_only_to_another_that_was_there(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut updates = Updates::default();
            updates.goes(Step::Restart, cx);
            assert!(updates.swap.is_none(), "found ready: the button comes with its icon");

            let behind = vec![Commit { sha: "72e4ffd".into(), subject: "One more".into() }].into();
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

    const N: usize = 300;

    type Win<'a> = (gpui::Entity<Main>, &'a mut gpui::VisualTestContext);

    /// The list, with so many commits on main that this build has not.
    fn behind(test: impl FnOnce(Win) + Send) {
        crate::app::keyboard::tests::as_the_window(|cx| {
            let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
            let commit = |n: usize| Commit { sha: format!("{n:07x}"), subject: format!("Change {n}.") };
            cx.update(|_, cx| {
                cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())))
            });
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                m.switch_tab(None, cx);
                m.updates.behind = (0..N).map(commit).collect();
                window.focus(&m.focus.clone(), cx);
                crate::frames::notify(cx);
            });
            cx.simulate_resize(gpui::size(px(1440.), px(900.)));
            cx.run_until_parked();
            test((main, cx));
        });
    }

    fn at(cx: &mut gpui::VisualTestContext, what: &'static str) -> Option<gpui::Bounds<gpui::Pixels>> {
        cx.debug_bounds(what)
    }

    fn later(main: &gpui::Entity<Main>, cx: &mut gpui::VisualTestContext, ms: u64) {
        cx.executor().advance_clock(Duration::from_millis(ms));
        main.update(cx, |_, cx| crate::frames::notify(cx));
        cx.run_until_parked();
    }

    fn on_updates(main: &gpui::Entity<Main>, cx: &gpui::VisualTestContext) -> bool {
        main.read_with(cx, |m, _| {
            m.settings.as_ref().is_some_and(|s| s.section == settings::Section::Updates)
        })
    }

    const NEW: &str = "button new-version";
    const CARD: &str = "update-card";
    const MORE: &str = "update-more";

    /// Slowly and at once the pointer comes from the button to the card, which stays while it is there.
    #[test]
    fn the_pointer_goes_onto_the_card_and_presses_the_rest() {
        behind(|(main, cx)| {
            let none = Modifiers::none();
            let new = at(cx, NEW).expect("the button");
            for steps in [1, 40] {
                cx.simulate_mouse_move(new.center(), None, none);
                later(&main, cx, 1000);
                later(&main, cx, 1000);
                let (card, more) = (at(cx, CARD).expect("the card"), at(cx, MORE).expect("the rest"));
                assert!(card.bottom() <= new.top(), "it covers the button");
                assert_eq!(at(cx, NEW), Some(new), "the button moved");
                let way = more.center() - new.center();
                for step in 1..=steps {
                    cx.simulate_mouse_move(new.center() + way * (step as f32 / steps as f32), None, none);
                    later(&main, cx, 50);
                    assert!(at(cx, CARD).is_some(), "gone at step {step} of {steps}");
                }
                later(&main, cx, 5000);
                assert_eq!(at(cx, CARD), Some(card), "it stays while the pointer is on it");
                if steps == 1 {
                    cx.simulate_mouse_move(gpui::point(px(900.), px(100.)), None, none);
                    later(&main, cx, 1000);
                    later(&main, cx, 1000);
                    assert!(at(cx, CARD).is_none(), "it goes with the pointer");
                }
            }
            let more = at(cx, MORE).expect("the rest").center();
            cx.simulate_click(more, none);
            cx.run_until_parked();
            assert!(on_updates(&main, cx) && at(cx, CARD).is_none());
            cx.simulate_keystrokes("escape");
            later(&main, cx, 1000);
            assert!(main.read_with(cx, |m, _| m.at_home()), "back to where they were");
            assert!(at(cx, CARD).is_none(), "and the card does not come back by itself");
        });
    }

    #[test]
    fn tab_goes_into_the_card_and_on() {
        behind(|(main, cx)| {
            let new = at(cx, NEW).expect("the button").center();
            let ring = |cx: &mut gpui::VisualTestContext| at(cx, "ring").map(|r| r.center());
            let tabs = |cx: &mut gpui::VisualTestContext, keys: &str| {
                cx.simulate_keystrokes(keys);
                later(&main, cx, 500);
                later(&main, cx, 500);
            };
            let goes = |cx: &mut gpui::VisualTestContext| {
                for _ in 0..60 {
                    if ring(cx) == Some(new) {
                        return;
                    }
                    tabs(cx, "tab");
                }
                panic!("Tab never comes to the button");
            };
            goes(cx);
            assert!(at(cx, CARD).is_some(), "the keyboard is on the button");
            tabs(cx, "tab");
            let more = at(cx, MORE).expect("the rest").center();
            assert_eq!(ring(cx), Some(more));
            tabs(cx, "shift-tab");
            assert_eq!(ring(cx), Some(new));
            tabs(cx, "tab tab");
            let on = ring(cx).expect("the next button");
            assert!(on != new && on != more && at(cx, CARD).is_none(), "on to the next, and the card goes");
            goes(cx);
            tabs(cx, "escape");
            assert!(at(cx, CARD).is_none() && ring(cx) == Some(new), "Esc closes the card alone");
            tabs(cx, "tab");
            goes(cx);
            tabs(cx, "tab escape");
            assert!(at(cx, CARD).is_none() && ring(cx) == Some(new), "and leaves the keyboard on its button");
            tabs(cx, "tab");
            goes(cx);
            cx.simulate_keystrokes("escape tab");
            later(&main, cx, 1000);
            assert_eq!(ring(cx), Some(on), "Tab passes a card on its way out");
            goes(cx);
            tabs(cx, "tab");
            main.update_in(cx, |m, _, cx| m.update_card.shut(cx));
            tabs(cx, "");
            assert_eq!(ring(cx), Some(new), "however it closes");
            main.update(cx, |m, cx| {
                m.update_card.hover.asked(0, cx);
                m.updates.behind = Arc::default();
                crate::frames::notify(cx);
            });
            later(&main, cx, 500);
            assert!(!main.update(cx, |m, cx| m.update_card.shut(cx)), "it goes with its button");
        });
    }

    #[test]
    fn enter_on_the_rest_opens_updates() {
        behind(|(main, cx)| {
            main.update_in(cx, |m, window, cx| window.focus(&m.update_card.keys[0], cx));
            later(&main, cx, 1000);
            let tabs = |cx: &mut gpui::VisualTestContext, keys: &str| {
                cx.simulate_keystrokes(keys);
                later(&main, cx, 500);
            };
            tabs(cx, "tab");
            tabs(cx, "enter");
            assert!(on_updates(&main, cx));
        });
    }

    #[test]
    fn settings_has_all_that_waits() {
        behind(|(main, cx)| {
            main.update_in(cx, |m, window, cx| m.open_updates(window, cx));
            cx.run_until_parked();
            let pane = at(cx, "row updates-waiting").expect("the list");
            cx.simulate_mouse_move(pane.origin + gpui::point(px(60.), px(20.)), None, Modifiers::none());
            main.update_in(cx, |m, window, cx| m.select_all(&crate::SelectAll, window, cx));
            let all = main.read_with(cx, |m, _| m.selected_text(select::column::WAITS)).expect("its text");
            let says = |n: usize| format!("{n:07x} Change {n}.");
            let lines: Vec<&str> = all.lines().filter(|l| l.contains(" Change ")).collect();
            assert_eq!(lines, (0..N).map(says).collect::<Vec<_>>(), "all, the newest first");

            let drawn = |cx: &mut gpui::VisualTestContext| -> Vec<usize> {
                (0..N).filter(|n| at(cx, format!("waits {n}").leak()).is_some()).collect()
            };
            let first = drawn(cx);
            assert!(first[0] == 0 && first.len() < 60, "only those in sight are drawn: {first:?}");
            let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-24. * N as f32)));
            let position = pane.origin + gpui::point(px(60.), px(20.));
            cx.simulate_event(gpui::ScrollEvent { position, delta: down, ..Default::default() });
            cx.run_until_parked();
            assert_eq!(drawn(cx).last(), Some(&(N - 1)), "down to the last");
        });
    }

    #[test]
    fn a_failure_says_why() {
        let step = Step::Failed(vec!["the disk is full".into()]);
        let says = Updates { step, ..Default::default() }.says();
        assert!(says.head.contains("try again"), "{}", says.head);
        assert_eq!(says.about, ["the disk is full"]);
    }
}
