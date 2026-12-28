use murdock_core::config::{Config, Land, PickedRepo, RepoRef};
use std::sync::Arc;

use murdock_core::forge::{ProviderKind, registry};

use crate::icon;
use crate::select;
use gpui::{Context, Div, SharedString, Stateful, div, prelude::*};
use murdock_core::git::Checkout;
use murdock_core::intel::exact;
use murdock_core::intel::ready::Look;
use murdock_core::session::repositories::{Need, reader};

use super::remote::{hosts, named};
use super::{Section, Settings, exact_click};
use crate::app::Main;
use crate::settings::widgets::*;
use crate::theme::Theme;
use crate::ui::*;

/// What `Picker::tools` calls the yeses to names of a repository, until they are read again.
pub(crate) fn names_key(repository: &exact::Repository) -> String {
    format!("names-in-{}", repository.clone.display())
}

/// What could not be done, and the field it was asked in.
pub struct Wrong {
    pub says: String,
    pub field: Option<gpui::Entity<crate::field::TextField>>,
}

pub struct Picker {
    pub origins: std::collections::BTreeMap<std::path::PathBuf, String>,
    pub wrong: Option<Wrong>,
    pub picked: Vec<PickedRepo>,
    unread: Vec<(RepoRef, Need)>,
    pub checkouts: Vec<Checkout>,
    pub reading: Option<gpui::Task<()>>,
    pub busy: Option<RepoRef>,
    pub wanted: Option<(RepoRef, u64)>,
    pub trunks: Vec<(RepoRef, String)>,
    pub pictures: Vec<(RepoRef, Arc<std::path::Path>)>,
    pub found: Vec<(RepoRef, Vec<(String, &'static str)>)>,
    /// What was just picked for the languages' own tools, by the repository's name, until it is read again.
    pub tools: std::collections::BTreeMap<String, bool>,
}

impl Picker {
    pub fn new(cfg: &Config) -> Self {
        Picker {
            origins: Default::default(),
            wrong: None,
            picked: picked(cfg),
            unread: unread(cfg),
            checkouts: Vec::new(),
            reading: None,
            busy: None,
            wanted: None,
            trunks: Vec::new(),
            found: Vec::new(),
            pictures: Vec::new(),
            tools: Default::default(),
        }
    }

    pub fn wrong_in(&self, field: Option<&gpui::Entity<crate::field::TextField>>) -> Option<String> {
        self.wrong.as_ref().filter(|w| w.field.as_ref() == field).map(|w| w.says.clone())
    }

    pub fn refresh_picked(&mut self) {
        self.read_picked(&Config::load().unwrap_or_default());
    }

    pub fn read_picked(&mut self, cfg: &Config) {
        self.picked = picked(cfg);
        self.unread = unread(cfg);
    }

    pub fn added(&self) -> Vec<&PickedRepo> {
        let mut all: Vec<_> = self.picked.iter().filter(|p| !p.hidden).collect();
        all.sort_by_key(|p| p.repo.repo.to_lowercase());
        all
    }

    pub fn has(&self, repo: &RepoRef) -> bool {
        self.picked.iter().any(|p| !p.hidden && p.repo.same(repo))
    }

    /// The host whose account `repo` waits for, and the connection it is bound to when that is
    /// the one that is gone or signed out.
    pub fn wants_account(&self, repo: &RepoRef) -> Option<(ProviderKind, Option<String>)> {
        let (r, need) = self.unread.iter().find(|(r, _)| r.same(repo))?;
        let bound = match need {
            Need::Connection(id, _) => Some(id.clone()),
            Need::Account(_) => None,
            _ => return None,
        };
        Some((r.provider?, bound))
    }

    /// The connections that could each read `repo`, when nothing says which does.
    pub fn which_account(&self, repo: &RepoRef) -> Option<&[String]> {
        self.unread.iter().find_map(|(r, need)| match need {
            Need::WhichAccount(could) if r.same(repo) => Some(could.as_slice()),
            _ => None,
        })
    }

    pub fn hidden(&self) -> impl Iterator<Item = &PickedRepo> {
        self.picked.iter().filter(|p| p.hidden)
    }

    fn picture(&self, repo: &RepoRef) -> Option<Arc<std::path::Path>> {
        self.pictures.iter().find(|(r, _)| r.same(repo)).map(|(_, p)| p.clone())
    }

    pub fn found_of(&self, repo: &RepoRef) -> Vec<(String, &'static str)> {
        self.found.iter().find(|(r, _)| r.same(repo)).map(|(_, f)| f.clone()).unwrap_or_default()
    }

    pub fn picked(&self, repo: &RepoRef) -> Option<&PickedRepo> {
        self.picked.iter().find(|p| p.repo.same(repo))
    }

    pub fn checkouts_of(&self, repo: &RepoRef) -> Vec<&Checkout> {
        self.checkouts.iter().filter(|c| c.repo.same(repo)).collect()
    }
}

fn picked(cfg: &Config) -> Vec<PickedRepo> {
    crate::session::one_for_each_clone(&cfg.repos).into_iter().cloned().collect()
}

fn unread(cfg: &Config) -> Vec<(RepoRef, Need)> {
    let wants = |r: &RepoRef| match reader(cfg, r) {
        Err(need @ (Need::Account(_) | Need::Connection(..) | Need::WhichAccount(_))) => {
            Some((r.clone(), need))
        }
        _ => None,
    };
    cfg.repos.iter().filter_map(|p| wants(&p.repo)).collect()
}

fn describe_checkouts(first: &Checkout, total: usize) -> String {
    let path = first.path.display().to_string();
    match total {
        1 => path,
        2 => format!("{path} + 1 worktree"),
        n => format!("{path} + {} worktrees", n - 1),
    }
}

pub(super) fn row_id(repo: &RepoRef) -> String {
    format!("repo-{}-{}", repo.workspace, repo.repo)
}

fn answers(p: &PickedRepo, query: &str) -> bool {
    let path = p.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    format!("{} {path}", p.repo.full_name()).to_lowercase().contains(&query.to_lowercase())
}

impl Settings {
    pub(super) fn repositories_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let p = &self.picker;
        let mut pane =
            pane().child(pane_header(t, Section::Repositories.title(), Section::Repositories.about()));
        if let Some(says) = p.wrong_in(None) {
            pane = pane.child(banner(t, Tone::Danger, says));
        }
        let hosts = hosts(&self.connections);
        let added = p.added();
        if !added.is_empty() || !self.connections.is_empty() {
            pane = pane.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(self.remote.input.clone()))
                    .when(!self.connections.is_empty(), |d| d.child(self.remote.press(&hosts, cx))),
            );
        }
        if let Some(found) = self.remote.results(t, &hosts, |r| p.has(r), |r| p.has(r), p.wanted.as_ref(), cx)
        {
            pane = pane.child(found);
        }
        let query = self.remote.query(cx);
        if !added.is_empty() {
            let shown: Vec<_> = added.iter().filter(|p| answers(p, &query)).collect();
            let mut list = card().heading(match shown.len() == added.len() {
                true => format!("Added · {}", added.len()),
                false => format!("Added · {} of {}", shown.len(), added.len()),
            });
            if shown.is_empty() {
                let none = format!("None added is called “{query}”");
                list = list.row(row(t, "added-none", false).child(note(t, none)));
            }
            for picked in shown {
                list = list.row(self.added_row(picked, t, cx));
            }
            pane = pane.child(note(t, exact::asks_where_on(&exact_click())));
            pane = pane.child(list.draw(t));
        }
        if let Some(elsewhere) = self.tools_elsewhere(t, cx) {
            pane = pane.child(elsewhere);
        }
        if let Some(told) = self.names_told(t, cx) {
            pane = pane.child(told);
        }
        if self.connections.is_empty() {
            pane = pane.child(
                card()
                    .row(
                        row(t, "repos-none", false)
                            .child(titled(
                                t,
                                "No account connected",
                                "Connect one to search its repositories here",
                            ))
                            .child(
                                button("repos-connect", "Connect an account")
                                    .small()
                                    .tone(Tone::Accent)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_settings(Section::Connection, cx)
                                    })),
                            ),
                    )
                    .draw(t),
            );
        }

        let hidden: Vec<_> = p.hidden().collect();
        if !hidden.is_empty() {
            let mut list = card().heading("Hidden repositories");
            for (ix, picked) in hidden.into_iter().enumerate() {
                let path = picked.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                let name =
                    if picked.repo.is_local() { picked.repo.repo.clone() } else { picked.repo.full_name() };
                let repo = picked.repo.clone();
                list = list.row(
                    row(t, SharedString::from(format!("hidden-{ix}")), false)
                        .child(name_and_path(t, name, path))
                        .child(
                            button(SharedString::from(format!("hidden-show-{ix}")), "Show")
                                .small()
                                .outlined()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.show_repo(repo.clone(), cx)),
                                ),
                        ),
                );
            }
            pane = pane.child(list.draw(t));
        }

        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_4()
                .child(
                    field("Add a local repository", &self.local_path)
                        .action(super::connection::browse(&self.local_path, "local-repo-browse", cx))
                        .wrong(p.wrong_in(Some(&self.local_path)))
                        .hint("The directory of an existing Git repository; no origin or account required")
                        .draw(t),
                )
                .child(button_line(
                    button("open-local-repo", "Add repository")
                        .small()
                        .outlined()
                        .disabled_because(
                            blank(&self.local_path, cx).then_some("Type a repository directory first"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_local_repo(cx))),
                ))
                .children(self.added.clone().map(|repo| {
                    let name = repo.repo.clone();
                    banner(t, Tone::Success, format!("{name} is added")).child(
                        button("open-added", format!("Open {name}")).small().primary().on_click(
                            cx.listener(move |this, _, window, cx| this.open_added(&repo, window, cx)),
                        ),
                    )
                })),
        );
        if !self.connections.is_empty() {
            let no_workspace = blank(&self.workspaces, cx);
            let mut actions = div().flex().flex_wrap().gap_2();
            for conn in &self.connections {
                let id = conn.id();
                let label = if self.connections.len() == 1 {
                    "Add workspace".to_string()
                } else {
                    format!("Add to {id}")
                };
                actions = actions.child(
                    button(SharedString::from(format!("workspace-add-{id}")), label)
                        .small()
                        .outlined()
                        .disabled_because(no_workspace.then_some("Type a workspace slug first"))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.add_workspace(Some(id.clone()), cx)),
                        ),
                );
            }
            pane = pane.child(
                field("Add a workspace", &self.workspaces)
                    .wrong(p.wrong_in(Some(&self.workspaces)))
                    .hint("An owner or organization the host does not list")
                    .draw(t)
                    .child(actions),
            );
        }
        pane
    }

    fn origin_form(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .pb_3()
            .child(
                field("Origin URL", &self.origin_url)
                    .wrong(self.picker.wrong_in(Some(&self.origin_url)))
                    .hint("Adds the remote only. Nothing is fetched or pushed.")
                    .draw(t),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("save-origin", "Add origin")
                            .small()
                            .tone(Tone::Accent)
                            .disabled_because(
                                blank(&self.origin_url, cx).then_some("Type the origin URL first"),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.save_origin(cx))),
                    )
                    .child(
                        button("cancel-origin", "Cancel")
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.edit_origin(None, window, cx))),
                    ),
            )
    }

    /// How well names in it can be looked up. The line is there before it is known, so no row grows when it is.
    fn stands_line(&self, repo: &RepoRef, t: &Theme) -> Stateful<Div> {
        let name = repo.full_name();
        let looked = self.languages.ready.repositories.iter().find(|r| r.repository == name);
        let says = looked.and_then(|r| match r.look {
            Look::Unknown { .. } => Some("What it is written in is not known yet".to_string()),
            _ => r.says.clone(),
        });
        let id = SharedString::from(format!("{}-stands", row_id(repo)));
        let Some(says) = says else { return div().id(id).child(meta(t, "\u{a0}")) };
        let mut kinds: Vec<_> = looked.iter().flat_map(|r| &r.code).filter_map(|code| code.how).collect();
        kinds.sort();
        kinds.dedup();
        let kinds = kinds
            .iter()
            .map(|how| format!("{}: {}", murdock_core::notice::capitalised(how.label()), how.means()));
        let kinds = kinds.collect::<Vec<_>>().join("\n");
        let tip = if kinds.is_empty() { says.clone() } else { format!("{says}\n\n{kinds}") };
        meta(t, select::read(says).pressed()).id(id).min_w_0().overflow_hidden().text_ellipsis().tip(tip)
    }

    /// Whether the languages' own tools run for it: a person's yes. The words over the list say what it means.
    fn tools_choice(&self, repo: &RepoRef, t: &Theme, cx: &mut Context<Main>) -> Option<Control> {
        let name = repo.full_name();
        let looked = self.languages.ready.repositories.iter().find(|r| r.repository == name)?;
        let on = self.picker.tools.get(&name).copied().or(looked.runs_tools)?;
        let id = SharedString::from(format!("{}-tools", row_id(repo)));
        let (target, around) = (repo.clone(), looked.inside.clone());
        let called = match looked.inside.as_slice() {
            [] => exact_click(),
            all => format!("{}, also in {}", exact_click(), murdock_core::text::some(all, usize::MAX)),
        };
        let el = labeled_checkbox(t, id, on, called).flex_none().px_1().on_click(cx.listener(
            move |this, _, _, cx| {
                cx.stop_propagation();
                this.let_tools_run(&target, around.clone(), !on, cx)
            },
        ));
        Some(el)
    }

    /// The repositories with a yes that no switch over this shows as on: each can be turned off here too.
    fn tools_elsewhere(&self, t: &Theme, cx: &mut Context<Main>) -> Option<Div> {
        let all = &self.languages.ready.elsewhere;
        if all.is_empty() {
            return None;
        }
        let mut list = card().heading(format!("Your yes to {} also stands for", exact_click()));
        for repository in all {
            let key = repository.clone.display().to_string();
            let one = repository.clone();
            let off = button(SharedString::from(format!("tools-off-{key}")), "Turn off")
                .small()
                .outlined()
                .disabled(self.picker.tools.contains_key(&key))
                .on_click(cx.listener(move |this, _, _, cx| this.end_tools_in(one.clone(), cx)));
            let path = murdock_core::config::home_short(repository.folder());
            let named = name_and_path(t, repository.name(), path);
            let id = SharedString::from(format!("tools-in-{key}"));
            list = list.row(row(t, id, false).child(named).child(off));
        }
        Some(list.draw(t))
    }

    /// The libraries whose names a registry may be told by a person's yes in the card, a row for each project.
    fn names_told(&self, t: &Theme, cx: &mut Context<Main>) -> Option<Div> {
        let all = &self.languages.ready.tells;
        if all.is_empty() {
            return None;
        }
        let mut list = card().heading("Your yes to fetching a library");
        for told in all {
            let (key, one) = (names_key(&told.repository), told.repository.clone());
            let off = button(SharedString::from(format!("{key}-off")), "Take back")
                .small()
                .outlined()
                .disabled(self.picker.tools.contains_key(&key))
                .on_click(cx.listener(move |this, _, _, cx| this.end_telling_names(one.clone(), cx)));
            let path = murdock_core::config::home_short(told.repository.folder());
            let named = name_and_path(t, told.repository.name(), path)
                .child(meta(t, select::read(told.says()).pressed()));
            list = list.row(row(t, SharedString::from(key), false).child(named).child(off));
        }
        Some(list.draw(t))
    }

    fn bases_line(&self, repo: &RepoRef, t: &Theme, cx: &mut Context<Main>) -> Option<Control> {
        let own = self.picker.picked(repo).map(|p| p.bases.clone()).unwrap_or_default();
        let found = self.picker.found_of(repo);
        let mut names = own.clone();
        names.extend(found.iter().map(|(b, _)| b.clone()).filter(|b| !own.contains(b)));
        if names.is_empty() {
            return None;
        }
        let target = repo.clone();
        Some(
            meta_link(
                t,
                SharedString::from(format!("lands-{}-{}", repo.workspace, repo.repo)),
                format!("Bases · {}", names.join(", ")),
            )
            .on_click(
                cx.listener(move |this, _, window, cx| this.edit_bases(Some(target.clone()), window, cx)),
            ),
        )
    }

    fn stack_merge_line(&self, repo: &RepoRef, cx: &mut Context<Main>) -> Option<Stateful<Div>> {
        if repo.is_local() {
            return None;
        }
        let prefs = self.picker.picked(repo).and_then(|p| p.stack_merge.clone());
        let (says, tone, act) = match prefs {
            Some(p) if p.on => (
                format!(
                    "Stack merges on · {}",
                    match p.commits {
                        murdock_core::config::Commits::One => "one commit per pull request",
                        murdock_core::config::Commits::Every => "every commit",
                    }
                ),
                Tone::Success,
                "Edit",
            ),
            _ => ("Stack merges off".to_string(), Tone::Neutral, "Set up"),
        };
        let target = repo.clone();
        Some(
            div()
                .id(SharedString::from(format!("stack-merge-{}-{}", repo.workspace, repo.repo)))
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(pill(says, tone))
                .child(
                    button(
                        SharedString::from(format!("stack-merge-btn-{}-{}", repo.workspace, repo.repo)),
                        act,
                    )
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_stack_setup_for(&target, cx))),
                ),
        )
    }

    fn bases_hover(
        &self,
        repo: &RepoRef,
        group: SharedString,
        cx: &mut Context<Main>,
    ) -> Option<Stateful<Div>> {
        let none = self.picker.picked(repo).is_none_or(|p| p.bases.is_empty())
            && self.picker.found_of(repo).is_empty();
        let editing = self.bases.as_ref().is_some_and(|b| b.repo.same(repo));
        if !none || editing {
            return None;
        }
        let target = repo.clone();
        Some(
            div()
                .id(SharedString::from(format!("lands-add-{}-{}", repo.workspace, repo.repo)))
                .flex_none()
                // harmless: opens a form.
                .invisible()
                .group_hover(group, |s| s.visible())
                .child(
                    button(
                        SharedString::from(format!("lands-btn-{}-{}", repo.workspace, repo.repo)),
                        "Add bases…",
                    )
                    .small()
                    .tooltip("Stacks end at a base. Its own pull request stays open.")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_bases(Some(target.clone()), window, cx)
                    })),
                ),
        )
    }

    fn bases_form(&self, repo: &RepoRef, t: &Theme, cx: &mut Context<Main>) -> Div {
        let found = self.picker.found_of(repo);
        let mut form = div().flex().flex_col().gap_2().px_3().pb_3();
        if !found.is_empty() {
            let mut chips = div().flex().flex_wrap().items_center().gap_2().child(meta(t, "Found:"));
            for (b, why) in found {
                chips = chips.child(pill(format!("{b} · {why}"), Tone::Neutral).read());
            }
            form = form.child(chips);
        }
        form.children(self.bases.as_ref().map(|e| e.draw(t, cx)))
    }

    fn land_choice(&self, repo: &RepoRef, t: &Theme, cx: &mut Context<Main>) -> Control {
        let p = &self.picker;
        let on_trunk = p.picked(repo).and_then(|x| x.land) == Some(Land::Trunk);
        let trunk = p.trunks.iter().find(|(r, _)| r.same(repo)).map_or("trunk", |(_, t)| t.as_str());
        let id = gpui::ElementId::Name(format!("land-{}-{}", repo.workspace, repo.repo).into());
        let target = repo.clone();
        let el = labeled_checkbox(t, id.clone(), on_trunk, format!("Straight to {trunk}"))
            .flex_none()
            .px_1()
            .tip(if on_trunk {
                    format!("A branch's button is Merge into {trunk} & push: no pull request. Off, it is Push & create PR")
                } else {
                    format!("Off: a branch's button is Push & create PR and the host merges it. On, it merges into {trunk} and pushes")
                })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.set_land_of(&target, if on_trunk { Land::Pr } else { Land::Trunk }, cx)
            }));
        mark_lit(t, el, &id)
    }

    fn added_row(&self, picked: &PickedRepo, t: &Theme, cx: &mut Context<Main>) -> Div {
        let p = &self.picker;
        let repo = &picked.repo;
        let key = row_id(repo);
        let group = SharedString::from(format!("{key}-row"));
        let busy = p.busy.as_ref().is_some_and(|b| b.same(repo));
        let checkouts = p.checkouts_of(repo);
        let place = match checkouts.first() {
            Some(first) => Some(describe_checkouts(first, checkouts.len())),
            None => picked.cloned_at().map(|p| p.display().to_string()),
        };
        let here = place.is_some();
        let host = repo.provider.map(|k| registry::info(k).label).unwrap_or("the host");
        let editing = self.bases.as_ref().is_some_and(|b| b.repo.same(repo));
        let asking = self.asks.as_ref().is_some_and(|a| a.is_of(repo));
        let adding_origin = self.origin_repo.as_ref().is_some_and(|o| o.repo.same(repo));
        let lead = div()
            .flex()
            .items_center()
            .gap_3()
            .child(repo_mark(&repo.repo, p.picture(repo).as_ref(), icon::SIZE))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        named(t, repo)
                            .children(here.then(|| self.bases_hover(repo, group.clone(), cx)).flatten())
                            .children(self.asks_hover(repo, group.clone(), cx)),
                    )
                    .child(match place {
                        Some(path) => path_line(t, path).into_any_element(),
                        None => note(t, format!("No checkout; read from {host}")).into_any_element(),
                    })
                    .child(self.stands_line(repo, t))
                    .children(self.bases_line(repo, t, cx))
                    .children(self.asks_line(repo, t, cx)),
            );
        let mut controls = Vec::new();
        if busy {
            controls.push(spinner(t.text_muted).into_any_element());
            controls.push(meta(t, "Cloning").into_any_element());
        } else if here {
            controls.push(self.land_choice(repo, t, cx).into_any_element());
            controls.extend(self.tools_choice(repo, t, cx).map(IntoElement::into_any_element));
            controls.extend(self.stack_merge_line(repo, cx).map(IntoElement::into_any_element));
        }
        if let Some((host, bound)) = p.wants_account(repo) {
            let again = bound.clone();
            let name = registry::info(host).label;
            let (says, why) = match &bound {
                None => (
                    format!("No {name} account"),
                    "Its branches show; its pull requests need an account".into(),
                ),
                Some(id) => (
                    format!("{id} is not signed in"),
                    format!(
                        "Its branches show; its pull requests wait for the connection “{id}” to be signed in again"
                    ),
                ),
            };
            controls.push(
                div()
                    .id(SharedString::from(format!("{key}-account")))
                    .child(pill(says, Tone::Neutral))
                    .tip(why)
                    .into_any_element(),
            );
            controls.push(
                button(
                    SharedString::from(format!("{key}-connect")),
                    match &again {
                        Some(id) => format!("Sign in {id}"),
                        None => format!("Connect {name}"),
                    },
                )
                .small()
                .tone(Tone::Accent)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let again = again.clone();
                    this.with_settings(|s| match &again {
                        Some(id) => s.sign_in_again(host, id, cx),
                        None => s.pick_provider(host, cx),
                    })
                }))
                .into_any_element(),
            );
        } else if let Some(could) = p.which_account(repo) {
            controls.push(
                div()
                    .id(SharedString::from(format!("{key}-which")))
                    .child(pill("Which account?", Tone::Neutral))
                    .tip("Its branches show; its pull requests wait until one connection is chosen for it")
                    .into_any_element(),
            );
            for id in could {
                let (repo, id) = (repo.clone(), id.clone());
                controls.push(
                    button(SharedString::from(format!("{key}-through-{id}")), format!("Read through {id}"))
                        .small()
                        .outlined()
                        .on_click(cx.listener(move |this, _, _, cx| this.read_through(repo.clone(), &id, cx)))
                        .into_any_element(),
                );
            }
        } else if !here && !busy && !repo.is_local() {
            let picked = picked.clone();
            controls.push(
                button(SharedString::from(format!("{key}-clone")), "Clone")
                    .small()
                    .outlined()
                    .disabled_because(p.busy.is_some().then_some("Another one is being cloned"))
                    .on_click(cx.listener(move |this, _, _, cx| this.clone_added(&picked, cx)))
                    .into_any_element(),
            );
        } else if repo.is_local() {
            let origin = picked.path.as_ref().and_then(|path| p.origins.get(path));
            if let Some(url) = origin {
                controls.push(
                    meta_clipped(t, SharedString::from(format!("{key}-origin")), format!("origin: {url}"))
                        .max_w_full()
                        .into_any_element(),
                );
            } else if !adding_origin {
                let picked = picked.clone();
                controls.push(
                    button(SharedString::from(format!("{key}-add-origin")), "Add origin…")
                        .small()
                        .outlined()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.edit_origin(Some(picked.clone()), window, cx)
                        }))
                        .into_any_element(),
                );
            }
        }
        let target = repo.clone();
        controls.push(
            button(SharedString::from(format!("{key}-hide")), "Hide")
                .small()
                .tooltip("Keep this repository out of the lists, whatever happens in its folder; the folder stays as it is")
                .on_click(cx.listener(move |this, _, _, cx| this.hide_repo(target.clone(), cx)))
                .into_any_element(),
        );
        let opened = repo.clone();
        let entry = row(t, SharedString::from(key), editing || adding_origin || asking)
            .group(group)
            .cursor_pointer()
            .hover(|s| s.bg(t.ghost_hover));
        let entry = with_controls(control(t, entry), lead, controls)
            .named(gpui::Role::Button, Some(repo.repo.clone().into()))
            .on_click(cx.listener(move |this, _, window, cx| this.open_added(&opened, window, cx)));
        let mut item = div().flex().flex_col().child(entry);
        if adding_origin {
            item = item.child(self.origin_form(t, cx));
        }
        if editing {
            item = item.child(self.bases_form(repo, t, cx));
        }
        item.children(self.asks_form(repo, t, cx))
    }
}
fn name_and_path(t: &Theme, name: String, path: String) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .flex_1()
        .min_w_0()
        .child(div().text_color(t.text).child(select::read(name).pressed()))
        .child(path_line(t, path))
}
