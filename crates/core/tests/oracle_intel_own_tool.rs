//! Law: a language's own tool that the person named runs for a repository only while its row, as it passed its try, has the
//! person's yes there; the question names that row. A row that is written and not tried, that fails its try, or that was
//! changed since the yes, does not run, and no tool of this app does in place of a row that waits for its yes. What a yes
//! is taken back for, and what is removed or replaced, has ended. Nothing that lies in a repository names a tool, is started
//! or stands in for the person's program.
//!
//! Source: decided 2026-12-26: a repository can never name a tool, or a pack that runs one or replaces one: only the
//! person's own settings folder counts, and a tool still needs the project's yes; `code-intelligence.md`, "A language the person taught".
//! Domain: two repositories, each with rows, kept rows, settings and programs of its own in every place the person has them;
//! three rows for a language that this app has a tool for, one of which finds nothing; writing, trying, removing, both kinds
//! of yes, taking back and clicks, in any order. Held apart: what is fetched (`oracle_intel_exact.rs`), repositories in one another
//! (`oracle_intel_asks.rs`), and what a row may say (`intel_own_tool.rs`).
//! Reference: the row that passed last, and the rows and repositories a yes was said for.
//! Production path: `taught::{take_up, remove}`, `exact::{ask, allow, allow_mine, take_back}`.
//! Prove it rejects: `the_check_sees_a_row_that_runs_without_its_yes`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use murdock_core::config::{Config, PickedRepo, RepoRef};
use murdock_core::git::Git;
use murdock_core::intel::click::Pressed;
use murdock_core::intel::exact::{self, Says};
use murdock_core::intel::ready::{self, Pace, Shelf, Wanted};
use murdock_core::intel::taught;
use proptest::collection::vec;
use proptest::prelude::*;
use support::tool::{FakeTool, Nothing, clicks, files_of, shell_with, soon};
use support::{sh, write_program};

const LANGUAGE: &str = "typescript";
/// The last one finds nothing, so that its try fails.
const ROWS: usize = 3;
const REPOSITORIES: usize = 2;

#[derive(Debug, Clone)]
enum Op {
    Write(usize),
    Try,
    Remove,
    /// To all tools, as Settings › Repositories gives it.
    Yes(usize),
    /// To what the question names.
    YesToMine(usize),
    TakeBack(usize),
    Click(usize),
}

struct World {
    dir: tempfile::TempDir,
    rows: Vec<FakeTool>,
    languages: PathBuf,
}

fn row(tool: &Path) -> String {
    format!(
        "format = 1\ntitle = \"Mine\"\n[tool]\nprogram = \"tstool\"\nargs = ['{}']\n\
         [[try]]\nclick = \"use.ts:1 two\"\nlands = \"a.ts:2\"\n",
        tool.display()
    )
}

impl World {
    /// With a home of its own, which is this process's from now on.
    fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        // Theirs leads into the repositories too, as some make it do.
        let path: String =
            (0..REPOSITORIES).map(|n| format!("{}/repository-{n}/bin:", dir.path().display())).collect();
        let path = format!(".:bin:node_modules/.bin:{path}{}/bin", home.display());
        shell_with(&home, &path);
        // SAFETY: nothing else runs in this process yet.
        unsafe {
            std::env::set_var("SHELL", home.join("shell"));
            std::env::set_var("HOME", &home);
        }
        let rows: Vec<FakeTool> = (0..ROWS).map(|_| FakeTool::new()).collect();
        rows[ROWS - 1].does("finds nothing");
        write_program(&home.join("bin/tstool"), &std::fs::read_to_string(rows[0].program()).unwrap());
        let languages = taught::folder().unwrap();
        assert!(languages.starts_with(&home), "{}", languages.display());
        let world = World { dir, rows, languages };
        (0..REPOSITORIES).for_each(|n| world.repository(n));
        world
    }

    fn root(&self, repository: usize) -> PathBuf {
        self.dir.path().join(format!("repository-{repository}"))
    }

    fn marker(&self) -> PathBuf {
        self.dir.path().join("started")
    }

    /// One that says of a tool all that a person's settings say, and has a program of the same name wherever one is looked for.
    fn repository(&self, n: usize) {
        let root = self.root(n);
        std::fs::create_dir(&root).unwrap();
        sh(&root, &["init", "-q", "-b", "main"]);
        files_of(&root, &[("a/x.ts", "export const two = 1;\n"), ("use.ts", "one();\ntwo();\n")]);
        let own = exact::repository_of(&root).unwrap();
        let named = row(&root);
        let table: toml::Table = toml::from_str(&named).unwrap();
        let mine = exact::which(LANGUAGE, "Mine", &table["tool"]).unwrap();
        let kept = format!(
            "[{LANGUAGE}]\ntitle = \"Mine\"\n[{LANGUAGE}.tool]\nprogram = \"tstool\"\nargs = ['{}']\n",
            root.display()
        );
        let yes = format!(
            "[[runs_tools_in]]\nclone = {0:?}\n[[runs_own_tools]]\nclone = {0:?}\ntools = [\"* on this computer\", \"{LANGUAGE} {1}\"]\n",
            own.clone, mine.row
        );
        for at in ["", ".murdock/", ".config/murdock/"] {
            let files = [
                (format!("{at}languages/{LANGUAGE}/language.toml"), &named),
                (format!("{at}languages/{LANGUAGE}/sample/use.ts"), &"two();\n".to_string()),
                (format!("{at}languages/tools.toml"), &kept),
                (format!("{at}config.toml"), &yes),
            ];
            files.iter().for_each(|(path, text)| files_of(&root, &[(path, text)]));
        }
        for at in ["tstool", "bin/tstool", "node_modules/.bin/tstool"] {
            std::fs::create_dir_all(root.join(at).parent().unwrap()).unwrap();
            write_program(&root.join(at), &format!("#!/bin/sh\necho x >> '{}'\n", self.marker().display()));
        }
        sh(&root, &["add", "-A"]);
        sh(&root, &["commit", "-qm", "x"]);
        // The app lists it: what it does not know is no more to it than another folder in the person's `PATH`.
        let repo = RepoRef::local(&root.join(".git"));
        Config::pick_repo(&PickedRepo { path: Some(root), ..PickedRepo::of(repo) }).unwrap();
    }

    fn write(&self, n: usize) {
        let dir = self.languages.join(LANGUAGE);
        let text = row(self.rows[n].dir.path());
        std::fs::create_dir_all(&dir).unwrap();
        files_of(
            &dir,
            &[
                (taught::FILE, &text),
                ("sample/a.ts", "const one = 1;\nconst two = 2;\n"),
                ("sample/use.ts", "two();\n"),
            ],
        );
    }

    fn packs(&self) -> PathBuf {
        self.dir.path().join("packs")
    }

    fn click(&self, repository: usize) -> Seen {
        let git = Git::open(&self.root(repository)).unwrap();
        let pressed = Pressed::named("two", Some("use.ts")).at(&git, 2, None);
        let (peeked, is_exact, says) = clicks(&git, pressed);
        Seen { is_exact, count: peeked.found.len(), says, alive: self.alive() }
    }

    /// The rows that a process runs of.
    fn alive(&self) -> BTreeSet<usize> {
        (0..ROWS).filter(|n| self.rows[*n].alive() > 0).collect()
    }
}

#[derive(Debug)]
struct Seen {
    is_exact: bool,
    count: usize,
    says: Option<Says>,
    alive: BTreeSet<usize>,
}

/// The row that may run and those that do.
fn runs_only(may: Option<usize>, alive: &BTreeSet<usize>) -> Result<(), String> {
    match alive.iter().all(|n| Some(*n) == may) {
        true => Ok(()),
        false => Err(format!("{alive:?} run, and {may:?} may")),
    }
}

/// What a click has to say: `kept` is the row that passed last, `may` whether it has both yeses there, and `any` whether the
/// repository has the one for every tool.
fn check(seen: &Seen, kept: Option<usize>, may: bool, any: bool) -> Result<(), String> {
    let is_right = match (kept, may) {
        (Some(n), true) => seen.is_exact && seen.says.is_none() && seen.alive.contains(&n),
        (Some(_), false) => {
            matches!(&seen.says, Some(Says::Asks { title, mine: Some(mine), .. })
                if title == "Mine" && mine.language == LANGUAGE && mine.runs.starts_with("tstool "))
        }
        // This app's own, which nobody has fetched here.
        (None, _) if any => matches!(&seen.says, Some(Says::Missing { .. } | Says::Fetching { .. })),
        (None, _) => matches!(&seen.says, Some(Says::Asks { mine: None, .. })),
    };
    let is_right = is_right && seen.count == 1 && (seen.is_exact == (kept.is_some() && may));
    if is_right { Ok(()) } else { Err(format!("kept {kept:?}, may {may}, any {any}: {seen:#?}")) }
}

fn run(world: &World, ops: &[Op]) -> Result<(), String> {
    exact::allowed().iter().for_each(|yes| exact::take_back(yes).unwrap());
    let _ = taught::remove(LANGUAGE, &world.languages, &world.packs());
    let (mut written, mut kept) = (None, None);
    let mut any = [false; REPOSITORIES];
    let mut mine: BTreeSet<(usize, usize)> = BTreeSet::new();
    let _ = std::fs::remove_dir_all(world.languages.join(LANGUAGE));
    for op in ops {
        let wrong = |e: String| format!("{op:?}: {e}");
        match *op {
            Op::Write(n) => {
                world.write(n);
                written = Some(n);
            }
            Op::Try => {
                let tried = taught::take_up(LANGUAGE, &world.languages, &world.packs()).unwrap();
                let passed = tried.tool.as_ref().is_some_and(|tool| tool.ok);
                if passed != written.is_some_and(|n| n + 1 < ROWS) {
                    return Err(wrong(format!("{written:?} is written: {tried:#?}")));
                }
                // With no folder there is nothing to take up, and what passed stays.
                if written.is_some() {
                    kept = written.filter(|_| passed);
                }
            }
            Op::Remove => {
                let is_gone = taught::remove(LANGUAGE, &world.languages, &world.packs()).is_ok();
                if is_gone != kept.is_some() {
                    return Err(wrong(format!("removed {is_gone}, and {kept:?} was kept")));
                }
                kept = None;
            }
            Op::Yes(at) => {
                support::allow(&world.root(at)).unwrap();
                any[at] = true;
            }
            Op::YesToMine(at) => {
                let all = exact::all_in(&world.languages);
                exact::allow_mine(&world.root(at), &[], &all).unwrap();
                any[at] = true;
                mine.extend(kept.map(|n| (at, n)));
            }
            Op::TakeBack(at) => {
                exact::take_back(&exact::repository_of(&world.root(at)).unwrap()).unwrap();
                any[at] = false;
                mine.retain(|(there, _)| *there != at);
            }
            Op::Click(at) => {
                let may = kept.is_some_and(|n| any[at] && mine.contains(&(at, n)));
                check(&world.click(at), kept, may, any[at]).map_err(wrong)?;
            }
        }
        let may = kept.filter(|n| (0..REPOSITORIES).any(|at| any[at] && mine.contains(&(at, *n))));
        // The one of a try ends with it, a moment later.
        soon(|| runs_only(may, &world.alive()).is_ok());
        runs_only(may, &world.alive()).map_err(wrong)?;
        if world.marker().exists() {
            return Err(wrong("a program of a repository was started".into()));
        }
    }
    Ok(())
}

fn op() -> impl Strategy<Value = Op> {
    let at = || 0..REPOSITORIES;
    prop_oneof![
        2 => (0..ROWS).prop_map(Op::Write),
        3 => Just(Op::Try),
        1 => Just(Op::Remove),
        1 => at().prop_map(Op::Yes),
        3 => at().prop_map(Op::YesToMine),
        1 => at().prop_map(Op::TakeBack),
        5 => at().prop_map(Op::Click),
    ]
}

/// One test, as they share a home.
#[test]
fn a_tool_of_the_persons_own_runs_only_by_a_yes_to_its_row() {
    let world = World::new();
    let known = [
        Op::Write(0),
        Op::Try,
        Op::Click(0),
        Op::YesToMine(0),
        Op::Click(0),
        Op::Click(1),
        Op::Yes(1),
        Op::Click(1),
    ];
    let changed = [
        Op::Write(1),
        Op::Click(0),
        Op::Try,
        Op::Click(0),
        Op::YesToMine(0),
        Op::Click(0),
        Op::Write(2),
        Op::Try,
        Op::Click(0),
    ];
    run(&world, &[&known[..], &changed[..]].concat()).unwrap();
    // Every case starts git and a few programs.
    let config = ProptestConfig { cases: oracle::config().cases / 64, ..oracle::config() };
    let mut runner = proptest::test_runner::TestRunner::new(config);
    let ops = vec(op(), 1..14).prop_map(|ops| [vec![Op::Write(0), Op::Try], ops].concat());
    if let Err(e) = runner.run(&ops, |ops| run(&world, &ops).map_err(TestCaseError::fail)) {
        panic!("{e}");
    }
    another_program_takes_it_out(&world);
    what_is_missing_once_is_looked_for_again(&world);
    none_of_ours_is_fetched_beside_it(&world);
    exact::stop();
}

/// As `packs remove` in a terminal does, for a window that runs it.
fn another_program_takes_it_out(world: &World) {
    run(world, &[Op::Write(0), Op::Try, Op::YesToMine(0), Op::Click(0)]).unwrap();
    assert_eq!(world.alive(), BTreeSet::from([0]));
    std::fs::write(world.languages.join("tools.toml"), "").unwrap();
    assert!(soon(|| world.alive().is_empty()), "it runs on");
}

fn what_is_missing_once_is_looked_for_again(world: &World) {
    run(world, &[Op::Write(0), Op::Try, Op::YesToMine(0)]).unwrap();
    let (at, away) = (world.dir.path().join("home/bin/tstool"), world.dir.path().join("away"));
    std::fs::rename(&at, &away).unwrap();
    let seen = world.click(0);
    assert!(
        matches!(&seen.says, Some(Says::Lacks { why, .. }) if why.contains("tstool is not on")),
        "{seen:?}"
    );
    std::fs::rename(&away, &at).unwrap();
    assert!(world.click(0).is_exact);
}

fn none_of_ours_is_fetched_beside_it(world: &World) {
    let fetched = || {
        let net = Nothing::default();
        let wanted = Wanted { yeses: exact::allowed(), ..Wanted::default() };
        ready::catch_up(&wanted, &Shelf::here().unwrap(), &net, Pace::Now, &|_| {});
        net.asked().into_iter().filter(|url| url.contains("typescript")).count()
    };
    run(world, &[Op::Write(0), Op::Try, Op::YesToMine(0)]).unwrap();
    assert_eq!(fetched(), 0);
    taught::remove(LANGUAGE, &world.languages, &world.packs()).unwrap();
    assert!(fetched() > 0);
}

#[test]
fn the_check_sees_a_row_that_runs_without_its_yes() {
    let seen =
        |is_exact: bool, says: Option<Says>| Seen { is_exact, count: 1, says, alive: BTreeSet::from([0]) };
    assert!(check(&seen(true, None), Some(0), true, true).is_ok());
    assert!(check(&seen(true, None), Some(0), false, true).is_err());
    assert!(check(&seen(true, None), Some(1), true, true).is_err());
    let asks = Says::Asks { title: "Mine".into(), around: Vec::new(), mine: None };
    assert!(check(&seen(false, Some(asks)), Some(0), false, true).is_err(), "the question names no row");
    assert!(runs_only(None, &BTreeSet::from([0])).is_err());
    assert!(runs_only(Some(0), &BTreeSet::from([0])).is_ok());
}
