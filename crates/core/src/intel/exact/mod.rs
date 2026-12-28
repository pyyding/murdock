//! Where a name is declared, as the language's own tool says it: `docs/code-intelligence.md`, "The language's own
//! tool". It only ever adds to what the index finds. Where there is no tool, or it is slow, dies, grows too big or
//! has nothing to say, there is no exact answer and nobody waits for one longer than they said.
//!
//! A tool is started by a question, one for each project, and none is fetched or started before a person said yes for that
//! repository (`yes`). One that builds the project as they do then has their own setup (`setup`), and what it still writes
//! in the project is told there, "As the project builds"; any other is given a made-up home and none of their environment.

mod answer;
mod family;
mod listed;
mod mine;
mod session;
mod setup;
mod stood;
mod tool;
mod version;
mod yes;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use self::listed::Programs;
pub use self::mine::{
    Mine, Row, Rows, Tries, Went, all_in, allow_mine, keep, mine_in, servers_by_a_yes, which,
};
use self::session::{Change, Leash, Over, Place, Session, Start};
use self::setup::Env;
pub(in crate::intel) use self::setup::program_here;
pub(crate) use self::setup::said;
pub use self::setup::{Also, Found, Kept, Needs, Shell, ask_the_shell, found, not_here, shell_said, theirs};
pub use self::stood::{Did, Stands, Stood, stands, stood};
pub use self::tool::{Complaint, Fetch, Part, Server, With, hash_of, read_servers, servers};
pub(in crate::intel) use self::tool::{Zipped, lock_at, remove_all, zipped};
use self::version::{Seen, Stamp, Version};
pub use self::yes::{
    Repository, allow, allowed, around, asks, asks_in_short, asks_where_on, is_open, may, may_by, may_listed,
    not_now, repositories_at, repository_of, take_back, was_asked,
};
pub(crate) use self::yes::{clear, clear_all};
use super::peek::{Declaration, Spot};
use super::ready::{self, State, read_json, write_json};
use crate::git::Git;

/// How often one that nobody asks is looked at.
const LOOK: Duration = Duration::from_millis(250);
/// What a tool keeps of a project it was not started for goes after so long.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// How long one that nobody here tried may take to say that it is there. Julia's takes a minute.
const STARTS: Duration = Duration::from_secs(120);
/// One that ends by itself this often in a row is not started again.
const TRIES: usize = 3;

/// A click: what `intel::peek` is asked, about the file as `rev` has it, or as it is on disk.
#[derive(Debug, Clone)]
pub struct Question {
    pub git: Git,
    pub rev: Option<String>,
    pub path: String,
    pub name: String,
    pub spot: Spot,
    pub lines: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Nobody asked for so long, and it is stopped.
    pub idle: Duration,
    /// How many projects have one at a time.
    pub kept: usize,
    /// How long it may take to answer, and to start before that. Nobody waits that long: it is stopped then.
    pub answer: Duration,
    /// How long after its work it may still take in what it read, or begin with more. C#'s takes six seconds in a large project.
    pub settles: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        let secs = Duration::from_secs;
        Limits { idle: secs(5 * 60), kept: 2, answer: secs(60), settles: secs(10) }
    }
}

/// The tools there are, and the ones that run.
pub struct Keeper {
    all: Arc<All>,
}

struct All {
    servers: Vec<Server>,
    shelf: Arc<dyn Shelf>,
    /// Where the made-up home and the notes are.
    cache: PathBuf,
    limits: Limits,
    held: Mutex<Held>,
}

/// What a public list has for a language, of which the person may have some.
pub struct Listed {
    /// The language, as people write it.
    pub title: String,
    /// The program that would do, where none is here.
    pub wanted: String,
    /// Whether they said yes to those there.
    pub may: bool,
    /// The ones that are on the computer, and what they need of the person's too. It was only looked whether files of
    /// those names are there, which is all that is done before a yes.
    pub there: Vec<Server>,
}

/// Where the tools are, and what the person said to them.
pub trait Shelf: Send + Sync {
    /// The folder of a tool, checked, or why there is none.
    fn folder(&self, server: &Server) -> Result<PathBuf>;
    fn is_here(&self, server: &Server) -> bool;
    /// Whether a person said yes for the project at `root`.
    fn may(&self, root: &Path) -> bool;
    /// The person's own tool for the language, which goes before any of this app's.
    fn mine(&self, _language: &str) -> Option<Server> {
        None
    }
    /// Whether they said yes to that row of theirs there, beside the yes that every tool needs.
    fn may_mine(&self, _: &Mine, _root: &Path) -> bool {
        false
    }
    /// The tools of the public list for the language, and which the person has. They go before this app's.
    fn listed(&self, _language: &str, _root: &Path, _: &Programs) -> Option<Listed> {
        None
    }
    /// Why a yes would get no answer from this app's own tool there, a whole sentence without its full stop, as far as that
    /// is seen without starting anything.
    fn stops(&self, _: &Server, _: &Programs) -> Option<String> {
        None
    }
    /// Whether every folder with programs of the person's is known. Until then nobody says that one is not there.
    fn knows_their_folders(&self) -> bool {
        true
    }
    /// Whether the yes there is for the tools the person has, too.
    fn may_listed(&self, _root: &Path) -> bool {
        false
    }
    /// Where such a program is.
    fn find(&self, _program: &str, _env: &Env, _root: &Path) -> Option<PathBuf> {
        None
    }
    /// How a tool did with a question about a file of `language`.
    fn stood(&self, _root: &Path, _language: &str, _: &Server, _: Did) {}
    /// The person's environment for the project at `root`, for a tool that builds it. Only asked after a yes.
    fn theirs(&self, _: &Path) -> Env {
        Env::new()
    }
    /// Why a tool cannot run for the project at `root`, where the last look at its toolchain said so.
    fn lacks(&self, _: &Server, _: &Path) -> Option<String> {
        None
    }
    /// Such a look was taken.
    fn looked(&self, _: &Server, _: &Path, _: &Found) {}
    /// How it stands with one that is not here.
    fn state(&self, _: &Server) -> State {
        State::Missing
    }
    /// One ended because it may not run any more.
    fn ended(&self) {}
}

/// Whether the tool may run for the project at `root`.
fn may_run(shelf: &dyn Shelf, server: &Server, root: &Path) -> bool {
    shelf.may(root)
        && server.mine.as_ref().is_none_or(|mine| shelf.may_mine(mine, root))
        && (!server.listed || shelf.may_listed(root))
}

/// This app's own.
struct Ours(PathBuf);

impl Shelf for Ours {
    fn folder(&self, server: &Server) -> Result<PathBuf> {
        server.checked(&self.0)
    }

    fn is_here(&self, server: &Server) -> bool {
        server.is_here(&self.0)
    }

    fn may(&self, root: &Path) -> bool {
        yes::may(root)
    }

    fn mine(&self, language: &str) -> Option<Server> {
        mine::of(language)
    }

    fn may_mine(&self, mine: &Mine, root: &Path) -> bool {
        mine::may(root, mine)
    }

    fn listed(&self, language: &str, root: &Path, programs: &Programs) -> Option<Listed> {
        let all = listed::of(language);
        let (title, wanted) = (all.first()?.title.clone(), all[0].program.clone());
        let mut there = programs.there(language);
        let may = yes::may_listed(root);
        // After the yes, a tool that misses something says so itself.
        there.retain(|server| may || !self.knows_their_folders() || programs.misses(server).is_none());
        Some(Listed { title, wanted, may, there })
    }

    fn stops(&self, server: &Server, programs: &Programs) -> Option<String> {
        let comes = self.is_here(server) || server.fetched().is_some();
        let none = || format!("There is no tool for {} on this kind of computer", server.title);
        (!comes).then(none).or_else(|| programs.misses(server).filter(|_| self.knows_their_folders()))
    }

    fn knows_their_folders(&self) -> bool {
        crate::login_path::is_sure()
    }

    fn may_listed(&self, root: &Path) -> bool {
        yes::may_listed(root)
    }

    fn find(&self, program: &str, env: &Env, root: &Path) -> Option<PathBuf> {
        Programs::with(env, root).find(program)
    }

    fn stood(&self, root: &Path, language: &str, server: &Server, did: Did) {
        stood::note(root, language, server, did);
    }

    fn state(&self, server: &Server) -> State {
        ready::tool_state(server)
    }

    fn theirs(&self, root: &Path) -> Env {
        setup::theirs(root, false)
    }

    fn lacks(&self, server: &Server, root: &Path) -> Option<String> {
        ready::Shelf::here()?.lacks(server, root)
    }

    fn looked(&self, server: &Server, root: &Path, found: &Found) {
        if let Some(shelf) = ready::Shelf::here() {
            shelf.looked(server, root, found);
        }
    }

    fn ended(&self) {
        yes::clear_all();
    }
}

/// How it stands with a tool that has not answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Says {
    /// It may run only after a yes, which is for every tool of the repository. `around`: the repositories it lies in,
    /// for which it is a yes too.
    Asks {
        title: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        around: Vec<String>,
        /// It is the person's own row, which the yes has to be for too.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mine: Option<Box<Mine>>,
    },
    /// The person said yes, and it is on its way.
    Fetching { title: String, megabytes: u64 },
    /// The person said yes, and it is not here: `why` the last try failed.
    Missing { title: String, why: Option<String> },
    /// The person said yes, and what it needs of their own is not on the computer: `why`, a whole sentence.
    Lacks { title: String, why: String },
    /// It has yet to give its first answer here.
    Reading { title: String },
    /// It will not answer, and `how` that is: "stopped: …" or "does not start: …".
    Silent { title: String, how: String },
}

impl Says {
    /// Why it will not answer, where that is over: a whole sentence without its full stop.
    pub fn is_over(&self) -> Option<String> {
        match self {
            Says::Lacks { why, .. } => Some(why.clone()),
            Says::Silent { title, how } => Some(format!("{title}’s own tool {how}")),
            _ => None,
        }
    }

    /// The same of the tool as another language calls it.
    fn of(mut self, name: String) -> Says {
        if let Says::Silent { title, .. } | Says::Lacks { title, .. } = &mut self {
            *title = name;
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    /// By its name.
    tool: String,
    /// The checkout.
    root: PathBuf,
    /// The folder in it that the tool is told is the project.
    at: PathBuf,
}

impl Key {
    fn of(server: &Server, language: &str, question: &Question) -> Key {
        let root = question.git.root();
        let at = listed::folder_for(language, root, &question.path);
        Key { tool: server.name.clone(), root: root.to_path_buf(), at }
    }
}

#[derive(Default)]
struct Held {
    /// The one asked last is last.
    running: Vec<Running>,
    /// Projects that go without, how often one ended there by itself, and what was said of that.
    without: BTreeMap<Key, (usize, Option<Says>)>,
    closed: bool,
}

struct Running {
    key: Key,
    server: Server,
    jobs: Sender<Job>,
    leash: Arc<Leash>,
    answered: Arc<AtomicBool>,
}

/// What it found, or why it is over.
type Answer = Result<Vec<Declaration>, Says>;

/// What became of a job.
enum Hand {
    To {
        server: Box<Server>,
        answered: Arc<AtomicBool>,
    },
    /// With why, where that is known.
    Nobody(Option<Says>),
}

struct Job {
    question: Question,
    /// Of its file.
    language: String,
    to: Sender<Answer>,
    /// What was said of one that failed before, which holds where the next finds nothing.
    before: Option<Says>,
    /// Whether the one that answers is good enough to stand alone.
    is_measured: Arc<AtomicBool>,
    /// Those that were asked before, whose answer whoever waits still thinks of.
    asked: Vec<Arc<AtomicBool>>,
    /// Gone once nobody waits.
    asker: Weak<()>,
}

/// An answer that is on its way, or why none is.
pub struct Waiting {
    way: Way,
    is_measured: Arc<AtomicBool>,
    _asker: Arc<()>,
}

enum Way {
    None(Says),
    Asked { from: Receiver<Answer>, title: String, answered: Arc<AtomicBool> },
}

impl Waiting {
    /// What it says within `limit`: nothing where it does not say, or has nothing to say.
    pub fn within(&self, limit: Duration) -> Vec<Declaration> {
        self.answer(limit).and_then(Result::ok).unwrap_or_default()
    }

    /// The same, or `None` where there is none yet. An error is what to say of a tool that will not answer this.
    pub fn answer(&self, limit: Duration) -> Option<Result<Vec<Declaration>, Says>> {
        let Way::Asked { from, title, .. } = &self.way else { return None };
        match from.recv_timeout(limit) {
            Ok(found) => Some(found),
            // It was stopped, or could not be asked this.
            Err(RecvTimeoutError::Disconnected) => {
                Some(Err(Says::Silent { title: title.clone(), how: "gave no answer this time".into() }))
            }
            Err(RecvTimeoutError::Timeout) => None,
        }
    }

    /// Whether the answer that came is good enough to stand alone.
    pub fn is_measured(&self) -> bool {
        self.is_measured.load(Ordering::SeqCst)
    }

    /// The title of the tool that was asked.
    pub fn asked(&self) -> Option<&str> {
        match &self.way {
            Way::Asked { title, .. } => Some(title),
            Way::None(_) => None,
        }
    }

    /// What to say while there is no answer: nothing where it only takes a little longer.
    pub fn says(&self) -> Option<Says> {
        match &self.way {
            Way::None(says) => Some(says.clone()),
            Way::Asked { title, answered, .. } => {
                (!answered.load(Ordering::SeqCst)).then(|| Says::Reading { title: title.clone() })
            }
        }
    }
}

/// Before anything is started that must not outlive this app.
pub(super) fn look_after() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        family::end_at_a_signal(session::end_all);
        family::end_what_is_left();
    });
}

static OURS: OnceLock<Option<Keeper>> = OnceLock::new();

/// This app's own, for the tools it fetched.
fn ours() -> Option<&'static Keeper> {
    let ours = OURS.get_or_init(|| {
        let cache = crate::brand::cache_dir()?.join("exact");
        look_after();
        Some(Keeper::new(servers().to_vec(), Ours(tools_dir()?), cache, Limits::default()))
    });
    ours.as_ref()
}

/// Where the tools are.
pub fn tools_dir() -> Option<PathBuf> {
    Some(crate::brand::data_dir()?.join("tools"))
}

/// Starts looking. `None` where no tool reads the file. Quick: the work is another thread's.
pub fn ask(question: Question) -> Option<Waiting> {
    ours()?.ask(question)
}

/// Whether a yes for the project at `root` would get exact answers in its file at `path`, where a person may be asked for
/// one by themselves. Nothing is opened or started for that. Slow: call it off the window's thread.
pub fn is_worth_asking(root: &Path, path: &str) -> bool {
    yes::is_open(root) && would_answer(root, path)
}

/// The same, where it is known that they may be asked.
pub fn would_answer(root: &Path, path: &str) -> bool {
    ours().is_some_and(|ours| {
        // An app that was started a moment ago may still wait for their folders.
        crate::login_path::path();
        ours.would_answer(root, path)
    })
}

/// Stops them all, for good.
pub fn stop() {
    session::end_all();
    if let Some(Some(ours)) = OURS.get() {
        ours.stop();
    }
}

/// Where a tool that is here gave no answers the last time, and why.
pub fn trouble(server: &Server) -> Option<String> {
    let cache = crate::brand::cache_dir()?.join("exact");
    Note::read(&cache, &server.name).filter(|n| n.version == server.version).map(|n| {
        let project = n.project.file_name().unwrap_or(n.project.as_os_str());
        format!("{}, in {}", n.why, project.display())
    })
}

impl Keeper {
    pub fn new(servers: Vec<Server>, shelf: impl Shelf + 'static, cache: PathBuf, limits: Limits) -> Keeper {
        Keeper {
            all: Arc::new(All { servers, shelf: Arc::new(shelf), cache, limits, held: Mutex::default() }),
        }
    }

    /// `ask`, of these.
    pub fn ask(&self, question: Question) -> Option<Waiting> {
        All::ask(&self.all, question)
    }

    /// Whether a yes for the tools of the project at `root` is all that is missing for an exact answer in the file at `path`.
    /// Not where the person named the tool themselves: that needs a question of its own.
    pub fn would_answer(&self, root: &Path, path: &str) -> bool {
        let readers = self.all.readers(root, path);
        let first = readers.as_ref().and_then(|readers| readers.servers.first());
        let is_asked = |first: &Server| first.mine.is_none() && !may_run(&*self.all.shelf, first, root);
        first.is_some_and(is_asked) && self.all.shelf.knows_their_folders()
    }

    /// Ends the ones that may not run any more. Returns once they are gone.
    pub fn look_for_a_no(&self) {
        self.end_where(|r| !may_run(&*self.all.shelf, &r.server, &r.key.root));
    }

    /// Ends the tool of that name wherever it runs.
    fn end_every(&self, name: &str) {
        self.end_where(|r| r.key.tool == name);
    }

    fn end_where(&self, is_it: impl Fn(&Running) -> bool) {
        let mut held = lock(&self.all.held);
        let (go, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut held.running).into_iter().partition(is_it);
        held.running = stay;
        drop(held);
        go.iter().for_each(|r| r.leash.end());
    }

    /// The ones that gave up there may be started again.
    fn try_again(&self, repository: &Repository) {
        let is_there = |root: &Path| repository_of(root).as_ref() == Some(repository);
        lock(&self.all.held).without.retain(|key, _| !is_there(&key.root));
    }

    pub fn stop(&self) {
        let running = {
            let mut held = lock(&self.all.held);
            held.closed = true;
            std::mem::take(&mut held.running)
        };
        running.iter().for_each(|r| r.leash.end());
    }

    /// The projects that have one now.
    pub fn running(&self) -> Vec<PathBuf> {
        lock(&self.all.held).running.iter().map(|r| r.key.root.clone()).collect()
    }
}

/// Who may answer about a file, the one to ask first being first, and what is said where nobody does.
struct Readers {
    language: String,
    servers: Vec<Server>,
    none: Option<Says>,
}

impl All {
    fn readers(&self, root: &Path, path: &str) -> Option<Readers> {
        let language = super::lang::Lang::of_path_in(root, path)?.name().to_string();
        let mine = self.shelf.mine(&language);
        let is_mine = mine.is_some();
        let mut servers = Vec::from_iter(mine);
        let mut none = None;
        if !is_mine {
            let ours = self.servers.iter().find(|s| s.languages.contains_key(&language)).cloned();
            let programs = Programs::known(root);
            let listed = self.shelf.listed(&language, root, &programs);
            if ours.is_none() && listed.is_none() {
                return None;
            }
            // Nobody is asked for a yes that gets them nothing.
            let has_a_yes = self.shelf.may(root);
            let stops =
                ours.as_ref().filter(|_| !has_a_yes).and_then(|ours| self.shelf.stops(ours, &programs));
            if let (Some(ours), Some(why)) = (&ours, &stops) {
                none = Some(Says::Lacks { title: ours.title.clone(), why: why.clone() });
            }
            let ours = ours.filter(|_| stops.is_none());
            if let Some(Listed { title, wanted, may, there }) = listed {
                none = none.or(Some(match may || self.shelf.knows_their_folders() {
                    true => Says::Lacks {
                        why: format!("{wanted}, which would make {title} exact, is not on this computer"),
                        title,
                    },
                    false => Says::Asks { title, around: yes::around(root), mine: None },
                }));
                // A yes for ours alone goes on as that.
                let is_ours_alone = has_a_yes && !may && ours.is_some();
                servers.extend(there.into_iter().filter(|_| !is_ours_alone));
            }
            servers.extend(ours);
        }
        // What may answer does not know this file.
        let is_known = |server: &Server| !server.from_disk || root.join(path).is_file();
        if !servers.is_empty() {
            servers.retain(is_known);
            if servers.is_empty() {
                return None;
            }
        }
        Some(Readers { language, servers, none })
    }

    fn ask(all: &Arc<All>, question: Question) -> Option<Waiting> {
        let Readers { language, servers, none } = all.readers(question.git.root(), &question.path)?;
        let says = |says| {
            Some(Waiting { way: Way::None(says), is_measured: Arc::default(), _asker: Arc::default() })
        };
        let root = question.git.root().to_path_buf();
        // Whoever it is, a yes is needed, and the first is who it is said of.
        if let Some(first) = servers.first().filter(|first| !may_run(&*all.shelf, first, &root)) {
            for server in &servers {
                all.let_go(&Key::of(server, &language, &question));
            }
            return says(Says::Asks {
                title: first.title.clone(),
                around: yes::around(&root),
                mine: first.mine.clone().map(Box::new),
            });
        }
        if servers.is_empty() {
            return says(none?);
        }
        let asker = Arc::new(());
        let (to, from) = channel();
        let is_measured = Arc::<AtomicBool>::default();
        let job = Job {
            question,
            language,
            to,
            before: None,
            is_measured: is_measured.clone(),
            asked: Vec::new(),
            asker: Arc::downgrade(&asker),
        };
        match All::hand(all, servers, job) {
            Hand::To { server, answered } => Some(Waiting {
                way: Way::Asked { from, title: server.title.clone(), answered },
                is_measured,
                _asker: asker,
            }),
            Hand::Nobody(why) => says(why?),
        }
    }

    /// Gives the job to the first of `servers` that has not given up there. A tool of the person's that has gives way to the next.
    // recursion: each tool has a thread of its own, and hands on only to those behind it in the row; cycle:
    // All::hand, All::run, Runs::serve, Runs::pass_on; deep test: a_long_row_that_fails_ends_at_ours
    fn hand(all: &Arc<All>, servers: Vec<Server>, mut job: Job) -> Hand {
        let mut why = None;
        for server in servers {
            let key = Key::of(&server, &job.language, &job.question);
            if let Some(says) = all.cannot(&server, &key) {
                why = Some(says);
                continue;
            }
            job.before = job.before.or(why.filter(|why: &Says| why.is_over().is_some()));
            return match All::run(all, &server, key, job) {
                Some(answered) => Hand::To { server: Box::new(server), answered },
                None => Hand::Nobody(None),
            };
        }
        Hand::Nobody(why)
    }

    /// Why it will not answer there, as far as that is known before it is asked.
    fn cannot(&self, server: &Server, key: &Key) -> Option<Says> {
        let title = server.title.clone();
        let gave_up = lock(&self.held).without.get(key).filter(|(times, _)| *times >= TRIES).cloned();
        if let Some((_, says)) = gave_up {
            let silent = Says::Silent { title: title.clone(), how: "gave no answers".into() };
            return Some(says.map_or(silent, |says| says.of(title)));
        }
        if server.listed {
            return None;
        }
        // What was missing is looked for again by the catch-up, which knows only the tools of this app.
        if server.mine.is_none()
            && let Some(why) = self.shelf.lacks(server, &key.root)
        {
            return Some(Says::Lacks { title, why });
        }
        if self.shelf.is_here(server) {
            return None;
        }
        if let Some(mine) = &server.mine {
            let again = format!("`{} packs try {}` fetches it again", crate::brand::CLI, mine.language);
            return Some(Says::Lacks {
                why: format!("{title}’s own tool is gone from this computer. {again}"),
                title,
            });
        }
        Some(match self.shelf.state(server) {
            State::Fetching => Says::Fetching { title, megabytes: server.megabytes() },
            State::Failed { why, .. } => Says::Missing { title, why: Some(why) },
            _ => Says::Missing { title, why: None },
        })
    }

    /// Asks the one that runs there, or starts it. None where none can be started any more.
    fn run(all: &Arc<All>, server: &Server, key: Key, mut job: Job) -> Option<Arc<AtomicBool>> {
        let mut held = lock(&all.held);
        if held.closed {
            return None;
        }
        if let Some(at) = held.running.iter().position(|r| r.key == key) {
            let running = held.running.remove(at);
            match running.jobs.send(job) {
                Ok(()) => {
                    let answered = running.answered.clone();
                    held.running.push(running);
                    return Some(answered);
                }
                // It ended this moment.
                Err(back) => job = back.0,
            }
        }
        let (jobs, asked) = channel();
        let (shelf, root) = (all.shelf.clone(), key.root.clone());
        let its = server.clone();
        let leash = Leash::new(Box::new(move || may_run(&*shelf, &its, &root)));
        let answered = Arc::<AtomicBool>::default();
        let mut before = Vec::new();
        while held.running.len() >= all.limits.kept.max(1) {
            // One that still reads its project would have to begin again.
            let goes = held.running.iter().position(|r| r.answered.load(Ordering::SeqCst));
            before.push(held.running.remove(goes.unwrap_or(0)).leash);
        }
        let runs = Runs {
            server: server.clone(),
            all: all.clone(),
            leash: leash.clone(),
            answered: answered.clone(),
            key: key.clone(),
            stood: Default::default(),
        };
        let started = crate::work::try_spawn("exact", move || {
            before.iter().for_each(|leash| leash.end());
            runs.serve(&asked);
        });
        if started.is_err() {
            return None;
        }
        let _ = jobs.send(job);
        held.running.push(Running { key, server: server.clone(), jobs, leash, answered: answered.clone() });
        Some(answered)
    }

    /// Those that are asked after `server` about that file and have not given up there.
    fn after(&self, server: &Server, job: &Job) -> Vec<Server> {
        let servers = self
            .readers(job.question.git.root(), &job.question.path)
            .map(|readers| readers.servers)
            .unwrap_or_default();
        let mut rest = servers.into_iter().skip_while(|one| one.name != server.name);
        rest.next();
        let gave_up = |one: &Server| {
            let key = Key::of(one, &job.language, &job.question);
            lock(&self.held).without.get(&key).is_some_and(|(times, _)| *times >= TRIES)
        };
        rest.filter(|one| !gave_up(one)).collect()
    }

    /// Ends one that runs from when it was allowed.
    fn let_go(&self, key: &Key) {
        let mut held = lock(&self.held);
        let Some(at) = held.running.iter().position(|r| r.key == *key) else { return };
        let running = held.running.remove(at);
        drop(held);
        let leash = running.leash;
        let _ = crate::work::try_spawn("exact", move || leash.end());
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop();
    }
}

fn lock(held: &Mutex<Held>) -> MutexGuard<'_, Held> {
    held.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where a tool is and what it writes.
#[derive(Debug, Clone)]
struct Folders {
    tool: PathBuf,
    /// The texts of libraries that are no files.
    read: PathBuf,
    /// What it keeps of this project, which nobody else uses until the lock goes.
    data: Option<Arc<(PathBuf, std::fs::File)>>,
}

/// It, with what it was told of the disk and the folder it is in, whose files are no project's.
struct Live {
    session: Session,
    seen: Seen,
    at: Folders,
    began: SystemTime,
    /// The files it named that `seen` does not have, such as a library's or ones git ignores, as they were then.
    named: BTreeMap<PathBuf, Stamp>,
    /// It named a declaration.
    has_answered: bool,
}

impl Folders {
    fn has(&self, file: &Path) -> bool {
        file.starts_with(&self.tool) || file.starts_with(&self.read)
    }
}

impl Live {
    /// What it may have read before it changed, of the files it names now.
    fn untold(&mut self, places: &[Place], root: &Path, version: &Version) -> Vec<(PathBuf, Change)> {
        let mut out = Vec::new();
        for file in places.iter().map(|p| &p.file).filter(|f| !self.at.has(f)) {
            let rel = file.strip_prefix(root).ok().and_then(Path::to_str);
            if rel.is_some_and(|rel| version.is_apart(rel)) {
                continue;
            }
            let now = version::stamp(file);
            // One git lists may have changed since the project was looked through for this question.
            let was = match rel.and_then(|rel| self.seen.replace(rel, now)) {
                Some(was) => Some(was),
                None => self.named.insert(file.clone(), now),
            };
            let is_other = match was {
                Some(was) => was != now,
                None => now.is_none_or(|(at, _)| at >= self.began),
            };
            if is_other {
                out.push((file.clone(), if now.is_some() { Change::Other } else { Change::Gone }));
            }
        }
        out
    }
}

/// One tool for one project, on the thread that starts it.
struct Runs {
    server: Server,
    all: Arc<All>,
    leash: Arc<Leash>,
    answered: Arc<AtomicBool>,
    key: Key,
    /// Languages it named a declaration in.
    stood: std::cell::RefCell<BTreeSet<String>>,
}

/// Which one it is, where there may be several: "ty, from your computer, ".
fn called(server: &Server) -> String {
    if server.listed { format!("{}, from your computer, ", server.program) } else { String::new() }
}

/// A question that has no answer from this tool, and what is said of that where nobody else has one.
type Left = Option<(Job, Says)>;

impl Runs {
    fn slowest(&self) -> Duration {
        self.server.slowest_secs.map_or(self.all.limits.answer, Duration::from_secs)
    }

    fn may(&self) -> bool {
        may_run(&*self.all.shelf, &self.server, &self.key.root)
    }

    fn serve(&self, jobs: &Receiver<Job>) {
        let (mut running, mut next) = (None, None);
        let mut left: Left = None;
        let over = loop {
            if let Some((over, its)) = self.answer_all(jobs, next.take(), &mut running) {
                left = its;
                break over;
            }
            // Nobody can ask it once it is off the list, and who asked until then is answered.
            let mut held = lock(&self.all.held);
            match jobs.try_recv() {
                Ok(job) if !self.leash.is_over() => next = Some(job),
                _ => {
                    held.running.retain(|r| !Arc::ptr_eq(&r.leash, &self.leash));
                    break Over::Stopped;
                }
            }
        };
        self.leash.end();
        // One of the person's own that fails makes room at once: another tries it.
        let gives_way = left.as_ref().is_some_and(|(job, _)| !self.next(job).is_empty());
        let times = match over {
            _ if gives_way => TRIES,
            Over::Stopped | Over::Lacks(_) => 0,
            Over::TooBig | Over::Late => TRIES,
            Over::Ended(_) => 1,
        };
        if let Some(why) = self.why(&over).filter(|_| gives_way || !matches!(over, Over::Lacks(_))) {
            tracing::warn!(target: "murdock::intel", "{} in {}: {why}", self.server.name, self.key.at.display());
            Note::write(&self.all.cache, &self.server, &self.key.root, &why);
        }
        let says = left.as_ref().map(|(_, says)| says.clone()).or_else(|| self.says(&over, ""));
        if let (Some((job, _)), Some(why)) = (&left, says.as_ref().and_then(Says::is_over)) {
            self.all.shelf.stood(&self.key.root, &job.language, &self.server, Did::Failed(why));
        }
        let mut held = lock(&self.all.held);
        if times > 0 {
            let (before, why) = held.without.entry(self.key.clone()).or_default();
            *before += times;
            *why = says;
        }
        // Another may have taken its place.
        held.running.retain(|r| !Arc::ptr_eq(&r.leash, &self.leash));
        drop(held);
        // Whoever asked meanwhile is passed on too, or told the same.
        let mut waiting = Vec::from_iter(left.map(|(job, says)| (job, Some(says))));
        waiting.extend(jobs.try_iter().map(|job| (job, None)));
        for (job, says) in waiting {
            let says = says.or_else(|| self.says(&over, &job.language));
            // Another may read more or fewer languages than this one.
            let rest = if gives_way { self.next(&job) } else { Vec::new() };
            self.pass_on(job, says, rest);
        }
        if !self.may() {
            self.all.shelf.ended();
        }
    }

    /// Who is asked where this one, of the person's, gives way.
    fn next(&self, job: &Job) -> Vec<Server> {
        if self.server.listed { self.all.after(&self.server, job) } else { Vec::new() }
    }

    /// Has the next one answer, or says why there is no answer.
    fn pass_on(&self, mut job: Job, says: Option<Says>, rest: Vec<Server>) {
        let to = job.to.clone();
        job.before = says.clone();
        job.asked.push(self.answered.clone());
        let says = match All::hand(&self.all, rest, job) {
            Hand::To { .. } => return,
            // One that is on its way says nothing of this question.
            Hand::Nobody(why) => why.filter(|why| why.is_over().is_some()).or(says),
        };
        says.map(|says| to.send(Err(says)));
    }

    /// One whose yes was taken back may lose its files first: that is no fault of its own.
    fn unless_forbidden(&self, over: Over) -> Over {
        if self.may() { over } else { Over::Stopped }
    }

    /// Of a question in a file of `language`.
    fn says(&self, over: &Over, language: &str) -> Option<Says> {
        let why = self.why(over)?;
        let title = match self.server.listed && !language.is_empty() {
            true => listed::title(language),
            false => self.server.title.clone(),
        };
        Some(match over {
            Over::Lacks(_) => Says::Lacks { title, why },
            _ => {
                let how = match why.strip_prefix("it does not start") {
                    Some(rest) => format!("does not start{rest}"),
                    None => format!("stopped: {why}"),
                };
                Says::Silent { title, how: format!("{}{how}", called(&self.server)) }
            }
        })
    }

    /// Why it is over, where nobody stopped it.
    fn why(&self, over: &Over) -> Option<String> {
        match over {
            Over::Stopped => None,
            Over::TooBig => Some(format!("it took more than {} MB of memory", self.server.most_memory_mb)),
            Over::Late => Some(format!("it did not answer in {} seconds", self.slowest().as_secs())),
            Over::Ended(why) | Over::Lacks(why) => Some(crate::text::without_secrets(why)),
        }
    }

    /// Answers until it is over, or `None` once nobody asks any more.
    fn answer_all(
        &self,
        jobs: &Receiver<Job>,
        mut next: Option<Job>,
        running: &mut Option<Live>,
    ) -> Option<(Over, Left)> {
        let mut asked = Instant::now();
        loop {
            match next.take().map_or_else(|| jobs.recv_timeout(LOOK), Ok) {
                Ok(job) => {
                    if job.asker.strong_count() > 0 {
                        match self.answer(&job.question, running) {
                            Ok(Ok(found)) => {
                                if let Err(says @ Says::Lacks { .. }) = &found
                                    && self.server.listed
                                    // One that named something here can read the project.
                                    && !self.stood.borrow().contains(&job.language)
                                    && !self.all.after(&self.server, &job).is_empty()
                                {
                                    let says = says.clone();
                                    let why = says.is_over().unwrap_or_default();
                                    return Some((Over::Lacks(why), Some((job, says))));
                                }
                                self.keep_how_it_stood(&job.language, &found);
                                job.is_measured.store(self.server.measured, Ordering::SeqCst);
                                let all = job.asked.iter().chain([&self.answered]);
                                all.for_each(|answered| answered.store(true, Ordering::SeqCst));
                                let found = match job.before {
                                    Some(before) if found.as_ref().is_ok_and(Vec::is_empty) => Err(before),
                                    _ => found,
                                };
                                let _ = job.to.send(found);
                            }
                            Ok(Err(e)) => {
                                tracing::info!(target: "murdock::intel", "no exact answer for {}: {e:#}", job.question.path);
                            }
                            Err(over) => {
                                let over = self.unless_forbidden(over);
                                let left = self.says(&over, &job.language).map(|says| (job, says));
                                return Some((over, left));
                            }
                        }
                    }
                    asked = Instant::now();
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(live) = running.as_mut()
                        && let Err(over) = live.session.look()
                    {
                        return Some((self.unless_forbidden(over), None));
                    }
                    if self.leash.is_over() || asked.elapsed() >= self.all.limits.idle {
                        return None;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// One that answered before knows the project, whatever it says of this name.
    fn keep_how_it_stood(&self, language: &str, found: &Answer) {
        if self.stood.borrow().contains(language) {
            return;
        }
        let did = match found {
            Ok(found) if !found.is_empty() => {
                self.stood.borrow_mut().insert(language.to_string());
                Did::Answered
            }
            Ok(_) => Did::Nothing,
            Err(says) => says.is_over().map_or(Did::Nothing, Did::Failed),
        };
        self.all.shelf.stood(&self.key.root, language, &self.server, did);
    }

    /// Outside, what ends the tool. Inside, why this one question has no answer.
    fn answer(&self, question: &Question, running: &mut Option<Live>) -> Result<Result<Answer>, Over> {
        let began = Instant::now();
        let root = question.git.root();
        let read = || -> Result<_> {
            let now = Seen::now(&question.git, &self.server)?;
            let version = Version::of(&question.git, question.rev.as_deref(), &self.server)?;
            let text = version.text(root, &question.path).context("its file is gone")?;
            let at = question.spot.byte_in(&text).context("the line says something else by now")?;
            ensure!(text.get(at..).is_some_and(|t| t.starts_with(&question.name)), "it is not written there");
            let (line, unit) = answer::place_of(&text, at).context("it is not written there")?;
            Ok((now, version, text, Place { file: root.join(&question.path), line, unit }))
        };
        let (now, version, text, at) = match read() {
            Ok(read) => read,
            Err(e) => return Ok(Err(e)),
        };
        let live = match running {
            Some(live) if now.same_libraries(&live.seen) => {
                let changed = now.changed(&live.seen, root);
                let is_source = |path: &Path| {
                    super::lang::Lang::of_path_in(root, &path.to_string_lossy())
                        .is_some_and(|lang| self.server.languages.contains_key(lang.name()))
                };
                let reads_anew = changed.iter().any(|(path, _)| !is_source(path));
                live.session.tell_changed(&changed, reads_anew);
                live.seen = now;
                live
            }
            _ => {
                *running = None;
                self.leash.let_go();
                // The time of a file is a little behind the clock, and on some disks a whole second.
                let began = SystemTime::now() - Duration::from_secs(1);
                let (session, at) = self.start(root)?;
                running.insert(Live {
                    session,
                    seen: now,
                    at,
                    began,
                    named: BTreeMap::new(),
                    has_answered: false,
                })
            }
        };
        let read = began.elapsed().as_millis();
        live.session.hand_over(&version.over(&self.server, root, &question.path, &text));
        let end = Instant::now() + self.slowest();
        let (found, places) = loop {
            let mut places = live.session.definition(&at, end)?;
            let untold = live.untold(&places, root, &version);
            if !untold.is_empty() {
                live.session.tell_changed(&untold, false);
                places = live.session.definition(&at, end)?;
            }
            let (server, tool, read) = (&self.server, live.at.tool.as_path(), live.at.read.as_path());
            let data = live.at.data.as_ref().map(|data| data.0.as_path());
            let asked = answer::Asked { question, version: &version, server, tool, read, data, text: &text };
            let mut found = answer::read(&asked, &places);
            if found.iter().any(|f| f.instead.is_some()) {
                let said = live.session.says(&at, end)?;
                found.retain(|f| {
                    f.instead.as_ref().is_none_or(|word| !answer::is_called(&said, &question.name, word))
                });
            }
            // Until it has read the project, it may name no more than the line that imports it.
            if !found.is_empty() || !live.session.is_busy() {
                break (found, places.len());
            }
            live.session.wait(end)?;
        };
        lock(&self.all.held).without.remove(&self.key);
        if !found.is_empty() {
            live.has_answered = true;
        }
        let lacks = live.session.lacks().map(str::to_string).or_else(|| {
            // It may say this and that. It counts while it has yet to name anything.
            let own = live.session.complaint().filter(|_| !live.has_answered)?;
            let who = match self.server.listed {
                true => self.server.program.clone(),
                false => format!("{}’s own tool", self.server.title),
            };
            Some(format!("{who} says “{own}”"))
        });
        let lacks = lacks.filter(|_| found.is_empty()).map(|why| crate::text::without_secrets(&why));
        tracing::debug!(target: "murdock::intel", "exact {}: {} of {places} places in {} ms, {read} of them before it was asked", question.name, found.len(), began.elapsed().as_millis());
        let title = self.server.title.clone();
        Ok(Ok(match lacks {
            Some(why) => Err(Says::Lacks { title, why }),
            None => Ok(found.into_iter().map(|f| f.declaration).collect()),
        }))
    }

    fn start(&self, root: &Path) -> Result<(Session, Folders), Over> {
        // The person may have taken it back since it was asked.
        if !self.may() {
            return Err(Over::Stopped);
        }
        let ended = |e: anyhow::Error| Over::Ended(format!("{e:#}"));
        let tool = self.all.shelf.folder(&self.server).map_err(ended)?;
        let (made_up, mut env) = (self.all.cache.join("home").join(&self.server.name), Env::new());
        if self.server.as_person {
            env = self.all.shelf.theirs(root);
            // A shell takes seconds, and nothing starts after a no.
            if !self.may() {
                return Err(Over::Stopped);
            }
        }
        let (mut toolchain, mut program) = (None, tool.join(&self.server.program));
        if let Some(needs) = &self.server.needs {
            let found = setup::found(needs, &env, root);
            self.all.shelf.looked(&self.server, root, &found);
            let at = found.map_err(Over::Lacks)?;
            // One that is in no folder of their `PATH` is found first, by whatever the tool starts.
            setup::first_in_path(&at, &mut env);
            if self.server.is_theirs() && !self.server.listed {
                program.clone_from(&at);
            }
            toolchain = at.canonicalize().ok().and_then(|at| Some(at.parent()?.to_path_buf()));
        }
        if self.server.listed {
            let at = self.all.shelf.find(&self.server.program, &env, root);
            program = at.ok_or_else(|| Over::Ended("it is not on this computer any more".into()))?;
            setup::first_in_path(&program, &mut env);
        }
        let data = self.server.as_person.then(|| self.data(&self.key.at)).transpose().map_err(ended)?;
        let folders = Folders { tool, read: self.all.cache.join("read").join(&self.server.name), data };
        let words = self.words(&made_up, &env, &folders, root, toolchain.as_deref());
        let folder = match &folders.data {
            Some(data) => {
                for (path, text) in &self.server.files {
                    crate::remote::write_private(&data.0.join(path), &words.in_text(text)).map_err(ended)?;
                }
                env.insert("TMPDIR".into(), data.0.join("tmp").into());
                data.0.clone()
            }
            None => {
                // No program of the person's or the project's is found by name.
                let nothing = made_up.join("no-programs");
                std::fs::create_dir_all(&nothing).context("its folder").map_err(ended)?;
                // no folder: the name of a made-up one.
                let given = [("HOME", &made_up), ("TMPDIR", &made_up), ("PATH", &nothing)];
                env.extend(given.map(|(name, is)| (name.into(), is.into())));
                made_up
            }
        };
        env.extend(self.server.env.iter().map(|(name, is)| (name.into(), words.in_text(is).into())));
        let json = |text: &Option<String>| match text {
            Some(text) => {
                let said = serde_json::from_str(text).context("what it is told").map_err(ended)?;
                Ok(words.in_json(said))
            }
            None => Ok(Value::Null),
        };
        let start = Start {
            program: &program,
            args: &self.server.args.iter().map(|a| words.in_text(a)).collect::<Vec<_>>(),
            env,
            // An editor starts it in the project, where the toolchain's own version is found.
            folder: if self.server.listed { &self.key.at } else { &folder },
            root: &self.key.at,
            must_look_up: self.server.listed,
            init: json(&self.server.init)?,
            settings: json(&self.server.settings)?,
            most_memory_mb: self.server.most_memory_mb,
            settles: self.all.limits.settles,
            reads: self.server.reads.clone().map(|reads| (reads, folders.read.clone())),
            complains: &self.server.complains,
        };
        let session = crate::trace::Flow::run("exact-start", &self.server.name, || {
            let limit = if self.server.listed { STARTS } else { self.slowest() };
            Session::start(&start, &self.leash, limit)
        })?;
        Note::clear(&self.all.cache, &self.server, root);
        Ok((session, folders))
    }

    fn words(&self, made_up: &Path, env: &Env, at: &Folders, root: &Path, toolchain: Option<&Path>) -> Words {
        let said = |path: &Path| path.to_string_lossy().into_owned();
        let own = self.server.fetched().map(|f| f.words.clone()).unwrap_or_default();
        // no folder: what the tool is given, which may be a made-up one.
        let home = env.get(std::ffi::OsStr::new("HOME")).map_or(made_up, Path::new);
        let ours = [("tool", said(&at.tool)), ("home", said(home))].map(|(word, is)| (word.to_string(), is));
        let data = at.data.as_ref().map(|data| ("data".to_string(), said(&data.0)));
        let toolchain = toolchain.map(|folder| ("toolchain".to_string(), said(folder)));
        let mut words = Words(own.into_iter().chain(ours).chain(data).chain(toolchain).collect());
        for (word, theirs) in &self.server.theirs {
            let folder = setup::folder(&theirs.var, env, root).map(|folder| said(&folder));
            let is = folder.unwrap_or_else(|| words.in_text(&theirs.or));
            words.0.insert(word.clone(), is);
        }
        words
    }

    /// The folder it has for this project, which no other program that asks it about the same one uses meanwhile. What
    /// was kept of projects that nobody asked about for long goes.
    fn data(&self, root: &Path) -> Result<Arc<(PathBuf, std::fs::File)>> {
        let all =
            self.all.cache.join("projects").join(format!("{}-{}", self.server.name, self.server.version));
        std::fs::create_dir_all(&all).with_context(|| all.display().to_string())?;
        let hold = |lock: &Path| -> Result<Option<std::fs::File>> {
            let lock = tool::lock_at(lock)?;
            if lock.try_lock().is_err() {
                return Ok(None);
            }
            // Its time says when it was used last.
            lock.set_modified(SystemTime::now())?;
            Ok(Some(lock))
        };
        for lock in std::fs::read_dir(&all)?.flatten().map(|e| e.path()) {
            let is_old = lock.extension().is_some_and(|e| e == "lock")
                && lock
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|at| at.elapsed().is_ok_and(|e| e > KEPT));
            if is_old && let Ok(Some(_held)) = hold(&lock) {
                let _ = tool::remove_all(&lock.with_extension(""));
                let _ = std::fs::remove_file(&lock);
            }
        }
        let project = crate::text::sha256(root.as_os_str().as_encoded_bytes());
        for n in 0..8 {
            let folder = all.join(format!("{}-{n}", &project[..16]));
            if let Some(lock) = hold(&folder.with_extension("lock"))? {
                // For what it needs a moment and may leave behind.
                let _ = tool::remove_all(&folder.join("tmp"));
                std::fs::create_dir_all(folder.join("tmp"))?;
                return Ok(Arc::new((folder, lock)));
            }
        }
        anyhow::bail!("too many programs ask it about this project")
    }
}

/// What `{word}` stands for in what a tool is told.
struct Words(BTreeMap<String, String>);

impl Words {
    fn in_text(&self, text: &str) -> String {
        self.0.iter().fold(text.to_string(), |text, (word, is)| text.replace(&format!("{{{word}}}"), is))
    }

    fn in_json(&self, mut value: Value) -> Value {
        let mut left = vec![&mut value];
        while let Some(at) = left.pop() {
            match at {
                Value::String(text) => *text = self.in_text(text),
                Value::Array(all) => left.extend(all),
                Value::Object(all) => left.extend(all.values_mut()),
                _ => {}
            }
        }
        value
    }
}

/// Why it gave no answers the last time, for a person who asks how it stands.
#[derive(Debug, Serialize, Deserialize)]
struct Note {
    version: String,
    why: String,
    project: PathBuf,
}

impl Note {
    fn path(cache: &Path, name: &str) -> PathBuf {
        cache.join(format!("{name}.failed"))
    }

    fn read(cache: &Path, name: &str) -> Option<Note> {
        read_json(&Self::path(cache, name))
    }

    fn write(cache: &Path, server: &Server, project: &Path, why: &str) {
        let (version, why) = (server.version.clone(), why.to_string());
        let note = Note { version, why, project: project.to_path_buf() };
        write_json(&Self::path(cache, &server.name), &note);
    }

    /// It started here: what is noted of this project holds no more.
    fn clear(cache: &Path, server: &Server, root: &Path) {
        if Self::read(cache, &server.name).is_some_and(|n| n.project == root) {
            let _ = std::fs::remove_file(Self::path(cache, &server.name));
        }
    }
}
