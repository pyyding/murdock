use super::ops::Review;
use super::{Handler, Load, Main, OrGone, list::Row, ops::StackOp, tabs::DetailKey};
use crate::off::Off;
use crate::{
    change::{Change, DiffRow, picked_lines},
    icon::Icon,
    menu::{self, Item, Menu},
    select,
    theme::Theme,
    ui::Tips,
};
use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, ParentElement, Pixels, Point, SharedString, Window,
};
use murdock_core::{
    brand::NAME,
    config::RepoRef,
    forge::{Member, PrState},
    link::{Which, web},
    stack::{
        Action, BranchInfo, BranchState,
        asked::names_of,
        offers::{self, Around, Offer},
    },
};
use std::sync::Arc;

use super::detail::rail::unmerged;

#[derive(Debug, Clone)]
pub enum MenuFor {
    Row(select::Column, usize),
    Change,
    StepFile(usize, usize),
    Build(usize),
    ListRow(usize),
    History(usize),
    Repo(RepoRef),
    Filter,
}

/// An item of the menu a right click or a button raises.
#[derive(Clone)]
pub(super) struct Entry {
    pub(super) label: SharedString,
    pub(super) icon: Option<Icon>,
    pub(super) says: Option<SharedString>,
    pub(super) does: Does,
}

#[derive(Clone)]
pub(super) enum Does {
    Act(MenuAct),
    Run(super::split::Run),
}

impl Entry {
    fn of((label, act): (SharedString, MenuAct)) -> Self {
        Self { label, icon: act.icon(), says: None, does: Does::Act(act) }
    }

    /// Instead of the button it stands for.
    pub(super) fn instead(of: crate::ui::Stand) -> Self {
        let crate::ui::Stand { label, icon, press } = of;
        // A button's press is no part of the window's own update, and a menu's is.
        let run: super::split::Run = std::rc::Rc::new(move |_, window, cx| {
            let press = press.clone();
            window.defer(cx, move |window, cx| press(&ClickEvent::default(), window, cx));
        });
        Self { label, icon, says: None, does: Does::Run(run) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MenuAct {
    RerunBuild(usize),
    BuildToT3(usize),
    CommentToT3(u64),
    EditComment(u64),
    DeleteComment(u64),
    Copy {
        what: SharedString,
        text: String,
    },
    Favourite(RepoRef, bool),
    HideRepo(RepoRef),
    RepoSettings(RepoRef),
    CleanUp(usize),
    Refine(Box<murdock_core::forge::filter::Filter>),
    /// Into the search over the list, which finds people.
    FindPerson,
    View(super::filter::View),
    RemoveFromTop(RepoRef),
    Comment(usize),
    Reply(u64),
    Lines(usize, usize),
    Open {
        path: String,
        line: Option<u32>,
    },
    Reveal(std::path::PathBuf),
    StrikeLines(usize, usize),
    OpenUrl(String),
    CopyImage(std::path::PathBuf),
    SaveImage(std::path::PathBuf),
    Describe(std::path::PathBuf),
    Table(usize, super::tables::TableOp),
    /// Of a row, by what it is of: the list may be read anew while the menu is up.
    RowAct(DetailKey, Action),
    DismissOffer(DetailKey),
    ShowAgain {
        repo: usize,
        branch: String,
    },
    MarkBase(RepoRef, String),
    NewPrOnto {
        repo: usize,
        branch: String,
        onto: String,
    },
    PrOnto {
        repo: usize,
        branch: String,
        onto: String,
    },
    StackOn {
        repo: usize,
        branch: String,
        parent: String,
    },
    SwitchTarget {
        repo: usize,
        branch: String,
    },
    Fold {
        repo: usize,
        pr: u64,
    },
    Untrack {
        repo: usize,
        branch: String,
        above: Vec<String>,
    },
    DeleteBranch {
        repo: usize,
        branch: String,
        merged: bool,
    },
    Rename {
        repo: usize,
        branch: String,
    },
    Land {
        repo: usize,
        branch: String,
    },
    Submit {
        repo: usize,
        branch: String,
    },
    PushDraft {
        repo: usize,
        branch: String,
    },
    Restack {
        repo: usize,
        branch: String,
    },
    PushOver {
        repo: usize,
        branch: String,
    },
    Sync {
        repo: usize,
        branch: String,
    },
    Blame {
        path: String,
        line: u32,
        old_side: bool,
    },
    Draft {
        repo: usize,
        id: u64,
        draft: bool,
    },
    MergePreview,
    Decline {
        repo: usize,
        id: u64,
    },
    Review {
        repo: usize,
        id: u64,
        review: super::ops::Review,
    },
    WriteReview(murdock_core::forge::Verdict),
    Hop {
        repo: usize,
        top: String,
    },
    OpenCheckout {
        repo: usize,
        branch: String,
    },
    MoveTask {
        repo: usize,
        key: String,
        to: murdock_core::tracker::Transition,
    },
    MergeMoveTasks(Option<String>),
}

impl MenuAct {
    pub(super) fn icon(&self) -> Option<Icon> {
        Some(match self {
            MenuAct::Copy { .. } => Icon::Copy,
            MenuAct::OpenUrl(_) => Icon::External,
            MenuAct::RerunBuild(_) => Icon::Refresh,
            MenuAct::BuildToT3(_) | MenuAct::CommentToT3(_) => Icon::T3,
            MenuAct::CopyImage(_) => Icon::Copy,
            MenuAct::EditComment(_) => Icon::Edit,
            MenuAct::DeleteComment(_) => Icon::Delete,
            MenuAct::Describe(_) => Icon::Plus,
            MenuAct::Table(_, op) => match op {
                super::tables::TableOp::DeleteRow(_) | super::tables::TableOp::DeleteColumn(_) => {
                    Icon::Delete
                }
                _ => Icon::Plus,
            },
            MenuAct::SaveImage(_) => Icon::Push,
            MenuAct::Open { .. } | MenuAct::OpenCheckout { .. } => Icon::Edit,
            MenuAct::Reveal(_) => Icon::Folder,
            MenuAct::Comment(_) | MenuAct::Reply(_) | MenuAct::Lines(..) | MenuAct::WriteReview(_) => {
                Icon::Comment
            }
            MenuAct::NewPrOnto { .. } => Icon::PrLocal,
            MenuAct::PrOnto { .. } => Icon::PrOpen,
            MenuAct::StackOn { .. } | MenuAct::SwitchTarget { .. } | MenuAct::Hop { .. } => Icon::Branch,
            MenuAct::PushDraft { .. } | MenuAct::Draft { draft: true, .. } => Icon::PrDraft,
            MenuAct::Draft { draft: false, .. } => Icon::PrOpen,
            MenuAct::Restack { .. } | MenuAct::Sync { .. } => Icon::Refresh,
            MenuAct::PushOver { .. } => Icon::Push,
            MenuAct::Fold { .. } | MenuAct::MergePreview => Icon::Merge,
            MenuAct::Decline { .. } => Icon::PrDeclined,
            MenuAct::Review { .. } => Icon::Check,
            MenuAct::Untrack { .. } | MenuAct::DeleteBranch { .. } | MenuAct::RemoveFromTop(_) => {
                Icon::Delete
            }
            MenuAct::Land { .. } => Icon::Merge,
            MenuAct::Rename { .. } => Icon::Edit,
            MenuAct::Submit { .. } => Icon::Push,
            MenuAct::RepoSettings(_) => Icon::Settings,
            MenuAct::Refine(_) | MenuAct::FindPerson => Icon::Search,
            MenuAct::View(super::filter::View::Branches) => Icon::Branch,
            MenuAct::View(super::filter::View::Tags) => Icon::Tag,
            MenuAct::View(_) => Icon::PrOpen,
            MenuAct::RowAct(_, action) => action_icon(*action),
            MenuAct::DismissOffer(_) | MenuAct::HideRepo(_) => Icon::Close,
            MenuAct::ShowAgain { .. } => Icon::Plus,
            MenuAct::MarkBase(..) => Icon::Branch,
            MenuAct::Favourite(..) => Icon::Check,
            MenuAct::CleanUp(_) => Icon::Delete,
            MenuAct::StrikeLines(..) => Icon::Delete,
            MenuAct::MoveTask { .. } | MenuAct::MergeMoveTasks(_) => Icon::Push,
            MenuAct::Blame { .. } => Icon::Info,
        })
    }
}

/// The icon its button on the page has.
fn action_icon(action: Action) -> Icon {
    match action {
        Action::Update | Action::Sync => Icon::Refresh,
        Action::Push | Action::Submit => Icon::Push,
        Action::Pull => Icon::Pull,
        Action::Merge | Action::Land => Icon::Merge,
        Action::NewPr => Icon::PrLocal,
        Action::Review => Icon::Comment,
        Action::Resolve => Icon::Edit,
        Action::Retrack | Action::PutOn => Icon::Branch,
        Action::Delete => Icon::Delete,
    }
}

pub(super) fn new_pr_items(
    repo: usize,
    branch: &str,
    onto: &[String],
    on_host: bool,
) -> Vec<(SharedString, MenuAct)> {
    onto.iter()
        .map(|d| {
            let (branch, onto) = (branch.to_string(), d.clone());
            match on_host {
                true => (format!("PR onto {d}").into(), MenuAct::PrOnto { repo, branch, onto }),
                false => (format!("Local PR onto {d}").into(), MenuAct::NewPrOnto { repo, branch, onto }),
            }
        })
        .collect()
}

fn offered(repo: usize, info: &BranchInfo, offer: Offer) -> Vec<(SharedString, MenuAct)> {
    let branch = info.branch.clone();
    let one = |label: String, act: MenuAct| vec![(label.into(), act)];
    match offer {
        Offer::Untrack { above } => {
            let label = match above.len() {
                0 => "Untrack".to_string(),
                n => format!("Untrack {branch} and {n} above it"),
            };
            one(label, MenuAct::Untrack { repo, branch, above })
        }
        Offer::NewPr { on_host } => new_pr_items(repo, &branch, &info.destinations, on_host),
        Offer::Submit => one("Push & create PR".into(), MenuAct::Submit { repo, branch }),
        Offer::SubmitDraft => one("Push as draft".into(), MenuAct::PushDraft { repo, branch }),
        Offer::Restack => one("Restack".into(), MenuAct::Restack { repo, branch }),
        Offer::PushOver => one("Force push".into(), MenuAct::PushOver { repo, branch }),
        Offer::Sync { label } => one(label, MenuAct::Sync { repo, branch }),
        Offer::Retarget => one("Switch target…".into(), MenuAct::SwitchTarget { repo, branch }),
        Offer::Fold { parent, pr: under } => {
            let Some(pr) = info.pr.as_ref().map(|p| p.id) else { return Vec::new() };
            one(murdock_core::stack::offers::fold_label(&parent, under), MenuAct::Fold { repo, pr })
        }
        Offer::Land { trunk } => one(murdock_core::stack::land_label(&trunk), MenuAct::Land { repo, branch }),
        Offer::Delete { merged } => {
            one("Delete branch".into(), MenuAct::DeleteBranch { repo, branch, merged })
        }
    }
}

fn draft_item(repo: usize, id: u64, draft: bool, asks: &[Member]) -> (SharedString, MenuAct) {
    let label = match draft {
        true if asks.is_empty() => "Mark ready for review".into(),
        true => format!("Mark ready and ask {}", names_of(asks)),
        false => "Convert to draft".into(),
    };
    (label.into(), MenuAct::Draft { repo, id, draft: !draft })
}

pub(super) fn t3_label(title: &str) -> String {
    let title: String = if title.chars().count() > 48 {
        format!("{}…", title.chars().take(47).collect::<String>().trim_end())
    } else {
        title.to_string()
    };
    format!("Open in T3 Code · {title}")
}

pub(super) fn copy_item(
    items: &mut Vec<(SharedString, MenuAct)>,
    label: impl Into<SharedString>,
    what: impl Into<SharedString>,
    text: String,
) {
    if !text.trim().is_empty() {
        items.push((label.into(), MenuAct::Copy { what: what.into(), text }));
    }
}

pub(super) fn copy_items(
    items: &mut Vec<(SharedString, MenuAct)>,
    branch: Option<&str>,
    title: Option<&str>,
    url: Option<String>,
    ours: Option<String>,
) {
    if let Some(url) = &url {
        items.push(("Open in the browser".into(), MenuAct::OpenUrl(url.clone())));
    }
    if let Some(branch) = branch {
        copy_item(items, "Copy the branch", "the branch", branch.to_string());
    }
    if let Some(title) = title {
        copy_item(items, "Copy the title", "the title", title.to_string());
    }
    match (url, ours) {
        (Some(url), ours) => {
            copy_item(items, "Copy the link", "the link", url);
            if let Some(ours) = ours {
                copy_item(items, format!("Copy the {NAME} link"), "the link", ours);
            }
        }
        (None, Some(ours)) => copy_item(items, "Copy the link", "the link", ours),
        (None, None) => {}
    }
}

pub(super) fn file_items(path: &str) -> Vec<(SharedString, MenuAct)> {
    let mut items = Vec::new();
    copy_item(&mut items, "Copy the name", "the name", file_name(path).to_string());
    copy_item(&mut items, "Copy the path", "the path", path.to_string());
    open_item(&mut items, path, None);
    items
}

pub(super) fn open_item(items: &mut Vec<(SharedString, MenuAct)>, path: &str, line: Option<u32>) {
    if path.is_empty() {
        return;
    }
    let label = format!("Open in {}", crate::editor::picked().name);
    items.push((label.into(), MenuAct::Open { path: path.to_string(), line }));
}

pub(super) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub(super) fn hunk_start(c: &Change, row: usize) -> Option<u32> {
    match c.rows.get(row + 1) {
        Some(DiffRow::Line { old_no, new_no, .. }) => new_no.or(*old_no),
        _ => None,
    }
}

pub(crate) fn comment_body(c: &Change, id: u64) -> String {
    let Some(s) = c.source.as_ref() else { return String::new() };
    if s.removing.contains(&id) {
        return crate::change::REMOVED.into();
    }
    match s.comments.iter().find(|x| x.id == id) {
        Some(x) if x.pending => murdock_core::forge::with_names(x.body.trim(), &s.people),
        Some(x) => x.body.trim().to_string(),
        None => String::new(),
    }
}

pub(super) fn quoted(c: &Change, id: u64, whole: bool) -> String {
    let (Some(pr), Some(s)) = (c.pr.as_ref(), c.source.as_ref()) else { return String::new() };
    let thread = c.thread_of(id);
    let on = thread.first().and_then(|x| x.inline.as_ref());
    let page = murdock_core::review::quote::Page { pr, diff: &s.diff, ahead: s.ahead.as_deref() };
    let said = thread.iter().filter(|x| whole || x.id == id).map(|x| (*x, comment_body(c, x.id)));
    murdock_core::review::quote::markdown(page, on, said)
}

impl Main {
    /// The app's own link to a pull request, or to a local one by its branch, as chats open it.
    pub(super) fn link_to(&self, repo: usize, pr: Option<u64>, branch: Option<&str>) -> Option<String> {
        let session = &self.repos.get(repo)?.session;
        let trunk = self.repos.trunk_of(repo);
        let here = || {
            branch
                .filter(|b| session.has_local(b) && trunk.as_deref() != Some(b))
                .map(|b| Which::Branch(b.into()))
        };
        Some(web(&session.place.url(&pr.map(Which::Number).or_else(here)?)))
    }

    pub(super) fn change_actions(&self, repo: usize, info: &BranchInfo) -> Vec<(SharedString, MenuAct)> {
        let mut items = Vec::new();
        let local_only = self.repos.local_only(repo);
        let git = self.repos.get(repo).is_some_and(|r| r.session.git.is_some());
        let branch = || info.branch.clone();
        let rows = self.home.branches(repo).unwrap_or_default();
        let around = Around { git, local_only, trunk: self.repos.trunk_of(repo), how: self.sync_how(repo) };
        let (untrack, rest): (Vec<_>, Vec<_>) = offers::offers(&rows, info, &around)
            .into_iter()
            .partition(|o| matches!(o, Offer::Untrack { .. }));
        items.extend(untrack.into_iter().flat_map(|o| offered(repo, info, o)));
        for thread in self.t3_threads(repo, &info.branch) {
            items.push((t3_label(&thread.title).into(), MenuAct::OpenUrl(thread.link.clone())));
        }
        let folds = matches!(info.state, BranchState::Open { .. }) && info.stacked;
        items.extend(rest.into_iter().flat_map(|o| offered(repo, info, o)));
        for top in self.hop_tops(repo, info) {
            items.push((format!("Check out {top}").into(), MenuAct::Hop { repo, top }));
        }
        items.extend(self.clean_up_item(repo));
        // One that merges takes no other write.
        let open = info.pr.as_ref().filter(|p| p.state == PrState::Open && !self.merging(repo, p.id));
        if let Some(pr) = open {
            if pr.author_is_me && !local_only {
                items.push(draft_item(repo, pr.id, pr.draft, &self.still_to_ask(repo, pr.id)));
            }
            let on_page = matches!(self.reading.detail(), Some(Load::Ready(c))
                if self.reading.detail_repo() == Some(repo) && c.pr.as_ref().is_some_and(|p| p.id == pr.id));
            // Not where the button beside the menu is held (`bits_request`).
            let held = pr.draft
                || pr.author_is_me && unmerged(&info.state, (&info.branch, &pr.destination_branch)).is_some();
            if on_page && (!pr.author_is_me || !folds) && !held {
                items.push((format!("Merge into {}…", pr.destination_branch).into(), MenuAct::MergePreview));
            }
            items.push(("Decline…".into(), MenuAct::Decline { repo, id: pr.id }));
        }
        if git {
            let label = format!("Open in {}", crate::editor::picked().name);
            items.push((label.into(), MenuAct::OpenCheckout { repo, branch: branch() }));
        }
        if local_only && let Some(r) = self.repos.get(repo) {
            items.push(("Repository settings".into(), MenuAct::RepoSettings(r.session.repo.clone())));
        }
        let pr = info.pr.as_ref();
        copy_items(
            &mut items,
            Some(&info.branch),
            pr.map(|p| p.title.as_str()),
            pr.and_then(|p| p.url.clone()),
            self.link_to(repo, pr.map(|p| p.id), Some(&info.branch)),
        );
        items
    }

    pub(super) fn open_checkout(&mut self, repo: usize, branch: &str, cx: &mut Context<Self>) {
        let editor = crate::editor::picked().name;
        let Some(session) = self.repos.session(repo) else { return };
        let held = session.checkout_of(branch);
        let elsewhere = held.is_none();
        let Some(root) = held.or_else(|| session.git().ok().map(|g| g.root().to_path_buf())) else {
            self.answer(format!("cannot open {branch}: {} has no checkout", session.repo.full_name()));
            crate::frames::notify(cx);
            return;
        };
        tracing::info!(target: "murdock::ui", "open {} in {editor}", root.display());
        match crate::editor::open_folder(&root) {
            Ok(()) if elsewhere => self.answer(format!(
                "opened {} in {editor} — {branch} is not checked out, so this is the clone",
                root.display()
            )),
            Ok(()) => self.answer(format!("opened {branch} in {editor}")),
            Err(e) => self.fail(format!("{editor} could not open {}: {e:#}", root.display())),
        }
        crate::frames::notify(cx);
    }

    pub(super) fn line_items(&self, a: usize, b: usize) -> Vec<(SharedString, MenuAct)> {
        let mut items = Vec::new();
        let Some(Load::Ready(c)) = self.reading.detail() else { return items };
        let Some((at, code, n)) = picked_lines(c, a, b) else { return items };
        let what = match n {
            1 => "the line".to_string(),
            n => format!("{n} lines"),
        };
        if c.pr.is_some() {
            items.push(("Comment".into(), MenuAct::Lines(a, b)));
        }
        copy_item(&mut items, "Copy", what, format!("{at}\n{code}"));
        copy_item(&mut items, "Copy location", "the location", at);
        if let Some(file) = c.file_at(a) {
            let no = match c.rows.get(a) {
                Some(DiffRow::Line { old_no, new_no, .. }) => new_no.or(*old_no),
                _ => None,
            };
            open_item(&mut items, &file.path, no);
        }
        let added: Vec<_> = (a..=b).filter_map(|ix| c.line_at(ix)).collect();
        if self.code.strikes.is_some() && !added.is_empty() {
            let back = added.iter().all(|line| self.reading.detail_view.struck.contains(line));
            let label = if back { "Put back" } else { "Strike out" };
            items.push((label.into(), MenuAct::StrikeLines(a, b)));
        }
        items
    }

    pub(super) fn on_context(&self, cx: &mut Context<Self>) -> Handler<(MenuFor, Point<Pixels>)> {
        Arc::new(cx.listener(|this, (what, at): &(MenuFor, Point<Pixels>), window, cx| {
            let items = this.menu_items(what.clone());
            this.raise_menu(*at, items, window, cx);
            if let MenuFor::ListRow(row) = what {
                let of = this.home.branch_at(*row);
                this.home.menu_of = of.map(|(repo, info)| super::tabs::DetailKey::of_info(repo, &info));
            }
        }))
    }

    pub(super) fn raise_menu(
        &mut self,
        at: impl Into<crate::popup::Place>,
        items: Vec<(SharedString, MenuAct)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.raise_entries(at.into(), items.into_iter().map(Entry::of).collect(), window, cx);
    }

    /// The page's menu with, first, what its strip has no room for.
    pub(super) fn strip_menu(&self) -> Vec<Entry> {
        let mut all = self.nav.strip_gone.borrow().clone();
        let more = self.menu_items(MenuFor::Change).into_iter().map(Entry::of);
        let new: Vec<Entry> = more.filter(|e| all.iter().all(|had| had.label != e.label)).collect();
        all.extend(new);
        all
    }

    pub(super) fn raise_entries(
        &mut self,
        at: crate::popup::Place,
        mut entries: Vec<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asked = select::asked();
        let mut copy = Vec::new();
        selection_item(&mut copy, asked.and_then(|column| self.selected_text(column)));
        if !copy.is_empty() {
            entries.retain(|e| e.label != "Copy");
            entries.splice(0..0, copy.into_iter().map(Entry::of));
        }
        self.menu.shut(cx);
        if asked != Some(super::related::COLUMN) {
            self.related.shut(cx);
        }
        self.home.menu_of = None;
        crate::frames::notify(cx);
        if entries.is_empty() {
            return;
        }
        murdock_kit::text::answered();
        let me = cx.entity();
        let picks = move |ix, window: &mut Window, cx: &mut App| {
            me.update(cx, |this, cx| this.pick_menu(ix, window, cx))
        };
        let menu = Menu::open(at, window, cx, picks);
        menu.lists(entries.iter().map(|e| Item::new(e.label.clone())).collect());
        self.menu.open(menu, entries, cx);
    }

    pub(super) fn pick_menu(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let does = self.menu.get().and_then(|entries| entries.get(ix)).map(|e| e.does.clone());
        let (Some(does), Some(menu)) = (does, self.menu.menu()) else { return };
        crate::popup::press_again(&menu.place());
        self.menu.shut(cx);
        match does {
            Does::Act(act) => {
                self.code.lines = None;
                self.run_menu(act, window, cx)
            }
            Does::Run(run) => run(self, window, cx),
        }
        crate::frames::notify(cx);
    }

    pub(super) fn render_menu(&self, t: &Theme, cx: &App) -> Option<AnyElement> {
        let (menu, entries) = self.menu.drawn(cx)?;
        let marked = entries.iter().any(|e| e.icon.is_some());
        let rows = entries.iter().enumerate().map(|(ix, e)| {
            let mark = marked.then(|| match e.icon {
                Some(icon) => menu::mark(t, icon),
                None => menu::no_mark(),
            });
            let row = menu::row(t, ("menu", ix), mark, e.label.clone(), menu.lit() == Some(ix));
            let row = match &e.says {
                Some(says) => row.tip(says.clone()),
                None => row,
            };
            menu.item(ix, row)
        });
        Some(menu::hung(t, menu, menu::body(t).child(menu::rows(menu).children(rows))))
    }

    pub(super) fn menu_items(&self, what: MenuFor) -> Vec<(SharedString, MenuAct)> {
        let mut items = Vec::new();
        if let MenuFor::Repo(repo) = what {
            let starred = self.home.is_favourite(&repo);
            let label = if starred { "Unstar repository" } else { "Star repository" };
            let in_top = self
                .repos
                .iter()
                .position(|r| r.session.repo.same(&repo))
                .is_some_and(|ix| self.home.in_top(ix));
            if in_top && !starred {
                items.push(("Remove from top".into(), MenuAct::RemoveFromTop(repo.clone())));
            }
            items.push((label.into(), MenuAct::Favourite(repo.clone(), !starred)));
            if let Some(ix) = self.repos.iter().position(|r| r.session.repo.same(&repo)) {
                items.extend(self.clean_up_item(ix));
            }
            if self.prefs.picked(&repo).is_some() {
                items.push(("Repository settings".into(), MenuAct::RepoSettings(repo.clone())));
                items.push(("Hide repository".into(), MenuAct::HideRepo(repo.clone())));
            }
            return items;
        }
        if let MenuFor::Filter = what {
            return self.home.filter_items();
        }
        if let MenuFor::History(ix) = what {
            if let Some(entry) = self.history.activity.iter().rev().nth(ix) {
                copy_item(&mut items, "Copy the item", "the item", format!("{}  {}", entry.when, entry.text));
                if let Some(prompt) = &entry.prompt {
                    copy_item(&mut items, "Copy prompt", "the error prompt", prompt.text().to_string());
                }
            }
            return items;
        }
        if let MenuFor::ListRow(row) = what {
            let Some((repo, info)) = self.home.branch_at(row) else { return items };
            let key = DetailKey::of_info(repo, &info);
            let from_host = self.home.list_filter.host_view()
                && !matches!(info.state, BranchState::Open { .. } | BranchState::Theirs { .. });
            if from_host && let Some(item) = self.repos.host_row_delete(repo, &info) {
                items.push(item);
            }
            if info.offer && !self.home.list_filter.branches_view() {
                if let Some(trunk) = self.repos.trunk_of(repo)
                    && info.worktree.is_none()
                    && info.lands_on.is_none()
                    && info.can_land(&trunk)
                {
                    let act = MenuAct::Land { repo, branch: info.branch.clone() };
                    items.push((murdock_core::stack::land_label(&trunk).into(), act));
                }
                let not_this = match info.worktree {
                    Some(_) => "Keep the worktree",
                    None => super::list::HIDE,
                };
                items.push((not_this.into(), MenuAct::DismissOffer(key.clone())));
            }
            if info.facts.dismissed && matches!(info.state, BranchState::Branch { .. }) {
                let act = MenuAct::ShowAgain { repo, branch: info.branch.clone() };
                items.push(("Show in In flight again".into(), act));
            }
            if !from_host && let Some(action) = info.action() {
                match action {
                    Action::Submit | Action::Push | Action::Pull if self.repos.local_only(repo) => {}
                    Action::Delete => {}
                    Action::Land => {
                        let label = info
                            .action_label(self.sync_how(repo))
                            .unwrap_or_else(|| action.label().to_string());
                        items.push((label.into(), MenuAct::RowAct(key.clone(), action)));
                    }
                    Action::NewPr => {
                        let on_host = super::offer::opens_on_host(&info, self.repos.local_only(repo));
                        items.extend(new_pr_items(repo, &info.branch, &info.destinations, on_host));
                    }
                    Action::Submit if self.home.wait_below(repo, &info.branch).is_some() => {}
                    Action::Submit | Action::Push => {
                        let also = self.push_also_updates(repo, &info.branch);
                        let action_label = info
                            .action_label(self.sync_how(repo))
                            .unwrap_or_else(|| action.label().to_string());
                        let label = if also.is_empty() {
                            action_label
                        } else {
                            format!("{} · also updates {}", action_label, also.join(", "))
                        };
                        items.push((label.into(), MenuAct::RowAct(key.clone(), action)));
                    }
                    _ => {
                        let label = info
                            .action_label(self.sync_how(repo))
                            .unwrap_or_else(|| action.label().to_string());
                        items.push((label.into(), MenuAct::RowAct(key.clone(), action)))
                    }
                }
            }
            let restacks = items.iter().any(|(_, a)| matches!(a, MenuAct::RowAct(_, Action::Update)));
            let mut more = self.change_actions(repo, &info);
            more.retain(|(_, a)| !(restacks && matches!(a, MenuAct::Restack { .. })));
            // The row's own button says it already.
            let syncs = items.iter().any(|(_, a)| matches!(a, MenuAct::RowAct(_, Action::Sync)));
            more.retain(|(_, a)| !(syncs && matches!(a, MenuAct::Sync { .. })));
            items.extend(more);
            let one_change = matches!(self.home.shown(), Load::Ready(rows) if matches!(rows.get(row), Some(Row::Branch { .. })));
            // The name is typed where it is shown, on a branch's own row, so neither a stack's row
            // nor the page's menu has it.
            if !from_host && one_change {
                items.extend(self.rename_item(repo, &info));
            }
            items.extend(self.base_items(row));
            if let Some(at) = items
                .iter()
                .position(|(_, a)| matches!(a, MenuAct::Untrack { .. } | MenuAct::DismissOffer(_)))
            {
                items[..=at].rotate_right(1);
            }
            return items;
        }
        let Some(Load::Ready(c)) = self.reading.detail() else { return items };
        match what {
            MenuFor::Row(column, row) => {
                let line = match c.rows.get(row) {
                    Some(DiffRow::Line { text, .. }) => Some(text.whole().as_str()),
                    _ => None,
                };
                if let Some((what, text)) = super::code::copy_of(self.selected_text(column), line) {
                    items.push(("Copy".into(), MenuAct::Copy { what: what.into(), text }));
                }
                let path = c.file_at(row).map(|f| f.path.to_string());
                match c.rows.get(row) {
                    Some(DiffRow::Line { old_no, new_no, .. }) => {
                        if let (Some(path), Some(no)) = (&path, new_no.or(*old_no)) {
                            let at = format!("{path}:{no}");
                            copy_item(&mut items, "Copy the location", "the location", at);
                            if let Some(url) = self.host_line_url(c, path, no) {
                                copy_item(&mut items, "Copy the link", "the link", url);
                            }
                            if self.detail_session().is_some_and(|s| s.git.is_some()) {
                                let act = MenuAct::Blame {
                                    path: path.clone(),
                                    line: no,
                                    old_side: new_no.is_none(),
                                };
                                items.push(("Who wrote this line".into(), act));
                            }
                        }
                        if let Some(id) = c.hunk_of(row) {
                            copy_item(&mut items, "Copy the hunk id", "the hunk id", id.to_string());
                        }
                        if let Some(path) = &path {
                            open_item(&mut items, path, new_no.or(*old_no));
                        }
                        if c.pr.is_some() {
                            items.push(("Comment on this line".into(), MenuAct::Comment(row)));
                        }
                    }
                    Some(DiffRow::Hunk { id, .. }) => {
                        copy_item(&mut items, "Copy the hunk id", "the hunk id", id.to_string());
                        if let Some(path) = path {
                            copy_item(&mut items, "Copy the path", "the path", path.clone());
                            open_item(&mut items, &path, hunk_start(c, row));
                        }
                    }
                    Some(
                        DiffRow::Comment { .. }
                        | DiffRow::CommentLine { .. }
                        | DiffRow::CommentFoot { .. }
                        | DiffRow::Resolved { .. },
                    ) => {
                        let head = match c.rows.get(row) {
                            Some(DiffRow::CommentFoot { head, .. }) => Some(*head),
                            Some(DiffRow::Resolved { .. }) => Some(row),
                            _ => (0..=row)
                                .rev()
                                .find(|r| matches!(c.rows.get(*r), Some(DiffRow::Comment { .. }))),
                        };
                        let Some((head, id)) = head.and_then(|r| Some((r, c.comment_at(r)?))) else {
                            return items;
                        };
                        if let Some(&DiffRow::Comment { mine: true, kept, removing: false, .. }) =
                            c.rows.get(head)
                        {
                            items.push(("Edit".into(), MenuAct::EditComment(id)));
                            if !kept {
                                items.push(("Delete".into(), MenuAct::DeleteComment(id)));
                            }
                        }
                        copy_item(&mut items, "Copy the comment", "the comment", quoted(c, id, false));
                        if c.thread_of(id).len() > 1 {
                            copy_item(&mut items, "Copy the thread", "the thread", quoted(c, id, true));
                        }
                        if c.pr.is_some() {
                            items.push(("Reply".into(), MenuAct::Reply(id)));
                        }
                        if self.front_thread().is_some() {
                            items.push(("Send to the T3 thread".into(), MenuAct::CommentToT3(id)));
                        }
                    }
                    _ => {}
                }
            }
            MenuFor::StepFile(step, file) => {
                let Some(f) = self.reading.detail_view.section(step, c).and_then(|s| s.files.get(file))
                else {
                    return items;
                };
                items.extend(file_items(&f.path));
                if let Some(url) = self.host_line_url(c, &f.path, 0) {
                    copy_item(&mut items, "Copy the link", "the link", url);
                }
                if let Some(path) = self.local_file(&f.path) {
                    let label =
                        if cfg!(target_os = "macos") { "Reveal in Finder" } else { "Open containing folder" };
                    items.push((label.into(), MenuAct::Reveal(path)));
                }
            }
            MenuFor::Change => {
                selection_item(&mut items, self.selected_text(select::column::PAGE));
                let own = c.pr.as_ref().is_some_and(|p| p.author_is_me);
                let mut verdicts = self.verdict_items(c);
                if !own {
                    items.append(&mut verdicts);
                }
                let repo = self.reading.detail_repo().unwrap_or(0);
                match self.row_of_page(repo, c) {
                    Some(info) => items.extend(self.change_actions(repo, &info)),
                    None => {
                        let pr = c.pr.as_ref();
                        let open = pr.filter(|p| p.state == PrState::Open && !self.merging(repo, p.id));
                        if let Some(pr) = open {
                            if pr.author_is_me {
                                items.push(draft_item(
                                    repo,
                                    pr.id,
                                    pr.draft,
                                    &self.still_to_ask(repo, pr.id),
                                ));
                            }
                            items.push(("Decline…".into(), MenuAct::Decline { repo, id: pr.id }));
                        }
                        let url = pr.and_then(|p| p.url.clone());
                        let ours = self.link_to(repo, pr.map(|p| p.id), c.branch());
                        copy_items(&mut items, c.branch(), Some(&c.title()), url, ours);
                    }
                }
                let caps = self.detail_session().map(|s| s.forge.capabilities()).unwrap_or_default();
                if let Some(pr) = c.pr.as_ref().filter(|p| p.state == PrState::Open && p.author_is_me)
                    && caps.authors_approve
                {
                    let review = if pr.approved_by_me() { Review::Unapprove } else { Review::Approve };
                    let label = if pr.approved_by_me() { "Withdraw my approval" } else { "Approve" };
                    verdicts.insert(0, (label.into(), MenuAct::Review { repo, id: pr.id, review }));
                }
                // The last thing somebody comes for on their own, and still with what is done to it, not among the copies.
                let decline = items.iter().position(|(_, act)| matches!(act, MenuAct::Decline { .. }));
                let at = decline.unwrap_or(items.len());
                items.splice(at..at, verdicts);
                let body = c.description.trim().to_string();
                copy_item(&mut items, "Copy the description", "the description", body);
            }
            MenuFor::Build(ix) => {
                let Some(b) = c.builds.get(ix) else { return items };
                if matches!(
                    b.state,
                    murdock_core::forge::BuildState::Failed | murdock_core::forge::BuildState::Stopped
                ) && self.detail_session().is_some_and(|s| s.forge.can_rerun(b))
                {
                    items.push(("Run again".into(), MenuAct::RerunBuild(ix)));
                }
                if b.state == murdock_core::forge::BuildState::Failed && self.front_thread().is_some() {
                    items.push(("Fix in T3".into(), MenuAct::BuildToT3(ix)));
                }
                if let Some(url) = &b.url {
                    items.push(("Open in the browser".into(), MenuAct::OpenUrl(url.clone())));
                    copy_item(&mut items, "Copy the link", "the link", url.clone());
                }
                copy_item(&mut items, "Copy the name", "the name", b.name.clone());
            }
            MenuFor::History(_) | MenuFor::ListRow(_) | MenuFor::Filter | MenuFor::Repo(_) => {}
        }
        items
    }

    pub(super) fn run_menu(&mut self, act: MenuAct, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            MenuAct::RerunBuild(ix) => self.rerun_build(ix, cx),
            MenuAct::Refine(f) => self.set_refine(*f, cx),
            MenuAct::View(view) => self.set_view(view, cx),
            MenuAct::FindPerson => self.search_list(window, cx),
            MenuAct::RowAct(of, action) => match self.home.info_by(&of) {
                Some(info) if info.action() == Some(action) => self.act(of.repo(), info, cx),
                _ => self.answer(format!("{} has changed since the menu opened", of.target())),
            },
            MenuAct::MarkBase(repo, branch) => {
                let mut bases = self.bases_of(&repo);
                if !bases.contains(&branch) {
                    bases.push(branch);
                }
                self.set_bases(&repo, bases, cx);
            }
            MenuAct::DismissOffer(of) => match self.home.info_by(&of) {
                Some(info) => self.dismiss_offer(of.repo(), info, cx),
                None => self.answer(format!("{} has changed since the menu opened", of.target())),
            },
            MenuAct::ShowAgain { repo, branch } => self.stack_op(repo, StackOp::Undismiss(branch), cx),
            MenuAct::NewPrOnto { repo, branch, onto } => {
                self.offer_taken();
                self.stack_op(repo, StackOp::NewPr { branch, onto }, cx)
            }
            MenuAct::PrOnto { repo, branch, onto } => {
                self.offer_taken();
                self.submit_local(repo, (branch, Some(onto)), false, cx)
            }
            MenuAct::StackOn { repo, branch, parent } => {
                self.stack_op(repo, StackOp::Retrack { branch, parent }, cx)
            }
            MenuAct::SwitchTarget { repo, branch } => self.stack_on_menu(repo, &branch, window, cx),
            MenuAct::Fold { repo, pr } => {
                self.running.pending_merge = Some((repo, pr));
                self.running.pending_fold = Some((repo, pr));
                self.open_pr(repo, pr, cx);
            }
            MenuAct::Untrack { repo, branch, above } => {
                self.stack_op(repo, StackOp::Untrack { branch, above }, cx)
            }
            MenuAct::DeleteBranch { repo, branch, merged } => {
                let op = if merged { StackOp::DeleteMerged(branch) } else { StackOp::Delete(branch) };
                self.stack_op(repo, op, cx)
            }
            MenuAct::Land { repo, branch } => self.stack_op(repo, StackOp::Land(branch), cx),
            MenuAct::Rename { repo, branch } => self.open_rename(repo, branch, window, cx),
            MenuAct::Submit { repo, branch } => {
                let parent = self.info_of(repo, &branch).and_then(|i| i.parent.clone());
                self.submit_local(repo, (branch, parent), false, cx)
            }
            MenuAct::PushDraft { repo, branch } => {
                let parent = self.info_of(repo, &branch).and_then(|i| i.parent.clone());
                self.submit_local(repo, (branch, parent), true, cx)
            }
            MenuAct::Restack { repo, branch } => self.stack_op(repo, StackOp::Update(branch), cx),
            MenuAct::Sync { repo, branch } => self.sync_pr(repo, branch, cx),
            MenuAct::PushOver { repo, branch } => self.stack_op(repo, StackOp::PushOver(branch), cx),
            MenuAct::Blame { path, line, old_side } => self.blame_line(path, line, old_side, cx),
            MenuAct::Draft { repo, id, draft } => self.set_pr_draft(repo, id, draft, cx),
            MenuAct::Review { review: Review::Approve, .. } => self.approve_or_open(window, cx),
            MenuAct::Review { repo, id, review } => self.review(repo, id, review, cx),
            MenuAct::WriteReview(verdict) => self.open_review(Some(verdict), window, cx),
            MenuAct::MergePreview => self.open_merge_preview(cx),
            MenuAct::Decline { repo, id } => self.ask_decline(repo, id, cx),
            MenuAct::Hop { repo, top } => self.stack_op(repo, StackOp::Hop(top), cx),
            MenuAct::OpenCheckout { repo, branch } => self.open_checkout(repo, &branch, cx),
            MenuAct::Copy { what, text } => self.copy_text(&what, text, cx),
            MenuAct::Favourite(repo, starred) => self.set_favourite(repo, starred, cx),
            MenuAct::CleanUp(repo) => self.clean_up_all(repo, cx),
            MenuAct::HideRepo(repo) => self.hide_repo(repo, cx),
            MenuAct::RemoveFromTop(repo) => self.remove_from_top(repo, cx),
            MenuAct::Comment(row) => self.open_composer(Some(row), window, cx),
            MenuAct::Reply(id) => {
                if let Some(row) = self.reading.front().and_then(|(c, _)| c.row_of(id)) {
                    self.open_composer(Some(row), window, cx);
                }
            }
            MenuAct::Lines(a, b) => self.comment_on(a, b, true, window, cx),
            MenuAct::StrikeLines(a, b) => self.strike_lines(a, b, cx),
            MenuAct::Open { path, line } => self.open_in_editor(&path, line, None, cx),
            MenuAct::Reveal(path) => {
                if path.exists() {
                    tracing::info!(target: "murdock::ui", "reveal {}", path.display());
                    cx.reveal_path(&path);
                } else {
                    self.answer(format!("cannot reveal {}: the file no longer exists", path.display()));
                }
            }
            MenuAct::OpenUrl(url) => cx.open_url(&url),
            MenuAct::BuildToT3(ix) => self.build_to_thread(ix, cx),
            MenuAct::CommentToT3(id) => self.comment_to_thread(id, cx),
            MenuAct::EditComment(id) => {
                if let Some(row) = self.reading.front().and_then(|(c, _)| c.row_of(id)) {
                    self.edit_comment(row, window, cx);
                }
            }
            MenuAct::DeleteComment(id) => {
                if let Some(row) = self.reading.front().and_then(|(c, _)| c.row_of(id)) {
                    self.delete_comment(row, cx);
                }
            }
            MenuAct::CopyImage(path) => self.copy_picture(&path, cx),
            MenuAct::Describe(path) => self.drop_pictures(vec![path], cx),
            MenuAct::Table(nth, op) => self.table_op(nth, op, cx),
            MenuAct::SaveImage(path) => self.save_picture(path, cx),
            MenuAct::MoveTask { repo, key, to } => self.move_task(repo, key, to, cx),
            MenuAct::MergeMoveTasks(to) => self.running.pick_merge_move(to, cx),
            MenuAct::RepoSettings(repo) => self.open_repo_settings(repo, window, cx),
        }
    }

    fn host_line_url(&self, c: &Change, path: &str, line: u32) -> Option<String> {
        let sha = c.pr.as_ref()?.source_commit.as_deref()?;
        self.detail_session()?.forge.file_url(sha, path, (line > 0).then_some(line))
    }

    fn blame_line(&mut self, path: String, line: u32, old_side: bool, cx: &mut Context<Self>) {
        let (Some(repo), Some(git), Some(Load::Ready(c))) =
            (self.reading.detail_repo(), self.page_git(), self.reading.detail())
        else {
            return;
        };
        let head =
            c.pr.as_ref()
                .and_then(|p| p.source_commit.clone())
                .or_else(|| c.local.as_ref().map(|l| l.head.clone()));
        let base =
            c.pr.as_ref()
                .map(|p| p.destination_branch.clone())
                .or_else(|| c.local.as_ref().and_then(|l| l.parent.clone()));
        let task = cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .off(move || {
                    let git = git()?;
                    let head = head.unwrap_or_else(|| "HEAD".to_string());
                    let rev = match (old_side, base) {
                        (true, Some(base)) => git.merge_base(&git.newest(&base), &head)?,
                        (true, None) => format!("{head}^"),
                        (false, _) => head,
                    };
                    git.blame_line(&rev, &path, line)
                })
                .await;
            this.update(cx, |this, cx| {
                match found {
                    Ok(c) => {
                        this.note(format!("{} · {}", c.author, c.message.subject));
                        this.open_commit(repo, c.sha, cx);
                    }
                    Err(e) => this.fail_with("blame", &e),
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        });
        task.detach();
    }

    pub(super) fn local_file(&self, path: &str) -> Option<std::path::PathBuf> {
        let session = self.detail_session()?;
        let held = self.page_branch().and_then(|branch| session.checkout_of(&branch));
        let root = held.or_else(|| session.git().ok().map(|g| g.root().to_path_buf()))?;
        let file = root.join(path);
        file.exists().then_some(file)
    }

    pub(super) fn open_in_editor(
        &mut self,
        path: &str,
        line: Option<u32>,
        column: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let editor = crate::editor::picked().name;
        let at = match line {
            Some(no) => format!("{path}:{no}"),
            None => path.to_string(),
        };
        let Some(session) = self.detail_session() else { return };
        let branch = self.page_branch();
        let held = branch.as_deref().and_then(|b| session.checkout_of(b));
        let elsewhere = held.is_none().then_some(branch).flatten();
        let Some(root) = held.or_else(|| session.git().ok().map(|g| g.root().to_path_buf())) else {
            self.answer(format!("cannot open {at}: {} has no checkout", session.repo.full_name()));
            crate::frames::notify(cx);
            return;
        };
        tracing::info!(target: "murdock::ui", "open {at} in {editor}");
        match crate::editor::open(&root.join(path), line, column) {
            Ok(()) => self.answer(match elsewhere {
                Some(branch) => format!(
                    "opened {at} in {editor} — {branch} is not checked out, so this is what {} holds",
                    root.display()
                ),
                None => format!("opened {at} in {editor}"),
            }),
            Err(e) => self.fail(format!("{editor} could not open {at}: {e:#}")),
        }
        crate::frames::notify(cx);
    }

    /// A file of the checkout at `root`.
    pub(super) fn open_in_checkout(&mut self, root: &std::path::Path, file: &str, cx: &mut Context<Self>) {
        let editor = crate::editor::picked().name;
        match crate::editor::open(&root.join(file), None, None) {
            Ok(()) => self.answer(format!("opened {file} in {editor}")),
            Err(e) => self.fail(format!("{editor} could not open {file}: {e:#}")),
        }
        crate::frames::notify(cx);
    }

    pub(super) fn copy_comment(&mut self, id: u64, whole: bool, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let text = quoted(c, id, whole);
        self.copy_text(if whole { "the thread" } else { "the comment" }, text, cx);
        crate::frames::notify(cx);
    }

    pub(crate) fn copy_text(&mut self, what: &str, text: String, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.answer(format!("copied {what}"));
    }
}

/// "Copy" for what is selected, worded by `code::copy_of`, the one place every menu takes it from.
fn selection_item(items: &mut Vec<(SharedString, MenuAct)>, selected: Option<String>) {
    if let Some((what, text)) = super::code::copy_of(selected, None) {
        items.push(("Copy".into(), MenuAct::Copy { what: what.into(), text }));
    }
}
