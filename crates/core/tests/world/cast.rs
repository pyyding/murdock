//! Who else is about, what they do and when, and what lies in the clone from before.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, MergeRequest, MergeStrategy, PrState, Reviewer};
use murdock_core::git::fault::{Fate, during};
use murdock_core::stack::{Store, track};
use proptest::prelude::*;
use proptest::sample::Index;

use super::super::support::*;
use super::World;
use super::history::History;
use super::operation::Operation;
use super::pulls::Racing;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Who {
    Teammate,
    Bot,
    /// The host by itself, or somebody on its page.
    Host,
    /// Me, in another clone or on the phone: nothing here is told.
    MeElsewhere,
    /// An agent in a worktree of this clone.
    Agent,
}

/// Whoever [`Does::TakesOver`].
pub const TAKES_OVER: &str = "rowan";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Does {
    PushesTrunk,
    Pushes,
    TakesOff,
    Deletes,
    /// "Update branch" on the host's page: trunk is merged into it there.
    TakesTrunkIn,
    Retargets,
    /// The same, onto another branch where it can and not onto trunk.
    RetargetsAside,
    Declines,
    OpensOnto,
    CommitsHere,
    /// A commit goes on it that is never fetched here, then its pull request merges and the host deletes it.
    PushesAndMerges,
    /// They push over it on origin, so that what it had is gone there, then its pull request merges and the host deletes
    /// it.
    PushesAwayAndMerges,
    /// On the host's page: its pull request and those above it, each into the one under it, the highest first.
    MergesFromTheTop,
    /// It merges, and a teammate pushes the branch it went into back past that.
    MergesAndIsTakenOff,
    /// They push over it on origin with a commit of their own, so that what it had is gone there. Its pull request stays.
    Replaces,
    /// I drop its newest commit here with plain git, and send nothing. Not where a checkout is on it.
    DropsHere,
    /// The same, and I make it again with another message.
    RewordsHere,
    /// Mine is declined and theirs opened from the same branch, at the very same commit.
    TakesOver,
    /// Into a draft, or out of it.
    Drafts,
    /// Its title and its description.
    Rewords,
    AsksSomebody,
    /// Every comment of its pull request.
    EditsComments,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum When {
    BeforePlan,
    BeforePress,
    /// Just before this call of that name to the host, counted from the press.
    Call(&'static str, usize),
    /// Just before this git step of the press that changes something.
    Step(usize),
    /// Before the clean-up that follows on what was pressed.
    BeforeClean,
    BeforeAgain,
}

#[derive(Debug, Clone, Copy)]
pub struct Move {
    pub who: Who,
    pub does: Does,
    pub of: Index,
    pub when: When,
}

#[derive(Debug, Clone, Copy)]
pub enum Clutter {
    /// Files git does not track, of no name a branch has.
    Untracked,
    /// A branch checked out in a linked worktree.
    Worktree(Index),
    /// The checkout is on a branch nobody tracks, whose commit is nowhere else.
    Scratch,
    /// Merged on the host days ago, with one of mine on it.
    OldMerged,
    /// The record of a branch deleted here by hand.
    OldRecord,
    /// A rebase of another branch that stopped halfway.
    HalfRebase,
}

#[derive(Debug, Clone, Default)]
pub struct Cast {
    pub clutter: Vec<Clutter>,
    pub moves: Vec<Move>,
}

/// Quiet in a quarter of the cases, so that each law also meets the shapes it draws by itself.
pub fn cast() -> impl Strategy<Value = Cast> {
    let clutter = prop_oneof![
        2 => Just(Clutter::Untracked),
        2 => any::<Index>().prop_map(Clutter::Worktree),
        2 => Just(Clutter::Scratch),
        2 => Just(Clutter::OldMerged),
        1 => Just(Clutter::OldRecord),
        1 => Just(Clutter::HalfRebase),
    ];
    let act = prop::sample::select(vec![
        (Who::Teammate, Does::PushesTrunk),
        (Who::Bot, Does::PushesTrunk),
        (Who::Teammate, Does::Pushes),
        (Who::Bot, Does::Pushes),
        (Who::MeElsewhere, Does::Pushes),
        (Who::Teammate, Does::TakesOff),
        (Who::Teammate, Does::Deletes),
        (Who::MeElsewhere, Does::Deletes),
        (Who::Host, Does::TakesTrunkIn),
        (Who::Host, Does::Retargets),
        (Who::MeElsewhere, Does::Declines),
        (Who::Teammate, Does::OpensOnto),
        (Who::Agent, Does::CommitsHere),
        (Who::Teammate, Does::PushesAndMerges),
        (Who::Host, Does::MergesFromTheTop),
        (Who::Teammate, Does::MergesAndIsTakenOff),
    ]);
    let call =
        prop::sample::select(vec!["list_open_prs", "get_pr", "prs_for_branches", "update_pr_destination"]);
    let when = prop_oneof![
        3 => Just(When::BeforePlan),
        2 => Just(When::BeforePress),
        2 => (call, 1..4usize).prop_map(|(c, n)| When::Call(c, n)),
        2 => (0..8usize).prop_map(When::Step),
        1 => Just(When::BeforeClean),
        1 => Just(When::BeforeAgain),
    ];
    let moves = (act, any::<Index>(), when).prop_map(|((who, does), of, when)| Move { who, does, of, when });
    let loud = (prop::collection::vec(clutter, 0..=2), prop::collection::vec(moves, 1..=2))
        .prop_map(|(clutter, moves)| Cast { clutter, moves });
    let drawn = prop_oneof![1 => Just(Cast::default()), 3 => loud];
    // Drawn last, so that the seeds kept from before this act was there draw what they did.
    (drawn, any::<bool>()).prop_map(|(mut cast, pushes_away)| {
        let merges = cast.moves.iter_mut().filter(|m| pushes_away && m.does == Does::PushesAndMerges);
        merges.for_each(|m| m.does = Does::PushesAwayAndMerges);
        cast
    })
}

/// Somebody at a pull request on the host's page, not at its commits. For a law to draw last.
pub fn at_the_host() -> impl Strategy<Value = Option<Move>> {
    let act = prop::sample::select(vec![
        (Who::Teammate, Does::TakesOver),
        (Who::Teammate, Does::Drafts),
        (Who::Teammate, Does::Rewords),
        (Who::Teammate, Does::AsksSomebody),
        (Who::Host, Does::Retargets),
    ]);
    let call = prop::sample::select(vec![
        "list_open_prs",
        "get_pr",
        "create_pr",
        "update_pr_destination",
        "decline",
    ]);
    let when = prop_oneof![
        1 => Just(When::BeforePlan),
        3 => Just(When::BeforePress),
        2 => (call, 1..4usize).prop_map(|(c, n)| When::Call(c, n)),
        2 => (0..8usize).prop_map(When::Step),
    ];
    let one = (act, any::<Index>(), when).prop_map(|((who, does), of, when)| Move { who, does, of, when });
    prop::option::weighted(0.4, one)
}

type Act = (Who, Does);

/// Somebody at the very pull request that `op` writes to, between what a person sees of it and the write, by what that
/// write rests on. `None` where it writes to none.
pub fn at_it(op: Operation) -> Option<(&'static [Act], &'static [When])> {
    use Operation::*;
    const MATE: Who = Who::Teammate;
    const PUSHES: Act = (MATE, Does::Pushes);
    const TAKES_OVER: Act = (MATE, Does::TakesOver);
    const RETARGETS: Act = (Who::Host, Does::Retargets);
    const ASIDE: Act = (Who::Host, Does::RetargetsAside);
    const ASKS: Act = (MATE, Does::AsksSomebody);
    const REWORDS: Act = (MATE, Does::Rewords);
    const DRAFTS: Act = (MATE, Does::Drafts);
    const SEEN: &[When] = &[When::BeforePress];
    const PLANNED: &[When] = &[When::BeforePlan, When::BeforePress];
    const PUSHED: &[When] = &[When::BeforePress, When::Step(0), When::Call("list_open_prs", 1)];
    // After the look that a push begins with, and what its plan had held to that.
    const SENT: &[When] = &[When::BeforePress, When::Step(1), When::Step(2)];
    const REOPENED: &[When] =
        &[When::Call("create_pr", 1), When::Call("comments", 1), When::Call("get_pr", 3), When::BeforePress];
    const TOLD: &[When] = &[
        When::BeforePress,
        When::Step(0),
        When::Call("list_open_prs", 1),
        When::Call("get_pr", 2),
        When::Call("get_pr", 3),
    ];
    Some(match op {
        PushOver | Undo => (&[TAKES_OVER, TAKES_OVER, PUSHES], PLANNED),
        PushBranch => (&[TAKES_OVER, TAKES_OVER, PUSHES], PUSHED),
        Retarget => (&[ASIDE, ASIDE, TAKES_OVER], PUSHED),
        PushUpTo => (&[RETARGETS, RETARGETS, RETARGETS, TAKES_OVER], SENT),
        PushStack | PushNamed | PushAll => (&[RETARGETS, TAKES_OVER], PUSHED),
        PutOn | Fold => (&[RETARGETS, TAKES_OVER, PUSHES], PUSHED),
        Rename => (&[REWORDS, DRAFTS, ASKS, PUSHES], REOPENED),
        Decline | DeclineStack => (&[PUSHES, PUSHES, RETARGETS, RETARGETS, TAKES_OVER], TOLD),
        Ready => (&[PUSHES, RETARGETS, ASKS], SEEN),
        EditComment => (&[(Who::MeElsewhere, Does::EditsComments)], SEEN),
        MergeOne | MergeStack | Schedule => (&[PUSHES, RETARGETS], TOLD),
        _ => return None,
    })
}

/// How often somebody did something, in all the cases of this program.
pub(super) static ACTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// What came of the moves so far.
#[derive(Debug, Default)]
pub(super) struct Acts {
    /// The branches they were about. What a law says of these and their kin is not decided by its shape.
    pub about: BTreeSet<String>,
    pub trunk: bool,
    pub retargeted: bool,
    pub declined: bool,
    /// Something was done since the press began.
    pub late: bool,
    pressed: bool,
}

/// Whoever acts, also from inside a call to the host.
#[derive(Clone)]
struct Actor {
    origin: PathBuf,
    work: PathBuf,
    forge: Arc<FakeForge>,
    names: Vec<String>,
    acts: Arc<Mutex<Acts>>,
    history: Arc<Mutex<History>>,
}

impl Actor {
    fn acts(&self, n: usize, m: Move) {
        let racing = matches!(m.when, When::Call("update_pr_destination" | "decline", _));
        self.acts_as(n, m, if racing { Racing::Host } else { Racing::No });
    }

    fn acts_as(&self, n: usize, m: Move, racing: Racing) {
        self.history.lock().unwrap().ours();
        self.does(n, m);
        self.history.lock().unwrap().theirs_as(racing);
    }

    fn does(&self, n: usize, m: Move) {
        let there = tips(&self.origin);
        let names: Vec<&String> = self.names.iter().filter(|b| there.contains_key(*b)).collect();
        let b = match m.does {
            Does::PushesTrunk => "main".to_string(),
            _ if names.is_empty() => return,
            _ => m.of.get(&names).to_string(),
        };
        let at = there[&b].clone();
        let mut open = self.forge.all_now().into_iter();
        let open = open.rfind(|p| p.is_of(&b) && !p.from_fork && p.state == PrState::Open);
        match m.does {
            Does::PushesTrunk | Does::Pushes => signs_on(&self.origin, &b, &format!("theirs-{n}"), m.who),
            Does::TakesOff => {
                if git_ok(&self.origin, &["merge-base", "--is-ancestor", &at, "main"]) {
                    return;
                }
                // A merge of ours may delete it meanwhile, as a sync reads from two threads.
                let (head, to) = (format!("refs/heads/{b}"), format!("{at}^"));
                if !git_ok(&self.origin, &["update-ref", &head, &to, &at]) {
                    return;
                }
            }
            Does::Deletes => drop(sh(&self.origin, &["update-ref", "-d", &format!("refs/heads/{b}")])),
            Does::TakesTrunkIn => {
                let tree = std::process::Command::new("git")
                    .arg("-C")
                    .arg(&self.origin)
                    .args(["merge-tree", "--write-tree", &b, "main"])
                    .output()
                    .unwrap();
                if !tree.status.success()
                    || git_ok(&self.origin, &["merge-base", "--is-ancestor", "main", &b])
                {
                    return;
                }
                let tree = String::from_utf8_lossy(&tree.stdout).trim().to_string();
                let made =
                    sh(&self.origin, &["commit-tree", &tree, "-p", &b, "-p", "main", "-m", "Merge main"]);
                sh(&self.origin, &["update-ref", &format!("refs/heads/{b}"), &made]);
            }
            Does::Retargets | Does::RetargetsAside => {
                // The fake finds it by the name of its branch, which a stranger's may have too.
                let Some(pr) = open
                    .filter(|_| !self.forge.all_now().iter().any(|p| p.source_branch == b && p.from_fork))
                else {
                    return;
                };
                let onto = ["main".to_string()].into_iter().chain(self.names.iter().cloned());
                let mut onto =
                    onto.filter(|to| *to != pr.destination_branch && *to != b && there.contains_key(to));
                let to = if m.does == Does::Retargets { onto.next() } else { onto.next_back() };
                let Some(to) = to else { return };
                self.forge.set_destination(&b, &to);
                self.acts.lock().unwrap().retargeted = true;
            }
            Does::Declines => {
                if open.is_none() {
                    return;
                }
                self.forge.set_state(&b, PrState::Declined);
                self.acts.lock().unwrap().declined = true;
            }
            Does::TakesOver => {
                let Some(pr) = open.filter(|p| p.author_is_me) else { return };
                self.forge.edits(pr.id, |p| p.state = PrState::Declined);
                let id = self.forge.open_as(TAKES_OVER, &b, &pr.destination_branch);
                self.forge.set_head(id, murdock_core::git::twelve(&at));
                self.acts.lock().unwrap().declined = true;
            }
            Does::Drafts | Does::Rewords | Does::AsksSomebody => {
                let Some(pr) = open else { return };
                self.forge.edits(pr.id, |p| match m.does {
                    Does::Drafts => p.draft = !p.draft,
                    Does::Rewords => {
                        p.title = format!("Not yet {n}");
                        p.description_raw = Some(format!("Theirs {n}"));
                    }
                    _ => p.reviewers.push(Reviewer {
                        id: Some("t1".into()),
                        name: "Teammate One".into(),
                        approved: false,
                        changes_requested: false,
                        asked_again: false,
                        is_me: false,
                        avatar: None,
                    }),
                });
            }
            Does::EditsComments => {
                let Some(pr) = open else { return };
                let all = self.forge.comments_of(pr.id);
                all.iter().for_each(|c| self.forge.edits_comment(c.id, &format!("Better {n}")));
            }
            Does::OpensOnto => {
                let name = format!("carols-{n}");
                sh(&self.origin, &["branch", &name, &b]);
                signs_on(&self.origin, &name, &format!("on-{b}-{n}"), m.who);
                self.forge.open_as("carol", &name, &b);
            }
            Does::CommitsHere => {
                let at = self.work.with_file_name(format!("agent-{n}"));
                if !git_ok(&self.work, &["worktree", "add", "-q", at.to_str().unwrap(), &b]) {
                    return;
                }
                adds(&at, &format!("agents-{n}"));
            }
            Does::PushesAndMerges | Does::PushesAwayAndMerges => {
                let Some(pr) = open else { return };
                if m.does == Does::PushesAwayAndMerges {
                    let Some(to) = there.get(&pr.destination_branch) else { return };
                    let base = sh(&self.origin, &["merge-base", to, &b]);
                    sh(&self.origin, &["update-ref", &format!("refs/heads/{b}"), &base]);
                }
                signs_on(&self.origin, &b, &format!("theirs-{n}"), m.who);
                self.merges(&b);
            }
            Does::MergesAndIsTakenOff => {
                let Some(to) = open.map(|p| p.destination_branch) else { return };
                let Some(was) = there.get(&to) else { return };
                self.merges(&b);
                // Not where that is gone too.
                if tips(&self.origin).get(&to).is_none_or(|made| made == was) {
                    return;
                }
                sh(&self.origin, &["update-ref", &format!("refs/heads/{to}"), was]);
            }
            Does::Replaces => {
                let Some(to) = open.and_then(|p| there.get(&p.destination_branch).cloned()) else { return };
                let base = sh(&self.origin, &["merge-base", &to, &b]);
                sh(&self.origin, &["update-ref", &format!("refs/heads/{b}"), &base]);
                signs_on(&self.origin, &b, &format!("theirs-{n}"), m.who);
            }
            Does::DropsHere | Does::RewordsHere => {
                if !tips(&self.work).contains_key(&b)
                    || sh(&self.work, &["worktree", "list"]).contains(&format!("[{b}]"))
                    || git_ok(&self.work, &["merge-base", "--is-ancestor", &b, "main"])
                {
                    return;
                }
                let mut to = format!("{b}^");
                if m.does == Does::RewordsHere {
                    let tree = format!("{b}^{{tree}}");
                    to = sh(&self.work, &["commit-tree", &tree, "-p", &to, "-m", &format!("reworded-{n}")]);
                }
                // Git refuses them while the press holds that branch.
                if !git_ok(&self.work, &["update-ref", &format!("refs/heads/{b}"), &to]) {
                    return;
                }
            }
            Does::MergesFromTheTop => {
                let mut all = vec![b.clone()];
                while let Some(up) = self.goes_to(all.last().expect("one at least")) {
                    if all.contains(&up) {
                        break;
                    }
                    all.push(up);
                }
                if open.is_none() {
                    return;
                }
                all.iter().rev().for_each(|b| self.merges(b));
                let mut acts = self.acts.lock().unwrap();
                acts.about.extend(all.iter().cloned());
                acts.trunk |= !tips(&self.origin).contains_key(&b);
            }
        }
        ACTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut acts = self.acts.lock().unwrap();
        acts.late |= acts.pressed;
        if m.does == Does::PushesTrunk {
            acts.trunk = true;
        } else {
            acts.about.insert(b);
        }
    }
}

impl Actor {
    /// The branch whose open pull request goes to `b`.
    fn goes_to(&self, b: &str) -> Option<String> {
        let all = self.forge.all_now().into_iter();
        let mut to = all.filter(|p| p.state == PrState::Open && !p.from_fork && p.destination_branch == b);
        to.find(|p| self.names.contains(&p.source_branch)).map(|p| p.source_branch)
    }

    /// The host squashes what origin has of `b` into where its pull request goes, and deletes it.
    fn merges(&self, b: &str) {
        let Some(head) = tips(&self.origin).remove(b) else { return };
        let mut all = self.forge.all_now().into_iter();
        let Some(pr) = all.rfind(|p| p.is_of(b) && !p.from_fork && p.state == PrState::Open) else { return };
        let how = MergeRequest {
            strategy: MergeStrategy::Squash,
            head: Some(head),
            close_source_branch: true,
            ..Default::default()
        };
        // One that conflicts there, or whose branch the law made otherwise, is not merged on its page either.
        if self.forge.merge(pr.id, &how).is_err() {
            return;
        }
        let mut acts = self.acts.lock().unwrap();
        let to = pr.destination_branch;
        acts.trunk |= to == "main";
        acts.about.extend([b.to_string(), to]);
    }
}

/// Puts a commit with a file of its own on `branch` at origin, signed by `who`.
fn signs_on(origin: &Path, branch: &str, name: &str, who: Who) {
    let at = origin.with_file_name(format!("puts-{name}"));
    sh(origin, &["worktree", "add", "-q", "--detach", at.to_str().unwrap(), branch]);
    std::fs::write(at.join(name), name).unwrap();
    sh(&at, &["add", name]);
    let signs = match who {
        Who::Bot => ["-c", "user.name=bot", "-c", "user.email=bot@example.com"],
        Who::MeElsewhere => ["-c", "user.name=Test", "-c", "user.email=test@example.com"],
        _ => CARLA,
    };
    sh(&at, &[&signs[..], &["commit", "-q", "-m", name]].concat());
    let made = sh(&at, &["rev-parse", "HEAD"]);
    sh(origin, &["worktree", "remove", "--force", at.to_str().unwrap()]);
    sh(origin, &["update-ref", &format!("refs/heads/{branch}"), &made]);
}

/// What was laid about, to be found as it lay.
#[derive(Debug, Default)]
pub(super) struct Laid {
    pub untracked: bool,
    /// The branch the checkout is on, and its commit.
    pub scratch: Option<String>,
    pub worktrees: Vec<(PathBuf, String)>,
}

pub struct Scene<'a> {
    pub(super) w: &'a World,
    pub(super) laid: Laid,
    cast: Cast,
    actor: Actor,
    held: BTreeSet<String>,
}

impl Cast {
    /// Lays the clutter about in `w`. `names`: the law's branches, which the moves are about.
    pub fn on<'a>(&self, w: &'a World, names: &[String]) -> Scene<'a> {
        let actor = Actor {
            origin: w.origin.clone(),
            work: w.work.clone(),
            forge: w.forge.clone(),
            names: names.to_vec(),
            acts: Arc::default(),
            history: Arc::new(Mutex::new(History::new(&w.work, &w.origin, w.forge.clone(), names))),
        };
        let mut scene = Scene { w, laid: Laid::default(), cast: self.clone(), actor, held: BTreeSet::new() };
        for (i, c) in self.clutter.iter().enumerate() {
            scene.lays(i, *c, names);
        }
        scene.history().begins();
        scene
    }
}

impl Scene<'_> {
    fn lays(&mut self, i: usize, c: Clutter, names: &[String]) {
        let World { work, origin, git, forge, .. } = self.w;
        let is_new = |b: &str| !git.branch_exists(b);
        match c {
            Clutter::Untracked => {
                std::fs::create_dir_all(work.join("notes")).unwrap();
                std::fs::write(work.join("notes/mine.txt"), "mine\n").unwrap();
                self.laid.untracked = true;
            }
            Clutter::Worktree(of) if !names.is_empty() => {
                let (b, at) = (of.get(names).clone(), work.with_file_name(format!("linked-{i}")));
                if git.branch_exists(&b) && git_ok(work, &["worktree", "add", "-q", at.to_str().unwrap(), &b])
                {
                    self.held.insert(b.clone());
                    self.laid.worktrees.push((at, b));
                }
            }
            // Not where the law has a branch of its own checked out.
            Clutter::Scratch if is_new("scratch") && git.current_branch().is_ok_and(|b| b == "main") => {
                sh(work, &["checkout", "-q", "-b", "scratch", "main"]);
                adds(work, "scratch");
                self.laid.scratch = Some(sh(work, &["rev-parse", "scratch"]));
            }
            Clutter::OldMerged if is_new("old") => {
                let was = sh(work, &["rev-parse", "--abbrev-ref", "HEAD"]);
                for (b, on) in [("old", "main"), ("on-old", "old")] {
                    sh(work, &["checkout", "-q", "-b", b, on]);
                    adds(work, b);
                    track(git, b, on).unwrap();
                    sh(work, &["push", "-q", "origin", b]);
                    forge.create_pr(&opens(b, on)).unwrap();
                    forge.set_source_commit(b, &sh(work, &["rev-parse", b]));
                }
                sh(work, &["checkout", "-q", &was]);
                let head = Some(sh(origin, &["rev-parse", "old"]));
                // Where a build has to be done first, it was.
                (0..5).for_each(|_| drop(forge.builds(forge.pr("old").id)));
                let how = MergeRequest { strategy: MergeStrategy::Squash, head, ..Default::default() };
                forge.merge(forge.pr("old").id, &how).unwrap();
            }
            Clutter::OldRecord if is_new("ghost") => {
                sh(work, &["branch", "ghost", "main"]);
                track(git, "ghost", "main").unwrap();
                sh(work, &["branch", "-q", "-D", "ghost"]);
            }
            _ => {}
        }
    }

    /// A rebase that stopped halfway, where the cast has one: `press` refuses and changes nothing until it is given up.
    pub fn half_done<T>(&self, press: impl Fn() -> anyhow::Result<T>) -> Result<(), TestCaseError> {
        if !self.cast.clutter.iter().any(|c| matches!(c, Clutter::HalfRebase)) {
            return Ok(());
        }
        let work = &self.w.work;
        let was = sh(work, &["rev-parse", "--abbrev-ref", "HEAD"]);
        for (b, says) in [("half-a", "one"), ("half-b", "other")] {
            sh(work, &["checkout", "-q", "-b", b, "main"]);
            commit(work, "half.txt", says, b);
        }
        begin(work, &["rebase", "half-a"]);
        let all = || (heads(work), heads(&self.w.origin));
        let before = all();
        let said = press().err().map(|e| format!("{e:#}")).unwrap_or_default();
        prop_assert!(said.contains("rebase"), "it does not say that a rebase is in progress: {said:?}");
        prop_assert_eq!(all(), before, "it changed something under a rebase: {}", said);
        sh(work, &["rebase", "--abort"]);
        sh(work, &["checkout", "-q", &was]);
        sh(work, &["branch", "-q", "-D", "half-a", "half-b"]);
        self.history().begins();
        Ok(())
    }

    /// The moves of that time, now.
    pub fn now(&self, when: When) {
        for (n, m) in self.cast.moves.iter().enumerate().filter(|(_, m)| m.when == when) {
            self.actor.acts(n, *m);
        }
    }

    /// Runs `press` with those who act in the middle of it.
    pub fn during<T>(&self, press: impl FnOnce() -> T) -> T {
        self.actor.acts.lock().unwrap().pressed = true;
        let mut steps = Vec::new();
        for (n, m) in self.cast.moves.iter().copied().enumerate() {
            match m.when {
                When::Call(call, nth) => {
                    let actor = self.actor.clone();
                    self.w.forge.before_next(call, nth, move || actor.acts(n, m));
                }
                When::Step(at) => steps.push((at, n, m)),
                _ => {}
            }
        }
        let (actor, mut at) = (self.actor.clone(), 0);
        let fate = move |step: &str| {
            // An undo writes its record between its last look and its push.
            let pushes = step == "record" || step.contains(" push ");
            let racing = if pushes { Racing::Push } else { Racing::No };
            steps.iter().filter(|(on, ..)| *on == at).for_each(|(_, n, m)| actor.acts_as(*n, *m, racing));
            at += 1;
            Fate::Go
        };
        let out = during(fate, press).expect("nothing stops it");
        self.w.forge.forget_befores();
        out
    }

    pub(super) fn acts(&self) -> std::sync::MutexGuard<'_, Acts> {
        self.actor.acts.lock().unwrap()
    }

    pub fn history(&self) -> std::sync::MutexGuard<'_, History> {
        self.actor.history.lock().unwrap()
    }

    /// Nobody did a thing, whatever lies about.
    pub fn is_calm(&self) -> bool {
        let acts = self.acts();
        acts.about.is_empty() && !acts.trunk
    }

    pub fn trunk_moved(&self) -> bool {
        self.acts().trunk
    }

    /// Whether somebody acted on `branch` or its kin, or a worktree has one of them out: what becomes of it is for
    /// the judges, and no more for the law's own shape.
    pub fn touched(&self, branch: &str, kin: impl Fn(&str, &str) -> bool) -> bool {
        let acts = self.acts();
        acts.about.iter().chain(&self.held).any(|b| b == branch || kin(b, branch) || kin(branch, b))
    }

    pub(super) fn store(&self) -> Store {
        Store::load(&self.w.git).unwrap()
    }
}
