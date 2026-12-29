//! Law: where a tool of the person's and this app's own both read a language, the person's is asked first. While it answers,
//! also that it knows of nothing, this app's is not started. Once it fails, by whatever way, this app's gets the same question and
//! every later one, and the person's is not started again there. Whoever asked gets an answer or a sentence: what the
//! one that was asked last says, or else what the first said of its failure. An answer stands alone only where the one that
//! gave it is measured. Each is told the nearest folder that holds
//! the whole of the language's project.
//!
//! Source: decided 2026-12-26: the person's own tool goes before ours where both are there. If it does not start or cannot
//! read the project, ours is tried where we have one, then by name, and a failed tool always leaves words.
//! Domain: every way that a tool has to answer, to end and to say that something is wrong, for the person's, by every way for
//! this app's, that it is not here among them; one question and two at once, each case asked again.
//! Held apart: which program is the person's, and the yes (`oracle_intel_own_first.rs`).
//! Reference: a table of what each way is.
//! Production path: `Keeper::ask`.
//! Prove it rejects: `the_check_sees_a_failure_without_a_word`.

mod support;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use murdock_core::git::Git;
use murdock_core::intel::click::Pressed;
use murdock_core::intel::exact::{Did, Keeper, Limits, Listed, Programs, Question, Says, Server, Shelf};
use support::repo;
use support::tool::{FakeTool, files_of, soon};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Answers,
    FindsNothing,
    /// It gives no answer, and that is said in these words.
    Fails(&'static str),
    /// It is not on this computer.
    IsAway,
}
use Way::*;

const NEVER: &str = "never answers";

/// It finds nothing at first, and does not say that it still reads the project.
const QUIET: &str = "reads and says nothing";

const WAYS: [(&str, Way); 14] = [
    ("answers", Answers),
    ("reads first", Answers),
    (QUIET, Answers),
    ("wants to be asked again", Answers),
    ("finds nothing", FindsNothing),
    ("logs an error", FindsNothing),
    ("refuses", Fails("not today")),
    ("refuses to say", Fails("it broke")),
    ("dies", Fails("ended by itself")),
    ("dies with words", Fails("Error: no such version")),
    ("says garbage", Fails("stopped")),
    ("complains once", Fails("it is broken")),
    (NEVER, Fails("did not answer in 1 seconds")),
    ("away", IsAway),
];

/// One that finds nothing is asked again until this is over.
const LIMITS: Limits = Limits {
    idle: Duration::from_secs(300),
    kept: 2,
    answer: Duration::from_secs(60),
    settles: Duration::from_secs(1),
};

const LONG: Duration = Duration::from_secs(30);

/// What came of a question.
#[derive(Debug)]
struct Seen {
    found: usize,
    says: Option<Says>,
    /// How often each was started: theirs, ours.
    started: [usize; 2],
    is_measured: bool,
}

fn check(theirs: Way, ours: Way, seen: &Seen) -> Result<(), String> {
    let has = |words: &str| {
        seen.says.as_ref().and_then(Says::is_over).is_some_and(|why| why.contains(words)) && seen.found == 0
    };
    let (is_right, starts) = match (theirs, ours) {
        (Answers, _) => (seen.found == 1 && seen.says.is_none() && !seen.is_measured, [1, 0]),
        (FindsNothing, _) => (seen.found == 0 && seen.says.is_none(), [1, 0]),
        (Fails(_), Answers) => (seen.found == 1 && seen.says.is_none() && seen.is_measured, [1, 1]),
        (Fails(words), FindsNothing) => (has(words), [1, 1]),
        (Fails(_), Fails(words)) => (has(words), [1, 1]),
        // It may be on its way, so that is what is said, or why the first failed.
        (Fails(words), IsAway) => (has(words) || matches!(seen.says, Some(Says::Missing { .. })), [1, 0]),
        (IsAway, _) => return Err("theirs is there in every case".into()),
    };
    // Ours is started anew a few times where it ended.
    let is_started = seen.started[0] == starts[0] && (seen.started[1] >= 1) == (starts[1] == 1);
    match is_right && is_started {
        true => Ok(()),
        false => Err(format!("theirs {theirs:?}, ours {ours:?}: {seen:#?}")),
    }
}

fn run(theirs: (&str, Way), ours: (&str, Way)) {
    let (_dir, root, _) = repo();
    files_of(
        &root,
        &[
            ("web/package.json", "{}"),
            ("web/a/a.ts", "use(one);\n"),
            ("web/b.ts", "\nexport const one = 1;\n"),
        ],
    );
    let tools = [FakeTool::new(), FakeTool::new()];
    tools[0].does(theirs.0);
    tools[1].does(ours.0);
    let mut server = tools[0].server(2048);
    (server.name, server.program, server.listed) = ("listed-theirs".into(), "tool".into(), true);
    // Only one that never answers is waited for in vain: any other may be slow on a busy computer.
    let slowest = |does| (does == NEVER).then_some(1);
    (server.slowest_secs, server.measured) = (slowest(theirs.0), false);
    server.settles_secs = (theirs.0 == QUIET).then_some(30);
    let mut own = tools[1].server(2048);
    own.slowest_secs = slowest(ours.0);
    let our_starts = Arc::<AtomicUsize>::default();
    let did = Arc::<Mutex<Vec<_>>>::default();
    let shelf = Row {
        theirs: vec![(server, tools[0].dir.path().into())],
        ours: tools[1].dir.path().into(),
        is_ours_away: ours.1 == IsAway,
        our_starts: our_starts.clone(),
        did: did.clone(),
    };
    let keeper = Keeper::new(vec![own], shelf, tools[1].dir.path().join("cache"), LIMITS);
    let ask = || {
        let git = Git::open(&root).unwrap();
        let pressed = Pressed::named("one", Some("web/a/a.ts")).at(&git, 1, None);
        let (path, name, spot) = ("web/a/a.ts".into(), "one".into(), pressed.spot.unwrap());
        keeper.ask(Question { git, rev: None, path, name, spot, lines: 24 }).unwrap()
    };
    // Two at once, and one more when all is known.
    let mut asked = vec![ask(), ask()];
    for at in 0..3 {
        let waiting = if at < 2 { asked.remove(0) } else { ask() };
        let (found, says) = match waiting.answer(LONG) {
            Some(Ok(found)) => (found, waiting.says()),
            Some(Err(says)) => (Vec::new(), Some(says)),
            None => (Vec::new(), waiting.says()),
        };
        assert!(found.iter().all(|d| d.place() == "web/b.ts:2"), "{found:?}");
        let ours_ran = if ours.0 == NEVER { our_starts.load(Ordering::SeqCst) } else { tools[1].ran().len() };
        let started = [tools[0].ran().len(), ours_ran];
        let seen = Seen { found: found.len(), says, started, is_measured: waiting.is_measured() };
        check(theirs.1, ours.1, &seen).unwrap_or_else(|e| panic!("{} and {}: {e}", theirs.0, ours.0));
    }
    let did = did.lock().unwrap().clone();
    if let Fails(words) = theirs.1 {
        let is_kept = |(name, did): &(String, Did)| {
            name == "listed-theirs" && matches!(did, Did::Failed(why) if why.contains(words))
        };
        assert!(did.iter().any(is_kept), "{did:?}");
        assert!(soon(|| tools[0].alive() == 0), "one that failed runs on");
    }
    let answered = did.iter().any(|(_, did)| *did == Did::Answered);
    assert_eq!(answered, theirs.1 == Answers || (ours.1 == Answers && theirs.1 != FindsNothing), "{did:?}");
    if let Ok(told) = std::fs::read_to_string(tools[0].dir.path().join("told")) {
        let told: serde_json::Value = serde_json::from_str(told.lines().next().unwrap()).unwrap();
        let web = root.join("web").canonicalize().unwrap();
        assert_eq!(Path::new(told["cwd"].as_str().unwrap()).canonicalize().unwrap(), web);
    }
}

/// Every way of theirs by every way of ours, a few at a time.
#[test]
fn theirs_is_asked_first_and_what_fails_gives_way() {
    let theirs = WAYS.iter().filter(|(_, way)| *way != IsAway);
    // Ours all say when they read.
    let ours = || WAYS.iter().filter(|(does, _)| *does != QUIET);
    let all: Vec<_> = theirs.flat_map(|theirs| ours().map(move |ours| (*theirs, *ours))).collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            murdock_core::work::spawn_scoped(scope, "ways", || {
                while let Some((theirs, ours)) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
                    run(*theirs, *ours);
                }
            });
        }
    });
}

/// Several of theirs, each with its folder, and that of ours.
struct Row {
    theirs: Vec<(Server, PathBuf)>,
    ours: PathBuf,
    is_ours_away: bool,
    /// How often ours was to start. One that never answers may be stopped before it has noted that itself.
    our_starts: Arc<AtomicUsize>,
    did: Arc<Mutex<Vec<(String, Did)>>>,
}

impl Shelf for Row {
    fn folder(&self, server: &Server) -> anyhow::Result<PathBuf> {
        if let Some((_, folder)) = self.theirs.iter().find(|(one, _)| one.name == server.name) {
            return Ok(folder.clone());
        }
        self.our_starts.fetch_add(1, Ordering::SeqCst);
        Ok(self.ours.clone())
    }

    fn is_here(&self, _: &Server) -> bool {
        !self.is_ours_away
    }

    fn may(&self, _: &Path) -> bool {
        true
    }

    fn listed(&self, language: &str, _: &Path, _: &Programs) -> Option<Listed> {
        let reads = self.theirs.iter().map(|(one, _)| one).filter(|one| one.languages.contains_key(language));
        Some(Listed { title: "Fake".into(), wanted: "0".into(), there: reads.cloned().collect() })
    }

    fn find(
        &self,
        program: &str,
        _: &std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString>,
        _: &Path,
    ) -> Option<PathBuf> {
        self.theirs.iter().find(|(one, _)| one.program == program).map(|(_, folder)| folder.join("tool"))
    }

    fn stood(&self, _: &Path, _: &str, server: &Server, did: Did) {
        self.did.lock().unwrap().push((server.name.clone(), did));
    }
}

/// `tools`, the last of them ours, the others theirs for `languages`.
fn row(tools: &[FakeTool], languages: &[&[&str]]) -> Keeper {
    let (ours, theirs) = tools.split_last().unwrap();
    let theirs = theirs.iter().zip(languages).enumerate().map(|(ix, (tool, languages))| {
        let (name, mut server) = (ix.to_string(), tool.server(2048));
        server.languages = languages.iter().map(|l| (l.to_string(), l.to_string())).collect();
        (Server { listed: true, name: name.clone(), program: name, ..server }, tool.dir.path().into())
    });
    let mut own = ours.server(2048);
    own.languages.insert("javascript".into(), "js".into());
    let shelf = Row {
        theirs: theirs.collect(),
        ours: ours.dir.path().into(),
        is_ours_away: false,
        our_starts: Arc::default(),
        did: Arc::default(),
    };
    Keeper::new(vec![own], shelf, ours.dir.path().join("cache"), LIMITS)
}

fn question(root: &Path, path: &str) -> Question {
    let git = Git::open(root).unwrap();
    let spot = Pressed::named("one", Some(path)).at(&git, 1, None).spot.unwrap();
    Question { git, rev: None, path: path.into(), name: "one".into(), spot, lines: 24 }
}

/// Found by review: whoever waited behind another language's question went to a tool that does not read theirs.
#[test]
fn each_that_waits_goes_to_one_that_reads_its_language() {
    let (_dir, root, _) = repo();
    files_of(&root, &[("a.js", "use(one);\n"), ("a.ts", "use(one);\n"), ("b.ts", "const one = 1;\n")]);
    let tools = [FakeTool::new(), FakeTool::new(), FakeTool::new()];
    ["dies", "finds nothing", "answers"].iter().zip(&tools).for_each(|(does, tool)| tool.does(does));
    let keeper = row(&tools, &[&["typescript", "javascript"], &["javascript"]]);
    let [js, ts] = ["a.js", "a.ts"].map(|path| keeper.ask(question(&root, path)).unwrap());
    let found = ts.answer(LONG).unwrap().unwrap();
    assert_eq!(found.iter().map(|d| d.place()).collect::<Vec<_>>(), ["b.ts:1"]);
    assert!(js.answer(LONG).unwrap().is_err(), "the second finds nothing, so the first's failure is said");
}

/// None is there, as far as that is known.
struct Bare {
    knows: bool,
}

impl Shelf for Bare {
    fn folder(&self, _: &Server) -> anyhow::Result<PathBuf> {
        anyhow::bail!("there is none")
    }

    fn is_here(&self, _: &Server) -> bool {
        false
    }

    fn may(&self, _: &Path) -> bool {
        false
    }

    fn listed(&self, _: &str, _: &Path, _: &Programs) -> Option<Listed> {
        Some(Listed { title: "Fake".into(), wanted: "theirs".into(), there: Vec::new() })
    }

    fn knows_their_folders(&self) -> bool {
        self.knows
    }
}

/// Found by review: an app started from the Dock said that a tool is not there before the login shell had told where they are.
#[test]
fn nothing_is_called_missing_while_their_folders_are_unknown() {
    let (_dir, root, _) = repo();
    files_of(&root, &[("a.ts", "use(one);\n")]);
    let cache = tempfile::tempdir().unwrap();
    for knows in [true, false] {
        let keeper = Keeper::new(Vec::new(), Bare { knows }, cache.path().into(), Limits::default());
        let says = keeper.ask(question(&root, "a.ts")).unwrap().says();
        assert_eq!(matches!(says, Some(Says::Lacks { .. })), knows, "{says:?}");
        assert_eq!(matches!(says, Some(Says::Asks { .. })), !knows, "{says:?}");
        assert!(!keeper.would_answer(&root, "a.ts"));
    }
}

/// More of theirs than any language has, and every one fails.
#[test]
fn a_long_row_that_fails_ends_at_ours() {
    let (_dir, root, _) = repo();
    files_of(&root, &[("a.ts", "use(one);\n"), ("b.ts", "const one = 1;\n")]);
    let tools = Vec::from_iter((0..=12).map(|_| FakeTool::new()));
    tools.iter().enumerate().for_each(|(ix, tool)| tool.does(if ix < 12 { "dies" } else { "answers" }));
    let keeper = row(&tools, &[&["typescript"] as &[&str]; 12]);
    let question = question(&root, "a.ts");
    let waiting = murdock_core::work::on_smallest_stack(|| keeper.ask(question).unwrap());
    let found = waiting.answer(LONG).unwrap().unwrap();
    assert_eq!(found.iter().map(|d| d.place()).collect::<Vec<_>>(), ["b.ts:1"]);
}

#[test]
fn the_check_sees_a_failure_without_a_word() {
    let seen = |found, says, started| Seen { found, says, started, is_measured: false };
    let why = || Some(Says::Silent { title: "Fake".into(), how: "stopped: it broke".into() });
    assert!(check(Fails("it broke"), FindsNothing, &seen(0, why(), [1, 1])).is_ok());
    assert!(check(Fails("it broke"), FindsNothing, &seen(0, None, [1, 1])).is_err());
    assert!(check(Fails("it broke"), Answers, &seen(0, why(), [1, 0])).is_err(), "ours was not asked");
    assert!(check(Answers, Answers, &seen(1, None, [1, 1])).is_err(), "ours was started too");
    assert!(check(Fails("it broke"), Answers, &seen(1, None, [1, 1])).is_err(), "ours is measured");
}
