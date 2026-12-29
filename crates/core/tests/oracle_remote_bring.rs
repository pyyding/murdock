//! Law: a setup that comes from another computer changes no account and no token that is here, and no
//! repository that is here is read by another account afterwards; each account that came is here
//! with its own token, and each repository that came is read by the account it was read by there, or
//! by the same one of this computer. A save that fails at any write leaves the settings and the tokens
//! byte for byte as they were. Each command that is new in the settings after it was in the plan, as it is written,
//! and a plan with one waits for a yes; with none, and nothing set up here, it does not.
//!
//! Source: here (`docs/multi-machine.md`, 2026-12-29).
//! Domain: on each side up to three accounts on two hosts, one of them also the person's own server,
//! with no name or one of three, two of which would keep a token in one place, with
//! one of two emails or none, with a tracker or not, signed in or not; up to four repositories
//! that name an account, one that is not there or none; a token left under a name nobody has; and
//! a program that pictures go up with, an editor's command and up to two checks, each of two or none; a read of a token, their write or the write of the file that fails. Held apart: folders, which
//! do not go over (`remote::bring::tests`), and two entries on one side that share a name or a token's place.
//! Reference: an account is the same one where host, server and email are, or, with no email on one
//! side, where the name is too.
//! Production path: `Setup::of`, sent as JSON, then `plan` and `save`, as the window and the command do.
//! Prove it rejects: `the_judge_rejects_a_replaced_token`, `the_judge_rejects_a_borrowed_account`,
//! `the_judge_rejects_a_command_nobody_saw`.

mod oracle;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use anyhow::ensure;
use murdock_core::artifact_files::AdapterConfig;
use murdock_core::config::{Config, Connection, RepoRef};
use murdock_core::remote::bring::{Setup, Tokens, plan, save};
use murdock_core::secrets::{Kept, forge_account, tracker_account};
use proptest::prelude::*;

const NAMES: [&str; 3] = ["work", "work/tracker", "github"];
const HOSTS: [(&str, Option<&str>); 3] =
    [("bitbucket", None), ("github", None), ("github", Some("code.example.com"))];
const EMAILS: [&str; 2] = ["astrid@example.com", "bo@example.com"];
const COMMANDS: [&str; 2] = ["make one", "make two"];
const REPOS: [&str; 4] = ["r0", "r1", "r2", "r3"];

#[derive(Debug, Clone)]
struct Account {
    name: Option<usize>,
    host: usize,
    email: Option<usize>,
    signed_in: bool,
    /// And whether that one is signed in.
    tracker: Option<bool>,
    uploads: Option<usize>,
}

#[derive(Debug, Clone)]
struct Side {
    accounts: Vec<Account>,
    /// The host each is on, and what it names: an account, one that is not there, or none.
    repos: Vec<Option<(usize, Option<usize>)>>,
    left: Option<usize>,
    editor: Option<usize>,
    checks: [Option<usize>; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Fails {
    Nothing,
    Read,
    Tokens,
    File,
}

fn command() -> impl Strategy<Value = Option<usize>> {
    prop::option::weighted(0.2, 0..COMMANDS.len())
}

fn side() -> impl Strategy<Value = Side> {
    let account = (
        prop::option::weighted(0.7, 0..NAMES.len()),
        0..HOSTS.len(),
        prop::option::weighted(0.7, 0..EMAILS.len()),
        prop::bool::weighted(0.7),
        prop::option::weighted(0.4, any::<bool>()),
        command(),
    )
        .prop_map(|(name, host, email, signed_in, tracker, uploads)| Account {
            name,
            host,
            email,
            signed_in,
            tracker,
            uploads,
        });
    let repo = prop::option::weighted(0.7, (0..HOSTS.len(), prop::option::weighted(0.6, 0..4usize)));
    (
        prop::collection::vec(account, 0..=3),
        prop::collection::vec(repo, REPOS.len()),
        prop::option::weighted(0.3, 0..NAMES.len()),
        command(),
        [command(), command()],
    )
        .prop_map(|(mut accounts, repos, left, editor, checks)| {
            let mut seen = Vec::new();
            accounts.retain(|a: &Account| {
                let id = id(a);
                let of = |id: &str| [forge_account(id), tracker_account(id)];
                let apart = !seen.iter().any(|had: &String| of(had).iter().any(|a| of(&id).contains(a)));
                seen.extend(apart.then_some(id));
                apart
            });
            Side { accounts, repos, left, editor, checks }
        })
}

fn id(a: &Account) -> String {
    a.name.map_or(HOSTS[a.host].0, |n| NAMES[n]).to_string()
}

fn config(s: &Side) -> String {
    let mut text = String::from("# mine\nmerge = 'squash'\n");
    for a in &s.accounts {
        let (provider, host) = HOSTS[a.host];
        text += &format!("[[connections]]\nprovider = '{provider}'\n");
        for (key, value) in
            [("name", a.name.map(|n| NAMES[n])), ("host", host), ("email", a.email.map(|e| EMAILS[e]))]
        {
            if let Some(value) = value {
                text += &format!("{key} = '{value}'\n");
            }
        }
        if let Some(n) = a.uploads {
            text += &format!("artifacts = {{ run = '{}' }}\n", COMMANDS[n]);
        }
        if a.tracker.is_some() {
            text += "tracker = { provider = 'jira', site = 'acme.atlassian.net' }\n";
        }
    }
    for (name, repo) in REPOS.iter().zip(&s.repos) {
        let Some((host, named)) = repo else { continue };
        text += &format!("[[repos]]\nprovider = '{}'\nworkspace = 'acme'\nrepo = '{name}'\n", HOSTS[*host].0);
        if let Some(n) = named {
            let id = s.accounts.get(*n).map_or("nobody".into(), id);
            text += &format!("connection = '{id}'\n");
        }
    }
    if let Some(n) = s.editor {
        text += &format!("[ui]\neditor = 'custom'\neditor_command = '{}'\n", COMMANDS[n]);
    }
    for (name, n) in ["lint", "types"].iter().zip(s.checks) {
        if let Some(n) = n {
            text += &format!("[checks.{name}]\ncommand = '{}'\n", COMMANDS[n]);
        }
    }
    text
}

fn tokens(s: &Side, whose: &str) -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    if let Some(n) = s.left.filter(|n| !s.accounts.iter().any(|a| id(a) == NAMES[*n])) {
        all.insert(forge_account(NAMES[n]), format!("{whose}-left"));
    }
    for a in &s.accounts {
        let id = id(a);
        if a.signed_in {
            all.insert(forge_account(&id), format!("{whose} {id}"));
        }
        if a.tracker == Some(true) {
            all.insert(tracker_account(&id), format!("{whose} {id} tracker"));
        }
    }
    all
}

struct Held {
    all: RefCell<BTreeMap<String, String>>,
    fails: Cell<Fails>,
}

impl Held {
    fn of(all: BTreeMap<String, String>, fails: Fails) -> Self {
        Self { all: RefCell::new(all), fails: Cell::new(fails) }
    }
}

impl Tokens for Held {
    fn get(&self, account: &str) -> anyhow::Result<Option<String>> {
        ensure!(self.fails.get() != Fails::Read, "the store is locked");
        Ok(self.all.borrow().get(account).cloned())
    }

    fn set_all(&self, values: &[Kept]) -> anyhow::Result<Vec<Kept>> {
        ensure!(self.fails.get() != Fails::Tokens, "the store is locked");
        let mut all = self.all.borrow_mut();
        let was = values.iter().map(|(a, _)| (a.clone(), all.get(a).cloned())).collect();
        for (account, token) in values {
            match token {
                Some(t) => all.insert(account.clone(), t.clone()),
                None => all.remove(account),
            };
        }
        Ok(was)
    }
}

/// One computer: its settings and its tokens.
#[derive(Debug, Clone, PartialEq)]
struct Computer {
    config: String,
    tokens: BTreeMap<String, String>,
}

impl Computer {
    fn of(s: &Side, whose: &str) -> Self {
        Self { config: config(s), tokens: tokens(s, whose) }
    }

    fn read(&self) -> Config {
        Config::parse(&self.config).unwrap()
    }

    fn token(&self, id: &str) -> Option<&String> {
        self.tokens.get(&forge_account(id))
    }
}

fn same(a: &Connection, b: &Connection) -> bool {
    a.provider == b.provider
        && a.auth.host == b.auth.host
        && match (&a.auth.email, &b.auth.email) {
            (Some(a), Some(b)) => a == b,
            _ => a.id() == b.id(),
        }
}

fn reads(c: &Config, repo: &RepoRef) -> Option<Connection> {
    c.binding(repo, None).ok()
}

/// Every command in the settings, with what it is of.
fn commands(c: &Config) -> BTreeMap<String, String> {
    let mut all: BTreeMap<_, _> =
        c.checks.iter().map(|(name, check)| (format!("check {name}"), check.command.clone())).collect();
    all.extend(c.ui.editor_command.clone().map(|e| ("editor".into(), e)));
    for c in &c.connections {
        if let Some(AdapterConfig::Run { run, .. }) = &c.artifacts {
            all.insert(format!("pictures {}", c.id()), run.clone());
        }
    }
    all
}

/// `seen` is each command the plan showed, as the person read it.
fn judge_commands(was: &Computer, now: &Computer, asked: bool, seen: &[String]) -> Result<(), String> {
    let (was, now) = (was.read(), now.read());
    let had = commands(&was);
    let new: Vec<_> = commands(&now).into_iter().filter(|(of, c)| had.get(of) != Some(c)).collect();
    for command in COMMANDS {
        let came = new.iter().filter(|(_, c)| c == command).count();
        let shown = seen.iter().filter(|s| s.contains(&format!("`{command}`"))).count();
        if came != shown {
            return Err(format!("{command} came {came} times and was shown {shown} times"));
        }
    }
    let empty = was.connections.is_empty() && was.repos.is_empty() && had.is_empty();
    if !new.is_empty() && !asked || empty && new.is_empty() && asked {
        return Err(format!("asked: {asked}, with {new:?} new"));
    }
    Ok(())
}

fn judge(desk: &Computer, was: &Computer, now: &Computer) -> Result<(), String> {
    let (d, w, n) = (desk.read(), was.read(), now.read());
    for (ix, c) in w.connections.iter().enumerate() {
        if n.connections.get(ix) != Some(c) {
            return Err(format!("the account {} changed", c.id()));
        }
    }
    for c in &w.connections {
        for account in [forge_account(&c.id()), tracker_account(&c.id())] {
            let (had, has) = (was.tokens.get(&account), now.tokens.get(&account));
            let filled = had.is_none()
                && d.connections.iter().any(|o| {
                    same(o, c)
                        && [forge_account(&o.id()), tracker_account(&o.id())]
                            .iter()
                            .any(|a| desk.tokens.get(a) == has)
                });
            if had != has && !filled {
                return Err(format!("the token at {account} was {had:?} and is {has:?}"));
            }
        }
    }
    for p in &w.repos {
        let (before, after) = (reads(&w, &p.repo), reads(&n, &p.repo));
        if before.is_some() && before != after {
            return Err(format!("{} is read by {after:?}, not {before:?}", p.repo.full_name()));
        }
        let mut here = n.picked(&p.repo).cloned().ok_or(format!("{} is gone", p.repo.full_name()))?;
        if p.connection.is_none() {
            here.connection = None;
        }
        if here != *p {
            return Err(format!("the settings of {} changed", p.repo.full_name()));
        }
    }
    for c in &d.connections {
        let has = |h: &&Connection| {
            let here = w.connections.iter().any(|o| o.id() == h.id());
            let token = now.token(&h.id());
            same(c, &Connection { name: if here { h.name.clone() } else { c.name.clone() }, ..(*h).clone() })
                && (here || token == desk.token(&c.id()))
        };
        if !n.connections.iter().any(|h| has(&h)) {
            return Err(format!("the account {} did not come", c.id()));
        }
    }
    for p in d.repos.iter().filter(|p| w.picked(&p.repo).is_none()) {
        let Some(there) = reads(&d, &p.repo) else { continue };
        let here = reads(&n, &p.repo).ok_or(format!("nobody reads {}", p.repo.full_name()))?;
        let mine = w.connections.iter().any(|c| c.id() == here.id());
        let fits = if mine { same(&there, &here) } else { now.token(&here.id()) == desk.token(&there.id()) };
        if !fits {
            return Err(format!("{} is read by {}, not {}", p.repo.full_name(), here.id(), there.id()));
        }
    }
    Ok(())
}

fn sent(desk: &Computer) -> Setup {
    let held = Held::of(desk.tokens.clone(), Fails::Nothing);
    let setup = Setup::of(&desk.config, &held, None).unwrap();
    serde_json::from_str(&serde_json::to_string(&setup).unwrap()).unwrap()
}

/// What stands on the new computer after the try, and whether it was told that nothing was saved.
fn bring(desk: &Computer, mac: &Computer, fails: Fails) -> (Computer, bool) {
    let (now, failed, _) = shown_and_brought(desk, mac, fails);
    (now, failed)
}

/// The same, with whether it waited for a yes and the commands it showed.
fn shown_and_brought(desk: &Computer, mac: &Computer, fails: Fails) -> (Computer, bool, (bool, Vec<String>)) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, &mac.config).unwrap();
    let held = Held::of(mac.tokens.clone(), Fails::Nothing);
    let setup = sent(desk);
    let opens = |_: &str, _: Option<&str>| true;
    let shown = plan(&mac.config, &setup, &held, &opens).unwrap();
    held.fails.set(fails);
    if fails == Fails::File {
        std::fs::create_dir(path.with_extension("toml.tmp")).unwrap();
    }
    let failed = save(&path, &setup, &shown, &held, None, &opens).is_err();
    let now = Computer { config: std::fs::read_to_string(&path).unwrap(), tokens: held.all.into_inner() };
    (now, failed, (shown.asks(), shown.runs.into_iter().map(|l| l.about).collect()))
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn nothing_that_is_here_changes_and_what_came_is_whole(
        desk in side(),
        mac in side(),
        fails in prop::sample::select(vec![Fails::Nothing, Fails::Nothing, Fails::Read, Fails::Tokens, Fails::File]),
    ) {
        let (desk, mac) = (Computer::of(&desk, "desk"), Computer::of(&mac, "mac"));
        let (now, failed, (asked, seen)) = shown_and_brought(&desk, &mac, fails);
        if failed {
            prop_assert!(fails != Fails::Nothing);
            prop_assert_eq!(&now, &mac, "a failed save changed something");
        } else {
            prop_assert!(fails != Fails::File);
            if let Err(why) = judge(&desk, &mac, &now) {
                prop_assert!(false, "{}\ndesk {:#?}\nwas {:#?}\nnow {:#?}", why, desk, mac, now);
            }
            if let Err(why) = judge_commands(&mac, &now, asked, &seen) {
                prop_assert!(false, "{}\ndesk {:#?}\nwas {:#?}\nnow {:#?}", why, desk, mac, now);
            }
            let (again, failed) = bring(&desk, &now, Fails::Nothing);
            prop_assert!(!failed);
            // One with no email and no token cannot be told from another.
            let told = desk.read().connections.iter().all(|c| c.auth.email.is_some() || desk.token(&c.id()).is_some());
            prop_assert!(!told || again.read().connections == now.read().connections, "a second time adds one");
        }
    }
}

fn one(whose: &str, email: usize) -> Computer {
    let account =
        Account { name: Some(0), host: 0, email: Some(email), signed_in: true, tracker: None, uploads: None };
    let repos = vec![Some((0, Some(0))), None, None, None];
    Computer::of(&Side { accounts: vec![account], repos, left: None, editor: None, checks: [None; 2] }, whose)
}

#[test]
fn the_judge_rejects_a_replaced_token() {
    let (desk, mac) = (one("desk", 0), one("mac", 0));
    judge(&desk, &mac, &bring(&desk, &mac, Fails::Nothing).0).unwrap();
    let mut now = mac.clone();
    now.tokens = desk.tokens.clone();
    assert!(judge(&desk, &mac, &now).unwrap_err().contains("the token"));
}

#[test]
fn the_judge_rejects_a_borrowed_account() {
    let desk = one("desk", 0);
    let mac =
        Computer { config: one("mac", 1).config.split("[[repos]]").next().unwrap().into(), ..one("mac", 1) };
    let (now, _) = bring(&desk, &mac, Fails::Nothing);
    judge(&desk, &mac, &now).unwrap();
    let borrowed = Computer {
        config: now.config.replace("connection = \"work-2\"", "connection = \"work\""),
        ..now.clone()
    };
    assert_ne!(borrowed.config, now.config, "{}", now.config);
    assert!(judge(&desk, &mac, &borrowed).unwrap_err().contains("is read by work, not work"));
}

#[test]
fn the_judge_rejects_a_command_nobody_saw() {
    let nothing = Computer { config: String::new(), tokens: BTreeMap::new() };
    let mut desk = one("desk", 0);
    desk.config += "[checks.lint]\ncommand = 'make one'\n";
    let (now, _, (asked, seen)) = shown_and_brought(&desk, &nothing, Fails::Nothing);
    judge_commands(&nothing, &now, asked, &seen).unwrap();
    assert!(judge_commands(&nothing, &now, asked, &[]).unwrap_err().contains("shown 0 times"));
    assert!(judge_commands(&nothing, &now, false, &seen).unwrap_err().contains("asked: false"));
}
