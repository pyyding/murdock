//! A made-up history with tags, for the laws of `tags`: commits a person made or a host did, by every way a pull
//! request can merge, and beside each commit the pull requests that brought it.

#![allow(dead_code)] // Each law reads of a history what it needs.

use murdock_core::forge::fake::opens;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::process::{Command, Stdio};

use murdock_core::forge::kept::Merged;
use murdock_core::forge::{CreatePr, Forge, PrState, ProviderKind, PullRequest, fake::FakeForge};
use murdock_core::git::Git;
use proptest::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Way {
    Merge,
    Squash,
    Rebase,
    Forward,
    /// Squashed, and that merged (GitLab).
    Joined,
    /// By hand: no pull request.
    Hand,
}

#[derive(Debug, Clone, Copy)]
pub enum Step {
    /// A commit right on a line.
    Direct {
        line: u8,
    },
    /// A line of its own, off another, with so many commits.
    Branch {
        off: u8,
        commits: u8,
    },
    /// Another line merged into this one, as a branch catches up.
    CatchUp {
        line: u8,
        with: u8,
    },
    /// `known`: the host was asked about the time it merged.
    Merge {
        line: u8,
        into: u8,
        way: Way,
        known: bool,
    },
    Tag {
        line: u8,
        back: u8,
        name: u8,
    },
}

pub fn steps() -> impl Strategy<Value = Vec<Step>> {
    let way = prop::sample::select(vec![
        Way::Merge,
        Way::Merge,
        Way::Squash,
        Way::Rebase,
        Way::Forward,
        Way::Joined,
        Way::Hand,
    ]);
    let step = prop_oneof![
        2 => any::<u8>().prop_map(|line| Step::Direct { line }),
        3 => (any::<u8>(), 1..4u8).prop_map(|(off, commits)| Step::Branch { off, commits }),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(line, with)| Step::CatchUp { line, with }),
        4 => (any::<u8>(), any::<u8>(), way, prop::bool::weighted(0.8))
            .prop_map(|(line, into, way, known)| Step::Merge { line, into, way, known }),
        3 => (any::<u8>(), 0..3u8, 0..20u8).prop_map(|(line, back, name)| Step::Tag { line, back, name }),
    ];
    prop::collection::vec(step, 4..24)
}

pub struct Made {
    pub on: Vec<usize>,
    who: usize,
    at: usize,
    /// The pull requests that brought it, by number: as one of its commits or as what it landed as.
    pub by: BTreeSet<u64>,
}

pub struct World {
    _dir: tempfile::TempDir,
    pub git: Git,
    pub commits: Vec<Made>,
    pub ids: Vec<String>,
    /// Each name with its commit.
    pub tags: BTreeMap<String, usize>,
    /// The last commit of each line, trunk first.
    pub lines: Vec<usize>,
    /// What the host says of those it was asked about.
    pub merged: Merged,
    /// What each of them landed as.
    pub landed: BTreeMap<u64, usize>,
}

pub fn name(n: u8) -> String {
    let nth = n / 5;
    match n % 5 {
        0 => format!("v1.{nth}.0"),
        1 => format!("api-v1.{nth}.0"),
        2 => format!("v1.{nth}.0-rc{nth}"),
        3 => ["prod", "before-redis", "Ada", "x"][nth as usize].into(),
        _ => format!("2026-0{}", nth + 1),
    }
}

/// One that is being made.
#[derive(Default)]
struct Draft {
    commits: Vec<Made>,
    lines: Vec<usize>,
    tags: BTreeMap<String, usize>,
    prs: Vec<Merge>,
    landed: BTreeMap<u64, usize>,
    /// The step it is at, which is the time.
    now: usize,
}

struct Merge {
    head: usize,
    /// As the host names it, and the merge over that where it squashed first.
    commit: usize,
    joined: Option<usize>,
    known: bool,
}

impl Draft {
    fn commit(&mut self, on: &[usize], who: Option<usize>) -> usize {
        let who = who.unwrap_or(self.commits.len());
        self.commits.push(Made { on: on.to_vec(), who, at: self.now, by: BTreeSet::new() });
        self.commits.len() - 1
    }

    fn line(&self, n: u8) -> usize {
        n as usize % self.lines.len()
    }

    fn step(&mut self, step: Step) {
        self.now += 1;
        match step {
            Step::Direct { line } => {
                let line = self.line(line);
                self.lines[line] = self.commit(&[self.lines[line]], None);
            }
            Step::Branch { off, commits } => {
                let off = self.lines[self.line(off)];
                let tip = (0..commits).fold(off, |tip, _| self.commit(&[tip], None));
                self.lines.push(tip);
            }
            Step::CatchUp { line, with } => {
                let (line, with) = (self.line(line), self.line(with));
                let (at, with) = (self.lines[line], self.lines[with]);
                if line != 0 && !under(&self.commits, at).contains(&with) {
                    self.lines[line] = self.commit(&[at, with], None);
                }
            }
            Step::Merge { line, into, way, known } => self.merge(line, into, way, known),
            Step::Tag { line, back, name: called } => {
                let first = |at: usize| self.commits[at].on.first().copied().unwrap_or(at);
                let at = (0..back).fold(self.lines[self.line(line)], |at, _| first(at));
                self.tags.insert(name(called), at);
            }
        }
    }

    fn merge(&mut self, line: u8, into: u8, way: Way, known: bool) {
        let (line, into) = (self.line(line), self.line(into));
        let (head, was) = (self.lines[line], self.lines[into]);
        let (has, had) = (under(&self.commits, head), under(&self.commits, was));
        let own: Vec<usize> = has.difference(&had).copied().collect();
        // A rebase leaves out the merges.
        let plain: Vec<usize> = own.iter().copied().filter(|c| self.commits[*c].on.len() < 2).collect();
        let cannot = match way {
            Way::Rebase => plain.is_empty(),
            Way::Forward => !has.contains(&was),
            _ => false,
        };
        if line == 0 || own.is_empty() || cannot {
            return;
        }
        let first = self.commits.len();
        let (commit, joined) = match way {
            Way::Merge | Way::Hand => (self.commit(&[was, head], None), None),
            Way::Squash => (self.commit(&[was], None), None),
            Way::Joined => {
                let one = self.commit(&[was], None);
                (one, Some(self.commit(&[was, one], None)))
            }
            Way::Rebase => {
                let copy = |tip, own: &usize| self.commit(&[tip], Some(self.commits[*own].who));
                (plain.iter().fold(was, copy), None)
            }
            Way::Forward => (head, None),
        };
        self.lines[into] = joined.unwrap_or(commit);
        if way == Way::Hand {
            return;
        }
        self.prs.push(Merge { head, commit, joined, known });
        let id = self.prs.len() as u64;
        for brought in own.into_iter().chain(first..self.commits.len()) {
            self.commits[brought].by.insert(id);
        }
        self.landed.insert(id, commit);
    }
}

fn under(commits: &[Made], from: usize) -> BTreeSet<usize> {
    let (mut seen, mut todo) = (BTreeSet::new(), vec![from]);
    while let Some(at) = todo.pop() {
        if seen.insert(at) {
            todo.extend(&commits[at].on);
        }
    }
    seen
}

impl World {
    pub fn new(steps: &[Step]) -> Self {
        let mut made = Draft::default();
        let root = made.commit(&[], None);
        made.lines.push(root);
        steps.iter().for_each(|step| made.step(*step));
        let dir = tempfile::tempdir().unwrap();
        let ids = write(dir.path(), &made);
        let forge = FakeForge::new(ProviderKind::GitLab);
        let pr = |(at, merge): (usize, &Merge)| {
            let ask = CreatePr { title: format!("Change {}", at + 1), ..opens(&format!("b{at}"), "main") };
            PullRequest {
                id: at as u64 + 1,
                state: PrState::Merged,
                source_commit: Some(ids[merge.head].clone()),
                merge_commit: Some(ids[merge.commit].clone()),
                joined_by: merge.joined.map(|at| ids[at].clone()),
                ..forge.create_pr(&ask).unwrap()
            }
        };
        let prs = made.prs.iter().enumerate().filter(|(_, m)| m.known).map(pr).collect();
        Self {
            git: Git::open(dir.path()).unwrap(),
            _dir: dir,
            commits: made.commits,
            ids,
            tags: made.tags,
            lines: made.lines,
            merged: Merged { prs, since: String::new() },
            landed: made.landed,
        }
    }

    pub fn under(&self, from: usize) -> BTreeSet<usize> {
        under(&self.commits, from)
    }
}

/// The repository, made by one git: some hundred cases would take thousands.
fn write(root: &std::path::Path, made: &Draft) -> Vec<String> {
    let git = |words: &[&str]| {
        let mut git = Command::new("git");
        git.arg("-C").arg(root).args(words);
        git
    };
    assert!(git(&["init", "-q", "-b", "main"]).status().unwrap().success());
    let mut told = String::new();
    for (n, c) in made.commits.iter().enumerate() {
        let at = |step: usize| 1_790_000_000 + step * 1000;
        writeln!(told, "commit refs/heads/made\nmark :{}", n + 1).unwrap();
        writeln!(told, "author P <p@example.com> {} +0000", 1_780_000_000 + c.who).unwrap();
        writeln!(told, "committer H <h@example.com> {} +0000", at(c.at)).unwrap();
        let title = format!("Commit {}", c.who);
        writeln!(told, "data {}\n{title}", title.len()).unwrap();
        for (nth, on) in c.on.iter().enumerate() {
            writeln!(told, "{} :{}", if nth == 0 { "from" } else { "merge" }, on + 1).unwrap();
        }
        writeln!(told).unwrap();
    }
    writeln!(told, "reset refs/heads/main\nfrom :{}\n", made.lines[0] + 1).unwrap();
    for (nth, (name, at)) in made.tags.iter().enumerate() {
        // Every other one with a message, which is a thing of its own over the commit.
        match nth % 2 {
            0 => writeln!(told, "reset refs/tags/{name}\nfrom :{}\n", at + 1).unwrap(),
            _ => writeln!(
                told,
                "tag {name}\nfrom :{}\ntagger T <t@example.com> 1800000000 +0000\ndata 1\nT",
                at + 1
            )
            .unwrap(),
        }
    }
    let marks = root.join("marks");
    let mut import = git(&["fast-import", "--quiet", "--force"]);
    import.arg(format!("--export-marks={}", marks.display()));
    let mut import = import.stdin(Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(&mut import.stdin.take().unwrap(), told.as_bytes()).unwrap();
    assert!(import.wait().unwrap().success());
    let marks = std::fs::read_to_string(marks).unwrap();
    let mut ids = vec![String::new(); made.commits.len()];
    for (mark, id) in marks.lines().filter_map(|line| line.strip_prefix(':')?.split_once(' ')) {
        let mark: usize = mark.parse().unwrap();
        ids[mark - 1] = id.into();
    }
    ids
}
