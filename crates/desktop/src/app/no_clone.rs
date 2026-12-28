//! The card on a name in a repository without a clone: how it gets one, and what is looked up then.

use super::{Main, OrGone};
use crate::off::Off;
use crate::peek;
use gpui::Context;
use murdock_core::config::{Config, RepoRef};
use murdock_core::session::{Session, open_from_folder};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) const CLONING: &str = "Cloning it…";

impl Main {
    fn waiting_card(&mut self) -> Option<&mut peek::NoClone> {
        match &mut self.peeking.peek.get_mut()?.state {
            peek::State::NoClone(no) => Some(no),
            _ => None,
        }
    }

    pub(super) fn choose_clone(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.waiting_card().map(|no| no.repo.clone()) else { return };
        self.ask_folder("Choose", "", cx, move |this, answer, cx| {
            let of = repo.clone();
            let open = move |folder: &Path| {
                let (picked, session) = open_from_folder(&Config::load()?, of, folder)?;
                Config::pick_repo(&picked)?;
                Ok(session)
            };
            this.clone_chosen(repo, answer, open, cx)
        });
    }

    pub(super) fn clone_for_the_card(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.waiting_card().map(|no| no.repo.clone()) else { return };
        if let Some(ix) = self.repos.iter().position(|r| r.session.repo.same(&repo)) {
            self.clone_listed(ix, cx);
        }
    }

    pub(super) fn card_waits_for(&mut self, repo: &RepoRef, doing: &'static str) {
        if let Some(no) = self.waiting_card().filter(|no| no.repo.same(repo)) {
            (no.doing, no.wrong) = (Some(doing.into()), None);
        }
    }

    /// What the folder dialog answered, nothing when it was cancelled. `open` reads folders, off the main thread.
    fn clone_chosen(
        &mut self,
        repo: RepoRef,
        answer: Option<PathBuf>,
        open: impl FnOnce(&Path) -> anyhow::Result<Session> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = answer else { return };
        self.card_waits_for(&repo, "Opening it…");
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let opened = cx.background_executor().off(move || open(&folder)).await;
            this.update(cx, |this, cx| match opened {
                Ok(session) => this.has_a_clone(session, cx),
                Err(e) => this.got_no_clone(&repo, format!("{e:#}"), cx),
            })
            .or_gone();
        })
        .detach();
    }

    /// Reads the repository from its new clone. A card that waited for one looks its name up there.
    pub(super) fn has_a_clone(&mut self, session: Session, cx: &mut Context<Self>) {
        let session = Arc::new(session);
        let Some(ix) = self.repos.iter().position(|r| r.session.repo.same(&session.repo)) else { return };
        let was = std::mem::replace(&mut self.repos[ix].session, session.clone());
        for open in self.writers().filter(|w| Arc::ptr_eq(&w.from, &was)) {
            open.from = session.clone();
        }
        self.reload_repo(ix, cx);
        if let Some(asked) =
            self.waiting_card().filter(|no| no.repo.same(&session.repo)).map(|no| no.asked.clone())
        {
            if let Some(open) = self.peeking.peek.get_mut() {
                open.state = peek::State::Looking;
            }
            self.look_up(asked, cx);
        }
        crate::frames::notify(cx);
    }

    /// Said in the card where it is still up.
    pub(super) fn got_no_clone(&mut self, repo: &RepoRef, why: String, cx: &mut Context<Self>) {
        match self.waiting_card().filter(|no| no.repo.same(repo)) {
            Some(no) => (no.doing, no.wrong) = (None, Some(why.into())),
            None => self.fail(why),
        }
        crate::frames::notify(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DetailKey, Repo};
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use murdock_core::forge::{Forge, ProviderKind, cache::Cached, fake::FakeForge};
    use murdock_core::git::Git;

    fn clone(at: &Path, from: &str) -> PathBuf {
        std::fs::create_dir_all(at).unwrap();
        std::fs::write(at.join("a.rs"), "fn month_of() {}\n").unwrap();
        for args in [&["init", "-q"][..], &["remote", "add", "origin", from], &["add", "-A"]] {
            assert!(std::process::Command::new("git").args(args).current_dir(at).status().unwrap().success());
        }
        at.to_path_buf()
    }

    fn forge() -> Arc<dyn Forge> {
        Arc::new(Cached::new(Arc::new(FakeForge::new(ProviderKind::Bitbucket))))
    }

    /// Whatever folder is chosen, the card says how it went, and the name is looked up in the right clone.
    #[test]
    fn the_folder_chosen_for_a_repository_is_read_from_then_on() {
        super::super::keyboard::tests::as_the_window(|cx: &mut TestAppContext| {
            cx.update(crate::field::init);
            let (main, cx): (_, &mut VisualTestContext) = cx.add_window_view(Main::new);
            cx.run_until_parked();
            let home = tempfile::tempdir().unwrap();
            let home = home.path().canonicalize().unwrap();
            let known = clone(&home.join("old/api"), "git@bitbucket.org:acme/api.git");
            let chosen = clone(&home.join("work/api"), "git@bitbucket.org:acme/api.git");
            clone(&home.join("other"), "git@bitbucket.org:acme/other.git");
            std::fs::create_dir_all(home.join("empty")).unwrap();

            let cfg = Config::parse(&format!(
                "[[connections]]\nprovider = 'bitbucket'\nemail = 'e'\ntoken = 't'\n\
                 [[repos]]\nprovider = 'bitbucket'\nworkspace = 'acme'\nrepo = 'api'\npath = '{}'\n",
                known.display()
            ))
            .unwrap();
            let mut there = Session::over(Git::open(&known).unwrap(), forge()).unwrap();
            let repo = there.repo.clone();
            there.git = None;
            main.update(cx, |m, cx| {
                m.repos.push(Repo::of(Arc::new(there)));
                m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id: 1 });
                m.peek_name(peek::Asked::of("month_of"), Default::default(), cx);
            });

            // What the card says went wrong, or the checkout the name is looked up in.
            let mut choose = |folder: Option<&str>| {
                let (cfg, answer) = (cfg.clone(), folder.map(|f| home.join(f)));
                let of = repo.clone();
                let open = move |folder: &Path| {
                    let (picked, mut session) = open_from_folder(&cfg, of, folder)?;
                    session.forge = forge();
                    assert_eq!(picked.path.as_deref(), session.git()?.root().into());
                    Ok(session)
                };
                main.update(cx, |m, cx| m.clone_chosen(repo.clone(), answer, open, cx));
                cx.run_until_parked();
                main.update(cx, |m, _| {
                    let root = m.peeking.peek.get().unwrap().git.as_ref().map(|g| g.root().to_path_buf());
                    let no = m.waiting_card().map(|no| (no.wrong.clone(), no.doing.is_some()));
                    (no.map(|(wrong, busy)| (wrong.map(|w| w.to_string()), busy)), root)
                })
            };
            assert_eq!(choose(None), (Some((None, false)), None), "cancelled");
            for wrong in ["empty", "other"] {
                let said = format!("{} holds no clone of acme/api", home.join(wrong).display());
                assert_eq!(choose(Some(wrong)), (Some((Some(said), false)), None));
            }
            assert_eq!(choose(Some("work")), (None, Some(chosen)));
        });
    }

    /// A card that found nothing keeps its question, and an answer that is there by now comes by itself.
    #[test]
    fn a_card_that_found_nothing_can_be_asked_again() {
        super::super::keyboard::tests::as_the_window(|cx: &mut TestAppContext| {
            cx.update(crate::field::init);
            let (main, cx): (_, &mut VisualTestContext) = cx.add_window_view(Main::new);
            cx.run_until_parked();
            let home = tempfile::tempdir().unwrap();
            let here = clone(&home.path().canonicalize().unwrap(), "git@bitbucket.org:acme/api.git");
            let there = Session::over(Git::open(&here).unwrap(), forge()).unwrap();
            main.update(cx, |m, cx| {
                m.repos.push(Repo::of(Arc::new(there)));
                m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id: 1 });
                m.peek_name(peek::Asked::of("year_of"), Default::default(), cx);
            });
            let mut says = |again: bool| {
                if again {
                    main.update(cx, |m, cx| m.ask_the_card_again(cx));
                }
                cx.run_until_parked();
                main.read_with(cx, |m, _| match &m.peeking.peek.get().unwrap().state {
                    peek::State::Found(f) => {
                        (f.peeked.found.len(), f.peeked.nothing.is_some(), f.asked.is_some())
                    }
                    _ => panic!("it still looks"),
                })
            };
            assert_eq!(says(false), (0, true, true));
            std::fs::write(here.join("b.rs"), "fn year_of() {}\n").unwrap();
            let added = std::process::Command::new("git").args(["add", "-A"]).current_dir(&here).status();
            assert!(added.unwrap().success());
            assert_eq!(says(true), (1, false, false));
        });
    }
}
