//! What the window keeps in the settings is written off its thread: a busy disk takes seconds to say that it holds it.
//! One write at a time, in the order asked, and each changes the file as it finds it then.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::Result;
use gpui::{Context, Task};
use murdock_core::config::{Config, RepoRef, Ui};
use murdock_core::link::By;
use murdock_core::order::Order;

use super::Main;
use crate::off::Off;

type Job = Box<dyn FnOnce() + Send>;

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// Jobs that run in the order they came, on whichever thread asks for it.
#[derive(Default)]
pub(super) struct InOrder {
    waiting: Mutex<VecDeque<(Option<&'static str>, Job)>>,
    one_at_a_time: Mutex<()>,
}

impl InOrder {
    /// One with a `name` takes the place of the one before it, where that has not begun.
    pub(super) fn push(&self, name: Option<&'static str>, job: impl FnOnce() + Send + 'static) {
        let mut waiting = held(&self.waiting);
        if name.is_some() {
            waiting.retain(|(of, _)| *of != name);
        }
        waiting.push_back((name, Box::new(job)));
    }

    /// Runs all that wait, and returns when the one that another thread runs is done too.
    pub(super) fn run(&self) {
        let _turn = held(&self.one_at_a_time);
        loop {
            let Some((_, job)) = held(&self.waiting).pop_front() else { return };
            job();
        }
    }
}

#[derive(Default)]
pub(super) struct Saves {
    jobs: Arc<InOrder>,
    /// The answer to the one asked last. Each waits for the one before it.
    last: Option<Task<()>>,
    out: usize,
    /// The settings before what is shown ahead of the file.
    before: Option<Config>,
    /// The file is read again once nothing is out.
    rereads: bool,
    /// A star or a place in the row was shown ahead of the file: both are taken from it once nothing is out.
    lists: bool,
    asked: usize,
    /// What other commands said meanwhile.
    outside: Vec<(String, By)>,
}

impl Saves {
    pub(super) fn is_busy(&self) -> bool {
        self.out > 0
    }

    pub(super) fn finish(&self) {
        self.jobs.run();
    }
}

impl Drop for Saves {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Main {
    /// `then` hears how `write` went, on the window's thread.
    pub(crate) fn save<T: Send + 'static>(
        &mut self,
        write: impl FnOnce() -> Result<T> + Send + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
    ) {
        self.save_named(None, write, cx, then);
    }

    /// Of several with one `name` that wait, only the last is written and heard of.
    pub(crate) fn save_named<T: Send + 'static>(
        &mut self,
        name: Option<&'static str>,
        write: impl FnOnce() -> Result<T> + Send + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
    ) {
        let (jobs, wrote) = (self.saves.jobs.clone(), Arc::new(Mutex::new(None)));
        let (says, before) = (wrote.clone(), self.saves.last.take());
        jobs.push(name, move || {
            let done = write();
            *held(&says) = Some((done, Config::load()));
        });
        (self.saves.out, self.saves.asked) = (self.saves.out + 1, self.saves.asked + 1);
        self.saves.last = Some(cx.spawn(async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            cx.background_executor().off(move || jobs.run()).await;
            let wrote = held(&wrote).take();
            this.update(cx, |this, cx| {
                this.saves.out -= 1;
                let (done, file) = wrote.unzip();
                let read = file.as_ref().and_then(|file| file.as_ref().ok()).map(|now| now.ui.clone());
                this.all_saved(file, cx);
                if let Some(done) = done {
                    then(this, done, cx);
                }
                this.lists_as_kept(read, cx);
                if !this.saves.is_busy() {
                    let outside = std::mem::take(&mut this.saves.outside);
                    outside.iter().for_each(|(what, by)| this.sync_from_outside(what, by, cx));
                }
                crate::frames::notify(cx);
            })
            .ok();
        }));
    }

    /// Where one is written that says more than whether it went, the settings are read from the file again.
    pub(crate) fn save_and_reread<T: Send + 'static>(
        &mut self,
        write: impl FnOnce() -> Result<T> + Send + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
    ) {
        self.saves.rereads = true;
        self.save(write, cx, then);
    }

    /// For a star or a drag, which the window shows before it is written.
    pub(super) fn save_list<T: Send + 'static>(
        &mut self,
        write: impl FnOnce() -> Result<T> + Send + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
    ) {
        self.saves.lists = true;
        self.save(write, cx, then);
    }

    /// The stars and the order as the file has them, or as they were last known to be in it.
    fn lists_as_kept(&mut self, read: Option<Ui>, cx: &mut Context<Self>) {
        if self.saves.is_busy() || !std::mem::take(&mut self.saves.lists) {
            return;
        }
        if let Some(read) = read {
            (self.prefs.ui.favourites, self.prefs.ui.order) = (read.favourites, read.order);
        }
        let (stars, order) = (self.prefs.ui.favourites.clone(), self.prefs.ui.order.clone());
        let starred = std::mem::replace(&mut self.home.favourites, stars) != self.prefs.ui.favourites;
        if std::mem::replace(&mut self.home.order, order) != self.prefs.ui.order {
            self.home.top = self.in_order(self.home.top.clone());
        }
        if starred {
            self.rerank(cx);
        }
    }

    /// How many were asked for, where none is out: a file read since holds them all.
    pub(super) fn all_kept(&self) -> Option<usize> {
        (!self.saves.is_busy()).then_some(self.saves.asked)
    }

    /// The window took its lists from a file that was read before all of `shown` was in it.
    pub(super) fn show_lists(&mut self, (stars, order): (Vec<RepoRef>, Order), cx: &mut Context<Self>) {
        (self.home.favourites, self.home.order) = (stars, order);
        self.saves.lists = true;
        self.reload_prefs(cx);
        self.lists_as_kept(None, cx);
    }

    /// Something nobody pressed a button to keep. It is told in the log alone.
    pub(crate) fn save_quietly(
        &mut self,
        name: Option<&'static str>,
        what: String,
        write: impl FnOnce() -> Result<PathBuf> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.save_named(name, write, cx, move |_, wrote, _| {
            if let Err(e) = wrote {
                tracing::warn!(target: "murdock::ui", "{what}: {e:#}");
            }
        });
    }

    /// A choice in Settings: it is shown at once, and as the file has it when it is written or refused.
    pub(crate) fn save_setting(
        &mut self,
        said: String,
        shows: impl FnOnce(&mut Config),
        write: impl FnOnce() -> Result<PathBuf> + Send + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        self.show_ahead(shows, cx);
        self.save_and_reread(write, cx, move |this, wrote, cx| {
            match wrote {
                Ok(_) => this.note(said),
                Err(e) => this.fail(format!("{said}: saving it failed: {e:#}")),
            }
            then(this, cx);
        });
    }

    /// Shows the settings as they are about to be. Followed by `save_and_reread`, which makes them true or takes it back.
    pub(crate) fn show_ahead(&mut self, edit: impl FnOnce(&mut Config), cx: &mut Context<Self>) {
        self.saves.before.get_or_insert_with(|| self.prefs.clone());
        let mut now = self.prefs.clone();
        edit(&mut now);
        self.take_config(now, cx);
        crate::frames::notify(cx);
    }

    fn all_saved(&mut self, file: Option<Result<Config>>, cx: &mut Context<Self>) {
        if self.saves.is_busy() || !std::mem::take(&mut self.saves.rereads) {
            return;
        }
        let before = self.saves.before.take();
        match file {
            Some(Ok(now)) => self.take_config(now, cx),
            Some(Err(e)) => {
                if let Some(before) = before {
                    self.take_config(before, cx);
                }
                self.with_settings(|s| s.config_is(&Config::default(), Some(format!("{e:#}"))));
            }
            None => {}
        }
    }

    /// The settings are `now`: every part of the window that keeps some of them takes its own.
    pub(super) fn take_config(&mut self, now: Config, cx: &mut Context<Self>) {
        crate::reports::load(&now);
        super::load_suggestions(&now.ui.suggestions);
        crate::released::load_auto(&now.ui);
        crate::settings::languages::load_auto(&now.ui);
        crate::theme::contrast::set_mode(now.review.contrast.unwrap_or_default());
        self.with_settings(|s| s.config_is(&now, None));
        self.prefs = now;
        self.door_as_set(cx);
        self.take_bases(cx);
    }

    /// Reads the settings again: after the last one that is on its way to the file.
    pub(crate) fn reload_prefs(&mut self, cx: &mut Context<Self>) {
        if self.saves.is_busy() {
            self.saves.rereads = true;
            return;
        }
        if let Ok(now) = Config::load() {
            crate::reports::load(&now);
            super::load_suggestions(&now.ui.suggestions);
            self.prefs = now;
            self.door_as_set(cx);
        }
        self.take_bases(cx);
    }

    /// What another command said is heard once the file has what was chosen here, or the old would show again.
    pub(super) fn hears_later(&mut self, what: &str, by: &By) -> bool {
        let later = self.saves.is_busy();
        if later {
            self.saves.outside.push((what.to_string(), by.clone()));
        }
        later
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use murdock_core::config::{edit_config, write_theme_to};
    use proptest::prelude::*;
    use std::path::Path;

    use super::*;

    fn up(cx: &mut TestAppContext) -> (Entity<Main>, &mut VisualTestContext, tempfile::TempDir, PathBuf) {
        cx.update(crate::field::init);
        let (main, cx) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        (main, cx, dir, file)
    }

    fn write(file: &Path, key: &'static str, n: i64) -> Result<PathBuf> {
        edit_config(file, |doc| {
            doc["ui"][key] = murdock_core::config::Value::from(n).into();
            Ok(())
        })?;
        Ok(file.into())
    }

    fn told(main: &Entity<Main>, cx: &VisualTestContext) -> Vec<(String, bool)> {
        main.read_with(cx, |m, _| m.history.activity.iter().map(|a| (a.text.to_string(), a.failed)).collect())
    }

    #[gpui::test]
    fn a_press_does_not_wait_for_the_disk_and_the_file_holds_all_of_it(cx: &mut TestAppContext) {
        let (main, cx, _dir, file) = up(cx);
        main.update(cx, |m, cx| {
            for (key, n) in [("editor_width", 700), ("file_list_width", 300), ("editor_width", 800)] {
                let to = file.clone();
                m.save(move || write(&to, key, n), cx, |_, wrote, _| assert!(wrote.is_ok()));
            }
            assert!(!file.exists(), "the window's thread wrote nothing");
        });
        // Somebody edits it by hand before the first of them is written.
        std::fs::write(&file, "# mine\n[ui]\ntheme = \"paper\"\neditor_width = 100\n").unwrap();
        cx.run_until_parked();
        let text = std::fs::read_to_string(&file).unwrap();
        let now = Config::parse(&text).unwrap().ui;
        assert_eq!((now.editor_width, now.file_list_width), (Some(800), Some(300)));
        assert_eq!(now.theme.as_deref(), Some("paper"));
        assert!(text.starts_with("# mine"));
    }

    #[gpui::test]
    fn what_was_chosen_is_in_the_file_when_the_app_has_quit(cx: &mut TestAppContext) {
        let (main, cx, _dir, file) = up(cx);
        let to = file.clone();
        main.update(cx, |m, cx| m.save(move || write_theme_to(&to, "paper"), cx, |_, _, _| {}));
        TestAppContext::update(cx, |cx| cx.shutdown());
        let text = std::fs::read_to_string(&file).expect("written before the app was gone");
        assert_eq!(Config::parse(&text).unwrap().ui.theme.as_deref(), Some("paper"));
    }

    /// Here there is no home to write to, so each of them fails.
    #[gpui::test]
    fn a_choice_that_is_not_saved_is_told_and_taken_back(cx: &mut TestAppContext) {
        let (main, cx, _dir, _) = up(cx);
        let on = |cx: &VisualTestContext| main.read_with(cx, |m, _| m.prefs.ui.pages_on_graphics_card());
        assert!(on(cx));
        main.update(cx, |m, cx| m.pick_pages_on_card(false, cx));
        assert!(!on(cx), "it is shown before it is written");
        cx.run_until_parked();
        assert!(on(cx), "and as it was once the file refused it");
        let (text, failed) = told(&main, cx).pop().unwrap();
        assert!(failed && text.contains("drawn on the processor: saving it failed"), "{text}");
        main.update(cx, |m, cx| m.pick_theme(crate::theme::picked().id, cx));
        cx.run_until_parked();
        let (text, failed) = told(&main, cx).pop().unwrap();
        assert!(failed && text.starts_with("theme ") && text.contains("saving it failed"), "{text}");
    }

    #[gpui::test]
    fn another_commands_word_waits_for_what_was_chosen_here(cx: &mut TestAppContext) {
        let (main, cx, _dir, file) = up(cx);
        main.update(cx, |m, cx| {
            m.save(move || write(&file, "editor_width", 700), cx, |_, _, _| {});
            m.sync_from_outside("config", &By::Command(None), cx);
            assert_eq!(m.saves.outside.len(), 1);
        });
        cx.run_until_parked();
        main.read_with(cx, |m, _| assert!(m.saves.outside.is_empty() && !m.saves.is_busy()));
    }

    /// Neither is there a file here to take the stars from, so they are those last known to be in it.
    #[gpui::test]
    fn stars_that_were_refused_go_back_to_what_is_kept(cx: &mut TestAppContext) {
        let (main, cx, _dir, file) = up(cx);
        let [kept, tried] =
            ["kept", "tried"].map(|name| RepoRef::local(Path::new(&format!("/x/{name}/.git"))));
        let stars = |cx: &VisualTestContext| main.read_with(cx, |m, _| m.home.favourites.clone());
        main.update(cx, |m, cx| {
            (m.home.favourites, m.prefs.ui.favourites) = (vec![kept.clone()], vec![kept.clone()]);
            m.set_favourite(tried.clone(), true, cx);
            m.set_favourite(tried.clone(), false, cx);
            m.set_favourite(kept.clone(), false, cx);
            assert!(m.home.favourites.is_empty());
            // Another kind of save answers last.
            m.save(move || write(&file, "editor_width", 700), cx, |_, _, _| {});
        });
        cx.run_until_parked();
        assert_eq!(stars(cx), std::slice::from_ref(&kept));
        main.update(cx, |m, cx| {
            m.set_favourite(tried.clone(), true, cx);
            let shown = (m.home.favourites.clone(), m.home.order.clone());
            m.home.favourites.clear();
            m.show_lists(shown, cx);
            assert_eq!(
                m.home.favourites,
                [kept.clone(), tried.clone()],
                "a read that is older takes no star away"
            );
        });
        cx.run_until_parked();
        assert_eq!(stars(cx), [kept]);
    }

    /// Law: outside the command line, the settings are written by a job and never by a press itself.
    /// Reference: what stands before each writer in the source is the start of a job, `move || …`.
    #[test]
    fn every_writer_of_the_settings_is_in_a_job() {
        fn look(dir: &Path, seen: &mut usize) {
            for entry in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                if entry.is_dir() {
                    if !entry.ends_with("cli") {
                        look(&entry, seen);
                    }
                    continue;
                }
                let text = std::fs::read_to_string(&entry).unwrap_or_default();
                for (at, _) in text.match_indices("Config::") {
                    let name = &text[at + "Config::".len()..];
                    let writes =
                        ["write_", "edit_", "hide_", "show_repo(", "pick_repo", "drop_connection", "save_"];
                    if !writes.iter().any(|w| name.starts_with(w)) {
                        continue;
                    }
                    *seen += 1;
                    let before: Vec<&str> = text[..at].lines().rev().take(12).collect();
                    // The last opens a chosen folder, which runs in the background.
                    let starts = ["move || ", "off(|| ", "let open = move |folder"];
                    let in_a_job = before.iter().any(|line| starts.iter().any(|s| line.contains(s)));
                    let line = text[..at].lines().count();
                    assert!(
                        in_a_job,
                        "{}:{line} writes on the window's thread: use `Main::save`",
                        entry.display()
                    );
                }
            }
        }
        let mut seen = 0;
        look(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut seen);
        assert!(seen > 20, "{seen}");
    }

    #[derive(Debug, Clone)]
    enum Step {
        Asks(Option<usize>),
        Runs,
    }

    proptest! {
        /// Law: jobs run once each and in the order asked, but one with a name that was asked again before it began,
        /// which never runs. The model is the list of what waits.
        #[test]
        fn jobs_run_in_their_order_and_the_last_of_a_name_wins(
            steps in prop::collection::vec(
                prop_oneof![4 => prop::option::of(0usize..3).prop_map(Step::Asks), 1 => Just(Step::Runs)], 0..40),
        ) {
            const NAMES: [&str; 3] = ["theme", "layout", "editor"];
            let (jobs, ran) = (InOrder::default(), Arc::new(Mutex::new(Vec::new())));
            let (mut waits, mut want): (Vec<(Option<usize>, usize)>, Vec<usize>) = Default::default();
            for (n, step) in steps.iter().chain([&Step::Runs]).enumerate() {
                match step {
                    Step::Asks(name) => {
                        waits.retain(|(of, _)| name.is_none() || of != name);
                        waits.push((*name, n));
                        let ran = ran.clone();
                        jobs.push(name.map(|ix| NAMES[ix]), move || ran.lock().unwrap().push(n));
                    }
                    Step::Runs => {
                        want.extend(waits.drain(..).map(|(_, n)| n));
                        jobs.run();
                        prop_assert_eq!(&*ran.lock().unwrap(), &want);
                    }
                }
            }
        }
    }
}
