//! Law: a repository is only ever read through its own connection; one that is gone, signed out
//! or on another host is said, never stood in for by another account.
//!
//! Source: here (`docs/oracle.md`, 2026-12-16): a repository of a connection whose token could not
//! be read was fetched with the only other Bitbucket account's token, and its 404 was told as that
//! account's.
//! Domain: up to three connections, each on Bitbucket or GitHub, signed in or not, with no root or
//! one of three nested roots, written whole or with `~`; a repository of either host or of none known, with no entry, or one
//! that names one of them or a connection that is not there, with or without a clone under some
//! root. Held apart: two connections with the same root or the same name, which a save refuses,
//! and a token from the environment.
//! Reference: the binding written from the decision: the named connection, else the only one set
//! up for the host, else the one whose root holds the clone most closely, chosen among every
//! connection set up, signed in or not; then kept, usable or not.
//! Production path: `Config::connection_of`, which `forge::registry::connect` builds every
//! repository's host client from, and the app's line over the list reads.
//! Prove it rejects: `the_judge_rejects_a_stand_in`.

mod oracle;

use murdock_core::config::{Config, NoConnection, RepoRef, Unusable};
use murdock_core::forge::ProviderKind;
use proptest::prelude::*;

const ROOTS: [&str; 3] = ["/r", "/r/x", "/r/x/y"];
const CLONES: [&str; 4] = ["/r/x/y/repo", "/r/x/repo", "/r/repo", "/elsewhere/repo"];
const NAMES: [&str; 4] = ["a", "b", "c", "gone"];

#[derive(Debug, Clone)]
struct Conn {
    host: ProviderKind,
    root: bool,
    signed_in: bool,
}

#[derive(Debug, Clone)]
struct Case {
    conns: Vec<Conn>,
    host: Option<ProviderKind>,
    /// `None`: no `[[repos]]` entry; else the name it gives, and its clone.
    entry: Option<(Option<usize>, Option<usize>)>,
    /// Roots and clones are under the home folder, and written with `~`.
    at_home: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Answer {
    Bound(String),
    Unusable(String, Unusable),
    Missing,
    Ambiguous(Vec<String>),
}

fn host() -> impl Strategy<Value = ProviderKind> {
    prop::sample::select(vec![ProviderKind::Bitbucket, ProviderKind::Bitbucket, ProviderKind::GitHub])
}

fn case() -> impl Strategy<Value = Case> {
    let conn = (host(), any::<bool>(), prop::bool::weighted(0.6)).prop_map(|(host, root, signed_in)| Conn {
        host,
        root,
        signed_in,
    });
    let entry = prop::option::weighted(
        0.8,
        (prop::option::of(0..NAMES.len()), prop::option::weighted(0.7, 0..CLONES.len())),
    );
    (prop::collection::vec(conn, 0..=3), prop::option::weighted(0.8, host()), entry, any::<bool>())
        .prop_map(|(conns, host, entry, at_home)| Case { conns, host, entry, at_home })
}

fn repo(c: &Case) -> RepoRef {
    RepoRef { provider: c.host, workspace: "acme".into(), repo: "repo".into() }
}

static HOME: std::sync::Once = std::sync::Once::new();

fn config(c: &Case) -> Config {
    // SAFETY: set once, before any case of this binary reads the environment.
    HOME.call_once(|| unsafe { std::env::set_var("HOME", "/somebody") });
    let mut text = String::new();
    let home = if c.at_home { "~" } else { "" };
    for (i, conn) in c.conns.iter().enumerate() {
        text += &format!("[[connections]]\nname = \"{}\"\nprovider = \"{}\"\n", NAMES[i], conn.host);
        if conn.signed_in {
            text += "email = \"e\"\ntoken = \"t\"\n";
        }
        if conn.root {
            text += &format!("root = \"{home}{}\"\n", ROOTS[i]);
        }
    }
    if let Some((named, clone)) = c.entry {
        text += "[[repos]]\nworkspace = \"acme\"\nrepo = \"repo\"\n";
        if let Some(host) = c.host {
            text += &format!("provider = \"{host}\"\n");
        }
        if let Some(n) = named {
            text += &format!("connection = \"{}\"\n", NAMES[n]);
        }
        if let Some(p) = clone {
            text += &format!("path = \"{home}{}\"\n", CLONES[p]);
        }
    }
    Config::parse(&text).unwrap()
}

/// What the decision says `c` is bound to, from the case alone.
fn reference(c: &Case) -> Answer {
    let keep = |i: usize| match c.conns[i].signed_in {
        true => Answer::Bound(NAMES[i].into()),
        false => Answer::Unusable(NAMES[i].into(), Unusable::SignedOut),
    };
    let (named, clone) = c.entry.unwrap_or((None, None));
    if let Some(n) = named {
        return match c.conns.get(n) {
            None => Answer::Unusable(NAMES[n].into(), Unusable::Gone),
            Some(conn) if c.host.is_some_and(|h| h != conn.host) => {
                Answer::Unusable(NAMES[n].into(), Unusable::OtherHost)
            }
            Some(_) => keep(n),
        };
    }
    let could: Vec<usize> =
        (0..c.conns.len()).filter(|&i| c.host.is_none_or(|h| h == c.conns[i].host)).collect();
    if let [only] = could[..] {
        return keep(only);
    }
    let holds = |i: &usize| {
        let root = ROOTS[*i];
        clone.is_some_and(|p| CLONES[p] == root || CLONES[p].starts_with(&format!("{root}/")))
    };
    // The roots nest by index, so the deepest holder is the last.
    if let Some(i) = could.iter().filter(|i| c.conns[**i].root && holds(i)).max() {
        return keep(*i);
    }
    match could.is_empty() {
        true => Answer::Missing,
        false => Answer::Ambiguous(could.iter().map(|&i| NAMES[i].to_string()).collect()),
    }
}

fn production(c: &Case) -> Answer {
    match config(c).connection_of(&repo(c)) {
        Ok(conn) => Answer::Bound(conn.id()),
        Err(NoConnection::Unusable(id, why)) => Answer::Unusable(id, why),
        Err(NoConnection::Missing) => Answer::Missing,
        Err(NoConnection::Ambiguous(could)) => Answer::Ambiguous(could.iter().map(|c| c.id()).collect()),
    }
}

/// The promise itself, then the whole answer: a token read with is the repository's own
/// connection's, signed in, on its host.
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
        if let Some((Some(n), _)) = c.entry
            && n != i
        {
            return Err(format!("names {}, read through {id}", NAMES[n]));
        }
    }
    let want = reference(c);
    match *got == want {
        true => Ok(()),
        false => Err(format!("got {got:?}, the decision says {want:?}")),
    }
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_repository_is_read_only_through_its_own_connection(c in case()) {
        let got = production(&c);
        if let Err(e) = judge(&c, &got) {
            prop_assert!(false, "{e}\n{c:?}");
        }
    }
}

#[test]
fn the_judge_rejects_a_stand_in() {
    // Two Bitbucket accounts; the second, which the repository names, is signed out.
    let c = Case {
        conns: vec![
            Conn { host: ProviderKind::Bitbucket, root: true, signed_in: true },
            Conn { host: ProviderKind::Bitbucket, root: true, signed_in: false },
        ],
        host: Some(ProviderKind::Bitbucket),
        entry: Some((Some(1), Some(1))),
        at_home: false,
    };
    assert!(judge(&c, &Answer::Bound("a".into())).is_err(), "another account's token");
    assert!(judge(&c, &Answer::Unusable("b".into(), Unusable::Gone)).is_err(), "said wrong");
    assert!(judge(&c, &Answer::Unusable("b".into(), Unusable::SignedOut)).is_ok());
    // Named by nothing, the clone under the signed-out one's root is still that one's.
    let loose = Case { entry: Some((None, Some(1))), ..c.clone() };
    assert!(judge(&loose, &Answer::Bound("a".into())).is_err());
    assert_eq!(production(&loose), Answer::Unusable("b".into(), Unusable::SignedOut));
}
