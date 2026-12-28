//! Law: no writer moves a repository to another account without a choice: tracking a clone,
//! cloning, promoting a repository with no host, and adding, editing or dropping a connection leave
//! every bound repository bound to the connection it was, and what one of them binds is a
//! connection of the repository's host. A token from the environment reads no repository whose
//! host the file sets up a connection for.
//!
//! Source: here (`docs/oracle.md`, 2026-12-16): a repository of a connection whose token could not
//! be read was fetched with another account's token, and the writers beside the read could save
//! such a stand-in for good.
//! Domain: up to three connections on Bitbucket or GitHub, named or not, signed in or not, with one
//! of three nested roots or none; a token from the environment for one host or none; three
//! repositories, each with no entry or one that names one of them, a host, a connection not there
//! or none, with or without a clone under some root; a repository with no host, naming a connection
//! or not, or none; then up to four writes: track a clone of one, clone one through the made-up
//! host, promote the one with no host to one of the three, add a connection (named, blank or under a
//! name in use), save one with another root, or drop one. Held apart: renaming a connection, which
//! carries its repositories by choice; reading the origin of a clone (`connect_promote`).
//! Reference: the binding before each write, read with `Config::binding`; the law is that it is
//! the same connection after. The one an environment token stands as is no binding: a connection
//! added for its host takes its repositories. After each write, `Config::connection_of` gives the
//! environment's token to no repository of a host the file has a connection for.
//! Production path: `Unpicked::picked` with `Config::pick_repo` (the app's Track), `directory::meant`
//! with `clone_into` (`murdock clone`), `Config::add_connection`, `update_connection` and
//! `drop_connection` (Settings and `auth`), `session::promotion` with `Config::replace_repo`, and
//! `Config::configured` with `env_tokens` for the environment.
//! Prove it rejects: `the_judge_rejects_a_moved_repository`, `the_env_law_rejects_a_borrowed_token`.

mod oracle;

use std::path::PathBuf;
use std::sync::Once;

use murdock_core::config::{Config, Connection, NoConnection, PickedRepo, ProviderAuth, RepoRef};
use murdock_core::forge::ProviderKind;
use murdock_core::forge::directory::{self, Asked, Meant};
use murdock_core::secrets;
use murdock_core::unpicked::Unpicked;
use proptest::prelude::*;

const NAMES: [&str; 4] = ["a", "b", "c", "d"];
/// What an entry can name: a connection's name, or a host, the id of one with no name.
const NAMED: [&str; 6] = ["a", "b", "c", "d", "bitbucket", "github"];
const ENV_TOKEN: &str = "from-env";
const REPOS: [(&str, ProviderKind); 3] =
    [("r0", ProviderKind::Bitbucket), ("r1", ProviderKind::Bitbucket), ("r2", ProviderKind::GitHub)];
const CLONES: [&str; 4] = ["r/x/y", "r/x", "r", "elsewhere"];
/// Every id a case can make, so the next starts with none of their tokens.
const IDS: [&str; 14] = [
    "a",
    "b",
    "c",
    "d",
    "bitbucket",
    "github",
    "bitbucket-2",
    "github-2",
    "bitbucket-3",
    "github-3",
    "bitbucket-4",
    "github-4",
    "bitbucket-5",
    "github-5",
];

static ENV: Once = Once::new();

fn home() -> PathBuf {
    ENV.call_once(|| {
        let home = tempfile::tempdir().unwrap().keep();
        // SAFETY: set once, before any case of this binary reads the environment.
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var(murdock_core::forge::registry::FORGE_ENV, "fake");
        }
        for (repo, host) in REPOS {
            let at = home.join("elsewhere").join(format!("clone-{repo}"));
            std::fs::create_dir_all(&at).unwrap();
            let url = format!("git@{}:acme/{repo}.git", host_name(host));
            for args in [vec!["init", "-q"], vec!["remote", "add", "origin", &url]] {
                assert!(
                    std::process::Command::new("git")
                        .args(&args)
                        .current_dir(&at)
                        .status()
                        .unwrap()
                        .success()
                );
            }
        }
    });
    std::env::var_os("HOME").map(PathBuf::from).unwrap()
}

fn host_name(host: ProviderKind) -> &'static str {
    match host {
        ProviderKind::GitHub => "github.com",
        _ => "bitbucket.org",
    }
}

fn root(i: usize) -> PathBuf {
    home().join(["r", "r/x", "r/x/y"][i])
}

fn repo(k: usize) -> RepoRef {
    RepoRef { provider: Some(REPOS[k].1), workspace: "acme".into(), repo: REPOS[k].0.into() }
}

#[derive(Debug, Clone)]
struct Conn {
    host: ProviderKind,
    named: bool,
    root: bool,
    signed_in: bool,
}

#[derive(Debug, Clone)]
enum Write {
    Track { repo: usize, clone: usize },
    Promote { repo: usize },
    Clone { repo: usize },
    Add { host: ProviderKind, name: Option<usize>, root: Option<usize> },
    Edit { conn: usize, root: Option<usize> },
    Drop { conn: usize },
}

#[derive(Debug, Clone)]
struct Case {
    conns: Vec<Conn>,
    /// Per repository: no entry, or the name it gives and whether it has a clone, where.
    entries: [Option<(Option<usize>, Option<usize>)>; 3],
    /// A repository with no host: the clone it is at, and the name it gives.
    local: Option<(usize, Option<usize>)>,
    env: Option<ProviderKind>,
    writes: Vec<Write>,
}

fn host() -> impl Strategy<Value = ProviderKind> {
    prop::sample::select(vec![ProviderKind::Bitbucket, ProviderKind::Bitbucket, ProviderKind::GitHub])
}

fn write() -> impl Strategy<Value = Write> {
    prop_oneof![
        (0..3usize, 0..CLONES.len()).prop_map(|(repo, clone)| Write::Track { repo, clone }),
        (0..3usize).prop_map(|repo| Write::Clone { repo }),
        (0..3usize).prop_map(|repo| Write::Promote { repo }),
        (host(), prop::option::of(0..NAMES.len()), prop::option::of(0..3usize))
            .prop_map(|(host, name, root)| Write::Add { host, name, root }),
        (0..3usize, prop::option::of(0..3usize)).prop_map(|(conn, root)| Write::Edit { conn, root }),
        (0..3usize).prop_map(|conn| Write::Drop { conn }),
    ]
}

fn case() -> impl Strategy<Value = Case> {
    let conn = (host(), prop::bool::weighted(0.7), any::<bool>(), prop::bool::weighted(0.6))
        .prop_map(|(host, named, root, signed_in)| Conn { host, named, root, signed_in });
    let entry = prop::option::weighted(
        0.7,
        (prop::option::of(0..NAMED.len()), prop::option::weighted(0.7, 0..CLONES.len())),
    );
    let local = prop::option::weighted(0.4, (0..CLONES.len(), prop::option::of(0..NAMED.len())));
    let env = prop::option::weighted(0.4, host());
    (
        prop::collection::vec(conn, 0..=3),
        [entry.clone(), entry.clone(), entry],
        local,
        env,
        prop::collection::vec(write(), 1..=4),
    )
        .prop_map(|(conns, entries, local, env, writes)| Case {
            conns,
            entries: [entries[0], entries[1], entries[2]],
            local,
            env,
            writes,
        })
}

fn config_path() -> PathBuf {
    home();
    murdock_core::config::default_path().unwrap()
}

fn clone_at(k: usize, c: usize) -> PathBuf {
    home().join(CLONES[c]).join(REPOS[k].0)
}

/// Where the repository with no host is cloned, under root `c`.
fn local_at(c: usize) -> PathBuf {
    home().join(CLONES[c]).join("plain")
}

fn local_repo(c: usize) -> RepoRef {
    RepoRef::local(&local_at(c).join(".git"))
}

/// The host whose token the environment gives this case, read by `read`.
static ENV_HOST: std::sync::Mutex<Option<ProviderKind>> = std::sync::Mutex::new(None);

/// The case's files: the config, and the tokens of the connections signed in.
fn arrange(c: &Case) {
    let mut text = String::new();
    for (i, conn) in c.conns.iter().enumerate() {
        text += "[[connections]]\n";
        if conn.named {
            text += &format!("name = \"{}\"\n", NAMES[i]);
        }
        text += &format!("provider = \"{}\"\nemail = \"e\"\n", conn.host);
        if conn.root {
            text += &format!("root = \"{}\"\n", root(i).display());
        }
    }
    for (k, entry) in c.entries.iter().enumerate() {
        let Some((named, clone)) = entry else { continue };
        text += &format!(
            "[[repos]]\nprovider = \"{}\"\nworkspace = \"acme\"\nrepo = \"{}\"\n",
            REPOS[k].1, REPOS[k].0
        );
        if let Some(n) = named {
            text += &format!("connection = \"{}\"\n", NAMED[*n]);
        }
        if let Some(p) = clone {
            text += &format!("path = \"{}\"\n", clone_at(k, *p).display());
        }
    }
    let path = config_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &text).unwrap();
    for id in IDS {
        secrets::delete(&secrets::forge_account(id)).unwrap();
        secrets::delete(&secrets::tracker_account(id)).unwrap();
    }
    let ids = Config::parse(&text).unwrap().connections;
    for (i, conn) in c.conns.iter().enumerate() {
        if conn.signed_in {
            secrets::set(&secrets::forge_account(&ids[i].id()), "t").unwrap();
        }
    }
    if let Some((at, named)) = c.local {
        Config::pick_repo(&PickedRepo {
            connection: named.map(|n| NAMED[n].to_string()),
            path: Some(local_at(at)),
            ..PickedRepo::of(local_repo(at))
        })
        .unwrap();
    }
    *ENV_HOST.lock().unwrap() = c.env;
}

/// The config as the app reads it: the file, with the tokens the store holds.
fn read() -> Config {
    let mut cfg = Config::parse(&std::fs::read_to_string(config_path()).unwrap()).unwrap();
    for conn in &mut cfg.connections {
        conn.auth.token = secrets::get(&secrets::forge_account(&conn.id())).unwrap();
    }
    if let Some(host) = *ENV_HOST.lock().unwrap() {
        cfg.env_tokens.insert(host, ENV_TOKEN.into());
    }
    cfg
}

/// The law of the environment's token: no repository of a host the file sets up a connection for
/// is read with it.
fn env_law(cfg: &Config) -> Result<(), String> {
    for p in &cfg.repos {
        let Ok(c) = cfg.connection_of(&p.repo) else { continue };
        if c.auth.token.as_deref() == Some(ENV_TOKEN)
            && cfg.connections.iter().any(|e| e.provider == c.provider)
        {
            return Err(format!(
                "{} is read with the environment's token, as {}",
                p.repo.full_name(),
                c.id()
            ));
        }
    }
    Ok(())
}

/// The connection a repository is bound to, usable or not; `None` while it is bound to none.
fn bound(cfg: &Config, r: &RepoRef) -> Option<String> {
    match cfg.binding(r, None) {
        Ok(c) => Some(c.id()),
        Err(NoConnection::Unusable(id, _)) => Some(id),
        Err(_) => None,
    }
}

fn run(w: &Write) {
    let cfg = read();
    // A write the code refuses changes nothing, which the law then sees.
    let _ = match w {
        Write::Track { repo: k, clone } => {
            let u = Unpicked { path: clone_at(*k, *clone), repo: repo(*k), branch: "main".into() };
            Config::pick_repo(&u.picked(&cfg, false)).map(drop)
        }
        Write::Promote { repo: k } => match cfg.repos.iter().position(|p| p.repo.is_local()) {
            Some(ix) => {
                let local = cfg.repos[ix].clone();
                let at = local.path.clone().unwrap();
                match murdock_core::session::promotion(&cfg, ix, &repo(*k), &at) {
                    Some(entry) => Config::replace_repo(&local.repo, &entry).map(drop),
                    None => Ok(()),
                }
            }
            None => Ok(()),
        },
        Write::Clone { repo: k } => {
            let r = repo(*k);
            let asked =
                Asked { provider: r.provider, workspace: Some(r.workspace.clone()), repo: r.repo.clone() };
            match directory::meant(&cfg, &asked, None) {
                Meant::One(id, summary) => {
                    let conn = cfg.connection(&id).expect("a clone goes through a connection signed in");
                    let dest = home().join("elsewhere").join(format!("clone-{}", r.repo));
                    directory::clone_into(&conn, &summary, dest).map(drop)
                }
                _ => Ok(()),
            }
        }
        Write::Add { host, name, root: at } => Config::add_connection(&Connection {
            name: name.map(|n| NAMES[n].to_string()),
            provider: *host,
            auth: ProviderAuth { token: Some("new".into()), email: Some("e".into()), host: None },
            root: at.map(root),
            workspaces: Vec::new(),
            tracker: None,
            artifacts: None,
            downloads: None,
        })
        .map(drop),
        Write::Edit { conn, root: at } => match cfg.configured().get(*conn) {
            Some(c) => {
                Config::update_connection(&c.id(), &Connection { root: at.map(root), ..c.clone() }).map(drop)
            }
            None => Ok(()),
        },
        Write::Drop { conn } => match cfg.configured().get(*conn) {
            Some(c) => Config::drop_connection(&c.id()).map(drop),
            None => Ok(()),
        },
    };
}

/// The promise across one write: every repository bound before is bound to the same connection
/// after, and a connection the write names on an entry of a host is one of that host.
fn judge(before: &Config, after: &Config) -> Result<(), String> {
    let from_env = |id: &str| before.configured().iter().any(|c| c.id() == id && before.from_env(c));
    for p in before.repos.iter().filter(|p| !p.repo.is_local()) {
        let (was, is) = (bound(before, &p.repo), bound(after, &p.repo));
        if was.as_deref().is_some_and(|id| !from_env(id)) && was != is {
            return Err(format!("{} was bound to {was:?}, now to {is:?}", p.repo.full_name()));
        }
    }
    for p in &after.repos {
        let Some(id) = &p.connection else { continue };
        if before.picked(&p.repo).is_some_and(|had| had.connection.as_ref() == Some(id)) {
            continue;
        }
        if let Some(c) = after.configured().into_iter().find(|c| c.id() == *id)
            && !p.repo.is_local()
            && p.repo.provider.is_some_and(|h| h != c.provider)
        {
            return Err(format!("{} names {id}, on another host", p.repo.full_name()));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn no_writer_moves_a_repository_to_another_account(c in case()) {
        arrange(&c);
        prop_assert!(env_law(&read()).is_ok(), "{c:?}");
        for w in &c.writes {
            let before = read();
            run(w);
            let after = read();
            if let Err(e) = judge(&before, &after).and_then(|()| env_law(&after)) {
                prop_assert!(false, "{e}\nafter {w:?}\n{c:?}\n{}", std::fs::read_to_string(config_path()).unwrap());
            }
        }
    }
}

#[test]
fn the_judge_rejects_a_moved_repository() {
    home();
    let text = |bound: &str| {
        format!(
            "[[connections]]\nname = \"a\"\nprovider = \"bitbucket\"\n[[connections]]\nname = \"b\"\nprovider = \"bitbucket\"\n\
             [[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"r0\"\n{bound}"
        )
    };
    let read = |t: &str| Config::parse(t).unwrap();
    let named = read(&text("connection = \"b\"\n"));
    assert!(judge(&named, &read(&text("connection = \"a\"\n"))).is_err(), "moved to another account");
    assert!(judge(&named, &read(&text(""))).is_err(), "left bound to none");
    assert!(judge(&named, &named).is_ok());
    let elsewhere =
        format!("{}[[connections]]\nname = \"g\"\nprovider = \"github\"\n", text("connection = \"g\"\n"));
    assert!(judge(&read(&text("")), &read(&elsewhere)).is_err(), "bound to another host");
}

#[test]
fn the_env_law_rejects_a_borrowed_token() {
    home();
    let text = "[[connections]]\nprovider = \"bitbucket\"\n\
                [[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"r0\"\nconnection = \"bitbucket\"\n";
    let mut cfg = Config::parse(text).unwrap();
    cfg.connections[0].auth.token = Some(ENV_TOKEN.into());
    assert!(env_law(&cfg).is_err(), "an entry of the host read with the environment's token");
    cfg.connections[0].auth.token = Some("t".into());
    cfg.env_tokens.insert(ProviderKind::Bitbucket, ENV_TOKEN.into());
    assert!(env_law(&cfg).is_ok());
}
