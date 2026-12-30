//! A repository's page: its trunk as origin has it, its files at the left, its README, and a few of its pull requests
//! at the right. A file opens as a page of its own over it. Nothing here writes, and nothing is read before the page
//! is opened.

use super::{
    Load, Main, OrGone, Pane,
    detail::{read::text_link, side},
    filter::View,
    list::Row,
    selector::Place,
    tabs::DetailKey,
};
use crate::{
    change::{Change, Outside},
    icon::{self, Icon},
    off::Off,
    page,
    repo_page::RepoPage,
    select,
    theme::{Theme, mono},
    typo::{Role, Size, Typeset},
    ui::{Tips, control, held_back, skeleton_block_at, skeleton_list},
    when,
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, ScrollEvent, ScrollHandle, SharedString, div, px};
use murdock_core::{
    forge::{
        PullRequest,
        filter::{Filter, Status},
    },
    git::{RepoStamp, tags::Tag},
    session::{Session, TrunkAt},
    stack::{Turn, stands},
};
use std::{collections::HashSet, sync::Arc, time::Duration};

/// The line of trunk, as high as the branches beside it.
const TRUNK_H: f32 = BRANCHES_H;
/// Where the branches stand under the line of trunk, as there is no room for them beside it.
const BRANCHES_UNDER: f32 = 8.;
const BRANCHES_H: f32 = 20.;
const README_UNDER: f32 = 20.;
const IN_FLIGHT_SHOWN: usize = 5;
const MERGED_SHOWN: usize = 3;
const TAGS_SHOWN: usize = 3;
/// Where no README stands, they have its room.
const MERGED_ALONE: usize = 20;
/// A README longer than this is cut, with a way to all of it: a page draws every block it has.
const BLOCKS_SHOWN: usize = 400;
/// The host is not asked for the merged ones again before.
const MERGED_FRESH: Duration = Duration::from_secs(60);

/// What is held of a repository whose page was opened, for the page and every file of it.
pub(super) struct Held {
    pub(super) page: Arc<RepoPage>,
    folded: HashSet<usize>,
    tree: ScrollHandle,
    /// As the clone was when its trunk was looked at last.
    stamp: Option<RepoStamp>,
    /// Whether a clean-up would find a branch to delete.
    cleans: bool,
    in_flight: Vec<Way>,
    flying: usize,
    /// None until the host has said, or could not.
    merged: Option<Result<Vec<PullRequest>, NotSaid>>,
    asked: Option<std::time::Instant>,
    here: Option<InClone>,
    /// The page whose README's pictures were asked for.
    pictured: Option<Arc<RepoPage>>,
    /// The folder a link names, to be opened as the page stands.
    unfold: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct NotSaid;

/// What the clone itself says, with no question to anybody: how many branches and tags, and the tags made last.
#[derive(Clone, Default)]
struct InClone {
    branches: usize,
    tags: usize,
    tagged: Vec<Tag>,
}

impl InClone {
    fn read(session: &Session) -> Option<Self> {
        let git = session.git().ok()?;
        let store = murdock_core::stack::Store::load(git).ok();
        let branches = store.and_then(|store| murdock_core::stack::branches(git, &store).ok());
        let mut tagged = git.tags().unwrap_or_default();
        let tags = tagged.len();
        tagged.truncate(TAGS_SHOWN);
        Some(Self { branches: branches.map_or(0, |all| all.len()), tags, tagged })
    }
}

/// One row of the list, as the page says it.
pub(super) struct Way {
    key: DetailKey,
    number: Option<u64>,
    title: SharedString,
    word: &'static str,
    tone: crate::ui::Tone,
}

/// Where the trunk of the page in front is now, read off the window's thread.
pub(super) struct TrunkLook {
    repo: usize,
    session: Arc<Session>,
    was: Option<RepoStamp>,
}

pub(super) struct TrunkSeen {
    repo: usize,
    stamp: Option<RepoStamp>,
    at: Option<TrunkAt>,
    here: Option<InClone>,
}

impl TrunkLook {
    pub(super) fn look(self) -> Option<TrunkSeen> {
        let stamp = self.session.repo_stamp();
        (stamp != self.was).then(|| TrunkSeen {
            repo: self.repo,
            stamp,
            at: self.session.trunk_at().ok(),
            here: InClone::read(&self.session),
        })
    }
}

/// A folder with one folder in it stands on that one's row.
fn folder_row(page: &RepoPage, folder: &str) -> Option<usize> {
    let inside = format!("{folder}/");
    let is =
        |row: &page::FileRow| !row.leaf && (row.path.as_ref() == folder || row.path.starts_with(&inside));
    page.tree.iter().position(is)
}

fn read_file(session: &Session, page: &RepoPage, path: &str) -> anyhow::Result<Outside> {
    let git = session.trunk_git()?;
    Ok(Outside::read(&git, Some(&page.at.sha), &path.to_string().into(), None, || Some(page.paths.clone())))
}

impl super::state::OnScreen {
    /// The repository whose page, or a file of it, is in front.
    pub(super) fn on_repo(&self) -> Option<usize> {
        match self.detail_key.as_ref()? {
            DetailKey::Repo { repo, .. } => Some(*repo),
            _ => None,
        }
    }

    /// How the tree of the page in front stands is kept for the next page of the same repository.
    pub(super) fn keep_tree(&mut self) {
        let Some(repo) = self.on_repo() else { return };
        let Some(Load::Ready(c)) = self.detail.as_ref().map(|d| &d.state) else { return };
        if let (Some(held), Some(page), Some(pane)) =
            (self.trunks.get_mut(&repo), &c.repo, self.detail_view.ide.panes.first())
            && Arc::ptr_eq(&held.page, page)
        {
            held.folded.clone_from(&pane.folded);
        }
    }

    /// The tree stands as the last page of this repository left it. A file or a folder that was opened is brought in
    /// sight, and never the README the page has by itself.
    pub(super) fn lay_tree(&mut self) {
        let Some(repo) = self.on_repo() else { return };
        let Some(Load::Ready(c)) = self.detail.as_ref().map(|d| &d.state) else { return };
        let Some(page) = c.repo.clone() else { return };
        let front = c.file_list.first().map(|f| f.path.clone());
        let held = self.trunks.entry(repo).or_insert_with(|| Held::new(page.clone()));
        if !Arc::ptr_eq(&held.page, &page) {
            held.folded = page::folds_moved(&held.page.tree, &page.tree, &held.folded);
            // A page gone back to may be of a commit that trunk has left since.
            if held.page.at != page.at {
                held.stamp = None;
            }
            held.page = page.clone();
        }
        let folder = held.unfold.take().and_then(|folder| folder_row(&page, &folder));
        let ide = &mut self.detail_view.ide;
        ide.files = vec![held.tree.clone()];
        let Some(pane) = ide.panes.first_mut() else { return };
        let row = folder.or_else(|| page.row_of(&front?));
        if let Some(row) = row {
            page::uncover(&page.tree, row, &mut held.folded);
            pane.cursor = Some(row);
        }
        if let Some(row) = folder {
            held.folded.remove(&row);
        }
        pane.folded.clone_from(&held.folded);
        if let Some(at) =
            row.and_then(|row| page::shown_rows(&page.tree, pane).iter().position(|r| *r == row))
        {
            page::reveal_tree_row(&held.tree, at);
        }
    }
}

impl Held {
    fn new(page: Arc<RepoPage>) -> Self {
        Self {
            folded: page::shut_at_first(&page.tree),
            page,
            tree: ScrollHandle::new(),
            stamp: None,
            cleans: false,
            in_flight: Vec::new(),
            flying: 0,
            merged: None,
            asked: None,
            here: None,
            pictured: None,
            unfold: None,
        }
    }
}

impl Main {
    /// The page of the repository, or one file of it.
    pub(super) fn open_repo(&mut self, repo: usize, file: Option<String>, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", "open the repository{}", if file.is_some() { "'s file" } else { "" });
        let Some(session) = self.repos.session(repo) else { return };
        self.leave_history(cx);
        let key = DetailKey::Repo { repo, file: file.clone() };
        let served = self.show_tab(key.clone(), cx) || self.serve_kept(&key, cx);
        self.reading.show_pane(if file.is_some() { Pane::Files } else { Pane::Overview }, cx);
        self.read_ways(repo, cx);
        if served {
            return;
        }
        let held = self.reading.trunks.get(&repo).map(|held| held.page.clone());
        self.reading.read_change(key, cx, move || {
            let at = session.trunk_at()?;
            let page = match held.filter(|held| held.at == at) {
                Some(held) => held,
                None => Arc::new(RepoPage::read(&session, at)?),
            };
            let file = file.map(|path| read_file(&session, &page, &path)).transpose()?;
            Ok(Change::of_repo(&session.repo.repo, page, file))
        });
    }

    /// To a file of the repository in front, at a line of it, or to a folder, which is opened in the tree. It is read
    /// first, so the page there is stays until the file can stand in its place.
    pub(super) fn open_in_repo(
        &mut self,
        path: String,
        found: Option<super::diff::Counted>,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.reading.on_repo() else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let Some(page) = self.reading.trunks.get(&repo).map(|held| held.page.clone()) else { return };
        if !page.has(&path) {
            match page.is_folder(&path) {
                true => self.unfold_to(&page, &path),
                false => {
                    self.answer(format!("{path} is not in {} at {}", session.repo.repo, page.commit.short()))
                }
            }
            return crate::frames::notify(cx);
        }
        // Its README stands on the repository's page. A line of it is one of its text, which is a file's.
        if found.is_none() && page.readme.as_ref().is_some_and(|(readme, _)| *readme == path) {
            return self.climb_to(Some(DetailKey::Repo { repo, file: None }), cx);
        }
        self.open_text_in_repo(path, found, cx)
    }

    /// The same from anywhere: from another page the repository's is opened at that file.
    pub(super) fn open_repo_at(
        &mut self,
        repo: usize,
        path: String,
        found: Option<super::diff::Counted>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.is_some() {
            self.close_settings(window, cx);
        }
        if self.reading.on_repo() == Some(repo) && !self.covered() {
            return self.open_in_repo(path, found, cx);
        }
        if self.reading.trunks.get(&repo).is_some_and(|held| held.page.has(&path)) {
            return self.open_file_at(repo, path, found, cx);
        }
        // Whether it is a folder is for the files of the repository to say.
        let Some(session) = self.repos.session(repo) else { return };
        let from = self.stands();
        let read = move || RepoPage::read(&session, session.trunk_at()?);
        let read = cx.background_executor().off(read);
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                if this.stands() != from {
                    return;
                }
                let Some(page) = read.ok().filter(|page| page.is_folder(&path)) else {
                    return this.open_file_at(repo, path, found, cx);
                };
                let held = this.reading.trunks.entry(repo).or_insert_with(|| Held::new(Arc::new(page)));
                held.unfold = Some(path);
                this.open_repo(repo, None, cx)
            })
            .or_gone();
        })
        .detach();
    }

    fn open_file_at(
        &mut self,
        repo: usize,
        path: String,
        found: Option<super::diff::Counted>,
        cx: &mut Context<Self>,
    ) {
        self.links.pending_reveal = found.map(|line| (path.clone(), Some(line.no)));
        self.open_repo(repo, Some(path), cx);
        self.reveal_pending(cx);
    }

    /// The same, of a file that is there, with its text in front.
    fn open_text_in_repo(
        &mut self,
        path: String,
        found: Option<super::diff::Counted>,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.reading.on_repo() else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let Some(page) = self.reading.trunks.get(&repo).map(|held| held.page.clone()) else { return };
        let key = DetailKey::Repo { repo, file: Some(path.clone()) };
        let there = self.reading.detail_key.as_ref() == Some(&key);
        let from = self.stands();
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().off(move || {
                let git = session.trunk_git()?;
                let line = found.map(|line| line.at(&path, &git, Some(&page.at.sha), &path));
                let file = (!there).then(|| read_file(&session, &page, &path)).transpose()?;
                anyhow::Ok((line, file.map(|file| Change::of_repo(&session.repo.repo, page, Some(file)))))
            });
            let read = read.await;
            this.update(cx, |this, cx| {
                if this.stands() != from {
                    return;
                }
                let (line, change) = match read {
                    Ok(read) => read,
                    Err(e) => return this.fail(format!("opening the file failed: {e:#}")),
                };
                if let Some(change) = change {
                    this.reading.keep(key.clone(), change);
                    this.go_in_place(key, cx);
                }
                let row = |c: &Change| (!c.file_list.is_empty()).then(|| c.row_at_line(0, line));
                if line.is_some()
                    && let Some(row) = this.reading.front().and_then(|(c, _)| row(c))
                {
                    this.goto_row(row, cx);
                }
                crate::frames::notify(cx);
            })
            .or_gone();
        })
        .detach();
    }

    fn unfold_to(&mut self, page: &RepoPage, folder: &str) {
        let Some(row) = folder_row(page, folder) else { return };
        let ide = &mut self.reading.detail_view.ide;
        let Some(pane) = ide.panes.first_mut() else { return };
        page::uncover(&page.tree, row, &mut pane.folded);
        pane.folded.remove(&row);
        pane.cursor = Some(row);
        let at = page::shown_rows(&page.tree, pane).iter().position(|r| *r == row);
        if let (Some(at), Some(tree)) = (at, ide.files.first()) {
            page::reveal_tree_row(tree, at);
        }
    }

    pub(super) fn trunk_look(&self) -> Option<TrunkLook> {
        let repo = self.reading.on_repo()?;
        let was = self.reading.trunks.get(&repo)?.stamp.clone();
        Some(TrunkLook { repo, session: self.repos.session(repo)?, was })
    }

    /// The trunk the page in front was read at has moved: it is read again, and stands where it stood.
    pub(super) fn trunk_seen(&mut self, seen: TrunkSeen, cx: &mut Context<Self>) {
        let front = self.reading.on_repo() == Some(seen.repo) && !self.reading.reading_detail();
        let Some(held) = self.reading.trunks.get_mut(&seen.repo).filter(|_| front) else { return };
        held.stamp = seen.stamp;
        // Branches and tags made or deleted since, by a clean-up say.
        if seen.here.is_some() {
            held.here = seen.here;
            crate::frames::notify(cx);
        }
        if seen.at.is_some_and(|at| at != held.page.at) {
            tracing::info!(target: "murdock::ui", "trunk moved; its page is read again");
            self.reload_detail(cx);
        }
    }

    /// What stands at the right of the page is what the list has, in its order and with its words.
    pub(super) fn draw_ways(&mut self) {
        let Some(repo) = self.reading.on_repo().filter(|repo| self.reading.trunks.contains_key(repo)) else {
            return;
        };
        let (ways, cleans) = (self.ways_of(repo), self.cleans_up(repo));
        if let Some(held) = self.reading.trunks.get_mut(&repo) {
            held.cleans = cleans;
            held.flying = ways.len();
            held.in_flight = ways.into_iter().take(IN_FLIGHT_SHOWN).collect();
        }
    }

    /// All that the list has in flight of a repository, also what its groups leave out.
    pub(super) fn ways_of(&self, repo: usize) -> Vec<Way> {
        let found = self.found().into_iter().filter(|(ix, _)| *ix == repo).collect();
        let rows = super::list::rows_of(found, &[]);
        let name = self.repos.get(repo).map(|r| super::offer::key_of(&r.session.repo)).unwrap_or_default();
        let answered =
            |_: usize, info: &murdock_core::stack::BranchInfo| self.offers.answered.leaves(&name, info);
        let (rows, _) = super::list::suggested(rows, answered, self.offers.all_offers);
        let rows = super::groups::uncut(&rows, &self.home.placed, &self.home.coming);
        rows.iter().filter_map(|row| way_of(repo, row)).collect()
    }

    /// A repository's page came to the front.
    pub(super) fn ways_in_front(&mut self, cx: &mut Context<Self>) {
        self.draw_ways();
        if let Some(repo) = self.reading.on_repo() {
            self.read_ways(repo, cx);
        }
    }

    /// The merged ones are the host's to say, and come after the page. So do the README's pictures from elsewhere.
    pub(super) fn read_ways(&mut self, repo: usize, cx: &mut Context<Self>) {
        if self.reading.detail_key != Some(DetailKey::Repo { repo, file: None }) {
            return;
        }
        if let Some(r) = self.repos.get(repo)
            && matches!(r.read.state, Load::Loading)
            && !r.read.reading()
        {
            self.reload_repo(repo, cx);
        }
        let Some(session) = self.repos.session(repo) else { return };
        let Some(held) = self.reading.trunks.get_mut(&repo) else { return };
        let page = held.page.clone();
        if !held.pictured.as_ref().is_some_and(|of| Arc::ptr_eq(of, &page)) {
            held.pictured = Some(page.clone());
            let (of, page) = (session.clone(), page.clone());
            let fetched = cx.background_executor().off(move || {
                of.fetch_pictures(page.readme.iter().map(|(_, text)| &**text));
            });
            cx.spawn(async move |this, cx| {
                fetched.await;
                this.update(cx, |_, cx| crate::frames::notify(cx)).or_gone();
            })
            .detach();
        }
        if held.asked.is_some_and(|at| at.elapsed() < MERGED_FRESH) {
            return;
        }
        held.asked = Some(std::time::Instant::now());
        let most = if page.readme.is_some() { MERGED_SHOWN } else { MERGED_ALONE };
        let of = session.clone();
        let here = cx.background_executor().off(move || InClone::read(&of).unwrap_or_default());
        let of = session.clone();
        let merged = cx.background_executor().off(move || {
            let merged = Filter::of_states(&[Status::Merged]);
            of.forge.list_prs(&merged, most).inspect_err(|e| {
                tracing::debug!(target: "murdock::http", "the merged pull requests were not listed: {e:#}")
            })
        });
        cx.spawn(async move |this, cx| {
            let lay = |f: &dyn Fn(&mut Held), cx: &mut gpui::AsyncApp| {
                this.update(cx, |this, cx| {
                    if let Some(held) = this.reading.trunks.get_mut(&repo) {
                        f(held);
                        crate::frames::notify(cx);
                    }
                })
                .or_gone();
            };
            let here = here.await;
            lay(&|held| held.here = Some(here.clone()), cx);
            let merged = merged.await.map(|all| all.into_iter().take(most).collect::<Vec<_>>());
            let merged = merged.map_err(|_| NotSaid);
            lay(
                &|held| {
                    // Asked again as the page is opened next. What the host said before stands.
                    if merged.is_err() {
                        held.asked = None;
                    }
                    if merged.is_ok() || held.merged.is_none() {
                        held.merged = Some(merged.clone());
                    }
                },
                cx,
            );
        })
        .detach();
    }

    /// A link of a README that goes to a file of its repository goes there in the page.
    pub(super) fn follow_links(cx: &mut Context<Self>) {
        let main = cx.weak_entity();
        cx.set_global(select::Follow(std::rc::Rc::new(move |target, cx| {
            let Some((path, line)) = crate::repo_page::here(target) else { return false };
            main.update(cx, |main, cx| main.open_path(path, line, cx)).ok();
            true
        })));
    }

    fn view_all(&mut self, repo: usize, view: View, cx: &mut Context<Self>) {
        self.set_place(Place::repo(repo), cx);
        self.set_view(view, cx);
    }
}

fn way_of(repo: usize, row: &Row) -> Option<Way> {
    let says = stands(row.branches()).filter(|says| says.turn() != Turn::Done)?;
    let about = says.about;
    Some(Way {
        key: DetailKey::of_info(repo, about),
        number: about.page_pr().map(|pr| pr.id),
        title: super::row::titled(about).to_string().into(),
        word: says.word.says(),
        tone: super::row::word_tone(&says),
    })
}

impl Change {
    /// The file of the repository's page that is lit in its tree.
    pub(super) fn front_in_repo(&self) -> Option<SharedString> {
        let page = self.repo.as_ref()?;
        let readme = || page.readme.as_ref().map(|(path, _)| path.clone());
        self.file_list.first().map(|f| f.path.clone()).or_else(readme)
    }
}

/// What is short of its group's widest number starts its title where that one's does.
const NUMBER_W: f32 = 28.;

/// A row at the right: the number, two lines of the title, and a word at the edge. `widest` is the longest number of
/// its group, and none where nothing in it has one.
fn way_line(
    t: &Theme,
    number: Option<u64>,
    widest: Option<u64>,
    title: SharedString,
    trail: AnyElement,
) -> side::Line {
    let number = widest.map(|widest| {
        let slot = div().relative().flex_none().min_w(px(NUMBER_W)).pr_2().text_color(t.text_muted);
        // Not drawn: it holds the place the widest number takes.
        slot.child(div().invisible().child(format!("#{widest}")))
            .children(number.map(|n| div().absolute().top_0().left_0().child(format!("#{n}"))))
    });
    let words = div().id("title").flex_1().min_w_0().line_clamp(2).child(title.clone()).tip_when_cut(title);
    side::Line::new(div().flex().min_w_0().children(number).child(words)).wrap().trail(trail)
}

impl Main {
    /// The page's own frame, so what comes stands where this stood.
    pub(super) fn repo_loading(&self, t: &Theme) -> AnyElement {
        let bar = |w: f32, h: f32| skeleton_block_at(t, "change").w(px(w)).h(px(h)).max_w_full();
        let row = |ix: usize| {
            let name = bar([88., 64., 112., 72.][ix % 4], 10.);
            div().flex().items_center().h(px(crate::theme::ROW_H)).pl(px(page::TREE_PAD)).child(name)
        };
        let tree = div().w(px(page::explorer_w())).flex_none().pt_1().children((0..12).map(row));
        let line = crate::rule::line(crate::rule::Along::Down, crate::rule::Parts::Panes).bg(t.code().border);
        let stand = self.reading.stand();
        let text = div()
            .w(px(stand.text))
            .flex()
            .flex_col()
            .pt(px(super::detail::read::TOP))
            .child(
                div()
                    .debug_selector(|| "trunk-line-comes".into())
                    .flex()
                    .items_center()
                    .h(px(TRUNK_H))
                    .child(bar(360., 10.)),
            )
            .when(!stand.beside, |d| d.child(div().h(px(BRANCHES_UNDER + BRANCHES_H + README_UNDER - 16.))))
            .child(
                div().pt_4().child(
                    div()
                        .debug_selector(|| "readme-comes".into())
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(bar(240., 12.))
                        .child(bar(400., 12.)),
                ),
            );
        let ways = stand.beside.then(|| div().flex_none().w(px(page::WAYS_W)));
        let sheet = div().flex().flex_1().min_w_0().justify_center().gap(px(page::WAYS_ASIDE));
        let whole = div().flex().size_full().child(tree).child(line).child(sheet.child(text).children(ways));
        let ground =
            div().flex_1().min_h_0().overflow_hidden().pl(px(super::home::SHEET_GAP)).bg(t.background);
        ground.child(held_back("repo-loading", whole)).into_any_element()
    }

    pub(super) fn render_repo(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (Some(page), Some(repo)) = (c.repo.as_ref(), self.reading.on_repo()) else { return div() };
        let stand = self.reading.stand();
        let groups = self.ways_beside(repo, page, t, cx);
        let branches = self.branches_row(repo, stand.beside, t, cx);
        let (beside, under_trunk) =
            if stand.beside { (Some(branches), None) } else { (None, Some(branches)) };
        let groups = beside.into_iter().chain(groups);
        let ways = div().flex().flex_col().gap(px(page::WAYS_GAP)).type_size(Size::Small).children(groups);
        let (side, under) = match stand.beside {
            true => {
                let ways = select::plain_page(select::column::SIDE, ways);
                let side = crate::scroll::y(div().id("repo-ways")).flex_none().w(px(page::WAYS_W));
                (Some(side.pt(px(super::detail::read::TOP)).pb_6().child(ways)), None)
            }
            false => (None, Some(select::Page::new(select::column::SIDE).reads(ways))),
        };
        let column = div()
            .flex()
            .flex_col()
            .gap(px(if stand.beside { 16. } else { README_UNDER }))
            .pt(px(super::detail::read::TOP))
            .pb(px(super::detail::read::END))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(BRANCHES_UNDER))
                    .child(self.trunk_line(page, repo, t, cx))
                    .children(under_trunk),
            )
            .child(match page.readme {
                Some(_) => self.readme(c, t, cx),
                None => self.no_readme(repo, t, cx).into_any_element(),
            })
            .children(under.map(|under| div().pt_6().child(under)));
        let sheet = div().flex().justify_center().flex_1().min_w_0().min_h_0().bg(t.background).child(
            div()
                .flex()
                .flex_none()
                .min_h_0()
                .gap(px(page::WAYS_ASIDE))
                .child(self.read_scroller(column, stand.text, t))
                .children(side),
        );
        let (data, handlers) = self.change_page(c, t, cx);
        let body = match self.reading.detail_view.ide.section() {
            Some(s) => page::beside_files(t.code(), &data, &handlers, s, sheet),
            None => sheet,
        };
        // Where the tree stands beside a file's text too.
        let body = div().flex().flex_col().pl(px(super::home::SHEET_GAP)).child(body.flex_1().min_h_0());
        body.flex_1().min_h_0().on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
            this.reading.detail_view.scroll_beside_files(ev, window.line_height(), crate::change::ch_w(cx));
            cx.stop_propagation();
            crate::frames::notify(cx);
        }))
    }

    /// Which branch, at which commit, by whom and how old: what is read here.
    fn trunk_line(&self, page: &RepoPage, repo: usize, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (at, commit) = (&page.at, &page.commit);
        let (place, why) = match at.on_origin {
            true => ("on origin", "As it was fetched last, not the files you work on"),
            false => ("on this computer", "Origin has no such branch, so this is the one here"),
        };
        let sha = commit.sha.clone();
        let to_commit =
            move |this: &mut Self, _: &ClickEvent, _: &mut gpui::Window, cx: &mut Context<Self>| {
                this.go_in_place(DetailKey::Commit { repo, sha: sha.clone() }, cx)
            };
        let dot = || div().flex_none().child("·");
        let subject: SharedString = commit.message.subject.clone().into();
        let sha =
            control(t, text_link(t, "repo-commit", commit.short().to_string(), None).font_family(mono()));
        div()
            .debug_selector(|| "trunk-line".into())
            .h(px(TRUNK_H))
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .typeset(t, Role::SmallMuted)
            .child(
                div()
                    .id("repo-trunk")
                    .flex()
                    .flex_none()
                    .gap_1()
                    .tip(why)
                    .child(div().font_family(mono()).text_color(t.text).child(at.branch.clone()))
                    .child(place),
            )
            .child(dot())
            .child(
                div()
                    .flex()
                    .gap_1()
                    .min_w_0()
                    .child(
                        sha.named(gpui::Role::Link, Some(subject.clone())).on_click(cx.listener(to_commit)),
                    )
                    .child(
                        div()
                            .id("repo-subject")
                            .min_w_0()
                            .truncate()
                            .child(subject.clone())
                            .tip_when_cut(subject),
                    ),
            )
            .child(dot())
            .child(div().id("repo-age").flex_none().tip(when::exact(&commit.date)).child(format!(
                "{}, {}",
                commit.author,
                when::ago(&commit.date)
            )))
    }

    fn readme(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let long = c.description.blocks().len() > BLOCKS_SHOWN;
        let head = div().id("readme").debug_selector(|| "readme".into()).flex().flex_col();
        let text = self.description_prose(head, c, long.then_some(BLOCKS_SHOWN), t, cx);
        let rest = (long || c.description.is_cut()).then(|| {
            let path = c.front_in_repo().unwrap_or_default();
            // A line that is cut here is cut there too, beside the ways to all of it.
            let says = if long { format!("Open {path} to read the rest") } else { format!("Open {path}") };
            let way = control(t, text_link(t, "readme-whole", says, None));
            way.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_text_in_repo(path.to_string(), None, cx)
            }))
        });
        div().flex().flex_col().gap_4().child(text).children(rest).into_any_element()
    }

    /// The pull requests merged last, where a README would say what this is.
    fn no_readme(&self, repo: usize, t: &Theme, cx: &mut Context<Self>) -> Div {
        let says = |says: &'static str| div().typeset(t, Role::BodyMuted).child(select::label(says));
        let page = div().debug_selector(|| "no-readme".into()).flex().flex_col().gap_2().pt_2();
        match self.reading.trunks.get(&repo).and_then(|held| held.merged.as_ref()) {
            None => page.child(says("No README")).child(held_back(
                "merged-loading",
                div().child(skeleton_list(t, 6, super::ITEM_H, "change")),
            )),
            Some(Err(_)) => page.child(says("No README")).child(
                says("The host did not say what merged last").debug_selector(|| "merged-not-said".into()),
            ),
            Some(Ok(merged)) if merged.is_empty() => page.child(says("No README, and nothing merged yet")),
            Some(Ok(merged)) => {
                let widest = merged.iter().map(|pr| pr.id).max();
                let rows = merged.iter().map(|pr| {
                    let who = div().text_color(t.text_muted).child(format!(
                        "{}, {}",
                        pr.author,
                        when::short(&pr.updated_on)
                    ));
                    self.pr_line("last", repo, (pr, widest), who.into_any_element(), t, cx)
                });
                page.child(says("No README. Merged last:"))
                    .child(div().flex().flex_col().type_size(Size::Body).children(rows))
            }
        }
    }

    fn pr_line(
        &self,
        site: &'static str,
        repo: usize,
        (pr, widest): (&PullRequest, Option<u64>),
        trail: AnyElement,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = pr.id;
        way_line(t, Some(id), widest, pr.title.clone().into(), trail)
            .pressed(t, (site, id), format!("#{id} {}", pr.title))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.go_in_place(DetailKey::Pr { repo, id }, cx)
            }))
            .into_any_element()
    }

    /// All the branches, and the clean-up where there is something to clean. Its room is there before either is known.
    fn branches_row(&self, repo: usize, beside: bool, t: &Theme, cx: &mut Context<Self>) -> Div {
        let row = div().debug_selector(|| "repo-branches".into()).flex().items_center().h(px(BRANCHES_H));
        let row = if beside { row.justify_between() } else { row.gap_5() };
        let row = row.type_size(Size::Small);
        let Some(held) = self.reading.trunks.get(&repo) else { return row };
        let Some(n) = held.here.as_ref().map(|here| here.branches).filter(|n| *n > 0) else { return row };
        let says = SharedString::from(format!("{n} {}", if n == 1 { "branch" } else { "branches" }));
        let mark = icon::draw(Icon::Branch, t.text_accent).size(px(icon::SIZE_SM));
        let all = div()
            .id("all-branches")
            .debug_selector(|| "all-branches".into())
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .cursor_pointer()
            .text_color(t.text_accent)
            .hover(|s| s.underline())
            .child(mark)
            .child(says.clone());
        let all = control(t, all).named(gpui::Role::Link, Some(says));
        let all = all.on_click(
            cx.listener(move |this, _: &ClickEvent, _, cx| this.view_all(repo, View::Branches, cx)),
        );
        let clean = held.cleans.then(|| {
            let clean = div()
                .id("clean-up")
                .debug_selector(|| "clean-up".into())
                .flex_none()
                .cursor_pointer()
                .text_color(t.text_muted)
                .hover(|s| s.text_color(t.text))
                // Beside how many branches there are, which with three digits leaves no room for the whole.
                .child("Clean up merged…");
            control(t, clean)
                .named(gpui::Role::Button, Some(super::landing::CLEAN_UP.into()))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.clean_up_all(repo, cx)))
        });
        row.child(all).children(clean)
    }

    /// A few of each, and the way to all of them in the list. A group with none is left out. One waits until those
    /// over it are known, so none moves another as it comes.
    fn ways_beside(&self, repo: usize, page: &RepoPage, t: &Theme, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(held) = self.reading.trunks.get(&repo) else { return Vec::new() };
        let group = |title: &str, count: Option<usize>, view: View, cx: &mut Context<Self>| {
            let title = count.map_or(title.to_string(), |n| format!("{title} · {n}"));
            let says = format!("View all: {title}");
            let id = match view {
                View::Merged => "all-merged",
                View::Tags => "all-tags",
                _ => "all-in-flight",
            };
            let link = text_link(t, id, "View all", None).debug_selector(|| id.into());
            let all = control(t, link).named(gpui::Role::Link, Some(says.into()));
            let all =
                all.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.view_all(repo, view, cx)));
            side::side_group_with(t, title, Some(all.into_any_element()))
        };
        let mut groups = Vec::new();
        if !held.in_flight.is_empty() {
            let widest = held.in_flight.iter().filter_map(|way| way.number).max();
            let rows = held.in_flight.iter().enumerate().map(|(ix, way)| {
                let word = div().text_color(way.tone.color(t)).child(way.word).into_any_element();
                let key = way.key.clone();
                way_line(t, way.number, widest, way.title.clone(), word)
                    .pressed(t, ("in-flight", ix), format!("{}, {}", way.title, way.word))
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.go_in_place(key.clone(), cx)),
                    )
                    .into_any_element()
            });
            let rows: Vec<AnyElement> = rows.collect();
            groups.push(group("In flight", Some(held.flying), View::InFlight, cx).children(rows));
        }
        if self.repos.get(repo).is_some_and(|r| matches!(r.read.state, Load::Loading)) {
            return groups;
        }
        let Some(here) = &held.here else { return groups };
        if !here.tagged.is_empty() {
            let rows = here.tagged.iter().map(|tag| {
                let day = div().text_color(t.text_muted).child(when::short(&when::stamp(tag.at)));
                let name = SharedString::from(tag.name.clone());
                let key = DetailKey::Tag { repo, name: tag.name.clone() };
                let said = div().font_family(mono()).child(name.clone());
                side::Line::new(div().min_w_0().truncate().child(said))
                    .trail(day.into_any_element())
                    .pressed(t, SharedString::from(format!("tagged-{name}")), name)
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.go_in_place(key.clone(), cx)),
                    )
                    .into_any_element()
            });
            let rows: Vec<AnyElement> = rows.collect();
            groups.push(group("Tags", Some(here.tags), View::Tags, cx).children(rows));
        }
        // They stand in the middle of a page with no README.
        let merged = held.merged.as_ref().filter(|_| page.readme.is_some());
        let rows: Vec<AnyElement> = match merged {
            None => return groups,
            Some(Err(NotSaid)) => {
                let says = select::label("The host did not say");
                vec![div().py_1().text_color(t.text_muted).child(says).into_any_element()]
            }
            Some(Ok(merged)) => {
                let shown = &merged[..merged.len().min(MERGED_SHOWN)];
                let widest = shown.iter().map(|pr| pr.id).max();
                let row = |pr: &PullRequest| {
                    let day = div().text_color(t.text_muted).child(when::short(&pr.updated_on));
                    self.pr_line("merged", repo, (pr, widest), day.into_any_element(), t, cx)
                };
                shown.iter().map(row).collect()
            }
        };
        if !rows.is_empty() {
            groups.push(group("Merged", None, View::Merged, cx).children(rows));
        }
        groups
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::app::{
        detail::read::follows_writes::page_up,
        diff::{Counted, Text},
        keyboard::tests::as_the_window,
    };
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::path::Path;

    const README: &str = "# Shop\n\nSee [the plans](src/plans.rs#L2) and [the source](src).\n";
    const PLANS: &str = "one\nplan two\nthree\n";

    fn git(at: &Path, args: &[&str]) {
        let who = ["-c", "user.name=Ann", "-c", "user.email=ann@example.com"];
        crate::app::line_written_on::git(at, &[&who[..], args].concat(), "");
    }

    fn write(at: &Path, files: &[(&str, &str)], says: &str) {
        for (path, text) in files {
            let path = at.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        git(at, &["add", "-A"]);
        git(at, &["commit", "-qm", says]);
    }

    /// There is something to clean up in it.
    pub(in crate::app) fn has_clean_up(m: &mut Main) {
        m.reading.trunks.get_mut(&0).unwrap().cleans = true;
    }

    /// A clone whose origin has `files` on trunk, on a branch that has others.
    pub(in crate::app) fn up<'a>(
        cx: &'a mut TestAppContext,
        files: &[(&str, &str)],
    ) -> (Entity<Main>, &'a mut VisualTestContext, tempfile::TempDir, tempfile::TempDir) {
        let (main, cx, _, dir, origin) = up_on(cx, files);
        (main, cx, dir, origin)
    }

    type Host = Arc<murdock_core::forge::fake::FakeForge>;

    fn up_on<'a>(
        cx: &'a mut TestAppContext,
        files: &[(&str, &str)],
    ) -> (Entity<Main>, &'a mut VisualTestContext, Host, tempfile::TempDir, tempfile::TempDir) {
        let (main, cx, fake, _, dir) = page_up(cx);
        let origin = tempfile::tempdir().unwrap();
        git(origin.path(), &["init", "-q", "--bare", "-b", "main"]);
        write(dir.path(), files, "The first");
        git(dir.path(), &["remote", "add", "origin", &origin.path().to_string_lossy()]);
        git(dir.path(), &["push", "-q", "-u", "origin", "main"]);
        git(dir.path(), &["fetch", "-q", "origin"]);
        git(dir.path(), &["checkout", "-qb", "work"]);
        write(dir.path(), &[("src/plans.rs", "mine\n"), ("here.rs", "mine\n")], "Mine");
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        main.update(cx, |m, cx| {
            m.settings = None;
            m.switch_tab(None, cx);
            m.rebuild_list();
        });
        cx.run_until_parked();
        (main, cx, fake, dir, origin)
    }

    fn on(repo: usize, file: Option<&str>) -> Option<DetailKey> {
        Some(DetailKey::Repo { repo, file: file.map(str::to_string) })
    }

    fn front(main: &Entity<Main>, cx: &VisualTestContext) -> (Option<DetailKey>, Vec<String>) {
        main.read_with(cx, |m, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("nothing is read") };
            let text = |r: &crate::change::DiffRow| match r {
                crate::change::DiffRow::Line { text, .. } => Some(text.whole().to_string()),
                _ => None,
            };
            (m.reading.detail_key.clone(), c.rows.iter().filter_map(text).collect())
        })
    }

    /// The rows of the tree in front, a folded folder's left out, and the one that is lit.
    fn tree(main: &Entity<Main>, cx: &VisualTestContext) -> (Vec<String>, Option<String>) {
        main.read_with(cx, |m, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("nothing is read") };
            let (page, pane) = (c.repo.as_ref().unwrap(), &m.reading.detail_view.ide.panes[0]);
            let name = |row: usize| page.tree[row].path.to_string();
            let rows = page::shown_rows(&page.tree, pane).into_iter().map(name).collect();
            (rows, c.front_in_repo().map(|p| p.to_string()))
        })
    }

    #[test]
    fn the_page_has_trunk_and_not_what_is_checked_out() {
        as_the_window(|cx| {
            let (main, cx, _dir, _origin) =
                up(cx, &[("README.md", README), ("src/plans.rs", PLANS), ("a.rs", "a\n")]);
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, None));
            let shut = ["src", "README.md", "a.rs"].map(String::from).to_vec();
            assert_eq!(tree(&main, cx), (shut, Some("README.md".into())));
            // Its link, at the line it names.
            cx.update(|_, cx| select::follow("file-here:src/plans.rs#L2", cx));
            cx.run_until_parked();
            let (key, text) = front(&main, cx);
            assert_eq!(key, on(0, Some("src/plans.rs")));
            assert_eq!(text, ["one", "plan two", "three"], "as origin has it");
            let (rows, lit) = tree(&main, cx);
            assert_eq!(lit.as_deref(), Some("src/plans.rs"));
            assert!(rows.contains(&"src/plans.rs".to_string()), "its folder is open: {rows:?}");
            // The tree stays as it was left, and the README goes to the page.
            main.update(cx, |m, cx| m.open_in_repo("README.md".into(), None, cx));
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, None));
            assert_eq!(tree(&main, cx).0, rows);
            // A line of the README is one of its text, and a folder opens where it stands.
            let line = Counted { no: 3, of: Text::Page(None) };
            main.update(cx, |m, cx| m.open_in_repo("README.md".into(), Some(line), cx));
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, Some("README.md")));
        });
    }

    #[test]
    fn a_folder_that_is_linked_opens_where_it_stands() {
        as_the_window(|cx| {
            let (main, cx, _dir, _origin) =
                up(cx, &[("README.md", README), ("src/a/b.rs", "b\n"), ("src/c.rs", "c\n")]);
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            cx.update(|_, cx| select::follow("file-here:src", cx));
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, None), "the page stays");
            assert!(tree(&main, cx).0.contains(&"src/c.rs".to_string()));
        });
    }

    /// Fetched while the page is open: it is what origin has now, the file in front too.
    #[test]
    fn a_trunk_that_moved_is_read_again() {
        as_the_window(|cx| {
            let (main, cx, dir, _origin) = up(cx, &[("src/plans.rs", PLANS), ("a.rs", "a\n")]);
            main.update(cx, |m, cx| m.open_repo(0, Some("src/plans.rs".into()), cx));
            cx.run_until_parked();
            assert_eq!(front(&main, cx).1, ["one", "plan two", "three"]);
            git(dir.path(), &["checkout", "-q", "main"]);
            write(dir.path(), &[("src/plans.rs", "new\n"), ("b.rs", "b\n")], "The second");
            git(dir.path(), &["push", "-q", "origin", "main"]);
            git(dir.path(), &["fetch", "-q", "origin"]);
            main.update(cx, |m, cx| {
                let seen = m.trunk_look().and_then(TrunkLook::look).expect("the clone changed");
                m.trunk_seen(seen, cx);
            });
            cx.run_until_parked();
            assert_eq!(front(&main, cx), (on(0, Some("src/plans.rs")), vec!["new".to_string()]));
            assert!(tree(&main, cx).0.contains(&"b.rs".to_string()));
        });
    }

    #[test]
    fn a_page_gone_back_to_is_read_again_where_trunk_left_its_commit() {
        as_the_window(|cx| {
            let (main, cx, dir, _origin) = up(cx, &[("README.md", README), ("src/plans.rs", PLANS)]);
            let look = |main: &Entity<Main>, cx: &mut VisualTestContext| {
                main.update(cx, |m, cx| {
                    let seen = m.trunk_look().and_then(TrunkLook::look);
                    seen.into_iter().for_each(|seen| m.trunk_seen(seen, cx));
                });
                cx.run_until_parked();
            };
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            main.update(cx, |m, cx| m.open_in_repo("src/plans.rs".into(), None, cx));
            cx.run_until_parked();
            git(dir.path(), &["checkout", "-q", "main"]);
            write(dir.path(), &[("b.rs", "b\n")], "The second");
            git(dir.path(), &["push", "-q", "origin", "main"]);
            git(dir.path(), &["fetch", "-q", "origin"]);
            look(&main, cx);
            assert!(tree(&main, cx).0.contains(&"b.rs".to_string()));
            main.update(cx, |m, cx| m.go_back(false, cx));
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, None));
            look(&main, cx);
            assert!(tree(&main, cx).0.contains(&"b.rs".to_string()));
        });
    }

    #[test]
    fn a_folder_named_from_elsewhere_opens_the_page_with_it_unfolded() {
        as_the_window(|cx| {
            let (main, cx, _dir, _origin) =
                up(cx, &[("README.md", README), ("src/a/b.rs", "b\n"), ("src/c.rs", "c\n")]);
            let open = |path: &str, main: &Entity<Main>, cx: &mut VisualTestContext| {
                main.update_in(cx, |m, window, cx| m.open_repo_at(0, path.into(), None, window, cx));
                cx.run_until_parked();
            };
            open("src", &main, cx);
            assert_eq!(front(&main, cx).0, on(0, None));
            assert!(tree(&main, cx).0.contains(&"src/c.rs".to_string()));
            main.update(cx, |m, cx| m.switch_tab(None, cx));
            open("src/c.rs", &main, cx);
            assert_eq!(front(&main, cx), (on(0, Some("src/c.rs")), vec!["c".to_string()]));
        });
    }

    #[test]
    fn the_tags_made_last_stand_at_the_right_and_lead_to_their_pages() {
        as_the_window(|cx| {
            let (main, cx, dir, _origin) = up(cx, &[("README.md", README)]);
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            assert!(cx.debug_bounds("all-tags").is_none(), "one with none has no group");
            for (n, name) in ["v1", "v2", "v3", "v4"].iter().enumerate() {
                let at = format!("2026-12-0{}T10:00:00Z", n + 1);
                let tag = ["tag", "-a", name, "-m", "It is out", "main"];
                let ran = std::process::Command::new("git")
                    .args(["-c", "user.name=Ann", "-c", "user.email=a@b.c"])
                    .args(tag)
                    .env("GIT_COMMITTER_DATE", at)
                    .current_dir(dir.path())
                    .status()
                    .unwrap();
                assert!(ran.success());
            }
            main.update(cx, |m, cx| {
                m.reading.trunks.get_mut(&0).unwrap().asked = None;
                m.switch_tab(None, cx);
            });
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            let names = main.read_with(cx, |m, _| {
                let here = m.reading.trunks[&0].here.clone().unwrap();
                (here.tags, here.tagged.into_iter().map(|tag| tag.name).collect::<Vec<_>>())
            });
            assert_eq!(names, (4, ["v4", "v3", "v2"].map(String::from).to_vec()));
            let all = cx.debug_bounds("all-tags").expect("View all").center();
            cx.simulate_click(all, gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(main.read_with(cx, |m, _| m.active.is_none() && m.home.list_filter.view == View::Tags));
        });
    }

    /// Left before it was read, and come back to by a tab and by Back.
    #[test]
    fn a_page_left_as_it_was_read_asks_for_what_stands_at_its_right() {
        as_the_window(|cx| {
            let (main, cx, _dir, _origin) = up(cx, &[("README.md", README), ("a.rs", "a\n")]);
            let asked = |main: &Entity<Main>, cx: &VisualTestContext| {
                main.read_with(cx, |m, _| m.reading.trunks.get(&0).is_some_and(|held| held.merged.is_some()))
            };
            main.update(cx, |m, cx| {
                m.open_repo(0, None, cx);
                m.switch_tab(None, cx);
            });
            cx.run_until_parked();
            assert!(!asked(&main, cx));
            main.update(cx, |m, cx| m.switch_tab(Some(0), cx));
            cx.run_until_parked();
            assert!(asked(&main, cx), "by its tab");
            main.update(cx, |m, cx| m.open_in_repo("a.rs".into(), None, cx));
            cx.run_until_parked();
            main.update(cx, |m, cx| {
                m.reading.trunks.get_mut(&0).unwrap().merged = None;
                m.reading.trunks.get_mut(&0).unwrap().asked = None;
                m.go_back(false, cx);
            });
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, None));
            assert!(asked(&main, cx), "by Back");
        });
    }

    #[test]
    fn a_page_opened_over_history_stands_in_front() {
        as_the_window(|cx| {
            let (main, cx, _dir, _origin) = up(cx, &[("README.md", README)]);
            main.update(cx, |m, cx| {
                (m.history.history_tab, m.history.history_view) = (true, true);
                m.open_repo(0, None, cx);
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("trunk-line").is_some());
        });
    }

    /// Other repositories are picked, and one of them has the number this one had.
    #[test]
    fn no_page_is_kept_under_a_number_that_another_repository_may_have() {
        as_the_window(|cx| {
            let (main, cx, _dir, _origin) = up(cx, &[("README.md", README)]);
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            main.update(cx, |m, _| {
                assert!(m.reading.trunks.contains_key(&0));
                let repos = std::mem::take(&mut m.repos.0);
                m.repos_are(repos);
                assert!(m.reading.trunks.is_empty());
            });
        });
    }

    #[test]
    fn a_host_that_does_not_answer_is_not_a_repository_with_nothing_merged() {
        as_the_window(|cx| {
            let (main, cx, host, _dir, _origin) = up_on(cx, &[("a.rs", "a\n")]);
            host.refuse_next("list_prs", 1, "you may not see these");
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            let page = cx.debug_bounds("merged-not-said").is_some();
            let held = main.read_with(cx, |m, _| {
                let held = &m.reading.trunks[&0];
                (held.merged.as_ref().map(Result::is_ok), held.asked.is_some())
            });
            assert_eq!((page, held), (true, (Some(false), false)), "it says so, and may ask again");
        });
    }

    #[test]
    fn with_no_readme_what_merged_last_stands_there() {
        as_the_window(|cx| {
            let (main, cx, _dir, _origin) = up(cx, &[("a.rs", "a\n")]);
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            assert!(cx.debug_bounds("no-readme").is_some() && cx.debug_bounds("trunk-line").is_some());
            assert_eq!(tree(&main, cx).1, None);
        });
    }

    /// From the list: the repository by its name, into it with Tab, a file and its line, and out again.
    #[test]
    fn the_box_looks_inside_a_repository() {
        as_the_window(|cx| {
            let (main, cx, _dir, _origin) = up(cx, &[("README.md", README), ("src/plans.rs", PLANS)]);
            let the_box = if cfg!(target_os = "macos") { "shift-cmd-o" } else { "ctrl-shift-o" };
            let search = if cfg!(target_os = "macos") { "shift-cmd-f" } else { "ctrl-shift-f" };
            let typed = |cx: &mut VisualTestContext, text: &str| {
                cx.simulate_input(text);
                cx.executor().advance_clock(Duration::from_millis(400));
                cx.run_until_parked();
            };
            let presses_enter = |cx: &mut VisualTestContext| {
                cx.simulate_keystrokes("enter");
                cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
            };
            let name = main.read_with(cx, |m, _| m.repos.first().unwrap().session.repo.repo.clone());
            cx.simulate_keystrokes(the_box);
            typed(cx, &name);
            assert!(cx.debug_bounds("palette-keys").is_some());
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            assert!(cx.debug_bounds("palette-inside").is_some(), "Tab goes in");
            typed(cx, "plan");
            assert_eq!(main.read_with(cx, |m, _| m.box_rows()), ["src/plans.rs", "every file: plan 2"]);
            // Backspace on the empty box is out of the repository.
            cx.simulate_keystrokes("backspace backspace backspace backspace");
            cx.run_until_parked();
            assert!(cx.debug_bounds("palette-inside").is_some());
            cx.simulate_keystrokes("backspace");
            cx.run_until_parked();
            assert!(cx.debug_bounds("palette-inside").is_none() && cx.debug_bounds("palette-keys").is_some());
            // Enter on the repository is its page.
            typed(cx, &name);
            presses_enter(cx);
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, None));
            // There the box is inside from the start, and the search of every file is a key away.
            cx.simulate_keystrokes(the_box);
            typed(cx, "plans");
            assert!(cx.debug_bounds("palette-inside").is_some());
            assert_eq!(main.read_with(cx, |m, _| m.box_rows()), ["src/plans.rs", "every file: plans 1"]);
            presses_enter(cx);
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, Some("src/plans.rs")));
            cx.simulate_keystrokes(search);
            typed(cx, "see");
            assert_eq!(main.read_with(cx, |m, _| m.box_rows()), ["README.md:3"]);
            presses_enter(cx);
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, Some("README.md")), "a line of it is one of its text");
        });
    }

    fn at(cx: &mut VisualTestContext, what: &'static str) -> gpui::Bounds<gpui::Pixels> {
        cx.debug_bounds(what).unwrap_or_else(|| panic!("no {what}"))
    }

    fn sized(cx: &mut VisualTestContext, w: f32, h: f32) {
        cx.simulate_resize(gpui::size(px(w), px(h)));
        cx.run_until_parked();
    }

    /// Enough folders that the README is far down.
    fn many() -> Vec<(String, String)> {
        let mut files: Vec<_> =
            (0..60).map(|n| (format!("d{n:02}/a_file.rs"), "one\n".to_string())).collect();
        files.push(("README.md".into(), README.into()));
        files
    }

    fn borrowed(files: &[(String, String)]) -> Vec<(&str, &str)> {
        files.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect()
    }

    /// The law: from the page into a file and out again, the tree keeps its place and its open folders.
    #[test]
    fn leaving_a_file_leaves_the_tree_where_it_was() {
        as_the_window(|cx| {
            let files = many();
            let (main, cx, _dir, _origin) = up(cx, &borrowed(&files));
            sized(cx, 1440., 500.);
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            let down = |main: &Entity<Main>, cx: &VisualTestContext| {
                main.read_with(cx, |m, _| f32::from(-m.reading.trunks[&0].tree.offset().y))
            };
            assert_eq!(down(&main, cx), 0., "the README it has by itself is not gone to");
            main.update(cx, |m, cx| m.open_in_repo("d10".into(), None, cx));
            main.update(cx, |m, cx| {
                m.reading.trunks[&0].tree.set_offset(gpui::point(px(0.), px(-200.)));
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            let (rows, top) = (tree(&main, cx).0, at(cx, "tree-20").top());
            main.update(cx, |m, cx| m.open_in_repo("d10/a_file.rs".into(), None, cx));
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, Some("d10/a_file.rs")));
            assert_eq!((down(&main, cx), at(cx, "tree-20").top()), (200., top), "as the file opens");
            main.update_in(cx, |m, window, cx| m.go_up(window, cx));
            cx.run_until_parked();
            assert_eq!(front(&main, cx).0, on(0, None));
            assert_eq!((tree(&main, cx).0, down(&main, cx), at(cx, "tree-20").top()), (rows, 200., top));
        });
    }

    /// The law: at every width the tree starts where the page and the code do, right under the strip, with nothing
    /// over it, and the way to find a file stands in the strip, in one place however long the path is.
    #[test]
    fn the_tree_starts_at_the_strip_and_a_longer_path_moves_nothing() {
        as_the_window(|cx| {
            let long =
                "src/scheduling/intervals/calendar/recurrence/strategies/the_next_renewal_date_of_one.rs";
            let (main, cx, _dir, _origin) =
                up(cx, &[("README.md", README), (long, "one\n"), ("a.rs", "a\n")]);
            for w in [480., 560., 792., 1440., 2560.] {
                sized(cx, w, 700.);
                let mut stood = Vec::new();
                for file in [None, Some("a.rs"), Some(long)] {
                    main.update(cx, |m, cx| m.open_repo(0, file.map(str::to_string), cx));
                    cx.run_until_parked();
                    let first = at(cx, "tree-0");
                    assert_eq!(first.top(), px(crate::theme::STRIP_H + 4.), "{file:?} at {w}");
                    let find = at(cx, "button find-a-file");
                    assert!(find.bottom() <= px(crate::theme::STRIP_H) && find.right() <= px(w), "{find:?}");
                    if file.is_some() {
                        let path = at(cx, "path-here");
                        assert!(path.right() <= find.left(), "{path:?} on {find:?} at {w}");
                        assert!(at(cx, "repo-way").right() <= path.left());
                        stood.push(find);
                    }
                }
                assert_eq!(stood[0], stood[1], "a longer path at {w}");
            }
        });
    }

    #[test]
    fn the_page_comes_where_its_stripes_stood() {
        as_the_window(|cx| {
            let (main, cx, _dir, _origin) = up(cx, &[("README.md", README)]);
            for w in [792., 1440., 2560.] {
                sized(cx, w, 900.);
                main.update(cx, |m, cx| m.open_repo(0, None, cx));
                cx.run_until_parked();
                let page = ["trunk-line", "readme"].map(|what| at(cx, what).origin);
                let read = main.update(cx, |m, cx| {
                    crate::frames::notify(cx);
                    m.reading.detail.replace(crate::app::Read::new())
                });
                cx.run_until_parked();
                let comes = ["trunk-line-comes", "readme-comes"].map(|what| at(cx, what).origin);
                assert_eq!(comes, page, "at {w}");
                main.update(cx, |m, _| m.reading.detail = read);
            }
        });
    }

    #[test]
    fn a_branch_that_went_is_not_counted() {
        as_the_window(|cx| {
            let (main, cx, dir, _origin) = up(cx, &[("README.md", README)]);
            git(dir.path(), &["branch", "old", "main"]);
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            let look = |main: &Entity<Main>, cx: &mut VisualTestContext| {
                main.update(cx, |m, cx| {
                    let seen = m.trunk_look().and_then(TrunkLook::look);
                    seen.into_iter().for_each(|seen| m.trunk_seen(seen, cx));
                    m.reading.trunks[&0].here.as_ref().unwrap().branches
                })
            };
            let had = look(&main, cx);
            git(dir.path(), &["branch", "-D", "old"]);
            assert_eq!(look(&main, cx), had - 1);
        });
    }

    #[test]
    fn a_repository_with_no_file_says_so_and_offers_no_search() {
        as_the_window(|cx| {
            let (main, cx, dir, _origin) = up(cx, &[("a.rs", "a\n")]);
            git(dir.path(), &["checkout", "-q", "main"]);
            git(dir.path(), &["rm", "-q", "a.rs"]);
            git(dir.path(), &["commit", "-qm", "Nothing"]);
            git(dir.path(), &["push", "-q", "origin", "main"]);
            git(dir.path(), &["fetch", "-q", "origin"]);
            main.update(cx, |m, cx| m.open_repo(0, None, cx));
            cx.run_until_parked();
            assert!(cx.debug_bounds("no-files").is_some());
            assert!(cx.debug_bounds("button find-a-file").is_none());
        });
    }

    /// The branches have their room from the start, beside the line of trunk or under it, and nothing over the README
    /// or in the ways moves as an answer comes.
    #[test]
    fn what_comes_late_moves_nothing_that_is_there() {
        as_the_window(|cx| {
            for (w, beside) in [(1440., true), (792., false)] {
                let (main, cx, dir, _origin) = up(cx, &[("README.md", README)]);
                git(dir.path(), &["tag", "v1", "main"]);
                sized(cx, w, 900.);
                main.update(cx, |m, cx| m.open_repo(0, None, cx));
                cx.run_until_parked();
                let (here, merged) = main.update(cx, |m, cx| {
                    let held = m.reading.trunks.get_mut(&0).unwrap();
                    crate::frames::notify(cx);
                    (held.here.take(), held.merged.replace(Ok(Vec::new())))
                });
                cx.run_until_parked();
                let (trunk, row, readme) = (at(cx, "trunk-line"), at(cx, "repo-branches"), at(cx, "readme"));
                assert!(cx.debug_bounds("all-branches").is_none() && cx.debug_bounds("all-tags").is_none());
                match beside {
                    true => assert!(row.left() >= trunk.right() && row.size.height == px(20.)),
                    false => {
                        assert_eq!(row.top() - trunk.bottom(), px(8.));
                        assert_eq!(readme.top() - row.bottom(), px(20.));
                    }
                }
                main.update(cx, |m, cx| {
                    let held = m.reading.trunks.get_mut(&0).unwrap();
                    (held.here, held.merged, held.cleans) = (here, merged, true);
                    crate::frames::notify(cx);
                });
                cx.run_until_parked();
                assert_eq!(
                    (at(cx, "trunk-line"), at(cx, "repo-branches"), at(cx, "readme")),
                    (trunk, row, readme)
                );
                let (all, clean) = (at(cx, "all-branches"), at(cx, "clean-up"));
                assert!(all.right() < clean.left() && clean.right() <= row.right() + px(0.5));
                cx.simulate_click(all.center(), gpui::Modifiers::none());
                cx.run_until_parked();
                assert!(main.read_with(cx, |m, _| m.at_home() && m.home.list_filter.view == View::Branches));
            }
        });
    }
}
