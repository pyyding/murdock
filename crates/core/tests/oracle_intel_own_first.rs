//! Law: a language tool that the person has on their computer is started for a repository only by a yes
//! that was given for these tools too. An entry without that mark is no yes: nothing is started or fetched by it, and the
//! question comes again. The tool is the first program of that name in their `PATH` that lies in no checkout this app knows and in no
//! editor's folder, links followed, and no other is started. It goes before this app's own, which is asked nothing where it
//! answers. Where it gives no answer, or there is none, a sentence says so, with its name. Before the yes it is only looked
//! whether files of the names on the list for that language are in those folders: none is opened, and no folder is listed.
//! A person is asked only where the yes gets them such a tool, or this app's own.
//!
//! Source: decided 2026-12-26: the tool on the person's computer goes first, after the one yes for the project, and which
//! are there may be looked at before the question;
//! `docs/code-intelligence.md`, "The tool you have goes first"; 2026-12-28: an entry without its mark is no yes.
//! Domain: a `PATH` with folders of the person's at both ends, and between them ones of the project, of another picked
//! repository, of a worktree of each, of editors, links into them, a relative one and an empty one; in each the program, a file that is none, or
//! nothing; no yes, an entry without its mark, a yes of now, one taken back, an
//! entry without its mark after that; a click in the checkout or in its worktree; a language that this app has a tool for and one that it has
//! none for; tools that answer, refuse, end, end with words, say that something is wrong, or are of another kind.
//! Held apart: how often one is asked, and after which answers (`oracle_intel_ask_on_open.rs`), what this app's own then says (`oracle_intel_gives_way.rs`), and rows of the person's (`oracle_intel_own_tool.rs`).
//! Reference: whose folder it is, as it was made.
//! Production path: `exact::{ask, allow, take_back}` by a click, and `exact::is_worth_asking` as code is opened.
//! Prove it rejects: `the_check_sees_a_program_of_a_checkout`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use murdock_core::config::{Config, PickedRepo, RepoRef};
use murdock_core::git::Git;
use murdock_core::intel::click::Pressed;
use murdock_core::intel::exact::{self, Programs, Says};
use proptest::collection::vec;
use proptest::prelude::*;
use support::sh;
use support::tool::{FakeTool, clicks, files_of, shell_with};

/// The folders of `PATH` in that order, and whether a program in it is the person's own.
const FOLDERS: [(&str, bool); 13] = [
    ("{home}/first", true),
    ("{work}/bin", false),
    ("bin", false),
    ("", false),
    ("{other}/node_modules/.bin", false),
    ("{home}/.vscode/extensions/x/bin", false),
    ("{home}/.local/share/nvim/mason/bin", false),
    ("{home}/to-work", false),
    ("{home}/to-editor", false),
    ("{beside}/bin", false),
    ("{far}/bin", false),
    ("{home}/up/../../work/tools", false),
    ("{home}/last", true),
];

/// A file of each language, and the program the list has first for it.
const LANGUAGES: [(&str, &str, &str); 2] =
    [("typescript", "use.ts", "typescript-language-server"), ("python", "use.py", "ty")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum There {
    Nothing,
    Runs,
    IsNoProgram,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Yes {
    None,
    /// An entry without its mark.
    Unmarked,
    Now,
    TakenBack,
    /// One of now taken back, then an entry without its mark.
    UnmarkedAgain,
}

const DOES: [(&str, &str); 6] = [
    ("answers", ""),
    ("refuses", "not today"),
    ("dies", "ended by itself"),
    ("dies with words", "Error: no such version"),
    ("complains once", "it is broken"),
    ("is a linter", "does not look up declarations"),
];

#[derive(Debug, Clone)]
struct Case {
    language: usize,
    there: Vec<There>,
    yes: Yes,
    does: usize,
    /// The click is in the worktree, not in the checkout it is of.
    beside: bool,
}

struct World {
    dir: tempfile::TempDir,
    /// One for each folder.
    tools: Vec<FakeTool>,
}

impl World {
    /// With a home of its own, which is this process's from now on.
    fn new() -> World {
        let world =
            World { dir: tempfile::tempdir().unwrap(), tools: FOLDERS.map(|_| FakeTool::new()).into() };
        let home = world.home();
        for repository in ["work", "other"] {
            let root = world.dir.path().join(repository);
            std::fs::create_dir_all(&root).unwrap();
            sh(&root, &["init", "-q", "-b", "main"]);
            let two = "const one = 1;\n";
            files_of(&root, &[("a.ts", two), ("a.py", two), ("use.ts", "one;\n"), ("use.py", "one\n")]);
            sh(&root, &["add", "-A"]);
            sh(&root, &["commit", "-q", "-m", "first"]);
            let its = world.dir.path().join(if repository == "work" { "beside" } else { "far" });
            sh(&root, &["worktree", "add", "-q", its.to_str().unwrap(), "-b", "side"]);
        }
        for (at, _) in FOLDERS.iter().filter(|(at, _)| at.starts_with('{') && !at.contains("/to-")) {
            std::fs::create_dir_all(world.at(at)).unwrap();
        }
        symlink(world.at("{work}/bin"), world.at("{home}/to-work")).unwrap();
        std::fs::create_dir_all(world.at("{home}/to-editor")).unwrap();
        // Nothing else that this computer has is in the way.
        let few = home.join("few");
        std::fs::create_dir_all(&few).unwrap();
        let theirs = std::env::var_os("PATH").unwrap();
        // not started: links to programs that are there
        for name in ["git", "sh", "cat", "chmod"] {
            let is_at = std::env::split_paths(&theirs).map(|dir| dir.join(name)).find(|at| at.is_file());
            symlink(is_at.unwrap(), few.join(name)).unwrap();
        }
        let path = FOLDERS.map(|(at, _)| world.at(at)).join(":") + ":" + few.to_str().unwrap();
        shell_with(&home, &path);
        // SAFETY: nothing else runs in this process yet.
        unsafe {
            std::env::set_var("SHELL", home.join("shell"));
            std::env::set_var("HOME", &home);
            std::env::set_var("PATH", path);
        }
        // What a relative folder of `PATH` leads to is in no checkout, so that nothing else keeps it out.
        std::fs::create_dir_all(home.join("here/bin")).unwrap();
        std::env::set_current_dir(home.join("here")).unwrap();
        let other = world.dir.path().join("other");
        let repo = RepoRef::local(&other.join(".git"));
        Config::pick_repo(&PickedRepo { path: Some(other), ..PickedRepo::of(repo) }).unwrap();
        world
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    fn at(&self, text: &str) -> String {
        let dir = self.dir.path().display().to_string();
        ["home", "work", "other", "beside", "far"]
            .iter()
            .fold(text.to_string(), |text, one| text.replace(&format!("{{{one}}}"), &format!("{dir}/{one}")))
    }

    fn put(&self, case: &Case) {
        let elsewhere = self.home().join(".vscode/extensions/y");
        std::fs::create_dir_all(&elsewhere).unwrap();
        for (ix, (at, _)) in FOLDERS.iter().enumerate() {
            let at = match *at {
                "bin" | "" => self.home().join("here").join(at),
                at => PathBuf::from(self.at(at)),
            };
            let name = LANGUAGES[case.language].2;
            for (_, _, name) in LANGUAGES {
                // What a link of the last case led to goes too.
                let _ = std::fs::remove_file(at.join(name));
            }
            self.tools[ix].does(DOES[case.does].0);
            match (case.there[ix], at.ends_with("to-editor")) {
                (There::Nothing, _) => {}
                (There::IsNoProgram, _) => std::fs::write(at.join(name), "#!/bin/sh\n").unwrap(),
                (There::Runs, false) => self.tools[ix].is_called(&at, name),
                (There::Runs, true) => {
                    self.tools[ix].is_called(&elsewhere, name);
                    symlink(elsewhere.join(name), at.join(name)).unwrap();
                }
            }
        }
    }

    fn started(&self) -> Vec<usize> {
        self.tools.iter().map(|tool| tool.ran().len()).collect()
    }

    /// The folders of `PATH`, but for those in the checkout that is read.
    fn folders(&self) -> Vec<PathBuf> {
        let all = FOLDERS
            .iter()
            .filter(|(at, _)| at.starts_with('{') && !at.contains("work") && !at.contains("beside"));
        all.map(|(at, _)| PathBuf::from(self.at(at)))
            .chain([self.home().join(".vscode/extensions/y")])
            .collect()
    }

    fn click(&self, case: &Case) -> Seen {
        let before = self.started();
        let root = if case.beside { self.dir.path().join("beside") } else { self.work() };
        let git = Git::open(&root).unwrap();
        let pressed = Pressed::named("one", Some(LANGUAGES[case.language].1)).at(&git, 1, None);
        let opens = Opens::in_these(&self.folders());
        let is_asked = exact::is_worth_asking(&root, LANGUAGES[case.language].1);
        let (_, is_exact, says) = clicks(&git, pressed);
        let after = self.started();
        let started = (0..FOLDERS.len()).filter(|ix| after[*ix] > before[*ix]).collect();
        Seen { is_exact, says, started, is_asked, opened: opens.seen() }
    }
}

#[derive(Debug)]
struct Seen {
    is_exact: bool,
    says: Option<Says>,
    started: BTreeSet<usize>,
    /// The question comes by itself.
    is_asked: bool,
    /// What was opened in those folders.
    opened: Vec<String>,
}

/// Tells what is opened in some folders, and that one of them is listed.
#[cfg(target_os = "linux")]
struct Opens(std::fs::File);

#[cfg(target_os = "linux")]
impl Opens {
    fn in_these(folders: &[PathBuf]) -> Opens {
        use std::os::fd::FromRawFd;
        use std::os::unix::ffi::OsStrExt;
        // SAFETY: the file is this one's alone, and each path ends with a nought.
        unsafe {
            let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            assert!(fd >= 0);
            for at in folders {
                let at = std::ffi::CString::new(at.as_os_str().as_bytes()).unwrap();
                assert!(libc::inotify_add_watch(fd, at.as_ptr(), libc::IN_OPEN | libc::IN_ACCESS) >= 0);
            }
            Opens(std::fs::File::from_raw_fd(fd))
        }
    }

    fn seen(mut self) -> Vec<String> {
        let mut read = vec![0; 64 * 1024];
        let len = std::io::Read::read(&mut self.0, &mut read).unwrap_or(0);
        let (mut at, mut all) = (0, Vec::new());
        while at < len {
            let name = u32::from_ne_bytes(read[at + 12..at + 16].try_into().unwrap()) as usize;
            let its = String::from_utf8_lossy(&read[at + 16..at + 16 + name]);
            all.push(its.trim_end_matches('\0').to_string());
            at += 16 + name;
        }
        all
    }
}

#[cfg(not(target_os = "linux"))]
struct Opens;

#[cfg(not(target_os = "linux"))]
impl Opens {
    fn in_these(_: &[PathBuf]) -> Opens {
        Opens
    }

    fn seen(self) -> Vec<String> {
        Vec::new()
    }
}

/// Whose turn it is, by whose folders they are.
fn first(case: &Case) -> Option<usize> {
    (0..FOLDERS.len()).find(|ix| FOLDERS[*ix].1 && case.there[*ix] == There::Runs)
}

fn check(case: &Case, seen: &Seen) -> Result<(), String> {
    let (is_ours, program) = (LANGUAGES[case.language].0 == "typescript", LANGUAGES[case.language].2);
    let may = case.yes == Yes::Now;
    let theirs = first(case).filter(|_| may);
    let (does, words) = DOES[case.does];
    let is_right = match (theirs, &seen.says) {
        (Some(_), None) => does == "answers" && seen.is_exact,
        // This app's own is on its way or was not to be had, and that is said where nothing stopped.
        (Some(_), Some(says)) => {
            let why = says.is_over().unwrap_or_default();
            does != "answers" && !seen.is_exact && why.contains(program) && why.contains(words)
        }
        (None, Some(Says::Asks { mine: None, .. })) => !may && (is_ours || first(case).is_some()),
        (None, Some(Says::Missing { .. } | Says::Fetching { .. })) => is_ours && may,
        (None, Some(Says::Lacks { why, .. })) => !is_ours && first(case).is_none() && why.contains(program),
        (None, _) => false,
    };
    let is_right = is_right && seen.started == BTreeSet::from_iter(theirs);
    let is_asked = matches!(case.yes, Yes::None | Yes::Unmarked) && (is_ours || first(case).is_some());
    if !is_right {
        return Err(format!("{theirs:?} was to start: {seen:#?}"));
    }
    if seen.is_asked != is_asked {
        return Err(format!("asked by itself: {}, and not {is_asked}", seen.is_asked));
    }
    match theirs.is_some() || seen.opened.is_empty() {
        true => Ok(()),
        false => Err(format!("opened without a yes: {:?}", seen.opened)),
    }
}

fn run(world: &World, case: &Case) -> Result<(), String> {
    exact::allowed().iter().for_each(|yes| exact::take_back(yes).unwrap());
    world.put(case);
    let own = exact::repository_of(&world.work()).unwrap();
    Config::write_runs_no_tools_in(&own, false).unwrap();
    match case.yes {
        Yes::None => {}
        Yes::Unmarked => drop(Config::write_runs_tools_in(&own, true).unwrap()),
        Yes::Now => drop(support::allow(&world.work()).unwrap()),
        Yes::TakenBack | Yes::UnmarkedAgain => {
            support::allow(&world.work()).unwrap();
            exact::take_back(&own).unwrap();
            if case.yes == Yes::UnmarkedAgain {
                Config::write_runs_tools_in(&own, true).unwrap();
            }
        }
    }
    check(case, &world.click(case))
}

fn case() -> impl Strategy<Value = Case> {
    let there = prop_oneof![2 => Just(There::Nothing), 5 => Just(There::Runs), 1 => Just(There::IsNoProgram)];
    let yes = prop_oneof![
        1 => Just(Yes::None),
        1 => Just(Yes::Unmarked),
        1 => Just(Yes::TakenBack),
        1 => Just(Yes::UnmarkedAgain),
        6 => Just(Yes::Now),
    ];
    let does = prop_oneof![1 => Just(0), 1 => 1..DOES.len()];
    let all = (0..LANGUAGES.len(), vec(there, FOLDERS.len()), yes, does, any::<bool>());
    all.prop_map(|(language, there, yes, does, beside)| Case { language, there, yes, does, beside })
}

/// One test, as it has a home of its own.
#[test]
fn a_tool_of_the_persons_goes_first_and_only_by_a_yes_that_says_so() {
    let world = World::new();
    let all = |there| vec![there; FOLDERS.len()];
    // One that is where every computer may have it stands in for none at all, which is not judged there.
    let known = Programs::known(&world.work());
    let has_none = LANGUAGES.map(|(language, ..)| known.there(language).is_empty());
    for language in 0..LANGUAGES.len() {
        for does in 0..DOES.len() {
            let case = Case { language, there: all(There::Runs), yes: Yes::Now, does, beside: does % 2 == 1 };
            run(&world, &case).unwrap_or_else(|e| panic!("{case:?}: {e}"));
        }
    }
    let config = ProptestConfig { cases: oracle::config().cases / 16, ..oracle::config() };
    let mut runner = proptest::test_runner::TestRunner::new(config);
    let done = runner.run(&case(), |case| {
        world.put(&case);
        prop_assume!(first(&case).is_some() || has_none[case.language]);
        run(&world, &case).map_err(TestCaseError::fail)
    });
    exact::stop();
    if let Err(e) = done {
        panic!("{e}");
    }
}

#[test]
fn the_check_sees_a_program_of_a_checkout() {
    let mut there = vec![There::Nothing; FOLDERS.len()];
    (there[1], there[12]) = (There::Runs, There::Runs);
    let case = |yes| Case { language: 1, there: there.clone(), yes, does: 0, beside: false };
    let seen = |started| Seen {
        is_exact: true,
        says: None,
        started: BTreeSet::from([started]),
        is_asked: false,
        opened: Vec::new(),
    };
    assert!(check(&case(Yes::Now), &seen(12)).is_ok());
    assert!(check(&case(Yes::Now), &seen(1)).is_err(), "the project's own was started");
    assert!(check(&case(Yes::Unmarked), &seen(12)).is_err(), "nobody said yes to it");
    let silent = Seen { is_exact: false, ..seen(12) };
    assert!(check(&Case { does: 2, ..case(Yes::Now) }, &silent).is_err(), "it failed without a word");
    let asks = || Says::Asks { title: "Python".into(), around: Vec::new(), mine: None };
    let before = |is_asked, opened: &[&str]| Seen {
        is_exact: false,
        says: Some(asks()),
        started: BTreeSet::new(),
        is_asked,
        opened: opened.iter().map(|name| name.to_string()).collect(),
    };
    assert!(check(&case(Yes::None), &before(true, &[])).is_ok());
    assert!(check(&case(Yes::None), &before(false, &[])).is_err(), "nobody was asked");
    assert!(check(&case(Yes::None), &before(true, &["ty"])).is_err(), "it was opened before the yes");
    assert!(check(&case(Yes::Unmarked), &before(true, &[])).is_ok());
    assert!(check(&case(Yes::Unmarked), &before(false, &[])).is_err(), "nobody was asked again");
    assert!(check(&case(Yes::TakenBack), &before(true, &[])).is_err(), "they had said no");
    let ours = Case { language: 0, ..case(Yes::Unmarked) };
    let fetches =
        Seen { says: Some(Says::Missing { title: "TypeScript".into(), why: None }), ..before(true, &[]) };
    assert!(check(&ours, &fetches).is_err(), "it went on to fetch one");
    let nothing = Case { there: vec![There::Nothing; FOLDERS.len()], ..case(Yes::None) };
    assert!(check(&nothing, &before(true, &[])).is_err(), "the yes gets nothing");
}

#[cfg(target_os = "linux")]
#[test]
fn what_is_opened_is_seen() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ty"), "x").unwrap();
    let opens = |f: &dyn Fn()| {
        let opens = Opens::in_these(&[dir.path().to_path_buf()]);
        f();
        opens.seen()
    };
    assert!(opens(&|| assert!(dir.path().join("ty").metadata().unwrap().is_file())).is_empty());
    assert!(opens(&|| drop(std::fs::read(dir.path().join("ty")).unwrap())).contains(&"ty".to_string()));
    assert!(!opens(&|| assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1)).is_empty());
}
