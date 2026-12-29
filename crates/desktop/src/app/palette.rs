use super::{Load, Main, OrGone, Pane};
use crate::off::Off;
use crate::typo::{Role, Size, Typeset};
use crate::{
    field::{Completion, InputEvent, TextField},
    find::{Opt, Opts},
    icon::Icon,
    session::Session,
    theme::Theme,
    ui::{Modal, raised},
};
use gpui::prelude::*;
use gpui::{
    ClickEvent, Context, Div, Entity, SharedString, Stateful, StyledText, Subscription, Window, div, px,
    relative,
};
use murdock_core::fuzzy::{Field, Fit, Query, keep_sure, rank};
use murdock_core::git::grep::{self, Grep, Stop};
use murdock_core::link::{self, Link, Which};
use murdock_core::{forge::url::parse_pr_url, stack::BranchInfo};
use std::ops::Range;
use std::sync::Arc;

use std::time::SystemTime;

use gpui::ScrollHandle;
use murdock_kit::list::{self, List, Step};

use super::diff::{Counted, Text};
use super::selector::Repository;
use crate::icon;

const SCRIM: f32 = 0.35;
const WIDTH: f32 = 576.;
const MAX_H: f32 = 420.;
const ROW_H: f32 = 32.;
const CHANGES_SHOWN: usize = 60;

pub(super) struct Palette {
    input: Entity<TextField>,
    _events: Subscription,
    pool: Arc<Pool>,
    local: Vec<(usize, BranchInfo)>,
    stale: bool,
    clip: Option<String>,
    rows: Vec<Row>,
    says: &'static str,
    pub(super) selected: usize,
    scroll: ScrollHandle,
    generation: usize,
    asked: usize,
    enter: Enter,
    level: Level,
    editor: EditorAt,
    files: Option<FileSearch>,
    paths: Arc<Vec<Listed>>,
    listed: bool,
    inside: Option<Inside>,
    /// The hosts were asked for their repositories. They may have none, and are not asked again.
    directory_read: bool,
    /// Tab was pressed last, not Enter.
    goes_in: bool,
    /// More was found than is listed.
    capped: bool,
}

/// The repository the box looks in, at its trunk as origin has it.
#[derive(Clone)]
struct Inside {
    repo: usize,
    /// Not known until its files are listed.
    at: Option<String>,
    /// The search that counts the lines.
    count: Stop,
}

impl Drop for Palette {
    fn drop(&mut self) {
        if let Some(files) = &self.files {
            files.git.stop();
        }
        if let Some(inside) = &self.inside {
            inside.count.stop();
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Enter {
    waits: bool,
    listing: bool,
    moved: bool,
    pressed: bool,
}

impl Enter {
    fn typed(&mut self) {
        *self = Enter { listing: self.listing, ..Enter::default() };
    }

    fn moved(&mut self) {
        (self.moved, self.pressed) = (true, false);
    }

    fn press(&mut self, typed: bool) -> bool {
        self.pressed = !self.moved && (self.waits || self.listing && typed);
        !self.pressed
    }

    fn landed(&mut self, typed: bool) -> bool {
        self.waits = false;
        self.pressed && self.press(typed)
    }
}

#[derive(Default)]
struct Pool {
    repos: Vec<(String, Repository)>,
    changes: Vec<Change>,
}

struct Change {
    repo: usize,
    name: String,
    id: String,
    info: BranchInfo,
}

impl Change {
    fn fields(&self) -> [Field<'_>; 5] {
        [
            Field::Text(&self.info.title),
            Field::Text(&self.info.branch),
            Field::Text(&self.id),
            Field::Aside(&self.info.subject),
            Field::Aside(&self.name),
        ]
    }
}

#[derive(Clone)]
struct Row {
    item: Item,
    lit: Vec<Vec<Range<usize>>>,
}

impl From<Item> for Row {
    fn from(item: Item) -> Self {
        Row { item, lit: Vec::new() }
    }
}

#[derive(Default)]
struct Answer {
    rows: Vec<Row>,
    selected: usize,
    capped: bool,
    bad_regex: bool,
}

impl Answer {
    fn of(rows: Vec<Row>) -> Self {
        Answer { rows, ..Answer::default() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Base,
    Open,
    Inside,
    Search,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorAt {
    NoChange,
    Elsewhere,
    Full,
}

pub(super) struct FileSearch {
    session: Arc<Session>,
    branch: Option<String>,
    rev: Option<String>,
    opts: Opts,
    git: Stop,
}

const SAY_SEARCHING: std::time::Duration = std::time::Duration::from_millis(250);
const FILES_SHOWN: usize = 100;
const FILES_BESIDE: usize = 12;
const HITS_SHOWN: usize = 200;
/// So many that the search after them is in sight.
const FILES_INSIDE: usize = 8;
const COUNT_PAUSE: std::time::Duration = std::time::Duration::from_millis(150);

#[derive(Clone)]
pub(super) enum Item {
    Link {
        text: String,
        repo: String,
        which: Which,
        clipboard: bool,
    },
    Repo(Repository),
    Change {
        repo: usize,
        info: Box<BranchInfo>,
    },
    Hit(grep::Hit, Text),
    OpenFile,
    File {
        path: SharedString,
        line: Option<u32>,
    },
    /// Search every file for it. The lines that have it, once they are counted, and whether there are more.
    EveryFile {
        typed: String,
        lines: Option<(usize, bool)>,
    },
    Feedback(murdock_core::reports::issue::Of),
    About,
}

impl Item {
    fn group(&self) -> &'static str {
        match self {
            Item::Link { .. } => "Link",
            Item::Repo(_) => "Repositories",
            Item::Change { .. } => "Pull requests and branches",
            Item::Hit(h, _) if h.other => "Written another way",
            Item::Hit(..) => "In files",
            Item::OpenFile => "This change",
            Item::File { .. } | Item::EveryFile { .. } => "Files",
            Item::Feedback(_) | Item::About => murdock_core::brand::NAME,
        }
    }

    fn is(&self, other: &Item) -> bool {
        match (self, other) {
            (Item::Repo(a), Item::Repo(b)) => a.repo.same(&b.repo),
            (Item::Change { repo: a, info: i }, Item::Change { repo: b, info: j }) => {
                let id = |i: &BranchInfo| i.pr.as_ref().map(|pr| pr.id);
                a == b && i.branch == j.branch && id(i) == id(j)
            }
            (Item::File { path: a, .. }, Item::File { path: b, .. }) => a == b,
            (Item::Hit(a, _), Item::Hit(b, _)) => a.path == b.path && a.line == b.line,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    path: SharedString,
    after: usize,
    here: bool,
}

fn in_order(
    read: Vec<SharedString>,
    own: Vec<SharedString>,
    here: Option<SharedString>,
    all: &[SharedString],
) -> Vec<Listed> {
    let others = read.len() + 1;
    let read = read.into_iter().enumerate().filter(|(_, p)| Some(p) != here.as_ref());
    let own =
        own.into_iter().filter(|p| Some(p) != here.as_ref()).chain(here.clone()).map(|p| (others - 1, p));
    let all = all.iter().map(|p| (others, p.clone()));
    let mut held = std::collections::HashSet::new();
    let listed = read.chain(own).chain(all).filter(|(_, p)| held.insert(p.clone()));
    listed.map(|(after, path)| Listed { here: Some(&path) == here.as_ref(), path, after }).collect()
}

fn at_line(typed: &str) -> (&str, Option<u32>) {
    let number = |s: &str| s.parse::<u32>().ok().filter(|n| *n > 0);
    let split = |s: &'_ str| s.rsplit_once(':').and_then(|(name, n)| Some((name.len(), number(n)?)));
    let typed = typed.trim().trim_end_matches(':');
    let Some((name, last)) = split(typed) else { return (typed, None) };
    let (name, line) = split(&typed[..name]).unwrap_or((name, last));
    (&typed[..name], Some(line))
}

fn files_fit(paths: &[Listed], typed: &str, max: usize) -> Vec<(Fit, Row)> {
    let (name, line) = at_line(typed);
    let query = Query::new(name);
    let found = match (query.is_empty(), line) {
        (true, Some(_)) => {
            paths.iter().position(|f| f.here).map(|ix| (ix, Fit::default())).into_iter().collect()
        }
        _ => rank(&query, paths, max, |r, f| Some(r.fit(&[Field::Path(&f.path)])?.after(f.after))),
    };
    let row = |path: &SharedString| Row {
        lit: query.lit(&[Field::Path(path)]),
        item: Item::File { path: path.clone(), line },
    };
    found.into_iter().map(|(ix, fit)| (fit, row(&paths[ix].path))).collect()
}

fn files_found(paths: &[Listed], typed: &str) -> Answer {
    first_files(paths, typed, FILES_SHOWN)
}

fn first_files(paths: &[Listed], typed: &str, most: usize) -> Answer {
    let mut rows: Vec<Row> = files_fit(paths, typed, most + 1).into_iter().map(|(_, row)| row).collect();
    let capped = rows.len() > most;
    rows.truncate(most);
    Answer { capped, ..Answer::of(rows) }
}

/// What is typed inside a repository: its files, then the search of every one of them.
fn found_inside(paths: &[Listed], typed: &str) -> Answer {
    let mut found = first_files(paths, typed, FILES_INSIDE);
    found.rows.push(Item::EveryFile { typed: typed.trim().to_string(), lines: None }.into());
    found
}

fn with_commands(mut rows: Vec<Row>, typed: &str, query: &Query, editor: EditorAt) -> Vec<Row> {
    if editor != EditorAt::NoChange {
        match "open file".starts_with(&typed.trim().to_lowercase()) {
            true => rows.insert(0, Item::OpenFile.into()),
            false if query.held_by(&["Open file"]) => rows.push(Item::OpenFile.into()),
            false => {}
        }
    }
    if crate::reports::issues().is_some() {
        let said = murdock_core::reports::issue::Of::ALL.into_iter();
        rows.extend(
            said.filter(|of| query.held_by(&[of.says(), "send feedback"]))
                .map(|of| Item::Feedback(of).into()),
        );
    }
    if query.held_by(&[&super::about::title(), "version commit build"]) {
        rows.push(Item::About.into());
    }
    rows
}

/// The repository and the pull request that `text` is a link to, the host's own or ours in either form.
fn linked(text: &str) -> Option<(String, Which)> {
    let Some(ours) = link::pasted(text) else {
        return parse_pr_url(text).map(|(repo, id)| (repo.full_name(), Which::Number(id)));
    };
    match link::parse(&ours) {
        Ok(Link::Pr { at, which }) if at.repo.is_local() => Some((at.repo.repo, which)),
        Ok(Link::Pr { at, which }) => Some((at.repo.full_name(), which)),
        _ => None,
    }
}

impl Palette {
    pub(super) fn list_changed(&mut self) {
        self.stale = true;
    }

    fn unsearched(&self, typed: &str) -> Answer {
        if let Some((repo, which)) = linked(typed) {
            let text = typed.trim().to_string();
            return Answer::of(vec![Item::Link { text, repo, which, clipboard: false }.into()]);
        }
        let clip = self.clip.as_ref().and_then(|text| Some((text.clone(), linked(text)?)));
        let has_link = clip.is_some();
        let link = clip.map(|(text, (repo, which))| Item::Link { text, repo, which, clipboard: true }.into());
        let repos = self.pool.repos.iter().map(|(_, r)| Item::Repo(r.clone()).into());
        let mut rows: Vec<Row> = link.into_iter().chain(repos).collect();
        let mut selected = 0;
        if self.editor != EditorAt::NoChange {
            rows.insert(0, Item::OpenFile.into());
            let editor = self.editor == EditorAt::Full;
            selected = usize::from(rows.len() > 1 && (has_link || !editor));
        }
        Answer { selected, ..Answer::of(rows) }
    }
}

impl Pool {
    fn found(&self, typed: &str, files: &[Listed]) -> Vec<Row> {
        let query = Query::new(typed);
        let query = &query;
        let all: Vec<_> = self.repos.iter().enumerate().collect();
        let mut repos =
            rank(query, &all, all.len(), |r, (ix, (n, _))| Some(r.fit(&[Field::Path(n)])?.after(*ix)));
        let mut changes = rank(query, &self.changes, CHANGES_SHOWN, |r, c| r.fit(&c.fields()));
        keep_sure(&mut [&mut repos, &mut changes]);
        let mut paths = match at_line(typed) {
            ("", None) => Vec::new(),
            _ => files_fit(files, typed, FILES_BESIDE),
        };
        if [&repos, &changes].iter().any(|l| l.iter().any(|(_, f)| f.sure())) {
            paths.retain(|(f, _)| f.sure());
        }
        let repo = |(name, r): &(String, Repository)| Row {
            item: Item::Repo(r.clone()),
            lit: query.lit(&[Field::Path(name)]),
        };
        let change = |c: &Change| Row {
            item: Item::Change { repo: c.repo, info: Box::new(c.info.clone()) },
            lit: query.lit(&c.fields()),
        };
        let repos = repos.iter().map(|(ix, f)| (*f, repo(&self.repos[*ix])));
        let changes = changes.iter().map(|(ix, f)| (*f, change(&self.changes[*ix])));
        let mut groups: [Vec<(Fit, Row)>; 3] = [repos.collect(), changes.collect(), paths];
        groups.sort_by_key(|g| g.first().map(|(f, _)| (!f.whole(), !f.sure())));
        groups.into_iter().flatten().map(|(_, row)| row).collect()
    }
}

pub(super) fn by_recency<T>(entries: &mut [(T, Option<SystemTime>)]) {
    entries.sort_by_key(|a| std::cmp::Reverse(a.1));
}

impl FileSearch {
    fn look(&mut self, query: String) -> impl FnOnce() -> Answer + Send + 'static {
        self.git.stop();
        self.git = Stop::default();
        let how = Grep { case: self.opts.case, word: self.opts.word, regex: self.opts.regex };
        let (session, branch, rev) = (self.session.clone(), self.branch.clone(), self.rev.clone());
        let stop = self.git.clone();
        move || {
            let git = match branch.as_deref() {
                Some(b) => session.git_for(b),
                None if rev.is_some() => session.trunk_git(),
                None => session.git().cloned(),
            };
            let found = git.and_then(|git| {
                let on_disk = Text::Disk(git.root().to_path_buf());
                let look = |rev: Option<&str>| git.grep_text(&query, how, rev, HITS_SHOWN + 1, &stop);
                let of_page = |rev: String| Some((look(Some(&rev)).ok()?, Text::Page(Some(rev))));
                rev.and_then(of_page).map_or_else(|| Ok((look(None)?, on_disk)), Ok)
            });
            let bad_regex = how.regex && found.is_err();
            let (mut hits, of) = found.unwrap_or_else(|_| (Vec::new(), Text::Page(None)));
            let capped = hits.len() > HITS_SHOWN;
            hits.truncate(HITS_SHOWN);
            let rows = hits.into_iter().map(|h| Item::Hit(h, of.clone()).into()).collect();
            Answer { rows, capped, bad_regex, ..Answer::default() }
        }
    }
}

impl Main {
    pub(super) fn search_toggle(&mut self, opt: Opt, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.window.palette.as_mut() else { return };
        let Some(files) = p.files.as_mut() else { return };
        files.opts.flip(opt);
        window.focus(&p.input.read(cx).focus_handle.clone(), cx);
        self.palette_look(false, window, cx);
    }

    pub(super) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let level = match &self.window.palette {
            Some(p) if p.level == Level::Base => return self.close_palette(cx),
            Some(p) if p.level == Level::Inside => Level::Base,
            None if self.front_on_repo().is_some() => return self.find_in_repo(window, cx),
            Some(p) if p.level == Level::Open => Level::Base,
            _ if self.editor_at() == EditorAt::Full => Level::Open,
            _ => Level::Base,
        };
        self.raise_palette(level, window, cx);
    }

    pub(super) fn toggle_file_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window.palette.as_ref().is_some_and(|p| p.level == Level::Search) {
            self.close_palette(cx);
            return;
        }
        if let Some(p) = self.window.palette.as_ref().filter(|p| p.level == Level::Inside) {
            let (inside, typed) = (p.inside.clone(), p.input.read(cx).text(cx).to_string());
            return self.raise_palette_in(Level::Search, inside, &typed, window, cx);
        }
        if let Some(inside) = self.inside_front() {
            return self.raise_palette_in(Level::Search, Some(inside), "", window, cx);
        }
        let shown = self.editor_at() == EditorAt::Full;
        if shown || (self.detail_session().is_some() && self.code_to_search()) {
            return self.raise_palette(Level::Search, window, cx);
        }
        self.say("Nothing to search here");
        crate::frames::notify(cx);
    }

    /// The box, inside the repository whose page is in front.
    pub(super) fn find_in_repo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.inside_front();
        self.raise_palette_in(Level::Inside, inside, "", window, cx);
    }

    fn front_on_repo(&self) -> Option<usize> {
        self.reading.on_repo().filter(|_| !self.covered())
    }

    fn inside_front(&self) -> Option<Inside> {
        let repo = self.front_on_repo()?;
        let at = self.reading.trunks.get(&repo).map(|held| held.page.at.sha.clone());
        Some(Inside { repo, at, count: Stop::default() })
    }

    fn editor_at(&self) -> EditorAt {
        // The box looks into a repository by its name, whatever stands under it.
        if self.reading.on_repo().is_some() {
            return EditorAt::NoChange;
        }
        let change = matches!(self.reading.detail(), Some(Load::Ready(_))) && self.detail_session().is_some();
        if !change || self.covered() {
            return EditorAt::NoChange;
        }
        match self.reading.pane {
            Pane::Files => EditorAt::Full,
            _ => EditorAt::Elsewhere,
        }
    }

    #[cfg(test)]
    pub(super) fn files_to_go_to(&self) -> Vec<String> {
        let listed = self.window.palette.iter().flat_map(|p| p.paths.iter());
        listed.map(|l| l.path.to_string()).collect()
    }

    fn raise_palette(&mut self, level: Level, window: &mut Window, cx: &mut Context<Self>) {
        self.raise_palette_in(level, None, "", window, cx)
    }

    fn raise_palette_in(
        &mut self,
        level: Level,
        inside: Option<Inside>,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        tracing::info!(target: "murdock::ui", "palette: {level:?}");
        let files = match level {
            Level::Search if let Some(inside) = &inside => {
                let (Some(session), Some(at)) = (self.repos.session(inside.repo), inside.at.clone()) else {
                    return;
                };
                let (opts, git) = (Opts::default(), Stop::default());
                Some(FileSearch { session, branch: None, rev: Some(at), opts, git })
            }
            Level::Search => {
                let (Some(Load::Ready(c)), Some(session)) = (self.reading.detail(), self.detail_session())
                else {
                    return;
                };
                let (branch, rev) = (self.page_branch(), c.source.as_ref().and_then(|s| s.rev.clone()));
                Some(FileSearch { session, branch, rev, opts: Opts::default(), git: Stop::default() })
            }
            _ => None,
        };
        let change = self.editor_at() != EditorAt::NoChange;
        let kept = self.window.palette.as_ref().filter(|p| p.listed && p.inside.is_none());
        let kept = kept.filter(|_| inside.is_none()).map(|p| p.paths.clone());
        let input = cx.new(|cx| {
            let mut field = TextField::new(
                match level {
                    Level::Base if change => "Search repositories, pull requests, branches and files",
                    Level::Base => "Search repositories, pull requests and branches",
                    Level::Open | Level::Inside => "Search files by name",
                    Level::Search => "Search every file",
                },
                cx,
            )
            .single_line()
            .goes_in()
            .bare();
            field.set_completing(true);
            if !typed.is_empty() {
                field.set_text(typed, cx);
            }
            field
        });
        let events = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Changed => this.palette_look(false, window, cx),
            InputEvent::Complete(Completion::Move(step)) => this.window.palette_move(*step, cx),
            InputEvent::Complete(Completion::Accept) | InputEvent::Submit => {
                this.palette_pressed(false, window, cx)
            }
            InputEvent::Complete(Completion::Inside) => this.palette_pressed(true, window, cx),
            InputEvent::Complete(Completion::Dismiss) | InputEvent::Cancel => this.close_palette(cx),
            InputEvent::Complete(Completion::Erase) => {
                let Some(p) = this.window.palette.as_ref() else { return };
                match (p.level, p.inside.clone()) {
                    (Level::Search, Some(inside)) => {
                        this.raise_palette_in(Level::Inside, Some(inside), "", window, cx)
                    }
                    (Level::Open | Level::Inside, _) => this.raise_palette(Level::Base, window, cx),
                    _ => {}
                }
            }
        });
        window.focus(&input.read(cx).focus_handle.clone(), cx);
        let clip = (level == Level::Base)
            .then(|| cx.read_from_clipboard())
            .flatten()
            .and_then(|item| item.text())
            .filter(|text| linked(text).is_some())
            .map(|text| text.trim().to_string());
        self.window.palette_generation += 1;
        let generation = self.window.palette_generation;
        self.window.palette = Some(Palette {
            input,
            _events: events,
            level,
            editor: self.editor_at(),
            pool: Arc::default(),
            local: Vec::new(),
            stale: true,
            clip,
            rows: Vec::new(),
            capped: false,
            says: match level {
                Level::Search => "Type to search every file",
                Level::Open | Level::Inside => "Reading the files…",
                Level::Base => "Nothing matches",
            },
            selected: 0,
            scroll: ScrollHandle::new(),
            generation,
            asked: 0,
            enter: Enter::default(),
            files,
            paths: kept.clone().unwrap_or_default(),
            listed: kept.is_some(),
            inside,
            goes_in: false,
            directory_read: false,
        });
        match level {
            Level::Base => {
                self.read_palette_branches(generation, window, cx);
                if change {
                    self.read_palette_files(generation, window, cx);
                }
                self.ask_pictures_of((0..self.repos.len()).collect(), cx);
            }
            Level::Open if kept.is_none() => self.read_palette_files(generation, window, cx),
            Level::Open => {}
            Level::Inside => self.read_palette_inside(generation, window, cx),
            Level::Search => {}
        }
        self.palette_look(false, window, cx);
    }

    fn palette_look(&mut self, landed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.window.palette.as_ref().filter(|p| p.stale && p.level == Level::Base) {
            let changes = self.palette_changes(&p.local);
            let repos = self.palette_repos();
            if let Some(p) = self.window.palette.as_mut() {
                p.stale = false;
                p.pool = Arc::new(Pool { repos, changes });
            }
        }
        let Some(p) = self.window.palette.as_mut() else { return };
        if !landed {
            p.enter.typed();
        }
        let typed = p.input.read(cx).text(cx).to_string();
        p.asked += 1;
        let asked = (p.generation, p.asked);
        let empty = typed.trim().is_empty();
        let query = Query::new(&typed);
        let (mut searches, mut directory) = (false, false);
        type Look = Box<dyn FnOnce() -> Answer + Send>;
        let look: Look = match (p.level, &mut p.files) {
            (Level::Base, _) if empty || linked(&typed).is_some() => {
                let answer = p.unsearched(&typed);
                return self.palette_found(asked, answer, landed, window, cx);
            }
            (Level::Base, _) => {
                directory = self.catalog.directory.is_empty()
                    && !self.catalog.directory_loading
                    && !std::mem::replace(&mut p.directory_read, true);
                let (pool, paths, editor) = (p.pool.clone(), p.paths.clone(), p.editor);
                Box::new(move || {
                    let rows = pool.found(&typed, &paths);
                    Answer::of(with_commands(rows, &typed, &query, editor))
                })
            }
            (Level::Open, _) if query.is_empty() => {
                let answer = files_found(&p.paths, "");
                return self.palette_found(asked, answer, landed, window, cx);
            }
            (Level::Open, _) => {
                let paths = p.paths.clone();
                Box::new(move || files_found(&paths, &typed))
            }
            (Level::Inside, _) if query.is_empty() => {
                if let Some(inside) = &p.inside {
                    inside.count.stop();
                }
                let answer = files_found(&p.paths, "");
                return self.palette_found(asked, answer, landed, window, cx);
            }
            (Level::Inside, _) => {
                let paths = p.paths.clone();
                self.count_lines(asked, typed.clone(), cx);
                Box::new(move || found_inside(&paths, &typed))
            }
            (Level::Search, Some(files)) if empty => {
                files.git.stop();
                p.says = "Type to search every file";
                return self.palette_found(asked, Answer::default(), landed, window, cx);
            }
            (Level::Search, Some(files)) => {
                searches = true;
                Box::new(files.look(typed))
            }
            (Level::Search, None) => return,
        };
        let Some(p) = self.window.palette.as_mut() else { return };
        p.enter.waits = true;
        if directory {
            self.palette_directory(window, cx);
        }
        if searches {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAY_SEARCHING).await;
                this.update(cx, |this, cx| this.window.palette_searches(asked, cx)).or_gone();
            })
            .detach();
        }
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_executor().off(look).await;
            this.update_in(cx, |this, window, cx| this.palette_found(asked, answer, landed, window, cx))
                .or_gone();
        })
        .detach();
    }

    fn palette_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_directory(cx);
        let generation = self.window.palette_generation;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                let Ok(reading) = this.update(cx, |this, _| this.catalog.directory_loading) else { return };
                if !reading {
                    break;
                }
            }
            this.update_in(cx, |this, window, cx| {
                let Some(p) = this.window.palette.as_mut().filter(|p| p.generation == generation) else {
                    return;
                };
                p.stale = true;
                this.palette_look(true, window, cx);
            })
            .or_gone();
        })
        .detach();
    }

    fn palette_found(
        &mut self,
        asked: (usize, usize),
        answer: Answer,
        landed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.window.palette.as_mut().filter(|p| (p.generation, p.asked) == asked) else {
            return;
        };
        let typed = !p.input.read(cx).text(cx).trim().is_empty();
        p.says = match p.level {
            _ if answer.bad_regex => "Bad regex",
            Level::Search if !typed => p.says,
            Level::Open | Level::Inside if p.enter.listing => p.says,
            _ => "Nothing matches",
        };
        p.capped = answer.capped;
        let lit = p.rows.get(p.selected).filter(|_| p.enter.moved).map(|r| r.item.clone());
        let counted = p.rows.iter().find_map(|row| match &row.item {
            Item::EveryFile { typed, lines: Some(lines) } => Some((typed.clone(), *lines)),
            _ => None,
        });
        p.rows = answer.rows;
        // The files were listed again under what is typed: its lines are counted already.
        if let Some((typed, lines)) = counted {
            p.lay_count(&typed, lines);
        }
        let still = lit.and_then(|lit| p.rows.iter().position(|r| r.item.is(&lit)));
        p.enter.moved = still.is_some();
        let was = std::mem::replace(&mut p.selected, still.unwrap_or(answer.selected));
        if !landed || p.selected != was {
            p.scroll.scroll_to_item(p.selected);
        }
        let take = p.enter.landed(typed);
        crate::frames::notify(cx);
        // Taken once this update is done: what it opens may look again and land here.
        if take {
            cx.defer_in(window, |this, window, cx| this.palette_accept(window, cx));
        }
    }

    /// How many lines have what is typed, once nothing more is typed for a moment.
    fn count_lines(&mut self, asked: (usize, usize), typed: String, cx: &mut Context<Self>) {
        let Some(inside) = self.window.palette.as_mut().and_then(|p| p.inside.as_mut()) else { return };
        inside.count.stop();
        inside.count = Stop::default();
        let (stop, at, typed) = (inside.count.clone(), inside.at.clone(), typed.trim().to_string());
        let (Some(session), Some(at)) = (self.repos.session(inside.repo), at) else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COUNT_PAUSE).await;
            let still = |p: &Palette| (p.generation, p.asked) == asked;
            let wanted = this.read_with(cx, |this, _| this.window.palette.as_ref().is_some_and(still));
            if !wanted.unwrap_or_default() {
                return;
            }
            let looked = typed.clone();
            let hits = cx.background_executor().off(move || {
                let how = Grep { case: false, word: false, regex: false };
                session.trunk_git()?.grep_text(&looked, how, Some(&at), HITS_SHOWN + 1, &stop)
            });
            let Ok(hits) = hits.await else { return };
            this.update(cx, |this, cx| {
                if let Some(p) = this.window.palette.as_mut().filter(|p| still(p)) {
                    p.lay_count(&typed, (hits.len().min(HITS_SHOWN), hits.len() > HITS_SHOWN));
                    crate::frames::notify(cx);
                }
            })
            .or_gone();
        })
        .detach();
    }

    /// The files of the repository the box is in, as its trunk is on origin now.
    fn read_palette_inside(&mut self, generation: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.window.palette.as_mut() else { return };
        let Some(repo) = p.inside.as_ref().map(|inside| inside.repo) else { return };
        p.enter.listing = true;
        let Some(session) = self.repos.session(repo) else { return };
        let held = self.reading.trunks.get(&repo).map(|held| held.page.clone());
        // The page in front is searched as it is read.
        let front = self.front_on_repo() == Some(repo);
        let here = self.reading.front().filter(|_| front).and_then(|(c, _)| c.front_in_repo());
        cx.spawn_in(window, async move |this, cx| {
            let listed = cx.background_executor().off(move || {
                let at = match &held {
                    Some(held) if front => held.at.clone(),
                    _ => session.trunk_at()?,
                };
                let all = match held.filter(|held| held.at == at) {
                    Some(held) => held.paths.clone(),
                    None => {
                        let all = session.trunk_git()?.list_files(Some(&at.sha))?;
                        Arc::new(all.into_iter().map(SharedString::from).collect())
                    }
                };
                anyhow::Ok((at.sha, in_order(Vec::new(), Vec::new(), here, &all)))
            });
            let listed = listed.await;
            this.update_in(cx, |this, window, cx| {
                let Some(p) = this.window.palette.as_mut().filter(|p| p.generation == generation) else {
                    return;
                };
                p.enter.listing = false;
                match listed {
                    Ok((at, paths)) => {
                        p.paths = Arc::new(paths);
                        if let Some(inside) = &mut p.inside {
                            inside.at = Some(at);
                        }
                    }
                    Err(e) => this.fail(format!("listing the repository failed: {e:#}")),
                }
                this.palette_look(true, window, cx);
            })
            .or_gone();
        })
        .detach();
    }

    fn read_palette_files(&mut self, generation: usize, window: &mut Window, cx: &mut Context<Self>) {
        let full = self.editor_at() == EditorAt::Full;
        let Some((c, view)) = self.reading.front() else { return };
        let own: Vec<SharedString> = c.file_list.iter().map(|f| f.path.clone()).collect();
        let read = view.read_files(c);
        let here = read.first().filter(|_| full).cloned();
        let listed = c.browse.repo.clone();
        let rev = c.source.as_ref().and_then(|s| s.rev.clone());
        let Some(git) = self.page_git() else { return };
        let (head, key) = (rev.clone(), self.reading.detail_key.clone());
        if let Some(p) = self.window.palette.as_mut() {
            p.paths = Arc::new(in_order(read.clone(), own.clone(), here.clone(), &[]));
            p.enter.listing = p.level == Level::Open;
        }
        cx.spawn_in(window, async move |this, cx| {
            let listed = cx
                .background_executor()
                .off(move || {
                    let all = match listed {
                        Some(all) => all,
                        None => {
                            let all = git()?.list_files(rev.as_deref())?;
                            Arc::new(all.into_iter().map(SharedString::from).collect())
                        }
                    };
                    anyhow::Ok((in_order(read, own, here, &all), all))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let Some(p) = this.window.palette.as_mut().filter(|p| p.generation == generation) else {
                    return;
                };
                p.enter.listing = false;
                match listed {
                    Ok((paths, all)) => {
                        (p.paths, p.listed) = (Arc::new(paths), true);
                        let same = this.reading.detail_key == key && head.is_some();
                        if let Some((c, _)) = this.reading.front_mut().filter(|_| same)
                            && c.source.as_ref().and_then(|s| s.rev.as_ref()) == head.as_ref()
                        {
                            c.browse.repo.get_or_insert(all);
                        }
                    }
                    Err(e) if p.level == Level::Base => {
                        tracing::warn!(target: "murdock::ui", "listing files: {e:#}")
                    }
                    Err(e) => this.fail(format!("listing the repository failed: {e:#}")),
                }
                this.palette_look(true, window, cx);
            })
            .or_gone();
        })
        .detach();
    }

    pub(super) fn close_palette(&mut self, cx: &mut Context<Self>) {
        if self.window.palette.take().is_none() {
            return;
        }
        crate::frames::notify(cx);
    }

    fn read_palette_branches(&mut self, generation: usize, window: &mut Window, cx: &mut Context<Self>) {
        let sessions: Vec<(usize, Arc<Session>)> =
            self.repos.iter().enumerate().map(|(ix, r)| (ix, r.session.clone())).collect();
        cx.spawn_in(window, async move |this, cx| {
            let local = cx
                .background_executor()
                .off(move || {
                    let mut out = Vec::new();
                    for (ix, session) in sessions {
                        let Ok(git) = session.git() else { continue };
                        let read = murdock_core::stack::Store::load(git)
                            .and_then(|store| murdock_core::stack::local_branches(git, &store));
                        out.extend(read.unwrap_or_default().into_iter().map(|info| (ix, info)));
                    }
                    out
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let up = this.window.palette.as_mut();
                let Some(p) = up.filter(|p| p.generation == generation) else { return };
                (p.local, p.stale) = (local, true);
                this.palette_look(true, window, cx);
            })
            .or_gone();
        })
        .detach();
    }

    fn palette_repos(&self) -> Vec<(String, Repository)> {
        let opened = crate::recent::opened();
        let mut repos: Vec<_> = self
            .repositories()
            .into_iter()
            .map(|entry| {
                let opened_at = opened.iter().find(|(r, _)| r.same(&entry.repo)).map(|(_, at)| *at);
                let worked = entry.session.and_then(|ix| self.repos[ix].session.worked_at());
                ((entry.repo.full_name(), entry), worked.max(opened_at))
            })
            .collect();
        by_recency(&mut repos);
        repos.into_iter().map(|(r, _)| r).collect()
    }

    fn palette_changes(&self, local: &[(usize, BranchInfo)]) -> Vec<Change> {
        let mut changes: Vec<(usize, BranchInfo)> = self
            .found()
            .into_iter()
            .filter_map(|(ix, infos)| Some((ix, infos.ok()?)))
            .flat_map(|(ix, infos)| infos.into_iter().map(move |info| (ix, info)))
            .collect();
        let held: std::collections::HashSet<(usize, &str)> =
            changes.iter().map(|(ix, i)| (*ix, i.branch.as_str())).collect();
        let more: Vec<_> =
            local.iter().filter(|(ix, l)| !held.contains(&(*ix, l.branch.as_str()))).cloned().collect();
        changes.extend(more);
        changes.sort_by(|a, b| b.1.updated.cmp(&a.1.updated));
        changes
            .into_iter()
            .map(|(repo, info)| Change {
                repo,
                name: self.repos[repo].session.repo.full_name(),
                id: info.pr.as_ref().map(|pr| format!("#{}", pr.id)).unwrap_or_default(),
                info,
            })
            .collect()
    }

    fn palette_pressed(&mut self, goes_in: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.window.palette.as_mut() {
            p.goes_in = goes_in;
        }
        self.palette_accept(window, cx)
    }

    fn palette_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.window.palette.as_mut() else { return };
        let typed = !p.input.read(cx).text(cx).trim().is_empty();
        if !p.enter.press(typed) {
            return;
        }
        if let Some(row) = p.rows.get(p.selected) {
            let item = row.item.clone();
            if let (true, Item::Repo(entry)) = (p.goes_in, &item) {
                // One that is not opened has no files here.
                let Some(repo) = entry.session else { return };
                let inside = Inside { repo, at: None, count: Stop::default() };
                return self.raise_palette_in(Level::Inside, Some(inside), "", window, cx);
            }
            self.palette_take(item, window, cx);
        }
    }

    fn palette_take(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        if let Item::OpenFile = item {
            return self.raise_palette(Level::Open, window, cx);
        }
        let inside = self.window.palette.as_ref().and_then(|p| p.inside.clone());
        if let Item::EveryFile { typed, .. } = &item {
            return self.raise_palette_in(Level::Search, inside, typed, window, cx);
        }
        self.close_palette(cx);
        if let Some(Inside { repo, at, .. }) = inside {
            let at_line = |no| Counted { no, of: Text::Page(at) };
            return match item {
                Item::File { path, line } => {
                    self.open_repo_at(repo, path.to_string(), line.map(at_line), window, cx)
                }
                Item::Hit(h, _) => self.open_repo_at(repo, h.path, Some(at_line(h.line)), window, cx),
                _ => {}
            };
        }
        match item {
            Item::OpenFile | Item::EveryFile { .. } => {}
            Item::Feedback(of) => self.open_issue(of, cx),
            Item::About => self.open_about(window, cx),
            Item::File { path, line } => self.open_path(path.to_string(), line, cx),
            Item::Link { text, .. } => self.open_link(&text, window, cx),
            Item::Repo(entry) => match (entry.session, entry.directory) {
                (Some(ix), _) => {
                    if self.settings.is_some() {
                        self.close_settings(window, cx);
                    }
                    self.open_repo(ix, None, cx)
                }
                (None, Some((connection, summary))) => self.open_directory_repo(connection, summary, cx),
                (None, None) => {}
            },
            Item::Change { repo, info } => {
                if self.settings.is_some() {
                    self.close_settings(window, cx);
                }
                self.open_info(repo, *info, cx)
            }
            Item::Hit(h, of) => self.open_counted(h.path, Some(Counted { no: h.line, of }), cx),
        }
    }

    pub(super) fn render_palette(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let palette = self.window.palette.as_ref()?;
        let t = *t;
        let mut list = crate::scroll::y(div().id("palette-list"))
            .track(&palette.scroll)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .p_1p5();
        let mut group = "";
        for (ix, found) in palette.rows.iter().enumerate() {
            let item = &found.item;
            let label = (palette.inside.is_none() && item.group() != group).then(|| {
                group = item.group();
                div()
                    .px_2()
                    .pt(px(if ix == 0 { 2. } else { 10. }))
                    .pb_1()
                    .typeset(&t, Role::Meta)
                    .child(group)
            });
            let on = ix == palette.selected;
            let taken = item.clone();
            let row = div()
                .id(("palette-item", ix))
                .flex()
                .items_center()
                .gap_2()
                .h(px(ROW_H))
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .when(on, |d| d.bg(t.ghost_selected))
                .on_mouse_move(cx.listener(move |this, _: &gpui::MouseMoveEvent, _, cx| {
                    if let Some(p) = this.window.palette.as_mut().filter(|p| p.selected != ix) {
                        p.selected = ix;
                        p.enter.moved();
                        crate::frames::notify(cx);
                    }
                }))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.palette_take(taken.clone(), window, cx)
                }));
            let row = self.palette_row(row, found, palette.level == Level::Base, &t);
            list = list.child(div().flex().flex_col().flex_shrink_0().children(label).child(row));
        }
        if palette.rows.is_empty() {
            let says = div().py_7().flex().justify_center().text_color(t.text_muted).child(palette.says);
            list = list.child(says);
        }
        if palette.capped {
            let files = palette.rows.iter().filter(|row| matches!(row.item, Item::File { .. })).count();
            let first = match palette.level {
                Level::Search => format!("{HITS_SHOWN} lines"),
                _ => format!("{files} files"),
            };
            list = list.child(
                div()
                    .px_2()
                    .py_1()
                    .typeset(&t, Role::Meta)
                    // pressed: the palette's words are its rows'.
                    .child(SharedString::from(format!("The first {first} — type more to narrow it"))),
            );
        }
        let input = palette.input.clone();
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(48.))
            .px_4()
            .flex_shrink_0()
            .border_b_1()
            .border_color(t.border)
            .child(icon::draw(Icon::Search, t.text_muted))
            .when(palette.level == Level::Open, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(t.ghost_selected)
                        .typeset(&t, Role::Small)
                        .child("Open file"),
                )
            })
            .children(palette.inside.as_ref().map(|inside| self.inside_chip(inside.repo, &t)))
            .child(div().flex_1().min_w_0().type_size(Size::List).child(input))
            .children(palette.files.as_ref().map(|f| {
                let me = cx.entity();
                crate::find::toggles(0, f.opts, false, move |opt, window, cx| {
                    me.update(cx, |this, cx| this.search_toggle(opt, window, cx))
                })
            }));
        let card = raised(&t)
            .occlude()
            .relative()
            .top(relative(0.12))
            .w(px(WIDTH))
            .max_h(px(MAX_H))
            .flex()
            .flex_col()
            .overflow_hidden()
            .typeset(&t, Role::Body)
            .child(head)
            .child(list)
            .children(palette.keys_said().map(|said| hints(&t, said)));
        let shut = cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.close_palette(cx));
        Some(
            Modal::new(crate::layer::OVER_DIALOG, gpui::black().opacity(SCRIM), card, div)
                .still()
                .room(|d| d.items_start())
                .shuts(shut),
        )
    }

    fn inside_chip(&self, repo: usize, t: &Theme) -> Div {
        let named = self.repos.get(repo).map(|r| &r.session.repo);
        let picture = named.and_then(|r| self.who.repo_logos.get(&r.full_name().to_ascii_lowercase()));
        let name = named.map(|r| r.repo.clone()).unwrap_or_default();
        div()
            .debug_selector(|| "palette-inside".into())
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .max_w(relative(0.5))
            .px_2()
            .py_0p5()
            .rounded_md()
            .bg(t.ghost_selected)
            .child(crate::ui::repo_mark(&name, picture, icon::SIZE))
            .child(div().min_w_0().truncate().child(name))
    }

    fn palette_row(
        &self,
        row: Stateful<Div>,
        Row { item, lit }: &Row,
        marked: bool,
        t: &Theme,
    ) -> Stateful<Div> {
        let title = |text: StyledText| {
            div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text)
        };
        let meta = |text: StyledText| {
            div()
                .flex_shrink_0()
                .max_w(px(220.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .typeset(t, Role::Meta)
                .child(text)
        };
        let plain = |text: String| StyledText::new(text);
        match item {
            Item::Link { repo, which, clipboard, .. } => row
                .child(icon::draw(Icon::PrOpen, t.text_accent))
                .child(title(plain(match which {
                    Which::Number(id) => format!("Open pull request #{id}"),
                    Which::Branch(branch) => format!("Open {branch}"),
                })))
                .child(meta(plain(match clipboard {
                    true => format!("{repo} · from the clipboard"),
                    false => repo.clone(),
                }))),
            Item::Repo(entry) => {
                let full = entry.repo.full_name();
                let picture = self.who.repo_logos.get(&full.to_ascii_lowercase()).cloned();
                let mark = crate::ui::repo_mark(&entry.repo.repo, picture.as_ref(), icon::SIZE);
                let on = lit.first().map(Vec::as_slice).unwrap_or_default();
                let name = part(on, full.len() - entry.repo.repo.len()..full.len(), 0);
                let place = entry.repo.workspace_label().to_string();
                let within = if full.starts_with(&place) { part(on, 0..place.len(), 0) } else { Vec::new() };
                let says = match entry.session {
                    Some(_) => place,
                    None => format!("{place} · not opened"),
                };
                row.child(mark)
                    .child(title(crate::ui::lit(t, entry.repo.repo.clone(), &name)))
                    .child(meta(crate::ui::lit(t, says, &within)))
            }
            Item::OpenFile => row
                .child(icon::draw(Icon::Folder, t.text_muted))
                .child(title(plain("Open file…".to_string()))),
            Item::Feedback(of) => row
                .child(icon::draw(Icon::Comment, t.text_muted))
                .child(title(plain(format!("{}…", of.says())))),
            Item::About => {
                row.child(icon::draw(Icon::Info, t.text_muted)).child(title(plain(super::about::title())))
            }
            Item::File { path, line } => {
                let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                let on = lit.first().map(Vec::as_slice).unwrap_or_default();
                let in_name = part(on, path.len() - name.len()..path.len(), 0);
                let in_folder = part(on, 0..folder.len(), 0);
                let name = line.map_or(name.to_string(), |n| format!("{name}:{n}"));
                row.when(marked, |d| d.child(icon::draw(Icon::Code, t.text_muted)))
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(relative(0.6))
                            .truncate()
                            .child(crate::ui::lit(t, name, &in_name)),
                    )
                    .child(div().flex_1().min_w_0().truncate().typeset(t, Role::Meta).child(crate::ui::lit(
                        t,
                        folder.to_string(),
                        &in_folder,
                    )))
            }
            Item::EveryFile { typed, lines } => {
                let lines = lines.map(|(n, more)| match more {
                    true => format!("{n}+ lines"),
                    false => format!("{n} line{}", murdock_core::text::plural(n)),
                });
                row.child(title(plain(format!("Search for “{typed}” in every file"))))
                    .children(lines.map(|says| meta(plain(says))))
            }
            Item::Hit(h, _) => row.child(where_in_files(t, &h.path, h.line)).child(
                title(crate::ui::lit(t, h.text.clone(), std::slice::from_ref(&h.lit)))
                    .font_family(crate::theme::mono()),
            ),
            Item::Change { repo, info } => {
                let full = self.repos.get(*repo).map(|r| r.session.repo.full_name()).unwrap_or_default();
                let name = full.rsplit('/').next().unwrap_or_default();
                let on = |field: usize| lit.get(field).map(Vec::as_slice).unwrap_or_default();
                let (branch, id) = (&info.branch, info.pr.as_ref().map(|pr| format!("#{}", pr.id)));
                let mut says = name.to_string();
                let mut lit = part(on(4), full.len() - name.len()..full.len(), 0);
                if let Some(id) = &id {
                    says.push(' ');
                    lit.extend(part(on(2), 0..id.len(), says.len()));
                    says.push_str(id);
                }
                if id.is_none() || !on(1).is_empty() {
                    says.push_str(" · ");
                    lit.extend(part(on(1), 0..branch.len(), says.len()));
                    says.push_str(branch);
                }
                let tone = super::list::state_tone(&info.state).color(t);
                row.child(icon::draw(super::list::state_icon(&info.state), tone))
                    .child(title(crate::ui::lit(t, info.title.clone(), on(0))))
                    .child(meta(crate::ui::lit(t, says, &lit)))
            }
        }
    }
}

#[cfg(test)]
impl Main {
    /// The files and lines the open box shows.
    pub(super) fn box_rows(&self) -> Vec<String> {
        let rows = self.window.palette.as_ref().map(|p| &p.rows[..]).unwrap_or_default();
        let says = |row: &Row| match &row.item {
            Item::File { path, .. } => Some(path.to_string()),
            Item::Hit(h, _) => Some(format!("{}:{}", h.path, h.line)),
            Item::EveryFile { typed, lines } => {
                Some(format!("every file: {typed} {}", lines.map_or(String::new(), |(n, _)| n.to_string())))
            }
            _ => None,
        };
        rows.iter().filter_map(says).collect()
    }
}

impl Palette {
    fn lay_count(&mut self, of: &str, counted: (usize, bool)) {
        for row in &mut self.rows {
            if let Item::EveryFile { typed, lines } = &mut row.item
                && typed == of
            {
                *lines = Some(counted);
            }
        }
    }

    /// What the keys do here, under the rows.
    fn keys_said(&self) -> Option<Vec<(Option<Icon>, &'static str)>> {
        let opens = (Some(Icon::Enter), "opens it");
        let row = self.rows.get(self.selected).map(|row| &row.item);
        match self.level {
            Level::Base => {
                let goes_in = matches!(row, Some(Item::Repo(r)) if r.session.is_some());
                Some([opens].into_iter().chain(goes_in.then_some((None, "Tab looks inside it"))).collect())
            }
            Level::Inside => Some(vec![opens, (Some(Icon::Backspace), "all repositories")]),
            Level::Open | Level::Search => None,
        }
    }
}

fn hints(t: &Theme, said: Vec<(Option<Icon>, &'static str)>) -> Div {
    let hint = |(key, says): (Option<Icon>, &'static str)| {
        let key = key.map(|key| icon::draw(key, t.text_muted).size(px(icon::SIZE_SM)));
        div().flex().items_center().gap_1().children(key).child(says)
    };
    let line = div().flex().flex_none().items_center().gap_4().h(px(ROW_H)).px_3().typeset(t, Role::Meta);
    line.debug_selector(|| "palette-keys".into()).children(said.into_iter().map(hint))
}

/// A line of a file: where there is no room for all of it, the folders are cut at their start.
fn where_in_files(t: &Theme, path: &str, line: u32) -> Div {
    let from = path.rfind('/').unwrap_or(0);
    let (folder, name) = path.split_at(from);
    let end = |d: Div| d.min_w_0().overflow_hidden().whitespace_nowrap();
    div()
        .flex()
        .flex_shrink_0()
        .max_w(px(280.))
        .typeset(t, Role::Meta)
        .font_family(crate::theme::mono())
        .child(end(div()).text_ellipsis_start().child(folder.to_string()))
        .child(end(div()).flex_shrink_0().max_w_full().text_ellipsis_middle().child(format!("{name}:{line}")))
}

fn part(ranges: &[Range<usize>], of: Range<usize>, at: usize) -> Vec<Range<usize>> {
    let inside = ranges.iter().map(|r| r.start.max(of.start)..r.end.min(of.end));
    inside.filter(|r| r.start < r.end).map(|r| r.start - of.start + at..r.end - of.start + at).collect()
}

impl super::state::WindowState {
    pub(super) fn palette_up(&self) -> bool {
        self.palette.is_some()
    }
}

impl super::state::WindowState {
    fn palette_searches(&mut self, asked: (usize, usize), cx: &mut Context<Main>) {
        let Some(p) = self.palette.as_mut() else { return };
        if (p.generation, p.asked) == asked && p.enter.waits && p.rows.is_empty() {
            p.says = "Searching…";
            crate::frames::notify(cx);
        }
    }

    pub(super) fn palette_move(&mut self, step: Step, cx: &mut Context<Main>) {
        let Some(palette) = self.palette.as_mut() else { return };
        let (stands, seen) = list::laid(&palette.scroll, |ix| ix);
        let list = List { len: palette.rows.len(), lands: &|_| true, stands: &stands, seen };
        let Some(to) = list.step(Some(palette.selected), step) else { return };
        palette.enter.moved();
        palette.selected = to;
        palette.scroll.scroll_to_item(palette.selected);
        crate::frames::notify(cx);
    }
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    fn strings(list: &[&'static str]) -> Vec<SharedString> {
        list.iter().map(|p| (*p).into()).collect()
    }

    fn files(rows: Vec<Row>) -> Vec<String> {
        let named = rows.into_iter().filter_map(|r| match r.item {
            Item::File { path, line } => Some(line.map_or(path.to_string(), |n| format!("{path} {n}"))),
            _ => None,
        });
        named.collect()
    }

    fn found(paths: &[Listed], typed: &str) -> Vec<String> {
        files(files_found(paths, typed).rows)
    }

    #[test]
    fn a_link_is_read_in_each_of_its_forms() {
        let ours = |rest: &str| format!("{}{rest}", murdock_core::brand::LINK);
        let named = |repo: &str, which| Some((repo.to_string(), which));
        let twelve = named("acme/webapp", Which::Number(12));
        assert_eq!(linked("https://github.com/acme/webapp/pull/12"), twelve);
        for (link, says) in [
            ("pr/github.com/acme/webapp/12", twelve),
            ("pr/github.com/acme/webapp:a/b", named("acme/webapp", Which::Branch("a/b".into()))),
            ("pr/local/home/ada/ledger/.git:new", named("ledger", Which::Branch("new".into()))),
            ("settings/agents", None),
        ] {
            assert_eq!(linked(&ours(link)), says, "{link}");
            assert_eq!(linked(&format!(" {}\n", link::web(&ours(link)))), says, "{link} on the web");
        }
    }

    #[test]
    fn a_list_of_files_that_is_cut_says_so() {
        let names: Vec<SharedString> = (0..=FILES_SHOWN).map(|n| format!("src/{n}.rs").into()).collect();
        let all = |n: usize| in_order(Vec::new(), Vec::new(), None, &names[..n]);
        let both = |n| [(n, ""), (n, "src")];
        for (n, typed) in both(FILES_SHOWN).into_iter().chain(both(FILES_SHOWN + 1)) {
            let found = files_found(&all(n), typed);
            assert_eq!((found.rows.len(), found.capped), (FILES_SHOWN, n > FILES_SHOWN), "{n} {typed}");
        }
        for n in [FILES_INSIDE, FILES_INSIDE + 1] {
            let found = found_inside(&all(n), "src");
            assert_eq!((found.rows.len(), found.capped), (FILES_INSIDE + 1, n > FILES_INSIDE), "{n} inside");
        }
    }

    const ALL: [&str; 4] = ["a/cache/key.rs", "a/cache.rs", "b/lru_cache.rs", "package.json"];

    #[test]
    fn files_go_by_what_was_read_last_and_then_by_the_change() {
        let all = strings(&ALL);
        let read = strings(&["package.json", "long/cache.rs"]);
        let own = strings(&["own.rs", "package.json", "long/cache.rs"]);
        let here = Some(read[0].clone());
        let list = in_order(read.clone(), own.clone(), here, &all);
        let first_own = in_order(strings(&["own.rs"]), own.clone(), Some("own.rs".into()), &all);
        assert_eq!(found(&first_own, "")[..2], ["package.json", "long/cache.rs"], "not the file on screen");
        assert_eq!(found(&list, "")[..4], ["long/cache.rs", "own.rs", "package.json", "a/cache/key.rs"]);
        assert_eq!(list.len(), 6, "each of them once");
        assert_eq!(found(&list, "cache.rs")[..2], ["long/cache.rs", "a/cache.rs"], "over a shorter path");
        assert_eq!(found(&list, "packagejs"), ["package.json"]);
        assert_eq!(found(&in_order(read, own, None, &all), "")[0], "package.json", "nothing on screen");
    }

    #[test]
    fn a_line_after_the_name_is_where_it_opens() {
        let list = in_order(Vec::new(), Vec::new(), None, &strings(&ALL));
        assert_eq!(found(&list, "a/cache.rs:12")[0], "a/cache.rs 12");
        assert_eq!(found(&list, "a/cache.rs:12:5")[0], "a/cache.rs 12", "as a compiler says it");
        assert_eq!(found(&list, "a/cache.rs:")[0], "a/cache.rs", "the line still to be typed");
        let here =
            in_order(strings(&["a/cache.rs", "package.json"]), Vec::new(), Some("a/cache.rs".into()), &[]);
        assert_eq!(found(&here, "")[0], "package.json", "the one read before");
        assert_eq!(found(&here, ":12")[0], "a/cache.rs 12", "a line alone is in the file on screen");
        assert_eq!(at_line("a:0"), ("a:0", None));
        assert_eq!(at_line(":12"), ("", Some(12)));
    }

    #[test]
    fn a_file_typed_whole_comes_before_changes_that_only_say_it() {
        let says = |branch: &str| Change {
            repo: 0,
            name: "acme/shop".into(),
            id: String::new(),
            info: crate::app::list::tests::info(branch, "main", None, "2026-12-01"),
        };
        let pool = Pool { changes: vec![says("bump-package-json")], ..Default::default() };
        let list = in_order(Vec::new(), Vec::new(), None, &strings(&ALL));
        let first = |typed: &str| pool.found(typed, &list).first().map(|r| r.item.group());
        assert_eq!(first("package.json"), Some("Files"));
        assert_eq!(first("packagej"), Some("Pull requests and branches"));
        assert_eq!(first(":12"), None, "a line names no file where none is on screen");
        assert_eq!(first(":::"), None);
        let here = in_order(Vec::new(), strings(&["a/cache.rs"]), Some("a/cache.rs".into()), &[]);
        assert_eq!(pool.found(":12", &here)[0].item.group(), "Files", "it is the one on screen");
        let many: Vec<SharedString> = (0..50).map(|n| format!("src/f{n}/bpj.rs").into()).collect();
        let rows = pool.found("bpj", &in_order(Vec::new(), Vec::new(), None, &many));
        let branch = rows.iter().any(|r| matches!(r.item, Item::Change { .. }));
        assert!(branch, "its letters apart stay beside files that hold them in a run");
    }

    #[test]
    fn enter_takes_the_row_it_was_pressed_for() {
        let looked = |listing| Enter { listing, waits: true, ..Enter::default() };
        let mut e = looked(false);
        assert!(!e.press(true), "the rows are an older text's");
        assert!(e.landed(true), "and the new ones are here");
        let mut e = looked(true);
        assert!(!e.press(true) && !e.landed(true), "git has still to list the files");
        e.listing = false;
        assert!(e.landed(true));
        let mut e = looked(true);
        e.press(true);
        e.typed();
        assert!(!e.landed(false), "the field was cleared: nothing is taken");
        let mut e = looked(true);
        e.press(true);
        e.moved();
        assert!(!e.landed(true), "the reader went on to another row");
        assert!(e.press(true), "which is theirs at once");
    }

    #[test]
    fn what_is_lit_moves_with_the_part_it_is_drawn_in() {
        let lit = [7..10, 11..14];
        assert_eq!(part(&lit, 11..21, 0), [Range { start: 0, end: 3 }]);
        assert_eq!(part(&lit, 0..10, 0), [Range { start: 7, end: 10 }]);
        assert_eq!(
            part(&[Range { start: 0, end: 14 }], 11..21, 5),
            [Range { start: 5, end: 8 }],
            "cut at the edge, and after what is said first"
        );
    }

    #[test]
    fn the_newest_touched_lead_and_the_untouched_keep_their_order() {
        let at = |s| Some(UNIX_EPOCH + std::time::Duration::from_secs(s));
        let mut repos = vec![("a", None), ("b", at(1)), ("c", None), ("d", at(5))];
        by_recency(&mut repos);
        let names: Vec<&str> = repos.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["d", "b", "a", "c"]);
    }
}
