//! Law: no tool is started or fetched, no toolchain is looked for and the person's shell is not asked for one, but for a
//! repository a person said yes for, and only while that holds. The shell is asked once after a yes. The yes is
//! one for every tool that reads a file of it, whichever they are, and for no other. A yes for one repository is none
//! for another, wherever that is: beside it, from the same place, or in the folder the first one was in. It is one for
//! every worktree of the clone. A checkout that lies in another repository's needs a yes for both: the question names
//! both, one yes there gives both, and either one that is taken back ends the tools there, and in no other checkout. Nothing in a repository is a yes. Without one the question comes exactly where our own
//! answer is nothing or several that nothing tells apart, and that answer stays as it is.
//!
//! Source: decided 2026-12-25: one yes for each project covers all its languages, and every tool is treated alike;
//! `docs/code-intelligence.md`, "One yes for a repository".
//! Domain: two folders for clones that come from one of two places or from nowhere, are taken away and made again, in one
//! language or two; a worktree of each; yeses and their taking back in any order, kept in the settings file as the app
//! keeps them; a settings file with a yes in the clone itself; names declared nowhere, once and twice; every tool of this
//! app, and two made up; a third clone in the checkout of the first, with its worktree beside them. Held apart: what the answers are (`oracle_intel_exact.rs`), how a person is asked
//! (`oracle_cli_yes.rs`, the card's own tests), and the shell asked before a library is fetched
//! (`oracle_intel_library_click.rs`).
//! Reference: the folder and the place of each clone a yes was said for. One made again in the same folder from the same
//! place is the same repository.
//! Production path: `exact::{allow, take_back, may}`, `Click`, and `ready::catch_up`.
//! Prove it rejects: `the_check_sees_a_tool_that_nobody_allowed`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use murdock_core::config::{Config, RepoRef};
use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::git::Git;
use murdock_core::intel::Lang;
use murdock_core::intel::click::{Click, Patience, Pressed};
use murdock_core::intel::exact::{self, Keeper, Limits, Says, Server};
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::{Peeked, Why};
use murdock_core::intel::ready::{self, At, Net, Pace, Picked, Shelf, State, Told, Wanted};
use murdock_core::now;
use murdock_core::remote::grants::{Grants, Scope};
use murdock_core::remote::http::Request;
use murdock_core::remote::server::{Daemon, Owned, Owner};
use murdock_core::session::Session;
use proptest::prelude::*;
use support::tool::{FakeTool, Nothing, files_of, soon};
use support::{commit, repo, sh};

/// Two tools, each with the language it reads. The second folder has files of both, the first of one: which
/// files a clone has is read once a minute.
const TOOLS: [(&str, &str); 2] = [("one", "typescript"), ("other", "rust")];
const PLACES: [Option<&str>; 3] =
    [Some("https://me:secret@host.example/acme/one.git"), Some("git@host.example:acme/two.git"), None];
/// A name that is declared nowhere, one that is once, and one that is twice.
const NAMES: [&str; 3] = ["one", "two", "three"];
const FOLDERS: usize = 3;
/// The one that lies in the checkout of the first. Its worktree does not.
const INNER: usize = 2;

#[derive(Debug, Clone)]
enum Op {
    /// In this folder there is another clone from now on, from that place.
    Clone(usize, usize),
    Yes(usize, bool),
    TakeBack(usize),
    /// In the folder or in its worktree, on the name.
    Click(usize, bool, usize),
    /// Everything that is missing is fetched, after a click in the folder or its worktree on a file of the tool's
    /// language that a pull request brings: git keeps it, and it is on no disk.
    CatchUp(Option<(usize, bool, usize)>),
}

struct Disk {
    dir: tempfile::TempDir,
}

impl Disk {
    fn root(&self, folder: usize, in_worktree: bool) -> PathBuf {
        let within = if folder == INNER && !in_worktree { "0/" } else { "" };
        self.dir.path().join(format!("{within}{folder}{}", if in_worktree { "-tree" } else { "" }))
    }

    fn clone(&self, folder: usize, place: usize) {
        let (root, tree) = (self.root(folder, false), self.root(folder, true));
        for at in [&root, &tree] {
            let _ = std::fs::remove_dir_all(at);
        }
        std::fs::create_dir(&root).unwrap();
        sh(&root, &["init", "-q", "-b", "main"]);
        if let Some(url) = PLACES[place] {
            sh(&root, &["remote", "add", "origin", url]);
        }
        let files = [
            ("use.ts", "one();\ntwo();\nthree();\n"),
            ("a/x.ts", "export const two = 1;\nexport const three = 1;\n"),
            ("b/x.ts", "export const three = 1;\n"),
        ];
        files_of(&root, &files);
        if folder == 1 {
            files_of(&root, &[("c.rs", "fn c() {}\n")]);
        }
        // What a pull request would write to give itself the yes.
        let own = exact::repository_of(&root).unwrap();
        let yes = format!(
            "[[runs_tools_in]]\nclone = {0:?}\norigin = {1:?}\n\
             [[runs_own_tools]]\nclone = {0:?}\norigin = {1:?}\ntools = [\"* on this computer\"]\n",
            own.clone,
            own.origin.unwrap_or_default()
        );
        files_of(
            &root,
            &[("config.toml", &yes), (".murdock/config.toml", &yes), (".config/murdock/config.toml", &yes)],
        );
        sh(&root, &["add", "-A"]);
        sh(&root, &["-c", "user.name=T", "-c", "user.email=t@example.com", "commit", "-qm", "x"]);
        sh(&root, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
    }
}

/// What a click said, with how often the tool had been started and whether it runs for that project.
struct Seen {
    peeked: Peeked,
    starts: usize,
    runs: bool,
}

/// The repositories whose yes a tool needs there, its own first.
fn all_at(folder: usize, in_worktree: bool) -> Vec<usize> {
    if folder == INNER && !in_worktree { vec![INNER, 0] } else { vec![folder] }
}

/// What is wrong with what a click on `name` said, where a person said yes or not. `lies_in`: what the question names too.
fn check(name: usize, may: bool, seen: &Seen, before: usize, lies_in: &[&str]) -> Result<(), String> {
    let found = &seen.peeked.found;
    let exact = found.iter().any(|d| d.why == Why::Exact);
    let ours = [0, 1, 2][name];
    if found.len() != ours {
        return Err(format!("{ours} are right, not {found:#?}"));
    }
    if may {
        // Nothing is no exact answer.
        return match exact == (ours > 0) && seen.peeked.tool.is_none() && seen.runs {
            true => Ok(()),
            false => Err(format!("it may run, and did not answer: {:#?}", seen.peeked)),
        };
    }
    if seen.starts != before || seen.runs || exact {
        return Err("it runs, and nobody said yes".into());
    }
    let asks = matches!(&seen.peeked.tool, Some(Says::Asks { title, around, mine: None }) if title == "Fake" && around == lies_in);
    match asks == (ours != 1) {
        true => Ok(()),
        false => Err(format!("it asks at {ours} answers: {asks}")),
    }
}

/// The toolchain that the made-up shell knows.
fn needs() -> exact::Needs {
    exact::Needs {
        title: "Made-up".into(),
        program: "made-up".into(),
        args: vec!["--version".into()],
        env: Default::default(),
        also: None,
        names: None,
        project: Vec::new(),
        kept: None,
    }
}

/// How often the shell was asked, and where the toolchain was looked at.
fn asked() -> (usize, Vec<PathBuf>) {
    let home = dirs::home_dir().unwrap();
    let read = |name: &str| std::fs::read_to_string(home.join(name)).unwrap_or_default();
    (read("asked").lines().count(), read("looked").lines().map(PathBuf::from).collect())
}

/// One that has a file to fetch, named as it is.
fn to_fetch((name, language): (&str, &str)) -> Server {
    let text = format!(
        "[[server]]\nname = '{name}'\ntitle = '{name}'\nversion = '1'\nlicence = 'MIT'\n\
         languages = {{ {language} = 'x' }}\nmost_memory_mb = 1\nprogram = 'tool'\n\
         [server.fetch.{}-{}]\nsha256 = '0'\n\
         parts = [{{ url = '{name}', sha256 = '0', bytes = 1, into = 'tool', plain = true }}]\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    Server { needs: Some(needs()), ..exact::read_servers(&text).unwrap().remove(0) }
}

fn keeper(tool: &FakeTool, may: impl Fn(&Path) -> bool + Send + Sync + 'static) -> Keeper {
    tool.keeper_with(tool.server(2048), Limits::default(), may)
}

fn click(keeper: &Keeper, tool: &FakeTool, root: &Path, name: usize) -> Seen {
    let git = Git::open(root).unwrap();
    let pressed = Pressed::named(NAMES[name], Some("use.ts")).at(&git, name as u32 + 1, None);
    let wait = Duration::from_secs(30);
    let mut click =
        Click::asking(|q| keeper.ask(q), git.clone(), pressed, Patience { with: wait, without: wait });
    click.first();
    let peeked = click.whole(&Index::build(&git).unwrap());
    let is_it = |at: &PathBuf| at.canonicalize().unwrap() == root.canonicalize().unwrap();
    Seen { peeked, starts: tool.ran().len(), runs: keeper.running().iter().any(is_it) }
}

/// A home for the settings and a login shell, one for all cases.
fn home() {
    static HOME: std::sync::Once = std::sync::Once::new();
    HOME.call_once(|| {
        let home = tempfile::tempdir().unwrap().keep();
        let at = home.display();
        let shell = format!(
            "#!/bin/sh\necho x >> '{at}/asked'\n[ -e '{at}/takes-back' ] && : > \"$(cat '{at}/takes-back')\" \
             && rm '{at}/takes-back'\nfor last; do :; done\nPATH='{at}/bin' exec /bin/sh -c \"$last\"\n"
        );
        support::write_program(&home.join("shell"), &shell);
        std::fs::create_dir(home.join("bin")).unwrap();
        support::write_program(&home.join("bin/made-up"), &format!("#!/bin/sh\npwd -P >> '{at}/looked'\n"));
        // SAFETY: the other tests here read no settings.
        unsafe {
            std::env::set_var("SHELL", home.join("shell"));
            std::env::set_var("HOME", home);
            // No tool of whoever runs this.
            std::env::set_var("PATH", "/usr/bin:/bin");
        }
    });
}

/// They share the settings, and each begins with no yes.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    home();
    let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    exact::allowed().iter().for_each(|yes| exact::take_back(yes).unwrap());
    one
}

fn run(ops: &[Op]) -> Result<(), String> {
    let _one = one_at_a_time();
    let disk = Disk { dir: tempfile::tempdir().unwrap() };
    let tool = FakeTool { asks_the_shell: true, ..FakeTool::new() };
    let server = Server { as_person: true, needs: Some(needs()), ..tool.server(2048) };
    let keeper = Arc::new(tool.keeper_with(server, Limits::default(), exact::may));
    // The place the clone in each folder comes from.
    let mut clones = [0; FOLDERS];
    for folder in 0..FOLDERS {
        disk.clone(folder, 0);
    }
    let mut yeses: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut is_new_yes = false;
    for op in ops {
        let wrong = |e: String| format!("{op:?}: {e}");
        let (shell, looked) = asked();
        match op {
            Op::Clone(folder, place) => {
                disk.clone(*folder, *place);
                clones[*folder] = *place;
                if *folder == 0 {
                    disk.clone(INNER, clones[INNER]);
                }
            }
            Op::Yes(folder, in_worktree) => {
                support::allow(&disk.root(*folder, *in_worktree)).map_err(|e| wrong(format!("{e:#}")))?;
                for folder in all_at(*folder, *in_worktree) {
                    yeses.retain(|(f, _)| *f != folder);
                    yeses.insert((folder, clones[folder]));
                }
                is_new_yes = true;
            }
            Op::TakeBack(folder) => {
                let repository = exact::repository_of(&disk.root(*folder, false)).unwrap();
                exact::take_back(&repository).unwrap();
                keeper.look_for_a_no();
                yeses.retain(|(f, _)| f != folder);
            }
            Op::Click(folder, in_worktree, name) => {
                let before = tool.ran().len();
                let seen = click(&keeper, &tool, &disk.root(*folder, *in_worktree), *name);
                let all = all_at(*folder, *in_worktree);
                let may = all.iter().all(|f| yeses.contains(&(*f, clones[*f])));
                let lies_in = if all.len() > 1 { &["0"][..] } else { &[] };
                check(*name, may, &seen, before, lies_in).map_err(wrong)?;
            }
            Op::CatchUp(clicked) => {
                let shelf = Shelf::here().unwrap().with_tools(TOOLS.map(to_fetch).to_vec());
                let net = Nothing::default();
                let mut wanted = Wanted::of(&Config::load().unwrap());
                let at = |(f, w, t): (usize, bool, usize)| (disk.root(f, w), TOOLS[t].1.to_string());
                wanted.clicked.extend(clicked.map(at));
                ready::catch_up(&wanted, &shelf, &net, Pace::Now, &|_| {});
                let is_there = |at: &(usize, usize)| clones[at.0] == at.1;
                let mut right = BTreeSet::new();
                if yeses.iter().any(is_there) {
                    right.insert(TOOLS[0].0.to_string());
                }
                if yeses.iter().any(|at| is_there(at) && at.0 == 1) {
                    right.insert(TOOLS[1].0.to_string());
                }
                if let Some((folder, _, tool)) = clicked
                    && yeses.contains(&(*folder, clones[*folder]))
                {
                    right.insert(TOOLS[*tool].0.to_string());
                }
                let fetched = BTreeSet::from_iter(net.asked());
                if fetched != right {
                    return Err(wrong(format!("{fetched:?} fetched, not {right:?}")));
                }
            }
        }
        let (shell_now, looked_now) = asked();
        let may = |folder: usize, in_worktree: bool| {
            all_at(folder, in_worktree).iter().all(|f| yeses.contains(&(*f, clones[*f])))
        };
        let on: Vec<PathBuf> = match op {
            Op::Click(folder, in_worktree, _) if may(*folder, *in_worktree) => {
                vec![disk.root(*folder, *in_worktree)]
            }
            Op::CatchUp(_) => {
                let one = |f: usize| [false, true].into_iter().find(|w| may(f, *w)).map(|w| disk.root(f, w));
                (0..FOLDERS).filter_map(one).collect()
            }
            _ => Vec::new(),
        };
        let on: Vec<PathBuf> = on.iter().map(|at| at.canonicalize().unwrap()).collect();
        if let Some(at) = looked_now[looked.len()..].iter().find(|at| !on.contains(at)) {
            return Err(wrong(format!("it looks for a toolchain in {}, and nobody said yes", at.display())));
        }
        let (times, most) = (shell_now - shell, usize::from(is_new_yes && !on.is_empty()));
        if times > most {
            return Err(wrong(format!("the shell is asked {times} times, and {most} is right")));
        }
        is_new_yes &= times == 0;
        let kept = exact::allowed();
        let said = std::fs::read_to_string(murdock_core::config::default_path().unwrap()).unwrap_or_default();
        if kept.len() != yeses.len() || said.contains("secret") {
            return Err(wrong(format!("{yeses:?} is kept as {said}")));
        }
        if tool.alive() > 2 {
            return Err(wrong("more than two run".into()));
        }
    }
    Ok(())
}

fn op() -> impl Strategy<Value = Op> {
    let folder = || 0..FOLDERS;
    prop_oneof![
        1 => (folder(), 0..PLACES.len()).prop_map(|(f, p)| Op::Clone(f, p)),
        2 => (folder(), any::<bool>()).prop_map(|(f, w)| Op::Yes(f, w)),
        1 => folder().prop_map(Op::TakeBack),
        5 => (folder(), any::<bool>(), 0..NAMES.len()).prop_map(|(f, w, n)| Op::Click(f, w, n)),
        2 => prop::option::of((folder(), any::<bool>(), 0..TOOLS.len())).prop_map(Op::CatchUp),
    ]
}

/// Every case starts git and a few programs.
fn cases() -> ProptestConfig {
    let config = oracle::config();
    ProptestConfig { cases: config.cases / 64, ..config }
}

/// Found by the law: the tool that ran for the clone before went on beside the question.
#[test]
fn another_clone_in_its_place_ends_it() {
    let ops = [Op::Yes(0, false), Op::Click(0, true, 0), Op::Clone(0, 1), Op::Click(0, true, 0)];
    run(&ops).unwrap();
}

/// All that this app has are asked about alike, whatever each may do. Where the toolchain that one needs is not there, nobody
/// is asked for a yes that gets nothing.
#[test]
fn no_tool_of_this_app_runs_or_comes_without_a_yes() {
    let _one = one_at_a_time();
    let (_dir, root, git) = repo();
    let all = exact::servers();
    assert!(all.len() > 2);
    // Nobody asks the shell for a folder before a yes.
    let programs = dirs::home_dir().unwrap().join(".local/bin");
    std::fs::create_dir_all(&programs).unwrap();
    let each = all.iter().flat_map(|server| server.languages.keys().map(move |language| (server, language)));
    let each =
        each.flat_map(|(server, language)| [false, true].map(|are_there| (server, language, are_there)));
    for (server, language, are_there) in each {
        let needs = server.needs.as_ref();
        if let Some(needs) = needs.filter(|_| are_there) {
            support::write_program(&programs.join(&needs.program), "#!/bin/sh\n");
        }
        let lang = Lang::named(language).unwrap_or_else(|| panic!("{language} is not here"));
        let path = format!("x.{}", lang.extensions()[0]);
        files_of(&root, &[(&path, "name\n")]);
        let pressed = Pressed::named("name", Some(&path)).at(&git, 1, None);
        let says = Click::new(git.clone(), pressed, Patience::CARD).says();
        let title = server.title.clone();
        let is_here = |needs: &&exact::Needs| {
            std::env::split_paths(&murdock_core::login_path::known())
                .any(|dir| dir.join(&needs.program).is_file())
        };
        let right = match needs.filter(|needs| !is_here(needs)) {
            Some(needs) => Says::Lacks { title, why: format!("{} is not on this computer", needs.title) },
            None => Says::Asks { title, around: Vec::new(), mine: None },
        };
        assert_eq!(says, Some(right), "{path}");
        if let Some(needs) = needs.filter(|_| are_there) {
            std::fs::remove_file(programs.join(&needs.program)).unwrap();
        }
    }
    sh(&root, &["add", "-A"]);
    let picked = Picked { name: "work".into(), at: At::Clone(root.clone()) };
    let wanted = Wanted { auto: true, repositories: vec![picked], ..Wanted::default() };
    let fetched = |wanted: &Wanted| {
        let net = Nothing::default();
        ready::catch_up(wanted, &Shelf::here().unwrap(), &net, Pace::Now, &|_| {});
        BTreeSet::from_iter(net.asked())
    };
    assert_eq!(fetched(&wanted), BTreeSet::new());
    // Where adding languages by themselves is off as well: the yes says that they are fetched.
    let yeses = vec![support::allow(&root).unwrap()];
    let wanted = Wanted { auto: false, yeses, ..wanted };
    let programs = dirs::home_dir().unwrap().join("bin");
    for are_there in [false, true] {
        let came = fetched(&wanted);
        for server in all {
            let first = server.parts.iter().chain(&server.fetched().unwrap().parts).next().unwrap();
            let lacks = server.needs.as_ref().filter(|_| !are_there);
            // What is there says nothing, so it is not the one that a tool may need beside.
            let also = server.needs.as_ref().and_then(|needs| needs.also.as_ref()).filter(|_| are_there);
            let title = lacks.map(|needs| &needs.title).or(also.map(|also| &also.title));
            assert_eq!(came.contains(&first.url), title.is_none(), "{}: {came:?}", server.name);
            let said = title.map(|title| format!("{title} is not on this computer"));
            assert_eq!(Shelf::here().unwrap().lacks(server, &root), said);
            if let Some(needs) = lacks {
                support::write_program(&programs.join(&needs.program), "#!/bin/sh\n");
            }
        }
    }
    exact::take_back(&exact::allowed()[0]).unwrap();
}

/// Found by review: a question that waits for a yes kept back the answer that needs none.
#[test]
fn a_question_keeps_no_first_answer_back() {
    let _one = one_at_a_time();
    let (_dir, root, git) = repo();
    let theirs = dirs::home_dir().unwrap().join(".local/bin/nil");
    std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    support::write_program(&theirs, "#!/bin/sh\n");
    files_of(&root, &[("a.nix", "{\n  function retries() {}\n  retries = 3;\n  x = retries;\n}\n")]);
    sh(&root, &["add", "-A"]);
    let pressed = Pressed::named("retries", Some("a.nix")).at(&git, 4, None);
    let mut bare = Click::asking(|_| None, git.clone(), pressed.clone(), Patience::CARD);
    let mut click = Click::new(git.clone(), pressed, Patience::CARD);
    assert!(matches!(click.says(), Some(Says::Asks { .. })), "{:?}", click.says());
    let places = |click: &mut Click| {
        click.first().map(|f| f.peeked.found.iter().map(|d| d.place()).collect::<Vec<_>>())
    };
    assert!(places(&mut bare).is_some_and(|all| !all.is_empty()));
    assert_eq!(places(&mut click), places(&mut bare));
    std::fs::remove_file(&theirs).unwrap();
}

/// What the person has themselves is not fetched, until it fails there.
#[test]
fn ours_comes_only_where_theirs_is_not_there_or_failed() {
    let _one = one_at_a_time();
    let (_dir, root, git) = repo();
    files_of(&root, &[("Cargo.toml", ""), ("x.rs", "name\n")]);
    sh(&root, &["add", "-A"]);
    let home = dirs::home_dir().unwrap();
    let (cargo, theirs) = (home.join("bin/cargo"), home.join(".local/bin/rust-analyzer"));
    std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    support::write_program(&cargo, "#!/bin/sh\n");
    support::write_program(&theirs, "#!/bin/sh\necho 'Error: no such version' >&2\nexit 3\n");
    let ours = exact::servers().iter().find(|server| server.name == "rust").unwrap();
    let url = &ours.fetched().unwrap().parts[0].url;
    let picked = Picked { name: "work".into(), at: At::Clone(root.clone()) };
    let yeses = vec![support::allow(&root).unwrap()];
    let wanted = Wanted { repositories: vec![picked], yeses, ..Wanted::default() };
    let is_fetched = || {
        let net = Nothing::default();
        ready::catch_up(&wanted, &Shelf::here().unwrap(), &net, Pace::Now, &|_| {});
        net.asked().iter().any(|asked| asked == url)
    };
    assert!(!is_fetched(), "theirs is there");
    let click =
        Click::new(git.clone(), Pressed::named("name", Some("x.rs")).at(&git, 1, None), Patience::CARD);
    assert!(click.late(Duration::from_secs(30)).is_some_and(|found| found.is_empty()));
    let why = click.silent().and_then(|says| says.is_over()).unwrap_or_default();
    assert!(why.contains("Error: no such version"), "{why}");
    assert!(is_fetched(), "theirs failed");
    let kept =
        home.join(".cache").join(murdock_core::brand::ID).join("exact/projects/listed-rust-analyzer-theirs");
    let is_kept = || cfg!(target_os = "linux") && kept.exists();
    assert!(is_kept() || !cfg!(target_os = "linux"), "{}", kept.display());
    exact::take_back(&exact::allowed()[0]).unwrap();
    assert!(!is_kept(), "it stays when the last yes went");
    std::fs::remove_file(&theirs).unwrap();
    std::fs::remove_file(&cargo).unwrap();
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn a_tool_runs_only_where_a_person_said_yes(ops in prop::collection::vec(op(), 4..16)) {
        let judged = run(&ops);
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
    }
}

#[test]
fn the_check_sees_a_tool_that_nobody_allowed() {
    let (disk, tool) = (Disk { dir: tempfile::tempdir().unwrap() }, FakeTool::new());
    disk.clone(0, 0);
    let seen = |may: bool, name: usize| {
        let before = tool.ran().len();
        (click(&keeper(&tool, move |_| may), &tool, &disk.root(0, false), name), before)
    };
    let (yes, before) = seen(true, 2);
    let check = |may, seen: &Seen, before| check(2, may, seen, before, &[]);
    assert_eq!(check(true, &yes, before), Ok(()));
    assert!(check(false, &yes, before).is_err(), "it ran");
    let (no, before) = seen(false, 2);
    assert_eq!(check(false, &no, before), Ok(()));
    assert!(check(true, &no, before).is_err(), "it did not run");
    assert!(self::check(2, false, &no, before, &["0"]).is_err(), "it does not name the one it lies in");
    assert!(check(false, &no, before + 1).is_err(), "it was started");
    let late = Seen { runs: true, ..seen(false, 2).0 };
    assert!(check(false, &late, before).is_err(), "it still runs");
    let silent = Seen { peeked: Peeked { tool: None, ..no.peeked.clone() }, ..no };
    assert!(check(false, &silent, before).is_err(), "it does not ask");
}

/// Also when another program takes it back, and while it still reads the project.
#[test]
fn it_ends_soon_after_the_yes_is_taken_back() {
    let (disk, tool) = (Disk { dir: tempfile::tempdir().unwrap() }, FakeTool::new());
    disk.clone(0, 0);
    let may = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let said = may.clone();
    let keeper = self::keeper(&tool, move |_| said.load(Ordering::SeqCst));
    assert!(click(&keeper, &tool, &disk.root(0, false), 2).runs);
    may.store(false, Ordering::SeqCst);
    assert!(soon(|| tool.alive() == 0 && keeper.running().is_empty()));
    may.store(true, Ordering::SeqCst);
    tool.does("never answers");
    let git = Git::open(&disk.root(0, false)).unwrap();
    let pressed = Pressed::named(NAMES[2], Some("use.ts")).at(&git, 3, None);
    let waits = Click::asking(|q| keeper.ask(q), git, pressed, Patience::CARD);
    assert!(soon(|| tool.alive() == 1));
    may.store(false, Ordering::SeqCst);
    assert!(soon(|| tool.alive() == 0 && keeper.running().is_empty()));
    assert!(waits.late(Duration::from_secs(10)).is_some_and(|late| late.is_empty()));
    assert_eq!(waits.silent().unwrap().is_over().unwrap(), "Fake’s own tool gave no answer this time");
    // Whoever takes it back may take its files first.
    let tool = FakeTool::new();
    tool.does("dies");
    let started = tool.dir.path().join("ran");
    let keeper = self::keeper(&tool, move |_| !started.exists());
    let git = Git::open(&disk.root(0, false)).unwrap();
    let pressed = Pressed::named(NAMES[2], Some("use.ts")).at(&git, 3, None);
    let waits = Click::asking(|q| keeper.ask(q), git, pressed, Patience::CARD);
    assert!(waits.late(Duration::from_secs(10)).is_some_and(|late| late.is_empty()));
    assert_eq!(waits.silent().unwrap().is_over().unwrap(), "Fake’s own tool gave no answer this time");
}

/// A clone need not have a checkout beside its folder.
#[test]
fn a_yes_counts_for_a_clone_that_is_kept_elsewhere() {
    let _one = one_at_a_time();
    let disk = Disk { dir: tempfile::tempdir().unwrap() };
    disk.clone(0, 0);
    let (one, at) = (disk.root(0, false), |name: &str| disk.dir.path().join(name));
    let of = |path: &Path| path.to_str().unwrap().to_string();
    sh(&one, &["clone", "-q", "--bare", &of(&one), &of(&at("bare.git"))]);
    sh(&at("bare.git"), &["worktree", "add", "-q", &of(&at("tree")), "main"]);
    std::fs::create_dir(at("whole")).unwrap();
    sh(&at("whole"), &["init", "-q"]);
    let add = ["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", &of(&one), "sub"];
    sh(&at("whole"), &add);
    for root in [at("tree"), at("whole/sub")] {
        let yes = support::allow(&root).unwrap();
        let yeses = exact::allowed();
        assert_eq!(yes.a_checkout(&yeses), Some(root.canonicalize().unwrap()));
        let net = Nothing::default();
        let shelf = Shelf::here().unwrap().with_tools(vec![to_fetch(TOOLS[0])]);
        let wanted = Wanted::of(&Config::load().unwrap());
        ready::catch_up(&wanted, &shelf, &net, Pace::Now, &|_| {});
        assert_eq!(BTreeSet::from_iter(net.asked()), BTreeSet::from([TOOLS[0].0.to_string()]), "{root:?}");
        exact::allowed().iter().for_each(|yes| exact::take_back(yes).unwrap());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(yes.a_checkout(&yeses), None);
    }
}

/// The folder above a project may become a repository while the question stands there.
#[test]
fn a_yes_counts_for_no_repository_that_was_not_named() {
    let _one = one_at_a_time();
    let disk = Disk { dir: tempfile::tempdir().unwrap() };
    disk.clone(0, 0);
    let root = disk.root(0, false);
    let named = exact::around(&root);
    sh(root.parent().unwrap(), &["init", "-q"]);
    assert!(exact::allow(&root, &named).is_err());
    assert_eq!(exact::allowed(), []);
    support::allow(&root).unwrap();
    assert_eq!(exact::allowed().len(), 2);
    exact::allowed().iter().for_each(|yes| exact::take_back(yes).unwrap());
}

/// A login shell may take seconds to say what it knows.
#[test]
fn nothing_runs_where_the_yes_goes_while_the_shell_is_asked() {
    let _one = one_at_a_time();
    let disk = Disk { dir: tempfile::tempdir().unwrap() };
    disk.clone(0, 0);
    let tool = FakeTool { asks_the_shell: true, ..FakeTool::new() };
    let server = Server { as_person: true, needs: Some(needs()), ..tool.server(2048) };
    let keeper = tool.keeper_with(server, Limits::default(), exact::may);
    let (root, settings) = (disk.root(0, false), murdock_core::config::default_path().unwrap());
    let takes_back = dirs::home_dir().unwrap().join("takes-back");
    for by_a_click in [true, false] {
        support::allow(&root).unwrap();
        let ((shell, looked), before) = (asked(), tool.ran().len());
        std::fs::write(&takes_back, settings.display().to_string()).unwrap();
        if by_a_click {
            assert!(!click(&keeper, &tool, &root, 0).runs);
        } else {
            let shelf = Shelf::here().unwrap().with_tools(vec![to_fetch(TOOLS[0])]);
            let net = Nothing::default();
            ready::catch_up(&Wanted::of(&Config::load().unwrap()), &shelf, &net, Pace::Now, &|_| {});
            assert!(net.asked().is_empty());
        }
        assert!(exact::allowed().is_empty() && !takes_back.exists());
        assert_eq!((asked(), tool.ran().len()), ((shell + 1, looked), before), "by a click: {by_a_click}");
    }
}

/// Somebody who puts it there after they read that it is missing is told.
#[test]
fn a_toolchain_that_came_is_told_of() {
    let _one = one_at_a_time();
    let disk = Disk { dir: tempfile::tempdir().unwrap() };
    disk.clone(0, 0);
    let server = Server { name: "comes".into(), needs: Some(needs()), ..of_one_file() };
    let shelf = Shelf::here().unwrap().with_tools(vec![server.clone()]);
    let yes = support::allow(&disk.root(0, false)).unwrap();
    let told = || {
        let told = Mutex::new(Vec::new());
        let tell = |t: Told| told.lock().unwrap().push(t);
        ready::catch_up(&Wanted::of(&Config::load().unwrap()), &shelf, &Gives(|| ()), Pace::WhenDue, &tell);
        let all = told.into_inner().unwrap().into_iter();
        all.filter_map(|t| if let Told::Tool { now, .. } = t { Some(now) } else { None }).collect::<Vec<_>>()
    };
    assert_eq!(told(), [State::Fetching, State::Here]);
    assert_eq!(told(), []);
    // As one says that is started once it went.
    shelf.looked(&server, &disk.root(0, false), &Err("Made-up is not on this computer".into()));
    assert_eq!(told(), [State::Here]);
    assert_eq!(told(), []);
    exact::take_back(&yes).unwrap();
}

/// One whose only file is `it`.
fn of_one_file() -> Server {
    let hash = |bytes: &[u8]| -> String {
        <sha2::Sha256 as sha2::Digest>::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    };
    let text = format!(
        "[[server]]\nname = 'java'\ntitle = 'Java'\nversion = 'made-up'\nlicence = 'MIT'\n\
         languages = {{ typescript = 'ts' }}\nmost_memory_mb = 1\nprogram = 'tool'\n\
         [server.fetch.{}-{}]\nsha256 = '{}'\n\
         parts = [{{ url = 'https://tools.example/tool', sha256 = '{}', bytes = 2, into = 'tool', plain = true }}]\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        hash(format!("{} tool\n", hash(b"it")).as_bytes()),
        hash(b"it"),
    );
    exact::read_servers(&text).unwrap().remove(0)
}

/// Gives the one file of a tool, once `first` was done.
struct Gives<F: Fn() + Sync>(F);

impl<F: Fn() + Sync> Net for Gives<F> {
    fn get(&self, _: &str) -> anyhow::Result<Option<Vec<u8>>> {
        (self.0)();
        Ok(Some(b"it".to_vec()))
    }

    fn reaches(&self) -> bool {
        true
    }

    fn files(&self, _: &str, _: &Path) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

#[test]
fn nothing_stays_of_a_tool_whose_last_yes_went_while_it_was_fetched() {
    let _one = one_at_a_time();
    let disk = Disk { dir: tempfile::tempdir().unwrap() };
    disk.clone(0, 0);
    let server = of_one_file();
    let shelf = Shelf::here().unwrap().with_tools(vec![server.clone()]);
    let tools = exact::tools_dir().unwrap();
    let catch_up = |first: &(dyn Fn() + Sync)| {
        let wanted = Wanted::of(&Config::load().unwrap());
        ready::catch_up(&wanted, &shelf, &Gives(first), Pace::Now, &|_| {});
    };
    let take_back = || exact::allowed().iter().for_each(|yes| exact::take_back(yes).unwrap());
    let allow = || support::allow(&disk.root(0, false)).unwrap();
    allow();
    catch_up(&take_back);
    assert!(exact::allowed().is_empty() && !server.folder(&tools).exists());
    allow();
    catch_up(&|| ());
    assert!(server.was_checked(&tools));
    // As the one in another program does, which ends after the yes went.
    take_back();
    assert!(server.is_here(&tools));
    catch_up(&|| panic!("nobody said yes"));
    assert!(!server.folder(&tools).exists() && !server.was_checked(&tools));
    // A lock that leads elsewhere is not opened.
    let (theirs, lock) = (disk.dir.path().join("theirs"), tools.join(".java.lock"));
    std::fs::write(&theirs, "theirs").unwrap();
    std::fs::remove_file(&lock).unwrap();
    std::os::unix::fs::symlink(&theirs, &lock).unwrap();
    allow();
    catch_up(&|| ());
    take_back();
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "theirs");
}

struct Here(Arc<Session>);

impl Owner for Here {
    fn changed(&self, _: &str) {}

    fn repositories(&self) -> Vec<Owned> {
        Vec::new()
    }

    fn sessions(&self, _fresh: bool) -> Vec<Arc<Session>> {
        vec![self.0.clone()]
    }
}

/// The yes is the computer's to give: a phone hears that there is a tool, and nothing it asks is a yes.
#[test]
fn a_phone_hears_of_it_and_is_not_asked() {
    home();
    let (dir, work, git) = repo();
    commit(&work, "cart.component.html", "<p>{{ cart.total }}</p>\n", "The cart");
    // Where the word is written is no answer that keeps the question away.
    commit(&work, "sum.component.html", "<p>{{ sum }}</p>\n<b>{{ sum }}</b>\n", "The sum");
    commit(&work, "many.zzz", &"put(orders)\n".repeat(40), "Many");
    let forge = Arc::new(FakeForge::new(ProviderKind::GitLab));
    let mut session = Session::over(git.clone(), forge).unwrap();
    session.repo =
        RepoRef { provider: Some(ProviderKind::GitLab), workspace: "acme".into(), repo: "api".into() };
    let machine = dir.path().join("machine");
    let code = Grants::at(&machine).issue_code(Scope::Act, 60, now()).unwrap();
    let (token, _) = Grants::at(&machine).redeem(&code, "phone", now()).unwrap();
    let daemon = Daemon::new(machine, Box::new(Here(Arc::new(session))));
    let branch = sh(&work, &["branch", "--show-current"]);
    let peek = |name: &str, from: &str| -> serde_json::Value {
        let asked = daemon.handle(&Request {
            method: "GET".into(),
            path: format!("/v1/peek?repo=acme/api&branch={branch}&name={name}&from={from}&line=1"),
            bearer: Some(token.clone()),
            body: Vec::new(),
            range: None,
            gzip: false,
            from_page: false,
        });
        assert_eq!(asked.status, 200, "{}", asked.body);
        serde_json::from_str(&asked.body).unwrap()
    };
    for (name, from) in [("total", "cart.component.html"), ("sum", "sum.component.html")] {
        let seen = peek(name, from);
        let note = seen["note"].as_str().unwrap_or_default();
        assert!(note.contains("Angular’s own tool") && note.contains("on the computer"), "{seen}");
        assert_eq!(note.contains("By word"), name == "sum", "{seen}");
    }
    // Every place that is listed is on the phone, and what is not is counted.
    let seen = peek("orders", "many.zzz");
    let rows = |of: &str| seen[of].as_array().unwrap().len();
    assert_eq!(rows("declared") + rows("uses"), 24, "{seen}");
    assert!(seen["note"].as_str().unwrap().ends_with("15 more are not listed."), "{seen}");
    assert!(!exact::may(&work));
}
