//! Whom a local pull request asks to review it once it is pushed.

use super::{
    Load, Main, OrGone,
    runner::{OpKind, OpSpec},
    undo,
};
use crate::change::Change;
use crate::off::Off;
use gpui::Context;
use murdock_core::config::RepoRef;
use murdock_core::forge::{Member, ProviderKind};
use murdock_core::session::Session;
use murdock_core::stack::{
    LocalPr,
    asked::{self, Asks, By, ToAsk},
};
use std::{collections::HashMap, sync::Arc};

pub(super) struct ByDefault {
    pub to_ask: ToAsk,
    /// The id of whoever is signed in, whom the picker leaves out.
    pub me: Option<String>,
}

/// `None` while it is read for the first time.
pub(super) type Defaults = HashMap<usize, Option<Arc<ByDefault>>>;

impl Main {
    pub(crate) fn session_for(&self, repo: &RepoRef) -> Option<Arc<Session>> {
        self.repos.iter().map(|r| &r.session).find(|s| s.repo.same(repo)).cloned()
    }

    /// Once the settings may have changed.
    pub(crate) fn reread_default_reviewers(&mut self, cx: &mut Context<Self>) {
        let read: Vec<usize> = self.default_reviewers.keys().copied().collect();
        for repo in read {
            self.read_default_reviewers(repo, cx);
        }
    }

    /// The faces behind a card are the ones it names.
    pub(super) fn draw_planned(&mut self, repo: usize, asks: Asks) {
        let Some(to_ask) = asks.values().find(|a| a.by != By::Chosen).cloned() else { return };
        let me = self.default_reviewers.get(&repo).and_then(Option::as_ref).and_then(|d| d.me.clone());
        self.default_reviewers.insert(repo, Some(Arc::new(ByDefault { to_ask, me })));
    }

    /// Each time a local pull request opens. The ones drawn stay until these are in.
    pub(super) fn read_default_reviewers(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        if session.forge.kind() == ProviderKind::Local {
            return;
        }
        let drawn = self.default_reviewers.get(&repo).is_some_and(Option::is_some);
        if drawn && !self.attended() {
            return;
        }
        self.default_reviewers.entry(repo).or_default();
        cx.spawn(async move |this, cx| {
            let read = move || {
                let to_ask = asked::by_default(&session.repo, session.forge.as_ref());
                let me = session.forge.my_id();
                murdock_core::forge::avatar::fetch(to_ask.people.iter().filter_map(|m| m.avatar.clone()));
                ByDefault { to_ask, me }
            };
            let read = cx.background_executor().off(read).await;
            this.update(cx, |this, cx| {
                this.default_reviewers.insert(repo, Some(Arc::new(read)));
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// The local pull request of `c`, where its push opens one on a host that can ask somebody.
    pub(super) fn asks_when_pushed<'a>(&self, repo: usize, c: &'a Change) -> Option<&'a LocalPr> {
        let l = c.local.as_ref().filter(|_| c.pr.is_none() && !c.is_commit())?;
        let hosted = self.repos.session(repo).is_some_and(|s| s.forge.kind() != ProviderKind::Local);
        let pushes = l.parent.is_some()
            && !l.branch.starts_with("origin/")
            && self.repos.trunk_of(repo).as_deref() != Some(l.branch.as_str());
        (hosted && pushes).then_some(l)
    }

    /// `None` until the default ones are read, unless somebody chose.
    pub(super) fn to_ask(&self, repo: usize, l: &LocalPr) -> Option<ToAsk> {
        match &l.reviewers {
            Some(people) => Some(ToAsk::chosen(people)),
            None => self.default_reviewers.get(&repo)?.as_ref().map(|d| d.to_ask.clone()),
        }
    }

    /// Those of the open page's pull request `id` nobody has asked yet.
    pub(super) fn still_to_ask(&self, repo: usize, id: u64) -> Vec<Member> {
        let Some(Load::Ready(c)) = self.reading.detail() else { return Vec::new() };
        let Some(pr) = c.pr.as_ref().filter(|p| p.id == id) else { return Vec::new() };
        let here = self.reading.detail_repo() == Some(repo);
        c.waiting.iter().filter(|m| here && !pr.asks(&m.id)).cloned().collect()
    }

    fn draw_chosen(&mut self, people: Option<Vec<Member>>) {
        if let Some(Load::Ready(c)) = self.reading.detail_mut()
            && let Some(l) = c.local.as_mut()
        {
            l.reviewers = people;
        }
    }

    pub(super) fn choose_to_ask(&mut self, repo: usize, who: Member, add: bool, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(l) = self.asks_when_pushed(repo, c) else { return };
        let (branch, parent) = (l.branch.clone(), l.parent.clone().unwrap_or_default());
        let Some(Some(d)) = self.default_reviewers.get(&repo) else { return };
        let people = asked::rechosen(&d.to_ask, l.reviewers.as_deref(), &who, add);
        let (key, me) = (self.reading.detail_key.clone(), d.me.clone());
        let drawn = people.clone();
        self.draw_chosen(people);
        crate::frames::notify(cx);
        tracing::info!(target: "murdock::ui", "{} reviewer of {branch}", if add { "add" } else { "remove" });
        let name = who.name.clone();
        let what = format!("choose who reviews {branch}");
        let spec = OpSpec {
            guesses: Vec::new(),
            also: Vec::new(),
            flow: "reviewers",
            target: branch.clone(),
            label: format!("{} {name}", if add { "asking" } else { "taking off" }),
            kind: OpKind::Act,
            repo,
            branch: None,
        };
        self.run_op(
            spec,
            move || {
                undo::recorded(session.git()?, what, |git| {
                    asked::choose(git, session.forge.as_ref(), &branch, &parent, &who, add)
                })
            },
            move |this, result, cx| {
                match result {
                    Ok((people, to_ask)) => {
                        this.default_reviewers.insert(repo, Some(Arc::new(ByDefault { to_ask, me })));
                        // Pressed again since: that one's answer is still to come.
                        let stands = matches!(this.reading.detail(), Some(Load::Ready(c))
                            if c.local.as_ref().is_some_and(|l| l.reviewers == drawn));
                        if this.reading.detail_key == key && stands {
                            this.draw_chosen(people);
                        }
                        this.answer(match add {
                            true => format!("{name} is asked to review it when you push"),
                            false => format!("{name} is not asked when you push"),
                        })
                    }
                    Err(e) => {
                        this.fail_with("reviewers", &e);
                        if this.reading.detail_key == key {
                            this.reload_detail(cx);
                        }
                    }
                }
                crate::frames::notify(cx);
            },
            cx,
        );
    }
}
