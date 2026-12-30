use super::{
    Load, Main, OrGone, Pane,
    load::{LINK_EVERY, THEMES_EVERY},
    tabs::DetailKey,
};
use crate::off::Off;
use crate::typo::{Role, Typeset};
use crate::{
    select,
    settings::Section,
    theme::{Theme, mono},
    ui::{DialogWidth, Modal, button, dialog, modal, spinner},
};
use gpui::prelude::*;
use gpui::{ClickEvent, Context, Window, div};
use murdock_core::{
    config::RepoRef,
    forge::ErrorKind,
    forge::url::parse_pr_url,
    git::scan,
    link::{self, By, Link, Place, Which},
    session::Named,
    stack::BranchInfo,
};

use murdock_core::brand::{CLI, NAME};
use murdock_core::link::Land;

pub(super) struct PendingLink {
    repo: usize,
    branch: String,
    dir: std::path::PathBuf,
    base: Option<String>,
    url: String,
    retried: bool,
}

pub(super) struct Opening {
    url: String,
    name: String,
    subject: String,
    pub(super) target: Option<DetailKey>,
    /// It is a pull request's link: a page that could not be read is told of here.
    pr: Option<(usize, u64)>,
    failed: Option<LinkMiss>,
}

pub(super) struct LinkMiss {
    headline: String,
    why: String,
    mends: Mends,
}

/// What the button on a link that opens nothing leads to. Nothing is written until the person does it there.
#[derive(Clone, PartialEq, Debug)]
enum Mends {
    Settings,
    Repository(Place, Option<u64>),
    Account,
}

fn is_pr_link(url: &str) -> bool {
    matches!(link::parse(url), Ok(Link::Pr { .. }))
}

/// What a link's branch was found to be, with whose word it is.
fn miss_of(place: &Place, branch: &str, found: &anyhow::Result<Named>) -> (String, String) {
    let name = place.repo.full_name();
    match found {
        Ok(Named::Trunk) => (
            format!("“{branch}” is the trunk of {name}"),
            "A link opens a pull request, and the trunk has none.".to_string(),
        ),
        Err(e) => {
            (format!("Could not look for “{branch}”"), format!("{} did not answer: {e:#}", place.host()))
        }
        Ok(_) => (
            format!("“{branch}” is not here any more"),
            format!(
                "{name} has no branch and no pull request of this name. It was renamed or deleted, or it is on \
                 another computer and not pushed. Copy the link again where it is now."
            ),
        ),
    }
}

impl Opening {
    fn new(url: &str, subject: String) -> Self {
        let name = subject.rsplit('/').find(|s| !s.is_empty()).unwrap_or(&subject).to_string();
        Self { url: url.to_string(), name, subject, target: None, pr: None, failed: None }
    }
}

impl crate::app::Repos {
    pub(super) fn checkout_at(&self, path: &std::path::Path) -> Option<(usize, String, std::path::PathBuf)> {
        let mut best: Option<(usize, String, std::path::PathBuf)> = None;
        for (repo, r) in self.iter().enumerate() {
            for (branch, dir) in r.session.branches_at() {
                if !path.starts_with(&dir) {
                    continue;
                }
                let deeper = best
                    .as_ref()
                    .is_none_or(|(_, _, best)| dir.components().count() > best.components().count());
                if deeper {
                    best = Some((repo, branch, dir));
                }
            }
        }
        best
    }

    pub(super) fn adopt_checkout(
        &mut self,
        path: &std::path::Path,
    ) -> Option<(usize, String, std::path::PathBuf)> {
        let checkout = scan::checkout_at(path)?;
        let repo = self.iter().position(|r| r.session.repo.same(&checkout.repo))?;
        self[repo].session.adopt(checkout);
        self.checkout_at(path)
    }
}

impl Main {
    pub(super) fn paste_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        if link::pasted(&text).is_none() && parse_pr_url(&text).is_none() {
            self.answer("clipboard has no pull request link");
            crate::frames::notify(cx);
            return;
        }
        self.open_link(&text, window, cx);
    }

    pub(super) fn open_link(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ours) = link::pasted(text) {
            return self.open_url(&ours, window, cx);
        }
        let Some((repo, id)) = parse_pr_url(text) else {
            self.answer(format!("not a PR link: {}", text.trim()));
            crate::frames::notify(cx);
            return;
        };
        tracing::info!(target: "murdock::ui", "open link {}#{id}", repo.full_name());
        match self.repos.iter().position(|r| r.session.repo.same(&repo)) {
            Some(ix) => {
                if self.settings.is_some() {
                    self.close_settings(window, cx);
                }
                self.open_pr(ix, id, cx);
            }
            None => {
                let entry = self.catalog.directory.iter().find_map(|w| {
                    w.repos.iter().find(|r| r.repo.same(&repo)).map(|r| (w.connection.clone(), r.clone()))
                });
                if let Some((connection, summary)) = entry {
                    self.links.pending_open = Some((repo, id));
                    self.open_directory_repo(connection, summary, cx);
                    return;
                }
                self.answer(format!("Add {} in Settings › Repositories to read #{id}", repo.full_name()));
                self.find_in_settings(repo, Some(id), window, cx);
            }
        }
    }

    /// Settings with `repo` looked for on the hosts. Once the person has added it there, `id` opens.
    fn find_in_settings(
        &mut self,
        repo: RepoRef,
        id: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(None, window, cx);
        self.links.pending_open = id.map(|id| (repo.clone(), id));
        if let Some(settings) = &mut self.settings {
            settings.section = Section::Repositories;
            let name = repo.full_name();
            settings.remote.input.update(cx, |f, cx| f.set_text(&name, cx));
            settings.picker.wanted = id.map(|id| (repo, id));
        }
        self.search_hosts(cx);
    }

    /// Only looks: a repository that is not on the list is offered, and never added by a link.
    fn open_pr_link(
        &mut self,
        url: &str,
        at: Place,
        which: Which,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subject = match &which {
            Which::Number(id) => format!("{} #{id}", at.repo.full_name()),
            Which::Branch(branch) => format!("{} · {branch}", at.repo.full_name()),
        };
        self.links.forget_waiting();
        self.links.opening.open(Opening::new(url, subject.clone()));
        crate::frames::notify(cx);
        let Some(repo) = self.repos.iter().position(|r| r.session.is_at(&at)) else {
            // The repositories are not opened yet.
            if self.repos.is_empty() && matches!(self.home.rows(), Load::Loading) {
                return self.links.held.push(url.to_string());
            }
            return self.no_repository(url, &subject, at, &which, cx);
        };
        let session = self.repos[repo].session.clone();
        // What is here opens without a host.
        let signed_out = match session.config.connection_of(&session.repo) {
            Err(e) if !session.repo.is_local() && session.local_only() => Some(e.says(&session.repo)),
            _ => None,
        };
        if let (Which::Number(_), Some(why)) = (&which, &signed_out) {
            return self.links.signed_out(url, &at, &subject, why, cx);
        }
        if self.settings.is_some() {
            self.close_settings(window, cx);
        }
        let branch = match which {
            Which::Number(id) => return self.open_linked_pr(repo, id, cx),
            Which::Branch(branch) => branch,
        };
        let (asked, url) = (branch.clone(), url.to_string());
        let found = cx.background_executor().off(move || session.named(&asked));
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                // It was closed, or another link came.
                let waits = |o: &Opening| o.url == url && o.target.is_none() && o.failed.is_none();
                if !this.links.opening.as_ref().is_some_and(waits) {
                    return;
                }
                // The list may be another by now.
                let Some(repo) = this.repos.iter().position(|r| r.session.is_at(&at)) else {
                    return this.no_repository(&url, &subject, at, &Which::Branch(branch), cx);
                };
                match found {
                    Ok(Named::Nothing) if let Some(why) = &signed_out => {
                        this.links.signed_out(&url, &at, &subject, why, cx)
                    }
                    Ok(Named::Pr(id)) => this.open_linked_pr(repo, id, cx),
                    Ok(Named::Branch) => {
                        this.open_draft(repo, branch, None, cx);
                        this.opening_shows(cx);
                    }
                    found => {
                        let (headline, why) = miss_of(&at, &branch, &found);
                        this.links.link_failed(&url, &headline, &subject, why, cx)
                    }
                }
            })
            .or_gone();
        })
        .detach();
    }

    fn open_linked_pr(&mut self, repo: usize, id: u64, cx: &mut Context<Self>) {
        if let Some(opening) = self.links.opening.as_mut() {
            opening.pr = Some((repo, id));
        }
        self.open_pr(repo, id, cx);
        // Its tab was open, and could not be read before.
        if matches!(self.reading.detail(), Some(Load::Failed(_))) {
            self.reload_detail(cx);
        }
        self.opening_shows(cx);
    }

    fn no_repository(&mut self, url: &str, subject: &str, at: Place, which: &Which, cx: &mut Context<Self>) {
        let name = at.repo.full_name();
        if at.repo.is_local() {
            let why = format!(
                "It has no origin, so its links open only on the computer it is on, while it is in Settings › \
                 Repositories. This one is in {}.",
                at.repo.workspace
            );
            let headline = format!("{} is not on your list", at.repo.repo);
            return self.links.link_failed(url, &headline, subject, why, cx);
        }
        let here = |c: &murdock_core::config::Connection| {
            c.web_host().is_some_and(|host| host.eq_ignore_ascii_case(at.host()))
        };
        if !self.prefs.connections().iter().any(here) {
            let headline = format!("Not signed in to {}", at.host());
            let why = format!("{name} is there. Sign in, add the repository, then open the link again.");
            self.links.link_failed(url, &headline, subject, why, cx);
            return self.links.mends(Mends::Account);
        }
        let (id, then) = match which {
            Which::Number(id) => (Some(*id), "Add it, and the pull request opens."),
            Which::Branch(_) => (None, "Add it, then open the link again."),
        };
        self.links.link_failed(url, &format!("{name} is not on your list"), subject, then.into(), cx);
        self.links.mends(Mends::Repository(at, id));
    }

    /// The page that a link opened, `key`, has been read, or could not be.
    pub(super) fn link_read(&mut self, key: &DetailKey, kind: Option<ErrorKind>, cx: &mut Context<Self>) {
        let Some(opening) = self.links.opening.as_ref().filter(|o| o.target.as_ref() == Some(key)) else {
            return;
        };
        let read = match &self.reading.detail_key {
            Some(front) if front == key => self.reading.detail(),
            _ => None,
        };
        let (Some((repo, id)), Some(Load::Failed(e))) = (opening.pr, read) else {
            return self.opening_done();
        };
        let (url, subject, why) = (opening.url.clone(), opening.subject.clone(), e.clone());
        let Some(session) = self.repos.session(repo) else { return self.opening_done() };
        let (name, host) = (session.place.repo.full_name(), session.place.host().to_string());
        let (headline, why) = match kind {
            Some(ErrorKind::NotFound) => (
                format!("{name} has no pull request #{id}"),
                format!("{host} knows none of this number that your account may read."),
            ),
            Some(ErrorKind::Auth) => (format!("Not signed in to {host}"), why),
            _ => (format!("Could not read #{id}"), why),
        };
        // What was in front before the link stands again, once this read is laid.
        let (key, main) = (key.clone(), cx.entity());
        cx.defer(move |cx| {
            main.update(cx, |this, cx| {
                if this.reading.detail_key.as_ref() == Some(&key) {
                    this.hop_back(cx);
                }
                this.close_tabs_where(|k| *k == key, cx);
            });
        });
        self.links.link_failed(&url, &headline, &subject, why, cx);
        if kind == Some(ErrorKind::Auth) {
            self.links.mends(Mends::Account);
        }
    }

    pub(super) fn open_url(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(Link::Sync { what, by }) = link::parse(url) {
            self.sync_from_outside(&what, &by, cx);
            return;
        }
        cx.activate(true);
        let (path, base, line, land) = match link::parse(url) {
            Ok(Link::Diff { path, base, line, land }) => (path, base, line, land),
            Ok(Link::Sync { .. }) => return,
            Ok(Link::Pr { at, which }) => return self.open_pr_link(url, at, which, window, cx),
            Ok(Link::Trunk { path, file }) => return self.open_trunk_link(url, &path, file, window, cx),
            Ok(Link::Settings { section }) => {
                match crate::settings::Section::from_link(&section) {
                    Some((crate::settings::Section::Connection, Some(id))) => {
                        let conn = murdock_core::config::Config::load()
                            .ok()
                            .and_then(|c| c.configured().into_iter().find(|c| c.id() == id));
                        match conn {
                            Some(conn) => {
                                self.open_settings(None, window, cx);
                                self.edit_connection(Some(conn), cx);
                            }
                            None => self.fail(format!("Settings has no connection “{id}”")),
                        }
                    }
                    Some((crate::settings::Section::Connection, None)) => {
                        self.open_settings(None, window, cx);
                        self.with_settings(|s| s.pick_provider(crate::settings::first_provider(), cx));
                    }
                    Some((at, _)) => {
                        self.open_settings(None, window, cx);
                        self.show_settings(at, cx);
                    }
                    None => self.fail(format!("Settings has no `{section}`")),
                }
                return;
            }
            Err(e) => {
                let why = format!("{e:#}.");
                self.links.link_failed(url, &format!("Not a link {NAME} knows"), url, why, cx);
                return;
            }
        };
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        self.links.opening.open(Opening::new(url, path.display().to_string()));
        crate::frames::notify(cx);
        let found = self.repos.checkout_at(&path).or_else(|| self.repos.adopt_checkout(&path));
        let Some((repo, branch, root)) = found else {
            if path.exists() && matches!(self.home.rows(), Load::Loading) {
                self.links.held.push(url.to_string());
                return;
            }
            let why = match scan::checkout_at(&path) {
                _ if !path.exists() => {
                    "There is nothing at this path. A worktree that was removed leaves its links behind.".to_string()
                }
                Some(c) if self.repos.iter().any(|r| r.session.repo.same(&c.repo)) => format!(
                    "The checkout at {} is on no branch (detached HEAD), and a change is a branch here.",
                    c.path.display()
                ),
                Some(c) => format!(
                    "It is a checkout of {}, which is not among the picked repositories. Open it in Settings › Repositories, then open the link again.",
                    c.repo.full_name()
                ),
                None => {
                    "No clone or worktree holds it, and a link opens the change of the branch checked out at its path."
                        .to_string()
                }
            };
            self.links.link_failed(url, "Nothing to open at this path", &path.display().to_string(), why, cx);
            return;
        };
        let file = path
            .strip_prefix(&root)
            .ok()
            .map(|rel| rel.to_string_lossy().to_string())
            .filter(|rel| !rel.is_empty());
        tracing::info!(target: "murdock::ui", "link opens {branch}{} in {}", file.as_deref().map(|f| format!(" at {f}")).unwrap_or_default(), root.display());
        if self.settings.is_some() {
            self.close_settings(window, cx);
        }
        self.links.pending_reveal = file.map(|file| (file, line));
        self.links.pending_land = land;
        let link = PendingLink { repo, branch, dir: root, base, url: url.to_string(), retried: false };
        self.open_link_target(link, cx);
    }

    /// The page of the repository checked out at `path`, whatever is checked out there.
    fn open_trunk_link(
        &mut self,
        url: &str,
        path: &std::path::Path,
        file: Option<(String, Option<u32>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = std::fs::canonicalize(path).unwrap_or(path.to_path_buf());
        let named = scan::checkout_at(&path).map(|there| there.repo);
        let stands = self.repos.checkout_at(&path).or_else(|| self.repos.adopt_checkout(&path));
        // On no branch it is known by its name alone.
        let by_name =
            || self.repos.iter().position(|r| named.as_ref().is_some_and(|n| r.session.repo.same(n)));
        let Some(repo) = stands.map(|(repo, ..)| repo).or_else(by_name) else {
            if named.is_some() && matches!(self.home.rows(), Load::Loading) {
                return self.links.held.push(url.to_string());
            }
            let why = match named {
                Some(named) => format!(
                    "It is a checkout of {}, which is not among the picked repositories. Open it in Settings › Repositories, then open the link again.",
                    named.full_name()
                ),
                None => "No clone or worktree is at this path.".to_string(),
            };
            return self.links.link_failed(
                url,
                "No repository to open",
                &path.display().to_string(),
                why,
                cx,
            );
        };
        if self.settings.is_some() {
            self.close_settings(window, cx);
        }
        // It takes the place of a link that still waits for its page.
        if self.links.pending_link.take().is_some() {
            self.links.opening.shut();
            self.links.pending_land = Land::Page;
        }
        match file {
            Some((file, line)) => {
                let at = self.reading.trunks.get(&repo).map(|held| held.page.at.sha.clone());
                let line = line.map(|no| super::diff::Counted { no, of: super::diff::Text::Page(at) });
                self.open_repo_at(repo, file, line, window, cx)
            }
            None => self.open_repo(repo, None, cx),
        }
    }

    pub(super) fn open_link_target(&mut self, link: PendingLink, cx: &mut Context<Self>) {
        self.links.pending_link = None;
        if !matches!(self.home.rows(), Load::Ready(_)) {
            self.links.pending_link = Some(link);
            return;
        }
        let (repo, branch) = (link.repo, link.branch.clone());
        let info = self.info_of(repo, &branch).cloned();
        let has_pr = |i: &BranchInfo| i.page_pr().is_some();
        match (info, link.base.clone()) {
            (Some(info), _) if has_pr(&info) => self.open_info(repo, info, cx),
            (_, Some(base)) => self.open_draft(repo, branch, Some(base), cx),
            (Some(info), None) => self.open_info(repo, info, cx),
            (None, None) if !link.retried => {
                self.links.pending_link = Some(PendingLink { retried: true, ..link });
                if !self.home.reloading() {
                    self.load(cx);
                }
                return;
            }
            (None, None) => {
                let why = format!(
                    "{branch} is checked out there, but it has no commits of its own past trunk and no pull request, so there is no change to read yet. Commit, then open the link again."
                );
                self.links.link_failed(
                    &link.url,
                    "Nothing to read here yet",
                    &link.dir.display().to_string(),
                    why,
                    cx,
                );
                return;
            }
        }
        if matches!(self.reading.detail(), Some(Load::Ready(_))) {
            self.reload_detail(cx);
            self.reload_repo(repo, cx);
        }
        self.opening_shows(cx);
        self.reveal_pending(cx);
    }

    pub(super) fn opening_shows(&mut self, cx: &mut Context<Self>) {
        let Some(opening) = self.links.opening.as_mut() else { return };
        opening.target = self.reading.detail_key.clone();
        if matches!(self.reading.detail(), Some(Load::Ready(_))) {
            self.opening_done();
        }
        crate::frames::notify(cx);
    }

    pub(super) fn opening_done(&mut self) {
        tracing::info!(target: "murdock::ui", "link's change is on screen");
        self.links.opening.shut();
        self.code.focus_tree = true;
    }

    pub(super) fn reveal_pending(&mut self, cx: &mut Context<Self>) {
        // The page in front is not the link's while that waits for the list.
        if self.links.pending_link.is_some() {
            return;
        }
        if self.reading.front().is_some() {
            match std::mem::take(&mut self.links.pending_land) {
                Land::Page => {}
                Land::Overview => {
                    self.reading.set_pane(Pane::Overview);
                    crate::frames::notify(cx);
                }
                Land::Kept(n) => {
                    self.reading.set_pane(Pane::Overview);
                    let at = match self.reading.detail() {
                        Some(Load::Ready(c)) => super::media::numbered(&self.attachments(c), n),
                        _ => None,
                    };
                    match at {
                        Some(at) => self.open_attachment(at, cx),
                        None => self.answer(format!(
                            "this change has no artifact {n}: `{CLI} artifact list` numbers them from 1"
                        )),
                    }
                }
                Land::Artifact(name) => self.land_on_artifact(name, cx),
            }
        }
        let Some((path, line)) = self.links.pending_reveal.clone() else { return };
        let Some((c, view)) = self.reading.front() else { return };
        let at = c.locate(&path, line);
        if let Some((file, row)) = at {
            view.jump(file);
            view.show_line(row, c);
        }
        self.links.pending_reveal = None;
        match at {
            Some((_, row)) => {
                tracing::info!(target: "murdock::ui", "link lands on {path} at row {row}");
                self.reading.set_pane(Pane::Files)
            }
            None => self.answer(format!("this change does not touch {path}")),
        }
        crate::frames::notify(cx);
    }

    /// Artifacts are read after the page shows, and one not read yet is landed on when they are.
    fn land_on_artifact(&mut self, name: String, cx: &mut Context<Self>) {
        self.reading.set_pane(Pane::Overview);
        let reads = matches!(self.reading.detail_key, Some(DetailKey::Pr { repo, .. })
            if self.repos.session(repo).is_some_and(|s| s.forge.native_artifacts()));
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let at = c.artifact_list().iter().position(|s| s.a.name == name);
        match (at, &c.artifacts_unread) {
            // `attachments` lists the artifacts first, in this order.
            (Some(at), _) => self.open_attachment(at, cx),
            (None, None) if c.artifacts.is_none() && reads => {
                self.links.pending_land = Land::Artifact(name);
            }
            (None, Some(why)) => {
                let says = format!("the artifacts were not read: {why}");
                self.answer(says)
            }
            (None, None) => self.answer(format!("this change has no artifact named {name}")),
        }
    }

    pub(super) fn watch_browser(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let changed = cx.background_executor().off(murdock_core::artifact_files::check).await;
                if this
                    .update(cx, |_, cx| {
                        if changed {
                            crate::frames::notify(cx)
                        }
                    })
                    .is_err()
                {
                    break;
                }
                let every = if murdock_core::artifact_files::problem().is_some() { 4 } else { 60 };
                cx.background_executor().timer(std::time::Duration::from_secs(every)).await;
            }
        })
        .detach();
    }

    pub(super) fn sync_from_outside(&mut self, what: &str, by: &By, cx: &mut Context<Self>) {
        if self.hears_later(what, by) {
            return;
        }
        tracing::info!(target: "murdock::ui", what, "sync from outside");
        murdock_core::secrets::ask_again();
        if what == "packs" {
            self.reload_packs(cx);
        }
        self.reload_prefs(cx);
        if let Some(id) = &self.prefs.ui.theme
            && std::env::var_os("MURDOCK_THEME").is_none()
        {
            crate::theme::pick(id);
        }
        if let Some(s) = self.settings.as_mut() {
            s.config_changed();
        }
        self.read_unpicked(cx);
        crate::frames::notify(cx);
        if let By::Command(at) = by
            && !self.attended()
        {
            // The settings are of every repository.
            let of_one = matches!(what, "pr" | "stack" | "artifacts");
            let wrote = at.as_deref().filter(|_| of_one).and_then(|at| self.repo_at(at));
            match wrote {
                Some(repo) => self.read_written(repo, cx),
                None => self.window.missed = true,
            }
            // The page of work here is read from git alone.
            let of = self.reading.detail_key.as_ref().map(|key| key.change());
            if self.reading.detail.is_some() && !matches!(of, Some(super::tabs::ChangeKey::Pr { .. })) {
                self.reload_detail(cx);
            }
            return;
        }
        self.reread_default_reviewers(cx);
        if self.reading.detail.is_some() {
            self.reload_detail(cx);
        }
        self.reload_list(cx);
    }

    fn repo_at(&mut self, path: &std::path::Path) -> Option<usize> {
        let there = self.repos.checkout_at(path).or_else(|| self.repos.adopt_checkout(path));
        there.map(|(repo, ..)| repo)
    }

    pub(super) fn watch_themes(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(THEMES_EVERY).await;
                let changed = cx.background_executor().off(crate::theme::user::reload).await;
                if this.update(cx, |_, _| ()).is_err() {
                    break;
                }
                if changed {
                    crate::theme::repick();
                    let id = crate::theme::picked().id;
                    tracing::info!(target: "murdock::ui", id, "theme files changed, redrawing");
                    let _ = this.update(cx, |this, cx| {
                        if let Some(s) = this.settings.as_mut() {
                            s.config_changed();
                        }
                        crate::frames::notify(cx);
                    });
                    cx.update(|cx| cx.refresh_windows());
                }
            }
        })
        .detach();
    }

    pub(super) fn start_links(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LINK_EVERY).await;
                let mut urls = crate::take_urls();
                let Ok(held) = this.update(cx, |this, _| {
                    // A checkout is found by the list, and a pull request's repository as soon as it is opened.
                    let listed = !matches!(this.home.rows(), Load::Loading);
                    let opened = !this.repos.is_empty();
                    let goes = |url: &mut String| listed || opened && is_pr_link(url);
                    this.links.held.extract_if(.., goes).collect::<Vec<_>>()
                }) else {
                    break;
                };
                urls.splice(0..0, held);
                if urls.is_empty() {
                    continue;
                }
                let Some(handle) = cx.update(|cx| cx.windows().first().copied()) else {
                    break;
                };
                let opened = cx.update_window(handle, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        for url in &urls {
                            this.open_url(url, window, cx);
                        }
                    })
                });
                if opened.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn render_opening(&self, o: &Opening, t: &Theme, cx: &mut Context<Self>) -> Modal {
        let path = |text: &str| {
            div().flex().flex_wrap().font_family(mono()).typeset(t, Role::SmallMuted).children(
                text.split_inclusive('/').enumerate().map(|(i, seg)| {
                    let tie = if i == 0 { select::Tie::Line } else { select::Tie::Cut };
                    select::read(seg.to_string()).tie(tie)
                }),
            )
        };
        let close = |label: &'static str| {
            button("opening-cancel", label)
                .room_for(["Cancel", "Close"])
                .small()
                .outlined()
                .shortcut("back")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.links.close_opening(cx)))
        };
        let card = match &o.failed {
            None => {
                let step = if o.target.is_some() { "Loading the change" } else { "Finding the change" };
                dialog("opening", DialogWidth::Narrow)
                    .title(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(spinner(t.text_muted))
                            .child(select::read(format!("Opening {}", o.name))),
                    )
                    .about(step)
                    .child(path(&o.subject))
                    .lead(close("Cancel"))
            }
            Some(miss) => {
                let (mends, primary) = (miss.mends.clone(), miss.mends != Mends::Settings);
                let label = match &miss.mends {
                    Mends::Settings => "Open settings",
                    Mends::Repository(..) => "Find it in Settings",
                    Mends::Account => "Sign in",
                };
                let mend = button("link-settings", label).small().on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| {
                        this.links.close_opening(cx);
                        match mends.clone() {
                            Mends::Settings => this.open_settings(None, window, cx),
                            Mends::Repository(at, id) => this.find_in_settings(at.repo, id, window, cx),
                            Mends::Account => {
                                this.open_settings(None, window, cx);
                                this.show_settings(Section::Connection, cx);
                            }
                        }
                    },
                ));
                let mend = if primary { mend.primary() } else { mend.outlined() };
                let again = button("link-retry", "Try again").small();
                let again = if primary { again.outlined() } else { again.primary() };
                let retry = o.url.clone();
                let copy = if is_pr_link(&o.url) { link::web(&o.url) } else { o.url.clone() };
                let again = again.on_click(
                    cx.listener(move |this, _: &ClickEvent, window, cx| this.open_url(&retry, window, cx)),
                );
                let (first, last) = if primary { (again, mend) } else { (mend, again) };
                dialog("opening", DialogWidth::Narrow)
                    .title(miss.headline.clone())
                    .child(div().typeset(t, Role::SmallMuted).child(select::read(miss.why.clone())))
                    .child(path(&o.subject))
                    // Where Cancel was, so that a press on that cannot land on another.
                    .lead(close("Close"))
                    .action(button("link-copy", "Copy the link").small().outlined().on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.copy_text("the link", copy.clone(), cx),
                    )))
                    .action(first)
                    .action(last)
            }
        }
        .high(OPENING)
        .draw(t);
        modal(t, card, crate::layer::OVER_DIALOG)
            .stands()
            .shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.links.close_opening(cx)))
    }
}

/// grid: room for why a link did not open, in three lines, and the address in two.
const OPENING: f32 = 260.;

impl super::state::Links {
    /// Another link takes the place of what an earlier one still waits for.
    fn forget_waiting(&mut self) {
        (self.pending_link, self.pending_reveal, self.pending_land) = (None, None, Land::Page);
    }

    fn signed_out(&mut self, url: &str, at: &Place, subject: &str, why: &str, cx: &mut Context<Main>) {
        let headline = format!("Not signed in to {}", at.host());
        self.link_failed(url, &headline, subject, format!("{why}."), cx);
        self.mends(Mends::Account);
    }

    fn mends(&mut self, mends: Mends) {
        if let Some(miss) = self.opening.as_mut().and_then(|o| o.failed.as_mut()) {
            miss.mends = mends;
        }
    }

    pub(super) fn close_opening(&mut self, cx: &mut Context<Main>) {
        if self.opening.shut().is_some_and(|o| o.target.is_none()) {
            self.pending_link = None;
            self.held.clear();
            self.pending_reveal = None;
            self.pending_land = Land::Page;
        }
        crate::frames::notify(cx);
    }

    pub(super) fn link_failed(
        &mut self,
        url: &str,
        headline: &str,
        subject: &str,
        why: String,
        cx: &mut Context<Main>,
    ) {
        tracing::info!(target: "murdock::ui", "link opens nothing: {subject}: {why}");
        (self.pending_reveal, self.pending_land) = (None, Land::Page);
        let mut opening = Opening::new(url, subject.to_string());
        opening.failed = Some(LinkMiss { headline: headline.to_string(), why, mends: Mends::Settings });
        self.opening.open(opening);
        crate::frames::notify(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A press on Cancel as the link fails lands on Close, however long the reason is.
    #[gpui::test]
    fn a_link_that_fails_leaves_its_cancel_where_it_was(cx: &mut gpui::TestAppContext) {
        let (main, cx, ..) = crate::app::ops::asked_merge_wiring::window(cx);
        let url = "https://bitbucket.org/acme/webapp/pull-requests/7";
        let mut still = crate::app::keyboard::tests::Still::of(&["button opening-cancel"]);
        let shown = |cx: &mut gpui::VisualTestContext, why: Option<String>| {
            main.update(cx, |m, cx| {
                m.settings = None;
                match why {
                    None => m.links.opening.open(Opening::new(url, url.to_string())),
                    Some(why) => m.links.link_failed(url, "It is not here", url, why, cx),
                }
                crate::frames::notify(cx);
            });
            (0..12).for_each(|_| crate::app::keyboard::tests::later(cx, 30));
        };
        shown(cx, None);
        still.holds(cx, "while it opens");
        for lines in [1, 30] {
            shown(cx, Some("Nothing here knows of it. ".repeat(lines)));
            still.holds(cx, format!("{lines} sentences"));
        }
    }

    /// A link that waits for its page, or opens none, spends nothing on the page that is in front.
    #[gpui::test]
    fn a_link_lands_only_on_its_own_page(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, _, dir) = crate::app::detail::read::follows_writes::page_up(cx);
        let link = |retried| PendingLink {
            repo: 0,
            branch: "new".into(),
            dir: dir.path().to_path_buf(),
            base: None,
            url: String::new(),
            retried,
        };
        main.update(cx, |m, cx| {
            m.settings = None;
            m.home.list.settle(Load::Ready(Default::default()));
            m.reading.set_pane(Pane::Files);
            m.links.pending_reveal = Some(("dir/a.rs".into(), Some(1)));
            m.links.pending_land = Land::Overview;
            m.open_link_target(link(false), cx);
            assert!(m.links.pending_link.is_some(), "it waits for the list");
            m.reveal_pending(cx);
            assert_eq!(m.links.pending_reveal, Some(("dir/a.rs".into(), Some(1))));
            assert!(matches!(m.links.pending_land, Land::Overview) && m.reading.pane == Pane::Files);

            m.open_link_target(link(true), cx);
            assert!(m.links.opening.as_ref().is_some_and(|o| o.failed.is_some()));
            m.reveal_pending(cx);
            assert!(m.links.pending_reveal.is_none() && m.reading.pane == Pane::Files);
        });
    }

    /// A window whose one repository has a local branch `new`, `feat` as an open pull request, and what of the disk and
    /// the host may not change.
    fn linked(
        cx: &mut gpui::TestAppContext,
    ) -> (gpui::Entity<Main>, &mut gpui::VisualTestContext, Place, u64, tempfile::TempDir) {
        let (main, cx, fake, id, dir) = crate::app::detail::read::follows_writes::page_up(cx);
        let git = |args: &[&str]| {
            let ran =
                std::process::Command::new("git").arg("-C").arg(dir.path()).args(args).output().unwrap();
            assert!(ran.status.success(), "{args:?}: {}", String::from_utf8_lossy(&ran.stderr));
        };
        let who = ["-c", "user.name=a", "-c", "user.email=a@example.invalid"];
        git(&[&who[..], &["commit", "-q", "--allow-empty", "-m", "first"]].concat());
        let bare = dir.path().join("origin.git");
        let at = bare.to_str().unwrap();
        git(&["init", "-q", "--bare", "-b", "main", at]);
        git(&["remote", "add", "origin", at]);
        git(&["push", "-q", "origin", "main", "main:feat"]);
        fake.moves_refs(&bare);
        git(&["checkout", "-q", "-b", "new"]);
        git(&[&who[..], &["commit", "-q", "--allow-empty", "-m", "second"]].concat());
        let place = main.update(cx, |m, _| {
            m.settings = None;
            m.home.list.settle(Load::Ready(Default::default()));
            let session = std::sync::Arc::get_mut(&mut m.repos[0].session).expect("nothing reads it now");
            let (provider, workspace, repo) = (None, "acme".into(), "webapp".into());
            session.place = Place::on("bitbucket.org", RepoRef { provider, workspace, repo });
            session.place.clone()
        });
        (main, cx, place, id, dir)
    }

    fn says(m: &Main) -> Option<(&str, &str, &Mends)> {
        let miss = m.links.opening.as_ref()?.failed.as_ref()?;
        Some((&miss.headline, &miss.why, &miss.mends))
    }

    #[gpui::test]
    fn a_pull_requests_link_opens_it_and_a_branchs_link_what_it_is_now(cx: &mut gpui::TestAppContext) {
        let (main, cx, place, id, _dir) = linked(cx);
        let open = |cx: &mut gpui::VisualTestContext, which| {
            let url = place.url(&which);
            main.update_in(cx, |m, window, cx| m.open_url(&url, window, cx));
            cx.run_until_parked();
            main.read_with(cx, |m, _| m.reading.detail_key.clone())
        };
        let branch = |name: &str| Which::Branch(name.into());
        assert_eq!(open(cx, branch("new")), Some(DetailKey::Draft { repo: 0, branch: "new".into() }));
        main.read_with(cx, |m, _| assert!(says(m).is_none()));
        let pr = Some(DetailKey::Pr { repo: 0, id });
        let at = open(cx, branch("feat"));
        main.read_with(cx, |m, _| assert!(says(m).is_none(), "{:?}", says(m)));
        assert_eq!(at, pr, "it is the pull request once it has one");
        open(cx, branch("new"));
        assert_eq!(open(cx, Which::Number(id)), pr);
        for (name, headline) in [("old", "“old” is not here any more"), ("main", "“main” is the trunk")]
        {
            assert_eq!(open(cx, branch(name)), pr, "the page in front stays");
            main.read_with(cx, |m, _| assert!(says(m).unwrap().0.starts_with(headline), "{:?}", says(m)));
        }
        assert_eq!(open(cx, Which::Number(999)), pr, "no broken page is left in front");
        main.read_with(cx, |m, _| {
            assert!(says(m).unwrap().0.ends_with("has no pull request #999"), "{:?}", says(m))
        });
    }

    /// What the menus copy is a web address, and pasting it leads back.
    #[gpui::test]
    fn a_copied_link_is_for_the_web_and_opens_when_pasted(cx: &mut gpui::TestAppContext) {
        let (main, cx, _, id, _dir) = linked(cx);
        main.read_with(cx, |m, _| {
            let session = &m.repos[0].session;
            session.branch_states_over(Some(&session.refs().unwrap())).map(drop).unwrap();
        });
        let draft = DetailKey::Draft { repo: 0, branch: "new".into() };
        for (pr, key) in [(None, draft), (Some(id), DetailKey::Pr { repo: 0, id })] {
            let copied = main.read_with(cx, |m, _| m.link_to(0, pr, Some("new"))).unwrap();
            assert!(copied.starts_with(murdock_core::brand::WEB_LINK), "{copied}");
            main.update_in(cx, |m, window, cx| {
                m.copy_text("the link", copied, cx);
                m.paste_link(window, cx);
            });
            cx.run_until_parked();
            main.read_with(cx, |m, _| assert_eq!(m.reading.detail_key.as_ref(), Some(&key)));
        }
    }

    /// A link can start the app: it waits for the repositories, and then needs no list.
    #[gpui::test]
    fn a_link_waits_until_the_repositories_are_opened(cx: &mut gpui::TestAppContext) {
        let (main, cx, place, id, _dir) = linked(cx);
        let url = place.url(&Which::Number(id));
        let repos = main.update(cx, |m, _| {
            m.home.list = crate::app::Read::new();
            std::mem::take(&mut m.repos.0)
        });
        main.update_in(cx, |m, window, cx| m.open_url(&url, window, cx));
        main.read_with(cx, |m, _| assert!(says(m).is_none() && m.links.held == [url.clone()]));
        main.update(cx, |m, _| m.repos.0 = repos);
        main.update(cx, |m, cx| m.start_links(cx));
        cx.executor().advance_clock(LINK_EVERY * 2);
        cx.run_until_parked();
        main.read_with(cx, |m, _| {
            assert!(m.links.held.is_empty() && says(m).is_none());
            assert_eq!(m.reading.detail_key, Some(DetailKey::Pr { repo: 0, id }));
        });
    }

    /// A link to what is not on the list offers it, and adds and asks nothing by itself.
    #[gpui::test]
    fn a_link_adds_no_repository(cx: &mut gpui::TestAppContext) {
        let (main, cx, _, _, _dir) = linked(cx);
        let config = |cx: &mut gpui::VisualTestContext| {
            main.read_with(cx, |m, _| (m.repos.len(), m.catalog.opening_repo.is_some()))
        };
        let before = config(cx);
        for (url, mends) in [
            ("pr/github.com/acme/webapp/12", Mends::Account),
            ("pr/github.com/acme/webapp:feat", Mends::Account),
            ("pr/local/tmp/gone/.git:feat", Mends::Settings),
        ] {
            let url = format!("{}{url}", murdock_core::brand::LINK);
            main.update_in(cx, |m, window, cx| m.open_url(&url, window, cx));
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                assert_eq!(says(m).unwrap().2, &mends, "{url}");
                assert!(m.settings.is_none() && m.links.pending_open.is_none(), "nothing goes on by itself");
            });
        }
        assert_eq!(config(cx), before);
    }
}
