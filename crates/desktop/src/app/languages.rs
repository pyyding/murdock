//! What the picked repositories are written in, and getting what colours it. The rules are `murdock_core::intel::ready`'s:
//! here it is asked for at the right moments, kept where drawing reads it, and a page that is open is coloured as each
//! language lands.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, SharedString};
use murdock_core::config::Config;
use murdock_core::intel::deps::library;
use murdock_core::intel::exact;
use murdock_core::intel::ready::{self, At, Net as _, Online, Pace, Ready, Shelf, State, Told, Wanted};
use murdock_core::review::{FileDiff, FileStatus};

use super::Main;
use super::tabs::DetailKey;
use crate::highlight::{FileSyntax, Lang, highlight};
use crate::off::Off;
use crate::settings::names_key;

/// How soon a failure is looked at again. Whether it is tried is `ready`'s to say.
const LOOK_EVERY: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(crate) struct Languages {
    /// How it stands, as it was read last.
    pub(crate) ready: Arc<Ready>,
    wanted: Arc<Wanted>,
    /// Of the changes that were opened.
    also: BTreeMap<String, usize>,
    /// The languages of names that were clicked, and where.
    pub(super) clicked: BTreeSet<(std::path::PathBuf, String)>,
    runs: usize,
    reading: Reading,
    /// These could not be fetched, and home says so until they came.
    pub(super) failed: BTreeSet<String>,
    /// How many came since the window opened, tools too.
    pub(super) landed: usize,
}

#[derive(Default, PartialEq)]
enum Reading {
    #[default]
    No,
    Now,
    /// Something changed after it began.
    Again,
}

impl Languages {
    /// Something is asked for now.
    pub(super) fn busy(&self) -> bool {
        self.runs > 0
    }

    /// Where the clone of the repository on the list is.
    pub(super) fn clone_of(&self, name: &str) -> Option<std::path::PathBuf> {
        self.wanted.repositories.iter().filter(|r| r.name == name).find_map(|r| match &r.at {
            At::Clone(root) => Some(root.clone()),
            At::Host(_) => None,
        })
    }
}

impl Main {
    /// Looks at every picked repository and fetches what is missing. Cheap where nothing is.
    pub(crate) fn catch_up_languages(&mut self, pace: Pace, cx: &mut Context<Self>) {
        let Some(shelf) = Shelf::here() else { return };
        let (also, clicked) = (self.languages.also.clone(), self.languages.clicked.clone());
        self.languages.runs += 1;
        cx.spawn(async move |this, cx| {
            let config = cx.background_executor().off(|| Config::load().map(|cfg| Wanted::of(&cfg)));
            let wanted = Arc::new(Wanted { also, clicked, ..config.await.unwrap_or_default() });
            let shown = this.update(cx, |this, cx| {
                this.languages.wanted = wanted.clone();
                this.read_languages(cx);
            });
            if shown.is_ok() && ready::may_download() {
                let (sent, arrived) = async_channel::unbounded();
                let work = cx.background_executor().off(move || {
                    ready::catch_up(&wanted, &shelf, &Online, pace, &|told| drop(sent.send_blocking(told)));
                });
                while let Ok(told) = arrived.recv().await {
                    if this.update(cx, |this, cx| this.language_told(told, cx)).is_err() {
                        return;
                    }
                }
                work.await;
            }
            this.update(cx, |this, cx| {
                this.languages.runs -= 1;
                this.read_languages(cx);
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    fn language_told(&mut self, told: Told, cx: &mut Context<Self>) {
        match told {
            Told::Landed(name) => {
                self.languages.failed.remove(&name);
                self.languages.landed += 1;
                self.colour_what_was_plain(cx);
                self.ask_the_card_again(cx);
            }
            Told::Failed { name, .. } => {
                self.languages.failed.insert(name);
            }
            Told::Tool { title, now } => {
                self.languages.landed += usize::from(now == State::Here);
                self.tool_told(&title, &now, cx);
            }
            // It may know files of an open page that none knew when the page was opened.
            Told::Listed => self.open_pages().iter().for_each(|key| self.offer_languages_of(key, cx)),
            Told::Looked(_) | Told::Fetching(_) => {}
        }
        self.read_languages(cx);
    }

    /// Reads how it stands, off the window's thread, once for all that changes while it is read.
    pub(crate) fn read_languages(&mut self, cx: &mut Context<Self>) {
        if self.languages.reading != Reading::No {
            self.languages.reading = Reading::Again;
            return;
        }
        let Some(shelf) = Shelf::here() else { return };
        self.languages.reading = Reading::Now;
        let wanted = self.languages.wanted.clone();
        let read = cx.background_executor().off(move || {
            // A yes may have been given or taken back in the terminal since.
            let (yeses, tells) = (exact::allowed(), library::told());
            ready::read(&Wanted { yeses, tells, ..(*wanted).clone() }, &shelf)
        });
        cx.spawn(async move |this, cx| {
            let ready = read.await;
            this.update(cx, |this, cx| {
                let again = std::mem::take(&mut this.languages.reading) == Reading::Again;
                if *this.languages.ready != ready {
                    this.languages.ready = Arc::new(ready);
                    crate::frames::notify(cx);
                }
                this.show_languages();
                if again {
                    this.read_languages(cx);
                } else {
                    let ready = this.languages.ready.clone();
                    this.languages.failed.retain(|name| ready.waits_for(name));
                }
            })
            .ok();
        })
        .detach();
    }

    /// Gives Settings what it draws.
    pub(crate) fn show_languages(&mut self) {
        let ready = self.languages.ready.clone();
        if let Some(settings) = &mut self.settings {
            let stands = |name: &str| ready.repositories.iter().find(|r| r.repository == name)?.runs_tools;
            let elsewhere =
                |name: &str| ready.elsewhere.iter().any(|r| r.clone.display().to_string() == name);
            let tells = |name: &str| ready.tells.iter().any(|told| names_key(&told.repository) == name);
            let is_listed = |name: &str| ready.repositories.iter().any(|r| r.repository == name);
            settings.picker.tools.retain(|name, on| match is_listed(name) {
                true => stands(name) != Some(*on),
                false => elsewhere(name) || tells(name),
            });
            settings.languages.ready = ready;
        }
    }

    /// Tries again what failed, once the network answers.
    pub(super) fn watch_languages(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_EVERY).await;
                let Ok(due) = this.update(cx, |this, _| {
                    this.languages.ready.failed() && this.languages.runs == 0 && this.attended()
                }) else {
                    break;
                };
                if due
                    && ready::may_download()
                    && cx.background_executor().off(|| Online.reaches()).await
                    && this.update(cx, |this, cx| this.catch_up_languages(Pace::WhenDue, cx)).is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn offer_languages_of(&mut self, key: &DetailKey, cx: &mut Context<Self>) {
        if let Some(src) = self.change_of(key).and_then(|c| c.source.as_ref()) {
            let there = |f: &&FileDiff| !matches!(f.status, FileStatus::Deleted);
            let paths: Vec<String> = src.diff.files.iter().filter(there).map(|f| f.path.clone()).collect();
            self.offer_languages(&paths, cx);
        }
    }

    /// What the files of an opened change are read by and is not here.
    pub(super) fn offer_languages(&mut self, paths: &[String], cx: &mut Context<Self>) {
        let mut missing = ready::lacking(paths);
        missing.retain(|name, _| !self.languages.also.contains_key(name));
        if missing.is_empty() {
            return;
        }
        self.languages.also.append(&mut missing);
        self.catch_up_languages(Pace::WhenDue, cx);
    }

    fn open_pages(&self) -> BTreeSet<DetailKey> {
        let front = self.reading.detail_key.iter();
        front.chain(self.tabs.iter().map(|t| &t.key)).cloned().collect()
    }

    /// After a language came: every page that is open, without reading any of them again.
    pub(crate) fn colour_what_was_plain(&mut self, cx: &mut Context<Self>) {
        for key in self.open_pages() {
            self.colour_change(&key, true, cx);
            self.colour_outside(key, cx);
        }
    }

    /// The files that are open beside a change, or on a repository's page.
    fn colour_outside(&mut self, key: DetailKey, cx: &mut Context<Self>) {
        let Some(change) = self.change_of(&key) else { return };
        let plain: Vec<(SharedString, Arc<Vec<SharedString>>)> = change
            .browse
            .outside
            .iter()
            .filter(|o| o.syntax.is_none() && o.note.is_none())
            .map(|o| (o.path.clone(), o.lines.clone()))
            .collect();
        if plain.is_empty() {
            return;
        }
        let session = self.repos.session(key.repo());
        let at = key.clone();
        let read = cx.background_executor().off(move || {
            let git = session.and_then(|s| at.git(&s).ok());
            let coloured = plain.into_iter().filter_map(|(path, lines)| {
                let lang = match &git {
                    Some(git) => Lang::of_path_in(git.root(), &path),
                    None => Lang::of_path(&path),
                }?;
                let text = lines.iter().map(|l| l.as_ref()).collect::<Vec<_>>().join("\n");
                Some((lines, FileSyntax { old: Default::default(), new: highlight(lang, &text) }))
            });
            coloured.collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let coloured = read.await;
            this.update(cx, |this, cx| {
                let Some(change) = this.change_of_mut(&key) else { return };
                for (lines, syntax) in coloured {
                    // Read again meanwhile, its lines are others.
                    let mut open = change.browse.outside.iter_mut();
                    if let Some(o) = open.find(|o| Arc::ptr_eq(&o.lines, &lines)) {
                        o.syntax = Some(syntax);
                    }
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
    use murdock_core::intel::ready::Language;

    use super::*;

    /// Home says it from the failure until the last language it names has come, also while it is tried again.
    #[test]
    fn home_says_what_failed_until_it_came() {
        let failed = |offline| State::Failed { why: "it answered 503".into(), offline };
        let says = |all: &[(&str, State)]| {
            let of = |(name, state): &(&str, State)| Language {
                name: (*name).into(),
                files: 1,
                repositories: Vec::new(),
                state: state.clone(),
            };
            let ready = Ready { auto: true, languages: all.iter().map(of).collect(), ..Ready::default() };
            let failed = ["kotlin".to_string()].into();
            Languages { ready: Arc::new(ready), failed, ..Languages::default() }.says()
        };
        let one = "The colours for Kotlin could not be fetched, so its files are plain for now.";
        assert_eq!(says(&[("kotlin", failed(false)), ("go", State::Here)]), Some((one.into(), false)));
        assert_eq!(says(&[("kotlin", State::Fetching), ("go", State::Fetching)]), Some((one.into(), false)));
        assert_eq!(says(&[("kotlin", State::Here), ("go", State::Fetching)]), None);
        assert_eq!(says(&[("kotlin", State::KeptOut { why: "removed".into() })]), None);
        let (two, offline) = says(&[("kotlin", failed(true)), ("csharp", failed(true))]).unwrap();
        assert!(offline && two.starts_with("You are offline, so the colours for Kotlin and C# are"), "{two}");
    }
}
