//! Brings a person's setup over from their other computer, or sends it: what `core::remote::bring` does, on the
//! screen. Every call that asks a program, the network, the store or the disk is off the window's thread.

pub(super) mod screens;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use async_channel::{Receiver, Sender as Tell};
use gpui::{Context, Div, Window};
use murdock_core::brand::NAME;
use murdock_core::config::{Config, home_short};
use murdock_core::notice::{self, Tone};
use murdock_core::remote::bring::{
    Answers, Asked, Asking, Door, Ended, Found, Line, PORT, Plan, Sender, Setup, answers, find_clones,
    find_clones_in, goes_from_here, no_store_here, plan_here, save_here, setup_of_here,
};
use murdock_core::remote::tailnet::{Off as NoTailscale, Tailnet};
use murdock_core::text::{capital, count, plural};

use super::Main;
use crate::off::Off;
use crate::theme::Theme;
use crate::ui::{Modal, modal};
use screens::{Act, Computer, Missing, Place, Press};

/// How many folders with clones the last screen names.
const FOLDERS: usize = 4;

/// How often it is looked whether this computer still has the address it listens on.
const LOOKS_AGAIN: Duration = Duration::from_secs(60);

/// A computer of the person's, and where to ask it.
#[derive(Clone)]
struct Other {
    name: String,
    system: String,
    at: SocketAddr,
    answers: Answers,
}

/// What came, held in memory until it is saved.
struct Came {
    setup: Setup,
    plan: Plan,
    in_a_file: bool,
}

enum Stage {
    Looking,
    Computers,
    Missing(Missing),
    Waiting { number: String, stop: Arc<AtomicBool> },
    Over(Over),
    Already(Arc<Came>),
    Saving,
    Done { came: Vec<Line>, found: Option<Found>, setup: Arc<Came> },
}

enum Over {
    Ended(Ended),
    NotSaved(String),
}

/// The new computer's side, in the window of the first run.
pub(super) struct Bringing {
    stage: Stage,
    others: Vec<Other>,
    asked: Option<Other>,
    /// Of the newest thing that was started: an answer to an older one is dropped.
    turn: u64,
    /// Opened from the settings: it goes back there, not to the first step.
    alone: bool,
}

/// The side of the computer in use.
#[derive(Default)]
pub(super) struct Asks {
    door: Option<Arc<Door>>,
    card: murdock_kit::dialog::Held<Card>,
    tell: Option<Tell<Heard>>,
    looking: bool,
    again: bool,
    /// Whether the settings let it listen, and whether there is no account, as last looked at.
    set: Option<(bool, bool)>,
    connecting: bool,
    connects_again: bool,
}

impl Asks {
    pub(super) fn sweep(&mut self, leaves: bool) {
        self.card.sweep(leaves);
    }
}

struct Card {
    asked: Asked,
    goes: Vec<screens::Line>,
    since: Instant,
}

/// It comes up by itself, maybe under a pointer that was about to press something else.
const NO_YES_BEFORE: Duration = Duration::from_millis(800);

/// How often it is looked whether what the card asks still stands.
const STANDS: Duration = Duration::from_secs(2);

enum Heard {
    Changed,
    Sent(String, Result<()>),
}

struct FromHere(Tell<Heard>);

impl Sender for FromHere {
    fn setup(&self) -> Result<Setup> {
        setup_of_here(crate::theme::user::dir().as_deref())
    }

    fn changed(&self) {
        let _ = self.0.try_send(Heard::Changed);
    }

    fn sent(&self, to: &str, read: Result<()>) {
        let _ = self.0.try_send(Heard::Sent(to.to_string(), read));
    }
}

/// Never less than what goes: what is not read now is asked for again after the yes.
fn unread(e: &anyhow::Error) -> Line {
    let about = format!("Not read just now: {e:#}. Send asks for all of them again, and sends what it gets");
    Line { what: "Accounts".into(), about }
}

fn drawn(lines: &[Line]) -> Vec<screens::Line> {
    lines
        .iter()
        .map(|l| screens::Line { what: l.what.clone().into(), about: l.about.clone().into() })
        .collect()
}

fn look() -> Result<Vec<Other>, Missing> {
    let tailnet = Tailnet::here().ok_or(Missing::NoTailscale)?;
    let others = tailnet.computers().map_err(|off| match off {
        NoTailscale::NotInstalled => Missing::NoTailscale,
        NoTailscale::Silent => Missing::TailscaleOff,
        NoTailscale::Tagged => Missing::Tagged,
    })?;
    let mut all: Vec<Other> = std::thread::scope(|s| {
        let asked: Vec<_> = others
            .others
            .into_iter()
            .map(|c| {
                murdock_core::work::spawn_scoped(s, "bring", move || {
                    let at = SocketAddr::new(c.address, PORT);
                    Other { name: c.name, system: capital(&c.system), at, answers: answers(at) }
                })
            })
            .collect();
        asked.into_iter().filter_map(|a| a.join().ok()).collect()
    });
    all.sort_by_key(|c| (c.answers == Answers::No, c.name.clone()));
    if all.is_empty() { Err(Missing::NobodyAnswers) } else { Ok(all) }
}

impl Asks {
    pub(super) fn is_up(&self) -> bool {
        self.card.is_some()
    }
}

impl Main {
    pub(super) fn keep_door(&mut self, cx: &mut Context<Self>) {
        let (tell, heard) = async_channel::unbounded();
        self.asks.tell = Some(tell);
        self.hear_asks(heard, cx);
        cx.spawn(async move |this, cx| {
            while this.update(cx, |this, cx| this.look_at_door(cx)).is_ok() {
                cx.background_executor().timer(LOOKS_AGAIN).await;
            }
        })
        .detach();
    }

    /// The settings are others: whether to listen may be too.
    pub(super) fn door_as_set(&mut self, cx: &mut Context<Self>) {
        let now = (self.prefs.sends_setup(), self.prefs.connections().is_empty());
        if self.asks.set != Some(now) {
            self.asks.set = Some(now);
            self.look_at_door(cx);
        }
    }

    /// Opens, keeps or shuts the listener. One look at a time, or two would open it over each other.
    fn look_at_door(&mut self, cx: &mut Context<Self>) {
        let Some(tell) = self.asks.tell.clone() else { return };
        if std::mem::replace(&mut self.asks.looking, true) {
            self.asks.again = true;
            return;
        }
        let place = cx.background_executor().off(|| Door::place(&Config::load().ok()?).ok());
        cx.spawn(async move |this, cx| {
            let place = place.await;
            let Ok(had) = this.update(cx, |this, _| {
                let stands = |d: &Arc<Door>| place.as_ref().is_some_and(|(_, me)| d.stands(me));
                (!this.asks.door.as_ref().is_some_and(stands)).then(|| this.asks.door.take())
            }) else {
                return;
            };
            if let Some(had) = had {
                let open = move || {
                    drop(had);
                    let (tailnet, me) = place?;
                    Door::at(PORT, tailnet, me, Box::new(FromHere(tell))).ok().map(Arc::new)
                };
                let door = cx.background_executor().off(open).await;
                let _ = this.update(cx, |this, _| this.asks.door = door);
            }
            let _ = this.update(cx, |this, cx| {
                this.asks.looking = false;
                this.read_ask(cx);
                if std::mem::take(&mut this.asks.again) {
                    this.look_at_door(cx);
                }
            });
        })
        .detach();
    }

    fn hear_asks(&mut self, heard: Receiver<Heard>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Ok(said) = heard.recv().await {
                let gone = this.update(cx, |this, cx| {
                    match said {
                        Heard::Changed => this.read_ask(cx),
                        Heard::Sent(to, read) => {
                            // Past the log, which holds nothing of an ask.
                            let (tone, says) = match read {
                                Ok(()) => (Tone::Success, format!("Your setup went to {to}")),
                                Err(e) => {
                                    let why = format!("Nothing went to {to}: {e:#}");
                                    (Tone::Warning, why)
                                }
                            };
                            this.notices.tell(tone, &says, notice::split(&says), None, None);
                        }
                    }
                    crate::frames::notify(cx);
                });
                if gone.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Shows the ask that stands, or takes away one that is over.
    fn read_ask(&mut self, cx: &mut Context<Self>) {
        let asked = self.asks.door.as_ref().and_then(|d| d.asked());
        if asked.as_ref() == self.asks.card.as_ref().map(|c| &c.asked) {
            return;
        }
        self.asks.card.shut();
        crate::frames::notify(cx);
        let Some(asked) = asked else { return };
        let goes = cx.background_executor().off(goes_from_here);
        cx.spawn(async move |this, cx| {
            let goes = goes.await;
            let up = this.update(cx, |this, cx| {
                let stands = this.asks.door.as_ref().and_then(|d| d.asked());
                if stands.as_ref() == Some(&asked) {
                    let goes = goes.unwrap_or_else(|e| vec![unread(&e)]);
                    this.asks.card.open(Card { asked, goes: drawn(&goes), since: Instant::now() });
                    crate::frames::notify(cx);
                }
            });
            if up.is_err() {
                return;
            }
            // It ends without a word where the other computer gives up or the time is over.
            let mut shown = true;
            while shown {
                cx.background_executor().timer(STANDS).await;
                let still = this.update(cx, |this, cx| {
                    this.read_ask(cx);
                    this.asks.is_up()
                });
                shown = still.unwrap_or(false);
            }
        })
        .detach();
    }

    pub(super) fn brings(&self) -> bool {
        self.onboarding.as_ref().is_some_and(|o| o.bring.is_some())
    }

    pub(super) fn answer_ask(&mut self, yes: bool, cx: &mut Context<Self>) {
        if yes && self.asks.card.as_ref().is_some_and(|c| c.since.elapsed() < NO_YES_BEFORE) {
            return;
        }
        let Some(asked) = self.asks.card.shut().map(|card| card.asked.clone()) else { return };
        crate::frames::notify(cx);
        let said = self.asks.door.as_ref().is_some_and(|d| d.say(asked.id, yes));
        if !said {
            self.say(format!("{} does not ask any more", asked.from));
        }
    }

    pub(super) fn asked_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let Card { asked, goes, .. } = self.asks.card.drawn()?;
        let me = cx.weak_entity();
        let press: Press = std::rc::Rc::new(move |act, _, cx| {
            me.update(cx, |this, cx| this.answer_ask(act == Act::Send, cx)).ok();
        });
        let card = screens::ask(t, &asked.from, &asked.number, goes, &press);
        Some(modal(t, card, crate::layer::INTERRUPT))
    }

    pub(crate) fn pick_sends_setup(&mut self, on: bool, cx: &mut Context<Self>) {
        let said =
            format!("your other computers asking for this one's setup {}", if on { "on" } else { "off" });
        let shows = move |cfg: &mut Config| cfg.sends_setup = (!on).then_some(false);
        self.save_setting(said, shows, move || Config::write_sends_setup(on), cx, |_, _| {});
    }

    /// From the settings, where something may be set up already.
    pub(crate) fn open_bring(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_onboarding(window, cx);
        self.bring_look(true, cx);
    }

    fn bring_look(&mut self, alone: bool, cx: &mut Context<Self>) {
        let Some(o) = self.onboarding.as_mut() else { return };
        let alone = alone || o.bring.as_ref().is_some_and(|b| b.alone);
        let bringing = Bringing { stage: Stage::Looking, others: Vec::new(), asked: None, turn: 0, alone };
        o.bring = Some(bringing);
        self.bring_off(cx, look, |this, found, _| {
            let Some(b) = this.bringing() else { return };
            match found {
                Ok(all) => (b.others, b.stage) = (all, Stage::Computers),
                Err(why) => b.stage = Stage::Missing(why),
            }
        });
    }

    fn bringing(&mut self) -> Option<&mut Bringing> {
        self.onboarding.as_mut()?.bring.as_mut()
    }

    /// Runs `work` off the window's thread, and `then` only if nothing else was started or left meanwhile.
    fn bring_off<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        static TURN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let turn = TURN.fetch_add(1, Ordering::Relaxed);
        let Some(b) = self.bringing() else { return };
        b.turn = turn;
        crate::frames::notify(cx);
        let done = cx.background_executor().off(work);
        cx.spawn(async move |this, cx| {
            let out = done.await;
            this.update(cx, |this, cx| {
                if this.bringing().is_some_and(|b| b.turn == turn) {
                    then(this, out, cx);
                    crate::frames::notify(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn bring_ask(&mut self, other: Other, cx: &mut Context<Self>) {
        let Some(b) = self.bringing() else { return };
        let asking = Asking::of(other.at);
        let stop = Arc::new(AtomicBool::new(false));
        b.stage = Stage::Waiting { number: asking.number.clone(), stop: stop.clone() };
        b.asked = Some(other);
        let wait = move || {
            let setup = asking.knock().and_then(|()| asking.wait(|| stop.load(Ordering::Relaxed)));
            setup.map(|setup| {
                let plan = plan_here(&setup, &crate::editor::is_here)?;
                let in_a_file = no_store_here() && plan.keeps_tokens();
                Ok::<_, anyhow::Error>(Came { setup, plan, in_a_file })
            })
        };
        self.bring_off(cx, wait, |this, came, cx| {
            let over = match came {
                Ok(Ok(came)) if came.plan.asks() || came.in_a_file => {
                    if let Some(b) = this.bringing() {
                        b.stage = Stage::Already(Arc::new(came));
                    }
                    return;
                }
                Ok(Ok(came)) => return this.bring_save(Arc::new(came), cx),
                Ok(Err(e)) => Over::NotSaved(format!("{e:#}")),
                Err(ended) => Over::Ended(ended),
            };
            if let Some(b) = this.bringing() {
                b.stage = Stage::Over(over);
            }
        });
    }

    fn bring_save(&mut self, came: Arc<Came>, cx: &mut Context<Self>) {
        let Some(b) = self.bringing() else { return };
        b.stage = Stage::Saving;
        let save = {
            let came = came.clone();
            move || {
                let themes = crate::theme::user::dir();
                save_here(&came.setup, &came.plan, themes.as_deref(), &crate::editor::is_here)?;
                crate::theme::user::reload();
                let mut lines = came.plan.came();
                lines.extend(came.plan.not_here());
                Ok::<_, anyhow::Error>((Config::load()?, lines))
            }
        };
        self.bring_off(cx, save, move |this, saved, cx| {
            let (config, mut lines) = match saved {
                Ok(saved) => saved,
                Err(e) => {
                    if let Some(b) = this.bringing() {
                        b.stage = Stage::Over(Over::NotSaved(format!("{e:#}")));
                    }
                    return;
                }
            };
            super::onboarding::remember();
            let keys = this.prefs.keys != config.keys;
            this.settings_came(config, cx);
            if keys {
                let about = format!("Yours once {NAME} is opened again");
                lines.push(Line { what: "Shortcuts".into(), about });
            }
            let repos = came.setup.repositories();
            if let Some(b) = this.bringing() {
                b.stage = Stage::Done { came: lines, found: None, setup: came };
            }
            this.reconnect_in_turn(cx);
            this.bring_find(cx, move || find_clones(&repos));
        });
    }

    /// Two at once would both make the store of a repository that has no clone, and one would fail at it.
    fn reconnect_in_turn(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.asks.connecting, true) {
            self.asks.connects_again = true;
            return;
        }
        self.reconnect(cx, |this, _, cx| {
            this.asks.connecting = false;
            if std::mem::take(&mut this.asks.connects_again) {
                this.reconnect_in_turn(cx);
            }
        });
    }

    /// What is found counts even where the page was left meanwhile.
    fn bring_find(&mut self, cx: &mut Context<Self>, find: impl FnOnce() -> Result<Found> + Send + 'static) {
        let found = cx.background_executor().off(find);
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| this.bring_found(found, cx)).ok();
        })
        .detach();
    }

    fn settings_came(&mut self, config: Config, cx: &mut Context<Self>) {
        if std::env::var_os("MURDOCK_THEME").is_none()
            && let Some(id) = &config.ui.theme
        {
            crate::theme::pick(id);
        }
        crate::editor::load(&config.ui);
        self.take_config(config, cx);
        cx.refresh_windows();
    }

    fn bring_found(&mut self, found: Result<Found>, cx: &mut Context<Self>) {
        let failed = found.as_ref().err().map(|e| format!("The clones here were not joined: {e:#}"));
        let some = found.as_ref().is_ok_and(|f| !f.folders.is_empty());
        if let Some(Bringing { stage: Stage::Done { found: shown, .. }, .. }) = self.bringing() {
            *shown = Some(found.unwrap_or_default());
        }
        if let Some(why) = failed {
            self.fail(why);
        }
        if some {
            self.reconnect_in_turn(cx);
        }
        crate::frames::notify(cx);
    }

    fn bring_folder(&mut self, cx: &mut Context<Self>) {
        self.ask_folder("Look here", "", cx, |this, folder: Option<PathBuf>, cx| {
            let Some(folder) = folder else { return };
            let Some(Bringing { stage: Stage::Done { setup, found, .. }, .. }) = this.bringing() else {
                return;
            };
            let repos = setup.setup.repositories();
            *found = None;
            this.bring_find(cx, move || find_clones_in(&folder, &repos));
        });
    }

    /// Leaves a wait first, which takes the card away on the other computer.
    pub(super) fn drop_bringing(&mut self) {
        let left = self.onboarding.as_mut().and_then(|o| o.bring.take());
        if let Some(Bringing { stage: Stage::Waiting { stop, .. }, .. }) = left {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn bring_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.bringing() else { return };
        match &b.stage {
            Stage::Waiting { stop, .. } => {
                stop.store(true, Ordering::Relaxed);
                b.stage = Stage::Computers;
                b.turn = 0;
            }
            Stage::Over(_) => b.stage = Stage::Computers,
            // The file may be half way: it ends by itself.
            Stage::Saving => {}
            Stage::Done { .. } => return self.close_onboarding(cx),
            _ if b.alone => {
                self.open_settings(None, window, cx);
                return self.show_settings(crate::settings::Section::Connection, cx);
            }
            _ => self.drop_bringing(),
        }
        crate::frames::notify(cx);
    }

    fn bring_act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.bringing() else { return };
        match act {
            Act::Look => self.bring_look(false, cx),
            Act::Ask(ix) => {
                if let Some(other) = b.others.get(ix).cloned() {
                    self.bring_ask(other, cx);
                }
            }
            Act::Again => {
                if let Some(other) = b.asked.clone() {
                    self.bring_ask(other, cx);
                }
            }
            Act::Back => self.bring_back(window, cx),
            Act::Folder => self.bring_folder(cx),
            Act::Open => self.close_onboarding(cx),
            Act::Take => {
                if let Stage::Already(came) = &b.stage {
                    let came = came.clone();
                    self.bring_save(came, cx);
                }
            }
            Act::Send | Act::Refuse => {}
        }
    }

    pub(super) fn bring_press(&self, cx: &mut Context<Self>) -> Press {
        let me = cx.weak_entity();
        std::rc::Rc::new(move |act, window, cx| {
            me.update(cx, |this, cx| match this.bringing().is_some() {
                true => this.bring_act(act, window, cx),
                false => this.bring_look(false, cx),
            })
            .ok();
        })
    }

    pub(super) fn bring_page(&self, b: &Bringing, t: &Theme, cx: &mut Context<Self>) -> Div {
        let press = self.bring_press(cx);
        let from = b.asked.as_ref().map_or("", |c| c.name.as_str());
        match &b.stage {
            Stage::Looking => screens::busy(t, "Looking for your computers", Some(&press)),
            Stage::Computers => {
                let all: Vec<Computer> = b.others.iter().map(computer).collect();
                screens::computers(t, &all, &press)
            }
            Stage::Missing(why) => screens::none(t, *why, &press),
            Stage::Waiting { number, .. } => screens::waiting(t, from, number, &press),
            Stage::Over(Over::Ended(why)) => {
                let (title, about) = ended(*why, from);
                screens::over(t, title, about, &press)
            }
            Stage::Over(Over::NotSaved(why)) => {
                screens::over(t, "Nothing was saved".into(), why.clone(), &press)
            }
            Stage::Already(came) if !came.plan.asks() => screens::no_store(t, from, &press),
            Stage::Already(came) => {
                let p = &came.plan;
                let parts = [&p.runs, &p.adds, &p.changes, &p.stays].map(|of| drawn(of));
                screens::already(t, from, &parts, p.is_set_up(), came.in_a_file, &press)
            }
            Stage::Saving => screens::busy(t, "Saving what came", None),
            Stage::Done { came, found, .. } => {
                let (places, rest) = found.as_ref().map(folders).unwrap_or_default();
                screens::done(t, from, &drawn(came), &places, found.is_none(), rest.map(Into::into), &press)
            }
        }
    }
}

fn computer(c: &Other) -> Computer {
    let system = match c.answers {
        Answers::Yes => c.system.clone(),
        Answers::No => format!("{} · {NAME} is not open there", c.system),
        Answers::OtherVersion => format!("{} · another version of {NAME}: update both", c.system),
    };
    Computer { name: c.name.clone().into(), system: system.into(), open: c.answers == Answers::Yes }
}

/// What a person reads when an ask ended, and what to do.
pub(super) fn ended(why: Ended, name: &str) -> (String, String) {
    let about = match why {
        Ended::No => "Nothing came over, and nothing changed here.".to_string(),
        Ended::Nobody => format!("It waits five minutes for a yes. Ask again when you are at {name}."),
        Ended::Busy => format!("Look at {name}. After three without a yes it takes none for ten minutes."),
        Ended::OtherVersion => "The two speak differently until both are of one version.".to_string(),
        Ended::Unreadable => format!("Look at {name}: it says why."),
        Ended::Lost => "Ask again, and say yes there once more.".to_string(),
        Ended::Away => "With Tailscale on, on both.".to_string(),
        Ended::Stopped => String::new(),
    };
    (why.says(name), about)
}

/// The folders on the last screen, and the line under them.
fn folders(found: &Found) -> (Vec<Place>, Option<String>) {
    let clones = |n: usize| format!("{n} clone{}", plural(n));
    let places = found
        .folders
        .iter()
        .take(FOLDERS)
        .map(|(folder, n)| {
            let at = match home_short(folder) {
                home if home == "~" => "Your home folder".to_string(),
                at => at,
            };
            Place { folder: at.into(), clones: clones(*n).into() }
        })
        .collect();
    let more = found.folders.get(FOLDERS..).unwrap_or_default();
    let more_clones: usize = more.iter().map(|(_, n)| n).sum();
    let mut rest = Vec::new();
    if more_clones > 0 {
        rest.push(format!("And {more_clones} in {} more folder{}.", count(more.len()), plural(more.len())));
    }
    match found.without {
        0 => {}
        1 => rest.push(
            "One repository has no clone here. You read it from the host, and can clone it when you need it."
                .to_string(),
        ),
        n => rest.push(format!(
            "{} repositories have no clone here. You read them from the host, and can clone one when you need it.",
            capital(&count(n))
        )),
    }
    (places, (!rest.is_empty()).then(|| rest.join(" ")))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::sync::atomic::AtomicUsize;

    fn up(cx: &mut TestAppContext) -> (Entity<Main>, &mut VisualTestContext) {
        cx.update(crate::field::init);
        let (main, cx) = cx.add_window_view(Main::new);
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        cx.run_until_parked();
        (main, cx)
    }

    struct Counts(Arc<AtomicUsize>);

    impl Sender for Counts {
        fn setup(&self) -> Result<Setup> {
            self.0.fetch_add(1, Ordering::SeqCst);
            anyhow::bail!("made up")
        }
    }

    /// A door on this computer's loopback, and a made-up Tailscale that calls every caller the same person.
    fn a_door(dir: &std::path::Path, read: &Arc<AtomicUsize>) -> Arc<Door> {
        let at = dir.join("tailscale");
        let status = r#"{"BackendState":"Running","Self":{"UserID":1,"DNSName":"desk.tail0.ts.net.","OS":"linux","TailscaleIPs":["127.0.77.2"],"Online":true},"Peer":{}}"#;
        let whois = r#"{"Node":{"User":1,"Name":"mac.tail0.ts.net."},"UserProfile":{"ID":1}}"#;
        let script =
            format!("#!/bin/sh\ncase $1 in status) echo '{status}' ;; whois) echo '{whois}' ;; esac\n");
        crate::app::artifact_page::program::write::write_program(&at, &script);
        let tailnet = Tailnet::asks(at);
        let me = tailnet.me().unwrap();
        Arc::new(Door::at(0, tailnet, me, Box::new(Counts(read.clone()))).unwrap())
    }

    #[gpui::test]
    fn only_the_send_button_sends_and_not_as_the_card_comes_up(cx: &mut TestAppContext) {
        let (main, cx) = up(cx);
        for (press, sends) in [("escape", false), ("enter", false), ("send", true)] {
            let (dir, read) = (tempfile::tempdir().unwrap(), Arc::new(AtomicUsize::new(0)));
            let door = a_door(dir.path(), &read);
            let asking = Asking::of(door.addr());
            asking.knock().unwrap();
            main.update(cx, |m, _| {
                let asked = door.asked().unwrap();
                assert_eq!((asked.from.as_str(), &asked.number), ("mac", &asking.number));
                m.asks.door = Some(door);
                m.asks.card.open(Card { asked, goes: Vec::new(), since: Instant::now() });
            });
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            match press {
                "send" => {
                    let at = cx.debug_bounds("button bring-send").expect("the card has its button").center();
                    cx.simulate_click(at, gpui::Modifiers::none());
                    assert!(main.read_with(cx, |m, _| m.asks.is_up()), "it only just came up");
                    std::thread::sleep(NO_YES_BEFORE);
                    cx.simulate_click(at, gpui::Modifiers::none());
                }
                key => cx.simulate_keystrokes(key),
            }
            cx.run_until_parked();
            assert!(!main.read_with(cx, |m, _| m.asks.is_up()), "{press} answers it");
            let ended = asking.wait(|| false).err();
            let want = if sends { Ended::Unreadable } else { Ended::No };
            assert_eq!(ended, Some(want), "{press}");
            assert_eq!(read.load(Ordering::SeqCst), usize::from(sends), "{press}");
        }
    }

    #[test]
    fn the_folders_with_most_clones_are_named_and_the_rest_are_counted() {
        let at = |p: &str, n| (PathBuf::from(p), n);
        let folders_of = |all: Vec<(PathBuf, usize)>, without| {
            let (places, rest) = folders(&Found { folders: all, without });
            (places.len(), rest.unwrap_or_default())
        };
        assert_eq!(folders_of(vec![at("/a", 2)], 0), (1, String::new()));
        let many = vec![at("/a", 9), at("/b", 4), at("/c", 3), at("/d", 3), at("/e", 2), at("/f", 1)];
        let (named, rest) = folders_of(many, 1);
        assert_eq!(named, 4);
        assert!(rest.starts_with("And 3 in two more folders. One repository has no clone here."), "{rest}");
        let (_, rest) = folders_of(Vec::new(), 3);
        assert!(rest.starts_with("Three repositories have no clone here."), "{rest}");
    }
}
