//! Law: whatever happens to an update, the installed copy is one whole version at every moment,
//! it only goes up by itself, and a version that does not start is gone by its third start.
//!
//! Source:           docs/release.md, "What an installed copy does"
//! Domain:           looks, downloads, swaps, starts, crashes and going back, in any order; the
//!                   host serving the right archive, a cut one, another one, one that holds
//!                   another version, one that does not run, one that writes outside its folder;
//!                   the power going out at every step that changes the disk
//! Reference:        `Model`: the installed version, the one beside it, the trial and the refused
//!                   version, written from the document
//! Production path:  `update::Updater`: `look`, `prepare`, `swap`, `starting`, `proven`, `back`
//! Prove it rejects: `the_law_can_fail` swaps in two renames and catches the moment with no app

use minisign::{KeyAlgorithm, KeyPair};
use murdock_core::update::{FORMAT, File, Manifest, News, Shape, Start, Updater, platform};
use proptest::prelude::*;
use semver::Version;
use sha2::{Digest as _, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead as _, BufReader, Cursor, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A host on this machine: what is at each path, and nothing about who asks.
struct Host {
    base: String,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl Host {
    fn new() -> Host {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let served = files.clone();
        murdock_core::work::spawn("oracle_update_install", move || {
            for stream in listener.incoming().flatten() {
                let served = served.clone();
                murdock_core::work::spawn("oracle_update_install", move || {
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let asked = lines.next().and_then(Result::ok).unwrap_or_default();
                    while lines.next().and_then(Result::ok).is_some_and(|l| !l.is_empty()) {}
                    let path = asked.split(' ').nth(1).unwrap_or_default().to_string();
                    let mut out = stream;
                    let _ = match served.lock().unwrap().get(&path) {
                        Some(body) => write!(
                            out,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .and_then(|()| out.write_all(body)),
                        None => {
                            write!(out, "HTTP/1.1 404 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        }
                    };
                });
            }
        });
        Host { base, files }
    }

    fn put(&self, path: &str, body: Vec<u8>) {
        self.files.lock().unwrap().insert(path.into(), body);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Archive {
    Right,
    /// The connection ends early.
    Cut,
    /// A whole release, but not the one the manifest gives the sum of.
    Other,
    /// Signed and summed, and what is in it is wrong.
    HoldsAnotherVersion,
    DoesNotRun,
    SaysAnotherVersion,
    Escapes,
    HasALink,
    NotOneFolder,
}

fn v(n: u64) -> Version {
    Version::new(0, n, 0)
}

/// A release that can be run: its program is a script that answers as Murdock would.
fn release(shape: Shape, n: u64, kind: Archive) -> Vec<u8> {
    release_by(shape, n, kind, "murdock")
}

fn release_by(shape: Shape, n: u64, kind: Archive, by: &str) -> Vec<u8> {
    let root = match shape {
        Shape::Bundle => "Murdock.app",
        Shape::Folder => "murdock",
    };
    let holds = if kind == Archive::HoldsAnotherVersion { v(n + 1) } else { v(n) };
    let says = if kind == Archive::SaysAnotherVersion { v(n + 1) } else { v(n) };
    let code = if kind == Archive::DoesNotRun { 1 } else { 0 };
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    let mut add = |path: String, mode: u32, body: String| {
        let mut h = tar::Header::new_gnu();
        h.set_size(body.len() as u64);
        h.set_mode(mode); // not started: an entry of the archive
        // Written past `set_path`, which refuses the very paths the law is about.
        let name = &mut h.as_old_mut().name;
        name[..path.len()].copy_from_slice(path.as_bytes());
        h.set_cksum();
        tar.append(&h, Cursor::new(body)).unwrap();
    };
    let rel = |p: PathBuf| p.to_str().unwrap().to_string();
    let program = rel(shape.program(Path::new(root)));
    let note = match shape {
        Shape::Bundle => format!("{root}/Contents/Resources/release.json"),
        Shape::Folder => format!("{root}/release.json"),
    };
    add(program, 0o755, format!("#!/bin/sh\necho murdock {says}+abc1234\n# {by}\nexit {code}\n"));
    add(note, 0o644, format!(r#"{{"version":"{holds}"}}"#));
    match kind {
        Archive::Escapes => add(format!("{root}/../../escaped"), 0o644, "out".into()),
        Archive::NotOneFolder => add("beside/file".into(), 0o644, "x".into()),
        Archive::HasALink => {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Symlink);
            h.set_size(0);
            h.set_link_name("/tmp").unwrap();
            tar.append_data(&mut h, format!("{root}/link"), std::io::empty()).unwrap();
        }
        _ => {}
    }
    tar.into_inner().unwrap().finish().unwrap()
}

thread_local! {
    /// How many more steps the machine stays up for.
    static POWER: Cell<Option<usize>> = const { Cell::new(None) };
    /// Looked at on every step: the installed copy, whatever the step is.
    static WATCHED: RefCell<Option<(PathBuf, Shape)>> = const { RefCell::new(None) };
}

fn watch(step: &'static str) -> anyhow::Result<()> {
    WATCHED.with_borrow(|w| {
        if let Some((unit, shape)) = w {
            assert!(whole(unit, *shape).is_some(), "no whole app at the step `{step}`");
        }
    });
    match POWER.get() {
        Some(0) => anyhow::bail!("the power went out at `{step}`"),
        Some(n) => POWER.set(Some(n - 1)),
        None => {}
    }
    Ok(())
}

/// The version of a copy whose note and program agree, read without the code under test.
fn whole(unit: &Path, shape: Shape) -> Option<Version> {
    let note = match shape {
        Shape::Bundle => "Contents/Resources/release.json",
        Shape::Folder => "release.json",
    };
    let note: serde_json::Value = serde_json::from_slice(&std::fs::read(unit.join(note)).ok()?).ok()?;
    let version: Version = note["version"].as_str()?.parse().ok()?;
    let program = shape.program(unit);
    let text = std::fs::read_to_string(&program).ok()?;
    let runs = std::fs::metadata(&program).ok()?.permissions().mode() & 0o100 != 0;
    (runs && text.contains(&format!("murdock {version}+"))).then_some(version)
}

struct World {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    unit: PathBuf,
    shape: Shape,
    host: Host,
    keys: KeyPair,
}

impl World {
    fn new(shape: Shape) -> World {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        // A name of the person's own: an update lands under it.
        let unit = root.join(if shape == Shape::Bundle { "My Murdock.app" } else { "mine" });
        let gz = release(shape, 1, Archive::Right);
        let first = root.join("first");
        std::fs::create_dir_all(&first).unwrap();
        tar::Archive::new(flate2::read::GzDecoder::new(&gz[..])).unpack(&first).unwrap();
        let made = std::fs::read_dir(&first).unwrap().next().unwrap().unwrap().path();
        std::fs::rename(made, &unit).unwrap();
        std::fs::remove_dir(&first).unwrap();
        let keys = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        World { _tmp: tmp, root, unit, shape, host: Host::new(), keys }
    }

    /// The updater of a process of version `running`.
    fn updater(&self, running: &Version) -> Updater {
        let program = self.shape.program(&self.unit);
        let url = format!("{}/manifest.json", self.host.base);
        Updater::at(&program, self.shape, running.clone(), url, self.keys.pk.to_base64())
            .unwrap()
            .watched(watch)
    }

    fn publish(&self, n: u64, kind: Archive) {
        let right = release(self.shape, n, kind);
        let mut served = right.clone();
        match kind {
            Archive::Cut => served.truncate(served.len() / 2),
            // A copy that would run, and that nobody signed for.
            Archive::Other => served = release_by(self.shape, n, Archive::Right, "someone else"),
            _ => {}
        }
        let sha256 = Sha256::digest(&right).iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("/{n}.tar.gz");
        let file = File { url: format!("{}{name}", self.host.base), size: right.len() as u64, sha256 };
        let m = Manifest {
            format: FORMAT,
            version: v(n),
            commit: "abc1234".into(),
            date: "2026-12-13".into(),
            news: (0..=n)
                .rev()
                .map(|n| News { version: v(n), notes: vec![format!("version {n}")] })
                .collect(),
            files: BTreeMap::from([(platform(), file)]),
        };
        let bytes = serde_json::to_vec(&m).unwrap();
        let sig =
            minisign::sign(Some(&self.keys.pk), &self.keys.sk, Cursor::new(&bytes), None, None).unwrap();
        self.host.put(&name, served);
        self.host.put("/manifest.json.minisig", sig.to_string().into_bytes());
        self.host.put("/manifest.json", bytes);
    }
}

#[derive(Debug, Clone)]
enum Do {
    Publish(u64, Archive),
    /// Look, and prepare what is offered: by itself, or asked by hand.
    Get(bool),
    Swap,
    Back,
    /// A window opens, and shows its list or ends before it.
    Open(bool),
}

fn doing() -> impl Strategy<Value = (Do, Option<usize>)> {
    let kind = prop_oneof![
        8 => Just(Archive::Right),
        1 => Just(Archive::Cut),
        1 => Just(Archive::Other),
        1 => Just(Archive::HoldsAnotherVersion),
        1 => Just(Archive::DoesNotRun),
        1 => Just(Archive::SaysAnotherVersion),
        1 => Just(Archive::Escapes),
        1 => Just(Archive::HasALink),
        1 => Just(Archive::NotOneFolder),
    ];
    let what = prop_oneof![
        3 => (1u64..7, kind).prop_map(|(n, k)| Do::Publish(n, k)),
        5 => prop::bool::weighted(0.2).prop_map(Do::Get),
        4 => Just(Do::Swap),
        1 => Just(Do::Back),
        7 => prop::bool::weighted(0.3).prop_map(Do::Open),
    ];
    (what, prop::option::weighted(0.15, 0usize..7))
}

#[derive(Debug, Clone, Default)]
struct Model {
    installed: u64,
    other: Option<u64>,
    refused: Option<u64>,
    /// The version on trial, where it came from and how many of its starts ended early.
    trial: Option<(u64, u64, usize)>,
    published: Option<(u64, Archive)>,
}

impl Model {
    /// What each step should come to with the power on. `None`: refused, nothing changes.
    fn after(&self, what: &Do) -> Option<Model> {
        let mut m = self.clone();
        match what {
            Do::Publish(n, k) => m.published = Some((*n, *k)),
            Do::Get(by_hand) => {
                let (n, kind) = self.published.filter(|(n, _)| *n > self.installed)?;
                if !by_hand && self.refused == Some(n) {
                    return None;
                }
                if self.other != Some(n) && kind != Archive::Right {
                    // What was refused is not any more: the person asked for it. One that came
                    // whole and does not run is, from now on.
                    m.refused = match kind {
                        Archive::DoesNotRun | Archive::SaysAnotherVersion => Some(n),
                        _ => m.refused.filter(|r| *r != n),
                    };
                    return Some(m);
                }
                m.refused = m.refused.filter(|r| *r != n);
                m.other = Some(n);
            }
            Do::Swap => {
                let n = self.other.filter(|n| *n > self.installed && self.refused != Some(*n))?;
                m.trial = Some((n, self.installed, 0));
                m.other = Some(self.installed);
                m.installed = n;
            }
            Do::Back => {
                let n = self.other.filter(|n| *n < self.installed)?;
                m.refused = Some(self.installed);
                m.other = Some(self.installed);
                m.installed = n;
                m.trial = None;
            }
            Do::Open(works) => {
                let Some((to, from, failed)) = self.trial else { return Some(m) };
                if failed >= 2 && self.other == Some(from) {
                    m.installed = from;
                    m.other = Some(to);
                    m.refused = Some(to);
                    m.trial = None;
                } else {
                    m.trial = if *works { None } else { Some((to, from, failed + 1)) };
                }
            }
        }
        Some(m)
    }
}

/// Runs one step, as the app does it, and says whether it did anything.
fn run(world: &World, what: &Do, pid: u32) -> anyhow::Result<()> {
    let installed = whole(&world.unit, world.shape).unwrap();
    let updater = world.updater(&installed);
    match what {
        Do::Publish(n, kind) => world.publish(*n, *kind),
        Do::Get(by_hand) => {
            if let Some(offer) = updater.look(*by_hand)? {
                assert!(offer.version > installed, "offered {} over {installed}", offer.version);
                // Told of every version it goes past, newest first, and of none it has.
                let told: Vec<u64> = offer.news.iter().map(|n| n.version.minor).collect();
                let passed: Vec<u64> = (installed.minor + 1..=offer.version.minor).rev().collect();
                assert_eq!(told, passed, "the news from {installed} to {}", offer.version);
                updater.prepare(&offer, |_, _| {})?;
            }
        }
        Do::Swap => drop(updater.swap()?),
        Do::Back => drop(updater.back()?),
        Do::Open(works) => {
            if updater.starting(pid, |_| false)? == Start::Fine && *works {
                updater.proven();
            }
        }
    }
    Ok(())
}

fn follows(shape: Shape, steps: &[(Do, Option<usize>)]) -> Result<(), TestCaseError> {
    let world = World::new(shape);
    WATCHED.set(Some((world.unit.clone(), shape)));
    let mut model = Model { installed: 1, ..Model::default() };
    for (i, (what, power)) in steps.iter().enumerate() {
        POWER.set(*power);
        let cut =
            run(&world, what, i as u32 + 1).is_err_and(|e| format!("{e:#}").contains("the power went out"));
        POWER.set(None);
        let now = whole(&world.unit, shape);
        prop_assert!(now.is_some(), "no whole app after {what:?} (power {power:?})");
        let now = now.unwrap();
        prop_assert!(
            !world.root.join("escaped").exists() && !world.root.parent().unwrap().join("escaped").exists()
        );
        let next = model.after(what).unwrap_or_else(|| model.clone());
        if cut {
            // Either side of the step, and nothing else. Which of the two it is comes off the
            // disk, as it does for the app.
            let either = now == v(model.installed) || now == v(next.installed);
            prop_assert!(either, "{now} after {what:?} cut short");
            model = settle(&world, Model { published: next.published, ..model });
            continue;
        }
        prop_assert_eq!(&now, &v(next.installed), "after {:?} from {:?}", what, model);
        model = next;
        let updater = world.updater(&now);
        let ready = model.other.filter(|n| *n > model.installed && model.refused != Some(*n)).map(v);
        prop_assert_eq!(updater.ready(), ready, "ready, {:?}", model);
        let previous = model.other.filter(|n| *n < model.installed).map(v);
        prop_assert_eq!(updater.previous(), previous, "previous, {:?}", model);
    }
    WATCHED.set(None);
    Ok(())
}

fn dir(world: &World) -> PathBuf {
    world.unit.with_file_name(".murdock-update")
}

fn read_refused(world: &World) -> Option<u64> {
    let text = std::fs::read(dir(world).join("refused.json")).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&text).ok()?;
    json["version"].as_str()?.parse::<Version>().ok().map(|v| v.minor)
}

/// After a cut the side files are what they are; the laws go on from them, as the app does. What
/// they may *not* do is change which version is installed, which was judged before this.
fn settle(world: &World, mut model: Model) -> Model {
    let slot = dir(world).join("other/copy");
    model.installed = whole(&world.unit, world.shape).unwrap().minor;
    model.other = whole(&slot, world.shape).map(|v| v.minor);
    model.refused = read_refused(world);
    let trial: Option<serde_json::Value> =
        std::fs::read(dir(world).join("trial.json")).ok().and_then(|t| serde_json::from_slice(&t).ok());
    model.trial = trial.and_then(|t| {
        let of = |k: &str| t[k].as_str()?.parse::<Version>().ok().map(|v| v.minor);
        Some((of("to")?, of("from")?, t["starts"].as_array()?.len()))
    });
    // A trial of a version that is not installed is dropped by the next start.
    model.trial = model.trial.filter(|(to, ..)| *to == model.installed);
    model
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    #[test]
    fn the_installed_copy_is_always_one_whole_version(
        bundle in any::<bool>(),
        steps in prop::collection::vec(doing(), 1..24),
    ) {
        follows(if bundle { Shape::Bundle } else { Shape::Folder }, &steps)?;
    }
}

/// Every step of a whole update with the power going out at it, then everything tried again.
#[test]
fn an_update_cut_short_anywhere_is_finished_by_the_next() {
    for shape in [Shape::Bundle, Shape::Folder] {
        for cut in 0..40 {
            let world = World::new(shape);
            WATCHED.set(Some((world.unit.clone(), shape)));
            world.publish(2, Archive::Right);
            POWER.set(Some(cut));
            let went = run(&world, &Do::Get(false), 1).and_then(|()| run(&world, &Do::Swap, 2));
            POWER.set(None);
            let now = whole(&world.unit, shape).unwrap();
            assert!(now == v(1) || now == v(2));
            if now == v(1) {
                run(&world, &Do::Get(false), 3).unwrap();
                run(&world, &Do::Swap, 4).unwrap();
            }
            assert_eq!(whole(&world.unit, shape), Some(v(2)), "cut at {cut}");
            run(&world, &Do::Open(true), 5).unwrap();
            assert!(!dir(&world).join("trial.json").exists());
            assert!(!dir(&world).join("work").exists(), "cut at {cut} left its work behind");
            if went.is_ok() {
                break;
            }
            assert!(cut < 39, "the cuts never reached the end");
        }
    }
}

#[test]
fn a_version_that_does_not_start_is_put_back_and_said_once() {
    let world = World::new(Shape::here());
    WATCHED.set(None);
    world.publish(2, Archive::Right);
    run(&world, &Do::Get(false), 1).unwrap();
    run(&world, &Do::Swap, 1).unwrap();
    let new = world.updater(&v(2));
    assert_eq!(new.starting(10, |_| false).unwrap(), Start::Fine);
    // A second window while the first is still opening is no failure.
    assert_eq!(new.starting(11, |_| true).unwrap(), Start::Fine);
    assert_eq!(new.starting(12, |_| true).unwrap(), Start::Fine);
    let back = new.starting(13, |_| false).unwrap();
    assert!(matches!(back, Start::PutBack { ref unit, .. } if *unit == world.unit), "{back:?}");
    let old = world.updater(&v(1));
    assert_eq!(old.starting(14, |_| false).unwrap(), Start::Fine);
    assert_eq!(old.put_back(), Some(v(2)));
    assert_eq!(old.put_back(), None, "said once");
    assert_eq!(old.look(false).unwrap(), None, "not offered again by itself");
    assert!(old.look(true).unwrap().is_some(), "but to somebody asking");
    world.publish(3, Archive::Right);
    assert_eq!(old.look(false).unwrap().map(|o| o.version), Some(v(3)));
}

/// The reference can fail: replaced in two renames, there is a moment with no app.
#[test]
fn the_law_can_fail() {
    let world = World::new(Shape::here());
    assert!(whole(&world.unit, world.shape).is_some());
    std::fs::rename(&world.unit, world.root.join("old")).unwrap();
    assert!(whole(&world.unit, world.shape).is_none());
}
