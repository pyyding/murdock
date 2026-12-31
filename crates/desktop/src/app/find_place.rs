//! Law:              Whatever lays the code out anew, an open search stands on the match it stood on. Where that
//!                   match is gone, it stands on the first after it, or past the last on the first of the file. What
//!                   is marked and counted is every place that holds the word, and the row at the top of the
//!                   screen stays there. Lines a person shows over a hunk come over the screen, and those under one
//!                   where the button was.
//! Source:           `ui-flow.md`, "Find".
//! Domain:           pushes that write, add and take out lines, also so that the files change places and while another
//!                   page is in front; lines that come to the base; comments of the host and held ones that come, go,
//!                   grow, are sent, answered and resolved, and words left over one; a box to write in; lines shown
//!                   around a hunk; windows of three widths; steps, scrolls and another file. Held apart: a push that
//!                   moves a line past another, or writes two lines side by side anew; a match that lines come to the
//!                   base push out of sight; where a match comes back once there was none; and how far the page is
//!                   scrolled where no line on the screen but brackets is left, or a bracket over the first other one may be
//!                   another between the same two lines.
//! Reference:        [`Page`] below: every line and comment there ever was, in order, dead ones too.
//! Production path:  `Hits::search` and `Hits::carry`, through `Main` as the app calls them.
//! Prove it rejects: with `find.rs`, `diffview.rs`, `app/tabs.rs`, `page/lines.rs` of 821160778 both tests fail. With
//!                   `diffview.rs` of 87acc9f19 the lines under a hunk that is scrolled past push the screen down.

use super::out_of_sight::draft;
use super::{
    Load, Main, Pane, Read,
    detail::read::follows_writes::page_up,
    tabs::{DetailKey, Tab},
};
use crate::change::{
    Change, DiffRow,
    tests::{comment, pr_change_of},
};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px, size};
use murdock_core::{
    forge::{Comment, Forge as _, InlineAnchor, fake::FakeForge},
    review::{drafts, pending::PENDING_ID_BASE},
};
use proptest::{prelude::*, test_runner::TestRunner};
use std::{ops::Range, sync::Arc};

const WORD: &str = "needle";
/// Longer than a row in a narrow window.
const SAID: &str =
    "A needle in words that go on past the end of a row in a narrow window, and one more needle there.";
const FILE: &str = "dir/m.rs";
const WIDTHS: [f32; 3] = [700., 900., 1440.];

#[derive(Debug, Clone)]
enum Edit {
    Writes,
    TakesOut,
    /// Above it, and with the word or without.
    Adds(bool),
}

/// Half of them are near what the search stands on, where a random one seldom is.
#[derive(Debug, Clone, Copy)]
enum Aim {
    Any(usize),
    Near(isize),
}

impl Aim {
    fn of(self, len: usize, here: Option<usize>) -> usize {
        match (self, here) {
            (Aim::Near(by), Some(here)) => here.saturating_add_signed(by).min(len - 1),
            (Aim::Any(n), _) => n % len,
            (Aim::Near(by), None) => by.unsigned_abs() % len,
        }
    }
}

#[derive(Debug, Clone)]
enum Act {
    Steps(isize),
    Scrolls(usize),
    OtherFile,
    /// Whether the files change places, and whether it is read while another page is in front.
    Pushes(Vec<(Aim, Edit)>, bool, bool),
    /// So many lines come to the base.
    Merges(Aim, usize),
    Expands(usize, bool),
    /// To the host, or held for the review.
    Says(Aim, bool),
    Answers(Aim, bool),
    /// What is held goes to the host.
    Sends(Aim),
    /// Words left unsaid over a comment.
    Drafts(Aim),
    Grows(Aim),
    Resolves(Aim),
    Deletes(Aim),
    Resizes(usize),
    Writes(Option<usize>),
}

fn acts() -> impl Strategy<Value = Vec<Act>> {
    let edit = prop_oneof![Just(Edit::Writes), Just(Edit::TakesOut), any::<bool>().prop_map(Edit::Adds)];
    let aim = |near: Range<isize>| prop_oneof![2 => (0..200usize).prop_map(Aim::Any), 1 => Just(Aim::Near(0)), 1 => near.prop_map(Aim::Near)];
    let push = prop::collection::vec((aim(-9..10), edit), 1..4);
    let n = || 0..200usize;
    let act = prop_oneof![
        6 => (-3isize..8).prop_map(Act::Steps),
        2 => (0..60usize).prop_map(Act::Scrolls),
        1 => Just(Act::OtherFile),
        5 => (push, any::<bool>(), any::<bool>()).prop_map(|(edits, turns, away)| Act::Pushes(edits, turns, away)),
        2 => (aim(-9..10), 1..130usize).prop_map(|(at, n)| Act::Merges(at, n)),
        3 => (n(), any::<bool>()).prop_map(|(at, above)| Act::Expands(at, above)),
        4 => (aim(-1..2), any::<bool>()).prop_map(|(at, held)| Act::Says(at, held)),
        3 => (aim(0..1), any::<bool>()).prop_map(|(at, held)| Act::Answers(at, held)),
        2 => aim(0..1).prop_map(Act::Sends),
        2 => aim(0..1).prop_map(Act::Drafts),
        1 => aim(0..1).prop_map(Act::Grows),
        2 => aim(0..1).prop_map(Act::Resolves),
        2 => aim(0..1).prop_map(Act::Deletes),
        3 => (0..WIDTHS.len()).prop_map(Act::Resizes),
        2 => prop::option::of(n()).prop_map(Act::Writes),
    ];
    prop::collection::vec(act, 1..14)
}

#[derive(Debug, Clone)]
pub(super) struct Line {
    pub(super) id: usize,
    pub(super) text: String,
    pub(super) base: bool,
    pub(super) head: bool,
}

#[derive(Debug, Clone)]
struct Says {
    comment: Comment,
    root: u64,
    line: usize,
}

/// Which match it is, whatever row it is drawn in: the `nth` of a line, or of a comment.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Match {
    line: usize,
    said: Option<Said>,
    nth: usize,
}

/// A line or a row of a comment: which row of it, and its words.
type Item = (usize, Option<Said>, usize, String);

/// A match with its row and where it is there.
type Shown = (Match, usize, Range<usize>);

/// Of a line, on the base's side and on the new one.
pub(super) type Numbers = (Option<u32>, Option<u32>);

pub(super) fn numbers(lines: &[Line]) -> Vec<Numbers> {
    let (mut old, mut new) = (0, 0);
    let next = |on: bool, no: &mut u32| {
        *no += u32::from(on);
        on.then_some(*no)
    };
    lines.iter().map(|l| (next(l.base, &mut old), next(l.head, &mut new))).collect()
}

/// The lines a diff shows, hunk by hunk.
pub(super) fn hunks(lines: &[Line]) -> Vec<Vec<(&Line, Numbers)>> {
    let live: Vec<(&Line, Numbers)> =
        lines.iter().zip(numbers(lines)).filter(|(l, _)| l.base || l.head).collect();
    let changed = |n: usize| live[n].0.base != live[n].0.head;
    let shown = |n: usize| (n.saturating_sub(3)..(n + 4).min(live.len())).any(changed);
    let mut hunks: Vec<Range<usize>> = Vec::new();
    for n in (0..live.len()).filter(|n| shown(*n)) {
        match hunks.last_mut().filter(|h| h.end == n) {
            Some(hunk) => hunk.end += 1,
            None => hunks.push(n..n + 1),
        }
    }
    hunks.into_iter().map(|h| live[h].to_vec()).collect()
}

pub(super) fn written(hunks: &[Vec<(&Line, Numbers)>]) -> String {
    let mut out = String::new();
    for rows in hunks {
        let from = |side: fn(&Numbers) -> Option<u32>| {
            let first = rows.iter().find_map(|(_, no)| side(no)).unwrap_or(0);
            (first, rows.iter().filter(|(_, no)| side(no).is_some()).count())
        };
        let ((old, olds), (new, news)) = (from(|no| no.0), from(|no| no.1));
        out.push_str(&format!("@@ -{old},{olds} +{new},{news} @@\n"));
        for (line, _) in rows {
            let sign = match (line.base, line.head) {
                (true, true) => ' ',
                (true, false) => '-',
                _ => '+',
            };
            out.push_str(&format!("{sign}{}\n", line.text));
        }
    }
    out
}

/// The rows of a list as it is scrolled, those of which it is known what they show.
#[derive(Debug, Clone)]
pub(super) struct Screen<K> {
    pub(super) down: f32,
    pub(super) seen: f32,
    pub(super) rows: Vec<Option<K>>,
}

impl<K: PartialEq + Clone> Screen<K> {
    pub(super) fn on(&self) -> impl Iterator<Item = (usize, &K)> {
        let row = |y: f32| (y / crate::theme::DIFF_ROW_H).max(0.);
        let shown = row(self.down).floor() as usize..row(self.down + self.seen).ceil() as usize;
        self.rows
            .iter()
            .enumerate()
            .filter(move |(at, _)| shown.contains(at))
            .filter_map(|(at, k)| Some((at, k.as_ref()?)))
    }

    /// How far down `now` is to stand: the first on the screen that is still there has not moved. With what stays.
    pub(super) fn stays(&self, now: &Self, first: impl Fn(&K) -> bool) -> Option<(f32, K)> {
        let to = |(at, k): (usize, &K)| {
            let to = now.rows.iter().position(|now| now.as_ref() == Some(k))?;
            Some(((self.down + (to as f32 - at as f32) * crate::theme::DIFF_ROW_H).max(0.), k.clone()))
        };
        self.on().filter(|(_, k)| first(k)).chain(self.on()).find_map(to)
    }
}

/// The comment and the first of its thread, each with whether it is held: what is held stands last.
type Said = [(bool, u64); 2];

struct Page {
    lines: Vec<Line>,
    says: Vec<Says>,
    ids: usize,
    /// The other file is longer, and so stands before it.
    turned: bool,
    /// The comment with words left over it.
    draft: Option<u64>,
}

impl Page {
    fn new() -> Self {
        let mut page = Page { lines: Vec::new(), says: Vec::new(), ids: 0, turned: false, draft: None };
        for n in 0..110 {
            let mut line = page.line(n % 3 == 0);
            line.base = !(18..30).contains(&n);
            line.head = n != 30 && n != 95;
            page.lines.push(line);
        }
        let (at, other) = (page.lines[21].id, page.lines[95].id);
        page.says = [(1, 1, at), (2, 1, at), (3, 3, at), (4, 4, at), (5, 5, other)]
            .map(|(id, root, line)| Says {
                comment: comment(id, SAID, (id != root).then_some(root), None),
                root,
                line,
            })
            .into();
        page
    }

    fn line(&mut self, word: bool) -> Line {
        self.ids += 1;
        let id = self.ids;
        let text = if word { format!("let {WORD} = {WORD}_{id};") } else { "}".to_string() };
        Line { id, text, base: false, head: true }
    }

    /// Lines next to one that was just changed are left alone.
    fn push(&mut self, edits: &[(Aim, Edit)], turns: bool, stood: Option<Match>) {
        self.turned ^= turns;
        let mut done: Vec<usize> = Vec::new();
        for (at, edit) in edits {
            let live: Vec<usize> = (0..self.lines.len()).filter(|&n| self.lines[n].head).collect();
            let here = stood.map(|m| self.order(&m).0);
            let ix = live[at.of(live.len(), here.map(|here| live.partition_point(|&n| n < here)))];
            let near = |n: &usize| {
                self.lines[ix.saturating_sub(4)..(ix + 5).min(self.lines.len())].iter().any(|l| l.id == *n)
            };
            if done.iter().any(near) || live.len() < 30 {
                continue;
            }
            done.push(self.lines[ix].id);
            let new = match edit {
                Edit::Adds(word) => Some((ix, self.line(*word))),
                Edit::Writes => Some((ix + 1, self.line(true))),
                Edit::TakesOut => None,
            };
            if !matches!(edit, Edit::Adds(_)) {
                self.lines[ix].head = false;
            }
            if let Some((at, line)) = new {
                done.push(line.id);
                self.lines.insert(at, line);
            }
        }
    }

    fn head(&self) -> String {
        self.lines.iter().filter(|l| l.head).map(|l| format!("{}\n", l.text)).collect()
    }

    fn held(&self, id: u64) -> bool {
        self.says.iter().any(|s| s.comment.id == id && s.comment.pending)
    }

    fn numbers(&self) -> Vec<Numbers> {
        numbers(&self.lines)
    }

    fn diff(&self) -> String {
        let out = written(&hunks(&self.lines));
        let (mine, other) =
            (file(FILE, &out), file("dir/z.rs", "@@ -1,1 +1,2 @@\n one\n+a needle of another file\n"));
        if self.turned { other + &mine } else { mine + &other }
    }

    fn change(&self, fake: &FakeForge, id: u64) -> Change {
        let mut c = pr_change_of(&self.diff(), self.comments());
        c.pr = Some(fake.get_pr(id).unwrap());
        c
    }

    /// Comes to the base and so to the head, as when the branch takes in what its base has got.
    fn merges(&mut self, at: Aim, n: usize, stood: Option<Match>) {
        let here = stood.map(|m| self.order(&m).0);
        let at = at.of(self.lines.len(), here);
        let lines: Vec<Line> = (0..n).map(|n| Line { base: true, ..self.line(n % 4 == 0) }).collect();
        self.lines.splice(at..at, lines);
    }

    /// As the app has them: what is held is numbered anew each time, after all the host has.
    fn comments(&self) -> Vec<Comment> {
        let (host, held): (Vec<_>, Vec<_>) = self.placed().into_iter().partition(|c| !c.pending);
        let held = (PENDING_ID_BASE..).zip(held).map(|(id, c)| Comment { id, ..c });
        host.into_iter().chain(held).collect()
    }

    /// The comment a row shows.
    fn says(&self, id: u64) -> &Says {
        let held = || self.placed().into_iter().filter(|c| c.pending).nth((id - PENDING_ID_BASE) as usize);
        let id = if id < PENDING_ID_BASE { id } else { held().expect("it is held").id };
        self.says.iter().find(|s| s.comment.id == id).unwrap()
    }

    fn placed(&self) -> Vec<Comment> {
        let numbers = self.numbers();
        let live = self.says.iter().filter(|s| !s.comment.deleted);
        let there = |s: &Says| {
            let at = self.lines.iter().position(|l| l.id == s.line)?;
            let (old, new) = numbers[at];
            let anchor = InlineAnchor::line(FILE, new, if new.is_none() { old } else { None });
            (old.is_some() || new.is_some()).then(|| Comment { inline: Some(anchor), ..s.comment.clone() })
        };
        live.filter_map(there).collect()
    }

    /// Where a match is among all there ever were.
    fn order(&self, m: &Match) -> (usize, Option<Said>, usize) {
        (self.lines.iter().position(|l| l.id == m.line).expect("no line is forgotten"), m.said, m.nth)
    }

    /// What each row of the file shows: the line, and the comment under it.
    fn items(&self, c: &Change) -> Vec<(usize, usize, Option<Said>)> {
        let numbers = self.numbers();
        let file = c.file_list.iter().position(|f| f.path == FILE).unwrap();
        let mut out = Vec::new();
        let (mut line, mut said) = (0, None);
        for (row, what) in c.rows.iter().enumerate().filter(|(row, _)| c.row_file[*row] == Some(file)) {
            match what {
                DiffRow::Line { old_no, new_no, .. } => {
                    let is = |no: &Numbers| match new_no {
                        Some(_) => no.1 == *new_no,
                        None => no.0 == *old_no,
                    };
                    (line, said) = (self.lines[numbers.iter().position(is).unwrap()].id, None);
                }
                DiffRow::Comment { id, .. } => {
                    let says = self.says(*id);
                    let root = says.comment.pending && says.root == says.comment.id;
                    said = Some([(root, says.root), (says.comment.pending, says.comment.id)]);
                }
                DiffRow::Resolved { ids, .. } => said = Some([(false, ids[0]); 2]),
                DiffRow::CommentLine { .. } | DiffRow::CommentFoot { .. } => {}
                _ => continue,
            }
            out.push((row, line, said));
        }
        out
    }

    /// Every place of the file that holds the word, from the top down.
    fn shown(&self, c: &Change) -> Vec<Shown> {
        let mut out: Vec<Shown> = Vec::new();
        for (row, line, said) in self.items(c) {
            let Some(text) = crate::change::row_text(&c.rows[row]) else { continue };
            for (at, _) in text.match_indices(WORD) {
                let last = out.last().filter(|(m, ..)| (m.line, m.said) == (line, said));
                let nth = last.map_or(0, |(m, ..)| m.nth + 1);
                out.push((Match { line, said, nth }, row, at..at + WORD.len()));
            }
        }
        out
    }
}

pub(super) fn file(path: &str, hunks: &str) -> String {
    format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n{hunks}")
}

struct Searched<'a> {
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
    fake: Arc<FakeForge>,
    key: DetailKey,
    id: u64,
    _dir: tempfile::TempDir,
}

impl Searched<'_> {
    fn does<R>(&mut self, f: impl FnOnce(&mut Main, &mut gpui::Window, &mut gpui::Context<Main>) -> R) -> R {
        super::keyboard::tests::does(&self.main, self.cx, f)
    }

    fn screen(&mut self, page: &Page) -> (Screen<Item>, f32) {
        self.does(|m, _, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("it is read") };
            let ide = &m.reading.detail_view.ide;
            let mut on = None;
            let items = page.items(c).into_iter().map(|(row, line, said)| {
                let nth = match &mut on {
                    Some((of, nth)) if *of == (line, said) => {
                        *nth += 1;
                        *nth
                    }
                    _ => on.insert(((line, said), 0)).1,
                };
                let shows = match &c.rows[row] {
                    DiffRow::Resolved { .. } => "resolved",
                    DiffRow::CommentFoot { .. } => "foot",
                    row => crate::change::row_text(row).unwrap_or_default(),
                };
                (row, (line, said, nth, shows.to_string()))
            });
            let items: std::collections::HashMap<usize, Item> = items.collect();
            let rows = &ide.section().unwrap().files[ide.active().unwrap()].rows;
            let rows = rows.iter().map(|row| items.get(row).cloned()).collect();
            let code = ide.code[0].0.borrow().base_handle.clone();
            let (down, seen) = (-f32::from(code.offset().y), f32::from(code.bounds().size.height));
            (Screen { down, seen, rows }, f32::from(code.max_offset().y))
        })
    }

    fn reads(&mut self, change: Change, away: bool) {
        let key = self.key.clone();
        self.does(|m, _, cx| {
            m.reading.rereading = Some(key.clone());
            if away {
                m.switch_tab(None, cx);
            }
            m.deliver(&key, Ok(change), cx);
            if away {
                m.switch_tab(Some(0), cx);
            }
        });
    }

    /// The search and the file it is over, as they are drawn.
    fn stands(&mut self, page: &Page, said: &str) -> (Option<Match>, Vec<Shown>) {
        self.does(|m, _, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { panic!("{said}: it is read") };
            let find = m
                .reading
                .detail_view
                .ide
                .find
                .as_ref()
                .unwrap_or_else(|| panic!("{said}: the search is open"));
            let shown = page.shown(c);
            let order: Vec<_> = shown.iter().map(|(m, ..)| page.order(m)).collect();
            assert!(order.is_sorted(), "{said}: the page is as described {order:?}");
            let found: Vec<_> = find.hits.found.iter().map(|h| (h.row, h.range.clone())).collect();
            let holds: Vec<_> = shown.iter().map(|(_, row, at)| (*row, at.clone())).collect();
            assert_eq!(found, holds, "{said}: what is found holds the word");
            let lit = find.lit();
            let marked = |row| lit.in_row(row, 0..usize::MAX).0.to_vec().into_iter().map(move |at| (row, at));
            let marked: Vec<_> = (0..c.rows.len()).flat_map(marked).collect();
            assert_eq!(marked, holds, "{said}: what is marked holds the word");
            (find.hits.at.map(|at| shown[at].0), shown)
        })
    }
}

fn searched<'a>(cx: &'a mut TestAppContext, page: &Page) -> Searched<'a> {
    let (main, cx, fake, id, _dir) = page_up(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1440.), px(400.)));
    let key = DetailKey::Pr { repo: 0, id };
    let mut w = Searched { main, cx, fake, key, id, _dir };
    let change = page.change(&w.fake, id);
    w.does(|m, _, _| {
        m.settings = None;
        m.tabs = vec![Tab::new(DetailKey::Pr { repo: 0, id }, Pane::Files)];
        (m.active, m.reading.detail) = (Some(0), Some(Read::new()));
    });
    w.reads(change, false);
    w.does(|m, window, cx| {
        m.reading.set_pane(Pane::Files);
        m.reading.open_files(cx);
        m.open_find(window, cx);
        let find = m.reading.detail_view.ide.find.as_ref().unwrap().input.clone();
        find.update(cx, |f, cx| f.set_text(WORD, cx));
    });
    w
}

/// How far down the page stands once more lines are shown. Those over a hunk come over what is on the screen, and the
/// hunk stays. For those under one nothing on the screen moves but what they push down: where the row with the button
/// was the first on the screen, they are the first there now.
fn grown(was: &Screen<Item>, now: &Screen<Item>, above: bool) -> f32 {
    if above {
        return was.down + (now.rows.len() - was.rows.len()) as f32 * crate::theme::DIFF_ROW_H;
    }
    let top = (was.down / crate::theme::DIFF_ROW_H) as usize;
    let new = now.rows.iter().position(|row| row.is_some() && !was.rows.contains(row));
    match was.rows.get(top) {
        Some(None) if new == Some(top) => was.down,
        _ => was.stays(now, |_| false).map_or(was.down, |(down, _)| down),
    }
}

/// How far down the page may stand: the first row on the screen that is still there has not moved. A bracket over it,
/// there or gone, may be taken for any that stands now between the same two rows, since all brackets read alike.
/// `None` where only brackets are left.
fn may_stand(was: &Screen<Item>, now: &Screen<Item>) -> Option<Vec<f32>> {
    let is_bracket = |item: &&Item| item.3 == "}";
    let there = |item: &Item| now.rows.iter().position(|now| now.as_ref() == Some(item));
    let (first, _) = was.on().next()?;
    let (at, to) = was.on().filter(|(_, i)| !is_bracket(i)).find_map(|(at, i)| Some((at, there(i)?)))?;
    let over = was.rows[..first].iter().rev().flatten().filter(|i| !is_bracket(i)).find_map(there);
    let others = (over.map_or(0, |over| over + 1)..to)
        .filter(|&to| now.rows[to].as_ref().is_some_and(|i| is_bracket(&i)))
        .flat_map(|to| {
            was.on()
                .take_while(|(on, _)| *on < at)
                .filter(|(_, i)| is_bracket(i))
                .map(move |(on, _)| (on, to))
        });
    let down = |(at, to): (usize, usize)| was.down + (to as f32 - at as f32) * crate::theme::DIFF_ROW_H;
    Some(std::iter::once((at, to)).chain(others).map(|moved| down(moved).max(0.)).collect())
}

fn keeps_its_place(cx: &mut TestAppContext, acts: &[Act]) {
    let mut page = Page::new();
    let mut w = searched(cx, &page);
    let (mut stood, mut shown) = w.stands(&page, "as it opens");
    let mut comments = 5000;
    for (n, act) in acts.iter().enumerate() {
        let said = format!("{n}: {act:?} of {acts:?}");
        let (screen, _) = w.screen(&page);
        // Moves the person makes, after which the search may stand elsewhere, and those that scroll.
        let (mut moves, mut shifts) = (false, false);
        let mut lays = false;
        let live: Vec<usize> = (0..page.says.len()).filter(|&n| !page.says[n].comment.deleted).collect();
        let own = stood.and_then(|m| Some(m.said?[1].1));
        let here = live.iter().position(|&n| Some(page.says[n].comment.id) == own);
        let pick = |aim: &Aim| (!live.is_empty()).then(|| live[aim.of(live.len(), here)]);
        match act {
            Act::Steps(by) => {
                w.does(|m, _, cx| m.find_step(0, *by, cx));
                let at = shown.iter().position(|(m, ..)| Some(*m) == stood);
                if let Some(at) = at {
                    stood = Some(shown[(at as isize + by).rem_euclid(shown.len() as isize) as usize].0);
                }
                (moves, shifts) = (at.is_none(), true);
            }
            Act::Scrolls(row) => {
                w.does(|m, _, _| {
                    let code = m.reading.detail_view.ide.code[0].0.borrow().base_handle.clone();
                    let y = (*row as f32 * crate::theme::DIFF_ROW_H).min(f32::from(code.max_offset().y));
                    code.set_offset(point(px(0.), px(-y)));
                });
                shifts = true;
            }
            Act::OtherFile => {
                w.does(|m, _, _| {
                    let (c, view) = m.reading.front().unwrap();
                    let mine = c.file_list.iter().position(|f| f.path == FILE).unwrap();
                    view.jump(1 - mine);
                });
                w.does(|m, _, _| {
                    let (c, view) = m.reading.front().unwrap();
                    let mine = c.file_list.iter().position(|f| f.path == FILE).unwrap();
                    assert_eq!(
                        view.ide.find.as_ref().unwrap().hits.found.len(),
                        1,
                        "{said}: the other file's"
                    );
                    view.jump(mine);
                });
                (moves, shifts) = (true, true);
            }
            Act::Pushes(edits, turns, away) => {
                page.push(edits, *turns, stood);
                w.reads(page.change(&w.fake, w.id), *away);
            }
            Act::Merges(at, n) => {
                page.merges(*at, *n, stood);
                w.reads(page.change(&w.fake, w.id), false);
            }
            Act::Expands(at, above) => {
                let head = page.head();
                w.does(|m, _, _| {
                    let (c, _) = m.reading.front().unwrap();
                    let file = c.file_list.iter().position(|f| f.path == FILE).unwrap();
                    let hunks = c.source.as_ref().unwrap().diff.files[file].hunks.len();
                    if hunks > 0 {
                        m.grow_hunk(file, at % hunks, *above, &head);
                    }
                });
                if !w.does(|m, _, _| m.composer.is_some()) {
                    let (now, end) = w.screen(&page);
                    let stands = grown(&screen, &now, *above).min(end);
                    assert_eq!(now.down, stands, "{said}: how far down it is");
                }
                shifts = true;
            }
            Act::Says(at, held) => {
                comments += 1;
                let here = stood.map(|m| page.order(&m).0);
                let line = page.lines[at.of(page.lines.len(), here)].id;
                let body = format!("{SAID} #{comments}");
                let comment = Comment { pending: *held, ..comment(comments, &body, None, None) };
                page.says.push(Says { comment, root: comments, line });
                lays = true;
            }
            Act::Answers(at, held) => {
                if let Some(to) = pick(at).map(|ix| page.says[ix].clone()).filter(|to| !page.held(to.root)) {
                    comments += 1;
                    let body = format!("The {WORD} #{comments}?");
                    let comment = Comment { pending: *held, ..comment(comments, &body, Some(to.root), None) };
                    page.says.push(Says { comment, ..to });
                    lays = true;
                }
            }
            Act::Sends(at) => {
                // It is the host's last then, by a number of the host's.
                if let Some(ix) = pick(at).filter(|ix| page.says[*ix].comment.pending) {
                    comments += 1;
                    let Says { mut comment, mut root, line } = page.says.remove(ix);
                    let was = comment.id;
                    root = if root == was { comments } else { root };
                    (comment.id, comment.pending) = (comments, false);
                    page.says.push(Says { comment, root, line });
                    if let Some(m) = stood.as_mut().filter(|_| own == Some(was)) {
                        m.said = Some([(false, root), (false, comments)]);
                    }
                    lays = true;
                }
            }
            Act::Drafts(at) => {
                page.draft = pick(at).map(|ix| &page.says[ix].comment).filter(|c| !c.pending).map(|c| c.id);
                lays = true;
            }
            Act::Grows(at) => {
                if let Some(ix) = pick(at).filter(|ix| !page.says[*ix].comment.pending) {
                    page.says[ix].comment.body.push_str(&format!(" And a {WORD}."));
                    lays = true;
                }
            }
            Act::Resolves(at) => {
                if let Some(root) = pick(at).map(|ix| page.says[ix].root).filter(|root| !page.held(*root)) {
                    let its = page.says.iter_mut().filter(|s| s.root == root);
                    its.for_each(|s| s.comment.resolved ^= true);
                    lays = true;
                }
            }
            Act::Deletes(at) => {
                // The first of a thread goes with its answers.
                if let Some(id) = pick(at).map(|ix| page.says[ix].comment.id) {
                    let its = page.says.iter_mut().filter(|s| s.comment.id == id || s.root == id);
                    its.for_each(|s| s.comment.deleted = true);
                    lays = true;
                }
            }
            Act::Resizes(to) => {
                w.cx.simulate_resize(size(px(WIDTHS[*to]), px(400.)));
                w.does(|_, _, _| {});
                w.does(|_, _, _| {});
                shifts = true;
            }
            Act::Writes(at) => {
                w.does(|m, window, cx| {
                    m.close_composer(cx);
                    let Some(Load::Ready(c)) = m.reading.detail() else { return };
                    let file = c.file_list.iter().position(|f| f.path == FILE);
                    let lines: Vec<usize> = (0..c.rows.len())
                        .filter(|&r| c.row_file[r] == file && matches!(c.rows[r], DiffRow::Line { .. }))
                        .collect();
                    if let Some(at) = at {
                        m.open_composer(Some(lines[at % lines.len()]), window, cx);
                    }
                });
                shifts = true;
            }
        }
        if lays {
            let (key, all) = (w.key.clone(), page.comments());
            let left = page.draft.map(|comment| draft(drafts::Place::Edit { comment }));
            w.does(|m, _, cx| {
                m.lay_on(&key, cx, |c| {
                    let drafts = c.set_drafts(left.into_iter().collect());
                    c.lay_comments(|was| *was = all) | drafts
                })
            });
        }
        let (now, there) = w.stands(&page, &said);
        // Lines that push the match out of sight may stand before it or after it: nothing the page is given says.
        let unsaid = matches!(act, Act::Merges(..)) && !there.iter().any(|(m, ..)| Some(*m) == stood);
        if let (Some(was), false) = (&stood, moves || unsaid) {
            let from = page.order(was);
            let next = there.iter().find(|(m, ..)| page.order(m) >= from).or(there.first());
            assert_eq!(now, next.map(|(m, ..)| *m), "{said}: it stood on {was:?}");
        }
        assert_eq!(now.is_some(), !there.is_empty(), "{said}: it stands on a match if there is one");
        // An open box is itself held where it is on the screen.
        if !shifts && !w.does(|m, _, _| m.composer.is_some()) {
            let (now, end) = w.screen(&page);
            if let Some(stands) = may_stand(&screen, &now) {
                let stands: Vec<f32> = stands.into_iter().map(|down| down.min(end)).collect();
                assert!(stands.contains(&now.down), "{said}: it scrolled to {} of {stands:?}", now.down);
            }
        }
        (stood, shown) = (now, there);
    }
}

#[test]
fn a_search_keeps_its_match_whatever_lays_the_code_out_anew() {
    let config =
        ProptestConfig { cases: 48, max_shrink_iters: 200, failure_persistence: None, ..Default::default() };
    let kept = TestRunner::new(config).run(&acts(), |acts| {
        super::keyboard::tests::as_the_window(|cx| keeps_its_place(cx, &acts));
        Ok(())
    });
    kept.unwrap_or_else(|why| panic!("{why}"));
}

/// Each way on its own, from a match far down the page.
#[test]
fn each_way_the_code_is_laid_out_anew_keeps_the_match() {
    let push = |at, edit| Act::Pushes(vec![(Aim::Any(at), edit)], false, false);
    let ways = [
        vec![Act::Says(Aim::Any(21), false)],
        vec![Act::Says(Aim::Any(21), false), Act::Resizes(0)],
        vec![push(2, Edit::Adds(true))],
        vec![push(2, Edit::TakesOut)],
        vec![Act::Pushes(vec![(Aim::Any(2), Edit::Adds(false))], true, false)],
        // Read while another page is in front.
        vec![Act::Pushes(vec![(Aim::Any(2), Edit::Adds(false))], false, true)],
        vec![Act::Steps(-12), Act::Merges(Aim::Any(0), 100)],
        // The second held of two, once the first held is sent, and then itself.
        vec![
            Act::Says(Aim::Any(21), true),
            Act::Says(Aim::Any(21), true),
            Act::Steps(11),
            Act::Sends(Aim::Near(-1)),
            Act::Sends(Aim::Near(0)),
        ],
        vec![Act::Steps(4), Act::Drafts(Aim::Near(0))],
        vec![Act::Expands(0, true)],
        vec![Act::Writes(Some(1)), Act::Writes(None)],
        // The third of four comments under one line.
        vec![Act::Steps(5), Act::Deletes(Aim::Near(0))],
        // Shown only as the lines around a hunk were, and then a push that shows others close above.
        vec![
            Act::Expands(1, true),
            Act::Steps(17),
            Act::Pushes(vec![(Aim::Near(-5), Edit::Writes)], false, false),
        ],
    ];
    let from_there = |way| [Act::Steps(5), Act::Scrolls(1)].into_iter().chain(way).collect();
    let screens = [
        // The lines come where the button was, the first row on the screen.
        vec![
            Act::Expands(17, false),
            Act::Pushes(
                vec![
                    (Aim::Near(3), Edit::Writes),
                    (Aim::Any(113), Edit::TakesOut),
                    (Aim::Near(0), Edit::Adds(true)),
                ],
                true,
                false,
            ),
            Act::Expands(192, false),
        ],
        // They come over all that is on the screen, as when one scrolls on while they are read.
        vec![
            Act::Merges(Aim::Any(100), 40),
            Act::Expands(1, false),
            Act::Scrolls(60),
            Act::Expands(0, false),
        ],
        // A thread goes with what was held in it, and another held one has its number then.
        vec![
            Act::Answers(Aim::Any(25), true),
            Act::Steps(6),
            Act::Says(Aim::Near(0), true),
            Act::Steps(4),
            Act::Deletes(Aim::Any(77)),
        ],
        // The foot of a comment is the first row on the screen, over the thread that folds.
        vec![Act::Says(Aim::Near(0), true), Act::Expands(35, true), Act::Resolves(Aim::Any(92))],
        // The brackets at the top of the screen go, and others come in their place.
        vec![Act::Says(Aim::Near(1), false), Act::Scrolls(11), Act::Steps(4), Act::Merges(Aim::Near(0), 23)],
        // Brackets of the base are all there is over the lines that came, and others came below them.
        vec![Act::Steps(4), Act::Merges(Aim::Near(-3), 28), Act::Merges(Aim::Near(0), 3)],
    ];
    for acts in ways.into_iter().map(from_there).chain(screens) {
        let acts: Vec<Act> = acts;
        super::keyboard::tests::as_the_window(|cx| keeps_its_place(cx, &acts));
    }
}
