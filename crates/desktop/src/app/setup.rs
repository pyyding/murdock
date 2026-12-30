use super::{Main, OrGone, Repo};
use crate::off::Off;
use crate::{
    field::TextField,
    session::current_repo,
    settings::{Section, Settings, Wrong, widgets::Problem},
};
use anyhow::Context as _;
use gpui::{Context, Entity, Window};
use murdock_core::{
    config::{Config, Connection, PickedRepo, RepoRef},
    forge::{
        ProviderKind,
        directory::{self, RepoSummary},
        expiry,
        probe::ProbeError,
    },
    git::Git,
    notice,
    session::repositories::{Connected, add_folder, connect_account},
};
use murdock_kit::list::Step;
use std::sync::Arc;

impl crate::settings::Settings {
    pub(crate) fn pick_provider(&mut self, kind: ProviderKind, cx: &mut Context<Main>) {
        self.section = Section::Connection;
        self.edit(None, cx);
        self.kind = kind;
        self.autofocus = Some(self.name.clone());
        crate::frames::notify(cx);
    }

    /// Sign the connection `id` in again: its own entry opened for editing, so nothing else of it
    /// is lost, or a new one of that name when the file no longer has it.
    pub(crate) fn sign_in_again(&mut self, kind: ProviderKind, id: &str, cx: &mut Context<Main>) {
        if self.from_env.iter().any(|e| e == id) {
            return;
        }
        match self.configured.iter().find(|c| c.id() == id).cloned() {
            Some(conn) => self.edit_connection(Some(conn), cx),
            None => {
                self.pick_provider(kind, cx);
                if id != kind.to_string() {
                    self.name.update(cx, |f, cx| f.set_text(id, cx));
                }
                self.autofocus = Some(self.token.clone());
            }
        }
        crate::frames::notify(cx);
    }

    pub(crate) fn pick_tracker(
        &mut self,
        kind: Option<murdock_core::tracker::TrackerKind>,
        cx: &mut Context<Main>,
    ) {
        self.tracker = kind;
        self.outcome = None;
        crate::frames::notify(cx);
    }

    pub(crate) fn sync_usage(&mut self, cx: &mut Context<Main>) {
        if self.usage.syncing {
            return;
        }
        self.usage.syncing = true;
        self.usage.error = None;
        let read = cx.background_executor().off(crate::remote_cli::sync_usage);
        cx.spawn(async move |this, cx| {
            let synced = read.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(s) = &mut this.settings {
                    s.usage.syncing = false;
                    match synced {
                        Ok(all) => s.usage.machines = all,
                        Err(e) => s.usage.error = Some(format!("{e:#}")),
                    }
                    crate::frames::notify(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn edit_connection(&mut self, conn: Option<Connection>, cx: &mut Context<Main>) {
        self.section = Section::Connection;
        self.lit = None;
        self.edit(conn, cx);
        crate::frames::notify(cx);
    }
}

impl Main {
    /// Put a folder picked in the system's own dialog into `field`: Finder on macOS, the desktop
    /// portal's chooser on Linux. Typing the path stays the other way in.
    /// The answer is put only where the dialog was opened from: a pick that comes back after
    /// the form moved to another connection, or closed, is dropped.
    pub(crate) fn browse_folder(&mut self, field: Entity<TextField>, cx: &mut Context<Self>) {
        let form = |this: &Self| this.settings.as_ref().map(|s| (s.section, s.editing.clone(), s.kind));
        let opened = form(self);
        self.ask_folder("Choose", ". Type the path instead.", cx, move |this, path, cx| {
            let Some(path) = path.filter(|_| form(this) == opened) else { return };
            let text = murdock_core::config::home_short(&path);
            field.update(cx, |f, cx| f.set_text(&text, cx));
            crate::frames::notify(cx);
        });
    }

    /// Asks for a folder with the system's dialog. `then` hears nothing when it was cancelled. `advice` ends the
    /// message where no dialog opens.
    pub(super) fn ask_folder(
        &mut self,
        button: &'static str,
        advice: &'static str,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Option<std::path::PathBuf>, &mut Context<Self>) + 'static,
    ) {
        let picked = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(button.into()),
        });
        cx.spawn(async move |this, cx| {
            let answer = picked.await;
            this.update(cx, |this, cx| match answer {
                Ok(Ok(answer)) => then(this, answer.into_iter().flatten().next(), cx),
                Ok(Err(e)) => this.fail(format!("The folder dialog did not open: {e:#}{advice}")),
                Err(_) => {}
            })
            .or_gone();
        })
        .detach();
    }

    /// The pull request of a link that waited for this repository.
    fn open_what_waited(&mut self, ix: usize, cx: &mut Context<Self>) {
        let here = &self.repos[ix].session.repo;
        if let Some((_, id)) = self.links.pending_open.take_if(|(repo, _)| repo.same(here)) {
            self.open_pr(ix, id, cx);
        }
    }

    pub(crate) fn with_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        if let Some(settings) = &mut self.settings {
            f(settings);
        }
    }

    /// The page of one connection, which says where its files go.
    pub(crate) fn edit_connection(&mut self, conn: Option<Connection>, cx: &mut Context<Self>) {
        self.with_settings(|s| s.edit_connection(conn, cx));
        self.look_where_files_go(cx);
    }

    pub(crate) fn edit_origin(
        &mut self,
        picked: Option<PickedRepo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(s) = &mut self.settings {
            s.origin_repo = picked;
            s.picker.wrong.take_if(|w| w.field.as_ref() == Some(&s.origin_url));
            s.origin_url.update(cx, |input, cx| input.set_text("", cx));
            if s.origin_repo.is_some() {
                window.focus(&s.origin_url.read(cx).focus_handle.clone(), cx);
            } else {
                self.leave_field(window, cx);
            }
        }
        crate::frames::notify(cx);
    }

    pub(crate) fn open_local_repo(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.settings else { return };
        let path = std::path::PathBuf::from(s.local_path.read(cx).text(cx).trim());
        self.save(
            move || add_folder(&path),
            cx,
            |this, added, cx| {
                match added {
                    Ok(added) => {
                        this.with_settings(|s| {
                            s.local_path.update(cx, |f, cx| f.set_text("", cx));
                            s.picker.wrong = None;
                            s.added = None;
                        });
                        if let Some(says) = added.left_out() {
                            this.notice(notice::Tone::Warning, says);
                        }
                        let one = added.repos.into_iter().next().filter(|_| added.place.is_none());
                        this.after_picking(one, cx);
                        this.load_checkouts(cx);
                    }
                    Err(e) => this.with_settings(|s| {
                        let field = Some(s.local_path.clone());
                        s.picker.wrong = Some(Wrong { says: format!("{e:#}"), field });
                    }),
                }
                crate::frames::notify(cx);
            },
        );
    }

    pub(crate) fn forget_place(&mut self, place: std::path::PathBuf, cx: &mut Context<Self>) {
        self.save(
            move || Config::write_place(&place, false),
            cx,
            |this, left, cx| {
                if let Err(e) = left {
                    this.fail(format!("{e:#}"));
                }
                this.load_checkouts(cx);
            },
        );
    }

    pub(crate) fn open_added(&mut self, repo: &RepoRef, window: &mut Window, cx: &mut Context<Self>) {
        self.close_settings(window, cx);
        if let Some(ix) = self.repos.iter().position(|r| r.session.repo.same(repo)) {
            self.set_place(super::selector::Place::repo(ix), cx);
        }
    }

    pub(super) fn open_local_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(None, window, cx);
        self.show_settings(Section::Repositories, cx);
        self.with_settings(|s| s.autofocus = Some(s.local_path.clone()));
        crate::frames::notify(cx);
    }

    pub(super) fn open_origin_form(&mut self, repo: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repos.get(repo).map(|r| r.session.repo.clone()) else { return };
        self.open_repo_settings(repo.clone(), window, cx);
        let picked = self.settings.as_ref().and_then(|s| s.picker.picked(&repo).cloned());
        if picked.is_some() {
            self.edit_origin(picked, window, cx);
        }
    }

    pub(crate) fn save_origin(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.settings else { return };
        let Some(picked) = s.origin_repo.clone() else { return };
        let url = s.origin_url.read(cx).text(cx).trim().to_string();
        let (at, origin) = (picked.path.clone(), url.clone());
        let write = move || {
            let path = at.as_ref().context("repository directory is missing")?;
            Git::open(path)?.add_origin(&origin)
        };
        self.save(write, cx, move |this, wrote, cx| {
            // Another may be asked for by now.
            let mut asks = this
                .settings
                .as_mut()
                .filter(|s| s.origin_repo.as_ref().is_some_and(|r| r.path == picked.path));
            match wrote {
                Ok(_) => {
                    if let Some(s) = &mut asks {
                        s.origin_repo = None;
                        s.picker.wrong = None;
                    }
                    if let (Some(s), Some(path)) = (&mut this.settings, picked.path) {
                        s.picker.origins.insert(path, url);
                    }
                    this.answer(
                        "Origin added. Nothing fetched or pushed. Connect its host to publish pull requests.",
                    );
                    this.load_checkouts(cx);
                    this.load(cx);
                }
                Err(e) => match asks {
                    Some(s) => {
                        let field = Some(s.origin_url.clone());
                        s.picker.wrong = Some(Wrong { says: format!("{e:#}"), field });
                    }
                    None => this.fail(format!("origin not added: {e:#}")),
                },
            }
        });
    }

    pub(crate) fn open_settings(
        &mut self,
        reason: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        tracing::info!(target: "murdock::ui", "settings");
        self.step_aside(cx);
        self.history.hovered_day = None;
        self.close_onboarding(cx);
        match &mut self.settings {
            Some(settings) => settings.reason = reason.map(Into::into),
            None => {
                self.settings = Some(Settings::new(reason, window, cx));
                self.show_languages();
                self.load_checkouts(cx);
            }
        }
        self.tell_settings_repos();
        crate::frames::notify(cx);
    }

    /// Settings at the row `at` of Artifacts.
    pub(crate) fn open_artifact_settings(
        &mut self,
        at: gpui::ElementId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(None, window, cx);
        self.show_settings(Section::Artifacts, cx);
        if let Some(s) = &mut self.settings {
            s.lit = Some(at);
            s.autofocus = None;
            s.scroll_pending = true;
        }
        self.leave_field(window, cx);
        crate::frames::notify(cx);
    }

    pub(super) fn open_agent_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(None, window, cx);
        self.show_settings(Section::Agents, cx);
    }

    pub(super) fn open_repo_settings(&mut self, repo: RepoRef, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(None, window, cx);
        self.show_settings(Section::Repositories, cx);
        if let Some(s) = &mut self.settings {
            s.lit = s.repo_row_id(&repo);
            s.autofocus = None;
            s.scroll_pending = s.lit.is_some();
        }
        self.leave_field(window, cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn open_directory_repo(
        &mut self,
        connection: String,
        summary: RepoSummary,
        cx: &mut Context<Self>,
    ) {
        self.open_directory(connection, summary, false, cx);
    }

    pub(crate) fn open_directory(
        &mut self,
        connection: String,
        summary: RepoSummary,
        stay: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self.repos.iter().position(|r| r.session.repo.same(&summary.repo)) {
            if stay {
                self.added_found(&summary.repo, None);
                crate::frames::notify(cx);
                return;
            }
            self.drop_settings();
            self.set_place(super::selector::Place::repo(ix), cx);
            self.open_what_waited(ix, cx);
            return;
        }
        if self.catalog.opening_repo.as_ref().is_some_and(|r| r.same(&summary.repo)) {
            return;
        }
        self.catalog.opening_repo = Some(summary.repo.clone());
        self.note(format!("opening {}…", summary.repo.full_name()));
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let repo = summary.repo.clone();
            let result = cx
                .background_executor()
                .off(move || crate::session::open_repository(connection, summary))
                .await;
            this.update(cx, |this, cx| {
                let selected = this.catalog.opening_repo.as_ref().is_some_and(|r| r.same(&repo));
                if selected {
                    this.catalog.opening_repo = None;
                }
                match result {
                    Ok(session) => {
                        let ix = if let Some(ix) = this.repos.iter().position(|r| r.session.repo.same(&repo))
                        {
                            ix
                        } else {
                            let ix = this.repos.len();
                            this.repos.push(Repo::of(Arc::new(session)));
                            this.reload_repo(ix, cx);
                            this.catch_up_languages(murdock_core::intel::ready::Pace::WhenDue, cx);
                            ix
                        };
                        this.added_found(&repo, None);
                        if selected && stay {
                            this.answer(format!("added {}", repo.full_name()));
                            this.tell_settings_repos();
                            this.load_checkouts(cx);
                        } else if selected {
                            this.note(format!("opened {}", repo.full_name()));
                            this.drop_settings();
                            this.set_place(super::selector::Place::repo(ix), cx);
                            this.open_what_waited(ix, cx);
                        }
                    }
                    Err(e) => {
                        let says = format!("opening {} failed: {e:#}", repo.full_name());
                        this.added_found(&repo, Some(says.clone()));
                        this.fail(says)
                    }
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// Where the clones of its owner are, or a folder asked for.
    fn folder_for_a_clone(
        &mut self,
        repo: &RepoRef,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, std::path::PathBuf, &mut Context<Self>) + 'static,
    ) {
        let of = repo.clone();
        cx.spawn(async move |this, cx| {
            let folder =
                cx.background_executor().off(move || Config::load().ok().and_then(|cfg| cfg.folder_for(&of)));
            let folder = folder.await;
            this.update(cx, |this, cx| match folder {
                Some(folder) => then(this, folder, cx),
                None => this.ask_folder("Clone here", "", cx, |this, answer, cx| {
                    if let Some(folder) = answer {
                        then(this, folder, cx)
                    }
                }),
            })
            .or_gone();
        })
        .detach();
    }

    pub(crate) fn clone_added(&mut self, picked: &PickedRepo, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else { return };
        if settings.picker.busy.is_some() {
            return;
        }
        let repo = picked.repo.clone();
        let Some(conn) = Config::load().ok().and_then(|c| c.connection_of(&repo).ok()) else {
            let says = format!("no one account reads {}", repo.full_name());
            settings.picker.wrong = Some(Wrong { says, field: None });
            crate::frames::notify(cx);
            return;
        };
        self.folder_for_a_clone(&repo.clone(), cx, |this, folder, cx| {
            this.clone_added_into(folder, conn, repo, cx)
        });
    }

    fn clone_added_into(
        &mut self,
        folder: std::path::PathBuf,
        conn: Connection,
        repo: RepoRef,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings.as_mut().filter(|s| s.picker.busy.is_none()) else { return };
        tracing::info!(target: "murdock::ui", "clone {} from settings", repo.full_name());
        settings.picker.busy = Some(repo.clone());
        settings.picker.wrong = None;
        self.note(format!(
            "cloning {} into {}…",
            repo.full_name(),
            murdock_core::config::home_short(&folder)
        ));
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .off({
                    let repo = repo.clone();
                    move || directory::clone_under(&conn, &directory::find(&conn, &repo)?, &folder)
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(settings) = &mut this.settings {
                    settings.picker.busy = None;
                }
                match result {
                    Ok(dest) => this.answer(format!("cloned {} into {}", repo.full_name(), dest.display())),
                    Err(e) => {
                        if let Some(settings) = &mut this.settings {
                            settings.picker.wrong = Some(Wrong { says: format!("{e:#}"), field: None });
                        }
                        this.fail(format!("clone failed: {e:#}"))
                    }
                }
                this.after_pick(cx);
                this.load_checkouts(cx);
            })
            .or_gone();
        })
        .detach();
    }

    pub(crate) fn clone_listed(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.catalog.cloning.is_some() {
            return;
        }
        let Some(r) = self.repos.get(ix) else { return };
        let repo = r.session.repo.clone();
        let conn = match r.session.config.connection_of(&repo) {
            Ok(conn) => conn,
            Err(e) => return self.fail(e.says(&repo)),
        };
        self.folder_for_a_clone(&repo.clone(), cx, |this, folder, cx| {
            this.clone_listed_into(folder, conn, repo, cx)
        });
    }

    fn clone_listed_into(
        &mut self,
        folder: std::path::PathBuf,
        conn: Connection,
        repo: RepoRef,
        cx: &mut Context<Self>,
    ) {
        if self.catalog.cloning.is_some() {
            return;
        }
        let listed = self
            .catalog
            .directory
            .iter()
            .filter(|w| w.connection == conn.id())
            .flat_map(|w| &w.repos)
            .find(|s| s.repo.same(&repo) && s.clone_url().is_some())
            .cloned();
        tracing::info!(target: "murdock::ui", "clone {}", repo.full_name());
        self.catalog.cloning = Some(repo.clone());
        self.card_waits_for(&repo, super::no_clone::CLONING);
        self.note(format!(
            "cloning {} into {}…",
            repo.full_name(),
            murdock_core::config::home_short(&folder)
        ));
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let of = repo.clone();
            let result = cx
                .background_executor()
                .off(move || {
                    let summary = match listed {
                        Some(summary) => summary,
                        None => directory::find(&conn, &of)?,
                    };
                    let dest = directory::clone_under(&conn, &summary, &folder)?;
                    let session = crate::session::open_repository(conn.id(), summary)?;
                    anyhow::Ok((dest, session))
                })
                .await;
            this.update(cx, |this, cx| {
                this.catalog.cloning = None;
                match result {
                    Ok((dest, session)) => {
                        let name = session.repo.full_name();
                        this.has_a_clone(session, cx);
                        this.answer(format!("cloned {name} into {}", dest.display()));
                    }
                    Err(e) => this.got_no_clone(&repo, format!("clone failed: {e:#}"), cx),
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    pub(crate) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_settings();
        self.links.pending_open = None;
        self.reload_prefs(cx);
        self.leave_field(window, cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn remove_connection(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else { return };
        if settings.removing.as_deref() != Some(id.as_str()) {
            settings.removing = Some(id);
            crate::frames::notify(cx);
            return;
        }
        tracing::info!(target: "murdock::ui", "remove connection {id}");
        settings.removing = None;
        // The form leaves it now: what is typed while the file is written stays.
        if settings.editing.as_deref() == Some(id.as_str()) {
            let first = settings.connections.iter().find(|c| c.id() != id).cloned();
            settings.edit(first, cx);
        }
        crate::frames::notify(cx);
        let of = id.clone();
        self.save_and_reread(
            move || Config::drop_connection(&of),
            cx,
            move |this, wrote, cx| {
                match wrote {
                    Ok(_) => this.answer(format!("removed the connection “{id}”; the clones stay")),
                    Err(e) => this.fail(format!("remove failed: {e:#}")),
                }
                this.after_pick(cx);
                this.load_checkouts(cx);
            },
        );
    }

    pub(crate) fn show_settings(&mut self, section: Section, cx: &mut Context<Self>) {
        self.drop_selection();
        let picked = !self.repos.is_empty();
        if let Some(settings) = &mut self.settings {
            settings.agent_prompt.picked = picked;
            // The Connection pane named alone is "Add a connection": an empty form, never the
            // one last loaded into it, whose Save would edit that connection instead.
            if section == Section::Connection {
                settings.pick_provider(crate::settings::first_provider(), cx);
            }
            settings.section = section;
            settings.lit = None;
            settings.added = None;
        }
        self.tell_settings_repos();
        if section == Section::Requests {
            self.read_requests(cx);
        }
        if section == Section::Agents {
            self.read_agent_line(cx);
        }
        if section == Section::Developer {
            self.with_settings(|s| s.sync_usage(cx));
        }
        if matches!(section, Section::Languages | Section::Repositories) {
            self.read_languages(cx);
        }
        if section == Section::Artifacts {
            self.look_where_files_go(cx);
            self.look_at_pages_where_wanted(cx);
        }
        crate::frames::notify(cx);
    }

    pub(crate) fn read_requests(&mut self, cx: &mut Context<Self>) {
        let read = cx.background_executor().off(murdock_core::requests::read);
        cx.spawn(async move |this, cx| {
            let ledger = read.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(s) = &mut this.settings {
                    s.requests = Some(ledger);
                    crate::frames::notify(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn add_workspace(&mut self, connection: Option<String>, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else { return };
        let workspace = settings.workspaces.read(cx).text(cx).trim().to_string();
        if workspace.is_empty() {
            let field = Some(settings.workspaces.clone());
            settings.picker.wrong = Some(Wrong { says: "enter a workspace slug first".into(), field });
            crate::frames::notify(cx);
            return;
        }
        let Some(id) = connection
            .or_else(|| settings.editing.clone())
            .or_else(|| Config::load().ok().and_then(|cfg| cfg.connections().first().map(Connection::id)))
        else {
            settings.picker.wrong = Some(Wrong { says: "connect an account first".into(), field: None });
            crate::frames::notify(cx);
            return;
        };
        let (to, added) = (id.clone(), workspace.clone());
        let write = move || {
            let conn = Config::load()?.connection(&to);
            let mut conn = conn.with_context(|| format!("connection {to} was removed"))?;
            if !conn.workspaces.iter().any(|w| w.eq_ignore_ascii_case(&added)) {
                conn.workspaces.push(added);
            }
            Config::update_connection(&to, &conn)
        };
        self.save_and_reread(write, cx, move |this, wrote, cx| {
            match wrote {
                Ok(_) => {
                    if let Some(settings) = &mut this.settings {
                        // Another may be typed by now.
                        if settings.workspaces.read(cx).text(cx).trim() == workspace {
                            settings.workspaces.update(cx, |input, cx| input.set_text("", cx));
                        }
                        settings.picker.wrong = None;
                    }
                    this.load_checkouts(cx);
                    this.answer(format!("added {workspace} to {id}"));
                }
                Err(e) => {
                    let says = format!("could not add {workspace}: {e:#}");
                    match &mut this.settings {
                        Some(settings) => {
                            let field = Some(settings.workspaces.clone());
                            settings.picker.wrong = Some(Wrong { says, field });
                        }
                        None => this.fail(says),
                    }
                }
            }
        });
    }

    pub(crate) fn pick_editor(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let command = self
            .settings
            .as_ref()
            .map(|s| s.editor_command.read(cx).text(cx).trim().to_string())
            .unwrap_or_default();
        crate::editor::pick(id);
        crate::editor::set_custom(&command);
        let name = crate::editor::picked().name;
        let write = move || Config::write_editor(id, Some(command.as_str()).filter(|c| !c.is_empty()));
        self.save_named(Some("editor"), write, cx, move |this, wrote, _| match wrote {
            Ok(_) => this.note(format!("open files in {name}")),
            Err(e) => this.fail(format!("open files in {name}, saving it failed: {e:#}")),
        });
        crate::frames::notify(cx);
    }

    pub(crate) fn pick_theme(&mut self, id: &'static str, cx: &mut Context<Self>) {
        crate::theme::pick(id);
        self.prefs.ui.theme = Some(id.to_string());
        self.save_named(
            Some("theme"),
            move || Config::write_theme(id),
            cx,
            move |this, wrote, _| match wrote {
                Ok(_) => this.note(format!("theme {id}")),
                Err(e) => this.fail(format!("theme {id}, saving it failed: {e:#}")),
            },
        );
        self.with_settings(|s| s.lit = None);
        crate::frames::notify(cx);
    }

    pub(super) fn on_themes(&self) -> bool {
        self.settings.as_ref().is_some_and(|s| s.section == Section::Appearance)
    }

    /// Picks another theme of the list Settings shows, and scrolls to it. False with no such list.
    pub(super) fn step_theme(&mut self, step: Step, cx: &mut Context<Self>) -> bool {
        use crate::settings::appearance;
        if !self.on_themes() {
            return false;
        }
        let seen = self.settings.as_ref().map_or(0., |s| s.seen());
        if let Some(named) = appearance::beside(step, seen) {
            self.pick_theme(named.id, cx);
            self.with_settings(|s| {
                s.lit = Some(appearance::row_id(named.id));
                s.scroll_pending = true;
            });
        }
        true
    }

    pub(crate) fn update_token(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "update token {id}");
        self.open_settings(None, window, cx);
        let conn = Config::load().ok().and_then(|c| {
            let env = |conn: &Connection| c.from_env(conn);
            c.configured()
                .into_iter()
                .filter(|conn| !env(conn))
                .find(|c| c.id() == id || murdock_core::tracker::latch_of(c) == id)
        });
        self.edit_connection(conn, cx);
        let Some(settings) = &mut self.settings else { return };
        if let Some(e) = expiry::expired(&id) {
            let way = match e.why {
                expiry::Why::Refused => {
                    settings.token.update(cx, |f, cx| f.set_text("", cx));
                    "Paste a new one and save".to_string()
                }
                expiry::Why::Lacks => format!(
                    "Add {} on the token page, then try again",
                    murdock_core::forge::access::Action::ReadPrs.scope(settings.kind)
                ),
            };
            let says = format!("{}. {way}", e.says());
            settings.reason = Some(Problem { says, detail: Some(e.said), retry: false });
        }
        window.focus(&settings.token.read(cx).focus_handle.clone(), cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn connect_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else { return };
        if settings.checking {
            return;
        }
        let conn = settings.connection(cx);
        let editing = settings.editing.clone();
        let id = conn.id();
        if !conn.auth.has_token() {
            settings.outcome = Some(Err("Paste the token first".to_string().into()));
            crate::frames::notify(cx);
            return;
        }
        (settings.checking, settings.checked_id) = (true, id.clone());
        (settings.outcome, settings.reason, settings.details) = (None, None, false);
        tracing::info!(target: "murdock::ui", "check {id} token");
        crate::frames::notify(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .off(move || connect_account(&conn, editing.as_deref(), current_repo()))
                .await;
            this.update_in(cx, |this, window, cx| this.account_checked(&id, result, window, cx)).or_gone();
        })
        .detach();
    }

    /// What came of a token that was checked, and was saved with its connection where it is good.
    fn account_checked(
        &mut self,
        id: &str,
        result: Result<Connected, ProbeError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Closed meanwhile, or opened anew, it is not the form that asked.
        let mut form = self.settings.as_mut().filter(|s| s.checking && s.checked_id == id);
        if let Some(form) = &mut form {
            form.checking = false;
        }
        match result {
            Ok(Connected { identity, tracker, renewed, connection: conn }) => {
                let id = conn.id();
                let summary = match (&identity.workspaces[..], &identity.workspaces_note) {
                    ([], Some(why)) => format!(
                        "signed in as {} · the host will not list this token's workspaces \
                         ({why}) — add one in Repositories, or put a clone under the directory",
                        identity.name
                    ),
                    ([], None) => format!("signed in as {}", identity.name),
                    (workspaces, _) => {
                        format!("signed in as {} · workspaces: {}", identity.name, workspaces.join(", "))
                    }
                };
                let summary = match tracker {
                    Some(tracker) => format!("{summary} · tasks from {tracker}"),
                    None => summary,
                };
                let says = format!("{id}: {summary}");
                if let Some(form) = form {
                    form.edit(Some(conn), cx);
                    form.outcome = Some(Ok(summary));
                }
                self.note(says);
                self.reconnect(cx, |this, reason, cx| {
                    if let Some(settings) = &mut this.settings {
                        settings.config_changed();
                        settings.reason = reason.map(Into::into);
                    }
                    this.load_checkouts(cx);
                    this.look_where_files_go(cx);
                });
                if renewed {
                    self.tell_expired();
                    self.notice(notice::Tone::Success, format!("{id} reconnected"));
                }
            }
            Err(e) => {
                tracing::info!(target: "murdock::ui", "{id} token check failed: {e} {}", e.detail().unwrap_or_default());
                match form {
                    Some(form) => {
                        form.outcome = Some(Err(Problem::from(&e)));
                        window.focus(&form.token.read(cx).focus_handle.clone(), cx);
                    }
                    None => self.fail(format!("{id} was not saved: {e}")),
                }
            }
        }
        crate::frames::notify(cx);
    }
}

impl Main {
    pub(crate) fn jump_to(&mut self, e: crate::settings::Entry, window: &mut Window, cx: &mut Context<Self>) {
        match (e.section, e.conn.clone()) {
            (Section::Connection, Some(conn)) => self.edit_connection(Some(conn), cx),
            (Section::Connection, None) => {
                self.with_settings(|s| s.pick_provider(crate::settings::first_provider(), cx))
            }
            (section, _) => self.show_settings(section, cx),
        }
        if let Some(s) = &mut self.settings {
            s.lit = e.row.clone();
            s.autofocus = None;
            s.scroll_pending = e.row.is_some();
        }
        self.leave_field(window, cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn jump_to_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.settings.as_ref().and_then(|s| s.first_found(cx)) else { return };
        self.jump_to(e, window, cx);
    }

    pub(crate) fn focus_settings_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(s) = &self.settings else { return false };
        let field = s.search.clone();
        field.update(cx, |f, cx| f.select_whole(cx));
        window.focus(&field.read(cx).focus_handle.clone(), cx);
        crate::frames::notify(cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use murdock_core::forge::probe::Identity;

    /// The connection is in the settings file by then, so the window has to know it.
    #[gpui::test]
    fn an_account_is_there_also_where_settings_were_closed_meanwhile(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let done = |connection| Connected {
            identity: Identity {
                name: "Ada".into(),
                workspaces: Vec::new(),
                workspaces_note: None,
                scopes: None,
            },
            tracker: None,
            renewed: true,
            connection,
        };
        main.update_in(cx, |m, window, cx| {
            let said = |m: &Main, words: &str| m.history.activity.iter().any(|a| a.text.contains(words));
            m.open_settings(None, window, cx);
            let settings = m.settings.as_mut().unwrap();
            settings.checking = true;
            let asked = settings.connection(cx);
            m.close_settings(window, cx);
            m.account_checked("lab", Ok(done(asked)), window, cx);
            assert!(said(m, "signed in as Ada") && said(m, "reconnected"));
            assert!(m.settings.is_none());
            m.open_settings(None, window, cx);
            let settings = m.settings.as_mut().unwrap();
            (settings.checking, settings.checked_id) = (true, "another".into());
            m.account_checked("lab", Err(ProbeError::Rejected), window, cx);
            assert!(said(m, "lab was not saved"));
            let settings = m.settings.as_ref().unwrap();
            assert!(settings.checking && settings.outcome.is_none(), "it waits for its own answer");
        });
        cx.run_until_parked();
    }
}
