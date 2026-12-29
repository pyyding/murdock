//! Law:              A language of the app reads its files without a request to anybody. Whoever takes it away has plain
//!                   files until they add it again, through every start. A version or a pack that a person added goes
//!                   before the app's own, and the app's own is back where that one is gone and the language is not. A
//!                   parser that comes out of the app is the one its pack names, byte for byte: one that is damaged is
//!                   said and gives none.
//! Source:           decided 2026-12-26: they travel in the app; `docs/packs.md`, "In the app".
//! Domain:           one language of the app, two other versions of it and a pack of another name that claims its files,
//!                   added, picked, removed and brought back in any order; a parser cut, changed or under another hash.
//!                   Held apart: that each language loads (`pack::tests`), and whether its colours are right, which
//!                   `scripts/packs-lists.py` tries on a sample of each.
//! Reference:        `Model`: which versions are added, which one is picked, and whether the language was taken away.
//!                   Written from the law.
//! Production path:  `intel::pack::{install, remove, set_use, bring_back, unpacked}` and `Lang::of_path`, which
//!                   the window's Settings, `packs` and every page of a change call.
//! Prove it rejects: `a_language_that_stays_when_it_was_removed_is_caught`.

mod oracle;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use murdock_core::intel::pack::{self, Origin, Pack};
use murdock_core::intel::ready::{self, Net, Pace, Shelf, State, Wanted};
use murdock_core::intel::{Lang, lang, pack_source as source};
use proptest::prelude::*;

/// A language of the lists, which no other pack claims a file of.
const NAME: &str = "gleam";
const FILE: &str = "src/app.gleam";
/// What a person can add: two versions of it, a pack of their own that claims its files too, and the version that the
/// app has.
const ADDED: [(&str, &str); 4] = [(NAME, "8.0.0"), (NAME, "9.0.0"), ("mine", "1.0.0"), (NAME, "1")];
const MINE: usize = 2;
const THE_APPS: usize = 3;

#[derive(Debug, Clone, Copy)]
enum Step {
    Add(usize),
    /// The version added last with that place is read.
    Use(usize),
    RemoveVersion(usize),
    RemoveTheApps,
    RemoveLanguage,
    BringBack,
}

/// Of the language: the places in `ADDED` that are here, and the one that is picked, `None` for the app's own.
#[derive(Debug, Clone, Default, PartialEq)]
struct Model {
    here: Vec<usize>,
    picked: Option<usize>,
    mine: bool,
    is_away: bool,
}

impl Model {
    fn step(&mut self, step: Step) {
        match step {
            Step::Add(MINE) => self.mine = true,
            Step::Add(at) => {
                self.here.retain(|a| *a != at);
                self.here.push(at);
                (self.picked, self.is_away) = (Some(at), false);
            }
            Step::Use(at) if self.here.contains(&at) => self.picked = Some(at),
            Step::Use(_) => {}
            Step::RemoveVersion(MINE) => self.mine = false,
            // The app's own has that name too.
            Step::RemoveVersion(THE_APPS) if self.here.is_empty() => self.is_away = true,
            Step::RemoveVersion(at) => {
                self.here.retain(|a| *a != at);
                if self.picked == Some(at) {
                    self.picked = self.here.last().copied();
                }
            }
            // Under one name, the person's copy goes first.
            Step::RemoveTheApps if self.here.contains(&THE_APPS) => self.step(Step::RemoveVersion(THE_APPS)),
            Step::RemoveTheApps => self.is_away |= self.here.is_empty(),
            Step::RemoveLanguage => *self = Model { mine: self.mine, is_away: true, ..Model::default() },
            Step::BringBack => {
                (self.picked, self.is_away) = (self.here.contains(&THE_APPS).then_some(THE_APPS), false)
            }
        }
    }

    fn read_by(&self, own: &str) -> Option<(&'static str, String)> {
        let added = |at: usize| (ADDED[at].0, ADDED[at].1.to_string());
        match (self.picked, self.mine, self.is_away) {
            // Of two that the person added, the first by name.
            (Some(at), ..) => Some(added(at)),
            (_, true, _) => Some(added(MINE)),
            (.., true) => None,
            _ => Some((NAME, own.to_string())),
        }
    }
}

/// A home of this process alone, and what a person adds: the smallest parser there is, under other names.
fn home() -> &'static (PathBuf, Vec<Pack>) {
    static HOME: OnceLock<(PathBuf, Vec<Pack>)> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = Box::leak(Box::new(tempfile::tempdir().unwrap())).path();
        // SAFETY: under the lock of `judge`, before this process has read it.
        unsafe { std::env::set_var("HOME", home) };
        let json = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/json");
        let packs = ADDED.map(|(name, version)| {
            let dir = home.join(format!("{name}-{version}"));
            std::fs::create_dir_all(&dir).unwrap();
            for file in ["parser.wasm", "highlights.scm"] {
                std::fs::copy(json.join(file), dir.join(file)).unwrap();
            }
            let mut text = String::new();
            for line in std::fs::read_to_string(json.join("pack.toml")).unwrap().lines() {
                text += &match line.split(' ').next().unwrap() {
                    "name" => format!("name = \"{name}\"\n"),
                    "version" => format!("version = \"{version}\"\n"),
                    "extensions" => "extensions = [\"gleam\"]\n".to_string(),
                    _ => format!("{line}\n"),
                };
            }
            std::fs::write(dir.join("pack.toml"), text).unwrap();
            pack::read_dir(&dir, Origin::Installed(dir.clone())).unwrap()
        });
        (pack::installed_dir().unwrap(), Vec::from(packs))
    })
}

struct Nobody;

impl Net for Nobody {
    fn get(&self, url: &str) -> anyhow::Result<Option<Vec<u8>>> {
        panic!("{url} was asked for")
    }

    fn reaches(&self) -> bool {
        panic!("somebody was asked for")
    }

    fn files(&self, address: &str, _: &Path) -> anyhow::Result<Vec<String>> {
        panic!("{address} was asked for")
    }
}

fn judge(steps: &[Step], mut model: Model, also: impl Fn(&mut Model)) -> Result<(), String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (dir, added) = home();
    let _ = std::fs::remove_dir_all(dir);
    lang::reload();
    let own = Lang::named(NAME).unwrap().pack().manifest.version.clone();
    for step in steps {
        let before = model.clone();
        model.step(*step);
        also(&mut model);
        let key = |at: usize| format!("{}@{}", ADDED[at].0, ADDED[at].1);
        let done = match *step {
            Step::Add(at) => pack::install(&added[at], dir),
            Step::Use(at) if before.here.contains(&at) => pack::set_use(NAME, Some(ADDED[at].1), dir),
            Step::Use(_) => Ok(()),
            Step::RemoveVersion(at) => pack::remove(&key(at), dir).map(drop),
            Step::RemoveTheApps => pack::remove(&format!("{NAME}@{own}"), dir).map(drop),
            Step::RemoveLanguage => pack::remove(NAME, dir).map(drop),
            Step::BringBack => {
                let ask = source::Ask { what: NAME.into(), ..source::Ask::default() };
                source::from_app(&ask, dir).map(|version| assert_eq!(version.as_ref(), Some(&own)))
            }
        };
        let there = match *step {
            Step::RemoveVersion(MINE) => before.mine,
            // The app's own has that name too.
            Step::RemoveVersion(THE_APPS) if before.here.is_empty() => !before.is_away,
            Step::RemoveVersion(at) => before.here.contains(&at),
            Step::RemoveTheApps => {
                before.here.contains(&THE_APPS) || !before.is_away && before.here.is_empty()
            }
            Step::RemoveLanguage => !before.is_away,
            _ => true,
        };
        if done.is_ok() != there {
            return Err(format!("{step:?} over {before:?} said {done:?}"));
        }
        lang::reload();
        let by = Lang::of_path(FILE).map(|l| (l.name(), l.pack().manifest.version.clone()));
        if by != model.read_by(&own) {
            return Err(format!(
                "after {step:?} over {before:?}, {FILE} is read by {by:?}, not as {model:?}"
            ));
        }
        let wanted = Wanted { auto: true, also: [(NAME.to_string(), 1)].into(), ..Wanted::default() };
        let shelf = Shelf::here().unwrap().with_tools(Vec::new());
        ready::catch_up(&wanted, &shelf, &Nobody, Pace::Now, &|_| {});
        let state = ready::read(&wanted, &shelf).of(NAME).unwrap().state.clone();
        if matches!(state, State::KeptOut { .. }) != model.is_away || (state == State::Here) == model.is_away
        {
            return Err(format!("after {step:?} over {before:?} it stands as {state:?}, not as {model:?}"));
        }
    }
    Ok(())
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0..ADDED.len()).prop_map(Step::Add),
        2 => prop::sample::select(vec![0, 1, THE_APPS]).prop_map(Step::Use),
        3 => (0..ADDED.len()).prop_map(Step::RemoveVersion),
        1 => Just(Step::RemoveTheApps),
        2 => Just(Step::RemoveLanguage),
        2 => Just(Step::BringBack),
    ]
}

/// The parser of the smallest language there is, as the app carries it.
fn packed() -> &'static (Vec<u8>, Vec<u8>, String) {
    static PACKED: OnceLock<(Vec<u8>, Vec<u8>, String)> = OnceLock::new();
    PACKED.get_or_init(|| {
        let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
        let wasm = std::fs::read(packs.join("json/parser.wasm")).unwrap();
        let packed = std::fs::read(packs.join("inside/json/parser.wasm.zst")).unwrap();
        let of = pack::read_dir(&packs.join("json"), Origin::Bundled).unwrap();
        (packed, wasm, of.manifest.parser_sha256)
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 8, ..oracle::config() })]

    #[test]
    fn a_language_of_the_app_is_read_as_the_person_left_it(steps in prop::collection::vec(step(), 1..8)) {
        prop_assert_eq!(judge(&steps, Model::default(), |_| {}), Ok(()));
    }
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_damaged_parser_gives_none(
        changed in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let (packed, wasm, sha256) = packed();
        let mut bytes = packed.clone();
        for (at, to) in &changed {
            *at.get_mut(&mut bytes) = *to;
        }
        if let Some(cut) = cut {
            bytes.truncate(cut.index(packed.len()));
        }
        match pack::unpacked(&bytes, sha256) {
            Ok(out) => prop_assert_eq!(&out, wasm),
            Err(e) => {
                prop_assert_ne!(&bytes, packed, "{:#}", e);
                let said = format!("{e:#}");
                prop_assert!(!said.is_empty());
            }
        }
        prop_assert!(pack::unpacked(packed, &"0".repeat(64)).is_err(), "it is not the one that is named");
    }
}

#[test]
fn a_language_that_stays_when_it_was_removed_is_caught() {
    let steps = [Step::RemoveLanguage];
    assert_eq!(judge(&steps, Model::default(), |_| {}), Ok(()));
    let said = judge(&steps, Model::default(), |model| model.is_away = false);
    assert!(said.unwrap_err().contains("is read by None"));
}

/// One that is added again is the last added, and is read once a later one is gone.
#[test]
fn a_version_added_again_comes_before_the_ones_since() {
    let steps = [Step::Add(1), Step::Add(3), Step::Add(1), Step::Add(0), Step::RemoveVersion(0)];
    assert_eq!(judge(&steps, Model::default(), |_| {}), Ok(()));
}
