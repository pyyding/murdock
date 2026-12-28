//! Law:              The list of languages that is read is whole, was signed by the key this app has, and has a number
//!                   that never falls. Whatever else is served or found on disk (nothing, half, other bytes, another
//!                   key's or an older list, one for a later app) changes nothing, and the next right one is read. The
//!                   languages the app knows by itself are there with any list and with none, and win over one of the
//!                   same name. Only two addresses are asked, and neither says who asks or for what.
//! Source:           decided 2026-12-24 and 25 (`docs/packs.md`, "The list that is fetched").
//! Domain:           up to eight steps: the site asked at any number with any one thing wrong, one of the two kept files
//!                   lost or changed, the app started anew, or a list another program fetched. Held apart: when it is
//!                   asked (`intel_listed`), and the parsers, which are checked against the list like any other
//!                   (`oracle_intel_ready`).
//! Reference:        `Model`: the number that is read, the number the small file names, and whether its list is whole.
//! Production path:  `intel::listed::renew`, `reload` and `entries`, which `ready::catch_up` and the packs' reader call.
//! Prove it rejects: `a_list_that_goes_back_is_caught`.

mod oracle;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::bail;
use ed25519_dalek::{Signer as _, SigningKey};
use murdock_core::brand;
use murdock_core::intel::{listed, pack, pack_source as source};
use proptest::prelude::*;
use sha2::{Digest as _, Sha256};

const REPO: &str = "somebody/languages";
/// Two the app knows by itself, fetched and carried, which every list here has as well.
const OWN: [&str; 2] = ["go", "rust"];

/// What is wrong with what is served.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Wrong {
    Nothing,
    Offline,
    NoLatest,
    HalfLatest,
    OtherKey,
    /// The number was raised under the signature of the one before.
    OtherNumber,
    /// The right key, for a thing that is not a list of languages.
    OtherUse,
    NoList,
    OtherList,
    HalfList,
    LaterFormat,
    TwoAlike,
    /// A parser out of a release after this list.
    LaterParser,
    NameOutOfItsFolder,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Ask(u64, Wrong),
    LatestLost,
    LatestChanged,
    ListLost,
    ListChanged,
    /// Another program fetched the right list of this number, and this one has yet to look.
    Elsewhere(u64),
    /// The app starts anew, with nothing in memory.
    Restart,
}

#[derive(Debug, Default, Clone, Copy)]
struct Model {
    read: u64,
    /// What the small file on disk names, and whether its list beside it is whole.
    kept: Option<(u64, bool)>,
}

impl Model {
    fn reload(&mut self) {
        self.read = match self.kept {
            Some((number, _)) if number == self.read => number,
            Some((number, true)) => number,
            _ => 0,
        };
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::LatestLost | Step::LatestChanged => self.kept = None,
            Step::ListLost | Step::ListChanged => self.kept = self.kept.map(|(number, _)| (number, false)),
            Step::Restart => self.read = 0,
            Step::Elsewhere(number) => {
                if self.kept.is_none_or(|(kept, _)| kept <= number) {
                    self.kept = Some((number, true));
                }
                return;
            }
            Step::Ask(number, wrong) => {
                self.reload();
                let is_older = self.kept.is_some_and(|(kept, _)| number < kept);
                if wrong == Wrong::Nothing && !is_older && number != self.read {
                    self.kept = Some((number, true));
                }
            }
        }
        self.reload();
    }
}

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// List `number`: the language it alone has, one every list has, and two of the app's own.
fn list(number: u64, wrong: Wrong) -> Vec<u8> {
    let row = |name: &str| {
        let release = if wrong == Wrong::LaterParser { number + 1 } else { number };
        let manifest = format!(
            "format = 1\nname = \"{name}\"\nversion = \"{number}\"\ngrammar = \"x\"\nparser_sha256 = \"00\"\n\
             extensions = [\"{name}\"]\n"
        );
        serde_json::json!({ "title": name, "release": release, "pack": { "pack.toml": manifest, "highlights.scm": "" } })
    };
    let mut rows = vec![row(&format!("only-{number}")), row("shared"), row(OWN[0]), row(OWN[1])];
    match wrong {
        Wrong::TwoAlike => rows.push(row("shared")),
        Wrong::NameOutOfItsFolder => rows.push(row("../shared")),
        _ => {}
    }
    let format = if wrong == Wrong::LaterFormat { 2 } else { 1 };
    serde_json::to_vec(&serde_json::json!({ "format": format, "languages": rows })).unwrap()
}

fn latest(number: u64, list: &[u8], wrong: Wrong) -> Vec<u8> {
    let sha = hex(&Sha256::digest(list));
    let what = if wrong == Wrong::OtherUse { "frameworks" } else { "languages" };
    let by = key(if wrong == Wrong::OtherKey { 2 } else { 1 });
    let signature = hex(&by.sign(format!("{} {what}\n{number}\n{sha}\n", brand::ID).as_bytes()).to_bytes());
    let number = if wrong == Wrong::OtherNumber { number + 1 } else { number };
    format!("number = {number}\nsha256 = \"{sha}\"\nsignature = \"{signature}\"\n").into_bytes()
}

fn half(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.truncate(bytes.len() / 2);
    bytes
}

/// The folder the lists are kept in, of a home made up for this process.
fn kept_in() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let home = Box::leak(Box::new(tempfile::tempdir().unwrap())).path();
        // SAFETY: under the lock of `judge`, before this process has read either.
        unsafe {
            std::env::set_var("HOME", home);
            std::env::set_var(listed::SITE_ENV, format!("{REPO} {}", hex(key(1).verifying_key().as_bytes())));
        }
        pack::installed_dir().unwrap()
    })
}

/// Every step, and after each whether what is read is what the model reads. `then` is done to the folder after each.
fn judge(steps: &[Step], then: impl Fn(&Path)) -> Result<(), String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = kept_in();
    let _ = std::fs::remove_dir_all(dir);
    listed::reload();
    let site = listed::site().unwrap();
    let mut model = Model::default();
    stands(&model, "at first")?;
    for step in steps {
        let file = |name: String| dir.join(name);
        let the_list = || file(format!("list-{}.json", model.kept.map_or(0, |k| k.0)));
        // Still well formed, so that only what was signed tells it from the right one.
        let change = |path: PathBuf, from: &str, to: &str| {
            if let Ok(text) = std::fs::read_to_string(&path) {
                std::fs::write(path, text.replace(from, to)).unwrap();
            }
        };
        let mut said = String::new();
        match *step {
            Step::LatestLost => _ = std::fs::remove_file(file("list-latest.toml".into())),
            Step::LatestChanged => change(file("list-latest.toml".into()), "number = ", "number = 1"),
            Step::ListLost => _ = std::fs::remove_file(the_list()),
            Step::ListChanged => change(the_list(), "shared", "changed"),
            Step::Elsewhere(number) => {
                let had = model.kept.map(|k| k.0);
                model.step(*step);
                if had.is_none_or(|had| had <= number) {
                    let list = list(number, Wrong::Nothing);
                    std::fs::create_dir_all(dir).unwrap();
                    std::fs::write(file("list-latest.toml".into()), latest(number, &list, Wrong::Nothing))
                        .unwrap();
                    std::fs::write(file(format!("list-{number}.json")), list).unwrap();
                }
                continue;
            }
            Step::Restart => {
                // What is in memory goes with the small file.
                let (here, away) = (file("list-latest.toml".into()), file("away".into()));
                let _ = std::fs::rename(&here, &away);
                listed::reload();
                let _ = std::fs::rename(&away, &here);
            }
            Step::Ask(number, wrong) => {
                let asked = RefCell::new(Vec::new());
                let the_latest =
                    format!("https://raw.githubusercontent.com/{REPO}/main/packs/lists/latest.toml");
                let of =
                    |n: u64| format!("https://github.com/{REPO}/releases/download/packs-{n}/languages.json");
                let get = |url: &str| {
                    asked.borrow_mut().push(url.to_string());
                    let list = list(number, wrong);
                    Ok(match wrong {
                        Wrong::Offline => bail!("no route to host"),
                        Wrong::NoLatest => None,
                        Wrong::HalfLatest if url == the_latest => Some(half(latest(number, &list, wrong))),
                        _ if url == the_latest => Some(latest(number, &list, wrong)),
                        Wrong::NoList => None,
                        Wrong::OtherList => Some(self::list(number + 1, wrong)),
                        Wrong::HalfList => Some(half(list)),
                        _ => Some(list),
                    })
                };
                let before = (model.kept, model.read);
                // What is on disk is read before the site is asked.
                let mut looked = model;
                looked.reload();
                let done = listed::renew(site, dir, &get);
                let asked = asked.into_inner();
                if asked.first() != Some(&the_latest)
                    || asked.len() > 2
                    || asked.get(1).is_some_and(|u| *u != of(number))
                {
                    return Err(format!("{step:?} asked for {asked:?}"));
                }
                said = format!(", which said {done:?}");
                model.step(*step);
                let is_older = before.0.is_some_and(|(kept, _)| number < kept);
                let is_fine = match done {
                    Ok(came) => {
                        wrong_is_unseen(wrong, number, looked.read)
                            && !is_older
                            && came == (model.read != before.1)
                    }
                    Err(_) => wrong != Wrong::Nothing || is_older,
                };
                if !is_fine {
                    return Err(format!("{step:?} said {:?} over {before:?}", said));
                }
            }
        }
        if !matches!(step, Step::Ask(..)) {
            model.step(*step);
            listed::reload();
        }
        stands(&model, &format!("after {step:?}{said}"))?;
        then(dir);
    }
    Ok(())
}

/// Whether the list itself is never asked for, being the one that is read: then what is wrong with it does not show.
fn wrong_is_unseen(wrong: Wrong, number: u64, read: u64) -> bool {
    use Wrong::*;
    let is_in_the_list = matches!(
        wrong,
        NoList | OtherList | HalfList | LaterFormat | TwoAlike | LaterParser | NameOutOfItsFolder
    );
    wrong == Nothing || number == read && is_in_the_list
}

fn stands(model: &Model, when: &str) -> Result<(), String> {
    let names: Vec<&str> = listed::entries().map(|e| e.name.as_str()).collect();
    let only = format!("only-{}", model.read);
    let right = if model.read == 0 { vec![] } else { vec![only.as_str(), "shared"] };
    if (listed::number(), &names) != (model.read, &right) {
        return Err(format!("{when}: list {} is read with {names:?}, not {}", listed::number(), model.read));
    }
    if let Some(shared) = source::known("shared").filter(|e| e.version() != model.read.to_string()) {
        return Err(format!("{when}: a pack of list {}", shared.version()));
    }
    let own = source::catalog().iter().all(|e| source::known(&e.name).is_some_and(|k| k.listed.is_none()));
    if !own || source::known(OWN[0]).is_none() || source::known(OWN[1]).is_some() {
        return Err(format!("{when}: a language of the app's own is not its own"));
    }
    Ok(())
}

fn step() -> impl Strategy<Value = Step> {
    use Wrong::*;
    let wrong = prop::sample::select(vec![
        Offline,
        NoLatest,
        HalfLatest,
        OtherKey,
        OtherNumber,
        OtherUse,
        NoList,
        OtherList,
        HalfList,
        LaterFormat,
        TwoAlike,
        LaterParser,
        NameOutOfItsFolder,
    ]);
    let harm = vec![
        Step::LatestLost,
        Step::LatestChanged,
        Step::ListLost,
        Step::ListChanged,
        Step::Restart,
        Step::Restart,
    ];
    prop_oneof![
        5 => (1u64..=3).prop_map(|n| Step::Ask(n, Nothing)),
        4 => (1u64..=3, wrong).prop_map(|(n, wrong)| Step::Ask(n, wrong)),
        5 => prop::sample::select(harm),
        2 => (1u64..=3).prop_map(Step::Elsewhere),
    ]
}

/// Every step writes files that are flushed.
fn cases() -> ProptestConfig {
    let config = oracle::config();
    ProptestConfig { cases: config.cases / 4, ..config }
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn only_a_signed_whole_and_newer_list_is_read(steps in prop::collection::vec(step(), 1..9)) {
        let judged = judge(&steps, |_| {});
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
    }
}

#[test]
fn a_list_that_goes_back_is_caught() {
    let older = |dir: &Path| {
        let list = list(1, Wrong::Nothing);
        std::fs::write(dir.join("list-latest.toml"), latest(1, &list, Wrong::Nothing)).unwrap();
        std::fs::write(dir.join("list-1.json"), list).unwrap();
        listed::reload();
    };
    let said = judge(&[Step::Ask(3, Wrong::Nothing), Step::Ask(3, Wrong::Offline)], older).unwrap_err();
    assert!(said.contains("list 1 is read") && said.ends_with("not 3"), "{said}");
}
