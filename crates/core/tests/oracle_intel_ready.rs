//! Law:              Whatever repositories are picked, in whatever order and at once, every file of a language there is
//!                   a parser for ends up coloured by itself. A download that is slow, cut, wrong, missing or refused
//!                   is tried again and holds back no other. Until then the file is plain, and the state says why. A
//!                   language here is never fetched again, and with automatic fetching off none is. The same holds for
//!                   a tool that reads one of the languages of a clone a person said yes for: it is there as its makers'
//!                   package has it, or not at all, and comes with automatic fetching off as well.
//! Source:           decided 2026-12-24: colours come without a setting, and it can be checked that
//!                   they do; `docs/code-intelligence.md`, "How a language gets here".
//! Domain:           clones and repositories without one, languages carried, fetched and without a parser, a tool, and up
//!                   to two bad answers before the right one, for each and for a repository's list of files. Held apart:
//!                   how long a try waits and what a person removed (`intel_listed`), and git's own reading of a host.
//! Reference:        `Model`: a language is here from the try that is one past its bad answers, counted from the first
//!                   try at which a repository that has it could be read. Written from the law.
//! Production path:  `intel::ready::catch_up` and `read`, called by the window (`app/languages.rs`) and `packs fetch`.
//! Prove it rejects: `a_language_that_never_comes_is_caught`.

mod oracle;
mod support;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Result, bail};
use murdock_core::intel::ready::{self, At, Look, Net, Online, Pace, Picked, Shelf, State, Wanted};
use murdock_core::intel::{Lang, exact, lang, pack, pack_source as source};
use proptest::prelude::*;
use sha2::{Digest as _, Sha256};
use support::{sh, tool};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Reads {
    Carried(&'static str),
    Fetched(&'static str),
    Nobody(&'static str),
    NoCode,
}
use Reads::*;

/// A repository's files, what reads each, and a sample of it in `testdata/lang`.
const FILES: [(&str, Reads, &str); 12] = [
    ("infra/main.tf", Fetched("terraform"), "sample.tf"),
    ("infra/prod.tfvars", Fetched("terraform"), "sample.tf"),
    ("Makefile", Fetched("make"), "Makefile"),
    ("pom.xml", Fetched("xml"), "sample.csproj"),
    ("cmd/main.go", Fetched("go"), "sample.go"),
    ("app/views.py", Fetched("python"), "sample.py"),
    ("Jenkinsfile", Fetched("groovy"), "sample.gradle"),
    ("src/lib.rs", Carried("rust"), "sample.rs"),
    ("web/index.html", Carried("html"), "sample.html"),
    ("schema.sql", Nobody("SQL"), ""),
    ("LICENSE", NoCode, ""),
    ("web/app.ts", Carried(READ_BY_THE_TOOL), "sample.ts"),
];
const FETCHED: [&str; 7] = ["terraform", "make", "xml", "go", "python", "groovy", TOOL];
/// One more thing that is fetched: a tool, and the one language here it reads.
const TOOL: &str = "a tool";
const READ_BY_THE_TOOL: &str = "typescript";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Bad {
    Cut,
    HungUp,
    OtherBytes,
    Missing,
    Refused,
}

/// The bad answers a thing gives before the right one, and whether each comes slowly.
type Answers = (Vec<Bad>, bool);

#[derive(Debug, Clone)]
struct Repo {
    files: BTreeSet<usize>,
    /// `None` for a clone; else how often its host fails to say what is in it.
    host: Option<usize>,
}

#[derive(Debug, Clone)]
struct Case {
    /// Each repository, and whether it is picked while the one before is still looked at.
    picks: Vec<(Repo, bool)>,
    languages: Vec<Answers>,
    auto: bool,
}

/// How many tries make everything right: two bad lists, then two bad downloads.
const TRIES: usize = 5;

struct Server {
    /// By the path asked for: the language, and what is still to be answered.
    left: Mutex<HashMap<String, (&'static str, Answers)>>,
    asked: Mutex<HashMap<&'static str, usize>>,
}

fn server() -> &'static Server {
    static SERVER: OnceLock<&'static Server> = OnceLock::new();
    SERVER.get_or_init(|| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let home = Box::leak(Box::new(tempfile::tempdir().unwrap())).path();
        // SAFETY: under the lock of `judge`, before this process has read any of them or started a thread that does.
        unsafe {
            std::env::set_var("HOME", home);
            std::env::set_var(pack::BY_DOWNLOAD, "1");
            let port = listener.local_addr().unwrap().port();
            std::env::set_var(source::HOST_ENV, format!("http://127.0.0.1:{port}"));
        }
        let server: &Server = Box::leak(Box::new(Server { left: Mutex::default(), asked: Mutex::default() }));
        murdock_core::work::spawn("oracle_intel_ready", move || {
            for stream in listener.incoming().flatten() {
                murdock_core::work::spawn("oracle_intel_ready", move || drop(server.answer(stream)));
            }
        });
        server
    })
}

impl Server {
    fn answer(&self, mut out: std::net::TcpStream) -> std::io::Result<()> {
        let mut lines = BufReader::new(out.try_clone()?).lines();
        let first = lines.next().transpose()?.unwrap_or_default();
        while lines.next().transpose()?.is_some_and(|l| !l.is_empty()) {}
        let path = first.split(' ').nth(1).unwrap_or_default();
        let (name, bad, slow) = {
            let mut left = self.left.lock().unwrap();
            let Some((name, (bad, slow))) = left.get_mut(path) else {
                return write!(out, "HTTP/1.1 500 Not one of ours\r\nContent-Length: 0\r\n\r\n");
            };
            (*name, (!bad.is_empty()).then(|| bad.remove(0)), *slow)
        };
        *self.asked.lock().unwrap().entry(name).or_default() += 1;
        if slow {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let right = || match name {
            TOOL => package().0.clone(),
            name => std::fs::read(repository().join("packs").join(name).join("parser.wasm")).unwrap(),
        };
        let (status, said, body) = match bad {
            None => (200, right().len(), right()),
            Some(Bad::Cut) => (200, right().len(), right()[..right().len() / 2].to_vec()),
            Some(Bad::OtherBytes) => (200, 9, b"not wasm!".to_vec()),
            Some(Bad::Missing) => (404, 0, Vec::new()),
            Some(Bad::Refused) => (503, 0, Vec::new()),
            Some(Bad::HungUp) => return Ok(()),
        };
        write!(out, "HTTP/1.1 {status} X\r\nContent-Length: {said}\r\nConnection: close\r\n\r\n")?;
        out.write_all(&body)
    }
}

const PROGRAM: &str = "#!/bin/sh\nexit 1\n";

/// The tool's package, and what this app would know of it.
fn package() -> &'static (Vec<u8>, exact::Server) {
    static PACKAGE: OnceLock<(Vec<u8>, exact::Server)> = OnceLock::new();
    PACKAGE.get_or_init(|| {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), Default::default()));
        for (path, text) in [("package/LICENSE", "free"), ("package/bin/tool", PROGRAM)] {
            let mut head = tar::Header::new_gnu();
            head.set_size(text.len() as u64);
            head.set_mode(0o644);
            head.set_cksum();
            tar.append_data(&mut head, path, text.as_bytes()).unwrap();
        }
        let bytes = tar.into_inner().unwrap().finish().unwrap();
        let hash = |bytes: &[u8]| murdock_core::text::hex(&Sha256::digest(bytes));
        let whole = format!("{} LICENSE\n{} bin/tool\n", hash(b"free"), hash(PROGRAM.as_bytes()));
        let server = format!(
            "[[server]]\nname = 'typescript'\ntitle = 'Tool'\nversion = '1.0'\nlicence = 'MIT'\n\
             languages = {{ {READ_BY_THE_TOOL} = 'ts' }}\nmost_memory_mb = 1\nprogram = 'bin/tool'\n\
             [server.fetch.{}-{}]\nsha256 = '{}'\n\
             parts = [{{ url = 'https://tools.example/tool.tgz', sha256 = '{}', bytes = {} }}]\n",
            std::env::consts::OS,
            std::env::consts::ARCH,
            hash(whole.as_bytes()),
            hash(&bytes),
            bytes.len(),
        );
        (bytes, exact::read_servers(&server).unwrap().remove(0))
    })
}

/// A fetch that was killed leaves what it had unpacked. One that is under way in another program has the lock.
#[test]
fn what_a_killed_fetch_left_goes_with_the_next() {
    let (bytes, tool) = package();
    let dir = tempfile::tempdir().unwrap();
    let (tools, get) = (dir.path(), |_: &str| Ok(Some(bytes.clone())));
    let (left, another) = (tools.join(".typescript-left"), tools.join(".other-left"));
    for folder in [&left, &another] {
        std::fs::create_dir_all(folder.join("bin")).unwrap();
    }
    let lock = std::fs::File::create(tools.join(".typescript.lock")).unwrap();
    lock.lock().unwrap();
    std::thread::scope(|s| {
        let fetch =
            murdock_core::work::spawn_scoped(s, "oracle_intel_ready", || tool.bring(tools, &get, None));
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(left.exists() && !tool.is_here(tools), "it waits for the one that has the lock");
        drop(lock);
        fetch.join().unwrap().unwrap();
    });
    assert!(tool.is_here(tools) && !left.exists() && another.exists());
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The real downloads, and hosts that say what is in a repository when they are ready to.
struct World<'a> {
    hosts: &'a Mutex<HashMap<String, (usize, Vec<String>)>>,
}

impl Net for World<'_> {
    fn get(&self, url: &str) -> Result<Option<Vec<u8>>> {
        Online.get(url)
    }

    fn reaches(&self) -> bool {
        Online.reaches()
    }

    fn files(&self, address: &str, _: &Path) -> Result<Vec<String>> {
        match self.hosts.lock().unwrap().get_mut(address).unwrap() {
            (0, files) => Ok(files.clone()),
            (left, _) => {
                *left -= 1;
                bail!("fatal: unable to access '{address}': Could not resolve host")
            }
        }
    }
}

/// From which try each language that has to be fetched is here.
fn model(case: &Case) -> BTreeMap<&'static str, usize> {
    let mut here = BTreeMap::new();
    for (repo, _) in &case.picks {
        for ix in &repo.files {
            let name = match FILES[*ix].1 {
                Fetched(name) => name,
                Carried(READ_BY_THE_TOOL) => TOOL,
                _ => continue,
            };
            // A yes is for a clone, and all here have one.
            if name == TOOL && repo.host.is_some() {
                continue;
            }
            let bad = &case.languages[FETCHED.iter().position(|n| *n == name).unwrap()].0;
            let from = repo.host.unwrap_or(0) + bad.len();
            here.entry(name).and_modify(|had: &mut usize| *had = from.min(*had)).or_insert(from);
        }
    }
    here
}

fn judge(case: &Case, model: &BTreeMap<&'static str, usize>) -> Result<(), String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let server = server();
    let shelf = Shelf::here().unwrap().with_tools(vec![package().1.clone()]);
    let tools = exact::tools_dir().unwrap();
    let _ = std::fs::remove_dir_all(&tools);
    let _ = std::fs::remove_file(murdock_core::config::default_path().unwrap());
    let _ = std::fs::remove_dir_all(pack::installed_dir().unwrap());
    let _ = std::fs::remove_dir_all(murdock_core::brand::cache_dir().unwrap().join("languages"));
    lang::reload();
    server.asked.lock().unwrap().clear();
    *server.left.lock().unwrap() = FETCHED
        .iter()
        .zip(&case.languages)
        .map(|(name, answers)| {
            let path = match source::known(name) {
                Some(e) => format!("/github.com/{}/releases/download/{}/{}", e.repo, e.release, e.wasm),
                None => "/tools.example/tool.tgz".to_string(),
            };
            (path, (*name, answers.clone()))
        })
        .collect();

    let clones = tempfile::tempdir().unwrap();
    let hosts = Mutex::default();
    let world = World { hosts: &hosts };
    let mut wanted = Wanted { auto: case.auto, ..Wanted::default() };
    std::thread::scope(|s| {
        let (mut before, shelf, world) = (Vec::new(), &shelf, &world);
        for (n, (repo, at_once)) in case.picks.iter().enumerate() {
            let name = format!("acme/r{n}");
            let files: Vec<String> = repo.files.iter().map(|ix| FILES[*ix].0.to_string()).collect();
            let at = match repo.host {
                Some(bad) => {
                    let address = format!("https://host.example/{name}.git");
                    hosts.lock().unwrap().insert(address.clone(), (bad, files));
                    At::Host(address)
                }
                None => At::Clone(clone(&clones.path().join(n.to_string()), &files)),
            };
            if let At::Clone(root) = &at {
                wanted.yeses.push(exact::allow(root, &exact::around(root)).unwrap());
            }
            wanted.repositories.push(Picked { name, at });
            if !at_once {
                before.drain(..).for_each(|t: std::thread::ScopedJoinHandle<()>| t.join().unwrap());
            }
            let wanted = wanted.clone();
            let pick = move || ready::catch_up(&wanted, shelf, world, Pace::WhenDue, &|_| {});
            before.push(murdock_core::work::spawn_scoped(s, "oracle_intel_ready", pick));
        }
    });
    stands(case, model, &wanted, &shelf, 0)?;
    for tried in 1..TRIES {
        ready::catch_up(&wanted, &shelf, &world, Pace::Now, &|_| {});
        stands(case, model, &wanted, &shelf, tried)?;
    }
    for (name, from) in model {
        let bad = case.languages[FETCHED.iter().position(|n| n == name).unwrap()].0.len();
        let asked = server.asked.lock().unwrap().get(name).copied().unwrap_or(0);
        let right = if case.auto || *name == TOOL { bad + 1 } else { 0 };
        if asked != right {
            return Err(format!("{name}, here from try {from}, was asked for {asked} times, not {right}"));
        }
    }
    Ok(())
}

fn clone(at: &Path, files: &[String]) -> PathBuf {
    std::fs::create_dir_all(at).unwrap();
    files.iter().for_each(|file| tool::write(at, file, "x\n"));
    sh(at, &["init", "-q"]);
    sh(at, &["add", "-A"]);
    at.to_path_buf()
}

/// Whether what is said and what is coloured is what the model has after so many tries.
fn stands(
    case: &Case,
    model: &BTreeMap<&'static str, usize>,
    wanted: &Wanted,
    shelf: &Shelf,
    tried: usize,
) -> Result<(), String> {
    let ready = ready::read(wanted, shelf);
    let wrong = |what: String| Err(format!("after try {tried}: {what}\n{ready:#?}"));
    if ready.busy() {
        return wrong("something is still on its way with nobody at it".into());
    }
    for (n, (repo, _)) in case.picks.iter().enumerate() {
        let known = repo.host.is_none_or(|bad| tried >= bad);
        match &ready.repositories[n].look {
            Look::Known { files } if known && *files == repo.files.len() => {}
            Look::Unknown { why, offline: true } if !known && !why.is_empty() => {}
            look => return wrong(format!("repository {n} is {look:?}")),
        }
        if !known {
            continue;
        }
        for ix in &repo.files {
            let (path, reads, sample) = FILES[*ix];
            let coloured = Lang::of_path(path).is_some_and(|lang| {
                let text = std::fs::read_to_string(repository().join("testdata/lang").join(sample)).unwrap();
                murdock_core::highlight::highlight(lang, &text).iter().any(|l| !l.spans.is_empty())
            });
            let (name, here) = match reads {
                Carried(name) => (name, true),
                Fetched(name) => (name, case.auto && tried >= model[name]),
                Nobody(name) => {
                    if coloured || !ready.without.iter().any(|w| w.name == name) {
                        return wrong(format!("{path} is not said to stay plain"));
                    }
                    continue;
                }
                NoCode => continue,
            };
            if coloured != here {
                return wrong(format!("{path} is {}coloured", if coloured { "" } else { "not " }));
            }
            let is_right = |state: Option<&State>, here: bool| match state {
                Some(State::Here) => here,
                Some(State::Failed { why, .. }) => !here && case.auto && !why.is_empty(),
                Some(State::Missing) => !here && !case.auto,
                _ => false,
            };
            if !is_right(ready.of(name).map(|l| &l.state), here) {
                return wrong(format!("{name} is said to be otherwise"));
            }
            if name == READ_BY_THE_TOOL {
                let here = model.get(TOOL).is_some_and(|from| tried >= *from);
                let (tool, tools) = (&package().1, exact::tools_dir().unwrap());
                let runs = tool.checked(&tools).ok();
                let runs = runs.and_then(|p| std::fs::read_to_string(p.join("bin/tool")).ok());
                if runs != here.then(|| PROGRAM.to_string()) || tool.is_here(&tools) != here {
                    return wrong(format!("the tool is {}there", if here { "not " } else { "" }));
                }
                let said = ready.tools.first().map(|t| &t.state);
                let is_right = match (model.contains_key(TOOL), said) {
                    (true, Some(State::Here)) => here,
                    (true, Some(State::Failed { why, .. })) => !here && !why.is_empty(),
                    (false, None) => true,
                    _ => false,
                };
                if !is_right {
                    return wrong("the tool is said to be otherwise".into());
                }
            }
        }
    }
    let left = std::fs::read_dir(exact::tools_dir().unwrap()).into_iter().flatten().flatten();
    match left.map(|e| e.file_name()).find(|name| name != "typescript-1.0" && name != ".typescript.lock") {
        Some(part) => wrong(format!("{part:?} was left behind")),
        None => Ok(()),
    }
}

fn answers() -> impl Strategy<Value = Answers> {
    let bad = prop::sample::select(vec![Bad::Cut, Bad::HungUp, Bad::OtherBytes, Bad::Missing, Bad::Refused]);
    (prop::collection::vec(bad, 0..=2), any::<bool>())
}

fn case() -> impl Strategy<Value = Case> {
    let repo = (prop::collection::btree_set(0..FILES.len(), 1..6), prop::option::of(0usize..=2))
        .prop_map(|(files, host)| Repo { files, host });
    (
        prop::collection::vec((repo, any::<bool>()), 1..5),
        prop::collection::vec(answers(), FETCHED.len()),
        prop::bool::weighted(0.9),
    )
        .prop_map(|(picks, languages, auto)| Case { picks, languages, auto })
}

/// Every case starts git, and compiles nothing twice.
fn cases() -> ProptestConfig {
    let config = oracle::config();
    ProptestConfig { cases: config.cases / 64, ..config }
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn every_file_of_a_known_language_ends_coloured(case in case()) {
        let judged = judge(&case, &model(&case));
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
    }
}

#[test]
fn a_language_that_never_comes_is_caught() {
    let repo = Repo { files: BTreeSet::from([2]), host: None };
    let mut languages = vec![(Vec::new(), false); FETCHED.len()];
    languages[1].0 = vec![Bad::Missing; TRIES];
    let case = Case { picks: vec![(repo, false)], languages, auto: true };
    let said = judge(&case, &BTreeMap::from([("make", 0)])).unwrap_err();
    assert!(said.starts_with("after try 0: Makefile is not coloured"), "{said}");
    let said = judge(&case, &BTreeMap::from([("make", 9)])).unwrap_err();
    assert!(said.starts_with("make, here from try 9, was asked for 5 times"), "{said}");
}
