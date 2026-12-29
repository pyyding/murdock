//! Law:              A page read again by itself, or a comment that comes, takes away nothing a person set on it but
//!                   what is itself gone: the files' tabs, their order and the one in front, how far each is read, the
//!                   lines shown around a hunk, folders folded, the row the keys stand on, lines struck, picked and
//!                   selected, resolved threads opened, the comment lit, the box to write in with words or without,
//!                   how far the list of files and the threads are scrolled, and what is selected in one. A file that
//!                   is taken out of the change keeps its tab, as one from outside it. Those and the list of the whole
//!                   repository are then as the commit read has them, and a file that is gone says so. A closed tab
//!                   comes back where it stood, at the line it was read to, and is not read again before.
//! Source:           `ui-flow.md`, "A page read again", 2026-12-23.
//! Domain:           pushes that write, add and take out lines, and add, remove, rename, delete and reorder files, in
//!                   the change and outside it; lines that come to the base or go from it; comments, answers and
//!                   resolved threads, read with the page or by themselves; from the code and from the threads. Held
//!                   apart: which of two brackets next to each other is which; a file known by its path alone that is
//!                   renamed; an added one that one push both renames and changes, which may be another; and whether
//!                   the lines shown around a hunk stay where another hunk only borders on them, or where lines of
//!                   the base come between.
//! Reference:        [`World`] below: every file, line and comment there ever was, dead ones too, and what is shown of
//!                   them before and after, told by who they are and never by where they stand.
//! Production path:  `Change::carry_over`, `Beside::read` from real commits, `DiffView::reread`,
//!                   `DiffView::rows_laid` and `Main::reopen_tab`, through `Main` as the app calls them.
//! Prove it rejects: on the code of 8963cb0fe 65 of 72 cases fail. With any one thing not carried, 2 to 65 of 72 do:
//!                   21 where the list of the repository stays as it was, 6 where a file from outside does, 5 where
//!                   the box does. Where a file taken out of the change loses its tab, or one with none is read
//!                   again, no run of 32 cases passes; where a closed one comes back at its top, 4 of 8 of 16 do not.
//!                   Where an added file's new name is not looked up, the threads' 32 cases fail.

use super::find_place::{Line, Numbers, Screen, hunks, numbers, written};
use super::line_written_on::{commits, git};
use super::{
    Load, Main, Pane, Read,
    detail::read::follows_writes::page_up,
    tabs::{Closed, DetailKey, Tab},
    threads::PAGE,
};
use crate::change::{
    Change, DiffRow, row_text,
    tests::{comment, pr_change_of},
};
use crate::page;
use crate::select::{self, Selection, Spot, column, part};
use crate::theme::DIFF_ROW_H;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px, size};
use murdock_core::{
    forge::{Comment, Forge as _, InlineAnchor, fake::FakeForge},
    review::{
        Scope,
        drafts::{Drafts, Place},
    },
};
use murdock_kit::order::Move;
use proptest::{prelude::*, test_runner::TestRunner};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::{ops::Range, sync::Arc};

const DIRS: [&str; 4] = ["app", "core/a", "core/b", "web/src/page"];
/// How high the window is.
const SEEN: f32 = 500.;
const WORDS: &str = "Not said yet.";

/// What a person does, in the file in front where it is of one.
#[derive(Debug, Clone)]
enum Act {
    Opens(usize),
    Passes(usize),
    Closes(usize),
    /// The tab that was closed last.
    Reopens,
    MovesTab(usize, usize),
    Scrolls(usize),
    ScrollsFiles(usize),
    Folds(usize),
    Expands(usize, bool),
    Strikes(usize, usize),
    Picks(usize, usize),
    Selects(usize, usize),
    Unfolds(usize),
    /// The box of a comment, as when it is gone to.
    Lights(usize),
    /// Opens a box to write in, and whether it has words, or closes the one there is.
    Writes(Option<usize>, bool),
    /// Lists the whole repository, or the files of the change.
    Browses(bool),
    /// Through a name that is looked up.
    OpensOutside(usize),
    ToThreads(bool),
    ScrollsThreads(usize),
    SelectsSaid(usize),
    /// To a thread, which opens it.
    GoesTo(usize),
}

#[derive(Debug, Clone)]
enum Edit {
    /// So many lines over the one at a place.
    Adds(usize, usize),
    Writes(usize),
    TakesOut(usize),
    /// Lines that come to the base, and so to the head.
    Merges(usize, usize),
    Renames,
    /// The pull request deletes it.
    Deletes,
    /// It is as in the base again.
    Leaves,
    /// A line goes from the base, in a file the pull request does not touch.
    MergesOut(usize),
    /// The same of all of a file.
    Drops,
}

#[derive(Debug, Clone)]
enum Event {
    /// Edits, each to a file, new files, and the order of all.
    Pushes(Vec<(usize, Edit)>, usize, Option<u64>),
    Says(usize),
    Answers(usize),
    Resolves(usize),
}

#[derive(Debug, Clone)]
enum Step {
    Does(Act),
    /// Whether the page is read again for it, or it is laid on the page there is.
    Comes(Event, bool),
}

/// Rounds of things set on one page, the code or the threads, and of what then comes. `threads`: of each as many.
fn steps(threads: bool) -> impl Strategy<Value = Vec<Step>> {
    let n = || 0..400usize;
    let on_code = prop_oneof![
        3 => n().prop_map(Act::Opens),
        1 => n().prop_map(Act::Passes),
        2 => n().prop_map(Act::Closes),
        2 => Just(Act::Reopens),
        1 => (n(), n()).prop_map(|(a, b)| Act::MovesTab(a, b)),
        6 => n().prop_map(Act::Scrolls),
        2 => n().prop_map(Act::ScrollsFiles),
        1 => n().prop_map(Act::Folds),
        4 => (n(), any::<bool>()).prop_map(|(h, above)| Act::Expands(h, above)),
        4 => (n(), 0..6usize).prop_map(|(a, n)| Act::Strikes(a, n)),
        2 => (n(), 0..6usize).prop_map(|(a, n)| Act::Picks(a, n)),
        2 => (n(), 0..6usize).prop_map(|(a, n)| Act::Selects(a, n)),
        1 => n().prop_map(Act::Unfolds),
        2 => n().prop_map(Act::Lights),
        2 => (prop::option::weighted(0.8, n()), any::<bool>()).prop_map(|(at, words)| Act::Writes(at, words)),
        2 => any::<bool>().prop_map(Act::Browses),
        4 => n().prop_map(Act::OpensOutside),
    ];
    let on_threads = prop_oneof![
        3 => n().prop_map(Act::ScrollsThreads),
        2 => n().prop_map(Act::SelectsSaid),
        1 => n().prop_map(Act::GoesTo),
        1 => n().prop_map(Act::Unfolds),
    ];
    rounds(prop_oneof![
        if threads { 1 } else { 12 } => prop::collection::vec(on_code, 3..12).prop_map(|acts| (false, acts)),
        1 => prop::collection::vec(on_threads, 1..4).prop_map(|acts| (true, acts)),
    ])
}

/// Files that are opened, read some way down, closed and brought back.
fn closes() -> impl Strategy<Value = Vec<Step>> {
    let n = || 0..400usize;
    let act = prop_oneof![
        1 => n().prop_map(Act::Opens),
        2 => n().prop_map(Act::OpensOutside),
        3 => n().prop_map(Act::Scrolls),
        1 => (n(), n()).prop_map(|(a, b)| Act::MovesTab(a, b)),
        3 => n().prop_map(Act::Closes),
        2 => Just(Act::Reopens),
    ];
    let acts = (prop::option::of(Just(Act::Reopens)), prop::collection::vec(act, 2..6));
    rounds(acts.prop_map(|(first, acts)| (false, first.into_iter().chain(acts).collect())))
}

/// What a person does each time, on the threads or on the code, and what comes then.
fn rounds(acts: impl Strategy<Value = (bool, Vec<Act>)>) -> impl Strategy<Value = Vec<Step>> {
    let n = || 0..400usize;
    let edit = prop_oneof![
        4 => (n(), 1..30usize).prop_map(|(at, n)| Edit::Adds(at, n)),
        2 => n().prop_map(Edit::Writes),
        2 => n().prop_map(Edit::TakesOut),
        3 => (n(), 1..30usize).prop_map(|(at, n)| Edit::Merges(at, n)),
        2 => Just(Edit::Renames),
        1 => Just(Edit::Deletes),
        1 => Just(Edit::Leaves),
        2 => n().prop_map(Edit::MergesOut),
        1 => Just(Edit::Drops),
    ];
    let push = (
        prop::collection::vec((n(), edit), 0..5),
        prop_oneof![2 => Just(0usize), 1 => 1..3usize],
        prop::option::of(any::<u64>()),
    );
    let event = prop_oneof![
        4 => push.prop_map(|(edits, new, order)| Event::Pushes(edits, new, order)),
        2 => n().prop_map(Event::Says),
        1 => n().prop_map(Event::Answers),
        1 => n().prop_map(Event::Resolves),
    ];
    let round = (acts, prop::collection::vec((event, any::<bool>()), 1..4));
    prop::collection::vec(round, 1..5).prop_map(|rounds| {
        let steps = rounds.into_iter().flat_map(|((threads, acts), events)| {
            let acts = [Act::ToThreads(threads)].into_iter().chain(acts).map(Step::Does);
            acts.chain(events.into_iter().map(|(event, reads)| Step::Comes(event, reads))).collect::<Vec<_>>()
        });
        steps.collect()
    })
}

struct File {
    id: usize,
    path: String,
    /// Its name in the base, where it is there.
    was: Option<String>,
    /// Those it had before.
    names: Vec<String>,
    lines: Vec<Line>,
    /// The base dropped it.
    gone: bool,
}

impl File {
    fn there(&self) -> bool {
        !self.gone && !self.deleted()
    }

    fn deleted(&self) -> bool {
        self.was.is_some() && !self.lines.iter().any(|l| l.head)
    }

    fn changed(&self) -> bool {
        !self.gone && (self.was.as_ref() != Some(&self.path) || self.lines.iter().any(|l| l.base != l.head))
    }

    fn diff(&self) -> String {
        let to = &self.path;
        let from = self.was.as_ref().unwrap_or(to);
        let head = match &self.was {
            None => format!("new file mode 100644\n--- /dev/null\n+++ b/{to}\n"),
            Some(_) if self.deleted() => format!("deleted file mode 100644\n--- a/{from}\n+++ /dev/null\n"),
            Some(_) if from != to => {
                format!(
                    "similarity index 90%\nrename from {from}\nrename to {to}\n--- a/{from}\n+++ b/{to}\n"
                )
            }
            Some(_) => format!("--- a/{from}\n+++ b/{to}\n"),
        };
        format!("diff --git a/{from} b/{to}\n{head}{}", written(&hunks(&self.lines)))
    }

    fn head(&self) -> String {
        self.lines.iter().filter(|l| l.head).map(|l| format!("{}\n", l.text)).collect()
    }
}

#[derive(Clone)]
struct Says {
    comment: Comment,
    root: u64,
    /// Its file and line.
    on: (usize, usize),
}

/// Who a row is, whatever row it is.
#[derive(Debug, Clone, PartialEq)]
enum Is {
    File(usize),
    /// With its words.
    Line(usize, String),
    /// A row of a comment, by which it is and what it says.
    Says(u64, usize, String),
    Folded(u64),
    /// The last row of a comment, with its buttons.
    Foot(u64),
    Room(usize),
}

/// The file in front or the one closed last, and the line at the top of the screen: half of what comes is near it.
type Near = Option<(usize, usize)>;

impl Is {
    fn line(&self) -> Option<usize> {
        if let Is::Line(id, _) = self { Some(*id) } else { None }
    }
}

#[derive(Default)]
struct World {
    /// In the order the diff has them.
    files: Vec<File>,
    says: Vec<Says>,
    ids: usize,
    base: usize,
}

impl World {
    fn new() -> Self {
        let mut world = World::default();
        for n in 0..22 {
            let long = n % 4 == 0 || n > 16;
            let mut file = world.file(if long { 90 } else { 6 }, n);
            // The change adds some.
            let adds = [1, 5, 8, 13].contains(&n);
            file.was = (!adds).then(|| file.path.clone());
            for (at, line) in file.lines.iter_mut().enumerate() {
                (line.base, line.head) = match (long, at) {
                    _ if adds => (false, true),
                    _ if n >= 16 => (true, true),
                    (true, 12..20 | 70) | (false, 3) => (false, true),
                    (true, 40) => (true, false),
                    _ => (true, true),
                };
            }
            world.files.push(file);
        }
        for (file, line) in [(0, 14), (0, 41), (0, 70), (4, 15), (4, 16), (4, 70), (8, 12), (8, 71), (12, 13)]
        {
            let on = (world.files[file].id, world.files[file].lines[line].id);
            world.says(on, None);
        }
        world.says(world.says[3].on, Some(4));
        world.says.iter_mut().filter(|s| [2, 4, 7].contains(&s.root)).for_each(|s| s.comment.resolved = true);
        world
    }

    fn id(&mut self) -> usize {
        self.ids += 1;
        self.ids
    }

    /// One of four lines is a bracket, as any other.
    fn line(&mut self) -> Line {
        let id = self.id();
        let text = if id.is_multiple_of(4) { "}".into() } else { format!("let line_{id} = {id};") };
        Line { id, text, base: false, head: true }
    }

    /// Added by the pull request.
    fn file(&mut self, lines: usize, n: usize) -> File {
        let id = self.id();
        let path = format!("{}/f{id}.rs", DIRS[n % DIRS.len()]);
        let lines = (0..lines).map(|_| self.line()).collect();
        File { id, path, was: None, names: Vec::new(), lines, gone: false }
    }

    fn says(&mut self, on: (usize, usize), root: Option<u64>) {
        let id = self.says.len() as u64 + 1;
        let said =
            format!("What is said in {id}, in words that go on past the end of a row of the code here.");
        self.says.push(Says { comment: comment(id, &said, root, None), root: root.unwrap_or(id), on });
    }

    /// A file, by any number.
    fn some_file(&self, n: usize, near: Near) -> usize {
        let front = near.filter(|_| n.is_multiple_of(2));
        front
            .and_then(|(id, _)| self.files.iter().position(|f| f.id == id))
            .unwrap_or(n / 2 % self.files.len())
    }

    /// A line in the head of a file, by any number.
    fn head_line(&self, file: usize, at: usize, near: Near) -> Option<usize> {
        let lines = &self.files[file].lines;
        let top =
            near.filter(|_| at.is_multiple_of(2)).and_then(|(_, id)| lines.iter().position(|l| l.id == id));
        if let Some(top) = top {
            let from = (top + at / 2 % 30).saturating_sub(6);
            return (from..lines.len()).find(|n| lines[*n].head);
        }
        let live: Vec<usize> =
            (0..self.files[file].lines.len()).filter(|n| self.files[file].lines[*n].head).collect();
        (!live.is_empty()).then(|| live[at % live.len()])
    }

    fn edit(&mut self, file: usize, edit: &Edit, near: Near) {
        let line = |at: usize| self.head_line(file, at, near);
        let touched = self.files[file].changed();
        match edit {
            _ if self.files[file].gone => {}
            Edit::MergesOut(_) | Edit::Drops if touched => {}
            Edit::MergesOut(at) => {
                let last = self.files[file].lines.iter().filter(|l| l.head).count() < 2;
                if let Some(at) = line(*at).filter(|_| !last) {
                    self.base += 1;
                    (self.files[file].lines[at].base, self.files[file].lines[at].head) = (false, false);
                }
            }
            Edit::Drops => {
                self.base += 1;
                self.files[file].gone = true;
                self.files[file].lines.iter_mut().for_each(|l| (l.base, l.head) = (false, false));
            }
            Edit::Adds(at, n) | Edit::Merges(at, n) => {
                let merges = matches!(edit, Edit::Merges(..));
                let Some(at) = line(*at).filter(|_| !merges || self.files[file].was.is_some()) else {
                    return;
                };
                self.base += usize::from(merges);
                let new: Vec<Line> = (0..*n).map(|_| Line { base: merges, ..self.line() }).collect();
                self.files[file].lines.splice(at..at, new);
            }
            Edit::Writes(at) => {
                let Some(at) = line(*at) else { return };
                let new = self.line();
                self.files[file].lines[at].head = false;
                self.files[file].lines.insert(at + 1, new);
            }
            Edit::TakesOut(at) => {
                // One with no lines is a deleted one.
                let last = self.files[file].lines.iter().filter(|l| l.head).count() < 2;
                if let Some(at) = line(*at).filter(|_| !last) {
                    self.files[file].lines[at].head = false;
                }
            }
            // One the pull request had added is nowhere then.
            Edit::Deletes | Edit::Leaves if self.files[file].was.is_none() => {
                self.files[file].gone = true;
                self.files[file].lines.iter_mut().for_each(|l| l.head = false);
            }
            Edit::Renames if self.files[file].deleted() => {}
            Edit::Renames => {
                let n = self.id();
                let to = format!("{}/r{n}.rs", DIRS[n % DIRS.len()]);
                let was = std::mem::replace(&mut self.files[file].path, to);
                self.files[file].names.push(was);
            }
            Edit::Deletes | Edit::Leaves => {
                let file = &mut self.files[file];
                let was = std::mem::replace(&mut file.path, file.was.clone().unwrap());
                file.names.push(was);
                file.lines.iter_mut().for_each(|l| l.head = matches!(edit, Edit::Leaves) && l.base);
            }
        }
    }

    fn comes(&mut self, event: &Event, near: Near) {
        match event {
            Event::Pushes(edits, new, order) => {
                let mut touched: BTreeMap<usize, bool> = BTreeMap::new();
                for (file, edit) in edits {
                    let at = self.some_file(*file, near);
                    let (id, renames) = (self.files[at].id, matches!(edit, Edit::Renames));
                    // An added file is known by what is in it alone.
                    let known = self.files[at].was.is_some();
                    if known || touched.get(&id).is_none_or(|renamed| *renamed == renames) {
                        self.edit(at, edit, near);
                        touched.insert(id, renames);
                    }
                }
                for n in 0..*new {
                    let file = self.file(20, n + self.ids);
                    self.files.insert(self.ids % self.files.len(), file);
                }
                if let Some(by) = order {
                    // Any order: that of a number made of the file's and `by`.
                    self.files.sort_by_key(|f| (f.id as u64 ^ by).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                }
            }
            Event::Says(at) => {
                let file = self.some_file(*at, near);
                let shown = |file: &usize| -> Vec<usize> {
                    hunks(&self.files[*file].lines).iter().flatten().map(|(l, _)| l.id).collect()
                };
                let files = [file].into_iter().chain(0..self.files.len());
                let (file, shown) = files.map(|f| (f, shown(&f))).find(|(_, s)| !s.is_empty()).unwrap();
                let top = near.and_then(|(_, id)| shown.iter().position(|l| *l == id));
                let on = top.map_or(at % shown.len(), |top| (top + at / 4 % 16).min(shown.len() - 1));
                self.says((self.files[file].id, shown[on]), None);
            }
            Event::Answers(at) => {
                let to = self.says[at % self.says.len()].clone();
                self.says(to.on, Some(to.root));
            }
            Event::Resolves(at) => {
                let root = self.says[at % self.says.len()].root;
                self.says.iter_mut().filter(|s| s.root == root).for_each(|s| s.comment.resolved ^= true);
            }
        }
    }

    fn of(&self, id: usize) -> Option<&File> {
        self.files.iter().find(|f| f.id == id)
    }

    fn anchor(&self, (file, line): (usize, usize)) -> Option<InlineAnchor> {
        let file = self.of(file).filter(|f| f.changed())?;
        let (old, new) = numbers(&file.lines)[file.lines.iter().position(|l| l.id == line)?];
        old.or(new)?;
        Some(InlineAnchor::line(file.path.clone(), new, if new.is_none() { old } else { None }))
    }

    fn comments(&self) -> Vec<Comment> {
        let there = |s: &Says| Some(Comment { inline: Some(self.anchor(s.on)?), ..s.comment.clone() });
        self.says.iter().filter_map(there).collect()
    }

    fn file_at(&self, path: &str) -> &File {
        let had = |f: &&File| f.names.iter().any(|name| name == path);
        let is = self.files.iter().find(|f| f.path == path).or_else(|| self.files.iter().find(had));
        is.unwrap_or_else(|| panic!("{path} is there"))
    }

    /// All of it, as the head has it.
    fn repo(&self) -> BTreeSet<String> {
        self.files.iter().filter(|f| f.there()).map(|f| f.path.clone()).collect()
    }

    /// The commit with all of it, the same one where nothing changed.
    fn commit(&self, dir: &std::path::Path) -> String {
        let files = self.files.iter().filter(|f| f.there()).map(|f| (f.path.clone(), f.head()));
        commits(dir, &[("refs/heads/feat", "", files.collect())]).remove(0)
    }

    fn change(&self, dir: &std::path::Path, fake: &FakeForge, id: u64) -> Change {
        let diff: String = self.files.iter().filter(|f| f.changed()).map(File::diff).collect();
        let mut c = pr_change_of(&diff, self.comments());
        c.pr = Some(fake.get_pr(id).unwrap());
        let source = c.source.as_mut().unwrap();
        let (rev, base) = (self.commit(dir), format!("base {}", self.base));
        source.read_at = Some(format!("{rev} main {}", base.replace(' ', "-")).into());
        (source.rev, source.base) = (Some(rev), Some(base));
        c
    }

    /// Who each row is.
    fn rows(&self, c: &Change) -> Vec<Option<Is>> {
        let numbers: Vec<(&File, Vec<Numbers>)> = c
            .file_list
            .iter()
            .map(|f| self.file_at(&f.path))
            .map(|file| (file, numbers(&file.lines)))
            .collect();
        let (mut says, mut nth) = (0, 0);
        let mut row = |(row, what): (usize, &DiffRow)| {
            let (file, numbers) = &numbers[c.row_file[row]?];
            Some(match what {
                DiffRow::File { .. } => Is::File(file.id),
                DiffRow::Line { old_no, new_no, text, .. } => {
                    let is = |no: &Numbers| match new_no {
                        Some(_) => no.1 == *new_no,
                        None => no.0 == *old_no,
                    };
                    let line = &file.lines[numbers.iter().position(is).expect("the line is there")];
                    assert_eq!(line.text, text.whole().as_ref(), "the page is as described");
                    Is::Line(line.id, line.text.clone())
                }
                DiffRow::Comment { id, .. } => {
                    (says, nth) = (*id, 0);
                    Is::Says(says, 0, String::new())
                }
                DiffRow::CommentLine { .. } => {
                    nth += 1;
                    Is::Says(says, nth, row_text(what).unwrap().to_string())
                }
                DiffRow::CommentFoot { .. } => Is::Foot(says),
                DiffRow::Resolved { ids, .. } => Is::Folded(ids[0]),
                DiffRow::Room { n, .. } => Is::Room(*n),
                _ => return None,
            })
        };
        c.rows.iter().enumerate().map(&mut row).collect()
    }
}

/// All a person has set on the page, by who it is on.
#[derive(Debug, Clone)]
struct Stood {
    tabs: Vec<usize>,
    front: Option<usize>,
    /// The tabs by when they were last in front.
    recent: Vec<usize>,
    /// Of each tab, and how far that in front goes down.
    screens: BTreeMap<usize, Screen<Is>>,
    end: f32,
    /// The lines there were, on either side.
    lived: BTreeSet<usize>,
    /// Of each file, its lines as they are shown.
    shown: BTreeMap<usize, Vec<usize>>,
    folders: BTreeSet<String>,
    folded: BTreeSet<String>,
    cursor: Option<Node>,
    /// The rows of the list of files, how far it is down, and how far it goes.
    list: (Vec<Node>, f32, f32),
    struck: BTreeSet<usize>,
    picked: Option<[usize; 2]>,
    selected: Option<[(usize, usize); 2]>,
    /// The comments in the code.
    said: BTreeSet<u64>,
    unfolded: BTreeSet<u64>,
    /// The comments with a row of their own in the code.
    drawn_in_code: BTreeSet<u64>,
    /// The first comment of the box that is lit, and whether all of that is, and nothing else.
    lit: Option<(u64, bool)>,
    writes: Option<(String, Option<usize>)>,
    /// The words kept, by the box they are of.
    kept: BTreeMap<u64, String>,
    /// The path of each file there is.
    paths: BTreeMap<usize, String>,
    /// Those from outside the change, and what is said in place of one's text.
    outside: BTreeMap<usize, Option<String>>,
    /// Whether the whole repository is listed, all of it once it was, and the files in the list there is.
    browses: bool,
    repo: Option<BTreeSet<String>>,
    listed: BTreeSet<String>,
    /// The folders of the list that is not shown, those folded, and the row the keys stand on there.
    other: Option<(BTreeSet<String>, BTreeSet<String>, Option<Node>)>,
    /// The files of the closed tabs, and where those stood.
    closed: Vec<(usize, usize)>,
    /// Where they are in the window, and where that scrolls: its top, how far it is down, and how far it goes.
    drawn: Vec<(u64, Range<f32>)>,
    page: (f32, f32, f32),
    /// The threads, in order.
    threads: Vec<u64>,
    said_selected: Option<Vec<(u64, u64, usize)>>,
}

/// A tab that was closed.
#[derive(Debug, Clone, Copy)]
struct Left {
    /// The first line on the screen, of those the head has.
    line: Option<usize>,
    /// The page was read again without its file.
    away: bool,
}

/// A row of the list of files.
#[derive(Debug, Clone, PartialEq)]
enum Node {
    Folder(String),
    File(usize),
}

struct Kept<'a> {
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
    fake: Arc<FakeForge>,
    key: DetailKey,
    id: u64,
    world: World,
    /// The file and the line each comment not yet sent is written on.
    writes: BTreeMap<u64, (usize, usize)>,
    /// The closed tabs, in the order of `Stood::closed`.
    left: Vec<Left>,
    dir: tempfile::TempDir,
}

impl Kept<'_> {
    fn does<R>(&mut self, f: impl FnOnce(&mut Main, &mut gpui::Window, &mut gpui::Context<Main>) -> R) -> R {
        super::keyboard::tests::does(&self.main, self.cx, f)
    }

    fn stood(&mut self) -> Stood {
        let world = std::mem::take(&mut self.world);
        let stood = self.does(|m, _, cx| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("it is read") };
            let view = &m.reading.detail_view;
            let (ide, section) = (&view.ide, view.ide.section().unwrap());
            let pane = ide.pane().unwrap();
            let rows = world.rows(c);
            let file = |ix: &usize| world.file_at(&c.file_list[*ix].path).id;
            // None there ever was, where the row shows no line.
            let line = |row: usize| match rows.get(row) {
                Some(Some(Is::Line(id, _))) => *id,
                _ => 0,
            };
            let code = ide.code[0].0.borrow().base_handle.clone();
            let seen = f32::from(code.bounds().size.height);
            // A tab that was left before it was scrolled has no place, and begins at the top.
            let screen = |ix: &usize| {
                let down = match pane.active == Some(*ix) {
                    true => code.offset().y,
                    false => pane.kept.get(ix)?.0.y,
                };
                let rows = section.files[*ix].rows.iter().map(|r| rows[*r].clone()).collect();
                Some((file(ix), Screen { down: -f32::from(down), seen, rows }))
            };
            let of_tree = |tree: &[page::FileRow], row: usize| match tree[row].leaf {
                false => Node::Folder(tree[row].path.to_string()),
                true => Node::File(world.file_at(&tree[row].path).id),
            };
            let node = |row: usize| of_tree(&section.tree, row);
            let folders = |tree: &[page::FileRow], only: Option<&HashSet<usize>>| -> BTreeSet<String> {
                let there = tree.iter().enumerate();
                let there = there.filter(|(ix, n)| !n.leaf && only.is_none_or(|only| only.contains(ix)));
                there.map(|(_, n)| n.path.to_string()).collect()
            };
            let hidden = page::other_tree(c, &section.files);
            let other = ide.other_tree.as_ref().map(|(folded, cursor)| {
                let cursor = cursor.map(|row| of_tree(&hidden, row));
                (folders(&hidden, None), folders(&hidden, Some(folded)), cursor)
            });
            let outside = (c.diff_files()..c.file_list.len()).map(|ix| {
                let note = section.files[ix].note.as_ref().map(|n| n.to_string());
                (file(&ix), note)
            });
            let list = &ide.files[0];
            // One that is not drawn is only stopped at its end once it is.
            let drawn = m.reading.pane == Pane::Files;
            let goes = |of: &gpui::ScrollHandle| if drawn { f32::from(of.max_offset().y) } else { f32::MAX };
            let mut shown = BTreeMap::new();
            for (row, is) in rows.iter().enumerate() {
                if let (Some(Is::Line(id, _)), Some(ix)) = (is, c.row_file[row]) {
                    shown.entry(file(&ix)).or_insert_with(Vec::new).push(*id);
                }
            }
            let by_no = |path: &str, no: u32| {
                let file = world.file_at(path);
                let at =
                    numbers(&file.lines).iter().position(|n| n.1 == Some(no)).expect("a line of the head");
                (file.lines[at].id, file.lines[at].text.clone())
            };
            let struck = view.struck.iter().map(|s| {
                let (id, text) = by_no(&s.path, s.no);
                assert_eq!(text, s.text.as_ref(), "a struck line is the one it says");
                id
            });
            let sel = m.code.selection;
            let in_code = sel.filter(|s| select::is_code(s.column)).map(|s| {
                let (a, b) = s.ends();
                [(line(a.at.line), a.byte), (line(b.at.line), b.byte)]
            });
            let threads = m.reading.threads(c);
            let in_threads = sel.filter(|s| s.column == column::PAGE).map(|s| {
                let (a, b) = s.ends();
                [a, b]
                    .map(|end| {
                        let (nth, n) = part::of_thread(end.at.item);
                        (threads[nth].id, threads[nth].comments[n].id, end.at.line)
                    })
                    .to_vec()
            });
            let writes = m.composer.as_ref().map(|open| {
                let over = c.room().into_iter().flat_map(|room| rows[..room].iter().rev().flatten());
                let on = { over }.find_map(Is::line);
                (open.input.read(cx).text(cx), on)
            });
            let closed = m.history.closed.iter().filter_map(|closed| match closed {
                Closed::File { file, .. } => Some((world.file_at(&file.path).id, file.tab.at)),
                _ => None,
            });
            let overview = &view.overview;
            let drawn_at = |all: Vec<(u64, gpui::Bounds<gpui::Pixels>)>| {
                all.into_iter().map(|(id, at)| (id, f32::from(at.top())..f32::from(at.bottom()))).collect()
            };
            let lit = view.lit.iter().filter_map(|r| Some((c.comment_at(*r)?, *r))).min_by_key(|(_, r)| *r);
            let unfolded = &c.source.as_ref().unwrap().unfolded;
            let drafts = &c.source.as_ref().unwrap().drafts;
            let lines = world.files.iter().flat_map(|f| &f.lines);
            Stood {
                lived: lines.filter(|l| l.base || l.head).map(|l| l.id).collect(),
                tabs: pane.open.iter().map(file).collect(),
                front: pane.active.as_ref().map(file),
                recent: pane.history().iter().map(file).collect(),
                screens: pane.open.iter().filter_map(screen).collect(),
                end: goes(&code),
                folders: folders(&section.tree, None),
                folded: folders(&section.tree, Some(&pane.folded)),
                other,
                outside: outside.collect(),
                browses: c.browse.on,
                repo: c.browse.repo.as_ref().map(|all| all.iter().map(|p| p.to_string()).collect()),
                listed: section.tree.iter().filter(|n| n.leaf).map(|n| n.path.to_string()).collect(),
                paths: world.files.iter().map(|f| (f.id, f.path.clone())).collect(),
                kept: drafts.iter().map(|d| (d.id, d.body.clone())).collect(),
                cursor: pane.cursor.map(node),
                list: (
                    page::shown_rows(&section.tree, pane).into_iter().map(node).collect(),
                    -f32::from(list.offset().y),
                    goes(list),
                ),
                struck: struck.collect(),
                picked: m.code.lines.map(|(a, b)| [line(a), line(b)]),
                selected: in_code,
                said: c.source.as_ref().unwrap().comments.iter().map(|c| c.id).collect(),
                unfolded: unfolded.iter().copied().collect(),
                drawn_in_code: (0..c.rows.len()).filter_map(|r| c.comment_at(r)).collect(),
                lit: lit.map(|(id, row)| {
                    (
                        id,
                        view.lit.iter().copied().collect::<BTreeSet<_>>()
                            == c.box_rows(row).into_iter().collect(),
                    )
                }),
                writes,
                closed: closed.collect(),
                drawn: match m.reading.pane {
                    Pane::Overview => drawn_at(m.reading.nav.drawn(PAGE, overview)),
                    _ => Vec::new(),
                },
                page: (
                    f32::from(overview.bounds().top()),
                    -f32::from(overview.offset().y),
                    f32::from(overview.max_offset().y),
                ),
                threads: threads.iter().map(|t| t.id).collect(),
                said_selected: in_threads,
                shown,
            }
        });
        self.world = world;
        stood
    }

    fn reads(&mut self) {
        let mut change = self.world.change(self.dir.path(), &self.fake, self.id);
        let (key, id, writes, world) = (self.key.clone(), self.id, &self.writes, &self.world);
        self.main.update_in(self.cx, |m, _, cx| {
            let Some(Load::Ready(was)) = m.reading.detail() else { panic!("it is read") };
            let session = m.session_of(&key).unwrap();
            for _ in 0..2 {
                let asks = was.asks(&change, &m.reading.detail_view.tabs_open());
                let source = change.source.as_mut().unwrap();
                let mut beside = std::mem::take(&mut source.beside);
                beside.read(&session, &session.review_git().unwrap(), source, None, asks);
                source.beside = beside;
            }
            let source = change.source.as_mut().unwrap();
            let mut beside = std::mem::take(&mut source.beside);
            let head = source.read_at.clone();
            // Where the lines written on are, as git would say.
            let placed = |id: u64| {
                let anchor = world.anchor(*writes.get(&id)?);
                let nowhere =
                    || InlineAnchor::line(world.of(writes[&id].0).unwrap().path.clone(), None, None);
                Some(Place::Lines { anchor: anchor.unwrap_or_else(nowhere), head: head.clone() })
            };
            if let Some(open) = &m.composer
                && let Some((was, now)) = open.kind.on().zip(placed(open.draft))
            {
                beside.places.push((was, now));
            }
            source.beside = beside;
            let kept = session.drafts().unwrap();
            let move_all = |all: &mut Drafts| {
                all.drafts.iter_mut().for_each(|d| d.on = placed(d.id).unwrap_or_else(|| d.on.clone()));
            };
            source.drafts = kept.edit(&Scope::PullRequest(id), move_all).unwrap().drafts;
            m.reading.rereading = Some(key.clone());
            m.deliver(&key, Ok(change), cx);
            crate::frames::notify(cx);
        });
        self.cx.run_until_parked();
    }
}

/// Each file of the change, and the lines its diff shows, hunk by hunk.
type Diffs = BTreeMap<usize, Vec<BTreeSet<usize>>>;

impl World {
    fn diffs(&self) -> Diffs {
        let ids = |f: &File| hunks(&f.lines).iter().map(|h| h.iter().map(|(l, _)| l.id).collect()).collect();
        self.files.iter().filter(|f| f.changed()).map(|f| (f.id, ids(f))).collect()
    }
}

/// The threads are scrolled to the one they were scrolled to.
fn threads_stay(was: &Stood, now: &Stood, said: &str) {
    let (top, down, _) = was.page;
    let past = was.drawn.first().is_some_and(|(_, first)| first.start < top && down > 0.);
    let on = was.drawn.iter().filter(|(_, at)| past && at.end > top);
    let stays = |(id, was): &(u64, Range<f32>)| {
        now.drawn.iter().find(|(now, _)| now == id).map(|(_, now)| (*id, was.start, now.start))
    };
    if let Some((id, was, is)) = { on }.find_map(stays) {
        let ends = now.page.1 <= 0. || now.page.1 >= now.page.2;
        assert!(ends || (was - is).abs() < 1., "{said}: thread {id} was at {was} and is at {is}");
    }
}

/// The folders of a tree, those folded, and the row the keys stand on.
type Tree<'a> = (&'a BTreeSet<String>, &'a BTreeSet<String>, &'a Option<Node>);

fn tree_stays(was: Tree, now: Tree, there: &impl Fn(&usize) -> bool, said: &str) {
    let folded = |of: Tree| -> Vec<String> {
        was.0.intersection(now.0).filter(|folder| of.1.contains(*folder)).cloned().collect()
    };
    assert_eq!(folded(now), folded(was), "{said}: the folders folded");
    let node_there = |node: &&Node| match node {
        Node::Folder(path) => now.0.contains(path),
        Node::File(file) => there(file),
    };
    if let Some(cursor) = was.2.as_ref().filter(node_there) {
        assert_eq!(now.2.as_ref(), Some(cursor), "{said}: the row the keys stand on");
    }
}

/// `now` holds all of `was` that is still there. `read`: the page was read again.
fn keeps(was: &Stood, diffs: &Diffs, read: bool, now: &Stood, world: &World, said: &str) {
    let changed = |file: &usize| world.of(*file).is_some_and(File::changed);
    let there = |file: &usize| changed(file) || was.outside.contains_key(file);
    assert_eq!(now.tabs, was.tabs, "{said}: the tabs and their order");
    assert_eq!(now.recent, was.recent, "{said}: the one in front, and those in front before it");
    assert_eq!(now.front, now.recent.first().copied(), "{said}: the tab in front");
    assert_eq!(now.closed, was.closed, "{said}: the closed tabs to bring back");

    let bracket = |is: &Is| matches!(is, Is::Line(_, text) if text == "}");
    for (file, screen) in was.screens.iter() {
        let front = now.front == Some(*file);
        let written = |is: &Is| front && was.writes.is_some() && matches!(is, Is::Room(_));
        let end = if front { now.end } else { f32::MAX };
        if let Some((down, on)) = screen.stays(&now.screens[file], written)
            // One over it may be taken for another that is still there.
            && (written(&on) || !screen.on().take_while(|(_, is)| **is != on).any(|(_, is)| bracket(is)))
            && !bracket(&on)
        {
            assert_eq!(now.screens[file].down, down.min(end), "{said}: {on:?} is where it was in {file}");
        }
    }

    // A comment that is laid on the page there is reads none again.
    let closed = was.outside.keys().filter(|_| !read);
    let outside: BTreeSet<usize> = was.tabs.iter().chain(closed).copied().filter(|f| !changed(f)).collect();
    let is = now.outside.keys().copied().collect::<BTreeSet<_>>();
    assert_eq!(is, outside, "{said}: those from outside are read again, each that has a tab");
    for (file, says) in &now.outside {
        let file = world.of(*file).unwrap();
        let text: Vec<usize> = file.lines.iter().filter(|l| l.head).map(|l| l.id).collect();
        let shown = now.shown.get(&file.id).cloned().unwrap_or_default();
        assert_eq!(shown, text, "{said}: {} is as the diff beside it", file.path);
        let gone = file.gone.then_some(crate::change::GONE);
        assert_eq!(says.as_deref(), gone, "{said}: what is said of {}", file.path);
    }
    assert_eq!(now.browses, was.browses, "{said}: which of the lists is shown");
    assert_eq!(now.repo, was.repo.is_some().then(|| world.repo()), "{said}: the whole repository");
    let own = world.files.iter().filter(|f| f.changed()).map(|f| f.path.clone());
    let all = if now.browses { world.repo() } else { BTreeSet::new() };
    assert_eq!(now.listed, own.chain(all).collect(), "{said}: the files listed");

    let shows = world.diffs();
    for (file, shown) in was.shown.iter().filter(|(file, _)| changed(file)) {
        if was.outside.contains_key(file) {
            let diff: Vec<usize> = shows[file].iter().flatten().copied().collect();
            let seen: BTreeSet<usize> = now.shown.get(file).into_iter().flatten().copied().collect();
            assert_eq!(seen, diff.into_iter().collect(), "{said}: {file} is of the change now");
            continue;
        }
        let lines = &world.of(*file).unwrap().lines;
        let at = |id: &usize| lines.iter().position(|l| l.id == *id).unwrap();
        let hunks: Vec<BTreeSet<usize>> = shows[file].iter().map(|h| h.iter().map(at).collect()).collect();
        let seen: BTreeSet<usize> = now.shown.get(file).into_iter().flatten().map(at).collect();
        let had: BTreeSet<usize> = shown.iter().map(at).collect();
        let diff: BTreeSet<usize> = diffs[file].iter().flatten().map(at).collect();
        // The runs of lines shown: with none between two that there was then.
        let mut runs: Vec<BTreeSet<usize>> = Vec::new();
        let was_there = |n: usize| was.lived.contains(&lines[n].id);
        for n in &had {
            let near = |run: &&mut BTreeSet<usize>| !(run.last().unwrap() + 1..*n).any(was_there);
            match runs.last_mut().filter(near) {
                Some(run) => drop(run.insert(*n)),
                None => runs.push([*n].into()),
            }
        }
        let live = |n: &usize| lines[*n].base || lines[*n].head;
        let near = |run: &BTreeSet<usize>| {
            let (first, last) = (*run.first().unwrap(), *run.last().unwrap());
            let before = (0..first).rev().find(live).unwrap_or(first);
            before..=(last + 1..lines.len()).find(live).unwrap_or(last)
        };
        // A bracket beside lines that came with one of their own may be that one.
        let bracket = |n: usize| lines[n].text == "}";
        let unsure = |n: &usize| {
            let came = |by: &usize| live(by) && !was_there(*by);
            let over = (0..*n).rev().filter(live).take_while(came);
            let under = (*n + 1..lines.len()).filter(live).take_while(came);
            bracket(*n) && over.chain(under).any(bracket)
        };
        for run in &runs {
            // By a line of the base: others may have come between one that is added and those shown under it.
            let stands = hunks.iter().any(|h| h.intersection(run).any(|n| lines[*n].base));
            for n in
                run.difference(&diff).filter(|n| stands && lines[**n].base && lines[**n].head && !unsure(n))
            {
                assert!(seen.contains(n), "{said}: line {:?} of {file} is still shown", lines[*n]);
            }
        }
        for n in seen.iter().filter(|n| !hunks.iter().any(|h| h.contains(n))) {
            let shown = runs.iter().any(|run| near(run).contains(n));
            assert!(shown, "{said}: nobody asked for line {:?} of {file}", lines[*n]);
        }
    }

    // One that the page knew by its path alone is another once it is renamed.
    let known = |file: &usize| {
        let read = diffs.contains_key(file) || was.outside.contains_key(file);
        read || was.paths[file] == now.paths[file]
    };
    // One that is gone keeps its tab, and is in no list.
    let listed = |file: &usize| there(file) && known(file) && !world.of(*file).unwrap().gone;
    tree_stays(
        (&was.folders, &was.folded, &was.cursor),
        (&now.folders, &now.folded, &now.cursor),
        &listed,
        said,
    );
    if let (Some(was), Some(other)) = (&was.other, &now.other) {
        let said = format!("{said}: the list not shown");
        tree_stays((&was.0, &was.1, &was.2), (&other.0, &other.1, &other.2), &listed, &said);
    }
    let (rows, down, _) = &was.list;
    let top = |at: usize| page::tree_row_stands(at).start;
    let first =
        rows.iter().enumerate().filter(|(at, _)| *down > 0. && page::tree_row_stands(*at).end > *down);
    let known = |node: &Node| !matches!(node, Node::File(file) if !known(file));
    let there = |node: &Node| now.list.0.iter().position(|n| n == node).filter(|_| known(node));
    let stays = |(at, node): (usize, &Node)| Some((there(node)?, at));
    if let Some((to, at)) = { first }.find_map(stays) {
        let down = (down + top(to) - top(at)).max(0.).min(now.list.2);
        assert_eq!(now.list.1, down, "{said}: how far the list of files is scrolled");
    }

    let named = |id: &usize| world.line_of(*id).text != "}";
    let shown: BTreeSet<usize> = now.shown.values().flatten().copied().collect();
    let struck = |all: &BTreeSet<usize>| -> BTreeSet<usize> { all.iter().copied().filter(named).collect() };
    let stay = struck(&was.struck).into_iter().filter(|l| shown.contains(l) && world.line_of(*l).head);
    assert_eq!(struck(&now.struck), stay.collect(), "{said}: the lines struck");
    if let Some(ends) = was.picked.filter(|ends| ends.iter().all(named)) {
        let stay = Some(ends).filter(|ends| ends.iter().all(|l| shown.contains(l)));
        assert_eq!(now.picked, stay, "{said}: the lines picked");
    }
    if let Some(ends) = was.selected.filter(|ends| ends.iter().all(|(l, _)| named(l))) {
        let stay = Some(ends).filter(|ends| ends.iter().all(|(l, _)| shown.contains(l)));
        assert_eq!(now.selected, stay, "{said}: what is selected in the code");
    }

    let unfolded: BTreeSet<u64> = was.unfolded.intersection(&now.said).copied().collect();
    assert!(now.unfolded.is_superset(&unfolded), "{said}: threads {unfolded:?} are open");
    if let Some((id, whole)) = was.lit
        && now.drawn_in_code.contains(&id)
    {
        assert_eq!(now.lit, Some((id, whole)), "{said}: the comment that is lit");
    }
    // One whose line is not shown folds into its draft, and is closed where it has no words.
    if let Some((words, Some(on))) = &was.writes {
        // Nobody can write on a file from outside.
        let own = now.shown.iter().filter(|(file, _)| changed(file)).any(|(_, lines)| lines.contains(on));
        let stays = own.then(|| (words.clone(), Some(*on)));
        assert_eq!(now.writes, stays, "{said}: what is being written, and where");
        let kept = now.kept.values().filter(|kept| !words.is_empty() && *kept == words).count();
        assert!(words.is_empty() || stays.is_some() || kept > 0, "{said}: the words are kept");
    }
    let lost: Vec<_> = was.kept.iter().filter(|(id, _)| !now.kept.contains_key(id)).collect();
    assert!(lost.is_empty(), "{said}: words that were kept are not: {lost:?}");

    threads_stay(was, now, said);
    if let Some(ends) = &was.said_selected {
        let at = |(thread, id, _): &(u64, u64, usize)| {
            now.threads.iter().position(|t| t == thread).filter(|_| now.said.contains(id))
        };
        let there = at(&ends[0]).zip(at(&ends[1])).is_some_and(|(a, b)| a <= b);
        let stay = there.then_some(ends);
        assert_eq!(now.said_selected.as_ref(), stay, "{said}: what is selected in a comment");
    }
}

impl World {
    fn line_of(&self, id: usize) -> &Line {
        self.files.iter().flat_map(|f| &f.lines).find(|l| l.id == id).unwrap()
    }
}

fn read<'a>(cx: &'a mut TestAppContext) -> Kept<'a> {
    let (main, cx, fake, id, dir) = page_up(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1440.), px(SEEN)));
    let key = DetailKey::Pr { repo: 0, id };
    let mut w =
        Kept { main, cx, fake, key, id, world: World::new(), writes: BTreeMap::new(), left: Vec::new(), dir };
    let change = w.world.change(w.dir.path(), &w.fake, id);
    let key = w.key.clone();
    w.does(|m, _, cx| {
        m.settings = None;
        m.tabs = vec![Tab::new(key.clone(), Pane::Files)];
        (m.active, m.reading.detail) = (Some(0), Some(Read::new()));
        m.deliver(&key, Ok(change), cx);
        m.reading.set_pane(Pane::Files);
        m.reading.open_files(cx);
    });
    w
}

impl Kept<'_> {
    fn acts(&mut self, act: &Act) {
        let world = std::mem::take(&mut self.world);
        let writes = self.does(|m, window, cx| {
            let on_code = m.reading.pane == Pane::Files;
            let of_threads = matches!(
                act,
                Act::ToThreads(_) | Act::ScrollsThreads(_) | Act::SelectsSaid(_) | Act::GoesTo(_)
            );
            if on_code == of_threads && !matches!(act, Act::ToThreads(_) | Act::Unfolds(_)) {
                return None;
            }
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("it is read") };
            let threads = m.reading.threads(c);
            let (c, view) = m.reading.front().unwrap();
            let is = world.rows(c);
            let section = view.ide.section().unwrap();
            let files = section.files.len();
            let pane = view.ide.pane().unwrap();
            let (open, front) = (pane.open.clone(), pane.active.unwrap());
            let rows = section.files[front].rows.clone();
            // Those of the new side: a line that is gone is no line of the file.
            let lines = |at: usize, n: usize| {
                let head = |r: &&usize| matches!(c.rows[**r], DiffRow::Line { new_no: Some(_), .. });
                let all: Vec<usize> = rows.iter().filter(head).copied().collect();
                let from = at.checked_rem(all.len())?;
                Some((all[from], all[(from + n).min(all.len() - 1)]))
            };
            match *act {
                Act::Opens(n) => view.open_file(0, n % files, c),
                Act::Passes(n) if n % 3 == 0 => view.jump(n % files),
                Act::Passes(n) => view.step_file(if n % 2 == 0 { 1 } else { -1 }, c),
                Act::Closes(n) if open.len() > 1 => {
                    let file = view.close_file(0, open[n % open.len()], c).unwrap();
                    m.remember_file(file);
                }
                Act::Closes(_) => {}
                Act::Reopens => m.reopen_tab(window, cx),
                Act::MovesTab(a, b) => {
                    view.move_tab(0, Move { from: a % open.len(), to: b % open.len() }, c);
                }
                Act::Scrolls(n) => {
                    let code = view.ide.code[0].0.borrow().base_handle.clone();
                    let y = (n % rows.len().max(1)) as f32 * crate::theme::DIFF_ROW_H + (n % 3) as f32 * 5.;
                    code.set_offset(point(px(0.), px(-y.min(f32::from(code.max_offset().y)))));
                }
                Act::ScrollsFiles(n) => {
                    let list = &view.ide.files[0];
                    list.set_offset(point(px(0.), px(-(n as f32).min(f32::from(list.max_offset().y)))));
                }
                Act::Folds(n) => {
                    let folders: Vec<usize> =
                        (0..section.tree.len()).filter(|r| !section.tree[*r].leaf).collect();
                    if !folders.is_empty() {
                        view.toggle_dir(0, folders[n % folders.len()], c);
                    }
                }
                Act::Expands(..) | Act::Writes(Some(_), _) if c.is_outside(front) => {}
                Act::Expands(n, above) => {
                    let head = world.file_at(&c.file_list[front].path).head();
                    let hunks = c.source.as_ref().unwrap().diff.files[front].hunks.len();
                    if hunks > 0 {
                        m.grow_hunk(front, n % hunks, above, &head);
                    }
                }
                Act::Strikes(at, n) => {
                    if let Some((a, b)) = lines(at, n) {
                        view.toggle_strike(c, a, b);
                    }
                }
                Act::Picks(at, n) => m.code.lines = lines(at, n),
                Act::Selects(at, n) => {
                    m.code.selection = lines(at, n).map(|(a, b)| {
                        let [from, to] = [(a, 0), (b, 1)].map(|(row, byte)| Spot { at: row.into(), byte });
                        Selection::all(column::code(front), from, to)
                    });
                }
                Act::Unfolds(n) => {
                    let shut: Vec<u64> = threads.iter().filter(|t| t.resolved).map(|t| t.id).collect();
                    if !shut.is_empty() {
                        m.lay_front(|c| c.unfold(shut[n % shut.len()], true));
                    }
                }
                Act::Lights(n) => {
                    let heads: Vec<usize> =
                        rows.iter().copied().filter(|r| c.comment_at(*r).is_some()).collect();
                    if let Some(at) = n.checked_rem(heads.len()) {
                        m.reading.light_box(heads[at], cx);
                    }
                }
                Act::Writes(None, _) => m.close_composer(cx),
                Act::Writes(Some(at), words) => {
                    let (row, _) = lines(at, 0)?;
                    let on = is[row].clone();
                    let file = world.file_at(&c.file_list[front].path).id;
                    m.open_composer(Some(row), window, cx);
                    let input = m.composer.as_ref()?.input.clone();
                    input.update(cx, |f, cx| f.set_text(if words { WORDS } else { "" }, cx));
                    let Some(Is::Line(line, _)) = on else { panic!("row {row} is a line") };
                    return Some((m.composer.as_ref()?.draft, (file, line)));
                }
                Act::Browses(on) => m.browse(on, cx),
                Act::OpensOutside(n) => {
                    let all: Vec<&File> = world.files.iter().filter(|f| f.there() && !f.changed()).collect();
                    let file = all[n.checked_rem(all.len())?];
                    let lines = file.lines.iter().filter(|l| l.head).count();
                    m.open_path(file.path.clone(), (n % 3 > 0).then_some((n % lines) as u32 + 1), cx);
                }
                Act::ToThreads(to) => m.reading.fill_pane(!to),
                Act::ScrollsThreads(n) => {
                    let page = &view.overview;
                    let to = (n * 3) as f32;
                    page.set_offset(point(px(0.), px(-to.min(f32::from(page.max_offset().y)))));
                }
                Act::GoesTo(n) => {
                    let to = threads.get(n.checked_rem(threads.len())?)?.id;
                    m.open_thread(to, cx);
                }
                Act::SelectsSaid(n) => {
                    // In one comment, or on into the next thread.
                    let nth = n.checked_rem(threads.len())?;
                    let last = (nth + n % 2).min(threads.len() - 1);
                    let first = part::in_thread(nth, n % threads[nth].comments.len());
                    let to = if last == nth { first } else { part::in_thread(last, 0) };
                    let [from, to] = [(first, 1), (to, 5)].map(|(item, byte)| Spot {
                        at: select::Place { part: part::THREAD, item, line: part::SAYS },
                        byte,
                    });
                    m.code.selection = Some(Selection::all(column::PAGE, from, to));
                }
            }
            None
        });
        self.world = world;
        self.writes.extend(writes);
        // A box to write in has its size, and is brought into view, some frames after it opens.
        for _ in 0..if matches!(act, Act::Writes(..)) { 6 } else { 1 } {
            self.does(|_, _, _| {});
        }
    }

    fn comes(&mut self, event: &Event, reads: bool, was: &Stood) {
        let on =
            |file: usize| was.screens.get(&file)?.on().find_map(|(_, is)| is.line().map(|line| (file, line)));
        let closed = was.closed.last().zip(self.left.last());
        let closed = closed.map(|((file, _), left)| (*file, left.line.unwrap_or(0)));
        let of_closed = matches!(event, Event::Pushes(edits, ..) if edits.len() % 2 == 1);
        let near = closed.filter(|_| of_closed).or_else(|| was.front.and_then(on));
        self.world.comes(event, near);
        if reads || matches!(event, Event::Pushes(..)) {
            self.reads();
        } else {
            let (key, all) = (self.key.clone(), self.world.comments());
            self.does(|m, _, cx| m.lay_on(&key, cx, |c| c.lay_comments(|was| *was = all)));
        }
        self.does(|_, _, _| {});
    }
}

impl Stood {
    /// The first line on the screen of a file, of those the head has.
    fn top_line(&self, file: usize, world: &World) -> Option<usize> {
        let screen = self.screens.get(&file)?;
        let mut rows = screen.rows.iter().skip((screen.down / DIFF_ROW_H).round() as usize);
        rows.find_map(|row| row.as_ref().and_then(Is::line).filter(|line| world.line_of(*line).head))
    }
}

/// The tab closed last that is not open is in front where it stood, at the line it was left at.
fn reopened(w: &mut Kept, was: &Stood, said: &str) {
    let now = w.stood();
    let Some((n, (file, at))) = was.closed.iter().enumerate().rfind(|(_, s)| !was.tabs.contains(&s.0)) else {
        w.left.clear();
        return assert_eq!(now.tabs, was.tabs, "{said}: there is none to bring back");
    };
    let mut tabs = was.tabs.clone();
    tabs.insert((*at).min(tabs.len()), *file);
    assert_eq!((now.tabs, now.front), (tabs, Some(*file)), "{said}: its tab is where it was");
    assert_eq!(now.closed.len(), n, "{said}: those closed before it are still to come");
    let left = w.left.split_off(n)[0];
    // One that the page always had is where its rows went.
    let Some(line) = left.line.filter(|_| left.away).filter(|line| w.world.line_of(*line).text != "}") else {
        return;
    };
    let screen = &now.screens[file];
    let is = |row: &Option<Is>| row.as_ref().and_then(Is::line) == Some(line);
    if let Some(at) = screen.rows.iter().position(is).filter(|_| w.world.line_of(line).head) {
        assert_eq!(screen.down, (at as f32 * DIFF_ROW_H).min(now.end), "{said}: it is read to where it was");
    }
}

fn keeps_all(cx: &mut TestAppContext, steps: &[Step]) {
    let mut w = read(cx);
    // The threads as they were left for the code.
    let mut left = None;
    for (n, step) in steps.iter().enumerate() {
        let said = format!("{n}: {step:?} of {steps:?}");
        match step {
            Step::Does(act) => {
                let was = w.stood();
                w.acts(act);
                match act {
                    Act::Closes(_) => {
                        let closed = w.stood().closed;
                        for (file, _) in closed.iter().skip(was.closed.len()) {
                            w.left.push(Left { line: was.top_line(*file, &w.world), away: false });
                        }
                    }
                    Act::Reopens if was.drawn.is_empty() => reopened(&mut w, &was, &said),
                    Act::ToThreads(false) if !was.drawn.is_empty() => left = Some(was),
                    Act::ToThreads(true) if was.drawn.is_empty() => {
                        if let Some(left) = left.take() {
                            threads_stay(&left, &w.stood(), &said);
                        }
                    }
                    Act::GoesTo(n) if !was.threads.is_empty() => {
                        w.does(|_, _, _| {});
                        let (to, now) = (was.threads[n % was.threads.len()], w.stood());
                        let at = &now.drawn.iter().find(|(id, _)| *id == to).unwrap().1;
                        let seen = at.start >= now.page.0 - 1. && at.start < now.page.0 + SEEN;
                        assert!(seen, "{said}: thread {to} is at {at:?}, and was gone to");
                    }
                    _ => {}
                }
            }
            Step::Comes(event, reads) => {
                let (was, diffs) = (w.stood(), w.world.diffs());
                w.comes(event, *reads, &was);
                let now = w.stood();
                keeps(&was, &diffs, *reads || matches!(event, Event::Pushes(..)), &now, &w.world, &said);
                for ((file, _), left) in now.closed.iter().zip(&mut w.left) {
                    let there =
                        w.world.of(*file).is_some_and(File::changed) || now.outside.contains_key(file);
                    left.away |= !there;
                }
            }
        }
    }
}

fn config() -> ProptestConfig {
    ProptestConfig { cases: 32, max_shrink_iters: 100, failure_persistence: None, ..Default::default() }
}

fn whatever_comes(mut cases: TestRunner, steps: impl Strategy<Value = Vec<Step>>) {
    let kept = cases.run(&steps, |steps| {
        super::keyboard::tests::as_the_window(|cx| keeps_all(cx, &steps));
        Ok(())
    });
    kept.unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn the_code_read_again_keeps_what_was_set_on_it() {
    whatever_comes(TestRunner::new(config()), steps(false));
}

#[test]
fn the_threads_read_again_keep_what_was_set_on_them() {
    whatever_comes(TestRunner::new(config()), steps(true));
}

#[test]
fn a_tab_closed_before_the_page_is_read_again_comes_back() {
    whatever_comes(TestRunner::new(ProptestConfig { cases: 16, ..config() }), closes());
}

/// The page read anew has none of the files opened from outside, and another in the place of one.
#[test]
fn a_closed_tab_comes_back_on_a_page_that_was_read_anew() {
    super::keyboard::tests::as_the_window(|cx| {
        let mut w = read(cx);
        w.acts(&Act::OpensOutside(7));
        let was = w.stood();
        w.does(|m, _, cx| m.ide_tabs(None, cx));
        let (change, key) = (w.world.change(w.dir.path(), &w.fake, w.id), w.key.clone());
        w.does(|m, _, cx| {
            m.reading.rereading = None;
            m.reading.detail = Some(Read::new());
            m.deliver(&key, Ok(change), cx);
        });
        w.comes(&Event::Pushes(vec![(1, Edit::Adds(1, 3))], 1, None), true, &was);
        w.acts(&Act::Reopens);
        assert_eq!(w.stood().front, was.front);
        assert!(was.outside.contains_key(&was.front.unwrap()));
    });
}

/// Uncommitted work is of the checkout its branch is in, and so is a file that leaves it.
#[test]
fn a_committed_file_is_read_on_in_the_worktree_it_was_changed_in() {
    super::keyboard::tests::as_the_window(|cx| {
        let (main, cx, _fake, _id, dir) = page_up(cx);
        let (away, other) = (tempfile::tempdir().unwrap(), "fn main() { 1 }\n");
        let tree = |text: &str| BTreeMap::from([("a.rs".to_string(), text.to_string())]);
        commits(dir.path(), &[("refs/heads/feat", "", tree("fn feat() {}\n"))]);
        std::fs::write(dir.path().join("a.rs"), other).unwrap();
        let at = away.path().join("feat");
        git(dir.path(), &["worktree", "add", "-q", at.to_str().unwrap(), "feat"], "");
        std::fs::write(at.join("a.rs"), "fn feat() { 2 }\n").unwrap();
        main.update_in(cx, |m, _, cx| m.open_uncommitted(0, "feat".into(), cx));
        cx.run_until_parked();
        let who = ["-c", "user.name=ann", "-c", "user.email=ann@example.invalid"];
        git(&at, &[&who[..], &["commit", "-qam", "Two"]].concat(), "");
        main.update_in(cx, |m, _, cx| m.reload_detail(cx));
        cx.run_until_parked();
        main.update(cx, |m, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("it is read") };
            let texts = c.rows.iter().filter_map(row_text).map(|text| text.to_string());
            assert_eq!((c.diff_files(), texts.collect::<Vec<_>>()), (0, vec!["fn feat() { 2 }".to_string()]));
        });
    });
}
