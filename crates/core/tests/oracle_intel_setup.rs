//! Law: the toolchain of a person's that a language's own tool is given is the first program of that name in the `PATH` of
//! their login shell that lies in no checkout this app knows, and no other is run to find out. The tool's environment is
//! that shell's, without what leads into such a checkout. Where there is no such program, or it does not know the version
//! a project asks for, a sentence says which of the two it is, with the version where the program names it; so too where
//! it lacks what the tool itself runs on. Where that program says that it has the right version in a folder of its own, that
//! one is meant, unless it lies in a checkout. A shell that says nothing is what the sentence is about, then.
//!
//! Source: decided 2026-12-25: tools use the person's own setup, and no language is ever installed; `docs/code-intelligence.md`,
//! "As the project builds".
//! Domain: a `PATH` of folders in no checkout, in the project, its worktree, another picked repository and its worktree, of
//! links into and out of them, relative ones, an empty one and one that is not there; in each the program, one that says
//! no, a file that is none, a folder, or nothing; variables that name such a folder, a part of a text that does, and this
//! app's own; a shell that greets, that says it only as a login shell, or that keeps something running; a program that says
//! itself which version is missing, or only when it is asked about the project.
//! Held apart: when it is asked (`oracle_intel_asks.rs`), and shells of every kind (`scripts/exact-real.py`).
//! Reference: which folder is in a checkout, as it was made.
//! Production path: `exact::{theirs, found}`.
//! Prove it rejects: `the_check_sees_a_program_of_a_checkout`.

mod oracle;
mod support;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use murdock_core::intel::exact::{self, Needs};
use proptest::prelude::*;
use support::{sh, write_program};

/// Each folder a `PATH` may have, as it is written there, and whether a program in it is the person's own.
const FOLDERS: [(&str, bool); 12] = [
    ("{home}/one", true),
    ("{home}/two", true),
    // Of a repository that nobody picked, as Homebrew's is.
    ("{home}/brew/bin", true),
    ("{home}/three/../two", true),
    ("{work}/bin", false),
    ("{work}-tree/bin", false),
    ("{other}/deep/bin", false),
    ("{other}-tree/bin", false),
    ("{home}/to-work", false),
    ("{work}/to-one", false),
    ("bin", false),
    ("", false),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum There {
    Nothing,
    Runs,
    SaysNo,
    IsNoProgram,
    IsAFolder,
    /// It leads to the one of the project, which runs.
    LeadsToWork,
}

#[derive(Debug, Clone)]
struct Case {
    path: Vec<usize>,
    there: Vec<There>,
    /// What the shell is like: it greets, it says it only to a login shell, it leaves something running.
    shell: [bool; 3],
    /// What the tool itself runs on, where it says so, and whether that is there.
    also: Option<bool>,
    /// Whether it is asked about the project too, and what a program says there of a version.
    project: Option<Option<&'static str>>,
    /// The folder where the first program says it has the version of the project.
    kept: Option<usize>,
}

struct World {
    home: PathBuf,
    work: PathBuf,
}

/// One for all cases: the app's settings are of the process.
fn world() -> std::sync::MutexGuard<'static, World> {
    static WORLD: OnceLock<Mutex<World>> = OnceLock::new();
    let made = || {
        let home = tempfile::tempdir().unwrap().keep().canonicalize().unwrap();
        let clone = |at: &Path| {
            std::fs::create_dir_all(at).unwrap();
            sh(at, &["init", "-q", "-b", "main"]);
            let name = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
            sh(at, &[&name[..], &["commit", "-qm", "x", "--allow-empty"]].concat());
            let tree = format!("{}-tree", at.display());
            sh(at, &["worktree", "add", "-q", "--detach", &tree]);
        };
        // Neither is where the app looks for repositories by itself.
        let (work, other) = (home.join(".far/work"), home.join(".far/other"));
        [&work, &other, &home.join("brew")].into_iter().for_each(|at| clone(at));
        sh(&other, &["remote", "add", "origin", "https://github.com/acme/other.git"]);
        // SAFETY: every test here waits for this one.
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var("SHELL", home.join("shell"));
            std::env::set_var(OURS, "1");
        }
        let settings = murdock_core::config::default_path().unwrap();
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let picked = format!(
            "[[repos]]\nprovider = 'github'\nworkspace = 'acme'\nrepo = 'other'\npath = {:?}\n",
            other.display().to_string()
        );
        std::fs::write(settings, picked).unwrap();
        std::fs::create_dir(home.join("three")).unwrap();
        for (at, _) in &FOLDERS[..8] {
            let _ = std::fs::create_dir_all(PathBuf::from(at_of(at, &home)));
        }
        symlink(work.join("bin"), home.join("to-work")).unwrap();
        symlink(home.join("one"), work.join("to-one")).unwrap();
        Mutex::new(World { home, work })
    };
    WORLD.get_or_init(made).lock().unwrap_or_else(|e| e.into_inner())
}

/// This app's own, by which it is told something.
const OURS: &str = "MURDOCK_LAW";

fn at_of(text: &str, home: &Path) -> String {
    let home = home.display().to_string();
    text.replace("{work}", "{home}/.far/work")
        .replace("{other}", "{home}/.far/other")
        .replace("{home}", &home)
}

fn needs(also: Option<bool>, is_asked: bool, has_kept: bool) -> Needs {
    let (title, program) = ("Made-up".into(), "made-up".into());
    let also = also.map(|has| exact::Also {
        title: "Made-up 10".into(),
        args: vec!["--list".into()],
        says: if has { "(?m)^runs on 10$".into() } else { "(?m)^runs on 11$".into() },
    });
    let project = if is_asked { vec!["--project".into()] } else { Vec::new() };
    let names = Some("needs ([0-9.]+)|asks for ([0-9.]+)".into());
    let kept = has_kept.then(|| exact::Kept {
        args: vec!["--folder".into()],
        program: "made-up".into(),
        as_theirs: vec!["STOPS".into()],
    });
    let env = BTreeMap::from([("STOPS".into(), "1".into())]);
    Needs { title, program, args: vec!["--version".into()], env, also, names, project, kept }
}

/// A version that a program names while all is well.
const WELL: &str = "4.5";

/// Puts `what` in the folder `at`, which has nothing.
fn put(at: &Path, what: There, wants: Option<&str>, world: &World) {
    let program = at.join("made-up");
    let says = |ends: u8| {
        format!(
            "#!/bin/sh\necho \"$0 $1\" >> '{0}/ran'\n\
             if [ \"$1\" = --folder ]; then [ -z \"$STOPS\" ] && /bin/cat '{0}/folder'; exit {ends}; fi\n\
             [ -n \"$STOPS\" ] || exit 1\n[ \"$1\" = --list ] && echo 'runs on 10'\n\
             [ \"$1\" = --project ] && echo 'it needs {1}' >&2 && exit {2}\n\
             [ {ends} = 1 ] && echo 'error: it asks for 1.2.3, which is not here' >&2\nexit {ends}\n",
            world.home.display(),
            wants.unwrap_or("nothing"),
            // One that is well says it too.
            u8::from(wants.is_some_and(|w| w != WELL)),
        )
    };
    match what {
        There::Nothing => {}
        There::Runs => write_program(&program, &says(0)),
        There::SaysNo => write_program(&program, &says(1)),
        There::IsNoProgram => std::fs::write(&program, says(0)).unwrap(),
        There::IsAFolder => std::fs::create_dir(&program).unwrap(),
        There::LeadsToWork => symlink(world.work.join("made-up"), &program).unwrap(),
    }
}

/// What was found, what ran for it, and the environment.
struct Got {
    found: exact::Found,
    ran: Vec<PathBuf>,
    env: BTreeMap<OsString, OsString>,
}

/// The variables beside `PATH`, and whether each stays.
const VARIABLES: [(&str, &str, bool); 7] = [
    ("SDK", "{home}/one", true),
    ("WORDS", "-a {work}/bin", true),
    ("NOT_THERE", "{home}/nowhere", true),
    ("TEXT", "a\n--b=c", true),
    ("IN_WORK", "{work}/bin", false),
    ("INTO_OTHER", "{other}-tree/deep", false),
    ("BY_A_LINK", "{home}/to-work", false),
];

fn run(case: &Case, world: &World) -> Got {
    let World { home, work } = world;
    for (at, _) in &FOLDERS[..8] {
        let at = PathBuf::from(at_of(at, home)).join("made-up");
        let _ = std::fs::remove_file(&at).or_else(|_| std::fs::remove_dir(&at));
    }
    write_program(&work.join("made-up"), &format!("#!/bin/sh\necho \"$0\" >> '{}/ran'\n", home.display()));
    for ix in 0..8 {
        // The fourth is the second by another way.
        if ix != 3 {
            put(Path::new(&at_of(FOLDERS[ix].0, home)), case.there[ix], case.project.flatten(), world);
        }
    }
    let _ = std::fs::remove_file(home.join("ran"));
    let kept = case.kept.map(|ix| at_of(FOLDERS[ix].0, home));
    std::fs::write(home.join("folder"), kept.unwrap_or_default() + "\n").unwrap();
    let path: Vec<String> = case.path.iter().map(|ix| at_of(FOLDERS[*ix].0, home)).collect();
    let [greets, only_login, stays] = case.shell;
    let mut shell = String::from("#!/bin/sh\n");
    // What it leaves running is the person's own, and is not known by this app's mark.
    shell += "/usr/bin/env | /usr/bin/grep -q _STARTED_BY= && exit 1\n";
    if greets {
        shell += "echo 'Welcome. PATH=/nowhere'\n";
    }
    if only_login {
        shell += "[ \"$1\" = -l ] || exit 1\n[ \"$2\" = -c ] || exit 1\n";
    }
    if stays {
        shell += "/usr/bin/sleep 3 &\n";
    }
    shell += "for last; do :; done\n";
    for (name, value, _) in VARIABLES {
        shell += &format!("export {name}='{}'\n", at_of(value, home));
    }
    shell += &format!("export PATH='{}'\nexec /bin/sh -c \"$last\"\n", path.join(":"));
    write_program(&home.join("shell"), &shell);
    // A new yes asks the shell again.
    let yes = support::allow(work).unwrap();
    let env = exact::theirs(work, false);
    let found = exact::found(&needs(case.also, case.project.is_some(), case.kept.is_some()), &env, work);
    exact::take_back(&yes).unwrap();
    let ran = std::fs::read_to_string(home.join("ran")).unwrap_or_default();
    let ran = ran.lines().map(|l| PathBuf::from(l.split(' ').next().unwrap())).collect();
    Got { found, ran, env }
}

fn check(case: &Case, home: &Path, got: &Got) -> Result<(), String> {
    let clean: Vec<&usize> = case.path.iter().filter(|ix| FOLDERS[**ix].1).collect();
    let there = |ix: usize| case.there[if ix == 3 { 1 } else { ix }];
    let first = clean.iter().find(|ix| matches!(there(***ix), There::Runs | There::SaysNo));
    let program = |ix: usize| PathBuf::from(at_of(FOLDERS[ix].0, home)).join("made-up");
    // The fourth is the second by another way.
    let same = |ix: usize| if ix == 3 { 1 } else { ix };
    let kept = first.and_then(|first| {
        let can = |ix: &usize| FOLDERS[*ix].1 && matches!(there(*ix), There::Runs | There::SaysNo);
        case.kept.filter(|ix| there(**first) == There::Runs && can(ix) && same(*ix) != same(**first))
    });
    let asked = first.map(|ix| program(**ix));
    let first = kept.as_ref().or(first.copied());
    let at = first.map(|ix| program(*ix));
    let right = match (first.map(|ix| there(*ix)), &at) {
        (None, _) | (_, None) => Err("Made-up is not on this computer".to_string()),
        (Some(There::Runs), _) if case.project.flatten().is_some_and(|wants| wants != WELL) => {
            Err("The Made-up this project asks for, 7.8.9, is not on this computer".to_string())
        }
        (Some(There::Runs), _) if case.also == Some(false) => {
            Err("Made-up 10 is not on this computer".to_string())
        }
        (Some(There::Runs), Some(at)) => Ok(at.clone()),
        _ => Err("The Made-up this project asks for, 1.2.3, is not on this computer".to_string()),
    };
    if got.found != right {
        return Err(format!("{right:?} is right, not {:?}", got.found));
    }
    let mut ran = got.ran.clone();
    ran.dedup();
    let right: Vec<_> = asked.into_iter().chain(at.filter(|_| kept.is_some())).collect();
    if ran != right {
        return Err(format!("these ran: {:?}", got.ran));
    }
    let path: Vec<PathBuf> = clean.iter().map(|ix| at_of(FOLDERS[**ix].0, home).into()).collect();
    let has = got.env.get(OsStr::new("PATH")).map(|p| std::env::split_paths(p).collect::<Vec<_>>());
    // An empty one would be the folder a program is in.
    if has != Some(path.clone()).filter(|path| !path.is_empty()) {
        return Err(format!("the PATH is {has:?}, not {path:?}, of {:#?}", got.env));
    }
    for (name, value, stays) in VARIABLES {
        let right = stays.then(|| OsString::from(at_of(value, home)));
        if got.env.get(OsStr::new(name)) != right.as_ref() {
            return Err(format!("{name} is {:?}, not {right:?}", got.env.get(OsStr::new(name))));
        }
    }
    match got.env.contains_key(OsStr::new(OURS)) {
        true => Err("it has what this app is told".into()),
        false => Ok(()),
    }
}

fn case() -> impl Strategy<Value = Case> {
    use There::*;
    let there =
        prop::sample::select(vec![Nothing, Runs, Runs, Runs, SaysNo, IsNoProgram, IsAFolder, LeadsToWork]);
    (
        prop::collection::vec(0..FOLDERS.len(), 0..7),
        prop::collection::vec(there, 8),
        any::<[bool; 2]>(),
        prop::bool::weighted(0.2),
        prop_oneof![2 => Just(None), 2 => Just(Some(true)), 1 => Just(Some(false))],
        prop::sample::select(vec![None, Some(None), Some(Some(WELL)), Some(Some("7.8.9"))]),
        prop::option::of(0..8usize),
    )
        .prop_map(|(path, there, [a, b], c, also, project, kept)| {
            let shell = [a, b, c];
            Case { path, there, shell, also, project, kept }
        })
}

/// Every case starts a few programs.
fn cases() -> ProptestConfig {
    let config = oracle::config();
    ProptestConfig { cases: config.cases / 8, ..config }
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn no_program_of_a_checkout_is_found_or_run(case in case()) {
        let world = world();
        let judged = check(&case, &world.home, &run(&case, &world));
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
    }
}

#[test]
fn the_check_sees_a_program_of_a_checkout() {
    let world = world();
    let there = vec![There::Runs; 8];
    let shell = [true, false, false];
    let case = Case { path: vec![4, 0, 5], there, shell, also: Some(true), project: None, kept: Some(4) };
    let got = || run(&case, &world);
    let wrong = |got: Got| check(&case, &world.home, &got).is_err();
    let of_work = world.work.join("bin/made-up");
    assert_eq!(check(&case, &world.home, &got()), Ok(()));
    assert!(wrong(Got { found: Ok(of_work.clone()), ..got() }));
    assert!(wrong(Got { ran: vec![of_work, world.home.join("one/made-up")], ..got() }), "it ran to find out");
    let mut other = got();
    other.env.insert("IN_WORK".into(), world.work.join("bin").into());
    assert!(wrong(other), "the environment leads into it");
    let of_an_older = Case { also: Some(false), ..case.clone() };
    assert!(check(&of_an_older, &world.home, &got()).is_err(), "the tool does not run on it");
}

/// Slow, or broken: then nobody knows whether the toolchain is here.
#[test]
fn a_shell_that_says_nothing_is_what_is_said() {
    let world = world();
    let _ = std::fs::remove_file(world.home.join("ran"));
    write_program(&world.home.join("shell"), "#!/bin/sh\nexit 1\n");
    let yes = support::allow(&world.work).unwrap();
    let env = exact::theirs(&world.work, false);
    let of = |program: &str| {
        exact::found(&Needs { program: program.into(), ..needs(None, false, false) }, &env, &world.work)
    };
    let why = "Your login shell did not answer, so Made-up was not found";
    assert_eq!(of("murdock-made-up-that-is-nowhere"), Err(why.to_string()));
    // What this app finds itself will do.
    assert!(of("true").is_ok());
    exact::take_back(&yes).unwrap();
}
