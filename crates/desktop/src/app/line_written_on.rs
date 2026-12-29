//! Law:              A comment is sent to the line somebody chose for it, as the host has that line at that moment, or
//!                   it is not sent and its words are kept. Whatever is pushed meanwhile, its box stands on that line,
//!                   with words or without, and is closed once the line is gone. What is shown of the repository
//!                   beside a diff, a file or the list of all, is of the commit the diff was read at, at every moment,
//!                   and a line that was looked up there is the one its file is opened at.
//! Source:           `ui-flow.md`, "A page read again", 2026-12-23.
//! Domain:           the three hosts; lines the pull request adds, removes and leaves; pushes that write, add and take
//!                   out lines, bring some from the base, rename or delete the file, and change or drop one from
//!                   outside the change; a box with words, without, or that gets them later; sent when the page knows
//!                   of the push, when it does not, and in the middle of a read. Held apart: lines that read the same,
//!                   of which git may take one for another; a renamed file that git takes for a new one; and commits
//!                   that are not pushed.
//! Reference:        [`World`] below: every line there ever was, and what each commit has of them.
//! Production path:  `Main::refresh_front`, `reload_detail`, `read_refs`, `open_composer`, `post_comment`,
//!                   `open_counted` and `browse`, with a clone of a repository on disk and `FakeForge` as the host.
//! Prove it rejects: with the box, the comments and what is beside the diff left as they were, 25 of 72 cases fail:
//!                   16 with the box alone, 4 each with the files from outside and the list. With what is sent, kept
//!                   or handed back while the page is read left where it was, 1 to 40 of 1,460 each. With a line
//!                   opened at the number it was found at, 11 of 12 runs of the look-ups fail.

use super::{
    Load, Main, Pane, Read, Repo,
    diff::{Counted, Text},
    find_place::{Line, hunks, numbers},
};
use crate::change::{Change, DiffRow, GONE};
use gpui::{Entity, TestAppContext, VisualTestContext};
use murdock_core::{
    forge::{Forge, InlineAnchor, ProviderKind, ReadAt, cache::Cached, fake::FakeForge},
    git::Git,
    review::{
        Scope,
        drafts::{Draft, Place},
    },
    session::Session,
};
use proptest::{prelude::*, test_runner::TestRunner};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
};

/// The file somebody writes on, as the base has it.
const FILE: &str = "dir/m.rs";
/// One the pull request does not touch.
const OUTSIDE: &str = "lib/out.rs";
/// The line of it that is looked up, and its number at the first commit.
const FOUND: &str = "fn out_39()";
const FOUND_AT: u32 = 40;

/// What a person is told of a comment that comes back.
const NOT_POSTED: &str = "Couldn’t post. Your draft is here.";

/// Each path with its text.
type Tree = BTreeMap<String, String>;

/// Commits with these files, each on its ref and with its parents: `:1` is the first of them.
pub(super) fn commits(dir: &Path, all: &[(&str, &str, Tree)]) -> Vec<String> {
    use std::fmt::Write as _;
    let mut says = String::new();
    for (nth, (on, parents, files)) in all.iter().enumerate() {
        let mark = nth + 1;
        write!(says, "commit {on}\nmark :{mark}\ncommitter Mate <mate@example.com> 1700000000 +0000\n")
            .unwrap();
        says.push_str("data 0\n");
        for (nth, parent) in parents.split_whitespace().enumerate() {
            writeln!(says, "{} {parent}", if nth == 0 { "from" } else { "merge" }).unwrap();
        }
        says.push_str("deleteall\n");
        for (path, text) in files {
            write!(says, "M 100644 inline {path}\ndata {}\n{text}\n", text.len()).unwrap();
        }
    }
    (1..=all.len()).for_each(|mark| writeln!(says, "get-mark :{mark}").unwrap());
    git(dir, &["fast-import", "--quiet", "--force"], &says).lines().map(str::to_string).collect()
}

pub(super) fn git(dir: &Path, args: &[&str], says: &str) -> String {
    use std::io::Write as _;
    let mut git = Command::new("git");
    git.current_dir(dir).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
    let mut git = git.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    git.stdin.take().unwrap().write_all(says.as_bytes()).unwrap();
    let out = git.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}, {}", out.status, String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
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
    Deletes,
    /// The base changes the file from outside, or drops it.
    Outside(bool),
}

#[derive(Debug, Clone)]
enum Act {
    /// The box of a line, and whether something is written in it.
    Opens(usize, bool),
    Writes,
    /// Finds a line of the file from outside, on the page or in the files on disk, which are of the first commit.
    LooksUp(bool),
    /// Opens it there.
    OpensFound,
    Browses(bool),
    Pushes(Vec<Edit>),
    /// The page knows of the push, and has not read it.
    Fetches,
    /// Whether the host is asked anew, or what was heard from it of late is good enough.
    Reads(bool),
    Sends,
}

/// Each with how much of what it began is done before the next: all of it, or so many turns.
fn acts() -> impl Strategy<Value = Vec<(Act, Option<usize>)>> {
    let n = || 0..400usize;
    let edit = prop_oneof![
        5 => (n(), 1..9usize).prop_map(|(at, n)| Edit::Adds(at, n)),
        2 => n().prop_map(Edit::Writes),
        3 => n().prop_map(Edit::TakesOut),
        3 => (n(), 1..9usize).prop_map(|(at, n)| Edit::Merges(at, n)),
        1 => Just(Edit::Renames),
        1 => prop::bool::weighted(0.3).prop_map(|gone| if gone { Edit::Deletes } else { Edit::Adds(0, 1) }),
        2 => prop::bool::weighted(0.2).prop_map(Edit::Outside),
    ];
    let act = prop_oneof![
        5 => (n(), any::<bool>()).prop_map(|(at, words)| Act::Opens(at, words)),
        2 => Just(Act::Writes),
        1 => any::<bool>().prop_map(Act::LooksUp),
        2 => Just(Act::OpensFound),
        1 => any::<bool>().prop_map(Act::Browses),
        5 => prop::collection::vec(edit, 1..4).prop_map(Act::Pushes),
        3 => Just(Act::Fetches),
        4 => prop::bool::weighted(0.8).prop_map(Act::Reads),
        4 => Just(Act::Sends),
    ];
    prop::collection::vec((act, prop::option::weighted(0.4, 0..12usize)), 4..14)
}

/// The same of somebody who looks a line up in a file from outside the change, which others push to.
fn look_ups() -> impl Strategy<Value = Vec<(Act, Option<usize>)>> {
    let edit = prop_oneof![
        4 => prop::bool::weighted(0.1).prop_map(Edit::Outside),
        1 => (0..400usize, 1..9usize).prop_map(|(at, n)| Edit::Merges(at, n)),
    ];
    let act = prop_oneof![
        3 => any::<bool>().prop_map(Act::LooksUp),
        4 => Just(Act::OpensFound),
        3 => prop::collection::vec(edit, 1..3).prop_map(Act::Pushes),
        1 => Just(Act::Fetches),
        3 => any::<bool>().prop_map(Act::Reads),
        1 => any::<bool>().prop_map(Act::Browses),
    ];
    prop::collection::vec((act, prop::option::weighted(0.4, 0..12usize)), 4..14)
}

/// What one commit has.
#[derive(Clone)]
struct World {
    lines: Vec<Line>,
    path: String,
    deleted: bool,
    /// How often the file from outside was changed, until it was dropped.
    outside: Option<usize>,
    ids: usize,
}

impl World {
    fn new() -> Self {
        let mut world =
            World { lines: Vec::new(), path: FILE.into(), deleted: false, outside: Some(0), ids: 0 };
        for at in 0..48 {
            let (base, head) = match at {
                10..14 | 30 => (false, true),
                20..23 | 40 => (true, false),
                _ => (true, true),
            };
            let line = world.line();
            world.lines.push(Line { base, head, ..line });
        }
        world
    }

    fn line(&mut self) -> Line {
        self.ids += 1;
        Line { id: self.ids, text: format!("let line_{0} = {0} * {0};", self.ids), base: false, head: true }
    }

    /// Nothing where git would no longer say that the file was renamed.
    fn edit(&mut self, edit: &Edit) {
        let before = self.clone();
        self.edited(edit);
        if self.path != FILE && !self.is_alike() {
            *self = before;
        }
    }

    fn is_alike(&self) -> bool {
        let long =
            |of: fn(&Line) -> bool| self.lines.iter().filter(|l| of(l)).map(|l| l.text.len() + 1).sum();
        let (base, head, both): (usize, usize, usize) =
            (long(|l| l.base), long(|l| l.head), long(|l| l.base && l.head));
        both * 10 > base.max(head) * 6
    }

    fn edited(&mut self, edit: &Edit) {
        let live: Vec<usize> = (0..self.lines.len()).filter(|n| self.lines[*n].head).collect();
        let line = |at: usize| live[at % live.len()];
        match *edit {
            Edit::Outside(drops) => {
                self.outside = self.outside.filter(|_| !drops).map(|n| n + 1);
            }
            _ if self.deleted => {}
            Edit::Adds(at, n) | Edit::Merges(at, n) => {
                let base = matches!(edit, Edit::Merges(..));
                let new: Vec<Line> = (0..n).map(|_| Line { base, ..self.line() }).collect();
                self.lines.splice(line(at)..line(at), new);
            }
            Edit::Writes(at) => {
                let new = self.line();
                self.lines[line(at)].head = false;
                self.lines.insert(line(at) + 1, new);
            }
            Edit::TakesOut(at) => self.lines[line(at)].head = false,
            Edit::Renames => self.path = format!("dir/r{}.rs", self.ids),
            Edit::Deletes => {
                (self.deleted, self.path) = (true, FILE.into());
                self.lines.iter_mut().for_each(|l| l.head = false);
            }
        }
    }

    fn outside(&self) -> Option<String> {
        let lines = |n: usize| {
            let over = (0..n).map(|at| format!("fn came_{at}() {{}}\n"));
            over.chain((0..90).map(move |at| format!("fn out_{at}() {{ {} }}\n", if at < n { n } else { 0 })))
        };
        self.outside.map(|n| lines(n).collect())
    }

    fn tree(&self, head: bool) -> Tree {
        let on = |l: &&Line| if head { l.head } else { l.base };
        let text = self.lines.iter().filter(on).map(|l| format!("{}\n", l.text)).collect();
        let mut tree: Tree = [("a.rs".to_string(), "fn a() {}\n".to_string())].into();
        tree.extend(self.outside().map(|text| (OUTSIDE.into(), text)));
        if head {
            tree.insert("dir/new.rs".into(), "fn new() {}\n".into());
        }
        if !(head && self.deleted) {
            tree.insert(if head { self.path.clone() } else { FILE.into() }, text);
        }
        tree
    }

    /// The line a comment on `a` is on.
    fn at(&self, a: &InlineAnchor) -> Option<usize> {
        assert!(a.path == self.path || (a.to.is_none() && a.from.is_none()), "{a:?} is in {}", self.path);
        let is = |(old, new): &(Option<u32>, Option<u32>)| match a.to {
            Some(_) => *new == a.to,
            None => a.from.is_some() && *old == a.from,
        };
        Some(self.lines[numbers(&self.lines).iter().position(is)?].id)
    }

    fn row(&self, row: &DiffRow) -> Option<usize> {
        let DiffRow::Line { old_no, new_no, text, .. } = row else { return None };
        let from = if new_no.is_none() { *old_no } else { None };
        let id = self.at(&InlineAnchor::line(self.path.clone(), *new_no, from)).expect("the line is there");
        assert_eq!(self.lines.iter().find(|l| l.id == id).unwrap().text, text.whole().as_ref());
        Some(id)
    }

    /// Whether the line chosen is still there for a comment, and its diff has it.
    fn takes(&self, on: Chosen) -> (bool, bool) {
        let there = |l: &Line| l.id == on.line && if on.old { l.base } else { l.head };
        let shown = hunks(&self.lines).iter().flatten().any(|(l, _)| there(l));
        (self.lines.iter().any(there), shown)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Chosen {
    line: usize,
    /// It was chosen as one the pull request removes.
    old: bool,
}

struct Sent {
    draft: u64,
    body: String,
    /// Nothing is in its way: the page is at the host's commit, or waits until it is.
    goes: bool,
    /// The host had it before the last push.
    there: bool,
}

struct Writes<'a> {
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
    fake: Arc<FakeForge>,
    id: u64,
    now: World,
    /// What each commit there was has, and the newest of the base and of the pull request.
    was: HashMap<String, World>,
    tips: [String; 2],
    /// The line each box was opened on, and the words last written in it.
    boxes: BTreeMap<u64, (Chosen, String)>,
    sent: Vec<Sent>,
    /// The line looked up.
    found: Option<Counted>,
    /// It is being opened, or was, and nobody went elsewhere since.
    opened: bool,
    /// How often something was written.
    words: usize,
    /// Nothing is under way.
    still: bool,
    /// Something was pushed since what is under way began.
    passed: bool,
    dir: tempfile::TempDir,
}

impl Writes<'_> {
    fn does<R>(&mut self, f: impl FnOnce(&mut Main, &mut gpui::Window, &mut gpui::Context<Main>) -> R) -> R {
        self.main.update_in(self.cx, |m, window, cx| {
            crate::frames::notify(cx);
            f(m, window, cx)
        })
    }

    fn pushes(&mut self, edits: &[Edit]) {
        edits.iter().for_each(|edit| self.now.edit(edit));
        let merges = edits.iter().any(|e| matches!(e, Edit::Merges(..) | Edit::Outside(_)));
        let [base, head] = self.tips.clone();
        let (base, parents) = match merges {
            true => (Some(("refs/heads/main", base.as_str(), self.now.tree(false))), format!("{head} :1")),
            false => (None, head),
        };
        let all: Vec<_> =
            base.into_iter().chain([("refs/heads/feat", parents.as_str(), self.now.tree(true))]).collect();
        let made = commits(&self.dir.path().join("origin"), &all);
        self.tips[1] = made.last().unwrap().clone();
        if merges {
            self.tips[0] = made[0].clone();
        }
        self.was.insert(self.tips[1].clone(), self.now.clone());
        if !self.still {
            self.passed = true;
            self.sent.iter_mut().for_each(|s| s.goes = false);
        }
    }

    fn acts(&mut self, act: &Act) {
        let (was, tip) = (std::mem::take(&mut self.was), self.tips[1].clone());
        let boxes = self.boxes.clone();
        match act {
            Act::Pushes(_) => {}
            Act::Fetches => {
                git(&self.dir.path().join("here"), &["fetch", "-q"], "");
                self.does(|m, _, cx| m.read_refs(0, vec![], cx));
            }
            Act::Reads(true) => self.does(|m, _, cx| m.refresh_front(cx)),
            Act::Reads(false) => self.does(|m, _, cx| m.reload_detail(cx)),
            Act::LooksUp(true) => {
                self.found = Some(Counted { no: FOUND_AT, of: Text::Disk(self.dir.path().join("here")) });
            }
            Act::LooksUp(false) => {
                let rev = self.does(|m, _, _| page(m).read_at().unwrap().to_string());
                let at = was[&rev].outside.map(|n| FOUND_AT + n as u32);
                self.found = at.map(|no| Counted { no, of: Text::Page(Some(rev)) });
            }
            Act::OpensFound => {
                if let Some(found) = self.found.clone() {
                    self.does(|m, _, cx| m.open_counted(OUTSIDE.into(), Some(found), cx));
                    self.opened = true;
                }
            }
            Act::Browses(on) => self.does(|m, _, cx| m.browse(*on, cx)),
            Act::Opens(at, words) => {
                let opened = self.does(|m, window, cx| {
                    let c = page(m);
                    let now = &was[c.read_at().unwrap()];
                    let lines = |(row, what): (usize, &DiffRow)| {
                        let own = c.row_file[row].is_some_and(|f| c.file_list[f].path.as_ref() == now.path);
                        let DiffRow::Line { new_no, .. } = what else { return None };
                        own.then(|| (row, Chosen { line: now.row(what).unwrap(), old: new_no.is_none() }))
                    };
                    let lines: Vec<_> = c.rows.iter().enumerate().filter_map(lines).collect();
                    let (row, on) = *lines.get(at.checked_rem(lines.len())?)?;
                    let was = m.composer.as_ref().map(|open| (open.draft, open.input.read(cx).text(cx)));
                    m.open_composer(Some(row), window, cx);
                    // A second press on its line closes one with no words.
                    let closes = was.is_some_and(|(was, words)| words.is_empty() && boxes[&was].0 == on);
                    assert_eq!(m.composer.is_none(), closes, "a box is opened");
                    Some((m.composer.as_ref()?.draft, on))
                });
                if let Some((draft, on)) = opened {
                    let (first, _) = self.boxes.entry(draft).or_insert((on, String::new()));
                    assert_eq!(*first, on, "the words over a line come back on it");
                    if *words {
                        self.writes();
                    }
                }
            }
            Act::Writes => self.writes(),
            Act::Sends => {
                let passed = self.passed;
                let sent = self.does(|m, window, cx| {
                    let (draft, body) = (m.composer.as_ref()?.draft, m.composer.as_ref()?.to_send(cx));
                    let read = page(m).read_at() == Some(&tip);
                    let passed = passed || m.reading.rereading.is_some();
                    m.post_comment(window, cx);
                    let goes = read || (!passed && !m.running.held_posts.is_empty());
                    (!body.is_empty()).then_some(Sent { draft, body, goes, there: false })
                });
                self.sent.extend(sent);
            }
        }
        self.was = was;
        if let Act::Pushes(edits) = act {
            self.pushes(edits);
        }
    }

    fn writes(&mut self) {
        self.words += 1;
        let words = format!("said {}", self.words);
        let written = self.does(|m, _, cx| {
            let open = m.composer.as_ref()?;
            let (draft, input) = (open.draft, open.input.clone());
            input.update(cx, |f, cx| f.set_text(&words, cx));
            Some(draft)
        });
        if let Some(draft) = written {
            // One that was sent and is back has other words now.
            self.sent.retain(|s| s.draft != draft);
            self.boxes.get_mut(&draft).expect("a box that was opened").1 = words;
        }
    }

    /// The line that was looked up is the first on the screen, once its file is open.
    fn found_stands(&mut self, said: &str) {
        self.does(|_, _, _| {});
        self.cx.run_until_parked();
        self.does(|m, _, _| {
            let (c, view) = m.reading.front().unwrap();
            let rows = view.showing_rows(0, c).unwrap();
            let is =
                |row: &usize| matches!(&c.rows[*row], DiffRow::Line { text, .. } if text.whole().starts_with(FOUND));
            // Dropped before it was read, or since.
            let Some(at) = rows.iter().position(is) else {
                let there = c.file_list.iter().any(|f| f.path.as_ref() == OUTSIDE);
                return assert!(!there || rows.is_empty(), "{said}: the file that was looked up is in front");
            };
            let code = view.ide.code[0].0.borrow().base_handle.clone();
            let to = (at as f32 * crate::theme::DIFF_ROW_H).min(f32::from(code.max_offset().y));
            assert_eq!(-f32::from(code.offset().y), to, "{said}: it is opened at the line looked up");
        });
    }

    /// The box there is, and its words.
    fn open(&mut self) -> Option<(u64, String)> {
        self.does(|m, _, cx| m.composer.as_ref().map(|open| (open.draft, open.input.read(cx).text(cx))))
    }

    /// What is so at every moment.
    fn right(&mut self, said: &str) {
        let (was, boxes) = (std::mem::take(&mut self.was), std::mem::take(&mut self.boxes));
        self.does(|m, _, _| {
            let c = page(m);
            let now = &was[c.read_at().unwrap()];
            // Each on its line, by the commit it names.
            let stands = |on: &Place, draft: u64, what: &str| {
                let Place::Lines { anchor, head: Some(ReadAt { commit, .. }) } = on else { panic!("{on:?}") };
                let is = was[commit].at(anchor);
                let lost = anchor.to.is_none() && anchor.from.is_none();
                assert!(lost || is == Some(boxes[&draft].0.line), "{said}: {what} at {on:?}: {is:?}");
            };
            if let Some(open) = &m.composer {
                stands(&open.kind.on().unwrap(), open.draft, "the box");
                let over = c.room().into_iter().flat_map(|room| c.rows[..room].iter().rev());
                let line = { over }.find_map(|row| now.row(row));
                let on = boxes[&open.draft].0.line;
                assert!(line.is_none_or(|line| line == on), "{said}: the box on {on} is drawn at {line:?}");
            }
            for d in &c.source.as_ref().unwrap().drafts {
                stands(&d.on, d.id, "a draft");
                let line = c.line_of(&d.on).and_then(|row| now.row(&c.rows[row]));
                let on = boxes[&d.id].0.line;
                assert!(line.is_none_or(|line| line == on), "{said}: words on {on} are drawn at {line:?}");
            }
            for o in &c.browse.outside {
                let text: String = o.lines.iter().map(|l| format!("{l}\n")).collect();
                assert_eq!(text, now.outside().unwrap_or_default(), "{said}: the file beside the diff");
                assert_eq!(o.note.as_deref(), now.outside.is_none().then_some(GONE), "{said}");
            }
            if let Some(repo) = &c.browse.repo {
                let all: BTreeSet<String> = repo.iter().map(|p| p.to_string()).collect();
                assert_eq!(all, now.tree(true).into_keys().collect(), "{said}: the whole repository");
            }
        });
        (self.was, self.boxes) = (was, boxes);
        // Whatever the host has got since the last look, it got at the newest commit.
        for sent in &mut self.sent {
            let posted = posted(&self.fake, self.id, &sent.body);
            assert!(posted.len() < 2, "{said}: {} is sent once", sent.body);
            if let (Some(at), false) = (posted.first(), sent.there) {
                let on = self.boxes[&sent.draft].0.line;
                assert_eq!(self.now.at(at), Some(on), "{said}: {} is on its line", sent.body);
                sent.there = true;
            }
        }
    }

    fn kept(&mut self) -> Vec<Draft> {
        let id = self.id;
        let session = self.does(|m, _, _| m.repos.session(0).unwrap());
        session.drafts().unwrap().load(&Scope::PullRequest(id)).unwrap().unwrap_or_default().drafts
    }

    /// What was sent is on its line or its words are here, once nothing is under way. Where it was sent `just_now` and
    /// is back, somebody is told, in its box or in a notice.
    fn settled(&mut self, just_now: bool, said: &str) {
        let (kept, open) = (self.kept(), self.open());
        let here = |body: &str| {
            kept.iter().any(|d| d.body == body) || open.as_ref().is_some_and(|(_, words)| words == body)
        };
        for sent in std::mem::take(&mut self.sent) {
            let on = self.boxes[&sent.draft].0;
            let posted = posted(&self.fake, self.id, &sent.body);
            let there = self.now.takes(on).0;
            assert!(!posted.is_empty() || here(&sent.body), "{said}: {} is nowhere", sent.body);
            assert!(!sent.goes || !there || !posted.is_empty(), "{said}: {} is sent", sent.body);
            assert!(posted.is_empty() || !here(&sent.body), "{said}: {} is sent, and here", sent.body);
            let in_box = open.as_ref().is_some_and(|(_, words)| *words == sent.body);
            let told = in_box || self.does(|m, _, _| m.notices.toasts.told(NOT_POSTED, |_| ()).is_some());
            assert!(
                !just_now || !posted.is_empty() || told,
                "{said}: {} came back without a word",
                sent.body
            );
        }
        for (_, body) in self.boxes.values().filter(|(_, body)| !body.is_empty()) {
            assert!(here(body) || !posted(&self.fake, self.id, body).is_empty(), "{said}: {body} is nowhere");
        }
    }
}

fn posted(host: &FakeForge, id: u64, body: &str) -> Vec<InlineAnchor> {
    let all = host.comments(id).unwrap().into_iter();
    all.filter(|c| c.body == body).map(|c| c.inline.expect("it is on a line")).collect()
}

fn page(m: &Main) -> &Change {
    let Some(Load::Ready(c)) = m.reading.detail() else { panic!("the page is there") };
    c
}

fn holds(cx: &mut TestAppContext, kind: ProviderKind, acts: &[(Act, Option<usize>)]) {
    cx.update(crate::field::init);
    let (main, cx) = cx.add_window_view(Main::new);
    cx.run_until_parked();
    let dir = tempfile::tempdir().unwrap();
    let now = World::new();
    let origin = dir.path().join("origin");
    git(dir.path(), &["init", "-q", "--bare", "-b", "main", "origin"], "");
    let made = commits(
        &origin,
        &[("refs/heads/main", "", now.tree(false)), ("refs/heads/feat", ":1", now.tree(true))],
    );
    git(dir.path(), &["clone", "-q", "origin", "here"], "");
    let fake = Arc::new(FakeForge::new(kind));
    fake.moves_refs(&origin);
    let id = fake.open_as("ann", "feat", "main");
    let forge: Arc<dyn Forge> = Arc::new(Cached::new(fake.clone()));
    let session = Session::over(Git::open(&dir.path().join("here")).unwrap(), forge).unwrap();
    let mut w = Writes {
        main,
        cx,
        fake,
        id,
        was: [(made[1].clone(), now.clone())].into(),
        now,
        tips: [made[0].clone(), made[1].clone()],
        boxes: BTreeMap::new(),
        sent: Vec::new(),
        found: None,
        opened: false,
        words: 0,
        still: true,
        passed: false,
        dir,
    };
    w.does(|m, _, cx| {
        m.settings = None;
        m.repos.push(Repo { read: Read::held(Load::Ready(Vec::new())), ..Repo::of(Arc::new(session)) });
        m.open_pr(0, id, cx);
    });
    w.cx.run_until_parked();
    w.does(|m, _, _| m.reading.set_pane(Pane::Files));
    let last = [(Act::Reads(true), None)];
    for (n, (act, turns)) in acts.iter().chain(&last).enumerate() {
        let said = format!("{n} of {acts:?}");
        let open = w.open();
        let (from, still) = (w.does(|m, _, _| page(m).read_at().map(str::to_string)), w.still);
        w.acts(act);
        match turns {
            Some(turns) => drop((0..*turns).take_while(|_| w.cx.background_executor.tick()).count()),
            None => w.cx.run_until_parked(),
        }
        w.still = turns.is_none();
        w.passed &= !w.still;
        w.right(&said);
        // A box brings its own line into view.
        w.opened &= !matches!(act, Act::Opens(..) | Act::Writes | Act::Sends);
        if w.still && w.opened {
            w.found_stands(&said);
        }
        if w.still {
            w.settled(still && matches!(act, Act::Sends), &said);
        }
        if w.still && matches!(act, Act::Reads(true)) {
            let read = w.does(|m, _, _| page(m).read_at().map(str::to_string));
            assert_eq!(read.as_ref(), Some(&w.tips[1]), "{said}: the page is read again");
        }
        // A box that was open goes on as long as its line is shown.
        if let (Act::Reads(true), true, true, Some((draft, words))) = (act, still, w.still, open) {
            let shown = w.now.takes(w.boxes[&draft].0).1;
            let now = w.open();
            assert_eq!(now, shown.then_some((draft, words)), "{said}: the box, read again from {from:?}");
        }
    }
}

fn config() -> ProptestConfig {
    ProptestConfig { cases: 24, max_shrink_iters: 100, failure_persistence: None, ..Default::default() }
}

fn on(kind: ProviderKind, mut cases: TestRunner) {
    all(kind, &mut cases, acts());
}

type Acts = Vec<(Act, Option<usize>)>;

fn all(kind: ProviderKind, cases: &mut TestRunner, acts: impl Strategy<Value = Acts>) {
    let held = cases.run(&acts, |acts| {
        super::keyboard::tests::as_the_window(|cx| holds(cx, kind, &acts));
        Ok(())
    });
    held.unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn a_comment_goes_to_the_line_it_was_written_on_at_bitbucket() {
    on(ProviderKind::Bitbucket, TestRunner::new(config()));
}

#[test]
fn a_comment_goes_to_the_line_it_was_written_on_at_github() {
    on(ProviderKind::GitHub, TestRunner::new(config()));
}

#[test]
fn a_comment_goes_to_the_line_it_was_written_on_at_gitlab() {
    on(ProviderKind::GitLab, TestRunner::new(config()));
}

#[test]
fn a_line_that_is_looked_up_is_opened_wherever_it_stands_by_then() {
    all(ProviderKind::Bitbucket, &mut TestRunner::new(config()), look_ups());
}

/// Its line goes with the push it waited for, so there is no box to say so in.
#[test]
fn a_comment_that_is_refused_and_has_no_line_left_is_told_of() {
    let acts = [Act::Opens(0, true), Act::Pushes(vec![Edit::Deletes]), Act::Fetches, Act::Sends];
    let acts = acts.map(|act| (act, None));
    super::keyboard::tests::as_the_window(|cx| holds(cx, ProviderKind::GitHub, &acts));
}

/// The second refresh meets the read of the first, which was asked for before the push.
#[test]
fn a_refresh_after_a_push_shows_that_push() {
    let push = vec![Edit::Merges(180, 8), Edit::Adds(0, 1)];
    for turns in 0..12 {
        for pushed in [0, 3, 9] {
            let acts = [(Act::Reads(true), Some(turns)), (Act::Pushes(push.clone()), Some(pushed))];
            super::keyboard::tests::as_the_window(|cx| holds(cx, ProviderKind::GitLab, &acts));
        }
    }
}
