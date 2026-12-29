use crate::typo::{Size, Typeset};
use gpui::{Context, Div, ElementId, SharedString, Stateful, div, prelude::*, px};
use murdock_core::config::Connection;
use murdock_core::fuzzy::Query;
use murdock_core::intel::Lang;

use super::{Section, Settings};
use crate::app::Main;
use crate::editor::EDITORS;
use crate::settings::widgets::*;
use crate::theme::Theme;
use crate::ui::meta;

const ROWS_PER_PANE: usize = 6;

#[derive(Clone)]
pub(crate) struct Entry {
    pub section: Section,
    pub head: bool,
    pub conn: Option<Connection>,
    pub row: Option<ElementId>,
    pub label: SharedString,
    pub words: String,
}

fn entry(
    section: Section,
    row: Option<ElementId>,
    label: impl Into<SharedString>,
    words: impl Into<String>,
) -> Entry {
    Entry { section, head: false, conn: None, row, label: label.into(), words: words.into() }
}

fn id(s: String) -> Option<ElementId> {
    Some(ElementId::Name(s.into()))
}

pub fn field_id(label: &str) -> ElementId {
    ElementId::Name(format!("field-{label}").into())
}

impl Settings {
    pub(crate) fn repo_row_id(&self, repo: &murdock_core::config::RepoRef) -> Option<ElementId> {
        self.picker.has(repo).then(|| ElementId::Name(super::repos::row_id(repo).into()))
    }

    pub(super) fn index(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let pane = |s: Section, words: &str| Entry {
            head: true,
            ..entry(s, None, s.title(), format!("{} {words}", s.about()))
        };

        for conn in &self.connections {
            let c = |row: Option<ElementId>, label: &str, words: &str| Entry {
                conn: Some(conn.clone()),
                ..entry(Section::Connection, row, label.to_string(), words.to_string())
            };
            out.push(Entry {
                head: true,
                ..c(None, &conn.id(), &format!("account connection host {}", conn.provider))
            });
            out.push(c(Some(field_id("Name")), "Name", "connection name"));
            out.push(c(Some(field_id("Account email")), "Account email", "email login"));
            out.push(c(Some(field_id("Token")), "Token", "token password app password scopes auth"));
            out.push(c(Some(field_id("Directory")), "Directory", "root clones folder path"));
            out.push(c(id("tracker-none".into()), "Tasks", "tracker jira issues tasks"));
            if let Some(tr) = &conn.tracker {
                let kind = tr.provider.to_string();
                out.push(c(Some(field_id("Site")), "Site", "tracker jira site atlassian"));
                let email = format!("{kind} account email");
                out.push(c(Some(field_id(&email)), &email, "tracker jira email"));
                let token = format!("{kind} token");
                out.push(c(Some(field_id(&token)), &token, "tracker jira token"));
            }
        }
        out.push(pane(Section::Connection, "account host token bitbucket github add new"));

        out.push(pane(Section::Repositories, "clone workspace origin local"));
        for p in self.picker.added() {
            if p.path.is_none() && p.cloned_at().is_none() {
                continue;
            }
            let r = &p.repo;
            let trunk =
                self.picker.trunks.iter().find(|(x, _)| x.same(r)).map_or("trunk", |(_, t)| t.as_str());
            out.push(entry(
                Section::Repositories,
                id(format!("land-{}-{}", r.workspace, r.repo)),
                format!("{} lands", r.repo),
                format!(
                    "Lands: Pull request or Straight to {trunk} · land trunk merge push pull request pr {}",
                    r.full_name()
                ),
            ));
        }
        for p in self.picker.added() {
            out.push(entry(
                Section::Repositories,
                id(super::repos::row_id(&p.repo)),
                p.repo.repo.clone(),
                format!("{} repository default reviewers", p.repo.workspace),
            ));
        }
        for (ix, p) in self.picker.hidden().enumerate() {
            out.push(entry(
                Section::Repositories,
                id(format!("hidden-{ix}")),
                p.repo.repo.clone(),
                "hidden repository show",
            ));
        }
        out.push(entry(
            Section::Repositories,
            Some(field_id("Add a local repository")),
            "Add a local repository",
            "open local repository folder path directory",
        ));
        out.push(entry(
            Section::Repositories,
            Some(field_id("Add a workspace")),
            "Add a workspace",
            "workspace owner organization",
        ));

        out.push(pane(
            Section::Artifacts,
            "pictures images screenshots files uploads attachments adapter s3 r2 bucket cdn storage agent prompt",
        ));
        for id in self.connections.iter().map(murdock_core::config::Connection::id) {
            let row = Some(super::artifacts::files_row(&id).into());
            let words = "pictures artifacts pages upload downloads free plan own place adapter s3 bucket \
                         storage agent prompt";
            out.push(entry(Section::Artifacts, row, format!("Pictures and artifacts: {id}"), words));
        }
        if super::html::MAY_NEED_SETUP {
            let s = Section::Artifacts;
            let words = "pages wpe webkit webkitgtk bubblewrap install package window inside";
            out.push(entry(s, id(super::html::OPENS.into()), "How HTML artifacts open", words));
            let card = super::html::PAGES_ON_CARD;
            let words = "artifact html page graphics card gpu processor";
            out.push(entry(s, id(card.into()), super::html::PAGES_ON_CARD_NAME, words));
        }
        out.push(pane(
            Section::Languages,
            "grammar syntax highlight tree-sitter parser pack sandbox sha256 index peek",
        ));
        for lang in Lang::all() {
            out.push(entry(
                Section::Languages,
                self.has_row(&lang).then(|| super::languages::lang_id(lang.name())),
                lang.name(),
                "language grammar",
            ));
        }

        out.push(pane(Section::Agents, "coding agent claude code codex rules"));
        out.push(entry(
            Section::Agents,
            id("settings-agent-copy".into()),
            "Set up your coding agent",
            "prompt local pull requests workflow rules clear undo what it does changes",
        ));
        out.push(pane(Section::Appearance, "theme dark light colours"));
        for th in crate::theme::all() {
            out.push(entry(
                Section::Appearance,
                id(format!("theme-{}", th.id)),
                th.name,
                format!("theme {}", th.about),
            ));
        }
        out.push(pane(Section::Editor, "editor ide open files in"));
        for e in EDITORS {
            out.push(entry(
                Section::Editor,
                id(format!("editor-{}", e.id)),
                e.name,
                format!("editor {}", e.command),
            ));
        }
        out.push(pane(
            Section::Updates,
            "update version release new upgrade automatic check checkout what's new changelog notes",
        ));
        if crate::reports::issues().is_some() {
            out.push(pane(
                Section::Feedback,
                "feedback report bug problem idea issue github crash crashes contact support",
            ));
        }
        out.push(pane(Section::PullRequestPage, "pull request page how it reads"));
        out.push(pane(Section::T3, "t3 code thread opt out hands resolve"));
        out.push(entry(
            Section::T3,
            id(super::t3::SWITCH.into()),
            super::t3::USE,
            format!("t3 code {}", super::t3::USE_ABOUT),
        ));
        out.push(pane(Section::Suggestions, "suggestions offers"));
        for (key, name, about) in super::suggestions::SUGGESTIONS {
            out.push(entry(
                Section::Suggestions,
                Some(super::suggestions::suggestion_id(key).into()),
                name,
                format!("suggestion offer {about}"),
            ));
        }
        out.push(pane(Section::Usage, "usage stats merged activity"));
        out.push(pane(Section::Requests, "requests api rate limit network"));
        out.push(pane(Section::Developer, "developer usage machines commands"));
        out
    }

    pub(super) fn query(&self, cx: &gpui::App) -> String {
        self.search.read(cx).text(cx).trim().to_string()
    }

    pub(super) fn found(&self, cx: &gpui::App) -> Vec<(Entry, Vec<Entry>)> {
        let query = Query::new(&self.query(cx));
        let matches = |e: &Entry| query.held_by(&[&e.label, &e.words]);
        let mut groups: Vec<(Entry, Vec<Entry>)> = Vec::new();
        for e in self.index() {
            if e.head {
                groups.push((e, Vec::new()));
                continue;
            }
            if !matches(&e) {
                continue;
            }
            let conn = e.conn.as_ref().map(Connection::id);
            if let Some((_, rows)) = groups
                .iter_mut()
                .rev()
                .find(|(g, _)| g.section == e.section && g.conn.as_ref().map(Connection::id) == conn)
            {
                rows.push(e);
            }
        }
        groups.retain(|(head, rows)| !rows.is_empty() || matches(head));
        groups
    }

    pub(crate) fn first_found(&self, cx: &gpui::App) -> Option<Entry> {
        let (head, rows) = self.found(cx).into_iter().next()?;
        Some(rows.into_iter().next().unwrap_or(head))
    }

    pub(super) fn search_results(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let query = self.query(cx);
        let typed = Query::new(&query);
        let found = self.found(cx);
        // grid: a hairline between results.
        let mut column = div().flex().flex_col().gap(px(1.));
        let about = typed.held_by(&[&crate::app::about::title(), "version commit build"]);
        if found.is_empty() && !about {
            return column
                .child(div().px_1p5().pt_2().child(note(t, format!("Nothing in Settings says “{query}”."))));
        }
        let mut first = true;
        for (gi, (head, rows)) in found.into_iter().enumerate() {
            let lit = first && rows.is_empty();
            first = false;
            column =
                column.child(result_item(t, ("found-pane", gi), &head.label, &typed, lit, false).on_click({
                    let head = head.clone();
                    cx.listener(move |this, _, window, cx| this.jump_to(head.clone(), window, cx))
                }));
            let more = rows.len().saturating_sub(ROWS_PER_PANE);
            for (ri, row) in rows.into_iter().take(ROWS_PER_PANE).enumerate() {
                let lit = gi == 0 && ri == 0;
                column = column.child(
                    result_item(
                        t,
                        ElementId::NamedInteger(format!("found-{gi}").into(), ri as u64),
                        &row.label,
                        &typed,
                        lit,
                        true,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.jump_to(row.clone(), window, cx))),
                );
            }
            if more > 0 {
                // grid: under the indented results above it.
                column = column.child(div().pl(px(18.)).child(meta(t, format!("{more} more"))));
            }
        }
        column.children(about.then(|| super::about_item(t, cx)))
    }
}

fn result_item(
    t: &Theme,
    id: impl Into<ElementId>,
    label: &str,
    typed: &Query,
    selected: bool,
    indented: bool,
) -> Stateful<Div> {
    super::widgets::item(id)
        // grid: an indented result sits 12 px in from the 6 px its parent starts at.
        .when(indented, |d| d.pl(px(18.)).type_size(Size::Small))
        .on_mouse_down(gpui::MouseButton::Left, crate::select::keep_off)
        .text_color(if selected || !indented { t.text } else { t.text_muted })
        .when(selected, |r| r.bg(t.ghost_selected))
        .hover(|s| s.bg(if selected { crate::ui::row_hover(t, true) } else { crate::ui::column_hover(t) }))
        .child(highlighted(t, label, typed))
}

fn highlighted(t: &Theme, label: &str, typed: &Query) -> Div {
    div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(crate::ui::lit(
        t,
        label.to_string(),
        &typed.lit_runs(label),
    ))
}
