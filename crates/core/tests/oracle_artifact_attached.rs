//! Laws of an artifact's page kept among a pull request's attachments, on a host that gives an
//! attachment no address (`artifact_files::attached`, `forge::artifacts`).
//!
//! a. Whatever is added, replaced and removed, in any order: once a step on an artifact has answered, the
//!    files this account has attached for it are the page its comment names, or none. What an earlier
//!    step that failed left there is gone too.
//! b. A step that fails before the last request, or is made as the wrong account, changes nothing on
//!    the pull request. One whose comment is refused takes its new file off again. One whose comment
//!    landed with its answer lost has answered.
//! c. A comment never names a page that is not attached, except one whose removal failed half way,
//!    and removing it again finishes.
//! d. The attachments of others, and those the host names no uploader of, stay as they are, the same name
//!    and bytes too, and so does the description. None of them fails a step, but one with no uploader
//!    under the very name of a file that is to go: then it is not known which to take off.
//! e. Nothing sent to the host or said in an error holds what else the adapter answered (a link with
//!    a token), and no comment line links an attachment or holds the page's text while it has a page.
//! f. A page is read as its author attached it, whoever else put other bytes under its name.
//!
//! Source: decided 2026-12-18: an attachment opens in a panel on the pull request's own address,
//! so nothing links it; and no chart text or link goes in a description.
//! Domain: two names, three pages, one account, a teammate and an uploader the host does not name; the adapter
//! refusing, failing, losing its answer, not listing or signed in as someone else; the host refusing a
//! comment write, or losing its answer with the write made and not.
//! Held apart: the adapter's own requests (the extension's tests), two sessions at once.
//! Reference: `Adapter`, a list of attachments, and the comments as the host has them.
//! Production path: `artifacts::publish`, `artifacts::remove`, `artifacts::page_file`.
//! Prove it rejects: `an_attachment_left_behind_is_seen`.

#![cfg(unix)]

mod oracle;

use murdock_core::forge::fake::opens;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use murdock_core::artifact_files::attached;
use murdock_core::config::RepoRef;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{CreatePr, Forge, ProviderKind, artifacts};
use proptest::prelude::*;
use serde_json::{Value, json};

const TOKEN: &str = "SECRET-TOKEN";
const NAMES: [&str; 2] = ["Chart", "Perf report"];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct File {
    pr: u64,
    name: String,
    by: By,
    data: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum By {
    Me,
    Somebody,
    /// The host does not say.
    Unsaid,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Trouble {
    None,
    /// The adapter refuses the file itself.
    RefusesFile,
    /// It fails before it attaches or detaches.
    Fails,
    /// It attaches, and fails before it detaches.
    KeepsOld,
    /// It attaches or detaches, and says it does not know.
    Loses,
    /// It does not list what is attached.
    NoList,
    /// The browser is signed in as somebody else.
    SomebodyElse,
    /// The host refuses the comment write.
    CommentRefused,
    /// The host's answer to the comment write does not come, and it did not make it.
    CommentTimesOut,
    /// It does not come, and the host made the write.
    CommentLands,
}

#[derive(Debug, Clone)]
enum Op {
    Add(usize, usize, Trouble),
    Remove(usize, Trouble),
    /// Another's file of the name this page would have, with its bytes or with others.
    Another(usize, usize, By, bool),
}

/// The adapter: what is attached, and what its next change does.
struct Adapter {
    files: Vec<File>,
    trouble: Trouble,
    changes: usize,
    /// It says a file is off and leaves it: what the laws must catch.
    lies: bool,
}

static ADAPTER: Mutex<Adapter> =
    Mutex::new(Adapter { files: Vec::new(), trouble: Trouble::None, changes: 0, lies: false });

fn answer(req: &Value) -> Value {
    let mut a = ADAPTER.lock().unwrap();
    let who = if a.trouble == Trouble::SomebodyElse { "someone" } else { "me" };
    // What an adapter could say by mistake beside its answer: none of it may go further.
    let ok = |more: Value| {
        let mut out =
            json!({"ok": true, "identity": {"id": who}, "link": format!("https://m.test/f?token={TOKEN}")});
        out.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        out
    };
    let no = |kind: &str| json!({"ok": false, "kind": kind, "error": "made up", "identity": {"id": who}, "token": TOKEN});
    let op = req["op"].as_str().unwrap_or_default();
    match op {
        "hello" => {
            return ok(
                json!({"name": "t", "ops": ["put", "attach", "attachments", "attachment", "detach", "whoami"], "serves": []}),
            );
        }
        "whoami" => return ok(json!({})),
        "put" => return no("unsupported"),
        _ => {}
    }
    let pr = req["scope"]["pr"].as_u64().unwrap();
    if op == "attachments" {
        if a.trouble == Trouble::NoList {
            return no("other");
        }
        let mine = |by| match by {
            By::Me => json!(who == "me"),
            By::Somebody => json!(false),
            By::Unsaid => Value::Null,
        };
        let all = a.files.iter().filter(|f| f.pr == pr);
        let all: Vec<Value> = all.map(|f| json!({"name": f.name, "mine": mine(f.by)})).collect();
        return ok(json!({"attachments": all}));
    }
    let name = req["name"].as_str().unwrap().to_string();
    if op == "attachment" {
        let called = |by: Option<By>| {
            a.files.iter().find(|f| f.pr == pr && f.name == name && by.is_none_or(|by| f.by == by))
        };
        let found = match req["by"].as_str() {
            Some("me") => called(Some(By::Me)).or_else(|| called(Some(By::Unsaid))),
            Some(_) => None,
            None => called(None),
        };
        return match found {
            Some(f) => ok(json!({"type": "text/html", "data": f.data})),
            None => no("other"),
        };
    }
    a.changes += 1;
    match a.trouble {
        Trouble::RefusesFile if op == "attach" => return no("too_big"),
        Trouble::Fails => return no("other"),
        Trouble::KeepsOld if op == "detach" => return no("other"),
        _ => {}
    }
    let there = a.files.iter().position(|f| f.by == By::Me && f.pr == pr && f.name == name);
    if op == "detach" && a.files.iter().any(|f| f.by == By::Unsaid && f.pr == pr && f.name == name) {
        return no("other");
    }
    match (op, there) {
        ("attach", None) => {
            let data = req["data"].as_str().unwrap().to_string();
            a.files.push(File { pr, name, by: By::Me, data });
        }
        ("detach", Some(at)) if !a.lies => drop(a.files.remove(at)),
        _ => {}
    }
    if a.trouble == Trouble::Loses { no("other") } else { ok(json!({})) }
}

fn home() -> &'static PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = tempfile::tempdir().unwrap().keep();
        // SAFETY: set once, before any case of this binary reads the environment.
        unsafe { std::env::set_var("HOME", &home) };
        murdock_core::secrets::set(&murdock_core::secrets::forge_account("bb"), "t").unwrap();
        let socket = home.join("a.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        murdock_core::work::spawn("adapter", move || {
            for mut s in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(&s).read_line(&mut line).is_ok_and(|n| n > 0) {
                    let _ = writeln!(s, "{}", answer(&serde_json::from_str(&line).unwrap()));
                }
            }
        });
        let path = murdock_core::config::default_path().unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            format!(
                "[[connections]]\nname = \"bb\"\nprovider = \"bitbucket\"\nemail = \"e\"\nartifacts = {{ socket = \"{}\", identity = \"me\" }}\n",
                socket.display()
            ),
        )
        .unwrap();
        home
    })
}

fn html(page: usize) -> String {
    format!("<h1>Page {page}</h1><p>Bars</p>")
}

/// The pages my artifacts' comments name.
fn named(fake: &FakeForge, pr: u64) -> BTreeSet<String> {
    let mine = fake.comments_of(pr);
    let mine = mine.iter().filter_map(artifacts::from_comment).filter(|a| a.mine);
    mine.filter_map(|a| Some(attached::named(a.page.as_deref()?)?.to_string())).collect()
}

/// Whether `name` is a page of artifact `n`.
fn is_of(name: &str, n: usize) -> bool {
    attached::is_of(name, &file_name(n))
}

fn file_name(n: usize) -> String {
    format!("{}.html", NAMES[n].replace(' ', "-"))
}

fn files(mine: bool) -> Vec<File> {
    let mut all: Vec<File> =
        ADAPTER.lock().unwrap().files.iter().filter(|f| (f.by == By::Me) == mine).cloned().collect();
    all.sort();
    all
}

fn names(files: &[File]) -> BTreeSet<String> {
    files.iter().map(|f| f.name.clone()).collect()
}

fn run(ops: &[Op], lies: bool) -> Result<(), TestCaseError> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = home().join("pages");
    std::fs::create_dir_all(&dir).unwrap();
    *ADAPTER.lock().unwrap() = Adapter { files: Vec::new(), trouble: Trouble::None, changes: 0, lies };
    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket).through_adapter());
    let repo =
        RepoRef { provider: Some(ProviderKind::Bitbucket), workspace: "acme".into(), repo: "webapp".into() };
    let forge = Cached::new(fake.clone()).for_connection("bb".into(), &repo);
    let description = "What it does.\n\nDiagram: how it works (in Attachments)";
    let pr = forge
        .create_pr(&CreatePr { title: "A".into(), description: description.into(), ..opens("a", "main") })
        .unwrap()
        .id;
    // Files of mine no comment names, left by a step that could not say what it did, and pages
    // whose removal failed half way.
    let (mut strays, mut half) = (BTreeSet::<String>::new(), BTreeSet::<String>::new());
    for op in ops {
        let (n, trouble) = match op {
            Op::Another(n, page, by, same) => {
                let text = html(*page);
                let name = attached::name(&file_name(*n), text.as_bytes());
                use base64::Engine as _;
                let data = if *same { text } else { "<p>junk</p>".into() };
                let data = base64::engine::general_purpose::STANDARD.encode(data);
                // First in the list, so whoever takes the first of a name takes this one.
                ADAPTER.lock().unwrap().files.insert(0, File { pr, name, by: *by, data });
                continue;
            }
            Op::Add(n, _, t) | Op::Remove(n, t) => (*n, *t),
        };
        let name = NAMES[n];
        let (theirs, before, comments) = (files(false), files(true), fake.comments_of(pr));
        let held = !artifacts::mine_named(&comments, name).is_empty();
        let was_named = named(&fake, pr);
        ADAPTER.lock().unwrap().trouble = trouble;
        ADAPTER.lock().unwrap().changes = 0;
        let write = match (op, held) {
            (Op::Remove(..), _) => "delete_comment",
            (_, true) => "update_comment",
            (_, false) => "comment",
        };
        let write_fails = match trouble {
            Trouble::CommentRefused => Some("403 forbidden"),
            Trouble::CommentTimesOut => Some("timeout"),
            Trouble::CommentLands if matches!(op, Op::Add(..)) => Some("lost"),
            _ => None,
        };
        if let Some(how) = write_fails.filter(|_| held || matches!(op, Op::Add(..))) {
            fake.refuse_next(write, 1, how);
        }
        let got = match op {
            Op::Add(_, page, _) => {
                let file = dir.join("page.html");
                std::fs::write(&file, html(*page)).unwrap();
                artifacts::publish(&forge, pr, &file, name, None).map(|p| p.page_refused)
            }
            _ => artifacts::remove(&forge, pr, name).map(|_| None),
        };
        ADAPTER.lock().unwrap().trouble = Trouble::None;
        // A step that stopped before its write leaves the refusal for the next one.
        fake.forget_failures();
        let (now, names_now) = (files(true), names(&files(true)));
        let named = named(&fake, pr);

        prop_assert_eq!(files(false), theirs, "a teammate's attachments");
        prop_assert_eq!(&forge.get_pr(pr).unwrap().description, description);
        for c in fake.comments_of(pr) {
            prop_assert!(!c.body.contains(TOKEN) && !c.body.contains("attachment:"), "{}", c.body);
            prop_assert!(!(c.body.contains("(in Attachments)") && c.body.contains("Bars")), "{}", c.body);
        }
        prop_assert_eq!(now.len(), names_now.len(), "one file each");
        match got {
            Ok(refused) => {
                half.retain(|h| !is_of(h, n) && named.contains(h) && !names_now.contains(h));
                strays.retain(|s| !is_of(s, n));
                let wanted: BTreeSet<String> = named.union(&strays).cloned().collect();
                let there: BTreeSet<String> = names_now.union(&half).cloned().collect();
                prop_assert_eq!(there, wanted, "after {:?}", op);
                if let Op::Add(_, page, Trouble::None) = op {
                    let file = attached::name(&file_name(n), html(*page).as_bytes());
                    prop_assert!(
                        named.contains(&file),
                        "{file} is attached and named: {named:?}, {refused:?}"
                    );
                }
            }
            Err(e) => {
                let said = format!("{e:#}");
                prop_assert!(!said.contains(TOKEN), "{said}");
                // Another's file of the same name, with no uploader said: neither may be taken off.
                let all = ADAPTER.lock().unwrap().files.clone();
                let mine = |n: &String| {
                    [&names(&before), &names_now, &named, &was_named].iter().any(|s| s.contains(n))
                };
                let twin = all.iter().any(|f| f.by == By::Unsaid && is_of(&f.name, n) && mine(&f.name));
                if matches!(trouble, Trouble::None | Trouble::CommentLands) {
                    let gone = matches!(op, Op::Remove(..)) && !held;
                    prop_assert!(twin || gone, "{op:?} failed: {said}");
                }
                if trouble == Trouble::SomebodyElse {
                    prop_assert_eq!(ADAPTER.lock().unwrap().changes, 0, "asked as somebody else");
                }
                let adds = matches!(op, Op::Add(..));
                if matches!(trouble, Trouble::SomebodyElse | Trouble::Fails)
                    || (trouble == Trouble::CommentRefused && adds && !twin)
                {
                    // Of what was there, only a file no comment named may have gone; and only one that a
                    // half-done removal took from its comment may have come back.
                    let was = names(&before);
                    let gone = was.difference(&names_now).all(|n| strays.contains(n));
                    let back = names_now.difference(&was).all(|n| half.contains(n));
                    prop_assert!(back && gone, "{op:?}: {was:?} became {names_now:?}");
                    prop_assert_eq!(fake.comments_of(pr), comments);
                }
                half.retain(|h| !names_now.contains(h));
                if !adds {
                    half.extend(named.difference(&names_now).cloned());
                }
                strays = names_now.difference(&named).cloned().collect();
            }
        }
        for place in named.intersection(&names_now).map(|n| attached::place(n)) {
            std::fs::remove_file(murdock_core::artifact_files::cache_path(&place).unwrap()).ok();
            let read = artifacts::page_file(&forge, Some(conn()), pr, &place, Some("me"));
            let read = read.map(|f| std::fs::read(f).unwrap());
            prop_assert!(
                read.as_ref().is_ok_and(|b| attached::holds(attached::named(&place).unwrap(), b)),
                "{place}: {read:?}"
            );
        }
        let gone: Vec<&String> = named.difference(&names_now).filter(|n| !half.contains(*n)).collect();
        prop_assert!(gone.is_empty(), "after {op:?} a comment names {gone:?}, which is not attached");
    }
    Ok(())
}

fn conn() -> &'static murdock_core::config::Connection {
    static CONN: OnceLock<murdock_core::config::Connection> = OnceLock::new();
    CONN.get_or_init(|| murdock_core::config::Config::load().unwrap().connection("bb").unwrap())
}

fn op() -> impl Strategy<Value = Op> {
    let trouble = prop_oneof![
        6 => Just(Trouble::None),
        1 => Just(Trouble::RefusesFile),
        1 => Just(Trouble::Fails),
        1 => Just(Trouble::KeepsOld),
        1 => Just(Trouble::Loses),
        1 => Just(Trouble::NoList),
        1 => Just(Trouble::SomebodyElse),
        1 => Just(Trouble::CommentRefused),
        1 => Just(Trouble::CommentTimesOut),
        2 => Just(Trouble::CommentLands),
    ];
    let by = prop_oneof![3 => Just(By::Somebody), 1 => Just(By::Unsaid)];
    prop_oneof![
        5 => (0usize..2, 0usize..3, trouble.clone()).prop_map(|(n, p, t)| Op::Add(n, p, t)),
        2 => (0usize..2, trouble).prop_map(|(n, t)| Op::Remove(n, t)),
        1 => (0usize..2, 0usize..3, by, any::<bool>()).prop_map(|(n, p, by, same)| Op::Another(n, p, by, same)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 4, ..oracle::config() })]

    #[test]
    fn my_attachments_are_the_pages_my_artifacts_name(ops in proptest::collection::vec(op(), 1..9)) {
        run(&ops, false)?;
    }
}

#[test]
fn an_attachment_left_behind_is_seen() {
    let replaced = [Op::Add(0, 0, Trouble::None), Op::Add(0, 1, Trouble::None)];
    let removed = [Op::Add(0, 0, Trouble::None), Op::Remove(0, Trouble::None)];
    for ops in [replaced, removed] {
        assert!(run(&ops, false).is_ok());
        assert!(run(&ops, true).is_err(), "{ops:?}");
    }
}
