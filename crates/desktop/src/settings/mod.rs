pub(crate) mod agent_prompt;
pub(crate) mod appearance;
mod asks;
mod connection;
mod developer;
mod editor;
mod feedback;
mod html;
pub(crate) mod languages;
mod media;
pub(crate) mod package;
mod page;
pub(crate) mod remote;
mod repos;
mod requests;
mod search;
mod suggestions;
mod t3;
mod updates;
pub(crate) mod widgets;

pub(crate) use languages::{CLICK, exact_click};
pub(crate) use media::{PUT_IN_DOWNLOADS, media_id};
pub(crate) use repos::names_key;
pub use repos::{Picker, Wrong};
pub(crate) use search::Entry;
pub(crate) use updates::notes;

use gpui::{AnyElement, App, Context, Div, Entity, SharedString, Window, div, prelude::*, px};
use murdock_core::config::{Config, Connection, ProviderAuth, TrackerConfig};
use murdock_core::forge::ProviderKind;
use murdock_core::forge::registry::{self, PROVIDERS};
use murdock_core::intel::Lang;
use murdock_core::tracker::TrackerKind;

use crate::app::{Main, SHEET_GAP};
use crate::field::{InputEvent, TextField};
use crate::settings::widgets::*;
use crate::theme::*;
use crate::ui::*;

fn about_item(t: &Theme, cx: &mut Context<Main>) -> Control {
    let version = murdock_core::update::built::VERSION;
    nav_item(t, "about", crate::app::about::title(), Some(version.into()), false, None)
        .on_click(cx.listener(|this, _, window, cx| this.open_about(window, cx)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Connection,
    Repositories,
    Usage,
    Appearance,
    Suggestions,
    PullRequestPage,
    Editor,
    Agents,
    T3,
    Languages,
    Media,
    HtmlArtifacts,
    Requests,
    Developer,
    Updates,
    Feedback,
}

pub const LINKED: [Section; 16] = [
    Section::Connection,
    Section::Repositories,
    Section::Languages,
    Section::Media,
    Section::HtmlArtifacts,
    Section::Agents,
    Section::T3,
    Section::Appearance,
    Section::Editor,
    Section::PullRequestPage,
    Section::Suggestions,
    Section::Updates,
    Section::Feedback,
    Section::Usage,
    Section::Requests,
    Section::Developer,
];

impl Section {
    pub fn link(self) -> &'static str {
        match self {
            Section::Connection => "connection",
            Section::Repositories => "repositories",
            Section::Usage => "usage",
            Section::Appearance => "appearance",
            Section::Suggestions => "suggestions",
            Section::PullRequestPage => "pull-request-page",
            Section::Editor => "editor",
            Section::Agents => "agents",
            Section::T3 => "t3-code",
            Section::Languages => "languages",
            Section::Media => "media",
            Section::HtmlArtifacts => "html-artifacts",
            Section::Requests => "requests",
            Section::Developer => "developer",
            Section::Updates => "updates",
            Section::Feedback => "feedback",
        }
    }

    pub fn from_link(name: &str) -> Option<(Section, Option<String>)> {
        let name = name.trim_matches('/');
        if let Some(id) = name.strip_prefix("connection/").filter(|id| !id.is_empty()) {
            return Some((Section::Connection, Some(id.to_string())));
        }
        let name = name.to_lowercase();
        let alias = match name.as_str() {
            "open-files-in" => Some(Section::Editor),
            "how-it-s-going" | "how-its-going" => Some(Section::Usage),
            "add-a-connection" => Some(Section::Connection),
            _ => None,
        };
        alias.or_else(|| LINKED.into_iter().find(|s| s.link() == name)).map(|s| (s, None))
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Section::Connection => "Add a connection",
            Section::Repositories => "Repositories",
            Section::Usage => "How it's going",
            Section::Appearance => "Appearance",
            Section::Suggestions => "Suggestions",
            Section::PullRequestPage => "Pull request page",
            Section::Editor => "Editor",
            Section::Agents => "Agents",
            Section::T3 => "T3 Code",
            Section::Languages => "Languages",
            Section::Media => "Media",
            Section::HtmlArtifacts => "HTML artifacts",
            Section::Requests => "Host requests",
            Section::Developer => "Developer",
            Section::Updates => "Updates",
            Section::Feedback => "Feedback",
        }
    }

    /// Whose mark stands beside it in the list.
    fn brand(self, editor: &crate::editor::Editor) -> Option<&'static str> {
        match self {
            Section::Editor => Some(editor.id),
            Section::T3 => Some("t3"),
            _ => None,
        }
    }

    pub(crate) fn about(self) -> SharedString {
        let says: &'static str = match self {
            Section::Connection => "A code host account: its token and where its repositories live",
            Section::Repositories => "Repositories you can open, local or on a host",
            Section::Usage => "What got done, in this checkout's repositories",
            Section::Requests => "What Murdock asked each host, by hour, against what each allows",
            Section::Media => "Where the pictures and artifacts of your pull requests go",
            Section::HtmlArtifacts => "How the HTML pages on a pull request open here",
            Section::Developer => "What Murdock was used for on this machine and every paired one",
            Section::Appearance => "",
            Section::Updates => "Which version this is, and how the next one comes",
            Section::Feedback => "Tell the people who make it, and what happens to a crash",
            Section::Suggestions => "What is suggested to you",
            Section::PullRequestPage => "What a pull request's page shows, per repository",
            Section::Editor => "Where Open in … opens a file",
            Section::Agents => "Let your coding agent work with your local pull requests",
            Section::T3 => "Whether the thread that built a change is shown, and work handed to it",
            Section::Languages => {
                return format!(
                    "Which languages get colours, and which show where a name comes from when you {} it",
                    CLICK
                )
                .into();
            }
        };
        says.into()
    }
}

pub struct Settings {
    pub requests: Option<murdock_core::requests::Ledger>,
    pub usage: developer::Usage,
    pub section: Section,
    pub kind: ProviderKind,
    pub connections: Vec<Connection>,
    /// Every connection the file sets up, signed in or not: what the nav lists and a form edits.
    pub configured: Vec<Connection>,
    /// The ids among them that a token in the environment stands as: listed, never edited.
    pub from_env: Vec<String>,
    pub editing: Option<String>,
    pub(crate) agent_prompt: agent_prompt::AgentPrompt,
    pub config_error: Option<String>,
    pub keychain: Option<String>,
    pub languages: languages::State,
    browser_link: Option<murdock_core::media::browser::Link>,
    /// The connection whose media prompt was copied last.
    media_copied: Option<String>,
    /// The workspaces of the repositories read through each connection.
    workspaces_of: std::collections::HashMap<String, Vec<String>>,
    pages_on_card: bool,
    pages: html::Pages,
    t3: murdock_core::config::T3,
    review: murdock_core::review::settings::Layer,
    pub local_path: Entity<TextField>,
    pub origin_url: Entity<TextField>,
    pub origin_repo: Option<murdock_core::config::PickedRepo>,
    asks_input: Entity<TextField>,
    asks_menu: crate::menu::Shown<Vec<murdock_core::forge::Member>>,
    asks_spot: crate::popup::Spot,
    asks: Option<asks::Asks>,
    pub bases: Option<crate::app::bases::Editor>,
    pub name: Entity<TextField>,
    pub email: Entity<TextField>,
    pub token: Entity<TextField>,
    pub root: Entity<TextField>,
    pub workspaces: Entity<TextField>,
    pub editor_command: Entity<TextField>,
    pub tracker: Option<TrackerKind>,
    pub tracker_site: Entity<TextField>,
    pub tracker_token: Entity<TextField>,
    saved_tracker_token: Option<String>,
    pub tracker_email: Entity<TextField>,
    pub tracker_other_email: bool,
    host: Option<String>,
    pub removing: Option<String>,
    saved_token: Option<String>,
    pub reason: Option<Problem>,
    pub details: bool,
    pub added: Option<murdock_core::config::RepoRef>,
    pub checking: bool,
    /// Of the connection whose token is checked, as it was when Save was pressed.
    pub checked_id: String,
    pub outcome: Option<Result<String, Problem>>,
    pub picker: Picker,
    pub autofocus: Option<Entity<TextField>>,
    pub remote: remote::RemoteSearch,
    pub search: Entity<TextField>,
    pub lit: Option<gpui::ElementId>,
    pub scroll_pending: bool,
    pane_scroll: gpui::ScrollHandle,
    pub anchor: gpui::ScrollAnchor,
    _events: [gpui::Subscription; 13],
}

fn on_input(
    this: &mut Main,
    entity: &Entity<TextField>,
    ev: &InputEvent,
    window: &mut Window,
    cx: &mut Context<Main>,
) {
    let is = |field: fn(&Settings) -> &Entity<TextField>| {
        this.settings.as_ref().is_some_and(|s| field(s) == entity)
    };
    let (search, origin, asks) = (is(|s| &s.search), is(|s| &s.origin_url), is(|s| &s.asks_input));
    match ev {
        InputEvent::Submit if search => this.jump_to_first(window, cx),
        InputEvent::Cancel if search && !entity.read(cx).text(cx).is_empty() => {
            entity.update(cx, |f, cx| f.set_text("", cx));
            crate::frames::notify(cx);
        }
        InputEvent::Submit if origin => this.save_origin(cx),
        InputEvent::Submit if asks => this.add_first_ask(cx),
        InputEvent::Submit if is(|s| &s.local_path) => this.open_local_repo(cx),
        InputEvent::Submit if is(|s| &s.editor_command) => this.pick_editor("custom", cx),
        InputEvent::Submit if is(|s| &s.workspaces) => this.add_workspace(None, cx),
        InputEvent::Submit => this.connect_provider(window, cx),
        InputEvent::Cancel => {
            if origin {
                this.edit_origin(None, window, cx);
            }
            if asks {
                this.edit_asks(None, window, cx);
            }
            this.leave_field(window, cx);
            crate::frames::notify(cx);
        }
        InputEvent::Changed if asks => this.asks_typed(window, cx),
        InputEvent::Changed => crate::frames::notify(cx),
        InputEvent::Complete(_) => {}
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn read_config() -> (Config, Option<String>) {
    match Config::load() {
        Ok(cfg) => (cfg, None),
        Err(e) => (Config::default(), Some(format!("{e:#}"))),
    }
}

pub(crate) fn first_provider() -> ProviderKind {
    PROVIDERS[0].kind
}

impl Settings {
    pub(crate) fn escape(&mut self) -> bool {
        self.removing.take().is_some()
    }

    pub fn new(reason: Option<String>, window: &mut Window, cx: &mut Context<Main>) -> Self {
        let (cfg, config_error) = read_config();
        let field = |placeholder: &'static str, cx: &mut Context<Main>| {
            cx.new(|cx| TextField::new(placeholder, cx).single_line())
        };
        let local_path = field("~/src/my-repository", cx);
        let origin_url = field("git@host:owner/repository.git or https://…", cx);
        let asks_input = field("a name", cx);
        let name = field("work, personal, …", cx);
        let email = field("account email", cx);
        let token = cx.new(|cx| TextField::new("paste the token", cx).single_line().password());
        let root = field("directory its repositories live in, e.g. ~/src", cx);
        let workspaces = field("workspace slug, e.g. acme", cx);
        let editor_command = field("command with {path} and {line}, e.g. hx {path}:{line}:{column}", cx);
        editor_command.update(cx, |input, cx| input.set_text(&crate::editor::custom(), cx));
        let tracker_site = field("acme.atlassian.net", cx);
        let tracker_email = field("the Atlassian account email", cx);
        let tracker_token =
            cx.new(|cx| TextField::new("paste the tracker's token", cx).single_line().password());
        let search = cx.new(|cx| TextField::new("Search settings", cx).single_line().bare());
        let events = [
            &search,
            &name,
            &email,
            &token,
            &root,
            &workspaces,
            &editor_command,
            &local_path,
            &origin_url,
            &asks_input,
            &tracker_site,
            &tracker_email,
            &tracker_token,
        ]
        .map(|i| cx.subscribe_in(i, window, on_input));
        let first = cfg.connections().first().cloned();
        let pane_scroll = gpui::ScrollHandle::new();
        let mut this = Self {
            section: Section::Repositories,
            kind: first_provider(),
            connections: cfg.connections(),
            configured: cfg.configured(),
            from_env: from_env(&cfg),
            editing: None,
            agent_prompt: agent_prompt::AgentPrompt::read(),
            requests: None,
            usage: Default::default(),
            config_error,
            keychain: murdock_core::secrets::refused(),
            languages: languages::State::default(),
            browser_link: murdock_core::media::browser::linked(),
            media_copied: None,
            workspaces_of: workspaces_of(&cfg),
            pages_on_card: cfg.ui.pages_on_graphics_card(),
            pages: Default::default(),
            t3: cfg.t3.clone(),
            review: cfg.review.clone(),
            local_path,
            origin_url,
            origin_repo: None,
            asks_input,
            asks_menu: Default::default(),
            asks_spot: Default::default(),
            asks: None,
            bases: None,
            name,
            email,
            token,
            root,
            workspaces,
            editor_command,
            tracker: None,
            tracker_site,
            tracker_token,
            saved_tracker_token: None,
            tracker_email,
            tracker_other_email: false,
            host: None,
            removing: None,
            saved_token: None,
            reason: reason.map(Problem::from),
            details: false,
            added: None,
            checking: false,
            checked_id: String::new(),
            outcome: None,
            picker: Picker::new(&cfg),
            autofocus: None,
            remote: remote::RemoteSearch::new("Find a repository by name", window, cx),
            search,
            lit: None,
            scroll_pending: false,
            anchor: gpui::ScrollAnchor::for_handle(pane_scroll.clone()),
            pane_scroll,
            _events: events,
        };
        let empty = first.is_none();
        this.edit(first, cx);
        if empty {
            window.focus(&this.local_path.read(cx).focus_handle.clone(), cx);
        }
        this
    }

    pub fn config_changed(&mut self) {
        let (cfg, error) = read_config();
        self.config_error = error;
        self.keychain = murdock_core::secrets::refused();
        self.connections = cfg.connections();
        self.configured = cfg.configured();
        self.from_env = from_env(&cfg);
        self.workspaces_of = workspaces_of(&cfg);
        self.browser_link = murdock_core::media::browser::linked();
        self.pages_on_card = cfg.ui.pages_on_graphics_card();
        self.t3 = cfg.t3.clone();
        self.review = cfg.review.clone();
        self.picker.refresh_picked();
    }

    pub fn edit(&mut self, conn: Option<Connection>, cx: &mut App) {
        let set = |field: &Entity<TextField>, text: &str, cx: &mut App| {
            field.update(cx, |input, cx| input.set_text(text, cx));
        };
        match conn {
            Some(c) => {
                self.kind = c.provider;
                self.editing = Some(c.id());
                set(&self.name, c.name.as_deref().unwrap_or_default(), cx);
                set(&self.email, c.auth.email.as_deref().unwrap_or_default(), cx);
                set(&self.root, &c.root.as_deref().map(|p| p.display().to_string()).unwrap_or_default(), cx);
                set(&self.workspaces, "", cx);
                self.host = c.auth.host.clone();
                self.saved_token = c.auth.token.clone();
                set(&self.token, c.auth.token.as_deref().unwrap_or_default(), cx);
                let tracker = c.tracker.as_ref();
                self.tracker = tracker.map(|t| t.provider);
                set(&self.tracker_email, tracker.and_then(|t| t.email.as_deref()).unwrap_or_default(), cx);
                self.saved_tracker_token = tracker.and_then(|t| t.token.clone());
                set(&self.tracker_site, tracker.and_then(|t| t.site.as_deref()).unwrap_or_default(), cx);
                set(&self.tracker_token, tracker.and_then(|t| t.token.as_deref()).unwrap_or_default(), cx);
            }
            None => {
                self.editing = None;
                for field in [&self.name, &self.email, &self.root, &self.workspaces] {
                    set(field, "", cx);
                }
                self.host = None;
                self.saved_token = None;
                set(&self.token, "", cx);
                self.tracker = None;
                set(&self.tracker_email, "", cx);
                self.saved_tracker_token = None;
                set(&self.tracker_site, "", cx);
                set(&self.tracker_token, "", cx);
            }
        }
        self.tracker_other_email = false;
        self.removing = None;
        self.outcome = None;
        self.details = false;
    }

    fn field_text(&self, field: &Entity<TextField>, cx: &App) -> Option<String> {
        let text = field.read(cx).text(cx).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    pub fn connection(&self, cx: &App) -> Connection {
        let was = self.editing.as_deref().and_then(|id| self.configured.iter().find(|c| c.id() == id));
        Connection {
            name: self.field_text(&self.name, cx),
            provider: self.kind,
            auth: ProviderAuth {
                token: self.field_text(&self.token, cx).or_else(|| self.saved_token.clone()),
                email: registry::info(self.kind)
                    .needs_email
                    .then(|| self.field_text(&self.email, cx))
                    .flatten(),
                host: self.host.clone(),
            },
            root: self.field_text(&self.root, cx).map(std::path::PathBuf::from),
            workspaces: was.map(|c| c.workspaces.clone()).unwrap_or_default(),
            media: was.and_then(|c| c.media.clone()),
            downloads: was.and_then(|c| c.downloads),
            tracker: self.tracker.map(|provider| TrackerConfig {
                provider,
                site: self.field_text(&self.tracker_site, cx),
                email: self.field_text(&self.tracker_email, cx),
                token: self.field_text(&self.tracker_token, cx).or_else(|| self.saved_tracker_token.clone()),
            }),
        }
    }

    /// How much of a section is seen at once.
    pub fn seen(&self) -> f32 {
        f32::from(self.pane_scroll.bounds().size.height)
    }

    pub fn render(&self, t: &Theme, usage: Option<AnyElement>, cx: &mut Context<Main>) -> Div {
        div().flex().flex_1().min_h_0().child(self.pane(t, usage, cx))
    }

    pub fn nav(&self, t: &Theme, cx: &mut Context<Main>) -> crate::scroll::Area {
        let mut column = crate::scroll::y(div().id("settings-nav"))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(px(SHEET_GAP))
            .pt(px(SHEET_GAP))
            .pb_3()
            // grid: a hairline between nav rows.
            .gap(px(1.));
        column = column.child(back_item(t, cx));
        let focused = self.search.read(cx).is_focused();
        column = column.child(div().pt_1().pb_1().child(search_field(t, focused, self.search.clone())));
        if !self.query(cx).is_empty() {
            return column.child(self.search_results(t, cx));
        }

        column = column.child(group_label(t, "Accounts"));
        for conn in &self.configured {
            let id = conn.id();
            let conn = conn.clone();
            let on = self.section == Section::Connection && self.editing.as_deref() == Some(id.as_str());
            let env = self.from_env.contains(&id);
            let value = match (env, conn.auth.has_token()) {
                (true, _) => "from the environment".to_string(),
                (false, true) => conn.provider.to_string(),
                (false, false) => "signed out".to_string(),
            };
            let item = nav_item(
                t,
                SharedString::from(format!("connection-{id}")),
                id.clone(),
                Some(value.into()),
                on,
                Some(&conn.provider.to_string()),
            );
            column = column.child(match env {
                true => item.tip(format!(
                    "Signed in by {} for this run; nothing of it is saved",
                    murdock_core::config::token_env(conn.provider)
                )),
                false => item.on_click(
                    cx.listener(move |this, _, _, cx| this.edit_connection(Some(conn.clone()), cx)),
                ),
            });
        }
        let adding = self.section == Section::Connection && self.editing.is_none();
        column = column.child(add_item(t, "connection-add", Section::Connection.title(), adding).on_click(
            cx.listener(|this, _, _, cx| this.with_settings(|s| s.pick_provider(first_provider(), cx))),
        ));

        column = column.child(group_label(t, "Code"));
        let repos = self.picker.added().len();
        let languages = Lang::all().len();
        for (section, value) in [
            (Section::Repositories, plural(repos, "repository", "repositories")),
            (Section::Languages, plural(languages, "language", "languages")),
            (Section::Media, self.media_value().to_string()),
        ] {
            column = column.child(self.nav_row(t, section, Some(value.into()), cx));
        }

        // A Mac needs nothing for them.
        if cfg!(target_os = "linux") {
            column = column.child(self.nav_row(t, Section::HtmlArtifacts, None, cx));
        }

        column = column.child(group_label(t, "Agents"));
        column = column.child(self.nav_row(t, Section::Agents, None, cx));
        column = column.child(self.nav_row(
            t,
            Section::T3,
            Some(if self.t3.enabled { "on" } else { "off" }.into()),
            cx,
        ));

        column = column.child(group_label(t, "Preferences"));
        for (section, value) in [
            (Section::Appearance, Some(picked().name)),
            (Section::Editor, Some(crate::editor::picked().name)),
            (Section::PullRequestPage, None),
        ] {
            column = column.child(self.nav_row(t, section, value.map(Into::into), cx));
        }
        let now = crate::app::Suggests::now();
        let on = match (now.branches, (now.prs, now.worktrees)) {
            (true, (true, true)) => "all on",
            (false, (_, false)) | (_, (false, false)) => "off",
            _ => "some",
        };
        column = column.child(self.nav_row(t, Section::Suggestions, Some(on.into()), cx));
        column = column.child(self.nav_row(t, Section::Updates, Some(self.updates_value().into()), cx));
        if crate::reports::channel().is_some() {
            column = column.child(self.nav_row(t, Section::Feedback, None, cx));
        }

        column = column.child(group_label(t, "Activity"));
        column = column.child(self.nav_row(t, Section::Usage, None, cx));
        column = column.child(self.nav_row(t, Section::Requests, None, cx));
        column = column.child(self.nav_row(t, Section::Developer, None, cx));
        column = column.child(
            nav_item(t, "onboarding", "Onboarding", Some("show again".into()), false, None)
                .on_click(cx.listener(|this, _, window, cx| this.open_onboarding(window, cx))),
        );
        column.child(about_item(t, cx))
    }

    pub(super) fn turn_details(
        main: &mut Main,
        _: &gpui::ClickEvent,
        _: &mut Window,
        cx: &mut Context<Main>,
    ) {
        main.with_settings(|s| s.details = !s.details);
        crate::frames::notify(cx);
    }

    fn nav_row(
        &self,
        t: &Theme,
        section: Section,
        value: Option<SharedString>,
        cx: &mut Context<Main>,
    ) -> Control {
        let brand = section.brand(crate::editor::picked());
        nav_item(t, section.title(), section.title(), value, self.section == section, brand)
            .on_click(cx.listener(move |this, _, _, cx| this.show_settings(section, cx)))
    }

    fn pane(&self, t: &Theme, usage: Option<AnyElement>, cx: &mut Context<Main>) -> impl IntoElement + use<> {
        let body = match self.section {
            Section::Connection => self.connection_pane(t, cx),
            Section::Repositories => self.repositories_pane(t, cx),
            Section::Usage => {
                pane().child(pane_header(t, Section::Usage.title(), Section::Usage.about())).children(usage)
            }
            Section::Requests => self.requests_pane(t, cx),
            Section::Developer => self.developer_pane(t, cx),
            Section::Appearance => self.appearance_pane(t, cx),
            Section::Suggestions => self.suggestions_pane(t, cx),
            Section::T3 => self.t3_pane(t, cx),
            Section::PullRequestPage => self.page_pane(t, cx),
            Section::Editor => self.editor_pane(t, cx),
            Section::Agents => self.agents_pane(t, cx),
            Section::Languages => self.languages_pane(t, cx),
            Section::Updates => self.updates_pane(t, cx),
            Section::Feedback => self.feedback_pane(t, cx),
            Section::Media => self.media_pane(t, cx),
            Section::HtmlArtifacts => self.html_pane(t, cx),
        };
        lend_lit(self.lit.clone().map(|id| (id, self.anchor.clone())));
        let broken = self.config_error.clone().map(|e| {
            banner(
                t,
                Tone::Danger,
                format!(
                    "The config could not be read, so what this screen shows is not what it says — {e}. \
                     Nothing is saved from here until the file is fixed by hand."
                ),
            )
        });
        let refused = self.keychain.clone().map(|why| {
            banner(
                t,
                Tone::Warning,
                format!(
                    "{} could not read your tokens, so every connection reads as signed out — {why}. \
                     Save a token, run `{} refresh`, or wait a minute, and it asks again.",
                    murdock_core::brand::NAME,
                    murdock_core::brand::CLI
                ),
            )
        });
        let pane = crate::scroll::y(div().id("settings-pane"))
            .flex_1()
            .min_w_0()
            .h_full()
            .track(&self.pane_scroll)
            .child(
                div().flex().items_start().justify_center().p_6().child(
                    pane()
                        .children(broken)
                        .children(refused)
                        .children(self.reason.as_ref().map(|p| {
                            problem_banner(t, p, self.details, None, cx.listener(Self::turn_details))
                        }))
                        .child(body),
                ),
            );
        crate::select::page(crate::select::column::SETTINGS, pane)
    }
}

fn workspaces_of(cfg: &murdock_core::config::Config) -> std::collections::HashMap<String, Vec<String>> {
    let all = cfg.connections();
    all.iter().map(|c| (c.id(), murdock_core::media::goes::workspaces(cfg, c))).collect()
}

/// The connections a token in the environment stands as for this run.
fn from_env(cfg: &murdock_core::config::Config) -> Vec<String> {
    cfg.configured().into_iter().filter(|c| cfg.from_env(c)).map(|c| c.id()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_has_a_link_of_its_own_and_old_names_still_open() {
        for s in LINKED {
            assert_eq!(Section::from_link(s.link()), Some((s, None)), "{s:?}");
        }
        assert_eq!(Section::from_link("how-it-s-going"), Some((Section::Usage, None)));
        assert_eq!(Section::from_link("open-files-in"), Some((Section::Editor, None)));
        assert_eq!(Section::from_link("connection/work"), Some((Section::Connection, Some("work".into()))));
        assert_eq!(Section::from_link("nonsense"), None);
    }

    #[test]
    fn every_editor_with_a_mark_shows_it_in_the_list() {
        for e in crate::editor::EDITORS.iter().filter(|e| e.id != "custom") {
            assert!(Section::Editor.brand(e).and_then(crate::icon::Icon::brand).is_some(), "{}", e.name);
        }
    }

    #[gpui::test]
    fn the_search_finds_every_section_of_the_list(cx: &mut gpui::TestAppContext) {
        cx.update(crate::field::init);
        let (main, cx) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        main.update_in(cx, |m, window, cx| {
            m.open_settings(None, window, cx);
            let heads: Vec<Section> =
                m.settings.as_ref().unwrap().index().iter().filter(|e| e.head).map(|e| e.section).collect();
            for s in LINKED {
                let is_here = match s {
                    Section::HtmlArtifacts => cfg!(target_os = "linux"),
                    Section::Feedback => crate::reports::channel().is_some(),
                    _ => true,
                };
                assert_eq!(heads.contains(&s), is_here, "{s:?}");
            }
        });
    }
}
