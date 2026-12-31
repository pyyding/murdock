use crate::typo::{Role, Typeset};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    App, ClickEvent, CursorStyle, Div, FontWeight, HighlightStyle, Hsla, Pixels, SharedString, Stateful,
    StyledText, Window, div, font, prelude::*, px, transparent_black,
};
use murdock_core::forge::unbuilt::Unbuilt;
use murdock_core::forge::{AsOf, Build, Comment, InlineAnchor, PullRequest, avatar, conversations};
use murdock_core::git::{Commit, Git};
use murdock_core::review::ahead::Ahead;
use murdock_core::review::drafts::{Draft, Place};
use murdock_core::review::kinds::{self, Kind};
use murdock_core::review::{CONTEXT, Diff, FileStatus, Line, LineKind};
use murdock_core::session::tags::{Other, TagDetail};
use murdock_core::stack::LocalPr;

use crate::app::{Handler, comment_body};
use crate::highlight::{FileSyntax, Highlights, Span};
use crate::icon::{self, Icon};
use crate::inline::{Mark, Prose};
use crate::long_line::{self, LineText, Seen};
use crate::markdown::{self, Block};
use crate::moved::Files;
use crate::page::RAIL_W;
use crate::repo_page::RepoPage;
use crate::select::{self, Column, Said, Selection, Tie, Words};
use crate::session::{
    BranchFile, CommitDetail, CommitRow, DraftDetail, OnOrigin, PrDetail, PushShown, WorktreeDetail,
};
use crate::theme::*;
use crate::ui::{Button, Tips, Tone, avatar, button};
use crate::when;

#[derive(Clone)]
pub enum DiffRow {
    /// The comments on no line begin here.
    Section,
    File {
        path: SharedString,
        old_path: Option<SharedString>,
        binary: bool,
        held: bool,
        added: usize,
        removed: usize,
    },
    Hunk {
        id: SharedString,
        context: SharedString,
        file: usize,
        hunk: usize,
        grow: (bool, bool),
    },
    Line {
        kind: LineKind,
        old_no: Option<u32>,
        new_no: Option<u32>,
        text: LineText,
        emphasis: Vec<Range<usize>>,
        unpushed: bool,
    },
    Comment {
        id: u64,
        by: Box<By>,
        edited: bool,
        rewriting: bool,
        depth: usize,
        inline: bool,
        pending: bool,
        mine: bool,
        kept: bool,
        new: bool,
        removing: bool,
        at: InBox,
    },
    Air {
        at: InBox,
        pending: bool,
    },
    Resolved {
        ids: Vec<u64>,
        author: SharedString,
        says: SharedString,
        open: bool,
        new: bool,
        at: InBox,
    },
    CommentLine {
        says: Box<BodyRow>,
        depth: usize,
        pending: bool,
        at: InBox,
    },
    CommentFoot {
        head: usize,
        resolved: bool,
        /// On its way to the host: the row has its room, and what is pressed on it waits.
        sending: bool,
        at: InBox,
    },
    Draft {
        ix: usize,
        state: SharedString,
        says: SharedString,
        failed: bool,
        at: InBox,
    },
    Room {
        n: usize,
        boxed: bool,
        at: InBox,
    },
}

impl DiffRow {
    /// Of a comment's box, and none of the diff's own.
    pub fn boxed(&self) -> bool {
        !matches!(self, DiffRow::Section | DiffRow::File { .. } | DiffRow::Hunk { .. } | DiffRow::Line { .. })
    }
}

/// Who wrote a comment and when, and the lines it is on if they are more than one.
#[derive(Debug, Clone)]
pub struct By {
    pub author: SharedString,
    pub picture: Option<Arc<Path>>,
    pub when: SharedString,
    pub exact: SharedString,
    pub lines: Option<SharedString>,
}

// A row of code takes as much room as the largest of the others, and a change has tens of thousands.
const _: () = assert!(size_of::<DiffRow>() <= 80);

impl DiffRow {
    fn wrapped(&self) -> bool {
        matches!(self, DiffRow::CommentLine { .. } | DiffRow::Room { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InBox {
    Top,
    Mid,
    Bottom,
    Only,
}

impl InBox {
    fn opens(self) -> bool {
        matches!(self, InBox::Top | InBox::Only)
    }

    fn closes(self) -> bool {
        matches!(self, InBox::Bottom | InBox::Only)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Writing {
    pub on: Place,
    pub draft: u64,
    pub rows: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shape {
    pub tie: Tie,
    /// How deep it was written, which a copy says.
    pub indent: usize,
    /// What stands left of it (`Block::Item`).
    pub under: Vec<usize>,
    pub marker: Option<SharedString>,
    pub item: bool,
    /// Of the widest number in its list.
    pub digits: usize,
    pub quote: bool,
    pub heading: bool,
    pub muted: bool,
    pub picture: Option<(SharedString, u32, usize)>,
    /// The picture is a recording: which block of its comment it is, and its words. What plays it lies over its rows.
    pub film: Option<(usize, SharedString)>,
}

/// A recording of a comment beside the code.
#[derive(Debug, Clone, PartialEq)]
pub struct FilmRow {
    pub row: usize,
    /// The comment, and which block of it.
    pub of: (u64, usize),
    pub url: SharedString,
    pub alt: SharedString,
    pub room: u32,
    pub depth: usize,
}

fn films_in(rows: &[DiffRow]) -> Arc<Vec<FilmRow>> {
    let mut of = 0;
    let film = |(row, r): (usize, &DiffRow)| {
        if let DiffRow::Comment { id, .. } = r {
            of = *id;
        }
        let DiffRow::CommentLine { says, depth, .. } = r else { return None };
        let ((url, room, 0), (block, alt)) = (says.shape.picture.as_ref()?, says.shape.film.as_ref()?) else {
            return None;
        };
        let (url, alt, of) = (url.clone(), alt.clone(), (of, *block));
        Some(FilmRow { row, of, url, alt, room: *room, depth: *depth })
    };
    Arc::new(rows.iter().enumerate().filter_map(film).collect())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RowAct {
    Edit,
    Drop,
    More,
    Unfold,
    Copy,
    CopyThread,
    /// The whole of a line that is shown in part.
    CopyLine,
    OpenLine,
    Picture,
    PictureMenu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slab {
    pub top: bool,
    pub bottom: bool,
}

pub const EXPAND_LINES: u32 = 20;

pub fn row_tokens<'a>(highlights: &'a Highlights, file: Option<usize>, row: &DiffRow) -> &'a [Span] {
    let DiffRow::Line { kind, old_no, new_no, text, .. } = row else { return &[] };
    let Some(parsed) = file.and_then(|f| highlights.get(&f)) else { return &[] };
    let (side, no) = match kind {
        LineKind::Removed => (&parsed.old, old_no),
        _ => (&parsed.new, new_no),
    };
    match no.filter(|n| *n > 0).and_then(|n| side.get(n as usize - 1)) {
        Some(line) if line.len == text.whole().len() => line.spans,
        _ => &[],
    }
}

/// Why a commit that names no pull request may have one: `since` as in `Difference::known_since`.
pub fn merged_known(since: i64) -> String {
    match since {
        0 => "What merged is not known here, so some may have come in with a pull request.".into(),
        since => format!(
            "What merged before {} is not known here, so older ones may have come in with a pull request.",
            crate::when::day(&crate::when::stamp(since))
        ),
    }
}

/// A tag as its page shows it.
pub struct TagPage {
    pub detail: TagDetail,
    /// What the person chose to compare it with.
    pub chosen: Option<Other>,
    /// What was chosen since and is still being read.
    pub comparing: Option<Other>,
    /// How many pull requests and how many commits are listed, of a long comparison.
    pub prs: usize,
    pub commits: usize,
    /// Who did not answer as it was read again.
    pub unanswered: Option<SharedString>,
}

impl TagPage {
    const FIRST: usize = 50;

    pub fn new(detail: TagDetail, chosen: Option<Other>) -> Self {
        Self { detail, chosen, comparing: None, prs: Self::FIRST, commits: Self::FIRST, unanswered: None }
    }

    /// What it is compared with.
    pub fn against(&self) -> Option<Other> {
        self.comparing
            .clone()
            .or_else(|| self.chosen.clone())
            .or_else(|| self.detail.apart.as_ref().map(|apart| apart.other.clone()))
    }
}

pub struct Change {
    /// The title of a change that is no pull request; a pull request's is its own (`title`).
    named: SharedString,
    /// Where one that is no pull request is from (`subtitle`).
    whence: SharedString,
    pub author: SharedString,
    pub description: markdown::Described,
    /// Its new title or description that goes out with the push: the page shows them, and reviewers do not see them.
    pub words: Option<murdock_core::review::words::Unsent>,
    /// What `RepoStamp::words` was as they were read.
    pub words_at: Option<std::time::SystemTime>,
    pub pr: Option<PullRequest>,
    /// The host answered a push with `pr`, and the page is not read since: its builds, comments and head are not known.
    pub opening: bool,
    /// When all of it was read, in Unix seconds, where the host did not answer and this is its last read.
    pub last_read: Option<u64>,
    /// Chosen to review `pr`, and not asked yet when it was read (`still_to_ask`).
    pub waiting: Vec<murdock_core::forge::Member>,
    /// Of its newest commit alone while it is open.
    pub builds: Vec<Build>,
    /// Why that commit has none, where one before it was built.
    pub unbuilt: Option<Unbuilt>,
    pub tasks: crate::session::Tasks,
    pub commits: Vec<CommitRow>,
    /// The commits it had when a verdict of mine was refused over new ones, until I give one: the rest are new to me.
    pub had: Option<Arc<HashSet<String>>>,
    pub commit: Option<Commit>,
    /// The page of a tag, which has nothing else.
    pub tag: Option<Box<TagPage>>,
    /// The tags it is in, oldest first, once it has merged: read after the page shows.
    pub in_tags: Vec<String>,
    /// The long lists on its page that are shown whole.
    pub whole: HashSet<Long>,
    pub local: Option<LocalPr>,
    pub rows: Arc<Vec<DiffRow>>,
    pub row_file: Arc<Vec<Option<usize>>>,
    pub films: Arc<Vec<FilmRow>>,
    fit: Measure,
    pub highlights: Arc<Highlights>,
    /// Whose colours these are to be: one colouring of one read.
    pub colouring: Arc<()>,
    pub file_list: Vec<FileEntry>,
    pub hunk_rows: HashMap<String, Range<usize>>,
    pub source: Option<Source>,
    pub kept_files: Vec<BranchFile>,
    /// Those of `kept_files` that are a page or a document, shown as an artifact is.
    pub kept: Vec<ShownArtifact>,
    /// `None` until they are read: on a host with artifacts of its own, after the page shows.
    pub artifacts: Option<Vec<ShownArtifact>>,
    pub artifacts_unread: Option<String>,
    /// It has merged, and nothing says for sure what it changed.
    pub unknown: bool,
    /// What this machine's refs say of the page's commits, worked out again whenever
    /// `origin/<branch>` moves (`Here`). The rest of the page is the host's read.
    pub here: Here,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    pub kinds: Vec<(Kind, kinds::Count)>,
    pub kind: Option<Kind>,
    pub browse: Browse,
    pub uncommitted: usize,
    /// A repository's page, which is no change: the files of it are `browse`'s.
    pub repo: Option<Arc<RepoPage>>,
}

const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<Change>();
};

/// A page's commits as this machine's refs say they stand against the host: "not pushed" is a
/// local fact (`OnOrigin`), so a push or a fetch moves it at once, with no read of the host. The
/// page's read keeps its own marks for placing comments, which the host numbers by what it said it
/// holds; this is what is drawn.
#[derive(Debug, Clone, Default)]
pub struct Here {
    /// Whether the page has its refs: a pull request's page does. Without, it is drawn as read.
    pub known: bool,
    pub refs: OnOrigin,
    /// The host's head the page's read went by.
    pub read: Option<String>,
    /// Rows the read marks as not pushed that `refs` says the host has.
    pub rows: Arc<HashSet<usize>>,
    /// Files with a line the host does not have, by `refs`.
    pub files: Arc<HashSet<String>>,
}

impl Here {
    pub fn read(refs: OnOrigin) -> Self {
        let files = Arc::new(refs.files.clone());
        Self { known: true, read: refs.host.clone(), refs, rows: Arc::default(), files }
    }

    /// Whether `origin/<branch>` moved since the page was read: the host numbers lines by a head
    /// the page has not read yet.
    pub fn moved(&self) -> bool {
        self.known && self.refs.host != self.read
    }
}

/// The pushes on their way for a page's branch (`app::guess`), each with what it sends.
#[derive(Debug, Default)]
pub struct PushView<'a>(pub Vec<&'a PushShown>);

impl PushView<'_> {
    pub fn sent(&self, rev: &str) -> bool {
        self.0.iter().any(|p| p.sent(rev))
    }
}

/// What the page draws as not pushed: its refs (`Here`) with a push on its way laid over.
#[derive(Debug, Clone, Default)]
pub struct Pushed {
    pub known: bool,
    pub all: bool,
    pub rows: Arc<HashSet<usize>>,
    pub files: Arc<HashSet<String>>,
}

impl Pushed {
    /// Whether row `ix`, marked not pushed by the read, is drawn pushed.
    pub fn row(&self, ix: usize) -> bool {
        self.all || self.rows.contains(&ix)
    }

    /// Whether `path`, with a line the read marks not pushed, is drawn pushed.
    pub fn file(&self, path: &str) -> bool {
        self.all || (self.known && !self.files.contains(path))
    }
}

/// The "lines not pushed" mark of a page's head.
pub enum NotPushed<'a> {
    No,
    /// How many, as the refs say.
    Lines(&'a Ahead),
    /// A push on its way sent some of them: how many is known once it lands.
    Some,
}

pub struct Source {
    pub diff: Diff,
    pub comments: Vec<Comment>,
    /// When the host was asked for them, and when it last was, answered or not.
    pub comments_as_of: AsOf,
    pub comments_asked: AsOf,
    pub me: Option<murdock_core::forge::Person>,
    pub summary: String,
    pub removing: HashSet<u64>,
    pub unfolded: HashSet<u64>,
    pub unseen: HashSet<u64>,
    pub people: Arc<Vec<murdock_core::forge::Member>>,
    pub drafts: Vec<Draft>,
    /// Where a picture added to it goes.
    pub files_go: murdock_core::artifact_files::goes::Goes,
    pub writing: Option<Writing>,
    pub rev: Option<String>,
    pub ahead: Option<Arc<Ahead>>,
    pub read_at: Option<murdock_core::forge::ReadAt>,
    /// The commit its diff is against, where the read says.
    pub base: Option<String>,
    pub opened: HashMap<usize, Opened>,
    pub beside: Beside,
}

/// What is read beside the diff of a page read again, at the same commit, to go on with what the page showed. It is
/// here until `carry_over` has put it there.
#[derive(Default)]
pub struct Beside {
    /// The new sides of files shown more of than their hunks.
    pub sides: HashMap<usize, String>,
    pub outside: HashMap<SharedString, Outside>,
    pub repo: Option<Arc<Vec<SharedString>>>,
    /// Where lines somebody writes on were, and where they are.
    pub places: Vec<(Place, Place)>,
    /// It stays, as the diff does not say it of a file the change adds.
    pub renamed: Option<Renamed>,
}

/// The files that have another name than at the commit `since`: their new ones, by the old.
#[derive(Debug, Clone)]
pub struct Renamed {
    since: String,
    to: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Side(usize),
    /// By its path, and the one the base has it under where the change had renamed it.
    Outside(SharedString, Option<SharedString>),
    Repo,
    Place(Place),
    /// What was renamed since a commit.
    Renamed(String),
}

impl Beside {
    /// Reads what is asked for of `rev`. Never on the window's thread.
    pub fn read(
        &mut self,
        session: &crate::session::Session,
        git: &Git,
        of: &Source,
        pr: Option<u64>,
        asks: Vec<Ask>,
    ) {
        let rev = of.rev.as_deref();
        let (mut listed, mut written) = (None, Vec::new());
        let mut list = || listed.get_or_insert_with(|| listed_at(git, rev)).clone();
        for ask in asks {
            match ask {
                Ask::Side(file) => {
                    let path = of.diff.files.get(file).map(|f| &f.path);
                    self.sides.extend(path.and_then(|path| Some((file, git.show_file(rev, path).ok()?))));
                }
                Ask::Outside(path, was) => {
                    let now = Outside::read(git, rev, &path, was.as_ref(), &mut list);
                    self.outside.insert(path, now);
                }
                Ask::Repo => self.repo = list(),
                Ask::Place(on) => written.push(on),
                Ask::Renamed(since) => {
                    let to = rev.and_then(|rev| git.renames(&since, rev).ok()).unwrap_or_default();
                    self.renamed = Some(Renamed { since, to });
                }
            }
        }
        if let (Some(id), Some(now), false) = (pr, &of.read_at, written.is_empty()) {
            self.places.extend(session.placed_now(id, &written, now));
        }
    }
}

/// Every file of the repository at `rev`.
pub fn listed_at(git: &Git, rev: Option<&str>) -> Option<Arc<Vec<SharedString>>> {
    let all = git.list_files(rev).ok()?;
    Some(Arc::new(all.into_iter().map(SharedString::from).collect()))
}

/// A file that was read to show more of it than its hunks.
#[derive(Debug, Clone, Default)]
pub struct Opened {
    /// How many lines it has.
    pub len: usize,
    /// The numbers of those shown for it.
    more: HashSet<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Browse {
    pub on: bool,
    pub repo: Option<Arc<Vec<SharedString>>>,
    pub outside: Vec<Outside>,
}

pub const GONE: &str = "This file is no longer in the repository";
const UNREAD: &str = "This file could not be read again";

#[derive(Debug, Clone)]
pub struct Outside {
    pub path: SharedString,
    pub lines: Arc<Vec<SharedString>>,
    pub syntax: Option<FileSyntax>,
    pub note: Option<SharedString>,
}

impl Outside {
    pub fn new(root: Option<&std::path::Path>, path: &str, text: &str) -> Self {
        if text.contains('\0') {
            return Self::says(path.to_string().into(), "Binary file");
        }
        let lang = match root {
            Some(root) => crate::highlight::Lang::of_path_in(root, path),
            None => crate::highlight::Lang::of_path(path),
        };
        let syntax = lang
            .map(|lang| FileSyntax { old: Default::default(), new: crate::highlight::highlight(lang, text) });
        let lines = text.lines().map(|l| SharedString::from(l.to_string())).collect();
        Self { path: path.to_string().into(), lines: Arc::new(lines), syntax, note: None }
    }

    /// The file as `rev` has it, by its path or the one it `was` under. Where it cannot be read it says why, by `all`
    /// the files there are.
    pub fn read(
        git: &Git,
        rev: Option<&str>,
        path: &SharedString,
        was: Option<&SharedString>,
        all: impl FnOnce() -> Option<Arc<Vec<SharedString>>>,
    ) -> Self {
        let read =
            |path: &SharedString| Some(Self::new(Some(git.root()), path, &git.show_file(rev, path).ok()?));
        read(path).or_else(|| read(was?)).unwrap_or_else(|| {
            let gone = all().is_some_and(|all| !all.contains(path));
            Self::says(path.clone(), if gone { GONE } else { UNREAD })
        })
    }

    fn is_read(&self) -> bool {
        self.note.as_ref().is_none_or(|note| note != UNREAD)
    }

    fn says(path: SharedString, note: &'static str) -> Self {
        Self { path, lines: Arc::default(), syntax: None, note: Some(note.into()) }
    }
}

pub struct FileEntry {
    pub path: SharedString,
    pub status: FileStatus,
    pub row: usize,
}

fn held_now(comments: &[Comment], id: u64, body: &str) -> Option<u64> {
    let says = |c: &&Comment| c.pending && c.body == body;
    let all = || comments.iter().filter(says).map(|c| c.id);
    all().find(|x| *x == id).or_else(|| all().next())
}

fn place_now(comments: &[Comment], on: &Place) -> Place {
    match on {
        Place::Held { id, body } => {
            Place::Held { id: held_now(comments, *id, body).unwrap_or(*id), body: body.clone() }
        }
        on => on.clone(),
    }
}

fn folded(drafts: &[Draft], writing: Option<&Writing>) -> Vec<(usize, Draft)> {
    let open = |d: &Draft| writing.is_some_and(|w| w.draft == d.id);
    drafts.iter().cloned().enumerate().filter(|(_, d)| !open(d) && !d.on_its_way()).collect()
}

struct Rows {
    rows: Vec<DiffRow>,
    row_file: Vec<Option<usize>>,
    files: Vec<FileEntry>,
    hunk_rows: HashMap<String, Range<usize>>,
    open_hunk: Option<(String, usize)>,
    fit: Measure,
    ranges: HashMap<u64, SharedString>,
    removing: HashSet<u64>,
    unfolded: HashSet<u64>,
    unseen: HashSet<u64>,
    people: Arc<Vec<murdock_core::forge::Member>>,
    drafts: Vec<(usize, Draft)>,
    writing: Option<Writing>,
}

impl Rows {
    fn new(fit: Measure) -> Self {
        Self {
            fit,
            rows: Vec::new(),
            row_file: Vec::new(),
            files: Vec::new(),
            hunk_rows: HashMap::new(),
            open_hunk: None,
            ranges: HashMap::new(),
            removing: HashSet::new(),
            unfolded: HashSet::new(),
            unseen: HashSet::new(),
            people: Arc::default(),
            drafts: Vec::new(),
            writing: None,
        }
    }

    fn push_room(&mut self, on: impl Fn(&Place) -> bool, boxed: bool, file: Option<usize>) -> bool {
        let Some(of) = self.writing.as_ref().filter(|w| on(&w.on)).map(|w| w.rows) else { return false };
        for n in 0..of {
            self.push(DiffRow::Room { n, boxed, at: InBox::Mid }, file);
        }
        true
    }

    fn push_drafts(&mut self, on: impl Fn(&Place) -> bool, at: InBox, file: Option<usize>) {
        let here: Vec<DiffRow> = self
            .drafts
            .iter()
            .filter(|(_, d)| on(&d.on))
            .map(|(ix, d)| DiffRow::Draft {
                ix: *ix,
                state: d.state().into(),
                says: d.first_line().to_string().into(),
                failed: d.failed,
                at,
            })
            .collect();
        here.into_iter().for_each(|row| self.push(row, file));
    }

    fn push(&mut self, row: DiffRow, file: Option<usize>) {
        match &row {
            DiffRow::Hunk { id, .. } => {
                let id = id.to_string();
                self.begin_hunk(id);
            }
            DiffRow::File { .. } | DiffRow::Section => self.close_hunk(),
            _ => {}
        }
        self.rows.push(row);
        self.row_file.push(file);
    }

    fn begin_hunk(&mut self, id: String) {
        self.close_hunk();
        self.open_hunk = Some((id, self.rows.len()));
    }

    fn close_hunk(&mut self) {
        if let Some((id, start)) = self.open_hunk.take() {
            self.hunk_rows.insert(id, start..self.rows.len());
        }
    }

    fn finish(mut self) -> Self {
        self.close_hunk();
        self.rows.shrink_to_fit();
        self.row_file.shrink_to_fit();
        self
    }
}

/// The most of a file's text that is drawn, every frame anew: in bytes, and in blocks.
pub const MOST_TEXT: usize = 512 * 1024;
const MOST_BLOCKS: usize = 2000;

/// The text of a file kept here as blocks, a very long one up to where it still scrolls.
pub fn as_read(text: &str) -> Arc<Vec<Block>> {
    let end = text.floor_char_boundary(MOST_TEXT);
    let mut blocks = markdown::blocks(&text[..end]);
    if markdown::cut_long_lines(&mut blocks) | (end < text.len()) | (blocks.len() > MOST_BLOCKS) {
        blocks.truncate(MOST_BLOCKS);
        blocks.extend(markdown::blocks("*It goes on: open the file for the rest.*"));
    }
    Arc::new(blocks)
}

/// An artifact as the page shows it: its reading and its key worked out once, when it arrives,
/// never while drawing. A page's body can be many megabytes.
#[derive(Debug, Clone)]
pub struct ShownArtifact {
    pub a: murdock_core::forge::artifacts::Artifact,
    /// The file of one kept on this computer. It stands beside `a`, which a host can write: no word of a host's
    /// names a file here.
    pub file: Option<PathBuf>,
    /// Which page this is: another name, author, commit, body or address is another run of it.
    pub key: u64,
    pub reading: Arc<Vec<Block>>,
}

impl ShownArtifact {
    pub fn of(a: murdock_core::forge::artifacts::Artifact) -> Self {
        Self::with_file(a, None)
    }

    /// A page or a document kept with the change: its file is read when it is looked at.
    pub fn kept(artifact: &BranchFile) -> Option<Self> {
        let a = murdock_core::forge::artifacts::Artifact {
            name: artifact.title.clone(),
            kind: murdock_core::forge::artifacts::Kind::of_kept(&artifact.path)?,
            body: String::new(),
            commit: None,
            author: String::new(),
            author_id: None,
            updated: String::new(),
            page: None,
            comment: None,
            mine: true,
        };
        Some(Self::with_file(a, Some(artifact.path.clone())))
    }

    /// Where its text is read from, when it does not hold it: its file, or its page's address.
    pub fn read_from(&self) -> Option<String> {
        match &self.file {
            Some(file) => Some(file.to_string_lossy().into_owned()),
            None => self.a.page.clone(),
        }
    }

    fn with_file(a: murdock_core::forge::artifacts::Artifact, file: Option<PathBuf>) -> Self {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&a.name, &a.author, &a.author_id, &a.commit, &a.body, &a.page, &file).hash(&mut h);
        let reading = Arc::new(markdown::blocks(&a.reading()));
        ShownArtifact { key: h.finish(), reading, a, file }
    }
}

pub fn shown_artifacts(all: Vec<murdock_core::forge::artifacts::Artifact>) -> Vec<ShownArtifact> {
    all.into_iter().map(ShownArtifact::of).collect()
}

impl Change {
    pub fn from_pr(d: PrDetail) -> Self {
        let mut d = d;
        if d.docs.settings.order == murdock_core::review::settings::Order::Review {
            murdock_core::review::order::for_review(&mut d.diff, &d.docs.kinds);
        }
        d.diff.hold_back(murdock_core::review::SHOWN_LINES);
        let kinds = kinds::split(&d.diff, &d.docs.kinds);
        let kept_files = std::mem::take(&mut d.docs.kept_files);
        let mut rows = Rows::new(box_fits());
        rows.drafts = folded(&d.drafts, None);
        rows.drafts.iter_mut().for_each(|(_, x)| x.on = place_now(&d.comments, &x.on));
        let kept = murdock_core::forge::artifacts::kept_as(d.artifacts.iter().flatten());
        push_diff(&mut rows, &d.diff, (&d.comments, &kept), d.ahead.as_deref(), &HashMap::new());
        let rows = rows.finish();
        let (files, added, removed) = (d.diff.files.len(), d.diff.added(), d.diff.removed());
        let mut c = Self {
            named: SharedString::default(),
            whence: SharedString::default(),
            author: d.pr.author.clone().into(),
            description: match d.words.as_ref().and_then(|w| w.description.as_ref()) {
                Some(new) => new.text.clone(),
                None => d.pr.description.clone(),
            }
            .into(),
            words: d.words,
            words_at: d.words_at,
            files,
            added,
            removed,
            kinds,
            kind: None,
            uncommitted: d.uncommitted,
            source: Some(Source {
                rev: Some(
                    d.head.clone().unwrap_or_else(|| murdock_core::git::on_origin(&d.pr.source_branch)),
                ),
                diff: d.diff,
                comments: d.comments,
                comments_as_of: d.comments_as_of,
                comments_asked: d.comments_as_of,
                me: d.me,
                summary: d.summary,
                removing: HashSet::new(),
                unfolded: HashSet::new(),
                unseen: HashSet::new(),
                people: Arc::default(),
                drafts: d.drafts,
                files_go: d.files_go,
                writing: None,
                ahead: d.ahead,
                read_at: d.read_at,
                base: Some(d.sides.0).filter(|base| !base.is_empty()),
                opened: HashMap::new(),
                beside: Beside::default(),
            }),
            pr: Some(d.pr),
            opening: false,
            last_read: d.last_read,
            waiting: d.waiting,
            builds: d.builds,
            unbuilt: d.unbuilt,
            tasks: d.tasks,
            commits: d.commits,
            had: None,
            commit: None,
            tag: None,
            in_tags: Vec::new(),
            whole: HashSet::new(),
            local: None,
            films: films_in(&rows.rows),
            rows: Arc::new(rows.rows),
            row_file: Arc::new(rows.row_file),
            fit: rows.fit,
            highlights: Arc::new(Highlights::new()),
            colouring: Default::default(),
            file_list: rows.files,
            hunk_rows: rows.hunk_rows,
            browse: Browse::default(),
            repo: None,
            kept: kept_files.iter().filter_map(ShownArtifact::kept).collect(),
            kept_files,
            artifacts: d.artifacts.map(shown_artifacts),
            artifacts_unread: None,
            unknown: d.unknown,
            here: Here::default(),
        };
        c.here = Here::read(d.on_origin);
        c
    }

    pub fn sending(
        &self,
        id: u64,
        body: String,
        inline: Option<murdock_core::forge::InlineAnchor>,
        parent: Option<u64>,
    ) -> murdock_core::forge::Comment {
        let (author, author_avatar) = match (&self.pr, &self.source) {
            (Some(pr), Some(s)) => pr.me(&s.comments, s.me.as_ref()),
            _ => ("You".into(), None),
        };
        murdock_core::forge::Comment {
            id,
            author,
            author_is_me: true,
            author_avatar,
            body,
            created_on: "sending…".into(),
            parent,
            inline,
            ..Default::default()
        }
    }

    pub fn set_pending(&mut self, batch: murdock_core::review::pending::PendingComments) -> bool {
        let Some(pr) = self.pr.as_ref().filter(|_| self.kind.is_none()) else { return false };
        let Some(source) = self.source.as_mut() else { return false };
        source.comments.retain(|c| !c.pending);
        let me = pr.me(&source.comments, source.me.as_ref());
        let sending = |p: &murdock_core::forge::NewComment| {
            source.comments.iter().any(|c| {
                Stage::of(c.id) == Stage::Sending
                    && (&c.body, &c.inline, c.parent) == (&p.body, &p.inline, p.parent)
            })
        };
        source.summary = batch.summary;
        let batch: Vec<_> = batch.comments.into_iter().filter(|p| !sending(p)).collect();
        source.comments.extend(crate::session::pending_comments(batch, me));
        self.rebuild_rows();
        true
    }

    pub fn lay_comments(&mut self, edit: impl FnOnce(&mut Vec<murdock_core::forge::Comment>)) -> bool {
        if self.pr.is_none() || self.kind.is_some() {
            return false;
        }
        let Some(source) = self.source.as_mut() else { return false };
        edit(&mut source.comments);
        self.rebuild_rows();
        true
    }

    /// A picture of a comment was read, or is known not to come: it takes other room.
    pub fn pictures_came(&mut self) -> bool {
        if self.source.is_none() {
            return false;
        }
        self.rebuild_rows();
        true
    }

    pub fn set_removing(&mut self, ids: HashSet<u64>) -> bool {
        let Some(source) = self.source.as_mut().filter(|s| s.removing != ids) else { return false };
        source.removing = ids;
        self.rebuild_rows();
        true
    }

    pub fn unfold(&mut self, root: u64, show: bool) -> bool {
        let Some(source) = self.source.as_mut() else { return false };
        let changed = if show { source.unfolded.insert(root) } else { source.unfolded.remove(&root) };
        if changed {
            self.rebuild_rows();
        }
        changed
    }

    pub fn set_unseen(&mut self, ids: HashSet<u64>) -> bool {
        let Some(source) = self.source.as_mut().filter(|s| s.unseen != ids) else { return false };
        source.unseen = ids;
        self.rebuild_rows();
        true
    }

    pub fn fold_thread(&mut self, root: u64) {
        if let Some(source) = self.source.as_mut() {
            source.unfolded.remove(&root);
        }
    }

    pub fn wants_people(&self) -> bool {
        let Some(source) = self.source.as_ref().filter(|s| s.people.is_empty()) else { return false };
        source.comments.iter().any(|c| c.pending && c.body.contains('@'))
    }

    pub fn set_people(&mut self, people: &[murdock_core::forge::Member]) -> bool {
        let Some(source) = self.source.as_mut().filter(|s| *s.people != people) else { return false };
        source.people = Arc::new(people.to_vec());
        self.rebuild_rows();
        true
    }

    pub fn set_drafts(&mut self, drafts: Vec<Draft>) -> bool {
        let Some(source) = self.source.as_mut().filter(|s| s.drafts != drafts) else { return false };
        let drawn = |s: &Source| folded(&s.drafts, s.writing.as_ref());
        let before = drawn(source);
        source.drafts = drafts;
        if drawn(source) != before {
            self.rebuild_rows();
        }
        true
    }

    /// Drafts as they are kept. A read of the page that has not landed yet may have numbered them already: until it
    /// does, they stand where the page has them.
    pub fn drafts_read(&mut self, mut drafts: Vec<Draft>) -> bool {
        if let Some(Source { read_at: Some(read), drafts: here, .. }) = &self.source {
            let of_page = |on: &Place| match on {
                Place::Lines { anchor, head: Some(head) } => head.still(anchor, read),
                _ => true,
            };
            for d in drafts.iter_mut().filter(|d| !of_page(&d.on)) {
                if let Some(was) = here.iter().find(|h| h.id == d.id && of_page(&h.on)) {
                    d.on = was.on.clone();
                }
            }
        }
        self.set_drafts(drafts)
    }

    pub fn set_writing(&mut self, writing: Option<Writing>) -> bool {
        let Some(source) = self.source.as_mut().filter(|s| s.writing != writing) else { return false };
        source.writing = writing;
        self.rebuild_rows();
        true
    }

    pub fn room(&self) -> Option<usize> {
        self.source.as_ref()?.writing.as_ref()?;
        self.rows.iter().position(|r| matches!(r, DiffRow::Room { n: 0, .. }))
    }

    pub fn row_of(&self, comment: u64) -> Option<usize> {
        self.rows.iter().position(|r| match r {
            DiffRow::Comment { id, .. } => *id == comment,
            DiffRow::Resolved { ids, open, .. } => !open && ids.contains(&comment),
            _ => false,
        })
    }

    pub fn line_over(&self, comment: u64) -> Option<usize> {
        let head = self.row_of(comment)?;
        self.rows[..head].iter().rposition(|r| matches!(r, DiffRow::Line { .. }))
    }

    pub fn lines_of(&self, root: u64) -> Vec<usize> {
        let source = self.source.as_ref();
        let left_on = source.and_then(|s| s.comments.iter().find(|c| c.id == root)?.inline.as_ref());
        let here = |a: &InlineAnchor| {
            source.and_then(|s| s.ahead.as_deref()).map_or(Some(a.clone()), |x| x.to_local(a))
        };
        let (Some(last), Some(a)) = (self.line_over(root), left_on.and_then(here)) else { return Vec::new() };
        let first = a.range().map(|(first, _)| first);
        let covers = |r: &usize| match &self.rows[*r] {
            DiffRow::Line { old_no, new_no, .. } => {
                let no = if a.to.is_some() { new_no } else { old_no };
                no.zip(first).is_some_and(|(no, first)| no >= first)
            }
            _ => false,
        };
        let file = self.row_file[last];
        let before = (0..last)
            .rev()
            .take_while(|r| self.row_file[*r] == file && !matches!(self.rows[*r], DiffRow::Hunk { .. }));
        std::iter::once(last).chain(before.filter(covers)).collect()
    }

    pub fn thread_of(&self, id: u64) -> Vec<&Comment> {
        let Some(s) = self.source.as_ref() else { return Vec::new() };
        let live: Vec<&Comment> =
            s.comments.iter().filter(|x| !x.deleted && !s.removing.contains(&x.id)).collect();
        let threads = murdock_core::forge::conversations(&live);
        threads.into_iter().map(|(_, t)| t).find(|t| t.iter().any(|x| x.id == id)).unwrap_or_default()
    }

    pub fn comment_at(&self, row: usize) -> Option<u64> {
        match self.rows.get(row)? {
            DiffRow::Comment { id, .. } => Some(*id),
            DiffRow::Resolved { ids, .. } => ids.first().copied(),
            _ => None,
        }
    }

    pub fn line_of(&self, on: &Place) -> Option<usize> {
        let source = self.source.as_ref()?;
        let comment = |id: u64| self.row_of(id);
        match on {
            Place::Change => None,
            // One numbered by another read is on none of these lines.
            Place::Lines { anchor, head } => {
                let here = head.as_ref().zip(source.read_at.as_ref());
                here.is_none_or(|(head, read)| head.still(anchor, read)).then_some(())?;
                let line = place_at(&source.diff, source.ahead.as_deref(), anchor)?;
                let path = &anchor.path;
                let file = self.file_list.iter().position(|f| *f.path == **path)?;
                let is = |r: &DiffRow| matches!(r, DiffRow::Line { old_no, new_no, .. } if (*old_no, *new_no) == (line.old_no, line.new_no));
                self.rows.iter().zip(self.row_file.iter()).position(|(r, f)| *f == Some(file) && is(r))
            }
            Place::Reply { parent, .. } => comment(*parent),
            Place::Edit { comment: id } => comment(*id),
            Place::Held { id, body } => comment(held_now(&source.comments, *id, body)?),
        }
    }

    pub fn held_at(&self, on: &Place) -> Option<u64> {
        let Place::Held { id, body } = on else { return None };
        held_now(&self.source.as_ref()?.comments, *id, body)
    }

    pub fn same_place(&self, a: &Place, b: &Place) -> bool {
        match (a, b, &self.source) {
            (Place::Held { id, body }, Place::Held { id: other, body: says }, Some(s)) => {
                let now = held_now(&s.comments, *id, body);
                now.is_some() && now == held_now(&s.comments, *other, says)
            }
            _ => a.is(b),
        }
    }

    /// The rows of the comment's box that were lit in `before`, if any were. None where that is gone.
    pub fn box_lit(&self, before: &[DiffRow], lit: &HashSet<usize>) -> Option<Vec<usize>> {
        let in_box = lit.iter().find_map(|r| match before.get(*r)? {
            DiffRow::Comment { id, .. } => Some(*id),
            DiffRow::Resolved { ids, .. } => ids.first().copied(),
            _ => None,
        });
        let Some(id) = in_box else { return Some(Vec::new()) };
        // One the host has just answered for has another id in the same rows.
        if Stage::of(id) == Stage::Sending && self.row_of(id).is_none() {
            let same = before.len() == self.rows.len();
            return same.then(|| lit.iter().copied().filter(|r| before[*r].boxed()).collect());
        }
        Some(self.box_rows(self.row_of(id)?))
    }

    pub fn written_on(&self, room: usize) -> Option<(usize, usize)> {
        let source = self.source.as_ref()?;
        let Place::Lines { anchor, .. } = &source.writing.as_ref()?.on else { return None };
        let anchor = match source.ahead.as_deref() {
            Some(ahead) => ahead.to_local(anchor)?,
            None => anchor.clone(),
        };
        let last = room.checked_sub(1)?;
        let starts = |r: &DiffRow| match r {
            DiffRow::Line { old_no, new_no, .. } => {
                anchor.start_to.is_some_and(|n| *new_no == Some(n))
                    || anchor.start_from.is_some_and(|n| *old_no == Some(n))
            }
            _ => false,
        };
        let file = self.row_file.get(last);
        let first = (0..=last)
            .rev()
            .take_while(|r| self.row_file.get(*r) == file)
            .find(|r| self.rows.get(*r).is_some_and(starts));
        Some((first.unwrap_or(last), last))
    }

    pub fn loose_drafts(&self) -> Vec<(usize, &Draft)> {
        let Some(source) = self.source.as_ref().filter(|s| !s.drafts.is_empty()) else { return Vec::new() };
        let shown: HashSet<usize> = self
            .rows
            .iter()
            .filter_map(|r| if let DiffRow::Draft { ix, .. } = r { Some(*ix) } else { None })
            .collect();
        let open = |d: &Draft| source.writing.as_ref().is_some_and(|w| w.draft == d.id);
        let loose = source.drafts.iter().enumerate();
        loose.filter(|(ix, d)| !shown.contains(ix) && !open(d) && !d.on_its_way()).collect()
    }

    pub fn expand(&mut self, file: usize, hunk: usize, above: bool, text: &str) -> bool {
        self.grow(file, text, |f, lines| f.expand(hunk, above, EXPAND_LINES, lines))
    }

    pub fn expand_all(&mut self, file: usize, text: &str) -> bool {
        self.grow(file, text, |f, lines| {
            let mut changed = false;
            loop {
                let mut again = false;
                for h in (0..f.hunks.len()).rev() {
                    again |= f.expand(h, true, u32::MAX, lines);
                    again |= f.expand(h, false, u32::MAX, lines);
                }
                if !again {
                    return changed;
                }
                changed = true;
            }
        })
    }

    /// `more` shows more of the file, whose new side is `text`. False where nothing about its rows is new.
    fn grow(
        &mut self,
        file: usize,
        text: &str,
        more: impl FnOnce(&mut murdock_core::review::FileDiff, &[&str]) -> bool,
    ) -> bool {
        let Some(src) = &mut self.source else { return false };
        let Some(f) = src.diff.files.get_mut(file) else { return false };
        let lines: Vec<&str> = text.lines().collect();
        let shown = f.new_numbers();
        let grown = more(f, &lines);
        let opened = src.opened.entry(file).or_default();
        opened.more.extend(f.new_numbers().difference(&shown));
        let read = std::mem::replace(&mut opened.len, lines.len()) != lines.len();
        if grown || read {
            self.rebuild_rows();
        }
        grown || read
    }

    fn rebuild_rows(&mut self) {
        let Some(src) = &self.source else { return };
        let mut rows = Rows::new(self.fit.clone());
        rows.removing = src.removing.clone();
        rows.unfolded = src.unfolded.clone();
        rows.unseen = src.unseen.clone();
        rows.people = src.people.clone();
        rows.drafts = folded(&src.drafts, src.writing.as_ref());
        rows.drafts.iter_mut().for_each(|(_, d)| d.on = place_now(&src.comments, &d.on));
        rows.writing = src.writing.clone();
        rows.writing.iter_mut().for_each(|w| w.on = place_now(&src.comments, &w.on));
        let kept = murdock_core::forge::artifacts::kept_as(self.artifact_list().iter().map(|s| &s.a));
        push_diff(&mut rows, &src.diff, (&src.comments, &kept), src.ahead.as_deref(), &src.opened);
        let rows = rows.finish();
        self.films = films_in(&rows.rows);
        self.rows = Arc::new(rows.rows);
        self.row_file = Arc::new(rows.row_file);
        self.file_list = rows.files;
        self.hunk_rows = rows.hunk_rows;
        for ix in 0..self.browse.outside.len() {
            self.push_outside(ix);
        }
    }

    pub fn fit_boxes(&mut self) -> Option<Vec<usize>> {
        let fit = box_fits();
        if self.fit == fit {
            return None;
        }
        self.fit = fit;
        let before = self.rows.clone();
        if self.source.is_none() || !before.iter().any(DiffRow::wrapped) {
            return None;
        }
        self.rebuild_rows();
        let fixed: Vec<usize> = (0..self.rows.len()).filter(|&i| !self.rows[i].wrapped()).collect();
        let mut seen = 0;
        let at = |row: &DiffRow| {
            seen += usize::from(!row.wrapped());
            fixed.get(seen.saturating_sub(1)).copied().unwrap_or(0)
        };
        Some(before.iter().map(at).collect())
    }

    pub fn row_at_line(&self, file: usize, line: Option<u32>) -> usize {
        let Some(head) = self.file_list.get(file).map(|f| f.row) else { return 0 };
        let Some(line) = line else { return head };
        (head + 1..self.rows.len())
            .take_while(|r| self.row_file.get(*r).copied().flatten() == Some(file))
            .find(|r| {
                matches!(&self.rows[*r], DiffRow::Line { kind, new_no: Some(n), .. }
                    if *kind != LineKind::Removed && *n == line)
            })
            .unwrap_or(head)
    }

    pub fn diff_files(&self) -> usize {
        self.file_list.len() - self.browse.outside.len()
    }

    pub fn is_outside(&self, file: usize) -> bool {
        (self.diff_files()..self.file_list.len()).contains(&file)
    }

    pub fn open_outside(&mut self, file: Outside) -> usize {
        if let Some(ix) = self.file_list.iter().position(|f| f.path == file.path) {
            return ix;
        }
        self.browse.outside.push(file);
        self.push_outside(self.browse.outside.len() - 1)
    }

    /// Whether the lines of the base have the same numbers in both reads.
    pub fn same_base(&self, other: &Change) -> bool {
        let base = |c: &Change| c.source.as_ref().and_then(|s| s.base.clone());
        base(self).is_some_and(|mine| base(other) == Some(mine))
    }

    /// What a page read again, `again`, has to have beside its diff (`carry_over`) to show what `self` shows.
    /// `tabs`: the files somebody has open.
    pub fn asks(&self, again: &Change, tabs: &HashSet<usize>) -> Vec<Ask> {
        if again.repo.is_some() {
            return Vec::new();
        }
        let Some(source) = &self.source else { return Vec::new() };
        let files = Files::of(self, again);
        let gone = |file: usize| {
            let added = source.diff.files.get(file).is_some_and(|f| f.status == FileStatus::Added);
            (added || tabs.contains(&file)) && files.now(file).is_none()
        };
        if let Some(since) = self.commit()
            && again.commit().is_some_and(|now| now != since)
            && again.renamed_since(self).is_none()
            && (0..self.file_list.len()).any(gone)
        {
            // Before the rest, which goes by it.
            return vec![Ask::Renamed(since.to_string())];
        }
        let sides = source.opened.keys().filter_map(|file| files.now(*file)).map(Ask::Side);
        let same = self.same_files(again);
        let read = |file: &usize| same && self.outside_at(*file).is_some_and(Outside::is_read);
        let outside = self.outside_now(&files, tabs).into_iter().filter(|file| !read(file));
        let outside =
            outside.map(|file| Ask::Outside(self.file_list[file].path.clone(), self.base_name(file, again)));
        let repo = (!same && self.browse.repo.is_some()).then_some(Ask::Repo);
        sides.chain(outside).chain(repo).collect()
    }

    /// The lines that are here of a file as it is now, by their numbers in it.
    pub fn shown_of(&self, file: usize) -> Vec<(u32, SharedString)> {
        if let Some(outside) = self.outside_at(file) {
            return (1..).zip(outside.lines.iter().cloned()).collect();
        }
        let own = self.rows.iter().zip(self.row_file.iter()).filter(|(_, of)| **of == Some(file));
        own.filter_map(|(row, _)| match row {
            DiffRow::Line { new_no: Some(no), text, .. } => Some((*no, text.whole().clone())),
            _ => None,
        })
        .collect()
    }

    fn outside_at(&self, file: usize) -> Option<&Outside> {
        self.browse.outside.get(file.checked_sub(self.diff_files())?)
    }

    /// The files somebody has open that are not of the change read again.
    fn outside_now(&self, files: &Files, tabs: &HashSet<usize>) -> Vec<usize> {
        (0..self.file_list.len()).filter(|file| tabs.contains(file) && files.now(*file).is_none()).collect()
    }

    /// The name the base has a renamed file under.
    pub fn base_of(&self, file: usize) -> Option<SharedString> {
        let file = self.source.as_ref()?.diff.files.get(file)?;
        let name = file.old_path.as_ref().filter(|_| file.status == FileStatus::Renamed)?;
        Some(name.clone().into())
    }

    /// The new names of what was renamed since `was` was read, by the old ones.
    pub fn renamed_since(&self, was: &Change) -> Option<&HashMap<String, String>> {
        let renamed = self.source.as_ref()?.beside.renamed.as_ref()?;
        (was.commit() == Some(renamed.since.as_str())).then_some(&renamed.to)
    }

    /// The name it was given since, or the one the base has it under, where no other file of either page has that.
    fn base_name(&self, file: usize, again: &Change) -> Option<SharedString> {
        let taken = |c: &Change, name: &SharedString| c.file_list.iter().any(|f| f.path == *name);
        let since = again.renamed_since(self).and_then(|to| to.get(self.file_list[file].path.as_ref()));
        since
            .map(|name| name.clone().into())
            .or_else(|| self.base_of(file))
            .filter(|name| !taken(self, name) && !taken(again, name))
    }

    /// A file by the path it had on a page read before, and the one the base had it under.
    pub fn file_called(&self, path: &SharedString, base: Option<&SharedString>) -> Option<usize> {
        let at = |path: &SharedString| self.file_list.iter().position(|f| f.path == *path);
        let was = |file: &usize| self.base_of(*file).is_some_and(|name| name == *path || Some(&name) == base);
        at(path).or_else(|| (0..self.diff_files()).find(was)).or_else(|| at(base?))
    }

    /// Whether both were read at one commit, so that every file of the repository is the same.
    fn same_files(&self, other: &Change) -> bool {
        self.commit().is_some_and(|mine| other.commit() == Some(mine))
    }

    /// The commit it was read at, where it is one.
    fn commit(&self) -> Option<&str> {
        self.read_at().filter(|r| r.bytes().all(|b| b.is_ascii_hexdigit()))
    }

    /// What a person did on the page, and what is read apart from it, once it was read again. `tabs`: the files of
    /// `before` somebody has open.
    pub fn carry_over(&mut self, before: &Change, tabs: &HashSet<usize>) {
        if self.repo.is_some() {
            return;
        }
        let beside = self.source.as_mut().map(|s| {
            let renamed = s.beside.renamed.clone();
            std::mem::replace(&mut s.beside, Beside { renamed, ..Default::default() })
        });
        let beside = beside.unwrap_or_default();
        self.show_again(before, &beside.sides);
        self.carry_browse(before, beside, tabs);
        self.had = before.had.clone();
        // As they were until they are read again.
        self.artifacts = self.artifacts.take().or_else(|| before.artifacts.clone());
    }

    fn show_again(&mut self, before: &Change, sides: &HashMap<usize, String>) {
        if sides.is_empty() {
            return;
        }
        let (files, same_base) = (Files::of(before, self), self.same_base(before));
        let (Some(source), Some(was)) = (&mut self.source, &before.source) else { return };
        for (file, opened) in &was.opened {
            let Some(now) = files.now(*file) else { continue };
            let (Some(text), Some(diff)) = (sides.get(&now), source.diff.files.get_mut(now)) else {
                continue;
            };
            let side: Vec<&str> = text.lines().collect();
            let shown = diff.new_numbers();
            diff.show_again(&was.diff.files[*file], &opened.more, &side, same_base);
            let more = diff.new_numbers().difference(&shown).copied().collect();
            source.opened.insert(now, Opened { len: side.len(), more });
        }
    }

    fn carry_browse(&mut self, before: &Change, mut beside: Beside, tabs: &HashSet<usize>) {
        let same = self.same_files(before);
        let now = |file: usize| {
            let path = &before.file_list[file].path;
            let was = || before.outside_at(file).filter(|_| same).cloned();
            beside.outside.remove(path).or_else(was).unwrap_or_else(|| Outside::says(path.clone(), UNREAD))
        };
        let outside = before.outside_now(&Files::of(before, self), tabs).into_iter().map(now).collect();
        let repo = beside.repo.or_else(|| before.browse.repo.clone().filter(|_| same));
        self.browse = Browse { on: before.browse.on && repo.is_some(), repo, outside };
        if let (Some(source), Some(was)) = (&mut self.source, &before.source) {
            source.unfolded = was.unfolded.clone();
            source.unseen = was.unseen.clone();
            source.removing = was.removing.clone();
            source.people = was.people.clone();
            source.writing = was.writing.clone().map(|mut writing| {
                let moved = beside.places.into_iter().find(|(was, _)| *was == writing.on);
                writing.on = moved.map_or(writing.on, |(_, now)| now);
                writing
            });
        }
        self.rebuild_rows();
    }

    fn push_outside(&mut self, ix: usize) -> usize {
        let Some(o) = self.browse.outside.get(ix).cloned() else { return self.file_list.len() };
        let file = self.file_list.len();
        let (rows, row_file) = (Arc::make_mut(&mut self.rows), Arc::make_mut(&mut self.row_file));
        self.file_list.push(FileEntry {
            path: o.path.clone(),
            status: FileStatus::Modified,
            row: rows.len(),
        });
        rows.push(DiffRow::File {
            path: o.path.clone(),
            old_path: None,
            binary: false,
            held: false,
            added: 0,
            removed: 0,
        });
        row_file.push(Some(file));
        for (n, text) in o.lines.iter().enumerate() {
            let no = Some(n as u32 + 1);
            rows.push(DiffRow::Line {
                kind: LineKind::Context,
                old_no: no,
                new_no: no,
                text: text.clone().into(),
                emphasis: Vec::new(),
                unpushed: false,
            });
            row_file.push(Some(file));
        }
        if let Some(syntax) = o.syntax {
            Arc::make_mut(&mut self.highlights).insert(file, syntax);
        }
        file
    }

    pub fn box_rows(&self, row: usize) -> Vec<usize> {
        let edge = |r: usize| match self.rows.get(r) {
            Some(
                DiffRow::Comment { at, .. }
                | DiffRow::CommentLine { at, .. }
                | DiffRow::CommentFoot { at, .. }
                | DiffRow::Air { at, .. }
                | DiffRow::Resolved { at, .. }
                | DiffRow::Draft { at, .. }
                | DiffRow::Room { boxed: true, at, .. },
            ) => Some(*at),
            _ => None,
        };
        if edge(row).is_none() {
            return Vec::new();
        }
        let mut from = row;
        while !edge(from).is_some_and(InBox::opens) {
            match from.checked_sub(1).filter(|r| edge(*r).is_some_and(|a| !a.closes())) {
                Some(prev) => from = prev,
                None => break,
            }
        }
        let mut to = row;
        while !edge(to).is_some_and(InBox::closes) {
            match Some(to + 1).filter(|r| edge(*r).is_some_and(|a| !a.opens())) {
                Some(next) => to = next,
                None => break,
            }
        }
        (from..=to).collect()
    }

    pub fn is_commit(&self) -> bool {
        self.commit.is_some()
    }

    pub fn branch(&self) -> Option<&str> {
        match (&self.pr, &self.local) {
            (Some(pr), _) => Some(pr.source_branch.as_str()),
            (None, Some(l)) => Some(l.branch.as_str()),
            (None, None) => None,
        }
    }

    pub fn hunk_of(&self, row: usize) -> Option<&str> {
        self.hunk_rows.iter().find(|(_, rows)| rows.contains(&row)).map(|(id, _)| id.as_str())
    }

    /// Where in `rows` next and previous change stop: at each change with the lines git leaves over it, however
    /// much of the file is opened round it, and at the heading where that is all there is over it.
    pub fn stops(&self, rows: &[usize]) -> Vec<usize> {
        let (mut out, mut start, mut lines, mut last) = (Vec::new(), None, Vec::new(), None::<usize>);
        for (at, row) in rows.iter().enumerate() {
            match self.rows.get(*row) {
                Some(DiffRow::Hunk { .. }) => {
                    (start, last) = (Some(at), None);
                    lines.clear();
                }
                Some(DiffRow::Line { kind, .. }) => {
                    let start = *start.get_or_insert(at);
                    let n = lines.len();
                    lines.push(at);
                    if *kind == LineKind::Context {
                        continue;
                    }
                    if last.is_none_or(|last| n - last - 1 > 2 * CONTEXT) {
                        out.push(if n > CONTEXT { lines[n - CONTEXT] } else { start });
                    }
                    last = Some(n);
                }
                _ => {}
            }
        }
        out
    }

    pub fn locate(&self, path: &str, line: Option<u32>) -> Option<(usize, usize)> {
        let file = self.file_list.iter().position(|f| f.path.as_ref() == path)?;
        Some((file, self.row_at_line(file, line)))
    }

    pub fn file_at(&self, row: usize) -> Option<&FileEntry> {
        self.file_list.get(self.row_file.get(row).copied().flatten()?)
    }

    pub fn line_at(&self, ix: usize) -> Option<Struck> {
        let DiffRow::Line { new_no: Some(no), text, .. } = self.rows.get(ix)? else {
            return None;
        };
        let path = self.file_at(ix)?.path.clone();
        Some(Struck { path, no: *no, text: text.whole().clone() })
    }

    /// A pull request as the list has it, before its page is read: its words and its people, and none of its files.
    pub fn early(pr: PullRequest) -> Self {
        Self {
            author: pr.author.clone().into(),
            description: pr.description.clone().into(),
            pr: Some(pr),
            ..Self::of_diff(
                Diff { scope: murdock_core::review::Scope::PullRequest(0), files: Vec::new() },
                &Default::default(),
            )
        }
    }

    /// A change with nothing but its files, which no host has: whoever calls says what it is.
    fn of_diff(mut diff: Diff, docs: &crate::session::Docs) -> Self {
        if docs.settings.order == murdock_core::review::settings::Order::Review {
            murdock_core::review::order::for_review(&mut diff, &docs.kinds);
        }
        diff.hold_back(murdock_core::review::SHOWN_LINES);
        let kinds = kinds::split(&diff, &docs.kinds);
        let mut rows = Rows::new(box_fits());
        push_diff(&mut rows, &diff, (&[], &HashSet::new()), None, &HashMap::new());
        let rows = rows.finish();
        let (files, added, removed) = (diff.files.len(), diff.added(), diff.removed());
        Self {
            named: SharedString::default(),
            whence: SharedString::default(),
            author: SharedString::default(),
            description: Default::default(),
            words: None,
            words_at: None,
            pr: None,
            opening: false,
            last_read: None,
            waiting: Vec::new(),
            builds: Vec::new(),
            unbuilt: None,
            tasks: Default::default(),
            commits: Vec::new(),
            had: None,
            commit: None,
            tag: None,
            in_tags: Vec::new(),
            whole: HashSet::new(),
            files,
            added,
            removed,
            kinds,
            kind: None,
            uncommitted: 0,
            source: Some(Source {
                rev: None,
                diff,
                comments: Vec::new(),
                comments_as_of: AsOf::default(),
                comments_asked: AsOf::default(),
                me: None,
                summary: String::new(),
                removing: HashSet::new(),
                unfolded: HashSet::new(),
                unseen: HashSet::new(),
                people: Arc::default(),
                drafts: Vec::new(),
                files_go: murdock_core::artifact_files::goes::Goes::Nowhere(
                    murdock_core::artifact_files::goes::Why::NoPlace { tries: false },
                ),
                writing: None,
                ahead: None,
                read_at: None,
                base: None,
                opened: HashMap::new(),
                beside: Beside::default(),
            }),
            local: None,
            films: films_in(&rows.rows),
            rows: Arc::new(rows.rows),
            row_file: Arc::new(rows.row_file),
            fit: rows.fit,
            highlights: Arc::new(Highlights::new()),
            colouring: Default::default(),
            file_list: rows.files,
            hunk_rows: rows.hunk_rows,
            browse: Browse::default(),
            repo: None,
            kept: Vec::new(),
            kept_files: Vec::new(),
            artifacts: None,
            artifacts_unread: None,
            unknown: false,
            here: Here::default(),
        }
    }

    fn at_rev(mut self, rev: String) -> Self {
        if let Some(source) = &mut self.source {
            source.rev = Some(rev);
        }
        self
    }

    pub fn from_local_pr(d: DraftDetail) -> Self {
        let DraftDetail { local: l, diff, docs, commits, uncommitted } = d;
        let mut c = Self {
            named: l.title.clone().into(),
            whence: l.branch.clone().into(),
            author: "you".into(),
            description: l.description.clone().into(),
            commits,
            uncommitted,
            kept: docs.kept_files.iter().filter_map(ShownArtifact::kept).collect(),
            ..Self::of_diff(diff, &docs).at_rev(l.head.clone())
        };
        (c.local, c.kept_files) = (Some(l), docs.kept_files);
        c
    }

    /// This draft, or a page of one kind of its files, is `pr` now, as the host answered the push. What was read of the
    /// code stands.
    pub fn opens(&mut self, pr: PullRequest, task_keys: Vec<String>) {
        if self.kind.is_some() {
            self.whence = format!("#{} {} → {}", pr.id, pr.source_branch, pr.goes_to()).into();
            return;
        }
        self.author = pr.author.clone().into();
        self.description = pr.description.clone().into();
        self.tasks.keys = task_keys;
        (self.local, self.words) = (None, None);
        (self.pr, self.opening) = (Some(pr), true);
    }

    pub fn from_tag(page: TagPage) -> Self {
        let commit = page.detail.commit.clone();
        let scope = murdock_core::review::Scope::Commit(commit.sha.clone());
        let diff = Diff { scope, files: Vec::new() };
        let mut change = Self::from_commit(CommitDetail { commit, diff, docs: Default::default() });
        (change.named, change.whence) = (page.detail.tag.name.clone().into(), SharedString::default());
        (change.commit, change.source) = (None, None);
        change.tag = Some(Box::new(page));
        change
    }

    pub fn from_commit(d: CommitDetail) -> Self {
        let c = Self::of_diff(d.diff, &d.docs).at_rev(d.commit.sha.clone());
        Self {
            named: d.commit.message.subject.clone().into(),
            whence: d.commit.short().to_string().into(),
            author: d.commit.author.clone().into(),
            description: murdock_core::git::strip_trailers(&d.commit.message.body).into(),
            commit: Some(d.commit),
            ..c
        }
    }
}

impl Change {
    /// A repository's page, or one file of it.
    pub fn of_repo(name: &str, page: Arc<RepoPage>, file: Option<Outside>) -> Self {
        let diff =
            Diff { scope: murdock_core::review::Scope::Commit(page.commit.sha.clone()), files: Vec::new() };
        let read = CommitDetail { commit: page.commit.clone(), diff, docs: Default::default() };
        let mut c = Self::from_commit(read);
        c.commit = None;
        c.description = page.readme.as_ref().map(|(_, text)| text.clone()).unwrap_or_default();
        (c.named, c.whence) = (name.to_string().into(), page.at.branch.clone().into());
        c.browse = Browse { on: true, repo: Some(page.paths.clone()), outside: Vec::new() };
        c.repo = Some(page);
        if let Some(file) = file {
            c.open_outside(file);
        }
        c
    }

    /// The title as drawn: a pull request's own, drawn from the one copy of its facts and the presses
    /// out (`Main::draw_prs`), so the page has no second copy of it.
    pub fn title(&self) -> SharedString {
        if let Some(new) = self.words.as_ref().and_then(|w| w.title.as_ref()) {
            return new.text.clone().into();
        }
        match &self.pr {
            Some(pr) => pr.title.clone().into(),
            None => self.named.clone(),
        }
    }

    /// Where it is from and where it goes, said by the pull request as it is held now: a merge changes that under a
    /// page that was read before it. Its place in a stack is beside it, counted by what is open here: the host's own
    /// count has what merged too.
    pub fn subtitle(&self) -> SharedString {
        let Some(pr) = &self.pr else { return self.whence.clone() };
        format!("{} → {}", pr.source_branch, pr.goes_to()).into()
    }

    /// What `origin/<branch>` says now, read at `refs.asked`: laid on the page where it was asked
    /// after what the page holds. True when it was.
    pub fn lay_refs(&mut self, refs: OnOrigin) -> bool {
        if !self.here.known || !refs.asked.is_after(self.here.refs.asked) {
            return false;
        }
        let ahead = refs.ahead.clone();
        let mut rows = HashSet::new();
        for (ix, row) in self.rows.iter().enumerate() {
            let DiffRow::Line { kind, old_no, new_no, unpushed: true, .. } = row else { continue };
            let Some(file) = self.file_at(ix) else { continue };
            if ahead.as_ref().is_none_or(|a| !a.unpushed(&file.path, *kind, *old_no, *new_no)) {
                rows.insert(ix);
            }
        }
        self.here.rows = Arc::new(rows);
        self.here.files = Arc::new(refs.files.clone());
        self.here.refs = refs;
        true
    }

    /// A read of this page landed in place of `was`: where `was` read the refs later and at the
    /// same commit, the page keeps what they said, so a read asked before a push and landing after
    /// it takes no push back.
    pub fn keeps_refs_of(&mut self, was: &Change) {
        if self.read_at().is_some() && self.read_at() == was.read_at() {
            self.lay_refs(was.here.refs.clone());
        }
    }

    /// A read of this page landed in place of `was`: where it asked for the comments before `was` last did, those of
    /// `was` stay, the held ones too, so it takes off no comment that was sent meanwhile. True where it heard what
    /// those lack, so they are to be read again.
    pub fn keeps_comments_of(&mut self, was: &Change) -> bool {
        let (Some(read), Some(was)) = (&mut self.source, &was.source) else { return false };
        if !was.comments_asked.is_after(read.comments_as_of) {
            return false;
        }
        let lack = read.comments_as_of.is_after(was.comments_as_of);
        (read.comments_as_of, read.comments_asked) = (was.comments_as_of, was.comments_asked);
        read.summary = was.summary.clone();
        let comments = was.comments.clone();
        self.lay_comments(|all| *all = comments) && lack
    }

    /// Until this read's artifacts are read, the page keeps the ones it showed. A list that was
    /// read is the answer, an empty one too: a removed artifact goes.
    pub fn keeps_artifacts_of(&mut self, was: &Change) {
        if self.artifacts.is_none() && self.pr.as_ref().map(|p| p.id) == was.pr.as_ref().map(|p| p.id) {
            self.artifacts = was.artifacts.clone();
        }
    }

    /// They are read again after the page shows, and stand as they were until then.
    pub fn keeps_tags_of(&mut self, was: &Change) {
        self.in_tags = was.in_tags.clone();
    }

    /// Where the host did not say what builds the same commit has, they stand as last read.
    pub fn keeps_builds_of(&mut self, was: &Change) {
        if self.unbuilt == Some(Unbuilt::Unread) && self.builds.is_empty() && self.read_at() == was.read_at()
        {
            self.builds = was.builds.clone();
        }
    }

    pub fn keeps_whole_of(&mut self, was: &Change) {
        self.whole = was.whole.clone();
    }

    pub fn flip_whole(&mut self, list: Long) {
        if !self.whole.remove(&list) {
            self.whole.insert(list);
        }
    }

    pub fn artifact_list(&self) -> &[ShownArtifact] {
        self.artifacts.as_deref().unwrap_or_default()
    }

    pub fn read_at(&self) -> Option<&str> {
        self.source.as_ref().and_then(|s| s.rev.as_deref())
    }

    /// The commits the host has of it, by hash.
    pub fn shas(&self) -> HashSet<String> {
        self.commits.iter().filter(|r| !r.unpushed).map(|r| r.commit.sha.clone()).collect()
    }

    pub fn is_new(&self, row: &CommitRow) -> bool {
        !row.unpushed && self.had.as_ref().is_some_and(|had| !had.contains(&row.commit.sha))
    }

    /// Whether `row`, one of the page's commits, is drawn not pushed.
    pub fn commit_unpushed(&self, row: &CommitRow, push: &PushView) -> bool {
        row.unpushed
            && (!self.here.known || self.here.refs.lacks(&row.commit.sha))
            && !push.sent(&row.commit.sha)
    }

    /// What the page's lines are drawn as.
    pub fn pushed(&self, push: &PushView) -> Pushed {
        Pushed {
            known: self.here.known,
            all: (self.here.known && self.here.refs.ahead.is_none())
                || self.read_at().is_some_and(|at| push.sent(at)),
            rows: self.here.rows.clone(),
            files: self.here.files.clone(),
        }
    }

    /// The head's "lines not pushed" mark.
    pub fn not_pushed(&self, push: &PushView) -> NotPushed<'_> {
        let ahead = match self.here.known {
            true => self.here.refs.ahead.as_deref(),
            false => self.source.as_ref().and_then(|s| s.ahead.as_deref()),
        };
        let Some(ahead) = ahead else { return NotPushed::No };
        if self.read_at().is_some_and(|at| push.sent(at)) {
            return NotPushed::No;
        }
        match self.commits.iter().any(|r| r.unpushed && push.sent(&r.commit.sha)) {
            true => NotPushed::Some,
            false => NotPushed::Lines(ahead),
        }
    }

    /// A title shown before a change that is no pull request has it written.
    pub fn name(&mut self, title: impl Into<SharedString>) {
        self.named = title.into();
    }

    pub fn as_kind(&mut self, kind: Kind) {
        self.named = format!("{} of {}", kind.label(), self.title()).into();
        let from = self.subtitle();
        if let Some(pr) = self.pr.take() {
            self.whence = format!("#{} {from}", pr.id).into();
        }
        self.description = Default::default();
        self.builds.clear();
        self.unbuilt = None;
        self.tasks = Default::default();
        self.commits.clear();
        self.kind = Some(kind);
    }

    pub fn from_worktree(d: WorktreeDetail) -> Self {
        let c = Self::of_diff(d.diff, &d.docs);
        Self {
            named: format!("Uncommitted on {}", d.branch).into(),
            whence: d.root.display().to_string().into(),
            uncommitted: c.files,
            ..c
        }
    }
}

fn push_diff(
    rows: &mut Rows,
    diff: &Diff,
    (comments, kept): (&[Comment], &HashSet<u64>),
    ahead: Option<&Ahead>,
    opened: &HashMap<usize, Opened>,
) {
    let live: Vec<&Comment> = comments.iter().filter(|c| !c.deleted).collect();
    let (on_code, general): (Vec<_>, Vec<_>) = conversations(&live)
        .into_iter()
        .filter(|(_, th)| !murdock_core::forge::artifacts::announces(th, kept))
        .map(|(_, th)| (place(diff, ahead, th[0]), th))
        .partition(|(at, _)| at.is_some());
    if !general.is_empty() {
        rows.push(DiffRow::Section, None);
        for (_, th) in &general {
            push_box(rows, th, false, None);
        }
    }
    for (_, th) in &on_code {
        let anchor = th[0].inline.as_ref().and_then(|a| ahead.map_or(Some(a.clone()), |x| x.to_local(a)));
        if let Some((first, last)) = anchor.as_ref().and_then(InlineAnchor::range) {
            rows.ranges.insert(th[0].id, format!("Lines {first}–{last}").into());
        }
    }
    for f in &diff.files {
        let (added, removed) = (f.lines_of(LineKind::Added), f.lines_of(LineKind::Removed));
        let file = rows.files.len();
        rows.files.push(FileEntry { path: f.path.clone().into(), status: f.status, row: rows.rows.len() });
        rows.push(
            DiffRow::File {
                path: f.path.clone().into(),
                old_path: f.old_path.clone().map(Into::into),
                binary: f.binary,
                held: f.held.is_some(),
                added,
                removed,
            },
            Some(file),
        );
        for (hix, h) in f.hunks.iter().enumerate() {
            let grow = f.hides(hix, opened.get(&file).map(|o| o.len));
            match f.hunks.len() == 1 && grow == (false, false) {
                // The whole file is shown: there is nothing between two parts to say.
                true => rows.begin_hunk(h.id.clone()),
                false => rows.push(
                    DiffRow::Hunk {
                        id: h.id.clone().into(),
                        context: h.context.clone().into(),
                        file,
                        hunk: hix,
                        grow,
                    },
                    Some(file),
                ),
            }
            for l in &h.lines {
                rows.push(
                    DiffRow::Line {
                        kind: l.kind,
                        old_no: l.old_no,
                        new_no: l.new_no,
                        text: l.text.clone().into(),
                        emphasis: l.emphasis.clone(),
                        unpushed: ahead.is_some_and(|x| x.unpushed(&f.path, l.kind, l.old_no, l.new_no)),
                    },
                    Some(file),
                );
                let here = |on: &Place| match on {
                    Place::Lines { anchor, .. } => {
                        place_at(diff, ahead, anchor).is_some_and(|x| std::ptr::eq(x, l))
                    }
                    _ => false,
                };
                if rows.writing.is_some() {
                    rows.push_room(here, false, Some(file));
                }
                if !rows.drafts.is_empty() {
                    rows.push_drafts(here, InBox::Only, Some(file));
                }
                for (at, th) in &on_code {
                    if !at.is_some_and(|x| std::ptr::eq(x, l)) {
                        continue;
                    }
                    push_box(rows, th, true, Some(file));
                }
            }
        }
    }
}

fn place<'a>(diff: &'a Diff, ahead: Option<&Ahead>, c: &Comment) -> Option<&'a Line> {
    place_at(diff, ahead, c.inline.as_ref()?)
}

fn place_at<'a>(diff: &'a Diff, ahead: Option<&Ahead>, a: &InlineAnchor) -> Option<&'a Line> {
    let a = match ahead {
        Some(ahead) => ahead.to_local(a)?,
        None => a.clone(),
    };
    diff.locate(&a.path, a.to, a.from).map(|(_, line)| line)
}

fn body_lines(text: &str, fit: &Measure) -> Vec<BodyRow> {
    use murdock_core::artifact_files::{Found, found};
    let mut out: Vec<BodyRow> = Vec::new();
    for (at, (apart, block)) in markdown::comment(text).into_iter().enumerate() {
        if apart && !out.is_empty() {
            out.push(BodyRow::default());
        }
        let (text, shape) = match block {
            Block::Heading { text, .. } => (text, Shape { heading: true, ..Shape::default() }),
            Block::Quote(text) => (text, Shape { quote: true, ..Shape::default() }),
            Block::Item { depth, under, marker, text } => {
                let (digits, marker) = (marker.digits(), Some(marker.says().into()));
                (text, Shape { indent: depth, under, marker, item: true, digits, ..Shape::default() })
            }
            Block::Picture { url, fallback, caption, .. } => {
                let film = found(&url) == Some(Found::Recording);
                let height = match film {
                    true => Some(crate::ui::film_height(fit.room)),
                    false => crate::ui::picture_height(&url, fit.room)
                        .or_else(|| crate::ui::coming_height(&url, fit.room)),
                };
                let says = caption.map(Prose::plain);
                match height {
                    Some(h) => {
                        let film = film.then(|| (at, fallback.text.clone()));
                        out.extend(picture_rows(url, h, fit).map(|mut row| {
                            row.shape.film = film.clone();
                            row
                        }));
                        let Some(says) = says else { continue };
                        (says, Shape { muted: true, ..Shape::default() })
                    }
                    None => (markdown::unread(&fallback), Shape { muted: true, ..Shape::default() }),
                }
            }
            Block::Diagram(ref text) if let Some(rows) = chart_rows(&text.text, fit) => {
                out.extend(rows);
                match murdock_core::forge::charts::stays(&text.text) {
                    Some(says) => (Prose::plain(says), Shape { quote: true, ..Shape::default() }),
                    None => continue,
                }
            }
            // A row of a file takes no press: the same comment on the Overview shows the text.
            Block::Diagram(ref text) if murdock_core::diagram::kept::too_large(&text.text) => (
                Prose::plain(format!("{} {}", crate::app::diagrams::TOO_LARGE, "The Overview has its text.")),
                Shape { quote: true, ..Shape::default() },
            ),
            Block::Code(text) | Block::Diagram(text) | Block::Table { source: text, .. } => {
                let from = out.len();
                out.extend(text.text.split('\n').flat_map(|line| code_lines(line, fit.cols)));
                close_block(&mut out, from);
                continue;
            }
            Block::Paragraph(text) => match murdock_core::forge::charts::says(&text.text) {
                Some(says) => (Prose::plain(says), Shape { quote: true, ..Shape::default() }),
                None => (text, Shape::default()),
            },
            Block::Rule => (Prose::plain("———"), Shape::default()),
        };
        let more: usize = shape.under.iter().chain([&shape.digits]).map(|n| n.saturating_sub(1)).sum();
        let wider = (more * fit.glyph('0', false)).div_ceil(100);
        let gaps = shape.under.iter().filter(|digits| **digits > 0).count();
        let aside = SHAPE_COLS * (shape.under.len() + usize::from(shape.item || shape.quote)) + gaps + wider;
        let lines = wrapped(&text.linked(None), &fit.less(aside), shape.heading);
        for (n, (tie, text)) in lines.into_iter().enumerate() {
            let marker = shape.marker.clone().filter(|_| n == 0);
            out.push(BodyRow { text, shape: Shape { marker, tie, ..shape.clone() }, block: None });
        }
    }
    out
}

fn picture_rows(url: String, h: f32, fit: &Measure) -> impl Iterator<Item = BodyRow> {
    let url = SharedString::from(url);
    let room = fit.room;
    (0..(h / DIFF_ROW_H).ceil() as usize).map(move |n| BodyRow {
        shape: Shape { picture: Some((url.clone(), room, n)), ..Shape::default() },
        ..BodyRow::default()
    })
}

fn chart_rows(source: &str, fit: &Measure) -> Option<impl Iterator<Item = BodyRow>> {
    let url = murdock_core::diagram::kept::address(source);
    let h = crate::ui::picture_height(&url, fit.room)?;
    Some(picture_rows(url, h, fit))
}

const SHAPE_STEP: f32 = 16.;
const SHAPE_COLS: usize = 3;

#[derive(Clone, Default)]
pub struct BodyRow {
    text: Prose,
    shape: Shape,
    block: Option<Slab>,
}

fn close_block(out: &mut [BodyRow], from: usize) {
    let last = out.len().saturating_sub(1);
    for (i, row) in out.iter_mut().enumerate().skip(from) {
        row.block = Some(Slab { top: i == from, bottom: i == last });
    }
}

fn code_lines(line: &str, cols: usize) -> Vec<BodyRow> {
    let mut out = Vec::new();
    let mut row = String::new();
    let mut push = |row: &mut String| {
        let tie = if out.is_empty() { Tie::Line } else { Tie::Cut };
        out.push(BodyRow {
            text: Prose::plain(std::mem::take(row)),
            shape: Shape { tie, ..Shape::default() },
            block: Some(Slab { top: false, bottom: false }),
        });
    };
    for c in line.chars() {
        if row.chars().count() == cols {
            push(&mut row);
        }
        row.push(c);
    }
    push(&mut row);
    out
}

fn push_box(rows: &mut Rows, comments: &[&Comment], inline: bool, file: Option<usize>) {
    let Some(root) = comments.first() else { return };
    let start = rows.rows.len();
    let answers =
        |on: &Place| matches!(on, Place::Reply { parent, .. } if comments.iter().any(|c| c.id == *parent));
    let resolved = comments.iter().any(|c| c.resolved);
    let answering = inline && rows.writing.as_ref().is_some_and(|w| answers(&w.on));
    let rewriting = rows.writing.as_ref().is_some_and(|w| comments.iter().any(|c| rewrites(c, &w.on)));
    let open = !(inline && resolved) || answering || rewriting || rows.unfolded.contains(&root.id);
    if inline && open {
        rows.push(DiffRow::Air { at: InBox::Mid, pending: root.pending && !resolved }, file);
    }
    if inline && resolved {
        rows.push(
            DiffRow::Resolved {
                ids: comments.iter().map(|c| c.id).collect(),
                author: root.author.clone().into(),
                says: first_line(&root.body),
                open,
                new: !open && comments.iter().any(|c| rows.unseen.contains(&c.id)),
                at: InBox::Mid,
            },
            file,
        );
    }
    if open {
        let head = rows.rows.len();
        push_threads(rows, comments, None, 0, inline, file);
        if !root.pending && !answering {
            let sending = Stage::of(root.id) == Stage::Sending;
            rows.push(DiffRow::CommentFoot { head, resolved, sending, at: InBox::Mid }, file);
        }
    }
    if inline {
        rows.push_drafts(answers, InBox::Mid, file);
        if answering {
            rows.push(DiffRow::Air { at: InBox::Mid, pending: false }, file);
        }
        rows.push_room(answers, true, file);
    }
    if inline && open {
        rows.push(DiffRow::Air { at: InBox::Mid, pending: root.pending && !resolved }, file);
    }
    let last = rows.rows.len() - 1;
    if last == start {
        return corner(&mut rows.rows[start], InBox::Only);
    }
    corner(&mut rows.rows[start], InBox::Top);
    corner(&mut rows.rows[last], InBox::Bottom);
}

pub fn edited_mark(t: &Theme) -> Div {
    div().typeset(t, Role::Meta).child(select::label("Edited"))
}

/// What a comment that is only a picture is called where it is one line.
pub const PICTURE: &str = "Picture";
/// The same of a recording.
pub const RECORDING: &str = "Recording";

pub fn first_line(body: &str) -> SharedString {
    let said = |l: &&str| !l.trim().is_empty() && !l.trim_start().starts_with("```");
    let pictured = |l: &&str| !markdown::picture_urls(l.trim()).is_empty();
    // A picture among words is read apart from them.
    let beside = |l: &str| {
        let words = |(_, b): (bool, Block)| match b {
            Block::Picture { .. } => None,
            b => b.prose().map(|p| p.text.to_string()).filter(|text| !text.trim().is_empty()),
        };
        markdown::comment(l.trim()).into_iter().filter_map(words).collect::<Vec<_>>().join(" ")
    };
    let picture =
        |l: &&str| markdown::picture_line(l.trim()).is_some() || pictured(l) && beside(l).is_empty();
    // A caption line under a picture goes with the picture.
    let mut above = "";
    let mut words = body
        .lines()
        .filter(|l| {
            let caption = murdock_core::artifact_files::caption::is_caption_line(above.trim(), l.trim());
            above = l;
            !caption
        })
        .filter(said);
    match words.find(|l| !picture(l)) {
        Some(line) if pictured(&line) => beside(line).into(),
        Some(line) => {
            let block = markdown::blocks(line).into_iter().next();
            block
                .as_ref()
                .and_then(Block::prose)
                .map_or_else(|| line.trim().to_string().into(), |p| p.text.clone())
        }
        None => match pictures_of(body).first() {
            Some((_, Block::Picture { url, fallback, .. })) if markdown::is_film(&fallback.text, url) => {
                RECORDING.into()
            }
            Some(_) => PICTURE.into(),
            None => SharedString::default(),
        },
    }
}

fn rewrites(c: &Comment, on: &Place) -> bool {
    match on {
        Place::Edit { comment } => *comment == c.id,
        Place::Held { id, body } => c.pending && (*id, body) == (c.id, &c.body),
        _ => false,
    }
}

fn corner(row: &mut DiffRow, to: InBox) {
    match row {
        DiffRow::Comment { at, .. }
        | DiffRow::Air { at, .. }
        | DiffRow::Resolved { at, .. }
        | DiffRow::CommentLine { at, .. }
        | DiffRow::CommentFoot { at, .. }
        | DiffRow::Draft { at, .. }
        | DiffRow::Room { at, .. } => *at = to,
        _ => {}
    }
}

fn push_threads(
    rows: &mut Rows,
    comments: &[&Comment],
    parent: Option<u64>,
    depth: usize,
    inline: bool,
    file: Option<usize>,
) {
    let known = |id: u64| comments.iter().any(|c| c.id == id);
    let belongs = |c: &Comment, parent: Option<u64>| match parent {
        None => c.parent.is_none_or(|p| !known(p)),
        Some(p) => c.parent == Some(p),
    };
    // A thread is as deep as its replies go, so it is walked with a stack of its own: each open
    // comment, how deep it is, and where in `comments` its next reply is looked for. A comment
    // opens once, whatever ids the host repeats.
    let mut open = vec![(parent, depth, 0)];
    let mut opened = std::collections::HashSet::new();
    while let Some(top) = open.last_mut() {
        let (parent, depth) = (top.0, top.1);
        let Some(i) = (top.2..comments.len()).find(|&i| belongs(comments[i], parent)) else {
            open.pop();
            continue;
        };
        top.2 = i + 1;
        let c = comments[i];
        let removing = rows.removing.contains(&c.id);
        if inline && (depth > 0 || parent.is_some()) {
            rows.push(DiffRow::Air { at: InBox::Mid, pending: c.pending }, file);
        }
        let lines = rows.ranges.get(&c.id).cloned();
        rows.push(
            DiffRow::Comment {
                id: c.id,
                by: Box::new(By {
                    author: c.author.clone().into(),
                    picture: c.author_avatar.as_deref().and_then(avatar::cached).map(Arc::from),
                    when: when::ago(&c.created_on).into(),
                    exact: when::exact(&c.created_on).into(),
                    lines,
                }),
                edited: c.edited,
                rewriting: rows.writing.as_ref().is_some_and(|w| rewrites(c, &w.on)),
                depth,
                inline,
                pending: c.pending,
                mine: c.author_is_me && !c.pending && Stage::of(c.id) == Stage::Host,
                kept: c.kept,
                new: rows.unseen.contains(&c.id),
                removing,
                at: InBox::Mid,
            },
            file,
        );
        let rewrites = |on: &Place| rewrites(c, on);
        if inline {
            rows.push_drafts(rewrites, InBox::Mid, file);
            if rows.push_room(rewrites, true, file) {
                if opened.insert(c.id) {
                    open.push((Some(c.id), depth + 1, 0));
                }
                continue;
            }
        }
        let named = c.pending.then(|| murdock_core::forge::with_names(&c.body, &rows.people));
        let says = if removing { REMOVED } else { named.as_deref().unwrap_or(&c.body) };
        for says in body_lines(says, &rows.fit) {
            rows.push(
                DiffRow::CommentLine { says: Box::new(says), depth, pending: c.pending, at: InBox::Mid },
                file,
            );
        }
        if opened.insert(c.id) {
            open.push((Some(c.id), depth + 1, 0));
        }
    }
}

pub const REMOVED: &str = "Comment deleted.";

pub const SENDING_ID_BASE: u64 = 1 << 61;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Host,
    Sending,
    Pending,
}

impl Stage {
    pub fn of(id: u64) -> Stage {
        match id {
            murdock_core::review::pending::PENDING_ID_BASE.. => Stage::Pending,
            SENDING_ID_BASE.. => Stage::Sending,
            _ => Stage::Host,
        }
    }
}

/// `c` before what is held for the review, as the host's own comments stand: so it stays where it is when they
/// are read again.
pub fn put_comment(all: &mut Vec<Comment>, c: Comment) {
    let at = all.iter().position(|x| x.pending).unwrap_or(all.len());
    all.insert(at, c);
}

pub fn status_name(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Added => "added",
        FileStatus::Deleted => "deleted",
        FileStatus::Renamed => "renamed",
        FileStatus::Modified => "modified",
    }
}

pub fn status_tag(status: FileStatus) -> (&'static str, Tone) {
    match status {
        FileStatus::Added => ("A", Tone::Success),
        FileStatus::Deleted => ("D", Tone::Danger),
        FileStatus::Renamed => ("R", Tone::Warning),
        FileStatus::Modified => ("M", Tone::Info),
    }
}

/// The text of a row, as far as it is shown.
pub fn row_text(row: &DiffRow) -> Option<&str> {
    match row {
        DiffRow::Line { text, .. } => Some(text.shown()),
        DiffRow::CommentLine { says, .. } => Some(&says.text.text),
        _ => None,
    }
}

impl DiffRow {
    /// The address of the picture this row is a part of. A chart is none: it has no file of its own.
    pub fn picture(&self) -> Option<&SharedString> {
        let DiffRow::CommentLine { says, .. } = self else { return None };
        let url = says.shape.picture.as_ref().map(|(url, ..)| url);
        url.filter(|url| !url.starts_with(murdock_core::diagram::kept::ADDRESS))
    }
}

/// What is read in a row: the text, and whether the row goes on with the line above it. A picture's
/// rows hold none.
pub fn row_said(row: &DiffRow) -> Option<Said> {
    match row {
        DiffRow::CommentLine { says, .. } => {
            let BodyRow { text, shape, .. } = &**says;
            let mark = shape.marker.as_ref().map(|m| select::list_mark(shape.indent, m));
            let mark = mark.unwrap_or_default();
            let said = Said { text: text.text.clone(), tie: shape.tie, mark, lines: false };
            shape.picture.is_none().then_some(said)
        }
        DiffRow::Comment { by, .. } => Some(Said { tie: Tie::Apart, ..by.author.clone().into() }),
        DiffRow::Line { text, .. } => Some(text.shown().clone().into()),
        _ => None,
    }
}

/// The rows read as one with row `ix`: a comment whole, else the row alone.
pub fn rows_said_with(rows: &[DiffRow], ix: usize) -> Words {
    let said = |row: &DiffRow| matches!(row, DiffRow::CommentLine { .. });
    let (mut from, mut to) = (ix, ix + 1);
    if rows.get(ix).is_some_and(said) {
        from -= rows[..ix].iter().rev().take_while(|r| said(r)).count();
        to += rows[to..].iter().take_while(|r| said(r)).count();
    }
    (from..to).filter_map(|n| Some((n.into(), row_said(rows.get(n)?)?))).collect()
}

pub struct CommentBlock {
    pub id: u64,
    pub author: SharedString,
    pub picture: Option<Arc<Path>>,
    pub when: SharedString,
    pub exact: SharedString,
    pub depth: usize,
    pub pending: bool,
    pub head: usize,
    pub body: Range<usize>,
}

impl CommentBlock {
    pub fn first_line(&self, c: &Change) -> SharedString {
        let Some(source) = c.source.as_ref() else { return SharedString::default() };
        let said = source.comments.iter().find(|x| x.id == self.id);
        said.map(|x| first_line(&murdock_core::forge::with_names(&x.body, &source.people)))
            .unwrap_or_default()
    }
}

pub struct Thread {
    pub id: u64,
    pub says: SharedString,
    /// The pictures of its first comment, each with which block of it it is.
    pub pictures: Vec<(usize, Block)>,
    pub file: Option<(SharedString, Option<usize>)>,
    pub spot: Option<SharedString>,
    pub line: Option<usize>,
    pub outdated: bool,
    pub resolved: bool,
    pub new: bool,
    pub comments: Vec<CommentBlock>,
}

/// The last answers of a long thread that are read with its first comment.
const ANSWERS: usize = 3;

impl Thread {
    /// The answers left out between the first comment and the last few.
    pub fn between(&self) -> std::ops::Range<usize> {
        let few = 1 + ANSWERS;
        1..1 + left_out(few, self.comments.len())
    }

    pub fn pending(&self) -> bool {
        self.comments.first().is_some_and(|c| c.pending)
    }

    pub fn open(&self) -> bool {
        !self.resolved && !self.pending()
    }

    pub fn replies(&self) -> usize {
        self.comments.len().saturating_sub(1)
    }
}

/// A list on the page that shows a few of its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Long {
    Tags,
    Reviewers,
    PassedBuilds,
    /// The answers in this thread.
    Answers(u64),
}

/// With no more than these left out, all are shown.
const SPARE: usize = 3;

/// How many of `all` rows a list that shows `few` leaves out.
pub fn left_out(few: usize, all: usize) -> usize {
    if all <= few + SPARE { 0 } else { all - few }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    All,
    Open,
    New,
    Resolved,
}

impl Show {
    pub const EACH: [Self; 4] = [Self::All, Self::Open, Self::New, Self::Resolved];

    pub fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Open => "Open",
            Self::New => "New",
            Self::Resolved => "Resolved",
        }
    }

    pub fn takes(self, t: &Thread) -> bool {
        match self {
            Self::All => true,
            Self::Open => t.open(),
            Self::New => t.new,
            Self::Resolved => t.resolved,
        }
    }
}

pub fn step_thread(threads: &[Thread], show: Show, at: Option<u64>, forward: bool) -> Option<u64> {
    let here = at.and_then(|id| threads.iter().position(|t| t.id == id));
    let takes = |t: &&Thread| show.takes(t);
    match (here, forward) {
        (Some(ix), true) => threads[ix + 1..].iter().find(takes),
        (Some(ix), false) => threads[..ix].iter().rev().find(takes),
        (None, true) => threads.iter().find(takes),
        (None, false) => threads.iter().rev().find(takes),
    }
    .map(|t| t.id)
}

fn pictures_of(body: &str) -> Vec<(usize, Block)> {
    let blocks = markdown::comment(body).into_iter().map(|(_, b)| b).enumerate();
    blocks.filter(|(_, b)| matches!(b, Block::Picture { .. })).collect()
}

pub fn threads(c: &Change) -> Vec<Thread> {
    let Some(source) = c.source.as_ref() else { return Vec::new() };
    let said = |id: u64| source.comments.iter().find(|x| x.id == id);
    let start = |block: CommentBlock, line: Option<usize>| {
        let root = said(block.id);
        let left_on = root.and_then(|x| x.inline.as_ref());
        let here = left_on.map(|a| source.ahead.as_deref().and_then(|x| x.to_local(a)).unwrap_or(a.clone()));
        let on = here.as_ref().filter(|a| a.to.or(a.from).is_some());
        Thread {
            id: block.id,
            says: block.first_line(c),
            pictures: pictures_of(&comment_body(c, block.id)),
            file: here.as_ref().map(|a| {
                let at = source.diff.files.iter().position(|f| f.path == a.path);
                (a.path.clone().into(), at)
            }),
            spot: here.as_ref().map(spot),
            line,
            outdated: line.is_none() && on.is_some(),
            resolved: root.is_some_and(|x| x.resolved),
            new: source.unseen.contains(&block.id),
            comments: vec![block],
        }
    };
    let mut out: Vec<Thread> = Vec::new();
    let mut line: Option<usize> = None;
    for ix in 0..c.rows.len() {
        match &c.rows[ix] {
            DiffRow::Line { .. } => line = Some(ix),
            DiffRow::Comment { id, by, depth, inline, pending, .. } => {
                let By { author, picture, when, exact, .. } = &**by;
                let block = CommentBlock {
                    id: *id,
                    author: author.clone(),
                    picture: picture.clone(),
                    when: when.clone(),
                    exact: exact.clone(),
                    depth: *depth,
                    pending: *pending,
                    head: ix,
                    body: ix + 1..ix + 1,
                };
                match out.last_mut().filter(|_| *depth > 0) {
                    Some(thread) => {
                        thread.new |= source.unseen.contains(id);
                        thread.comments.push(block);
                    }
                    None => out.push(start(block, inline.then_some(line).flatten())),
                }
            }
            DiffRow::Resolved { ids, open: false, new, .. } => {
                let mut blocks =
                    ids.iter().filter_map(|id| said(*id)).enumerate().map(|(n, x)| CommentBlock {
                        id: x.id,
                        author: x.author.clone().into(),
                        picture: x.author_avatar.as_deref().and_then(avatar::cached).map(Arc::from),
                        when: when::ago(&x.created_on).into(),
                        exact: when::exact(&x.created_on).into(),
                        depth: n.min(1),
                        pending: x.pending,
                        head: ix,
                        body: ix..ix,
                    });
                let Some(root) = blocks.next() else { continue };
                let mut thread = start(root, line);
                thread.comments.extend(blocks);
                thread.new = *new;
                out.push(thread);
            }
            DiffRow::CommentLine { .. } => {
                if let Some(block) = out.last_mut().and_then(|t| t.comments.last_mut()) {
                    block.body.end = ix + 1;
                }
            }
            _ => {}
        }
    }
    out.sort_by_cached_key(|t| {
        let (path, at) = t.file.clone().unzip();
        (path.is_some(), at.flatten().unwrap_or(usize::MAX), path, t.outdated, t.line)
    });
    out
}

fn spot(a: &InlineAnchor) -> SharedString {
    let old = if a.to.is_none() && a.from.is_some() { "Old line" } else { "Line" };
    match (a.to.or(a.from), a.range()) {
        (_, Some((first, last))) => format!("{old}s {first}–{last}").into(),
        (Some(last), _) => format!("{old} {last}").into(),
        _ => "File".into(),
    }
}

pub fn anchor_at(a: &InlineAnchor) -> SharedString {
    let (path, last) = (&a.path, a.to.or(a.from));
    let old = if a.to.is_none() && a.from.is_some() { "Old " } else { "" };
    match (last, a.range()) {
        (_, Some((first, last))) => format!("{old}{path}:{first}–{last}").into(),
        (Some(last), _) => format!("{old}{path}:{last}").into(),
        _ => path.clone().into(),
    }
}

impl Change {
    /// What `sel` takes of the code. Where it goes to the end of what is shown of a line, it takes all of the line.
    pub fn copied(&self, sel: Selection) -> String {
        let cut = |row: usize| match self.rows.get(row) {
            Some(DiffRow::Line { text, .. }) => Some(text).filter(|text| text.is_cut()),
            _ => None,
        };
        let (start, _) = sel.ends();
        let sel = sel.moved(|spot| match cut(spot.at.line) {
            Some(text) if spot.byte >= text.shown().len() && (start.at != spot.at || start.byte == 0) => {
                select::Spot { byte: text.whole().len(), ..spot }
            }
            _ => spot,
        });
        let (from, to) = sel.ends();
        let said = |row: usize| match cut(row) {
            Some(text) => Some((row.into(), text.whole().clone().into())),
            None => Some((row.into(), row_said(self.rows.get(row)?)?)),
        };
        let of = |row: &usize| select::column::code_of(&self.row_file, *row) == sel.column;
        sel.text((from.at.line..=to.at.line).filter(of).filter_map(said))
    }
}

pub fn picked_lines(c: &Change, a: usize, b: usize) -> Option<(String, String, usize)> {
    let path = c.file_at(a)?.path.clone();
    let numbered: Vec<(Option<u32>, &str)> = (a..=b)
        .filter_map(|ix| match c.rows.get(ix) {
            Some(DiffRow::Line { old_no, new_no, text, .. }) => {
                Some((new_no.or(*old_no), text.whole().as_ref()))
            }
            _ => None,
        })
        .collect();
    if numbered.is_empty() {
        return None;
    }
    let mut nos = numbered.iter().filter_map(|(no, _)| *no);
    let at = match (nos.next(), nos.next_back()) {
        (Some(first), Some(last)) => format!("{path}:{first}-{last}"),
        (Some(one), None) => format!("{path}:{one}"),
        _ => path.to_string(),
    };
    let code = numbered.iter().map(|(_, text)| *text).collect::<Vec<_>>().join("\n");
    Some((at, code, numbered.len()))
}

pub struct RowText<'a> {
    pub column: Column,
    pub sel: Option<&'a Selection>,
    pub on: &'a Handler<select::Drag>,
    pub link: &'a Handler<select::Link>,
}

impl RowText<'_> {
    fn over(&self, ix: usize, len: usize) -> (Option<Range<usize>>, bool) {
        match self.sel {
            Some(s) => (s.covers(self.column, ix.into(), len), s.past(self.column, ix.into())),
            None => (None, false),
        }
    }
}

const ROW_PAD: f32 = 12.;
const ROW_GAP: f32 = 8.;
const LINE_NO_W: f32 = 40.;
const MARK_W: f32 = 10.;
const PICKED_RAIL: f32 = 3.;
const GUTTER_W: f32 = 2. * LINE_NO_W + MARK_W + 2. * ROW_GAP;
pub const CODE_LEFT: f32 = ROW_PAD + GUTTER_W + ROW_GAP;
pub const CODE_INSET: f32 = CODE_LEFT + ROW_PAD;

pub fn ch_w(cx: &App) -> Pixels {
    let text = cx.text_system();
    let id = text.resolve_font(&font(mono()));
    text.ch_advance(id, px(FONT_MONO)).unwrap_or(px(FONT_MONO * 0.6))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Struck {
    pub path: SharedString,
    pub no: u32,
    pub text: SharedString,
}

#[derive(Clone, Default)]
pub struct RowStyle<'a> {
    /// Of a text that is no change, so it has one number.
    pub plain: bool,
    pub lit: bool,
    pub picked: bool,
    pub struck: bool,
    /// Drawn as pushed: a push standing for the branch sent the commit the row was read at.
    pub pushed: bool,
    pub across: Pixels,
    pub ch: Pixels,
    /// What of its text is drawn.
    pub seen: Seen,
    pub found: &'a [Range<usize>],
    pub current: Option<(usize, usize)>,
    pub link: Option<&'a Range<usize>>,
    /// The thread that begins at this row has the keyboard's place in its answer.
    pub answer: Option<(usize, &'a gpui::FocusHandle)>,
    /// Hears a press on a picture of a comment, and on what stands beside a line that is shown in part.
    pub pictures: Option<&'a Handler<(usize, RowAct)>>,
}

#[cfg(test)]
thread_local! {
    /// The most that was drawn of one line.
    pub(crate) static LETTERS_DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What is drawn of row `row` where the code is pushed `across`. `view`: how many columns the window has room for.
pub fn seen_at(row: &DiffRow, across: Pixels, ch: Pixels, view: usize, window: &Window) -> Seen {
    let DiffRow::Line { text, .. } = row else { return Seen { at: 0..usize::MAX, column: 0. } };
    let wide = |c| long_line::drawn_wide(c, ch.into(), window);
    long_line::seen(text.shown(), (-across / ch).max(0.) as usize, view, wide)
}

/// The colours in the part of a line that is drawn, counted from where it begins.
fn spans_in(seen: &Seen, tokens: &[Span]) -> Vec<Span> {
    let first = tokens.partition_point(|s| s.range().end <= seen.at.start);
    let here = tokens[first..].iter().take_while(|s| s.range().start < seen.at.end);
    here.filter_map(|s| Some(Span::new(seen.clip(&s.range())?, s.token()))).collect()
}

/// Beside a line that is shown in part: how much of it that is, and the ways to all of it.
fn cut_note(t: &Theme, ix: usize, says: String, opens: bool, on: Option<&Handler<(usize, RowAct)>>) -> Div {
    let act = |id: &'static str, icon: Icon, tip: &'static str, act: RowAct| {
        let on = on.cloned();
        button((id, ix), "").small().icon(icon).on_code().tooltip(tip).on_click(move |_, window, cx| {
            if let Some(on) = &on {
                on(&(ix, act), window, cx)
            }
        })
    };
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_1()
        .font_family(SANS)
        .typeset(t, Role::Meta)
        .child(select::label(says))
        .child(act("copy-line", Icon::Copy, "Copy the whole line", RowAct::CopyLine))
        .children(
            opens.then(|| act("open-line", Icon::External, "Open the file in your editor", RowAct::OpenLine)),
        )
}

#[allow(clippy::too_many_arguments)]
pub fn diff_row(
    t: &Theme,
    ix: usize,
    row: &DiffRow,
    style: RowStyle<'_>,
    tokens: &[Span],
    rt: &RowText,
    act: Option<&Handler<usize>>,
    resolve: Option<&Handler<usize>>,
    own: Option<&Handler<(usize, RowAct)>>,
) -> Stateful<Div> {
    let RowStyle {
        plain,
        lit,
        picked,
        struck,
        pushed,
        across,
        ch,
        seen,
        found,
        current,
        link,
        answer,
        pictures,
    } = style;
    let base = div()
        .id(("d", ix))
        .debug_selector(|| format!("row-{ix}"))
        .w_full()
        .flex()
        .items_center()
        .h(px(DIFF_ROW_H))
        .px(px(ROW_PAD))
        .whitespace_nowrap()
        .overflow_hidden()
        .border_l_2()
        .border_color(match (struck, lit) {
            (true, _) => t.deleted,
            (false, true) => t.accent,
            (false, false) => transparent_black(),
        });
    match row {
        // They mark where a file begins and are never drawn.
        DiffRow::Section | DiffRow::File { .. } => base,
        DiffRow::Hunk { context, .. } => {
            base.bg(t.hint_bg).gap_3().text_color(t.text_muted).when(!context.is_empty(), |r| {
                r.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(t.hint)
                        .child(own_words(ix, div().child(select::read(context.clone())))),
                )
            })
        }
        DiffRow::Line { kind, old_no, new_no, text, emphasis, unpushed } => {
            let (marker, bg) = match kind {
                LineKind::Added => ("+", Some(t.diff_added_bg)),
                LineKind::Removed => ("-", Some(t.diff_removed_bg)),
                LineKind::Context => (" ", None),
            };
            let no = |n: &Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
            let (note, line) = (text.note(), text);
            let text = line.shown();
            let (sel, past) = rt.over(ix, text.len());
            let under = if past { None } else { sel };
            let part = if seen.at == (0..text.len()) {
                text.clone()
            } else {
                text[seen.at.clone()].to_string().into()
            };
            #[cfg(test)]
            LETTERS_DRAWN.set(LETTERS_DRAWN.get().max(part.len()));
            let highlights = runs(
                t,
                &part,
                &spans_in(&seen, tokens),
                &seen.clip_all(emphasis),
                *kind,
                under.and_then(|r| seen.clip(&r)),
                t.selection,
                &seen.clip_all(found),
                current.and_then(|(a, b)| seen.clip(&(a..b))).map(|r| (r.start, r.end)),
                link.and_then(|r| seen.clip(r)).as_ref(),
            );
            let styled = StyledText::new(part).with_highlights(highlights);
            let layout = styled.layout().clone();
            let content = div()
                .flex_1()
                .min_w_0()
                .self_stretch()
                .flex()
                .items_center()
                .overflow_hidden()
                .when(past, |c| c.bg(t.selection))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .ml(across + ch * seen.column)
                        .when(struck, |c| c.line_through())
                        .child(styled),
                )
                .when(struck && text.is_empty(), |c| {
                    c.child(div().flex_1().h_0().border_t_1().border_dashed().border_color(t.deleted))
                });
            let cursor = match link {
                Some(_) => CursorStyle::PointingHand,
                None => CursorStyle::IBeam,
            };
            let content = select::grab(
                content.cursor(cursor),
                (rt.column, ix.into()),
                text.clone().into(),
                layout,
                rt.on,
                select::Follows {
                    names: Some(select::Names { on: rt.link, is: select::is_name }),
                    part: Some(seen.at.start),
                    ..Default::default()
                },
            );
            let (marker, marker_colour) = match struck {
                true => ("-", t.deleted),
                false => (
                    marker,
                    match kind {
                        LineKind::Added => t.created,
                        LineKind::Removed => t.deleted,
                        LineKind::Context => t.line_number,
                    },
                ),
            };
            let gutter = div()
                .id(("gutter", ix))
                .flex()
                .items_center()
                .gap(px(ROW_GAP))
                .flex_shrink_0()
                .child(div().w(px(LINE_NO_W)).text_color(t.line_number).child(no(if plain {
                    &None
                } else {
                    old_no
                })))
                .child(div().w(px(LINE_NO_W)).text_color(t.line_number).child(no(new_no)))
                .child(div().w(px(MARK_W)).text_color(marker_colour).child(marker))
                .cursor_pointer();
            let mut r = base
                .gap(px(ROW_GAP))
                .when(picked, |r| {
                    let rail = div().absolute().left_0().top_0().h_full().w(px(PICKED_RAIL)).bg(t.accent);
                    r.relative().child(div().absolute().inset_0().bg(t.selection)).child(rail)
                })
                .child(gutter)
                .child(content)
                .children(note.map(|note| cut_note(t, ix, note, new_no.is_some(), pictures)));
            if *unpushed && !pushed && !struck && !lit {
                r = r.border_color(Tone::Warning.color(t));
            }
            if let Some(bg) = if struck { Some(t.struck) } else { bg } {
                r = r.bg(bg);
            }
            r
        }
        DiffRow::Comment { id, by, edited, rewriting, depth, pending, mine, new, removing, at, .. } => {
            let By { author, picture, when, exact, lines } = &**by;
            let acts: &[(&'static str, &'static str, RowAct)] = match (pending, removing, mine) {
                _ if *rewriting => &[],
                (_, true, _) => &[("undo-delete", "Undo", RowAct::Drop)],
                (true, ..) => {
                    &[("edit-pending", "Edit", RowAct::Edit), ("discard-pending", "Discard", RowAct::Drop)]
                }
                _ => &[],
            };
            let sending = Stage::of(*id) == Stage::Sending;
            let head = band(t, ch, *at, *pending, *depth, lit)
                .child(avatar(t, author, AVATAR_W, picture.as_ref()))
                .child(
                    comment_text(t, ix, &Prose::plain(author.clone()), rt, select::Lit::default())
                        .flex_initial()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    div()
                        .id(("said", ix))
                        .typeset(t, Role::Meta)
                        .tip(exact.clone())
                        .child(select::read(when.clone())),
                )
                .children(edited.then(|| edited_mark(t)))
                .children(pending.then(|| {
                    div().typeset(t, Role::Meta).text_color(t.warning).child(select::label("Pending"))
                }))
                .children(new.then(|| new_mark(t).child(crate::sight::of(*id))))
                .child(div().flex_1())
                .children(lines.clone().map(|l| div().typeset(t, Role::Meta).child(select::read(l).beside())))
                .children(own.into_iter().flat_map(|on| {
                    acts.iter().map(move |(name, says, act)| {
                        let (on, act) = (on.clone(), *act);
                        button((*name, ix), *says).small().on_code().on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on(&(ix, act), window, cx)
                        })
                    })
                }))
                .children(own.filter(|_| !*removing && !*rewriting).map(|on| {
                    let on = on.clone();
                    copy_button(t, *id, "comment-head").on_click(move |_: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        on(&(ix, RowAct::Copy), window, cx)
                    })
                }))
                .children(own.filter(|_| (*mine || sending) && !*removing && !*rewriting).map(|on| {
                    let on = on.clone();
                    button(("more-own", ix), "")
                        .icon(Icon::More)
                        .small()
                        .on_code()
                        .disabled(sending)
                        .tooltip("Edit, delete or copy this comment")
                        .raises()
                        .on_click(move |_: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            on(&(ix, RowAct::More), window, cx)
                        })
                }));
            boxed(base.group("comment-head"), own_words(ix, head))
        }
        DiffRow::CommentLine { says, depth, pending, at } => {
            let BodyRow { text, shape, block } = &**says;
            let line = band(t, ch, *at, *pending, *depth, lit).child(div().w(px(AVATAR_W)).flex_shrink_0());
            if let Some((url, room, n)) = &shape.picture {
                let drawn = shape.film.is_none();
                let part = || picture_row(t, ix, (url, *room, *n), row.picture().and(pictures));
                return boxed(base, line.children(drawn.then(part)));
            }
            boxed(
                base,
                shaped(
                    t,
                    line,
                    shape,
                    slab(t, comment_text(t, ix, text, rt, select::Lit { found, current }), *block),
                ),
            )
        }
        DiffRow::Air { at: at @ (InBox::Top | InBox::Bottom), pending } => {
            let end = band(t, ch, *at, *pending, 0, lit).h(px(BOX_END));
            let end = end.debug_selector(|| format!("box-end-{ix}"));
            boxed(if at.opens() { base.items_end() } else { base.items_start() }, end)
        }
        DiffRow::Air { at, pending } => boxed(
            base,
            band(t, ch, *at, *pending, 0, lit).child(div().flex_1().h(px(1.)).bg(t.border_variant)),
        ),
        DiffRow::Resolved { ids, author, says, open, new, at } => {
            let replies = ids.len().saturating_sub(1);
            let said = div()
                .id(("resolved", ix))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .typeset(t, Role::Meta)
                .child(icon::draw(Icon::fold(!open), t.text_muted).size(px(icon::SIZE_SM)))
                .child(icon::draw(Icon::Check, t.success).size(px(icon::SIZE_SM)))
                .child(div().flex_shrink_0().child("Resolved"))
                .child(div().flex_shrink_0().text_color(t.text).child(select::read(author.clone()).pressed()))
                .children(new.then(|| new_mark(t)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(select::read(says.clone()).beside().pressed()),
                )
                .children((replies > 0).then(|| div().flex_shrink_0().child(reply_count(replies))));
            let said = match own.cloned() {
                Some(on) => said.cursor_pointer().on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on(&(ix, RowAct::Unfold), window, cx)
                }),
                None => said,
            };
            boxed(
                base,
                band(t, ch, *at, false, 0, lit)
                    .child(own_words(ix, said))
                    .children(resolve.map(|on| resolve_button(ix, ix, true, on.clone()))),
            )
        }
        DiffRow::CommentFoot { head, resolved, sending, at } => boxed(
            base,
            band(t, ch, *at, false, 0, lit)
                .child(div().w(px(AVATAR_W - ROW_GAP)).flex_shrink_0())
                .children(act.map(|on| {
                    let (reply, head) = (on.clone(), *head);
                    let el = button(("reply-thread", ix), "Reply").small().on_code().disabled(*sending);
                    let el = match answer.filter(|(at, _)| *at == head) {
                        Some((_, keys)) => el.focus(keys),
                        None => el,
                    };
                    el.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        reply(&head, window, cx)
                    })
                }))
                .children(
                    resolve
                        .filter(|_| !*resolved)
                        .map(|on| resolve_button(ix, *head, false, on.clone()).disabled(*sending)),
                )
                .children(own.map(|on| {
                    let (on, head) = (on.clone(), *head);
                    button(("copy-thread", ix), "Copy")
                        .small()
                        .on_code()
                        .tooltip("Copy the thread with the code it is about")
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on(&(head, RowAct::CopyThread), window, cx)
                        })
                })),
        ),
        DiffRow::Draft { state, says, failed, at, .. } => {
            let line = draft_line(band(t, ch, *at, false, 0, lit), t, state.clone(), says.clone(), *failed)
                .children(own.map(|on| {
                    let (resume, discard) = (on.clone(), on.clone());
                    div()
                        .flex_shrink_0()
                        .flex()
                        .gap_1()
                        .child(button(("resume-draft", ix), "Resume").small().on_code().on_click(
                            move |_, window, cx| {
                                cx.stop_propagation();
                                resume(&(ix, RowAct::Edit), window, cx)
                            },
                        ))
                        .child(button(("discard-draft", ix), "Discard").small().on_code().on_click(
                            move |_, window, cx| {
                                cx.stop_propagation();
                                discard(&(ix, RowAct::Drop), window, cx)
                            },
                        ))
                }));
            boxed(base, own_words(ix, line))
        }
        DiffRow::Room { boxed: true, at, .. } => boxed(base, band(t, ch, *at, false, 0, lit)),
        DiffRow::Room { .. } => base,
    }
}

pub fn copy_button(t: &Theme, id: u64, group: &'static str) -> Stateful<Div> {
    let t = *t;
    let face = div()
        .id(("copy-comment", id))
        .flex_shrink_0()
        .p_0p5()
        .rounded_sm()
        .cursor_pointer()
        .invisible()
        // harmless: it only puts the comment on the clipboard.
        .group_hover(group, |s| s.visible())
        .hover(move |s| s.bg(t.ghost_hover))
        .on_mouse_down(gpui::MouseButton::Left, select::keep_off)
        .child(icon::draw(Icon::Copy, t.text_muted).size(px(icon::SIZE_SM)));
    face.tip("Copy this comment with the code it is about")
}

/// What row `ix` shows of a picture `n` rows down in it. `opens` hears a press on it.
fn picture_row(
    t: &Theme,
    ix: usize,
    (url, room, n): (&SharedString, u32, usize),
    opens: Option<&Handler<(usize, RowAct)>>,
) -> Div {
    let up = px(-(n as f32) * DIFF_ROW_H);
    let slice = div().relative().flex_1().min_w_0().h_full().overflow_hidden();
    let Some(picture) = crate::ui::hosted_picture(t, url, Some(room)) else {
        let room = crate::ui::coming_picture(t, url, Some(room));
        return slice.children(room.map(|room| div().absolute().left_0().top(up).child(room)));
    };
    let picture = div().id(("comment-picture", ix)).absolute().left_0().top(up).child(picture);
    let Some(opens) = opens else { return slice.child(picture) };
    let (large, menu) = (opens.clone(), opens.clone());
    slice.child(
        picture
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                large(&(ix, RowAct::Picture), window, cx)
            })
            .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
                cx.stop_propagation();
                menu(&(ix, RowAct::PictureMenu), window, cx)
            }),
    )
}

fn shaped(t: &Theme, line: Div, shape: &Shape, body: Div) -> Div {
    line.when(!shape.under.is_empty(), |d| {
        let slot = |digits: &usize| {
            let slot = crate::ui::list_slot(*digits, SHAPE_STEP, 4.);
            // The text of a number stands a gap after it.
            slot.when(*digits > 0, |d| d.mr(px(ROW_GAP)))
        };
        d.child(div().flex().flex_shrink_0().mr(px(-ROW_GAP)).children(shape.under.iter().map(slot)))
    })
    .when(shape.item, |d| {
        let marker = shape.marker.clone().unwrap_or_default();
        d.child(crate::ui::list_mark(t, marker, shape.digits, SHAPE_STEP, 4.))
    })
    .when(shape.quote, |d| d.child(div().w(px(2.)).h_full().flex_shrink_0().bg(t.border)))
    .child(
        body.when(shape.heading, |d| d.font_weight(FontWeight::SEMIBOLD))
            .when(shape.quote || shape.muted, |d| d.text_color(t.text_muted)),
    )
}

pub fn new_mark(t: &Theme) -> Div {
    let dot = crate::ui::dot(t.accent);
    let says = div().typeset(t, Role::Meta).text_color(t.accent).child("New");
    div().relative().flex().flex_shrink_0().items_center().gap_1().child(dot).child(says)
}

pub fn reply_count(n: usize) -> String {
    format!("{n} repl{}", if n == 1 { "y" } else { "ies" })
}

fn resolve_button(ix: usize, head: usize, resolved: bool, on: Handler<usize>) -> Button {
    button(("resolve-thread", ix), if resolved { "Reopen" } else { "Resolve" })
        .small()
        .on_code()
        .tooltip(match resolved {
            true => "Open this thread again",
            false => "Close this thread: what it asked for is done",
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on(&head, window, cx)
        })
}

pub fn draft_line(line: Div, t: &Theme, state: SharedString, says: SharedString, failed: bool) -> Div {
    line.child(
        div()
            .flex_shrink_0()
            .font_weight(FontWeight::MEDIUM)
            .text_color(if failed { t.error } else { t.text_muted })
            .child(select::label(state)),
    )
    .child(div().flex_shrink_0().text_color(t.text_muted).child("·"))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_color(t.text)
            .child(select::read(says)),
    )
}

const BOX_PAD: f32 = 10.;
/// Free over a box between two lines of code, and as much under it.
pub const BOX_GAP: f32 = 8.;
/// Of the row a box begins with and the one it ends with, what is the box's own.
pub const BOX_END: f32 = DIFF_ROW_H - BOX_GAP;
pub const BOX_RADIUS: f32 = 6.;
const BOX_COLS: usize = 78;
const BOX_MIN: usize = 10;
const BOX_STEP: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measure {
    cols: usize,
    room: u32,
    prose: [u16; PROSE],
}

const ASCII: usize = 95;
const MARKS: std::ops::RangeInclusive<char> = '\u{2010}'..='\u{2027}';
const PROSE: usize = ASCII + 24;
const BOLDER: usize = 8;

impl Measure {
    const fn even(cols: usize) -> Self {
        Self { cols, room: cols as u32 * 7, prose: [100; PROSE] }
    }

    fn glyph(&self, c: char, code: bool) -> usize {
        let read = match c {
            ' '..='~' => Some(c as usize - ' ' as usize),
            _ if MARKS.contains(&c) => Some(ASCII + c as usize - *MARKS.start() as usize),
            _ => None,
        };
        match read {
            Some(_) if code => 100,
            Some(n) => usize::from(self.prose[n]),
            None if c >= '\u{1100}' => 200,
            None => 100,
        }
    }

    fn less(&self, cols: usize) -> Self {
        Self { cols: self.cols.saturating_sub(cols).max(BOX_MIN), ..self.clone() }
    }
}

#[cfg(not(test))]
static BOX_FITS: std::sync::RwLock<Measure> = std::sync::RwLock::new(Measure::even(BOX_COLS));

#[cfg(test)]
thread_local! {
    /// The app has one window. Tests have one each, side by side, and none may lay out another's code again.
    static BOX_FITS: std::sync::RwLock<Measure> = const { std::sync::RwLock::new(Measure::even(BOX_COLS)) };
}

fn with_box_fits<T>(f: impl FnOnce(&std::sync::RwLock<Measure>) -> T) -> T {
    #[cfg(test)]
    return BOX_FITS.with(f);
    #[cfg(not(test))]
    f(&BOX_FITS)
}

fn box_fits() -> Measure {
    with_box_fits(|fits| fits.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone())
}

fn cols_in(w: Pixels, ch: Pixels) -> usize {
    let room = w - px(CODE_LEFT + RAIL_W + BOX_LEFT + ROW_GAP + 2. * BOX_PAD);
    let cols = (f32::from(room) / f32::from(ch).max(1.)).max(0.) as usize;
    if cols >= BOX_COLS { BOX_COLS } else { (cols / BOX_STEP * BOX_STEP).max(BOX_MIN) }
}

fn prose_widths(ch: Pixels, window: &Window) -> [u16; PROSE] {
    thread_local! {
        static READ: std::cell::Cell<Option<(Pixels, [u16; PROSE])>> = const { std::cell::Cell::new(None) };
    }
    if let Some((_, widths)) = READ.get().filter(|(of, _)| *of == ch) {
        return widths;
    }
    let text = window.text_system();
    let id = text.resolve_font(&font(SANS));
    let widths = std::array::from_fn(|n| {
        let (from, n) = if n < ASCII { (' ', n) } else { (*MARKS.start(), n - ASCII) };
        let c = char::from_u32(from as u32 + n as u32).unwrap_or(' ');
        let w = text.advance(id, px(FONT_MONO), c).map_or(ch, |s| s.width);
        (f32::from(w) / f32::from(ch).max(1.) * 100.).ceil() as u16
    });
    READ.set(Some((ch, widths)));
    widths
}

pub fn box_room(w: Pixels, ch: Pixels, window: &Window) {
    if w <= px(0.) {
        return;
    }
    let cols = cols_in(w, ch);
    let now = Measure { cols, room: (f32::from(ch) * cols as f32) as u32, prose: prose_widths(ch, window) };
    if box_fits() != now {
        with_box_fits(|fits| *fits.write().unwrap_or_else(std::sync::PoisonError::into_inner) = now);
        window.on_next_frame(|window, _| window.refresh());
    }
}
const BOX_LEFT: f32 = 58.;

pub fn box_w(ch: Pixels) -> Pixels {
    ch * BOX_COLS as f32 + px(BOX_LEFT + ROW_GAP + 2. * BOX_PAD)
}

fn wrapped(p: &Prose, fit: &Measure, bold: bool) -> Vec<(Tie, Prose)> {
    let mut out: Vec<(Tie, Prose)> = Vec::new();
    let mut tie = Tie::Line;
    let mut line = String::new();
    let mut from: Vec<usize> = Vec::new();
    let mut width = 0;
    let room = fit.cols * 100;
    let glyph = |at: usize, c: char| {
        let w = fit.glyph(c, p.code.iter().any(|r| r.contains(&at)));
        match bold || p.marks.iter().any(|(r, m)| *m == Mark::Strong && r.contains(&at)) {
            true => w * (100 + BOLDER) / 100,
            false => w,
        }
    };
    let mut push = |line: &mut String, from: &mut Vec<usize>, width: &mut usize, next: Tie| {
        out.push((std::mem::replace(&mut tie, next), p.part(std::mem::take(line), from)));
        from.clear();
        *width = 0;
    };
    for (at, word) in words(&p.text) {
        let len: usize = word.char_indices().map(|(off, c)| glyph(at + off, c)).sum();
        let space = glyph(at.saturating_sub(1), ' ');
        if width > 0 && width + space + len > room {
            push(&mut line, &mut from, &mut width, Tie::Space);
        }
        if width > 0 {
            line.push(' ');
            from.push(at - 1);
            width += space;
        }
        for (off, c) in word.char_indices() {
            let w = glyph(at + off, c);
            if width > 0 && width + w > room {
                push(&mut line, &mut from, &mut width, Tie::Cut);
            }
            line.push(c);
            from.extend((0..c.len_utf8()).map(|n| at + off + n));
            width += w;
        }
    }
    if !line.is_empty() {
        push(&mut line, &mut from, &mut width, Tie::Line);
    }
    out
}

fn words(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let Some(start) = rest.find(|c: char| !c.is_whitespace()) else { break };
        let from = at + start;
        let end = text[from..].find(char::is_whitespace).map_or(text.len(), |n| from + n);
        out.push((from, &text[from..end]));
        at = end;
    }
    out
}

/// The words of a row that are no code: read on their own, so code is copied without them.
fn own_words(ix: usize, el: impl IntoElement) -> impl IntoElement {
    select::plain_page(select::column::row(ix), el)
}

/// Where the words of a comment `depth` deep begin, past the row's own edge.
pub fn words_left(depth: usize) -> f32 {
    // The mark at the edge of a row that is found, and the border of the box.
    2. + CODE_LEFT + 1. + BOX_PAD + 16. * depth.min(1) as f32 + AVATAR_W + BOX_GAP
}

fn boxed(base: Stateful<Div>, band: impl IntoElement) -> Stateful<Div> {
    base.border_color(transparent_black()).pl(px(CODE_LEFT)).child(band)
}

fn band(t: &Theme, ch: Pixels, at: InBox, pending: bool, depth: usize, lit: bool) -> Div {
    div()
        .w(box_w(ch))
        .max_w_full()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .gap_2()
        .pl(px(BOX_PAD + 16. * depth.min(1) as f32))
        .pr(px(BOX_PAD))
        .font_family(SANS)
        .bg(if pending { t.warning_bg } else { t.surface })
        .border_l_1()
        .border_r_1()
        .border_color(if lit { t.text_muted } else { t.border })
        .when(at.opens(), |d| d.border_t_1().rounded_t(px(BOX_RADIUS)))
        .when(at.closes(), |d| d.border_b_1().rounded_b(px(BOX_RADIUS)))
}

/// Whether one of `ranges`, which stand in order and not over each other, has `at` in it.
fn holds(ranges: &[Range<usize>], at: usize) -> bool {
    ranges.get(ranges.partition_point(|r| r.end <= at)).is_some_and(|r| r.start <= at)
}

#[allow(clippy::too_many_arguments)]
fn runs(
    t: &Theme,
    text: &str,
    tokens: &[Span],
    emphasis: &[Range<usize>],
    line: LineKind,
    sel: Option<Range<usize>>,
    selected: Hsla,
    found: &[Range<usize>],
    current: Option<(usize, usize)>,
    link: Option<&Range<usize>>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if tokens.is_empty() && emphasis.is_empty() && sel.is_none() && found.is_empty() && link.is_none() {
        return Vec::new();
    }
    let strong = match line {
        LineKind::Added => t.diff_added_word,
        LineKind::Removed => t.diff_removed_word,
        LineKind::Context => transparent_black(),
    };
    let current = current.map(|(a, b)| a..b);
    let mut bounds: Vec<usize> =
        Vec::with_capacity(2 * (tokens.len() + emphasis.len() + found.len() + 2) + 2);
    bounds.push(0);
    bounds.push(text.len());
    for r in tokens
        .iter()
        .map(|s| s.range())
        .chain(emphasis.iter().chain(sel.as_ref()).chain(found).chain(current.as_ref()).chain(link).cloned())
    {
        bounds.push(r.start);
        bounds.push(r.end);
    }
    bounds.sort_unstable();
    bounds.dedup();
    let mut out = Vec::new();
    for pair in bounds.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if end > text.len() || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        let on_word = holds(emphasis, start);
        let surface = crate::theme::contrast::Surface::of(line, on_word);
        let color = tokens
            .get(tokens.partition_point(|s| s.range().end <= start))
            .filter(|s| s.range().contains(&start))
            .map(|s| crate::theme::contrast::token(t, s.token(), surface));
        let background_color = if current.as_ref().is_some_and(|r| r.contains(&start)) {
            Some(t.find_current)
        } else if sel.as_ref().is_some_and(|r| r.contains(&start)) {
            Some(selected)
        } else if holds(found, start) {
            Some(t.find_match)
        } else {
            on_word.then_some(strong)
        };
        let underline = link.filter(|r| r.contains(&start)).and_then(|_| crate::peek::underline().underline);
        if color.is_some() || background_color.is_some() || underline.is_some() {
            out.push((
                start..end,
                HighlightStyle { color, background_color, underline, ..Default::default() },
            ));
        }
    }
    out
}

fn comment_text(t: &Theme, ix: usize, text: &Prose, rt: &RowText, lit: select::Lit) -> Div {
    let within = select::Within { column: rt.column, sel: rt.sel, on: rt.on };
    let said = text.text.clone().into();
    select::written_in(select::Set { lit, ..select::Set::plain() }, t, within, (ix.into(), said), text, None)
        .flex_1()
        .text_color(t.text)
}

fn slab(t: &Theme, body: Div, block: Option<Slab>) -> Div {
    let Some(s) = block else { return body };
    body.h_full()
        .flex()
        .items_center()
        .px(px(CODE_SLAB_PAD))
        .font_family(mono())
        .bg(t.code_ground())
        .when(s.top, |d| d.rounded_t(px(CODE_SLAB_RADIUS)))
        .when(s.bottom, |d| d.rounded_b(px(CODE_SLAB_RADIUS)))
}

const CODE_SLAB_PAD: f32 = 6.;
const CODE_SLAB_RADIUS: f32 = 4.;

const AVATAR_W: f32 = 16.;

#[cfg(test)]
pub(crate) mod tests {
    use murdock_core::forge::{InlineAnchor, ReadAt};
    use murdock_core::review::{Scope, parse};
    use murdock_core::stack::LocalPr;

    use super::*;
    use crate::highlight::{Colours, FileSyntax, Token};
    use crate::moved::Moved;
    use crate::session::{Docs, DraftDetail, PrDetail};
    use crate::theme::GITHUB_DARK;
    use crate::theme::contrast::Surface;

    #[test]
    fn a_description_opening_on_a_captioned_picture_is_summed_up_by_its_words() {
        let body = "![shot](https://h/a.png)\\\n*The list, after*\n\nThe list now sorts by date.";
        assert_eq!(first_line(body).as_ref(), "The list now sorts by date.");
        assert_eq!(first_line("![shot](https://h/a.png)\\\n*The list, after*").as_ref(), "Picture");
    }

    #[test]
    fn a_comment_id_says_whether_the_host_has_it() {
        use murdock_core::review::pending::PENDING_ID_BASE;
        assert_eq!(Stage::of(7), Stage::Host);
        assert_eq!(Stage::of(SENDING_ID_BASE - 1), Stage::Host);
        assert_eq!(Stage::of(SENDING_ID_BASE), Stage::Sending);
        assert_eq!(Stage::of(PENDING_ID_BASE - 1), Stage::Sending);
        assert_eq!(Stage::of(PENDING_ID_BASE), Stage::Pending);
    }

    #[test]
    fn a_box_is_wrapped_to_the_room_the_code_has() {
        let ch = px(8.);
        let around = CODE_LEFT + RAIL_W + BOX_LEFT + ROW_GAP + 2. * BOX_PAD;
        for cols in [BOX_MIN, 18, 30, 50, 60, BOX_COLS, 200] {
            let got = cols_in(px(around + 8. * cols as f32), ch);
            assert!(got <= cols && got <= BOX_COLS && got + BOX_STEP > cols.min(BOX_COLS), "{cols}: {got}");
        }
        assert_eq!(cols_in(px(100.), ch), BOX_MIN, "no room is not no words");
    }

    #[test]
    fn a_pull_requests_page_draws_the_title_its_copy_was_caught_up_to() {
        let mut c = pr_change(Vec::new());
        let page = c.pr.as_mut().unwrap();
        page.as_of = AsOf::asked();
        let row = PullRequest { title: "Renamed on the host".into(), as_of: AsOf::asked(), ..page.clone() };
        let mut held = murdock_core::forge::PrStore::default();
        held.land(page);
        held.land(&row);
        held.show(page);
        assert_eq!(c.title().as_ref(), "Renamed on the host", "the head and the tab draw `title`");
        c.as_kind(Kind::Code);
        assert_eq!(c.title().as_ref(), "Code of Renamed on the host");
    }

    #[test]
    fn a_change_counts_its_kinds_and_a_kind_page_says_which_it_is() {
        let mut c = change();
        assert_eq!(c.kinds, vec![(Kind::Code, kinds::Count { files: 1, added: 1, removed: 1 })]);
        c.as_kind(Kind::Code);
        assert_eq!(c.kind, Some(Kind::Code));
        assert_eq!(c.title().as_ref(), "Code of feat");
        assert!(c.pr.is_none() && c.commits.is_empty());
    }

    pub(crate) fn change() -> Change {
        let diff = parse(
            "diff --git a/dir/a.rs b/dir/a.rs\n--- a/dir/a.rs\n+++ b/dir/a.rs\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n",
            Scope::Staged,
        );
        Change::from_local_pr(DraftDetail::of(local_pr(), diff, Docs::default()))
    }

    pub(crate) fn local_pr() -> LocalPr {
        LocalPr {
            branch: "feat".into(),
            parent: Some("main".into()),
            title: "feat".into(),
            description: String::new(),
            title_written: false,
            description_written: false,
            reviewers: None,
            commits: 1,
            needs_restack: false,
            head: "0".repeat(40),
            updated: "2026-09-02".into(),
        }
    }

    /// Of a line that is shown in part, what is not shown is copied with the whole line, and with no word at the end.
    #[test]
    fn a_copy_takes_what_is_not_shown_of_a_line_only_with_all_of_it() {
        use murdock_core::review::LONGEST_LINE;
        let long = "x".repeat(2 * LONGEST_LINE);
        let diff = format!(
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,3 @@\n one\n+{long}\n two\n"
        );
        let c = pr_change_of(&diff, Vec::new());
        let row = |says: &str| c.rows.iter().position(|r| row_text(r).is_some_and(|t| t.starts_with(says)));
        let [one, at, two] = ["one", "xx", "two"].map(|says| row(says).unwrap());
        let copied = |from: (usize, usize), to: (usize, usize)| {
            let [from, to] = [from, to].map(|(row, byte)| select::Spot { at: row.into(), byte });
            c.copied(Selection::all(select::column::code(0), from, to))
        };
        assert_eq!(copied((at, 0), (at, LONGEST_LINE)), long);
        assert_eq!(copied((at, 0), (at, 7)), long[..7]);
        assert_eq!(copied((at, LONGEST_LINE - 5), (at, LONGEST_LINE)), "xxxxx");
        assert_eq!(copied((one, 0), (at, LONGEST_LINE)), format!("one\n{long}"));
        assert_eq!(copied((at, LONGEST_LINE - 5), (two, 3)), format!("{}\ntwo", &long[LONGEST_LINE - 5..]));
    }

    pub(crate) fn pr_change(comments: Vec<Comment>) -> Change {
        pr_change_of(
            "diff --git a/dir/a.rs b/dir/a.rs\n--- a/dir/a.rs\n+++ b/dir/a.rs\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n",
            comments,
        )
    }

    pub(crate) fn pr_change_of(diff: &str, comments: Vec<Comment>) -> Change {
        let diff = parse(diff, Scope::PullRequest(7));
        let pr = PullRequest {
            tracker: None,
            stack: None,
            merge_commit: None,
            partial: false,
            destination_commit: None,
            joined_by: None,
            declined: None,
            as_of: Default::default(),
            id: 7,
            title: "feat".into(),
            description: String::new(),
            description_raw: None,
            state: murdock_core::forge::PrState::Open,
            author: "Me".into(),
            author_is_me: true,
            author_avatar: None,
            source_branch: "feat".into(),
            source_commit: None,
            source_url: None,
            from_fork: false,
            destination_branch: "main".into(),
            draft: false,
            comment_count: comments.len() as u64,
            approvals: 0,
            reviewer_is_me: false,
            reviewers: Vec::new(),
            created_on: "2026-09-02".into(),
            updated_on: "2026-09-02".into(),
            url: None,
        };
        Change::from_pr(PrDetail {
            pr,
            me: None,
            last_read: None,
            waiting: Vec::new(),
            words: None,
            words_at: None,
            uncommitted: 0,
            summary: String::new(),
            drafts: Vec::new(),
            files_go: murdock_core::artifact_files::goes::Goes::Nowhere(
                murdock_core::artifact_files::goes::Why::NoPlace { tries: false },
            ),
            unknown: false,
            comments,
            comments_as_of: AsOf::asked(),
            builds: Vec::new(),
            unbuilt: None,
            tasks: Default::default(),
            artifacts: None,
            diff,
            sides: Default::default(),
            on_origin: Default::default(),
            ahead: None,
            read_at: None,
            head: None,
            docs: Docs::default(),
            commits: Vec::new(),
        })
    }

    #[test]
    fn a_removed_artifact_leaves_the_page_and_an_unread_list_keeps_what_it_showed() {
        use murdock_core::forge::artifacts::{Artifact, Kind};
        let one = Artifact {
            name: "Perf".into(),
            kind: Kind::Markdown,
            body: "Faster".into(),
            commit: None,
            author: "me".into(),
            author_id: None,
            updated: String::new(),
            comment: Some(1),
            page: None,
            mine: true,
        };
        let mut was = pr_change(Vec::new());
        was.artifacts = Some(shown_artifacts(vec![one]));
        // Read again after the remove: the list is read, and empty.
        let mut now = pr_change(Vec::new());
        now.artifacts = Some(Vec::new());
        now.keeps_artifacts_of(&was);
        assert!(now.artifact_list().is_empty(), "a removed artifact stays on the page");
        // Read again before the host's own list is: what was shown stays until it is.
        let mut unread = pr_change(Vec::new());
        unread.keeps_artifacts_of(&was);
        assert_eq!(unread.artifact_list().len(), 1);
    }

    pub(crate) fn comment(id: u64, body: &str, parent: Option<u64>, inline: Option<InlineAnchor>) -> Comment {
        Comment {
            id,
            author: "Reviewer".into(),
            body: body.into(),
            created_on: "2026-09-02".into(),
            parent,
            inline,
            ..Default::default()
        }
    }

    fn on(path: &str, to: u32) -> Option<InlineAnchor> {
        Some(InlineAnchor { path: path.into(), to: Some(to), from: None, start_to: None, start_from: None })
    }

    fn stands_at(t: &Thread) -> Option<String> {
        let path = t.file.as_ref()?.0.clone();
        Some(t.spot.iter().fold(path.to_string(), |at, spot| format!("{at}, {spot}")))
    }

    #[test]
    fn a_thread_is_found_where_it_hangs_with_its_replies_in_it() {
        let c = pr_change(vec![
            comment(1, "general", None, None),
            comment(2, "on the new line", None, on("dir/a.rs", 2)),
            comment(3, "a reply", Some(2), on("dir/a.rs", 2)),
            comment(4, "further down", None, on("dir/a.rs", 3)),
        ]);
        let found = threads(&c);
        assert_eq!(
            found.iter().map(stands_at).collect::<Vec<_>>(),
            [None, Some("dir/a.rs, Line 2".into()), Some("dir/a.rs, Line 3".into())],
            "the general comment first, then the inline threads down the diff"
        );
        assert!(found[0].line.is_none(), "a general comment hangs on no line");
        let thread = &found[1];
        assert_eq!(thread.comments.len(), 2, "a reply belongs to the thread it answers");
        assert_eq!(thread.comments[1].depth, 1);
        assert!(matches!(&c.rows[thread.line.unwrap()], DiffRow::Line { text, .. } if text.whole() == "TWO"));
        let body: Vec<&str> =
            thread.comments[0].body.clone().filter_map(|ix| row_text(&c.rows[ix])).collect();
        assert_eq!(body, ["on the new line"]);
        assert_eq!(row_text(&c.rows[thread.comments[0].head]), None, "the head is furniture");
    }

    #[test]
    fn a_box_is_found_from_any_row_of_it_and_stops_at_the_next_one() {
        let c = pr_change(vec![
            comment(2, "first", None, on("dir/a.rs", 2)),
            comment(3, "a reply", Some(2), on("dir/a.rs", 2)),
            comment(4, "further down", None, on("dir/a.rs", 3)),
        ]);
        let threads = threads(&c);
        let head = threads[0].comments[0].head;
        let rows = c.box_rows(head);
        assert_eq!(rows.first().copied(), Some(head - 1), "the air over it is its top edge");
        let last = *rows.last().unwrap();
        assert!(matches!(c.rows[last - 1], DiffRow::CommentFoot { .. }));
        assert!(matches!(c.rows[last], DiffRow::Air { at: InBox::Bottom, .. }), "and that under it its last");
        assert_eq!(c.box_rows(rows[1]), rows);
        let next = threads[1].comments[0].head;
        assert!(!c.box_rows(next).contains(&head));
        let line = c.rows.iter().position(|r| matches!(r, DiffRow::Line { .. })).unwrap();
        assert!(c.box_rows(line).is_empty());
    }

    #[test]
    fn an_inline_thread_is_a_box_of_rows_inside_the_file_the_editor_draws() {
        let c = pr_change(vec![
            comment(1, "general", None, None),
            comment(2, "on the new line", None, on("dir/a.rs", 2)),
            comment(3, "a reply", Some(2), on("dir/a.rs", 2)),
        ]);
        let files = crate::page::change_section(&c).files;
        assert_eq!(files.len(), 1);
        let rows = &files[0].rows;
        let head = rows
            .iter()
            .position(|r| matches!(c.rows[*r], DiffRow::Comment { .. }))
            .expect("the thread is in the file's own rows");
        assert!(matches!(&c.rows[rows[head - 2]], DiffRow::Line { text, .. } if text.whole() == "TWO"));
        let box_rows: Vec<&DiffRow> = rows[head - 1..head + 6].iter().map(|r| &c.rows[*r]).collect();
        assert!(matches!(box_rows[0], DiffRow::Air { at: InBox::Top, .. }));
        assert!(matches!(box_rows[1], DiffRow::Comment { at: InBox::Mid, depth: 0, .. }));
        assert!(matches!(box_rows[2], DiffRow::CommentLine { at: InBox::Mid, .. }));
        assert!(matches!(box_rows[3], DiffRow::Air { at: InBox::Mid, .. }));
        assert!(matches!(box_rows[4], DiffRow::Comment { at: InBox::Mid, depth: 1, .. }));
        assert!(matches!(box_rows[5], DiffRow::CommentLine { at: InBox::Mid, .. }));
        let foot = rows[head + 5];
        assert!(
            matches!(c.rows[foot], DiffRow::CommentFoot { head: h, at: InBox::Mid, .. } if h == rows[head])
        );
        assert!(matches!(c.rows[foot + 1], DiffRow::Air { at: InBox::Bottom, .. }));
        assert!(!rows.iter().any(|r| matches!(&c.rows[*r], DiffRow::Section)));
    }

    #[test]
    fn a_resolved_thread_is_one_line_until_it_is_opened() {
        let mut c = pr_change(vec![
            Comment { resolved: true, ..comment(2, "Why?\n\nIt reads twice.", None, on("dir/a.rs", 2)) },
            comment(3, "Because", Some(2), on("dir/a.rs", 2)),
        ]);
        let foot = |c: &Change| c.rows.iter().any(|r| matches!(r, DiffRow::CommentFoot { .. }));
        let said = |r: &DiffRow| matches!(r, DiffRow::Resolved { ids, says, open: false, at: InBox::Only, .. } if ids[..] == [2, 3] && says.as_ref() == "Why?");
        assert_eq!(c.rows.iter().filter(|r| said(r)).count(), 1);
        assert_eq!((c.row_of(3), foot(&c)), (c.row_of(2), false), "every comment is found at the line");
        let found = threads(&c);
        assert_eq!((found.len(), found[0].resolved, found[0].comments.len()), (1, true, 2));
        assert!(c.unfold(2, true) && foot(&c));
        let found = threads(&c);
        assert_eq!((found.len(), found[0].resolved, found[0].comments.len()), (1, true, 2));
        assert!(c.unfold(2, false) && !foot(&c));
    }

    #[test]
    fn the_threads_are_read_through_in_the_order_of_the_page() {
        let gone = |path: &str| InlineAnchor { to: Some(400), ..on(path, 1).unwrap() };
        let file = InlineAnchor { to: None, ..on("dir/a.rs", 1).unwrap() };
        let mut c = pr_change(vec![
            comment(1, "outdated", None, Some(gone("dir/a.rs"))),
            comment(2, "line 3", None, on("dir/a.rs", 3)),
            comment(3, "elsewhere", None, Some(gone("z.rs"))),
            Comment { resolved: true, ..comment(4, "line 1", None, on("dir/a.rs", 1)) },
            comment(5, "the file", None, Some(file)),
            comment(6, "the change", None, None),
            comment(7, "elsewhere", None, Some(gone("b.rs"))),
            comment(8, "line 3 too", None, on("dir/a.rs", 3)),
        ]);
        let order = [6, 5, 4, 2, 8, 1, 7, 3];
        let ids = |c: &Change| threads(c).iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(ids(&c), order);
        let walk = |c: &Change, show, forward| {
            let all = threads(c);
            let next = |at: &u64| step_thread(&all, show, Some(*at), forward);
            std::iter::successors(step_thread(&all, show, None, forward), next).collect::<Vec<_>>()
        };
        assert_eq!(walk(&c, Show::All, true), order);
        assert_eq!(walk(&c, Show::All, false), order.iter().rev().copied().collect::<Vec<_>>());
        assert_eq!(walk(&c, Show::Resolved, true), [4]);
        let mut reached = Vec::new();
        while let Some(id) = step_thread(&threads(&c), Show::Open, reached.last().copied(), true) {
            reached.push(id);
            c.lay_comments(|all| all.iter_mut().filter(|x| x.id == id).for_each(|x| x.resolved = true));
        }
        assert_eq!(reached, [6, 5, 2, 8, 1, 7, 3]);
        c.set_unseen([8].into());
        assert_eq!(walk(&c, Show::New, true), [8]);
    }

    #[test]
    fn a_resolved_thread_is_open_while_one_of_its_comments_is_written_again() {
        let resolved = Comment { resolved: true, ..comment(1, "Done", None, on("dir/a.rs", 2)) };
        let mut c = pr_change(vec![resolved]);
        let rooms = |c: &Change| c.rows.iter().filter(|r| matches!(r, DiffRow::Room { .. })).count();
        assert_eq!(rooms(&c), 0);
        c.set_writing(Some(Writing { on: Place::Edit { comment: 1 }, draft: 7, rows: 3 }));
        assert_eq!(rooms(&c), 3);
        c.set_writing(None);
        assert!(c.rows.iter().any(|r| matches!(r, DiffRow::Resolved { open: false, .. })));
    }

    #[test]
    fn a_page_read_again_keeps_what_was_opened_and_what_is_new() {
        let read = || {
            let resolved = Comment { resolved: true, ..comment(1, "Done", None, on("dir/a.rs", 2)) };
            pr_change(vec![resolved, comment(2, "New", None, on("dir/a.rs", 1))])
        };
        let mut before = read();
        before.unfold(1, true);
        before.set_unseen([2].into());
        let mut after = read();
        after.carry_over(&before, &HashSet::new());
        assert_eq!(after.rows.len(), before.rows.len());
        assert!(threads(&after).iter().any(|th| th.new));
    }

    #[test]
    fn a_comment_on_more_lines_than_one_says_which() {
        let range = |from, to| InlineAnchor { start_to: Some(from), ..on("dir/a.rs", to).unwrap() };
        let c = pr_change(vec![
            comment(1, "Both", None, Some(range(1, 3))),
            comment(2, "One", None, Some(range(2, 2))),
        ]);
        let said = |id| match &c.rows[c.row_of(id).unwrap()] {
            DiffRow::Comment { by, .. } => by.lines.clone(),
            _ => None,
        };
        assert_eq!((said(1), said(2)), (Some("Lines 1–3".into()), None));
        let all = threads(&c);
        assert_eq!((all[1].id, stands_at(&all[1])), (1, Some("dir/a.rs, Lines 1–3".into())));
        assert_eq!((c.lines_of(1).len(), c.lines_of(2)), (3, vec![all[0].line.unwrap()]));
    }

    #[test]
    fn a_comments_markdown_is_drawn_and_its_marks_are_not() {
        let out = body_lines(
            "# Why\nfirst\nsecond\n- one\n  - [x] two\n> said\n*not* a * b",
            &Measure::even(BOX_COLS),
        );
        assert_eq!(body_texts(&out), ["Why", "first", "second", "one", "two", "said", "not a * b"]);
        assert!(out[0].shape.heading && out[5].shape.quote);
        assert_eq!(out[4].shape.indent, 1);
        let bold = body_lines("- the **limit** is here", &Measure::even(BOX_COLS));
        assert_eq!(bold[0].text.marks, [(4..9, Mark::Strong)]);
    }

    #[test]
    fn a_change_wrapped_again_says_where_each_row_went() {
        let long = "words long enough to go on past the first line of their box ".repeat(3);
        let said = |id, text: &str, line| comment(id, text, None, on("dir/a.rs", line));
        let mut c = pr_change(vec![said(1, &long, 2), said(2, "second", 3)]);
        assert!(c.fit_boxes().is_none(), "as wide as it was built");
        let before = c.rows.clone();
        c.fit = Measure::even(BOX_MIN);
        c.rebuild_rows();
        assert!(c.rows.len() > before.len(), "a narrower box has more lines");
        let narrow = c.rows.clone();
        let at = c.fit_boxes().expect("back to the room there is");
        assert_eq!((at.len(), c.rows.len()), (narrow.len(), before.len()));
        for (from, &to) in at.iter().enumerate().filter(|(i, _)| !narrow[*i].wrapped()) {
            assert_eq!(std::mem::discriminant(&narrow[from]), std::mem::discriminant(&c.rows[to]));
        }
        assert!(at.is_sorted());
        assert!(c.fit_boxes().is_none());
    }

    fn texts(rows: &[(Tie, Prose)]) -> Vec<&str> {
        rows.iter().map(|(_, p)| p.text.as_ref()).collect()
    }

    fn body_texts(rows: &[BodyRow]) -> Vec<&str> {
        rows.iter().map(|r| r.text.text.as_ref()).collect()
    }

    fn marked(row: &Prose) -> Vec<&str> {
        row.code.iter().map(|r| &row.text[r.clone()]).collect()
    }

    #[test]
    fn a_body_is_wrapped_to_the_measure_and_keeps_its_paragraphs() {
        let out = wrapped(&Prose::plain("one two three four"), &Measure::even(9), false);
        assert_eq!(texts(&out), ["one two", "three", "four"], "whole words while they fit");
        assert!(out.iter().all(|(_, l)| l.text.chars().count() <= 9));
        assert_eq!(
            texts(&wrapped(&Prose::plain("aaaaaaaaaaaa b"), &Measure::even(5), false)),
            ["aaaaa", "aaaaa", "aa b"]
        );
        assert!(wrapped(&Prose::plain("   "), &Measure::even(9), false).is_empty());
        assert_eq!(
            body_texts(&body_lines("\n\none\n\n\ntwo\n\n", &Measure::even(BOX_COLS))),
            ["one", "", "two"]
        );
    }

    #[test]
    fn a_bodys_code_spans_survive_the_wrap() {
        let out = body_lines("Call `Stack::restack` first.", &Measure::even(BOX_COLS));
        assert_eq!(body_texts(&out), ["Call Stack::restack first."]);
        assert_eq!(marked(&out[0].text), ["Stack::restack"]);
        let out = wrapped(&crate::inline::parse("aa `bb cc` dd"), &Measure::even(6), false);
        assert_eq!(texts(&out), ["aa bb", "cc dd"]);
        assert_eq!(marked(&out[0].1), ["bb"]);
        assert_eq!(marked(&out[1].1), ["cc"]);
        let out = wrapped(&crate::inline::parse("`a` `b`"), &Measure::even(20), false);
        assert_eq!(texts(&out), ["a b"]);
        assert_eq!(marked(&out[0].1), ["a", "b"]);
    }

    #[test]
    fn a_wider_number_leaves_the_text_of_its_list_less_room() {
        let words = "word ".repeat(40);
        let longest = |n: usize| {
            let out = body_lines(&format!("1. {words}\n{n}. {words}"), &Measure::even(60));
            out.iter().map(|r| r.text.text.len()).max().unwrap()
        };
        assert_eq!(
            (longest(2), longest(100_000)),
            (54, 54 - 5),
            "five digits more, and lines end with a word"
        );
    }

    #[test]
    fn a_fenced_block_loses_its_fences_and_keeps_its_indent() {
        let out = body_lines(
            "Like this:\n\n```rust\nfn main() {\n    go();\n}\n```\n\nand no more.",
            &Measure::even(BOX_COLS),
        );
        assert_eq!(body_texts(&out), ["Like this:", "", "fn main() {", "    go();", "}", "", "and no more."]);
        let block: Vec<Option<Slab>> = out.iter().map(|r| r.block).collect();
        assert_eq!(block[0], None);
        assert_eq!(block[2], Some(Slab { top: true, bottom: false }));
        assert_eq!(block[3], Some(Slab { top: false, bottom: false }));
        assert_eq!(block[4], Some(Slab { top: false, bottom: true }));
        assert_eq!(block[6], None);
        let long = format!("```\n{}\n```", "x".repeat(BOX_COLS + 3));
        assert_eq!(
            body_texts(&body_lines(&long, &Measure::even(BOX_COLS))),
            ["x".repeat(BOX_COLS), "xxx".into()]
        );
    }

    const SAID: &str = "Two things here, and the first is the longer of them.\n\nSecond:\n\n\
        - `a_rather_long_name_for_a_field` goes\n  - so does this one\n\n```\nfn main() {\n    go();\n}\n```";
    const SEEN: &str = "Two things here, and the first is the longer of them.\n\nSecond:\n\n\
        • a_rather_long_name_for_a_field goes\n  • so does this one\n\nfn main() {\n    go();\n}";

    /// A comment that says `said` between two lines of code, wrapped to `cols` letters.
    pub(crate) fn rows_of(said: &str, cols: usize) -> Vec<DiffRow> {
        let line = |text| line(LineKind::Context, Some(1), Some(1), text);
        let said = body_lines(said, &Measure::even(cols)).into_iter().map(|says| DiffRow::CommentLine {
            says: Box::new(says),
            depth: 0,
            pending: false,
            at: InBox::Mid,
        });
        [line("let above = 1;")].into_iter().chain(said).chain([line("let below = 2;")]).collect()
    }

    fn clicked(rows: &[DiffRow], row: usize, byte: usize, clicks: usize) -> String {
        let at = select::Spot { at: row.into(), byte };
        let sel = Selection::press(select::column::code(0), at, clicks, &rows_said_with(rows, row));
        sel.text((0..rows.len()).filter_map(|n| Some((n.into(), row_said(&rows[n])?))))
    }

    #[test]
    fn three_clicks_in_a_comment_take_its_paragraph_however_it_is_wrapped() {
        for cols in 5..90 {
            let rows = rows_of(SAID, cols);
            for row in 1..rows.len() - 1 {
                let took = clicked(&rows, row, 0, 3);
                assert!(took.contains(row_text(&rows[row]).unwrap_or_default()), "{cols}, {row}: {took}");
                let whole = |line: &str| took == line.trim_start_matches([' ', '•']) || took == line;
                assert!(took.is_empty() || SEEN.lines().any(whole), "{cols} columns, row {row}: {took}");
            }
            assert_eq!(clicked(&rows, 0, 5, 3), "let above = 1;", "a line of code is taken alone");
            assert_eq!(clicked(&rows, rows.len() - 1, 5, 3), "let below = 2;");
        }
    }

    #[test]
    fn two_clicks_take_a_word_that_was_cut_to_fit() {
        for cols in 5..60 {
            let rows = rows_of(SAID, cols);
            let start = rows.iter().position(|r| row_text(r).is_some_and(|t| t.starts_with("a_r"))).unwrap();
            let last = rows.iter().position(|r| row_text(r).is_some_and(|t| t.contains("goes"))).unwrap();
            for row in start..last {
                assert_eq!(clicked(&rows, row, 1, 2), "a_rather_long_name_for_a_field", "{cols}, {row}");
            }
        }
        assert_eq!(clicked(&rows_of("one two", 5), 1, 1, 2), "one", "a word that ends its row ends there");
    }

    impl Change {
        fn row_of_comment(&self, id: u64) -> usize {
            self.line_of(&Place::Edit { comment: id }).unwrap()
        }
    }

    fn draft(id: u64, on: Place, body: &str) -> Draft {
        Draft {
            id,
            on,
            body: body.into(),
            caret: 0,
            failed: false,
            stayed: false,
            over: None,
            sending: None,
            known: None,
        }
    }

    #[test]
    fn the_composer_has_room_under_its_line_and_folds_into_its_draft() {
        let mut c = pr_change(vec![comment(1, "Why?", None, on("dir/a.rs", 3))]);
        let bare = c.rows.len();
        let on = Place::Lines { anchor: on("dir/a.rs", 3).unwrap(), head: None };
        let line = c.line_of(&on).unwrap();
        c.set_writing(Some(Writing { on: on.clone(), draft: 5, rows: 7 }));
        assert_eq!((c.room(), c.rows.len()), (Some(line + 1), bare + 7));
        assert_eq!(c.written_on(line + 1), Some((line, line)));
        let draft = draft(5, on.clone(), "![](file:///x.png)\nBecause");
        c.set_drafts(vec![draft.clone()]);
        assert_eq!(c.rows.len(), bare + 7);
        c.set_writing(None);
        let said = |r: &DiffRow| matches!(r, DiffRow::Draft { says, .. } if says.as_ref() == "Because");
        assert_eq!((c.room(), c.rows.len(), said(&c.rows[line + 1])), (None, bare + 1, true));
        let gone = Place::Lines { anchor: super::tests::on("dir/a.rs", 4000).unwrap(), head: None };
        c.set_drafts(vec![Draft { on: gone, ..draft }]);
        assert_eq!((c.rows.len(), c.loose_drafts().len()), (bare, 1));
    }

    #[test]
    fn words_stand_where_the_page_has_them_until_it_is_read_again() {
        let at = |line, commit: &str| Place::Lines {
            anchor: on("dir/a.rs", line).unwrap(),
            head: Some(ReadAt::new(commit.repeat(40), "main")),
        };
        let draft = |id, on| draft(id, on, "Because");
        let mut c = pr_change(Vec::new());
        c.source.as_mut().unwrap().read_at = Some(ReadAt::new("a".repeat(40), "main"));
        c.drafts_read(vec![draft(5, at(3, "a"))]);
        // A read that has not landed yet numbered them.
        c.drafts_read(vec![draft(5, at(2, "b")), draft(6, at(1, "a"))]);
        let now =
            |c: &Change| c.source.as_ref().unwrap().drafts.iter().map(|d| d.on.clone()).collect::<Vec<_>>();
        assert_eq!(now(&c), [at(3, "a"), at(1, "a")]);
        c.source.as_mut().unwrap().read_at = Some(ReadAt::new("b".repeat(40), "main"));
        c.drafts_read(vec![draft(5, at(2, "b"))]);
        assert_eq!(now(&c), [at(2, "b")]);
    }

    #[test]
    fn a_comment_over_the_one_being_written_is_as_much_deeper_as_it_is_tall() {
        let on_3 = || on("dir/a.rs", 3);
        let written = Writing { on: Place::Lines { anchor: on_3().unwrap(), head: None }, draft: 5, rows: 7 };
        let depth = |said: Vec<Comment>| {
            let mut c = pr_change(said);
            c.set_writing(Some(written.clone()));
            let mut view = crate::diffview::DiffView::new();
            view.reset(&c);
            (view.depth_of(&c, c.room().unwrap(), 0).unwrap(), c.rows.len())
        };
        let (was, rows) = depth(vec![]);
        let (now, more) = depth(vec![comment(1, "Why?", None, on("dir/a.rs", 2))]);
        assert!(more > rows);
        assert_eq!(now - was, (more - rows) as f32 * crate::theme::DIFF_ROW_H);
        for line in [3, 4] {
            assert_eq!(depth(vec![comment(1, "Why?", None, on("dir/a.rs", line))]).0, was);
        }
    }

    #[test]
    fn of_two_held_comments_saying_the_same_the_one_asked_for_is_rewritten() {
        let held = |id, line| {
            let mut c = comment(id, "Same here.", None, on("dir/a.rs", line));
            c.pending = true;
            c
        };
        let first = murdock_core::review::pending::PENDING_ID_BASE;
        let mut c = pr_change(vec![held(first, 2), held(first + 1, 3)]);
        let at = |id| Place::Held { id, body: "Same here.".into() };
        let row = c.line_of(&at(first + 1)).unwrap();
        assert!(matches!(c.rows[row], DiffRow::Comment { id, .. } if id == first + 1));
        assert!(!c.same_place(&at(first), &at(first + 1)));
        c.set_writing(Some(Writing { on: at(first + 1), draft: 1, rows: 4 }));
        assert_eq!(c.room(), Some(row + 1));
        c.set_writing(None);
        c.lay_comments(|all| all.retain(|c| c.id != first + 1));
        assert!(c.same_place(&at(first), &at(first + 1)));
    }

    #[test]
    fn what_is_lit_stays_lit_when_room_is_made_over_it() {
        let mut c = pr_change(vec![comment(1, "Why?", None, on("dir/a.rs", 3))]);
        let lines = |c: &Change| {
            (0..c.rows.len()).filter(|r| matches!(c.rows[*r], DiffRow::Line { .. })).collect::<HashSet<_>>()
        };
        let (before, step, thread) = (c.rows.clone(), lines(&c), c.box_rows(c.row_of_comment(1)));
        c.set_writing(Some(Writing {
            on: Place::Lines { anchor: on("dir/a.rs", 1).unwrap(), head: None },
            draft: 1,
            rows: 5,
        }));
        assert_eq!(Moved::laid(&before, &c).lit(&step), lines(&c));
        let lit = Moved::laid(&before, &c).lit(&thread.into_iter().collect());
        assert_eq!(lit, c.box_rows(c.row_of_comment(1)).into_iter().collect());
        let (before, on_it) = (c.rows.clone(), lit.into_iter().chain(step).collect());
        c.lay_comments(|all| all.clear());
        assert_eq!(Moved::laid(&before, &c).lit(&on_it), HashSet::new(), "what a thread lit goes with it");
    }

    #[test]
    fn two_threads_on_one_line_are_two_boxes() {
        let mut c = vec![
            comment(2, "first", None, on("dir/a.rs", 2)),
            comment(3, "second", None, on("dir/a.rs", 2)),
            comment(4, "to the first", Some(2), on("dir/a.rs", 2)),
            comment(5, "to that", Some(4), on("dir/a.rs", 2)),
        ];
        c[0].resolved = true;
        let mut c = pr_change(c);
        c.unfold(2, true);
        let feet: Vec<(u64, bool)> = c
            .rows
            .iter()
            .filter_map(|r| match r {
                DiffRow::CommentFoot { head, resolved, .. } => match &c.rows[*head] {
                    DiffRow::Comment { id, .. } => Some((*id, *resolved)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(feet, [(2, true), (3, false)]);
        let found: Vec<Vec<u64>> =
            threads(&c).iter().map(|t| t.comments.iter().map(|b| b.id).collect()).collect();
        assert_eq!(found, [vec![2, 4, 5], vec![3]]);
    }

    #[test]
    fn a_comment_s_first_line_is_whole_however_its_box_is_wrapped() {
        let said = "word ".repeat(40);
        let c = pr_change(vec![comment(2, &format!("\n{said}\nmore"), None, on("dir/a.rs", 1))]);
        assert_eq!(threads(&c)[0].comments[0].first_line(&c), said.trim());
    }

    #[test]
    fn an_artifacts_comment_is_a_thread_only_once_it_is_answered() {
        use murdock_core::forge::artifacts::{Kind, NewArtifact, comment_text};
        let (name, body) = ("Perf".into(), "Fast".into());
        let text = comment_text(&NewArtifact { name, kind: Kind::Markdown, body, commit: None }, None);
        let (kept, asked) = (comment(1, &text, None, None), comment(3, "Why?", None, None));
        let found = |said: Vec<Comment>| {
            let mut c = pr_change(said.clone());
            assert_eq!(threads(&c).len(), 2, "one that is not listed is in the threads");
            c.artifacts = Some(shown_artifacts(murdock_core::forge::artifacts::from_comments(&said)));
            c.rebuild_rows();
            threads(&c).iter().map(|t| (t.id, t.comments.len())).collect::<Vec<_>>()
        };
        assert_eq!(found(vec![kept.clone(), asked.clone()]), [(3, 1)]);
        let answer = comment(2, "The second bar is wrong", Some(1), None);
        assert_eq!(found(vec![kept, asked, answer]), [(1, 2), (3, 1)]);
    }

    #[test]
    fn a_pending_comment_has_no_foot_and_is_not_open() {
        let mut held = comment(2, "later", None, on("dir/a.rs", 2));
        held.pending = true;
        let c = pr_change(vec![held]);
        assert!(!c.rows.iter().any(|r| matches!(r, DiffRow::CommentFoot { .. })));
        let last = c.rows.iter().position(|r| matches!(r, DiffRow::Air { at: InBox::Bottom, .. })).unwrap();
        assert!(matches!(c.rows[last - 1], DiffRow::CommentLine { .. }));
        assert!(threads(&c)[0].pending() && !threads(&c)[0].open());
    }

    #[test]
    fn a_comment_with_no_line_here_is_in_the_discussion_once() {
        let whole = InlineAnchor::line("dir/a.rs", None, None);
        let c = pr_change(vec![
            comment(2, "on the file", None, Some(whole.clone())),
            comment(3, "a reply", Some(2), Some(whole)),
            comment(4, "on a line long gone", None, on("dir/a.rs", 90)),
            comment(5, "on a file long gone", None, on("dir/b.rs", 1)),
        ]);
        let found: Vec<_> = threads(&c)
            .iter()
            .map(|t| (t.comments[0].id, t.comments.len(), t.line, stands_at(t).unwrap(), t.outdated))
            .collect();
        assert_eq!(
            found,
            [
                (2, 2, None, "dir/a.rs, File".into(), false),
                (4, 1, None, "dir/a.rs, Line 90".into(), true),
                (5, 1, None, "dir/b.rs, Line 1".into(), true),
            ]
        );
    }

    #[test]
    fn a_change_nobody_commented_on_has_no_threads() {
        assert!(threads(&pr_change(Vec::new())).is_empty());
    }

    #[test]
    fn picked_lines_carry_their_code_and_where_it_came_from() {
        let c = change();
        let first = c.rows.iter().position(|r| matches!(r, DiffRow::Line { .. })).unwrap();
        assert_eq!(picked_lines(&c, first, first), Some(("dir/a.rs:1".into(), "one".into(), 1)));
        assert_eq!(
            picked_lines(&c, first, first + 3),
            Some(("dir/a.rs:1-3".into(), "one\ntwo\nTWO\nthree".into(), 4))
        );
        assert_eq!(picked_lines(&c, 0, first + 3).map(|(_, _, n)| n), Some(4));
        assert_eq!(picked_lines(&c, 0, first - 1), None, "and a run with no line in it copies nothing");
    }

    fn parsed(text: &str, token: Token) -> (usize, Vec<Span>) {
        (text.len(), vec![Span::new(0..text.len(), token)])
    }

    fn line(kind: LineKind, old_no: Option<u32>, new_no: Option<u32>, text: &str) -> DiffRow {
        DiffRow::Line {
            kind,
            old_no,
            new_no,
            text: text.to_string().into(),
            emphasis: Vec::new(),
            unpushed: false,
        }
    }

    #[test]
    fn a_row_takes_the_colours_of_its_own_side_and_line_number() {
        let mut highlights = Highlights::new();
        highlights.insert(
            3,
            FileSyntax {
                old: Colours::of([parsed("gone", Token::Comment), parsed("kept", Token::Keyword)]),
                new: Colours::of([parsed("kept", Token::Keyword), parsed("fresh", Token::String)]),
            },
        );
        let removed = line(LineKind::Removed, Some(1), None, "gone");
        assert_eq!(row_tokens(&highlights, Some(3), &removed), [Span::new(0..4, Token::Comment)]);
        let added = line(LineKind::Added, None, Some(2), "fresh");
        assert_eq!(row_tokens(&highlights, Some(3), &added), [Span::new(0..5, Token::String)]);
        let context = line(LineKind::Context, Some(2), Some(1), "kept");
        assert_eq!(row_tokens(&highlights, Some(3), &context), [Span::new(0..4, Token::Keyword)]);

        assert!(row_tokens(&highlights, Some(4), &context).is_empty());
        assert!(row_tokens(&highlights, None, &context).is_empty());
        assert!(row_tokens(&highlights, Some(3), &line(LineKind::Added, None, Some(9), "x")).is_empty());
        assert!(row_tokens(&highlights, Some(3), &line(LineKind::Added, None, Some(2), "wider!")).is_empty());
    }

    /// What an added line may have over it.
    #[derive(Default)]
    struct Over {
        tokens: Vec<Span>,
        emphasis: Vec<Range<usize>>,
        sel: Option<Range<usize>>,
        found: Vec<Range<usize>>,
        current: Option<(usize, usize)>,
        link: Option<Range<usize>>,
    }

    fn added(text: &str, o: Over) -> Vec<(Range<usize>, HighlightStyle)> {
        let t = &GITHUB_DARK;
        let (link, line) = (o.link.as_ref(), LineKind::Added);
        super::runs(t, text, &o.tokens, &o.emphasis, line, o.sel, t.selection, &o.found, o.current, link)
    }

    #[test]
    fn syntax_and_changed_words_become_one_ordered_set_of_runs() {
        let t = &GITHUB_DARK;
        let strong = t.diff_added_word;
        let tokens = vec![Span::new(0..2, Token::Keyword)];
        let out =
            added("abcd", Over { tokens, emphasis: vec![Range { start: 1, end: 3 }], ..Default::default() });
        let ranges: Vec<Range<usize>> = out.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, vec![0..1, 1..2, 2..3], "the tail carries no style and is left out");
        let ink =
            |word| Some(crate::theme::contrast::token(t, Token::Keyword, Surface::of(LineKind::Added, word)));
        assert_eq!(out[0].1.color, ink(false));
        assert_eq!(out[0].1.background_color, None);
        assert_eq!(out[1].1.color, ink(true));
        assert_eq!(out[1].1.background_color, Some(strong));
        assert_eq!(out[2].1.color, None);
        assert_eq!(out[2].1.background_color, Some(strong));
        assert!(added("abcd", Over::default()).is_empty());

        let emphasis = vec![Range { start: 0, end: 2 }];
        let sel = added("abcd", Over { emphasis, sel: Some(1..4), ..Default::default() });
        assert_eq!(sel[0].1.background_color, Some(strong), "before the selection");
        assert_eq!(sel[1].1.background_color, Some(t.selection), "the changed word under it");
        assert_eq!(sel[2].1.background_color, Some(t.selection));
        assert_eq!(added("abcd", Over { sel: Some(0..2), ..Default::default() }).len(), 1);
    }

    #[test]
    fn a_finds_matches_are_lit_and_the_current_one_loudest() {
        let t = &GITHUB_DARK;
        let found = || Over { found: vec![0..3, 4..7], current: Some((4, 7)), ..Default::default() };
        let out = added("row row", found());
        let ranges: Vec<Range<usize>> = out.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, vec![0..3, 4..7]);
        assert_eq!(out[0].1.background_color, Some(t.find_match));
        assert_eq!(out[1].1.background_color, Some(t.find_current));
        let over = added("row row", Over { sel: Some(0..7), ..found() });
        assert_eq!(over[0].1.background_color, Some(t.selection));
        assert_eq!(over.last().unwrap().1.background_color, Some(t.find_current));
    }

    #[test]
    fn a_hovered_name_is_underlined_and_keeps_its_colour() {
        let t = &GITHUB_DARK;
        let tokens = vec![Span::new(0..3, Token::Keyword)];
        let out = added("let reload = 1;", Over { tokens, link: Some(4..10), ..Default::default() });
        let hovered = out.iter().find(|(r, _)| *r == (4..10)).expect("the name is a run of its own");
        assert!(hovered.1.underline.is_some());
        assert_eq!(hovered.1.color, None, "no grammar coloured it, and the hover does not either");
        let keyword = out.iter().find(|(r, _)| *r == (0..3)).expect("the keyword is still a run");
        let ink = crate::theme::contrast::token(t, Token::Keyword, Surface::of(LineKind::Added, false));
        assert_eq!(keyword.1.color, Some(ink));
        assert!(keyword.1.underline.is_none(), "only what the pointer is on is a link");
    }

    #[test]
    fn a_run_never_lands_inside_a_character() {
        let out = super::runs(
            &GITHUB_DARK,
            "héllo",
            &[Span::new(0..2, Token::String)],
            &[],
            LineKind::Context,
            None,
            GITHUB_DARK.selection,
            &[],
            None,
            None,
        );
        assert!(
            out.iter().all(|(r, _)| "héllo".is_char_boundary(r.start) && "héllo".is_char_boundary(r.end))
        );
    }
}
