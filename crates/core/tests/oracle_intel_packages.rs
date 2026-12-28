//! Law: what a language's own tool is after it was fetched is every wanted file of its makers' package with its bytes, in
//! the folder it is wanted in, and nothing beside them; or it is not there at all and nothing is left of the try. One
//! that is built here is what its build made, and nothing of the build stays. The build ends with all it started where it
//! takes too long or is not wanted any more.
//!
//! Source: `servers.toml`, which says what a part opens into; `docs/code-intelligence.md`, "The language's own tool".
//! Domain: zips as Python writes them, to a file or to a pipe, stored or packed, with a comment and folders of their own;
//! `tar.gz` and one packed file; folders left out by name and by how many; a byte of the package that is another, in a
//! package that was pinned with it. Held apart: what is fetched when (`oracle_intel_ready.rs`).
//! Reference: the files the package was made of.
//! Production path: `Server::{bring, checked}`.
//! Prove it rejects: `the_check_sees_a_file_too_many`.

mod oracle;
mod support;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use murdock_core::intel::exact::{Server, With, hash_of, read_servers};
use proptest::prelude::*;
use sha2::{Digest, Sha256};
use support::tool::{is_alive, soon};
use support::write_program;

type Files = BTreeMap<String, Vec<u8>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Zip { packed: bool, piped: bool, comment: usize },
    TarGz,
}

#[derive(Debug, Clone)]
struct Case {
    kind: Kind,
    files: Files,
    /// The folder of the package that is wanted, and how many more are left out.
    under: String,
    outer: usize,
    /// This byte of the package is another one.
    flipped: Option<usize>,
}

const ZIPS: &str = "
import json, sys, zipfile
files, packed, comment = json.loads(sys.stdin.read())
out = sys.stdout.buffer if sys.argv[1] == '-' else sys.argv[1]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED if packed else zipfile.ZIP_STORED) as z:
    z.comment = b'c' * comment
    z.mkdir('folder')
    for path, text in files.items():
        z.writestr(path, bytes(text))
";

fn package(case: &Case, dir: &Path) -> Vec<u8> {
    let mut bytes = match case.kind {
        Kind::Zip { packed, piped, comment } => {
            let at = dir.join("package.zip");
            let to = if piped { "-".into() } else { at.clone().into_os_string() };
            let mut cmd = Command::new("python3");
            cmd.args(["-c", ZIPS]).arg(to).stdin(Stdio::piped()).stdout(Stdio::piped());
            let mut python = cmd.spawn().unwrap();
            let told = serde_json::to_vec(&(&case.files, packed, comment)).unwrap();
            python.stdin.take().unwrap().write_all(&told).unwrap();
            let out = python.wait_with_output().unwrap();
            assert!(out.status.success());
            if piped { out.stdout } else { std::fs::read(at).unwrap() }
        }
        Kind::TarGz => {
            let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), Default::default()));
            for (path, text) in &case.files {
                let mut head = tar::Header::new_gnu();
                head.set_size(text.len() as u64);
                head.set_cksum();
                tar.append_data(&mut head, path, text.as_slice()).unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap()
        }
    };
    if let Some(at) = case.flipped {
        let at = at % bytes.len();
        bytes[at] ^= 0x41;
    }
    bytes
}

fn hash(bytes: &[u8]) -> String {
    murdock_core::text::hex(&Sha256::digest(bytes))
}

/// The hash of a folder with these in it, as `hash_of` describes it.
fn hash_of_all(files: &Files) -> String {
    let all: Vec<String> = files.iter().map(|(path, text)| format!("{} {path}\n", hash(text))).collect();
    hash(all.concat().as_bytes())
}

/// The files that are wanted of it, by where they go. The program is always one.
fn wanted(case: &Case) -> Files {
    let under = |path: &String| match case.under.as_str() {
        "" => Some(path.clone()),
        under => path.strip_prefix(&format!("{under}/")).map(str::to_string),
    };
    let left = |path: String| Some(path.splitn(case.outer + 1, '/').nth(case.outer)?.to_string());
    let of = |(path, text): (&String, &Vec<u8>)| Some((format!("in/{}", left(under(path)?)?), text.clone()));
    case.files.iter().filter_map(of).collect()
}

fn server(rest: &str, part: &str, bytes: &[u8], known: &str) -> Server {
    let text = format!(
        "[[server]]\nname = 'tool'\ntitle = 'Tool'\nversion = '1'\nlicence = 'MIT'\nlanguages = {{}}\n\
         most_memory_mb = 1\n{rest}\n[server.fetch.any]\nsha256 = '{known}'\n\
         parts = [{{ url = 'https://tools.example/it', sha256 = '{}', bytes = 1, {part} }}]\n",
        hash(bytes)
    );
    read_servers(&text).unwrap().remove(0)
}

/// Every file in `tools`, but for the locks.
fn all_in(tools: &Path) -> Files {
    let (mut files, mut folders) = (Files::new(), vec![tools.to_path_buf()]);
    while let Some(at) = folders.pop() {
        for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = path.strip_prefix(tools).unwrap().display().to_string();
            if path.is_dir() {
                if std::fs::read_dir(&path).unwrap().count() == 0 {
                    files.insert(format!("{name}/"), Vec::new());
                }
                folders.push(path);
            } else if !name.ends_with(".lock") {
                files.insert(name, std::fs::read(path).unwrap());
            }
        }
    }
    files
}

fn check(case: &Case, came: Result<(), String>, there: &Files) -> Result<(), String> {
    let right: Files =
        wanted(case).into_iter().map(|(path, text)| (format!("tool-1/{path}"), text)).collect();
    match came {
        Ok(()) if *there == right => Ok(()),
        Ok(()) => Err(format!("{:?} is right, not {:?}", right.keys(), there.keys())),
        Err(e) if case.flipped.is_none() => Err(e),
        Err(_) if there.is_empty() => Ok(()),
        Err(e) => Err(format!("{e}, and this is left: {:?}", there.keys())),
    }
}

fn run(case: &Case) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let bytes = package(case, dir.path());
    let archive = if case.kind == Kind::TarGz { "tar_gz" } else { "zip" };
    let part =
        format!("into = 'in', archive = '{archive}', under = '{}', outer = {}", case.under, case.outer);
    let tool = server("program = 'in/tool'", &part, &bytes, &hash_of_all(&wanted(case)));
    let tools = dir.path().join("tools");
    let came = tool.bring(&tools, &|_| Ok(Some(bytes.clone())), None).map_err(|e| format!("{e:#}"));
    if came.is_ok() {
        tool.checked(&tools).map_err(|e| format!("{e:#}"))?;
    }
    check(case, came, &all_in(&tools))
}

fn case() -> impl Strategy<Value = Case> {
    let zip = (any::<bool>(), any::<bool>(), prop_oneof![Just(0), 1..300usize]);
    let zip = zip.prop_map(|(packed, piped, comment)| Kind::Zip { packed, piped, comment });
    let text = prop_oneof![
        Just(Vec::new()),
        prop::collection::vec(any::<u8>(), 1..200),
        (any::<u8>(), 1..100_000usize).prop_map(|(b, n)| vec![b; n]),
    ];
    let files = prop::collection::btree_map("[ab]{1,2}(/[abü ]{1,3}){0,2}\\.x", text.clone(), 0..5);
    let under = prop::sample::select(vec!["", "wanted", "wanted/deep er"]);
    (
        prop_oneof![3 => zip, 1 => Just(Kind::TarGz)],
        files,
        text,
        under,
        0..2usize,
        prop::option::weighted(0.3, any::<usize>()),
    )
        .prop_map(|(kind, files, program, under, outer, flipped)| {
            let at = |path: &str| {
                let parts = [under, if outer == 1 { "first" } else { "" }, path];
                parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/")
            };
            // What is not wanted lies beside it. Without a folder that is wanted, all is.
            let beside =
                files.iter().filter(|_| !under.is_empty()).map(|(path, text)| (path.clone(), text.clone()));
            let within = files.iter().map(|(path, text)| (at(path), text.clone()));
            let files = within.chain(beside.map(|(p, t)| (format!("beside/{p}"), t)));
            let files = files.chain([(at("tool"), program)]).collect();
            Case { kind, files, under: under.into(), outer, flipped }
        })
}

/// Every case starts Python.
fn cases() -> ProptestConfig {
    let config = oracle::config();
    ProptestConfig { cases: config.cases / 8, ..config }
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn a_tool_is_all_of_its_package_or_not_there(case in case()) {
        let judged = run(&case);
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
    }
}

#[test]
fn the_check_sees_a_file_too_many() {
    let files = Files::from([("tool".into(), vec![1]), ("a".into(), vec![2])]);
    let case = Case { kind: Kind::TarGz, files, under: String::new(), outer: 0, flipped: None };
    let mut there = Files::from([("tool-1/in/tool".to_string(), vec![1]), ("tool-1/in/a".into(), vec![2])]);
    assert_eq!(check(&case, Ok(()), &there), Ok(()));
    assert!(check(&Case { flipped: Some(1), ..case.clone() }, Err("no".into()), &there).is_err(), "left");
    there.insert("tool-1/in/b".into(), vec![3]);
    assert!(check(&case, Ok(()), &there).is_err(), "one too many");
    there.clear();
    assert!(check(&case, Err("no".into()), &there).is_err(), "it did not come");
}

#[test]
fn one_packed_file_is_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), Default::default());
    gz.write_all(b"it").unwrap();
    let bytes = gz.finish().unwrap();
    let known = hash_of_all(&Files::from([("tool".into(), b"it".to_vec())]));
    let tool =
        server("program = 'tool'\nleaves = ['cache']", "into = 'tool', archive = 'gz'", &bytes, &known);
    tool.bring(dir.path(), &|_| Ok(Some(bytes.clone())), None).unwrap();
    let right = Files::from([("tool-1/tool".into(), b"it".to_vec())]);
    assert_eq!(all_in(dir.path()), right);
    // What it leaves beside itself goes, where the app knows of it, before it is looked at.
    let leaves = |folder: &str| {
        std::fs::create_dir_all(dir.path().join("tool-1").join(folder)).unwrap();
        std::fs::write(dir.path().join("tool-1").join(folder).join("x"), "x").unwrap();
    };
    leaves("cache");
    tool.checked(dir.path()).unwrap();
    assert_eq!(all_in(dir.path()), right);
    leaves("other");
    assert!(tool.checked(dir.path()).is_err());
}

/// A made-up toolchain makes the program of the source, and leaves much behind.
#[test]
fn one_that_is_built_is_what_the_build_made() {
    let dir = tempfile::tempdir().unwrap();
    let (tools, toolchain) = (dir.path().join("tools"), dir.path().join("build"));
    let rest = "program = 'bin/tool'\n[server.build]\nfrom = 'src'\nargs = ['make', '{program}']\nenv = { KEPT = '{tmp}/kept' }";
    let source = dir.path().join("source.gz");
    let mut gz = flate2::write::GzEncoder::new(std::fs::File::create(&source).unwrap(), Default::default());
    gz.write_all(b"the source").unwrap();
    gz.finish().unwrap();
    let bytes = std::fs::read(source).unwrap();
    let known = hash_of_all(&Files::from([("src/it".into(), b"the source".to_vec())]));
    let tool = server(rest, "into = 'src/it', archive = 'gz'", &bytes, &known);
    let bring = |with: Option<&With>| {
        tool.bring(&tools, &|_| Ok(Some(bytes.clone())), with).map_err(|e| format!("{e:#}"))
    };
    let env = [("THEIRS", "yes"), ("PATH", "/usr/bin:/bin")].map(|(name, is)| (name.into(), is.into()));
    let may = Arc::new(AtomicBool::new(true));
    let still = may.clone();
    let with = With {
        toolchain: toolchain.clone(),
        env: env.into(),
        may: Arc::new(move || still.load(Ordering::SeqCst)),
        limit: Duration::from_secs(60),
    };
    assert_eq!(bring(None), Err("Tool 1: the toolchain it is built with is not here".into()));
    // Go keeps what it fetches where nobody may write. What a link leads to is not the build's.
    let theirs = dir.path().join("theirs");
    std::fs::create_dir(&theirs).unwrap();
    // not started: a folder nobody may write in.
    std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o555)).unwrap();
    let locks = format!(
        "mkdir -p \"$KEPT/a/b\"\necho x > \"$KEPT/a/b/x\"\nln -s '{}' \"$KEPT/a/link\"\nchmod -R a-w \"$KEPT\"\n",
        theirs.display()
    );
    let fails = "echo 'no answer: https://anna:hush@office.example/a?key=hush' >&2\necho >&2\nexit 1\n";
    write_program(&toolchain, &format!("#!/bin/sh\n{locks}{fails}"));
    let why = "Tool 1: it could not be built: no answer: https://…@office.example/a?…";
    assert_eq!(bring(Some(&with)), Err(why.into()));
    let is_empty = || std::fs::read_dir(&tools).unwrap().flatten().all(|e| e.path().is_file());
    assert!(is_empty() && all_in(&tools).is_empty() && !tool.is_here(&tools));
    // So too what one left that was killed.
    let left = tools.join(".tool-0123");
    std::fs::create_dir(&left).unwrap();
    let lock = format!("KEPT='{}'\n{locks}", left.display());
    assert!(Command::new("sh").arg("-c").arg(lock).status().unwrap().success());
    assert!(bring(Some(&with)).is_err() && is_empty());
    assert_eq!(std::fs::metadata(&theirs).unwrap().permissions().mode() & 0o777, 0o555);
    // It ends with all it started where it takes too long, and soon after the yes was taken back.
    let pids = dir.path().join("pids");
    let hangs = format!("#!/bin/sh\nsleep 600 &\necho $$ $! > '{}'\nwait\n", pids.display());
    write_program(&toolchain, &hangs);
    let is_gone = || {
        let all = std::fs::read_to_string(&pids).unwrap();
        std::fs::remove_file(&pids).unwrap();
        all.split_whitespace().all(|pid| soon(|| !is_alive(pid.parse().unwrap())))
    };
    let late = With {
        toolchain: toolchain.clone(),
        env: with.env.clone(),
        may: with.may.clone(),
        limit: Duration::from_millis(400),
    };
    assert_eq!(bring(Some(&late)), Err("Tool 1: the building of it took more than 0 minutes".into()));
    assert!(is_gone());
    std::thread::scope(|s| {
        murdock_core::work::spawn_scoped(s, "takes-back", || {
            assert!(soon(|| pids.exists()));
            may.store(false, Ordering::SeqCst);
        });
        assert_eq!(bring(Some(&with)), Err("Tool 1: the building of it was stopped".into()));
    });
    assert!(is_gone() && all_in(&tools).is_empty());
    may.store(true, Ordering::SeqCst);
    let makes = "mkdir -p \"$(dirname \"$2\")\"\n{ echo \"$1 $THEIRS $HOME\"; cat it; } > \"$2\"\n";
    write_program(&toolchain, &format!("#!/bin/sh\nset -e\n{locks}{makes}"));
    bring(Some(&with)).unwrap();
    let made = b"make yes \nthe source".to_vec();
    let hash = hash_of(&tool.folder(&tools)).unwrap().into_bytes();
    let right = Files::from([("tool-1/bin/tool".into(), made), ("tool-1.built".into(), hash)]);
    assert_eq!(all_in(&tools), right);
    tool.checked(&tools).unwrap();
    std::fs::write(tool.folder(&tools).join("bin/tool"), "another").unwrap();
    assert!(tool.checked(&tools).is_err());
    std::fs::remove_file(tools.join("tool-1.built")).unwrap();
    assert!(tool.checked(&tools).is_err(), "nobody knows what it is");
}
