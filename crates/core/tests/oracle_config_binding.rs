//! Law: a repository is only ever read through its own connection, and a clone goes to no account but one of the host
//! its remote names. One that is gone, signed out or on another host is said, never stood in for by another
//! account, and where two could be meant neither is taken.
//!
//! Source: here (`docs/oracle.md`, 2026-12-16): a repository of a connection whose token could not
//! be read was fetched with the only other Bitbucket account's token, and its 404 was told as that
//! account's. 2026-12-30: accounts have no folder, so a clone's remote says whose it is.
//! Domain: up to three connections on Bitbucket or GitHub, the public one or a team's own, signed in or not,
//! naming the repository's workspace, another or none; a repository of either host or of none known, with
//! no entry, or one that names one of them or a connection that is not there; with no clone, or one from any of
//! `REMOTES`, its path whole or with `~`. Held apart: two connections with the same name, which a save
//! refuses, and a token from the environment.
//! Reference: written from the decision: the named connection, else of those on the host that the
//! clone came from (`REMOTES` says which that is) the only one, else the only one that names the workspace,
//! chosen among every connection set up, signed in or not; then kept, usable or not.
//! Production path: `Config::connection_of` and `connection_at`, which `forge::registry::connect` builds every
//! repository's host client from, and `session::repositories`, by which a clone in a place joins the list.
//! Prove it rejects: `the_judge_rejects_a_stand_in`.

mod oracle;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use murdock_core::config::{Config, NoConnection, RepoRef, Unusable};
use murdock_core::forge::ProviderKind::{self, Bitbucket, GitHub};
use murdock_core::session::repositories::{self, Place};
use proptest::prelude::*;

const NAMES: [&str; 4] = ["a", "b", "c", "gone"];

/// What a remote says of the host it is on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Says {
    On(ProviderKind, Own),
    /// A name of this computer's own for any host at all.
    Alias,
    /// A name with a dot over SSH that no account has: a host nobody here knows, or another such name.
    Unclear,
    /// A host of its own that no account has.
    Elsewhere,
    /// Not this repository's address.
    Nothing,
}

/// The team's own host, or the public one.
type Own = bool;

/// The remote; the host its name is of, if it says one; what it says.
const REMOTES: [(&str, Option<ProviderKind>, Says); 12] = [
    ("git@bitbucket.org:acme/repo.git", Some(Bitbucket), Says::On(Bitbucket, false)),
    ("https://ada@bitbucket.org/acme/repo.git", Some(Bitbucket), Says::On(Bitbucket, false)),
    ("git@github.com:acme/repo.git", Some(GitHub), Says::On(GitHub, false)),
    ("ssh://git@ssh.github.com:443/acme/repo.git", Some(GitHub), Says::On(GitHub, false)),
    ("git@github.com-work:Acme/repo.git", Some(GitHub), Says::On(GitHub, false)),
    ("https://github.acme.dev/acme/repo", Some(GitHub), Says::On(GitHub, true)),
    ("git@code.acme.dev:acme/repo.git", None, Says::On(Bitbucket, true)),
    ("git@work:acme/repo.git", None, Says::Alias),
    ("git@github.other.dev:acme/repo.git", Some(GitHub), Says::Unclear),
    ("https://github/acme/repo.git", Some(GitHub), Says::Elsewhere),
    ("git@github.com:other/repo.git", Some(GitHub), Says::Nothing),
    ("/srv/git/repo.git", None, Says::Nothing),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Lists {
    None,
    Its,
    Another,
}

#[derive(Debug, Clone)]
struct Conn {
    host: ProviderKind,
    own: Own,
    lists: Lists,
    signed_in: bool,
}

#[derive(Debug, Clone)]
struct Case {
    conns: Vec<Conn>,
    host: Option<ProviderKind>,
    /// `None`: no `[[repos]]` entry; else the name it gives.
    entry: Option<Option<usize>>,
    /// Which of `REMOTES` its clone is from.
    clone: Option<usize>,
    /// The clone's path is written with `~`.
    at_home: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Answer {
    Bound(String),
    Unusable(String, Unusable),
    Missing,
    Ambiguous(Vec<String>),
}

fn case() -> impl Strategy<Value = Case> {
    let host = || prop::sample::select(vec![Bitbucket, GitHub, GitHub]);
    let lists = prop::sample::select(vec![Lists::None, Lists::Its, Lists::Another]);
    let conn = (host(), prop::bool::weighted(0.3), lists, prop::bool::weighted(0.6))
        .prop_map(|(host, own, lists, signed_in)| Conn { host, own, lists, signed_in });
    let entry = prop::option::weighted(0.7, prop::option::weighted(0.4, 0..NAMES.len()));
    let clone = prop::option::weighted(0.85, 0..REMOTES.len());
    (prop::collection::vec(conn, 0..=3), prop::option::weighted(0.8, host()), entry, clone, any::<bool>())
        .prop_map(|(conns, host, entry, clone, at_home)| Case { conns, host, entry, clone, at_home })
}

fn repo(c: &Case) -> RepoRef {
    RepoRef { provider: c.host, workspace: "acme".into(), repo: "repo".into() }
}

/// A home with a clone from each of `REMOTES`, each in a folder of its own.
fn home() -> &'static Path {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = tempfile::tempdir().unwrap().keep().canonicalize().unwrap();
        for (i, (remote, ..)) in REMOTES.iter().enumerate() {
            let git = home.join(format!("p{i}/repo/.git"));
            std::fs::create_dir_all(&git).unwrap();
            std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
            std::fs::write(git.join("config"), format!("[remote \"origin\"]\n\turl = {remote}\n")).unwrap();
        }
        // SAFETY: set once, before any case of this binary reads the environment.
        unsafe { std::env::set_var("HOME", &home) };
        home
    })
}

fn config(c: &Case) -> Config {
    let home = home().display().to_string();
    let home = if c.at_home { "~" } else { &home };
    let mut text = c.clone.map_or(String::new(), |i| format!("places = [\"{home}/p{i}\"]\n"));
    for (i, conn) in c.conns.iter().enumerate() {
        text += &format!("[[connections]]\nname = \"{}\"\nprovider = \"{}\"\n", NAMES[i], conn.host);
        if conn.own {
            text += match conn.host {
                Bitbucket => "host = \"code.acme.dev\"\n",
                _ => "host = \"https://github.acme.dev:8443/api\"\n",
            };
        }
        if conn.signed_in {
            text += "email = \"e\"\ntoken = \"t\"\n";
        }
        text += match conn.lists {
            Lists::None => "",
            Lists::Its => "workspaces = [\"Acme\"]\n",
            Lists::Another => "workspaces = [\"other\"]\n",
        };
    }
    if let Some(named) = c.entry {
        text += "[[repos]]\nworkspace = \"acme\"\nrepo = \"repo\"\n";
        if let Some(host) = c.host {
            text += &format!("provider = \"{host}\"\n");
        }
        if let Some(n) = named {
            text += &format!("connection = \"{}\"\n", NAMES[n]);
        }
        if let Some(i) = c.clone {
            text += &format!("path = \"{home}/p{i}/repo\"\n");
        }
    }
    Config::parse(&text).unwrap()
}

/// What the clone's remote says of a repository of `c`'s host.
fn said(c: &Case) -> Says {
    let Some((_, named, says)) = c.clone.map(|i| REMOTES[i]) else { return Says::Nothing };
    let is_its = named.is_none() || c.host.is_none() || named == c.host;
    if is_its { says } else { Says::Nothing }
}

/// What the decision says `c` is bound to, from the case alone.
fn reference(c: &Case) -> Answer {
    let keep = |i: usize| match c.conns[i].signed_in {
        true => Answer::Bound(NAMES[i].into()),
        false => Answer::Unusable(NAMES[i].into(), Unusable::SignedOut),
    };
    if let Some(Some(n)) = c.entry {
        return match c.conns.get(n) {
            None => Answer::Unusable(NAMES[n].into(), Unusable::Gone),
            Some(conn) if c.host.is_some_and(|h| h != conn.host) => {
                Answer::Unusable(NAMES[n].into(), Unusable::OtherHost)
            }
            Some(_) => keep(n),
        };
    }
    let all = (0..c.conns.len()).filter(|&i| c.host.is_none_or(|h| h == c.conns[i].host));
    let ask = |could: Vec<usize>| match could.is_empty() {
        true => Answer::Missing,
        false => Answer::Ambiguous(could.iter().map(|&i| NAMES[i].to_string()).collect()),
    };
    let could: Vec<usize> = match said(c) {
        Says::On(host, own) => {
            let there: Vec<usize> =
                all.clone().filter(|&i| (c.conns[i].host, c.conns[i].own) == (host, own)).collect();
            // Nothing tells the team's own host over SSH from a name for another one, unless an account has it.
            if there.is_empty() && REMOTES[c.clone.unwrap()].0.starts_with("git@code.") {
                return ask(all.collect());
            }
            there
        }
        Says::Elsewhere => return Answer::Missing,
        Says::Unclear => return ask(all.collect()),
        Says::Alias | Says::Nothing => all.collect(),
    };
    if let [only] = could[..] {
        return keep(only);
    }
    match could.iter().filter(|i| c.conns[**i].lists == Lists::Its).collect::<Vec<_>>()[..] {
        [one] => keep(*one),
        _ => ask(could),
    }
}

fn production(c: &Case) -> Answer {
    let path = c.clone.map(|i| home().join(format!("p{i}/repo")));
    let cfg = config(c);
    let bound = match c.entry {
        Some(_) => cfg.connection_of(&repo(c)),
        None => cfg.connection_at(&repo(c), path.as_deref()),
    };
    match bound {
        Ok(conn) => Answer::Bound(conn.id()),
        Err(NoConnection::Unusable(id, why)) => Answer::Unusable(id, why),
        Err(NoConnection::Missing) => Answer::Missing,
        Err(NoConnection::Ambiguous(could)) => Answer::Ambiguous(could.iter().map(|c| c.id()).collect()),
    }
}

/// The promise itself, then the whole answer: a token read with is the repository's own
/// connection's, signed in, on the host its clone came from.
fn judge(c: &Case, got: &Answer) -> Result<(), String> {
    if let Answer::Bound(id) = got {
        let i = NAMES.iter().position(|n| n == id).ok_or(format!("bound to {id}, which is not set up"))?;
        let conn = c.conns.get(i).ok_or(format!("bound to {id}, which is not set up"))?;
        if !conn.signed_in {
            return Err(format!("read through {id}, which is signed out"));
        }
        if c.host.is_some_and(|h| h != conn.host) {
            return Err(format!("read through {id}, on another host"));
        }
        match c.entry {
            Some(Some(n)) if n != i => return Err(format!("names {}, read through {id}", NAMES[n])),
            Some(Some(_)) => {}
            _ => {
                if let Says::On(host, own) = said(c)
                    && (conn.host, conn.own) != (host, own)
                {
                    return Err(format!("its clone is of another host than {id}"));
                }
                if said(c) == Says::Elsewhere {
                    return Err(format!("its clone is of a host that nobody has, not of {id}'s"));
                }
            }
        }
    }
    let want = reference(c);
    match *got == want {
        true => Ok(()),
        false => Err(format!("got {got:?}, the decision says {want:?}")),
    }
}

/// A clone in a place that nobody added: it joins the list as its remote says, and with no account where nothing
/// says which.
fn judge_found(c: &Case) -> Result<(), String> {
    let Some((_, named, _)) = c.clone.map(|i| REMOTES[i]).filter(|_| c.entry.is_none()) else {
        return Ok(());
    };
    let c = Case { host: named, ..c.clone() };
    let found = repositories::repositories(&config(&c));
    let of_its_name = found.iter().find(|l| l.repo.full_name().eq_ignore_ascii_case("acme/repo"));
    let answer = reference(&c);
    let could = match &answer {
        Answer::Bound(id) | Answer::Unusable(id, _) => std::slice::from_ref(id),
        Answer::Ambiguous(ids) => ids,
        Answer::Missing => &[],
    };
    let takes = |id: &String| c.conns[NAMES.iter().position(|n| n == id).unwrap()].lists != Lists::Another;
    let joins = named.is_some() && could.iter().any(takes) && said(&c) != Says::Nothing;
    let Some(l) = of_its_name else {
        return if joins { Err("it did not join the list, and nothing said so".into()) } else { Ok(()) };
    };
    let id = match answer {
        Answer::Bound(id) | Answer::Unusable(id, _) => Some(id),
        Answer::Ambiguous(_) => None,
        Answer::Missing => return Err("no account is of its host, and it joined the list".into()),
    };
    match (l.place, &l.connection) {
        (Place::Found, got) if *got == id => Ok(()),
        got => Err(format!("found as {got:?}, the decision says {id:?}")),
    }
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_repository_is_read_only_through_its_own_connection(c in case()) {
        let got = production(&c);
        if let Err(e) = judge(&c, &got).and_then(|()| judge_found(&c)) {
            prop_assert!(false, "{e}\n{c:?}");
        }
    }
}

#[test]
fn the_judge_rejects_a_stand_in() {
    let conn = |own, signed_in| Conn { host: GitHub, own, lists: Lists::None, signed_in };
    // Two GitHub accounts; the second, which the repository names, is signed out.
    let c = Case {
        conns: vec![conn(false, true), conn(false, false)],
        host: Some(GitHub),
        entry: Some(Some(1)),
        clone: Some(2),
        at_home: false,
    };
    assert!(judge(&c, &Answer::Bound("a".into())).is_err(), "another account's token");
    assert!(judge(&c, &Answer::Unusable("b".into(), Unusable::Gone)).is_err(), "said wrong");
    assert!(judge(&c, &Answer::Unusable("b".into(), Unusable::SignedOut)).is_ok());
    // Named by nothing, neither is guessed.
    let loose = Case { entry: Some(None), ..c.clone() };
    assert!(judge(&loose, &Answer::Bound("a".into())).is_err());
    assert_eq!(production(&loose), Answer::Ambiguous(vec!["a".into(), "b".into()]));
    // The one GitHub account there is, and a clone from the team's own GitHub.
    let other = Case { conns: vec![conn(false, true)], clone: Some(5), ..loose };
    assert!(judge(&other, &Answer::Bound("a".into())).is_err(), "another host's clone");
    assert_eq!(production(&other), Answer::Missing);
}
