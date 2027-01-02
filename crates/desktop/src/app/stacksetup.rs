use crate::off::Off;
use crate::select;
use crate::ui::{DialogWidth, Tips, dialog};
use std::sync::Arc;

use gpui::{AnyElement, ClickEvent, Context, Div, Hsla, IntoElement, div, prelude::*, px};
use murdock_core::{
    config::{Commits, Config, RepoRef, StackMergePrefs},
    forge::{Capabilities, MergeStrategy, ProviderKind, rules},
    stack::{
        BranchInfo, RewritesShared,
        bases::{Choices, named},
        merge as stack_merge,
        setup::{self, History, Known},
    },
};

use super::{Main, OrGone};
use crate::{
    icon::{self, Icon},
    theme::{Theme, mono},
    typo::{Role, Typeset},
    ui::{Modal, Tone, button, modal, pill},
};

pub(super) struct StackSetup {
    pub(super) repo: usize,
    repo_ref: RepoRef,
    target: Option<String>,
    /// The pull request whose Merge brought it up, which the sheet then speaks of.
    pub(super) merges: Option<u64>,
    caps: Capabilities,
    history: Option<Result<History, String>>,
    commits: Commits,
    picked: bool,
    checked: Vec<String>,
    stack: Vec<Member>,
    host: ProviderKind,
    pub(super) editor: Option<super::bases::Editor>,
    pub(super) choices: Choices,
    suggestions: Vec<String>,
    pub(super) refreshing: bool,
    read: Arc<()>,
    warning: Option<String>,
    pub(super) undo_bases: Option<(super::bases::Edit, murdock_core::notice::Said)>,
    links: Vec<(&'static str, String)>,
}

/// Why Merge on `id` asks for stack merges: `under` are those it sits on, the bottom first.
fn why_setup(id: u64, under: &[u64]) -> String {
    let (on, first) = match under {
        [] => {
            return format!(
                "#{id} is part of a stack. To land it together needs stack merges, which are off here."
            );
        }
        [one] => (format!("#{one}"), one),
        [first, ..] => (format!("{} other pull requests", under.len()), first),
    };
    format!(
        "#{id} sits on {on}, so they land together, bottom first. That needs stack merges, which are off here. \
         To merge without them, start with #{first}."
    )
}

#[derive(Clone)]
pub(super) struct Member {
    pub(super) branch: String,
    pub(super) pr: Option<u64>,
    pub(super) title: String,
    commits: Vec<(String, String)>,
}

impl Member {
    pub(super) fn of(info: &BranchInfo) -> Self {
        let pr = info.pr.as_ref();
        Member {
            branch: info.branch.clone(),
            pr: pr.map(|p| p.id),
            title: pr.map(|p| p.title.clone()).unwrap_or_else(|| info.title.clone()),
            commits: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub(super) struct RewriteAsk {
    pub(super) repo: usize,
    pub(super) branch: String,
    pub(super) refused: RewritesShared,
}

impl Main {
    pub(super) fn stack_prefs(&self, repo: usize) -> Option<StackMergePrefs> {
        let r = self.repos.get(repo)?;
        self.prefs.picked(&r.session.repo).and_then(|p| p.stack_merge.clone())
    }

    pub(super) fn stack_merges_on(&self, repo: usize) -> bool {
        self.stack_prefs(repo).is_some_and(|p| p.on)
    }

    pub(super) fn stack_commits(&self, repo: usize) -> Commits {
        self.stack_prefs(repo).map(|p| p.commits).unwrap_or(Commits::Every)
    }

    pub(super) fn open_stack_setup(&mut self, repo: usize, target: Option<String>, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        tracing::info!(target: "murdock::ui", "stack merge setup for {}", session.repo.full_name());
        let prefs = self.stack_prefs(repo);
        let infos = self.home.infos(repo).unwrap_or_default();
        self.reading.stack_help.shut(cx);
        if let Some(settings) = &mut self.settings {
            settings.bases = None;
        }
        let was = self.running.stack_setup.as_mut().filter(|s| s.repo == repo);
        let merges = was.as_ref().filter(|s| s.target == target).and_then(|s| s.merges);
        let undo_bases = was.and_then(|s| s.undo_bases.take());
        self.running.stack_setup.open(StackSetup {
            merges,
            repo,
            repo_ref: session.repo.clone(),
            target,
            caps: session.forge.capabilities(),
            history: None,
            commits: prefs.as_ref().map(|p| p.commits).unwrap_or_default(),
            picked: prefs.is_some(),
            checked: prefs.map(|p| p.checked).unwrap_or_default(),
            stack: Vec::new(),
            refreshing: true,
            read: Arc::new(()),
            warning: None,
            host: session.forge.kind(),
            editor: None,
            undo_bases,
            suggestions: Vec::new(),
            choices: Choices::default(),
            links: session.forge.settings_links(),
        });
        self.refresh_stack_setup(repo, &infos, cx);
        crate::frames::notify(cx);
    }

    /// The rows were read again: the stack and where it lands are whatever they and the bases say now.
    pub(super) fn refresh_stack_setup(&mut self, repo: usize, infos: &[BranchInfo], cx: &mut Context<Self>) {
        let Some(s) = self.running.stack_setup.as_mut().filter(|s| s.repo == repo) else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let trunk = self.repos.trunk_of(repo).unwrap_or_default();
        let chain = s.target.as_deref().map(|t| stack_merge::whole(infos, t)).unwrap_or_default();
        let landing = stack_merge::landing(infos, &chain, trunk.clone());
        let bottom = chain.first().and_then(|b| stack_merge::row_of(infos, b)).and_then(|i| i.pr.clone());
        let warning = bottom.as_ref().and_then(|p| stack_merge::crosses_base(infos, p, &landing));
        let stack: Vec<Member> =
            chain.iter().filter_map(|b| stack_merge::row_of(infos, b)).map(Member::of).collect();
        let shown = |stack: &[Member]| stack.iter().map(|m| (m.branch.clone(), m.pr)).collect::<Vec<_>>();
        if !s.refreshing
            && s.warning == warning
            && s.choices.landing.as_ref() == (!chain.is_empty()).then_some(&landing)
            && shown(&s.stack) == shown(&stack)
        {
            return;
        }
        s.warning = warning;
        s.stack = stack;
        if let Some((_, said)) = &mut s.undo_bases
            && let Some(previous) = &s.choices.landing
            && previous != &landing
        {
            let count = s.stack.len();
            said.detail = Some(format!(
                "This stack now has {count} pull request{} for {landing}.",
                murdock_core::text::plural(count)
            ));
        }
        s.choices = Choices::from_rows(trunk, infos);
        s.choices.landing = (!chain.is_empty()).then_some(landing.clone());
        s.suggestions.clear();
        s.history = None;
        s.refreshing = false;
        s.read = Arc::new(());
        let request = s.read.clone();
        cx.spawn(async move |this, cx| {
            if let Some(git) = session.git.clone()
                && let Ok(refs) = cx.background_executor().off(move || git.refs()).await
            {
                this.update(cx, |this, cx| {
                    let Some(s) =
                        this.running.stack_setup.as_mut().filter(|s| Arc::ptr_eq(&s.read, &request))
                    else {
                        return;
                    };
                    s.choices.include_refs(refs);
                    s.suggestions = s.choices.ranked();
                    crate::frames::notify(cx);
                })
                .or_gone();
            }
            let read = cx
                .background_executor()
                .off(move || {
                    session.forge.warm();
                    let mut caps = session.forge.capabilities();
                    if caps.merges_stacks {
                        let forge = session.forge.as_ref();
                        let rules = bottom.as_ref().and_then(|pr| rules::read(forge, pr));
                        caps.merge_strategies = rules::offered(forge, rules.as_ref());
                    }
                    let git = session.git.clone();
                    let history = match &git {
                        Some(git) => {
                            setup::history(git, session.forge.as_ref()).map_err(|e| format!("{e:#}"))
                        }
                        None => Err("no checkout of this repository here".to_string()),
                    };
                    let mut commits = Vec::new();
                    if let Some(git) = &git {
                        let mut under = murdock_core::git::on_origin(&landing);
                        for b in &chain {
                            let own = git.log_between(&under, b).unwrap_or_default();
                            commits.push(own);
                            under.clone_from(b);
                        }
                    }
                    (caps, history, commits)
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(s) = this.running.stack_setup.as_mut().filter(|s| Arc::ptr_eq(&s.read, &request))
                else {
                    return;
                };
                let (caps, history, commits) = read;
                s.caps = caps;
                if !s.picked {
                    s.commits = setup::default_commits(&s.caps, history.as_ref().ok());
                }
                if let Ok(h) = &history {
                    s.choices.include_history(h);
                    s.suggestions = s.choices.ranked();
                }
                s.history = Some(history);
                for (m, c) in s.stack.iter_mut().zip(commits) {
                    m.commits = c;
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    /// The rows could not be read again after a change: say so where the stack would be.
    pub(super) fn stack_setup_unread(&mut self, repo: usize, why: &str) {
        let Some(s) = self.running.stack_setup.as_mut().filter(|s| s.repo == repo && s.refreshing) else {
            return;
        };
        s.refreshing = false;
        s.stack.clear();
        s.warning = Some(format!("Couldn’t update the stack: {why}"));
    }

    pub(crate) fn open_stack_setup_for(&mut self, repo: &RepoRef, cx: &mut Context<Self>) {
        match self.repos.iter().position(|r| r.session.repo.same(repo)) {
            Some(ix) => self.open_stack_setup(ix, None, cx),
            None => self.fail(format!("{} is not open here", repo.full_name())),
        }
    }

    fn shut_setup(&mut self) -> Option<&StackSetup> {
        let setup = self.running.stack_setup.as_mut()?;
        if let Some((before, said)) = setup.undo_bases.take() {
            let repo = setup.repo_ref.clone();
            self.base_notice(&repo, Some(before), said);
        }
        self.running.stack_setup.shut()
    }

    pub(super) fn close_stack_setup(&mut self, cx: &mut Context<Self>) {
        self.shut_setup();
        crate::frames::notify(cx);
    }

    fn save_stack_setup(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(s) = self.shut_setup() else { return };
        let (ix, repo_ref) = (s.repo, s.repo_ref.clone());
        let prefs = StackMergePrefs { on, dismissed: !on, commits: s.commits, checked: s.checked.clone() };
        let before = self.stack_prefs(ix).unwrap_or_default();
        self.keep_stack_prefs(&repo_ref, prefs, "save the stack merge setup", cx, move |this, repo| {
            let what = if on { "Stack merges are on" } else { "Stack merges stay off" };
            let title = format!("{what} for {}", repo.full_name());
            if !on {
                return this.answer(title);
            }
            this.note(title.clone());
            let detail = "A stack's panel now has Merge whole stack".to_string();
            let said = murdock_core::notice::Said { title: title.clone(), detail: Some(detail) };
            let undo =
                super::toasts::ToastAct::StackPrefs { at: Some(ix), repo: repo.clone(), prefs: before };
            this.notices.tell(murdock_core::notice::Tone::Success, &title, said, None, Some(undo));
        });
    }

    pub(super) fn restore_stack_prefs(
        &mut self,
        repo: &RepoRef,
        prefs: StackMergePrefs,
        cx: &mut Context<Self>,
    ) {
        self.keep_stack_prefs(repo, prefs, "put the stack merge setup back", cx, |this, repo| {
            this.answer(format!("Stack merge setup for {} put back", repo.full_name()));
        });
    }

    fn keep_stack_prefs(
        &mut self,
        repo: &RepoRef,
        prefs: StackMergePrefs,
        what: &'static str,
        cx: &mut Context<Self>,
        kept: impl FnOnce(&mut Self, &RepoRef) + 'static,
    ) {
        let shown = prefs.clone();
        let shows = |cfg: &mut Config| {
            if let Some(p) = cfg.repos.iter_mut().find(|p| p.repo.same(repo)) {
                p.stack_merge = Some(shown);
            }
        };
        self.show_ahead(shows, cx);
        let (of, repo) = (repo.clone(), repo.clone());
        self.save_and_reread(
            move || Config::write_stack_merge(&of, &prefs),
            cx,
            move |this, wrote, _| match wrote {
                Ok(_) => kept(this, &repo),
                Err(e) => this.fail_with(what, &e),
            },
        );
    }

    pub(super) fn dismiss_stack_banner(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some(r) = self.repos.get(repo) else { return };
        let which = r.session.repo.clone();
        let mut prefs = self.stack_prefs(repo).unwrap_or_default();
        prefs.dismissed = true;
        self.keep_stack_prefs(&which, prefs, "put the stack merge offer away", cx, |this, _| {
            this.answer("Stack merges: set them up any time in Settings › Repositories");
        });
    }

    pub(super) fn offers_stack_merges(&self, repo: usize) -> bool {
        let hosted = self.repos.get(repo).is_some_and(|r| !r.session.repo.is_local());
        hosted && self.stack_prefs(repo).is_none_or(|p| !p.on && !p.dismissed)
    }

    pub(super) fn stack_setup_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let s = self.running.stack_setup.drawn()?;
        let history = s.history.as_ref().and_then(|h| h.as_ref().ok());
        let native = s.caps.merges_stacks;
        let needs = setup::needs(&s.caps, history, &s.checked, s.commits);
        let blocked = needs.iter().any(|n| n.required && n.known.refused());
        let name = s.repo_ref.repo.clone();

        let mut left = div().w(px(LEFT_W)).flex_none().flex().flex_col().gap_4();
        let source = match &s.history {
            _ if s.caps.strategies_read => "Merge methods from the host".to_string(),
            None => "Reading recent merges…".to_string(),
            Some(Err(e)) => format!("could not read your last merges: {e}"),
            Some(Ok(h)) if h.read == 0 => String::new(),
            Some(Ok(h)) => format!("{} recent merges checked", h.read),
        };
        if native {
            left = left.child(div().typeset(t, Role::Small).child(select::read(
                "GitHub handles the stack in one request. Check the merge method in the plan before you confirm.",
            )));
        } else {
            left = left.child(self.commits_pick(t, s, cx));
        }
        left = left.child(section(t, "Repository rules", &source));
        let mut list = div().flex().flex_col().gap_3();
        for (ix, n) in needs.iter().enumerate() {
            list = list.child(self.need_row(t, ix, n, s, cx));
        }
        left = left
            .child(list)
            .when(!native && s.commits == Commits::One, |d| d.child(safety(t, s.caps.skip_ci.is_some())));
        let bases = self.bases_of(&s.repo_ref);
        let right = div()
            .flex_1()
            .min_w_0()
            .pl_5()
            .border_l_1()
            .border_color(t.border_variant)
            .flex()
            .flex_col()
            .gap_5()
            .child(self.setup_bases(t, s, &bases, cx))
            .when(s.refreshing || s.warning.is_some() || !s.stack.is_empty(), |d| d.child(preview(t, s)));
        let primary = if blocked {
            button("stack-setup-again", "Check again")
                .room_for(["Turn on stack merges"])
                .small()
                .primary()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    let Some((repo, target)) =
                        this.running.stack_setup.as_ref().map(|s| (s.repo, s.target.clone()))
                    else {
                        return;
                    };
                    this.open_stack_setup(repo, target, cx);
                }))
                .into_any_element()
        } else {
            button("stack-setup-on", "Turn on stack merges")
                .room_for(["Turn on stack merges"])
                .small()
                .primary()
                .disabled_because(s.editor.as_ref().map(|_| "Add the base or cancel the edit first"))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_stack_setup(true, cx)))
                .into_any_element()
        };
        let high = if s.host == murdock_core::forge::ProviderKind::GitHub { HIGH_NATIVE } else { HIGH };
        let card = dialog("stack-setup", DialogWidth::Wide)
            .high(high)
            .title(format!("Set up stack merges · {name}"))
            .about(self.setup_about(s, t))
            .child(div().flex().gap_5().child(left).child(right))
            .lead(super::stackhelp::guide(s.host))
            .action(
                button("stack-setup-later", "Not now")
                    .small()
                    .outlined()
                    .shortcut("back")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_stack_setup(cx))),
            )
            .action(primary)
            .draw(t);
        Some(
            modal(t, card, crate::layer::OVER_DIALOG)
                .stands()
                .shuts(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.close_stack_setup(cx))),
        )
    }

    /// What turning it on does and, where a press on Merge brought the sheet up, why it came, what is in the way
    /// of that pull request besides, and how to merge without it.
    fn setup_about(&self, s: &StackSetup, t: &Theme) -> Div {
        let calm = div()
            .child(select::read("Review the plan before each merge. Turning this on won’t merge anything."));
        let Some((id, target)) = s.merges.zip(s.target.as_deref()) else { return calm };
        let chain = self.home.stack_chain_at(s.repo, target);
        let at = chain.iter().position(|i| i.branch == target).unwrap_or(0);
        let under: Vec<u64> =
            chain[..at].iter().filter(|i| i.in_review()).filter_map(|i| Some(i.pr.as_ref()?.id)).collect();
        let why = why_setup(id, &under);
        let info = chain.get(at);
        let held = info
            .and_then(|i| super::detail::rail::blocked(&i.state, (&i.branch, i.parent.as_deref()?)))
            .map(|b| b.says);
        let pr = info.and_then(|i| i.pr.as_ref());
        let asked = pr.and_then(|p| murdock_core::forge::objection(&p.objectors()));
        let draft = pr.filter(|p| p.draft).map(|_| "it is a draft".to_string());
        let way: Vec<String> =
            [draft, held, self.build_failed(s.repo, id), asked].into_iter().flatten().collect();
        let way = (!way.is_empty()).then(|| {
            let says = format!("#{id} is not ready either: {}.", way.join(", "));
            div().text_color(Tone::Danger.color(t)).child(select::read(says))
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_color(t.text).child(select::read(why)))
            .children(way)
            .child(calm)
    }

    fn need_row(&self, t: &Theme, ix: usize, n: &setup::Need, s: &StackSetup, cx: &mut Context<Self>) -> Div {
        let (mark, ink) = match &n.known {
            k if k.ok() => {
                (if matches!(k, Known::Checked) { Icon::Check } else { Icon::Passed }, Tone::Success.color(t))
            }
            k if k.refused() => (Icon::Failed, Tone::Danger.color(t)),
            Known::Looks => (Icon::Info, Tone::Info.color(t)),
            Known::NotSeen { .. } => (Icon::Unknown, Tone::Warning.color(t)),
            _ => (Icon::Unknown, t.text_muted),
        };
        let link = n.link(&s.links).cloned();
        let tick = !n.known.ok() && !n.known.refused();
        let id = n.id;
        let mut actions = div().flex().items_center().gap_2();
        let link = link.filter(|_| !n.known.ok() || n.known.refused());
        let link_shown = link.is_some();
        if let Some((label, url)) = link {
            actions = actions.child(
                button(("need-link", ix), format!("Open {}", label.to_lowercase()))
                    .small()
                    .icon(Icon::External)
                    .tooltip(url.clone())
                    .on_click(move |_: &ClickEvent, _, cx: &mut gpui::App| cx.open_url(&url)),
            );
        }
        let mut said = div().flex().items_center().gap_3().when(!matches!(n.known, Known::Checked), |r| {
            r.child(div().typeset(t, Role::MetaFaint).child(select::label(n.known.source())))
        });
        if tick || matches!(n.known, Known::Checked) {
            let on = matches!(n.known, Known::Checked);
            said = said.child(crate::ui::labeled_checkbox(t, ("need-tick", ix), on, "I checked").on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let Some(s) = this.running.stack_setup.as_mut() else { return };
                    match s.checked.iter().position(|c| c == id) {
                        Some(i) => {
                            s.checked.remove(i);
                        }
                        None => s.checked.push(id.to_string()),
                    }
                    crate::frames::notify(cx);
                }),
            ));
        }
        div().flex().gap_2().child(div().pt_0p5().child(icon::draw(mark, ink).size(px(icon::SIZE_SM)))).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(div().typeset(t, Role::Small).child(select::label(n.title.clone())))
                                .child(help(t, ("need-help", ix), explain(n.id))),
                        )
                        .child(said),
                )
                .child(div().typeset(t, Role::SmallMuted).child(select::read(n.says.clone())))
                .when(link_shown, |d| d.child(actions)),
        )
    }

    fn commits_pick(&self, t: &Theme, s: &StackSetup, cx: &mut Context<Self>) -> Div {
        let squash_off = s.caps.strategies_read
            && !s.caps.merge_strategies.contains(&murdock_core::forge::MergeStrategy::Squash);
        let option = |id: &'static str,
                      which: Commits,
                      title: &'static str,
                      tag: Option<&'static str>,
                      says: &'static str| {
            let on = s.commits == which;
            crate::ui::control(t, div().id(id))
                .named(gpui::Role::RadioButton, Some(title.into()))
                .flex()
                .gap_2()
                .p_2()
                .rounded_md()
                .cursor_pointer()
                .hover(|d| d.bg(t.ghost_hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(s) = this.running.stack_setup.as_mut() {
                        s.commits = which;
                        s.picked = true;
                        crate::frames::notify(cx);
                    }
                }))
                .child(radio(t, on))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().typeset(t, Role::Small).child(select::label(title)))
                                .children(tag.map(|g| pill(g, Tone::Accent).no_dot())),
                        )
                        .child(div().typeset(t, Role::SmallMuted).child(select::read(says).pressed())),
                )
        };
        let squashes = s.history.as_ref().and_then(|h| h.as_ref().ok()).map(|h| (h.squash, h.read));
        let note = match squashes {
            _ if squash_off => Some("Squash merges are off on the host, so the stack lands with every commit. Turn squash on in the repository's merge strategies for one commit per pull request.".to_string()),
            Some((0, n)) if n >= 10 => Some(format!("None of your last {n} merges were squashed, so every commit is kept by default.")),
            _ => None,
        };
        let recommended = note.is_none().then_some("recommended");
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().items_center().gap_1().child(section(t, "Each pull request lands as", "")).child(help(t, "commits-help", explain("commits"))))
            .children(note.map(|n| div().typeset(t, Role::SmallMuted).child(select::read(n))))
            .child(option(
                "stack-one",
                Commits::One,
                "One commit",
                recommended,
                if s.caps.merge_after_squash {
                    "GitLab adds a merge commit after each squash. A restack can trigger new builds and reset approvals."
                } else {
                    "Squash each pull request separately, starting at the bottom. A restack can trigger new builds and reset approvals."
                },
            ))
            .child(option(
                "stack-every",
                Commits::Every,
                "Every commit as written",
                None,
                keeps(&s.caps),
            ))
    }

    fn setup_bases(&self, t: &Theme, s: &StackSetup, bases: &[String], cx: &mut Context<Self>) -> Div {
        let mut chips =
            div().flex().items_center().flex_wrap().gap_2().child(chip(t, &s.choices.trunk, "trunk", None));
        for (ix, b) in bases.iter().enumerate().filter(|(_, b)| **b != s.choices.trunk) {
            let repo = s.repo_ref.clone();
            let removed = b.clone();
            chips = chips.child(chip(
                t,
                b,
                if s.choices.missing(b) { "no matching branch here" } else { "" },
                Some(
                    crate::ui::control(t, div().id(("base-remove", ix)))
                        .named(gpui::Role::Button, Some(format!("Remove {b} from bases").into()))
                        .cursor_pointer()
                        .tip(format!("Remove {b} from bases"))
                        .child(icon::draw(Icon::Close, t.text_muted).size(px(icon::SIZE_SM)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let mut rest = this.bases_of(&repo);
                            rest.retain(|b| b != &removed);
                            this.set_bases(&repo, rest, cx);
                        }))
                        .into_any_element(),
                ),
            ));
        }
        let repo = s.repo_ref.clone();
        let mut body =
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(section(t, "Bases", "Changes here save immediately"))
                        .child(help(t, "bases-help", explain("bases"))),
                )
                .child(div().typeset(t, Role::SmallMuted).child(select::read(
                    "A stack ends at its base. The base’s own pull request stays open.",
                )));
        if let Some(editor) = &s.editor {
            return body.child(chips).child(editor.draw(t, cx));
        }
        chips = chips.child(button("add-base", "Add base…").outlined().on_click(
            cx.listener(move |this, _, window, cx| this.edit_bases(Some(repo.clone()), window, cx)),
        ));
        body = body.child(chips);
        if let Some((before, said)) = &s.undo_bases {
            let repo = s.repo_ref.clone();
            let restore = before.clone();
            body =
                body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().typeset(t, Role::Small).child(select::read(said.title.clone())))
                                .children(said.detail.clone().map(|text| {
                                    div().typeset(t, Role::SmallMuted).child(select::read(text))
                                })),
                        )
                        .child(button("undo-bases", "Undo").outlined().on_click(cx.listener(
                            move |this, _, _, cx| this.apply_bases(&repo, restore.clone(), false, cx),
                        ))),
                );
        }
        for (i, (name, why)) in s
            .suggestions
            .iter()
            .filter_map(|b| s.choices.reason(b).map(|why| (b, why)))
            .filter(|(b, _)| !named(bases, b))
            .take(2)
            .enumerate()
        {
            let repo = s.repo_ref.clone();
            let base = name.clone();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().typeset(t, Role::Small).child(select::read(why)))
                    .child(
                        button(("add-suggested-base", i), "Add as base").small().tone(Tone::Accent).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let mut bases = this.bases_of(&repo);
                                bases.push(base.clone());
                                this.set_bases(&repo, bases, cx);
                            }),
                        ),
                    ),
            );
        }
        body
    }

    pub(super) fn rewrite_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let ask = self.running.rewrite.drawn()?;
        let r = &ask.refused;
        let mut lost = div().flex().flex_col().gap_0p5().p_3().rounded_md().bg(t.background);
        for l in r.lost.iter().take(8) {
            lost =
                lost.child(div().font_family(mono()).typeset(t, Role::Meta).child(select::read(l.clone())));
        }
        if r.lost.len() > 8 {
            lost = lost.child(
                div()
                    .typeset(t, Role::MetaFaint)
                    .child(select::read(format!("and {} more", r.lost.len() - 8))),
            );
        }
        let card = dialog("rewrite", DialogWidth::Narrow)
            .title(format!("Rewrite {}'s history on origin?", r.branch))
            .about(format!(
                "{} is {} other work lands on. This push replaces {} commit{} there that teammates may already have; anyone who has them will have to fix their copy.",
                r.branch,
                r.kind,
                r.lost.len(),
                murdock_core::text::plural(r.lost.len())
            ))
            .child(lost)
            .action(
                button("rewrite-cancel", "Cancel").small().outlined().answers().shortcut("back").on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.running.rewrite.shut();
                        crate::frames::notify(cx);
                    },
                )),
            )
            .action(
                button("rewrite-go", format!("Rewrite {}", r.branch))
                    .small()
                    .primary()
                    .tone(Tone::Danger)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.confirm_rewrite(cx))),
            )
            .draw(t);
        Some(modal(t, card, crate::layer::INTERRUPT).shuts(cx.listener(
            |this, _: &gpui::MouseDownEvent, _, cx| {
                this.running.rewrite.shut();
                crate::frames::notify(cx);
            },
        )))
    }

    fn confirm_rewrite(&mut self, cx: &mut Context<Self>) {
        let Some(ask) = self.running.rewrite.shut().cloned() else { return };
        tracing::info!(target: "murdock::ui", "rewrite {} confirmed", ask.refused.branch);
        self.running.rewrite_ok = Some((ask.repo, ask.branch.clone(), vec![ask.refused.branch]));
        self.stack_op(ask.repo, super::ops::StackOp::PushOver(ask.branch), cx);
    }
}

// grid: all of it with a rule that asks for something. Where the host merges stacks itself there is less.
const HIGH: f32 = 680.;
const HIGH_NATIVE: f32 = 480.;
// grid: the checklist's column.
const LEFT_W: f32 = 420.;
// grid: a row of the log, tall enough for its dot and a line of meta text.
const LOG_ROW: f32 = 22.;
// glyph: a commit's dot on the log's line.
const DOT: f32 = 9.;

fn section(t: &Theme, label: &str, side: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().typeset(t, Role::Overline).child(select::label(label.to_string())))
        .child(
            div()
                .typeset(t, Role::MetaFaint)
                .children((!side.is_empty()).then(|| select::read(side.to_string()))),
        )
}

fn radio(t: &Theme, on: bool) -> Div {
    let ink = if on { Tone::Accent.color(t) } else { t.text_muted };
    // glyph: a radio, the size of a small icon, its dot half of it.
    div()
        .mt_0p5()
        .size(px(12.))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(ink)
        .flex()
        .items_center()
        .justify_center()
        .when(on, |d| d.child(crate::ui::dot(ink)))
}

fn chip(t: &Theme, name: &str, why: &str, remove: Option<AnyElement>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .h_6()
        .rounded_md()
        .border_1()
        .border_color(t.border)
        .bg(t.ghost_hover)
        .max_w_full()
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(mono())
                .typeset(t, Role::Small)
                .child(select::read(name.to_string())),
        )
        .when(!why.is_empty(), |d| {
            d.child(div().typeset(t, Role::MetaFaint).child(select::label(why.to_string())))
        })
        .children(remove)
}

fn help(t: &Theme, id: impl Into<gpui::ElementId>, text: &'static str) -> impl IntoElement {
    // glyph: a small circled question mark.
    div()
        .id(id)
        .size(px(14.))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(t.text_placeholder)
        .flex()
        .items_center()
        .justify_center()
        .typeset(t, Role::MetaFaint)
        .child("?")
        .tip(text)
}

fn explain(id: &str) -> &'static str {
    match id {
        "fast_forward" => "All commits on the base must already be on your branch. Otherwise, restack first.",
        "rebase_fast_forward" => "The host replays your commits on the new base. Their IDs change.",
        "merge_checks" => {
            "Your token may hide some rules. The host can still block a merge. Anything already merged stays merged."
        }
        "squash" => {
            "If a later change conflicts or would be lost, the plan names the branches to restack and force push."
        }
        "force_push" => {
            "A force push replaces commits on your branch. A lease stops the push if someone else pushed first."
        }
        "commits" => {
            "One commit squashes each pull request separately. Every commit keeps the individual changes."
        }
        "bases" => {
            "Add a branch like test or a pattern like release/*. Removing it here leaves the branch in Git."
        }
        _ => "",
    }
}

fn keeps(caps: &Capabilities) -> &'static str {
    use murdock_core::forge::MergeStrategy::{FastForward, Rebase};
    let has = |s| caps.merge_strategies.contains(&s);
    match (has(FastForward), has(Rebase)) {
        (true, true) => {
            "Fast-forward when possible. If the base moves, the host can rebase your commits and give them new IDs."
        }
        (true, false) => {
            "Fast-forward to your last commit. If the base moves, the merge stops until you restack."
        }
        (false, true) => "The host rebases your commits onto the base. Their IDs change.",
        (false, false) => "This requires fast-forward merges. Check the repository settings.",
    }
}

fn safety(t: &Theme, carry: bool) -> Div {
    let row = |s: &'static str| {
        div()
            .flex()
            .gap_2()
            .child(icon::draw(Icon::Check, Tone::Success.color(t)).size(px(icon::SIZE_SM)))
            .child(div().flex_1().min_w_0().typeset(t, Role::SmallMuted).child(select::read(s)))
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().typeset(t, Role::Overline).child(select::label("What gets rewritten")))
                .child(help(t, "rewrite-help", explain("force_push"))),
        )
        .child(row("A stack merge only adds commits to the base."))
        .child(row("The plan names each of your branches that needs a force push."))
        .child(row("Rewriting trunk or a base needs separate confirmation."))
        .when(carry, |d| d.child(row("If no files change, a restack can use [skip ci] and copy passing build statuses to the new commit without rebuilding.")))
}

fn preview(t: &Theme, s: &StackSetup) -> Div {
    if s.refreshing {
        return div().typeset(t, Role::SmallMuted).child(select::label("Updating the stack…"));
    }
    if let Some(warning) = &s.warning {
        return div()
            .typeset(t, Role::Small)
            .text_color(Tone::Warning.color(t))
            .child(select::read(warning.clone()));
    }
    let base = s.choices.landing.as_deref().unwrap_or(&s.choices.trunk);
    let stack = &s.stack;
    if s.history.is_none() {
        return div().typeset(t, Role::SmallMuted).child(select::label("Checking the merge method…"));
    }
    let method = stack_merge::merge_method(s.caps.merges_stacks, &s.caps.merge_strategies, s.commits);
    let base = base.to_owned();
    let lands_ink = Tone::Accent.color(t);
    let lines_of = |m: &Member| -> Vec<(String, String, Option<u64>)> {
        let mut lines = Vec::new();
        if method == MergeStrategy::Squash {
            if s.caps.merge_after_squash {
                lines.push((String::new(), format!("Merge {}", m.branch), m.pr));
            }
            lines.push((String::new(), m.title.clone(), m.pr));
        } else {
            if method == MergeStrategy::MergeCommit {
                lines.push((String::new(), format!("Merge {}", m.branch), m.pr));
            }
            if m.commits.is_empty() {
                lines.push((String::new(), "Commits unavailable".into(), m.pr));
            }
            for (sha, subject) in &m.commits {
                let id = if method == MergeStrategy::Rebase { "" } else { &sha[..7.min(sha.len())] };
                lines.push((id.to_owned(), subject.clone(), m.pr));
            }
        }
        lines
    };
    let lines: Vec<_> = stack.iter().rev().flat_map(lines_of).collect();
    let out = div().flex().flex_col().gap_3().child(section(
        t,
        &format!("After merging into {base}"),
        match method {
            MergeStrategy::Rebase => "Rebase · new commit IDs",
            MergeStrategy::Squash if s.caps.merge_after_squash => "Squash + merge commit",
            MergeStrategy::Squash if s.host == ProviderKind::GitLab && !s.caps.strategies_read => {
                "Squash · may add a merge commit"
            }
            _ => method.label(),
        },
    ));
    let row = |(sha, subject, pr): &(String, String, Option<u64>)| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .font_family(mono())
            .typeset(t, Role::Meta)
            .child(lane(t.text_placeholder, lands_ink, true, true))
            .child(
                div()
                    .flex_none()
                    .text_color(Tone::Warning.color(t).opacity(0.8))
                    .when(sha.is_empty(), |d| d.hidden())
                    .when(!sha.is_empty(), |d| d.child(select::read(sha.to_string()))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(t.text)
                    .child(match sha.is_empty() {
                        true => select::read(subject.to_string()),
                        false => select::read(subject.to_string()).beside(),
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(lands_ink)
                    .children(pr.map(|p| select::read(format!("#{p}")).beside())),
            )
    };
    let mut log = div().flex().flex_col().p_3().rounded_md().bg(t.background).child(
        div()
            .pb_2()
            .font_family(mono())
            .typeset(t, Role::MetaFaint)
            .child(select::read(format!("$ git log --graph --oneline {base}"))),
    );
    let (head, hidden, tail) = fold(lines, KEEP_HEAD, KEEP_TAIL);
    log = log
        .children(head.iter().map(row))
        .when(hidden > 0, |d| d.child(folded(t, hidden, "land")))
        .children(tail.iter().map(row));
    log = log.child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .font_family(mono())
            .typeset(t, Role::Meta)
            .child(lane(t.text_placeholder, t.text_placeholder, true, false))
            .child(
                div()
                    .flex_1()
                    .text_color(t.text_placeholder)
                    .child(select::read(format!("{base} as it is now"))),
            ),
    );
    out.child(log)
}

fn fold<T>(mut items: Vec<T>, head: usize, tail: usize) -> (Vec<T>, usize, Vec<T>) {
    if items.len() <= head + tail + 2 {
        return (items, 0, Vec::new());
    }
    let tail_items = items.split_off(items.len() - tail);
    let hidden = items.len() - head;
    items.truncate(head);
    (items, hidden, tail_items)
}

const KEEP_HEAD: usize = 3;
const KEEP_TAIL: usize = 2;

fn folded(t: &Theme, n: usize, what: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(rail_only(t.text_placeholder))
        .child(div().typeset(t, Role::MetaFaint).child(select::label(format!("{n} more {what}"))))
}

fn rail_only(rail: Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let x = bounds.origin.x + px(LANE / 2.);
            for k in 0..4 {
                let y = bounds.origin.y + px(LOG_ROW * (k as f32 + 0.5) / 4.);
                window.paint_quad(
                    gpui::fill(
                        gpui::Bounds::centered_at(gpui::point(x, y), gpui::size(px(2.), px(2.))),
                        rail,
                    )
                    .corner_radii(px(1.)),
                );
            }
        },
    )
    .w(px(LANE))
    .h(px(LOG_ROW))
    .flex_none()
}

pub(super) fn lane(rail: Hsla, dot: Hsla, up: bool, down: bool) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let x = bounds.origin.x + px(LANE / 2.);
            let at = |y: f32| gpui::point(x, bounds.origin.y + px(y * LOG_ROW));
            for (on, from, to) in [(up, 0., 0.5), (down, 0.5, 1.)] {
                if !on {
                    continue;
                }
                let mut path = gpui::PathBuilder::stroke(px(1.5));
                path.move_to(at(from));
                path.line_to(at(to));
                if let Ok(path) = path.build() {
                    window.paint_path(path, rail);
                }
            }
            window.paint_quad(
                gpui::fill(gpui::Bounds::centered_at(at(0.5), gpui::size(px(DOT), px(DOT))), dot)
                    .corner_radii(px(DOT / 2.)),
            );
        },
    )
    .w(px(LANE))
    .h(px(LOG_ROW))
    .flex_none()
}

// grid: the log's lane, its dot with room either side.
pub(super) const LANE: f32 = 14.;

#[cfg(test)]
mod fold_tests {
    use super::fold;

    #[test]
    fn a_short_run_is_shown_whole() {
        assert_eq!(fold((0..7).collect::<Vec<_>>(), 3, 2), ((0..7).collect(), 0, vec![]));
    }

    #[test]
    fn a_long_run_keeps_its_ends_and_counts_the_rest() {
        let (head, hidden, tail) = fold((0..20).collect::<Vec<_>>(), 3, 2);
        assert_eq!((head, hidden, tail), (vec![0, 1, 2], 15, vec![18, 19]));
    }

    #[test]
    fn nothing_is_lost_or_shown_twice() {
        for n in 0..40 {
            for (h, t) in [(0, 2), (3, 2), (1, 1)] {
                let (head, hidden, tail) = fold((0..n).collect::<Vec<_>>(), h, t);
                assert_eq!(head.len() + hidden + tail.len(), n);
                assert!(hidden == 0 || hidden > 2, "folding one or two lines saves nothing");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Read, Repo, load::Rows};
    use crate::session::Session;
    use gpui::{TestAppContext, VisualTestContext};
    use murdock_core::forge::{ErrorKind, PullRequest, fake::FakeForge};
    use murdock_core::stack::of_pull_request;

    fn row(id: u64, branch: &str, onto: &str, base: bool) -> BranchInfo {
        let pr: PullRequest = serde_json::from_value(serde_json::json!({
            "id": id, "title": format!("Number {id}"), "description": "", "state": "Open",
            "author": "Ada", "author_is_me": true, "source_branch": branch,
            "source_commit": null, "from_fork": false, "partial": false, "destination_branch": onto, "draft": false, "comment_count": 0,
            "approvals": 0, "reviewer_is_me": false, "reviewers": [],
            "created_on": "", "updated_on": "2026-12-18T10:00:00Z", "url": null,
        }))
        .unwrap();
        BranchInfo { base, stacked: onto != "main", ..of_pull_request(&pr, "main") }
    }

    /// What the host and git say after the sheet opened moves none of its buttons, also where one says something else.
    #[gpui::test]
    fn what_is_read_moves_no_button(cx: &mut TestAppContext) {
        let (main, cx, ..) = crate::app::ops::asked_merge_wiring::window(cx);
        main.update(cx, |m, cx| {
            m.settings = None;
            m.open_stack_setup(0, None, cx);
        });
        let mut later = crate::app::keyboard::tests::Still::of(&["button stack-setup-later"]);
        let mut shown = |cx: &mut VisualTestContext, change: fn(&mut StackSetup), says: &str| {
            main.update(cx, |m, cx| {
                change(m.running.stack_setup.as_mut().unwrap());
                crate::frames::notify(cx);
            });
            (0..12).for_each(|_| crate::app::keyboard::tests::later(cx, 30));
            later.holds(cx, says);
        };
        shown(cx, |s| (s.history, s.refreshing) = (None, true), "as it opens");
        shown(
            cx,
            |s| (s.history, s.refreshing) = (Some(Err("no answer. ".repeat(40))), false),
            "with no history",
        );
        shown(cx, |s| s.warning = Some("They go to another base. ".repeat(40)), "with a warning");
        let refused: fn(&mut StackSetup) = |s| {
            (s.caps.strategies_read, s.caps.merge_strategies) = (true, Vec::new());
            s.commits = Commits::One;
        };
        shown(cx, refused, "with a rule that refuses");
        assert!(cx.debug_bounds("button stack-setup-again").is_some(), "it says another thing");
    }

    /// A team where `test` has its own pull request to main, and two changes sit on it.
    fn team(test_is_a_base: bool) -> Vec<BranchInfo> {
        vec![row(1, "test", "main", test_is_a_base), row(2, "a", "test", false), row(3, "b", "a", false)]
    }

    fn shown(m: &Main) -> (Vec<&str>, Option<&str>, Option<&str>) {
        let s = m.running.stack_setup.as_ref().expect("the card is open");
        assert!(!s.refreshing, "the card is not left on Updating the stack…");
        (
            s.stack.iter().map(|m| m.branch.as_str()).collect(),
            s.choices.landing.as_deref(),
            s.warning.as_deref(),
        )
    }

    #[test]
    fn the_sheet_says_why_merge_brought_it_up() {
        assert_eq!(
            why_setup(2, &[1]),
            "#2 sits on #1, so they land together, bottom first. That needs stack merges, which are off here. \
             To merge without them, start with #1."
        );
        let three = why_setup(9, &[7, 8]);
        assert!(three.starts_with("#9 sits on 2 other pull requests") && three.ends_with("start with #7."));
    }

    /// The team's window, its first repository on `test` as a base, and the card open on `b`.
    fn card_up(cx: &mut TestAppContext) -> (gpui::Entity<Main>, &mut VisualTestContext, tempfile::TempDir) {
        cx.update(|cx| {
            crate::field::init(cx);
        });
        let (main, cx): (_, &mut VisualTestContext) = cx.add_window_view(Main::new);
        cx.run_until_parked();
        let dir = tempfile::tempdir().unwrap();
        crate::app::line_written_on::git(dir.path(), &["init", "-q", "-b", "main"], "");
        let git = murdock_core::git::Git::open(dir.path()).unwrap();
        let session = Session::over(git, Arc::new(FakeForge::new(ProviderKind::Bitbucket))).unwrap();
        main.update(cx, |m, cx| {
            m.repos.push(Repo {
                read: Read::held(crate::app::Load::Ready(team(true))),
                ..Repo::of(Arc::new(session))
            });
            m.settings = None;
            m.onboarding = None;
            m.home.top = vec![0];
            m.rebuild_list();
            m.open_stack_setup(0, Some("b".into()), cx);
        });
        cx.run_until_parked();
        (main, cx, dir)
    }

    /// "Add base…" opens a field in the card, and it keeps what is typed, frame after frame.
    #[gpui::test]
    fn a_base_can_be_typed_into_the_card(cx: &mut TestAppContext) {
        let (main, cx, _dir) = card_up(cx);
        main.update_in(cx, |m, window, cx| {
            let repo = m.repos[0].session.repo.clone();
            m.edit_bases(Some(repo), window, cx);
        });
        for letter in ["r", "e", "l"] {
            cx.run_until_parked();
            cx.simulate_input(letter);
        }
        let typed = main.read_with(cx, |m, cx| {
            m.running.stack_setup.as_ref().unwrap().editor.as_ref().unwrap().input.read(cx).text(cx)
        });
        assert_eq!(typed, "rel");
    }

    #[gpui::test]
    fn the_card_follows_the_bases_both_ways_whoever_changed_them(cx: &mut TestAppContext) {
        let (main, cx, _dir) = card_up(cx);
        let read = |m: &mut Main, cx: &mut Context<Main>, base: bool| {
            m.settle_reads(vec![(0, None, Rows::of(Ok(team(base))))], cx);
        };
        main.update(cx, |m, cx| {
            assert_eq!(shown(m), (vec!["a", "b"], Some("test"), None));

            // Removed in Settings or from a terminal: the card set nothing aside for it.
            read(m, cx, false);
            assert_eq!(shown(m), (vec!["test", "a", "b"], Some("main"), None));
            read(m, cx, true);
            assert_eq!(shown(m), (vec!["a", "b"], Some("test"), None));

            // The card's own edit, and the read after it fails.
            let said = murdock_core::notice::Said { title: "Removed from bases: test".into(), detail: None };
            let s = m.running.stack_setup.as_mut().unwrap();
            s.refreshing = true;
            s.undo_bases = Some((crate::app::bases::Edit::between(&[], &["test".into()]), said));
            m.settle_reads(
                vec![(0, None, Rows::of(Err(("no route to host".into(), ErrorKind::Network))))],
                cx,
            );
            assert_eq!(shown(m).2, Some("Couldn’t update the stack: no route to host"));
            read(m, cx, false);
            assert_eq!(shown(m), (vec!["test", "a", "b"], Some("main"), None));
            let (_, said) = m.running.stack_setup.as_ref().unwrap().undo_bases.as_ref().unwrap();
            assert_eq!(said.detail.as_deref(), Some("This stack now has 3 pull requests for main."));

            // Opened on the base's own pull request, it stays on it while the base goes and comes back.
            m.open_stack_setup(0, Some("test".into()), cx);
            read(m, cx, true);
            assert_eq!(shown(m), (vec!["test"], Some("main"), None));
            read(m, cx, false);
            assert_eq!(shown(m), (vec!["test", "a", "b"], Some("main"), None));
            read(m, cx, true);
            assert_eq!(shown(m), (vec!["test"], Some("main"), None));

            // Bases written anywhere reach the window by the config: the session has them, and a
            // note about an edit they no longer follow from goes.
            let repo = m.repos[0].session.repo.clone();
            let held = |m: &Main| m.repos[0].session.bases.lock().unwrap().clone();
            let said = murdock_core::notice::Said { title: "Added to bases: test".into(), detail: None };
            let s = m.running.stack_setup.as_mut().unwrap();
            s.undo_bases = Some((crate::app::bases::Edit::between(&["test".into()], &[]), said));
            let mut picked: murdock_core::config::PickedRepo = serde_json::from_value(serde_json::json!({
                "workspace": repo.workspace, "repo": repo.repo, "bases": ["staging"],
            }))
            .unwrap();
            picked.repo = repo.clone();
            m.prefs.repos = vec![picked];
            m.take_bases(cx);
            assert_eq!(held(m), ["staging"]);
            assert_eq!(m.bases_of(&repo), ["staging"]);
            let s = m.running.stack_setup.as_ref().unwrap();
            assert!(s.undo_bases.is_none() && s.refreshing, "the note went, and the card reads again");
            m.prefs.repos.clear();
            m.take_bases(cx);
            assert!(held(m).is_empty(), "taken out of the config, taken out here");
        });
    }
}
