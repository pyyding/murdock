//! When a language's own tool runs, what it is given, and that nothing is left of it. What it answers is
//! `oracle_intel_exact.rs`'s.

mod support;

use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use murdock_core::git::Git;
use murdock_core::intel::click::{Click, Patience, Pressed};
use murdock_core::intel::exact::{Complaint, Keeper, Limits, Question, Says, Server};
use murdock_core::intel::peek::Declaration;
use support::tool::{FakeTool, files_of, is_alive, soon};
use support::{repo, sh};

const LONG: Duration = Duration::from_secs(30);

/// A project whose `a.ts` uses what its `b.ts` declares.
fn project() -> (tempfile::TempDir, PathBuf) {
    let (dir, work, _) = repo();
    files_of(&work, &[("a.ts", "use(one);\n"), ("b.ts", "\nexport const one = 1;\n")]);
    (dir, work)
}

fn click(keeper: &Keeper, root: &Path, wait: Duration) -> Option<Vec<Declaration>> {
    let git = Git::open(root).unwrap();
    let pressed = Pressed::named("one", Some("a.ts")).at(&git, 1, None);
    let question = Question {
        git,
        rev: None,
        path: "a.ts".into(),
        name: "one".into(),
        spot: pressed.spot.unwrap(),
        lines: 24,
    };
    Some(keeper.ask(question)?.within(wait))
}

fn is_right(answer: Option<Vec<Declaration>>) -> bool {
    answer.is_some_and(|all| all.len() == 1 && all[0].place() == "b.ts:2")
}

#[test]
fn it_is_given_a_made_up_home_and_nothing_of_the_person_s() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    assert!(tool.ran().is_empty(), "nothing is started before a click");
    assert!(is_right(click(&keeper, &root, LONG)));
    let told: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(tool.dir.path().join("told")).unwrap()).unwrap();
    let home = tool.dir.path().join("cache/home/fake");
    let env = told["env"].as_object().unwrap();
    // Python adds `LC_CTYPE` itself.
    let names: Vec<&str> = env.keys().map(String::as_str).filter(|k| *k != "LC_CTYPE").collect();
    // By the second, what is left of it is known where the app is killed.
    let mut right = vec!["HOME", "MURDOCK_STARTED_BY", "PATH", "TMPDIR"];
    right.retain(|name| cfg!(target_os = "linux") || !name.starts_with("MURDOCK"));
    assert_eq!(names, right, "no token and no proxy of the person's");
    assert_eq!([&env["HOME"], &env["TMPDIR"], &told["cwd"]], [home.to_str().unwrap(); 3]);
    let programs = std::fs::read_dir(env["PATH"].as_str().unwrap()).unwrap().count();
    assert_eq!(programs, 0, "no program is found by name");
    assert_eq!(told["args"], serde_json::json!(["--listen"]));
    assert_eq!(told["init"], serde_json::json!({ "runs": false }));
    assert_eq!(told["settings"], serde_json::json!([false, null]), "what it asks for, and null for the rest");
    assert_eq!(
        sh(&root, &["status", "--porcelain"]),
        "?? a.ts\n?? b.ts",
        "nothing is written in the project"
    );
}

#[test]
fn two_projects_keep_theirs_and_the_one_asked_longest_ago_goes() {
    let projects = [project(), project(), project()];
    let roots: Vec<PathBuf> = projects.iter().map(|(_, root)| root.canonicalize().unwrap()).collect();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    for root in [&roots[0], &roots[1], &roots[0], &roots[1], &roots[0]] {
        assert!(is_right(click(&keeper, root, LONG)));
    }
    assert_eq!((tool.ran().len(), tool.alive()), (2, 2), "one for each project");
    assert!(is_right(click(&keeper, &roots[2], LONG)));
    assert_eq!((tool.ran().len(), tool.alive()), (3, 2));
    assert_eq!(keeper.running(), [roots[0].clone(), roots[2].clone()]);
}

#[test]
fn it_stops_when_nobody_asks_and_starts_again() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits { idle: Duration::from_millis(100), ..Limits::default() });
    assert!(is_right(click(&keeper, &root, LONG)));
    assert!(soon(|| tool.alive() == 0 && keeper.running().is_empty()));
    assert!(is_right(click(&keeper, &root, LONG)));
    assert_eq!(tool.ran().len(), 2);
}

#[test]
fn new_libraries_start_it_again() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    assert!(is_right(click(&keeper, &root, LONG)));
    std::fs::create_dir(root.join("libraries")).unwrap();
    assert!(is_right(click(&keeper, &root, LONG)));
    assert_eq!((tool.ran().len(), tool.alive()), (2, 1));
}

/// What git does not list, such as generated code, is not looked at before it is named.
#[test]
fn a_file_git_ignores_is_read_again_once_it_is_another() {
    let (_dir, root, _) = repo();
    let made = |text: &str| files_of(&root, &[("made/c.ts", text)]);
    files_of(&root, &[("a.ts", "use(one);\n"), (".gitignore", "made\n")]);
    made("export const one = 1;\n");
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    let place = || click(&keeper, &root, LONG).unwrap().first().map(Declaration::place);
    assert_eq!(place().as_deref(), Some("made/c.ts:1"));
    made("export const two = 2;\n\nexport const one = 1;\n");
    assert_eq!(place().as_deref(), Some("made/c.ts:3"));
    std::fs::remove_file(root.join("made/c.ts")).unwrap();
    assert_eq!(place(), None);
    assert_eq!(tool.ran().len(), 1);
}

/// The project is looked through, then asked about: what changes in between was told to nobody.
#[test]
fn a_file_that_changes_while_it_is_asked_is_read_again() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    assert!(is_right(click(&keeper, &root, LONG)));
    tool.does("is overtaken");
    let found = click(&keeper, &root, LONG).unwrap();
    assert_eq!(found.first().map(Declaration::place).as_deref(), Some("b.ts:3"));
}

/// As a copy that keeps the times does, or a swap of two lines within one of them.
#[test]
fn a_file_of_the_same_size_and_time_is_read_again() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    assert!(is_right(click(&keeper, &root, LONG)));
    let at = std::fs::metadata(root.join("b.ts")).unwrap().modified().unwrap();
    files_of(&root, &[("b.ts", "export const one = 1;\n\n")]);
    let file = std::fs::File::options().write(true).open(root.join("b.ts")).unwrap();
    file.set_modified(at).unwrap();
    let found = click(&keeper, &root, LONG).unwrap();
    assert_eq!(found.first().map(Declaration::place).as_deref(), Some("b.ts:1"));
}

/// A pull request says in its settings what file of the disk an import means.
#[test]
fn a_library_is_one_that_the_project_leads_to() {
    use murdock_core::intel::{deps, lang::Lang};
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().canonicalize().unwrap();
    let packages = [
        "work/node_modules/mine",
        "work/node_modules/mine/node_modules/its",
        "work/node_modules/.store/it@1/node_modules/it",
        "node_modules/above",
        "other/node_modules/private",
        "store/linked@1/node_modules/linked",
        "store/linked@1/node_modules/theirs",
        "main/node_modules/far",
        "main/node_modules/.store/deep@1/node_modules/deep",
    ];
    for package in packages {
        files_of(&at.join(package), &[("index.d.ts", "export {};\n")]);
    }
    std::fs::create_dir_all(at.join("work/apps/web/src")).unwrap();
    let link = |to: &str, from: &str| std::os::unix::fs::symlink(at.join(to), at.join(from)).unwrap();
    link("store/linked@1/node_modules/linked", "work/node_modules/linked");
    link("main/node_modules", "work/apps/web/node_modules");
    let is_one = |file: &str| {
        let lang = Lang::named("typescript").unwrap();
        let file = at.join(file).join("index.d.ts");
        deps::library_of(&at.join("work"), "apps/web/src/a.ts", lang, &file).is_some()
    };
    let reached = packages.iter().copied().filter(|p| is_one(p)).collect::<Vec<_>>();
    let not = ["other/node_modules/private", "store/linked@1/node_modules/theirs"];
    assert_eq!(reached, packages.iter().copied().filter(|p| !not.contains(p)).collect::<Vec<_>>());
}

#[test]
fn only_a_variable_of_a_function_is_not_searched_for() {
    let (_dir, root, _) = repo();
    // The tool reads the comment. No query of ours has the name.
    files_of(&root, &[("a.ts", "export const { one } = api; // const one\nuse(one);\n")]);
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    let git = Git::open(&root).unwrap();
    let pressed = Pressed::named("one", Some("a.ts")).at(&git, 2, None);
    let patience = Patience { with: LONG, without: LONG };
    let first = Click::asking(|q| keeper.ask(q), git, pressed, patience).first().unwrap();
    assert_eq!(first.peeked.found[0].place(), "a.ts:1");
    assert!(first.certain && !first.local, "its uses are looked for");
}

#[test]
fn a_line_alone_means_the_name_that_leads_somewhere() {
    let (_dir, root, _) = repo();
    files_of(&root, &[("a.ts", "const one = cart.one();\none(two, one);\n")]);
    let git = Git::open(&root).unwrap();
    let at = |line, column| {
        let pressed = Pressed::named("one", Some("a.ts")).at(&git, line, column);
        (pressed.spot.unwrap().column, pressed.on)
    };
    assert_eq!(at(1, None), (17, Some("cart".into())));
    assert_eq!(at(1, Some(7)), (6, None));
    assert_eq!(at(2, None), (0, None));
}

#[test]
fn one_that_never_answers_holds_nobody_up_and_is_not_asked_again() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    tool.does("never answers");
    let keeper = tool.keeper(Limits { answer: Duration::from_secs(2), ..Limits::default() });
    let began = Instant::now();
    assert_eq!(click(&keeper, &root, Duration::from_millis(50)), Some(Vec::new()));
    assert!(began.elapsed() < Duration::from_secs(1));
    assert!(soon(|| tool.alive() == 0 && keeper.running().is_empty()));
    tool.does("answers");
    assert_eq!(click(&keeper, &root, LONG), Some(Vec::new()));
    assert_eq!(tool.ran().len(), 1);
    assert_eq!(note(&tool), "it did not answer in 2 seconds");
}

#[test]
fn one_that_takes_too_much_memory_is_stopped_and_not_asked_again() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper_of(tool.server(100), Limits::default());
    assert!(is_right(click(&keeper, &root, LONG)));
    tool.does("grows");
    assert_eq!(click(&keeper, &root, LONG), Some(Vec::new()));
    assert!(soon(|| tool.alive() == 0 && keeper.running().is_empty()));
    assert_eq!(click(&keeper, &root, LONG), Some(Vec::new()));
    assert_eq!(tool.ran().len(), 1);
    assert_eq!(note(&tool), "it took more than 100 MB of memory");
}

/// Found with Gradle, whose daemon has a session of its own: it lived ten seconds longer.
#[test]
fn what_it_started_ends_with_it() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    tool.does("starts one that stays");
    assert!(is_right(click(&keeper, &root, LONG)));
    assert!(soon(|| tool.others().len() == 2));
    assert!(tool.others().into_iter().all(is_alive));
    keeper.stop();
    assert_eq!(tool.others().into_iter().filter(|pid| is_alive(*pid)).count(), 0);
}

#[test]
fn what_was_left_behind_by_one_it_started_ends_with_it() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    tool.does("starts one that leaves");
    assert!(is_right(click(&keeper, &root, LONG)));
    // It is looked at while it is asked.
    tool.does("never answers");
    assert_eq!(click(&keeper, &root, Duration::from_millis(1)), Some(Vec::new()));
    assert!(soon(|| tool.others().len() == 2 && !is_alive(tool.others()[0])));
    assert!(is_alive(tool.others()[1]));
    keeper.stop();
    assert!(!is_alive(tool.others()[1]));
}

#[test]
fn what_it_started_ends_where_it_ended_by_itself() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    tool.does("starts one that stays");
    assert!(is_right(click(&keeper, &root, LONG)));
    // It is looked who is there every second.
    std::thread::sleep(Duration::from_secs(2));
    tool.does("dies");
    assert_eq!(click(&keeper, &root, LONG), Some(Vec::new()));
    assert_eq!(tool.others().len(), 2);
    assert!(soon(|| !tool.others().into_iter().any(is_alive)));
}

#[test]
fn what_it_started_counts_as_its_memory() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper_of(tool.server(150), Limits::default());
    assert!(is_right(click(&keeper, &root, LONG)));
    tool.does("starts one that grows");
    assert!(is_right(click(&keeper, &root, LONG)));
    tool.does("never answers");
    assert_eq!(click(&keeper, &root, LONG), Some(Vec::new()));
    assert!(soon(|| keeper.running().is_empty()));
    assert_eq!(note(&tool), "it took more than 150 MB of memory");
    assert!(soon(|| !tool.others().into_iter().any(is_alive)));
}

/// The fake one as one that keeps something of each project, and the folder it has for that.
fn that_keeps(tool: &FakeTool) -> (Server, impl Fn() -> PathBuf) {
    let mut server = Server { as_person: true, ..tool.server(2048) };
    server.args.push("{data}/tmp".into());
    let told = tool.dir.path().join("told");
    let folder = move || {
        let told = std::fs::read_to_string(&told).unwrap();
        let last: serde_json::Value = serde_json::from_str(told.lines().last().unwrap()).unwrap();
        Path::new(last["args"][1].as_str().unwrap()).parent().unwrap().to_path_buf()
    };
    (server, folder)
}

#[test]
fn its_folder_for_a_moment_is_there_and_empty_at_each_start() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let (server, folder) = that_keeps(&tool);
    let click = || {
        let keeper = tool.keeper_of(server.clone(), Limits::default());
        assert!(is_right(click(&keeper, &root, LONG)));
        keeper.stop();
    };
    click();
    let left = |at: &str| std::fs::write(folder().join(at), "left").is_ok();
    assert!(left("tmp/left") && left("kept"));
    // A program that is just being started, by another test too, holds on to it for a moment.
    let lock = std::fs::File::open(folder().with_extension("lock")).unwrap();
    assert!(soon(|| lock.try_lock().is_ok()));
    lock.unlock().unwrap();
    click();
    assert_eq!(std::fs::read_dir(folder().join("tmp")).unwrap().count(), 0);
    assert!(folder().join("kept").exists());
}

#[test]
fn a_lock_that_is_a_link_leaves_what_it_leads_to() {
    let (dir, root) = project();
    let tool = FakeTool::new();
    let (server, folder) = that_keeps(&tool);
    let theirs = dir.path().join("theirs");
    std::fs::write(&theirs, "theirs").unwrap();
    let click = || {
        let keeper = tool.keeper_of(server.clone(), Limits::default());
        let right = is_right(click(&keeper, &root, LONG));
        keeper.stop();
        right
    };
    assert!(click());
    let lock = folder().with_extension("lock");
    std::fs::remove_file(&lock).unwrap();
    std::os::unix::fs::symlink(&theirs, &lock).unwrap();
    click();
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "theirs");
}

/// Who waits for it is told why it is over, and so is the next one.
#[test]
fn it_says_why_it_stopped() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    tool.does("grows");
    let keeper = tool.keeper_of(tool.server(100), Limits::default());
    let git = Git::open(&root).unwrap();
    let click = || {
        let pressed = Pressed::named("one", Some("a.ts")).at(&git, 1, None);
        Click::asking(|q| keeper.ask(q), git.clone(), pressed, Patience::CARD)
    };
    let first = click();
    assert!(first.late(LONG).unwrap().is_empty());
    let why = "it took more than 100 MB of memory";
    let says = Some(Says::Silent { title: "Fake".into(), how: format!("stopped: {why}") });
    assert_eq!(first.silent(), says);
    assert!(soon(|| keeper.running().is_empty()));
    assert!(soon(|| click().says() == says));
    assert_eq!(first.says(), says, "also to who asked first");
}

/// Found with a real one: they wrote the same file of a folder they shared, and one did not start.
#[test]
fn many_that_start_at_once_all_start() {
    let tool = FakeTool::new();
    let files = std::collections::BTreeMap::from([(".tool/its.settings".to_string(), "x=1".to_string())]);
    let server = Server { files, as_person: true, ..tool.server(2048) };
    let projects: Vec<_> = (0..16).map(|_| project()).collect();
    for _ in 0..4 {
        let keeper = tool.keeper_of(server.clone(), Limits { kept: 16, ..Limits::default() });
        let all = std::thread::scope(|s| {
            let asked = projects.iter().map(|(_, root)| {
                murdock_core::work::spawn_scoped(s, "exact-test", || is_right(click(&keeper, root, LONG)))
            });
            let asked: Vec<_> = asked.collect();
            asked.into_iter().filter_map(|a| a.join().ok()).filter(|right| *right).count()
        });
        assert_eq!(all, projects.len());
    }
}

#[test]
fn one_that_still_reads_its_project_is_not_the_one_that_goes() {
    let projects: Vec<_> = (0..3).map(|_| project()).collect();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    tool.does("never answers");
    assert_eq!(click(&keeper, &projects[0].1, Duration::from_millis(500)), Some(Vec::new()));
    tool.does("answers");
    assert!(is_right(click(&keeper, &projects[1].1, LONG)));
    assert!(is_right(click(&keeper, &projects[2].1, LONG)));
    assert_eq!(keeper.running(), [projects[0].1.clone(), projects[2].1.clone()]);
}

#[test]
fn a_start_that_goes_well_takes_back_what_was_noted() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    tool.does("dies");
    assert_eq!(click(&keeper, &root, LONG), Some(Vec::new()));
    assert!(soon(|| keeper.running().is_empty()));
    assert!(note(&tool).starts_with("it ended by itself"), "{}", note(&tool));
    tool.does("answers");
    assert!(is_right(click(&keeper, &root, LONG)));
    assert!(!noted(&tool).exists());
}

#[test]
fn nothing_runs_once_it_is_stopped() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    assert!(is_right(click(&keeper, &root, LONG)));
    keeper.stop();
    assert_eq!(tool.alive(), 0);
    assert_eq!(click(&keeper, &root, LONG), None);
}

/// Found with Go: it says that it is at an error, and never that this is over. The card waited for ten minutes.
#[test]
fn what_it_lacks_is_said_where_it_has_no_answer() {
    let (_dir, root) = project();
    let tool = FakeTool::new();
    let complaint = |says: &str, means: &str| Complaint { says: says.into(), means: means.into() };
    let complains =
        vec![complaint("needs ([0-9.]+|https.*)", "It asks for {}"), complaint("broken", "It is broken")];
    let keeper = tool.keeper_of(Server { complains, ..tool.server(2048) }, Limits::default());
    let git = Git::open(&root).unwrap();
    let said = || {
        let pressed = Pressed::named("one", Some("a.ts")).at(&git, 1, None);
        let click = Click::asking(|q| keeper.ask(q), git.clone(), pressed, Patience::CARD);
        (click.late(LONG).unwrap().found.len(), click.silent())
    };
    let lacks = Some(Says::Lacks { title: "Fake".into(), why: "It asks for 1.2".into() });
    tool.does("complains");
    assert_eq!([said(), said()], [(0, lacks.clone()), (0, lacks.clone())]);
    tool.does("finds nothing");
    assert_eq!(said(), (0, lacks), "it still does not know all");
    tool.does("answers");
    assert_eq!(said(), (1, None));
    // It lasts as long as the work it was said of, whatever changes.
    tool.does("finds nothing");
    std::fs::write(root.join("b.ts"), "\nexport const one = 12;\n").unwrap();
    std::fs::write(root.join("tsconfig.json"), "{}").unwrap();
    let needs = Some(Says::Lacks { title: "Fake".into(), why: "It asks for 1.2".into() });
    assert_eq!(said(), (0, needs));
    tool.does("is over it");
    assert_eq!(said(), (0, None));
    // Said in passing it stands until the project is read anew, which no source file is a reason for.
    let broken = Some(Says::Lacks { title: "Fake".into(), why: "It is broken".into() });
    tool.does("complains once");
    assert_eq!(said(), (0, broken.clone()));
    tool.does("finds nothing");
    std::fs::write(root.join("b.ts"), "\nexport const one = 123;\n").unwrap();
    assert_eq!(said(), (0, broken));
    std::fs::write(root.join("tsconfig.json"), "{ }").unwrap();
    assert_eq!(said(), (0, None));
}

const PART: &str = "MURDOCK_TEST_IS_KILLED";

/// The app, in a process of its own: it runs a tool that starts others, or is the one that starts next.
fn be_the_app(folder: &Path) {
    let git = Git::open(&folder.join("work")).unwrap();
    // As at its first click.
    let pressed = Pressed::named("one", Some("a.ts")).at(&git, 1, None);
    Click::new(git, pressed, Patience::CARD);
    if folder.join("next").exists() {
        return;
    }
    let tool = FakeTool::new();
    let keeper = tool.keeper(Limits::default());
    tool.does("starts one that stays");
    assert!(is_right(click(&keeper, &folder.join("work"), LONG)));
    assert!(soon(|| tool.others().len() == 2));
    let running = murdock_core::brand::cache_dir().unwrap().join("exact/running");
    std::fs::write(folder.join("running"), running.to_str().unwrap()).unwrap();
    let kept = || std::fs::read_dir(&running).unwrap().flatten();
    let kept = || kept().map(|e| std::fs::read_to_string(e.path()).unwrap_or_default()).collect::<String>();
    assert!(soon(|| tool.others().iter().all(|pid| kept().contains(&format!("\"pid\":{pid},")))));
    let all: Vec<_> = tool.ran().into_iter().chain(tool.others()).map(|pid| pid.to_string()).collect();
    std::fs::write(folder.join("part"), all.join(" ")).unwrap();
    std::fs::rename(folder.join("part"), folder.join("pids")).unwrap();
    std::thread::sleep(LONG);
}

/// One that a signal ends does so with all it started. One that is killed has no moment for it: then the next one does,
/// and ends nothing else.
#[test]
fn nothing_it_started_outlives_the_app() {
    if let Some(folder) = std::env::var_os(PART) {
        return be_the_app(Path::new(&folder));
    }
    let (dir, _) = project();
    let start = || {
        let mut app = Command::new(std::env::args().next().unwrap());
        app.args(["--exact", "nothing_it_started_outlives_the_app"]).env(PART, dir.path());
        // no folder: a made-up one, for what is kept of those that run.
        app.env("HOME", dir.path()).spawn().unwrap()
    };
    let pids = dir.path().join("pids");
    for (name, signal) in [("TERM", 15), ("INT", 2), ("HUP", 1), ("KILL", 9)] {
        let mut app = start();
        assert!(soon(|| pids.exists()));
        let all = std::fs::read_to_string(&pids).unwrap();
        std::fs::remove_file(&pids).unwrap();
        let all: Vec<i32> = all.split(' ').map(|pid| pid.parse().unwrap()).collect();
        assert!(all.len() == 3 && all.iter().all(|pid| is_alive(*pid)));
        assert!(Command::new("kill").args(["-s", name, &app.id().to_string()]).status().unwrap().success());
        assert_eq!(app.wait().unwrap().signal(), Some(signal));
        if name != "KILL" {
            assert_eq!(all.iter().filter(|pid| is_alive(**pid)).count(), 0, "after {name}");
            continue;
        }
        // The tool itself goes with it, and what it started is still there.
        assert!(soon(|| !is_alive(all[0])) && is_alive(all[2]));
        let mut other = Command::new("sleep").arg("60").spawn().unwrap();
        let running = PathBuf::from(std::fs::read_to_string(dir.path().join("running")).unwrap());
        let file = std::fs::read_dir(&running).unwrap().flatten().next().unwrap().path();
        let mut kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        if cfg!(target_os = "linux") {
            // As where they began in its last second.
            kept["all"].as_array_mut().unwrap().truncate(1);
            std::fs::write(&file, kept.to_string()).unwrap();
        }
        // Its number was another's before, or at another start of the computer.
        for (n, boot) in [kept["boot"].clone(), "another".into()].into_iter().enumerate() {
            let other = serde_json::json!({ "pid": other.id(), "started": 1 });
            let kept = serde_json::json!({ "boot": boot, "by": kept["by"], "all": [other] });
            std::fs::write(running.join(format!("made-up-{n}.json")), kept.to_string()).unwrap();
        }
        std::fs::write(dir.path().join("next"), "").unwrap();
        assert!(start().wait().unwrap().success());
        assert!(soon(|| !all.iter().any(|pid| is_alive(*pid))));
        assert!(other.try_wait().unwrap().is_none(), "one that is not its own");
        assert_eq!(std::fs::read_dir(&running).unwrap().count(), 0);
        other.kill().unwrap();
        other.wait().unwrap();
    }
}

fn noted(tool: &FakeTool) -> PathBuf {
    tool.dir.path().join("cache/fake.failed")
}

fn note(tool: &FakeTool) -> String {
    let note: serde_json::Value = serde_json::from_slice(&std::fs::read(noted(tool)).unwrap()).unwrap();
    note["why"].as_str().unwrap().to_string()
}
