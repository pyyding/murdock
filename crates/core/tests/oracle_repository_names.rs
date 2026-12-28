//! Law: a name means a repository only where it can mean no other, and the name a command prints for
//! one always means that one.
//!
//! Source: here (`docs/oracle.md`, 2026-12-14): a name may be short when it is clear, and an unclear
//! one says what it could be.
//! Domain: up to five repositories of the three hosts, from so few workspaces and names that they share
//! them; GitLab's nested groups, a workspace called like a host, a name that ends in `.git`'s letters;
//! asked for in another case. Held apart: a repository of this computer, whose name is a folder's; one
//! whose host is not known.
//! Reference: `means`, over the words themselves, written from the source.
//! Production path: `directory::Asked` and `directory::whole`, which `repos` and `clone` read every
//! name with and print every name with.
//! Prove it rejects: `a_name_without_its_host_would_fail`.

use murdock_core::config::RepoRef;
use murdock_core::forge::ProviderKind::{self, Bitbucket, GitHub, GitLab};
use murdock_core::forge::directory::{Asked, whole};
use proptest::prelude::*;

fn repo() -> impl Strategy<Value = RepoRef> {
    let host = prop::sample::select(vec![Bitbucket, GitHub, GitLab]);
    let workspace = prop::sample::select(vec!["acme", "team", "team/sub", "github"]);
    let name = prop::sample::select(vec!["api", "API-web", "sub", "digit"]);
    (host, workspace, name).prop_map(|(provider, workspace, repo)| RepoRef {
        provider: Some(provider),
        // Only GitLab's groups nest.
        workspace: if provider == GitLab { workspace } else { workspace.split('/').next().unwrap() }.into(),
        repo: repo.into(),
    })
}

/// Whether the words can mean `r`: each part said is its, read from the right, the case aside.
fn means(host: Option<ProviderKind>, words: &str, r: &RepoRef) -> bool {
    let all = format!("{}/{}", r.workspace, r.repo).to_lowercase();
    let words = words.to_lowercase();
    let said = if words.contains('/') { words == all } else { all.rsplit('/').next() == Some(&words) };
    said && host.is_none_or(|h| r.provider == Some(h))
}

fn met<'a>(asked: &Asked, all: &'a [RepoRef]) -> Vec<&'a RepoRef> {
    all.iter().filter(|r| asked.is(r)).collect()
}

/// Every printed name means its repository alone.
fn printed(all: &[RepoRef], name: impl Fn(&RepoRef) -> String) -> Result<(), String> {
    for r in all {
        let said = name(r);
        let got = met(&Asked::parse(&said).map_err(|e| e.to_string())?, all);
        if got != [r] {
            return Err(format!("{said} means {got:?}"));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2048, ..ProptestConfig::default() })]

    #[test]
    fn a_name_means_what_its_words_can_mean(
        all in prop::collection::vec(repo(), 1..6),
        at in any::<prop::sample::Index>(),
        (short, hosted, loud, address) in any::<(bool, bool, bool, bool)>(),
    ) {
        let mut all = all;
        let mut seen: Vec<RepoRef> = Vec::new();
        all.retain(|r| !seen.contains(r) && { seen.push(r.clone()); true });
        prop_assert_eq!(printed(&all, |r| whole(r, all.iter())), Ok(()));

        let r = &all[at.index(all.len())];
        let mut words = if short { r.repo.clone() } else { r.full_name() };
        if loud {
            words = words.to_uppercase();
        }
        let host = r.provider.filter(|_| hosted);
        let said = match host {
            Some(h) if address && !short => format!("https://{h}.com/{words}.git"),
            Some(h) => format!("{h}:{words}"),
            None => words.clone(),
        };
        let reference: Vec<&RepoRef> = all.iter().filter(|r| means(host, &words, r)).collect();
        prop_assert!(reference.contains(&r));
        prop_assert_eq!(met(&Asked::parse(&said).unwrap(), &all), reference, "{}", said);
    }
}

#[test]
fn a_name_without_its_host_would_fail() {
    let of = |provider| RepoRef { provider: Some(provider), workspace: "acme".into(), repo: "api".into() };
    let all = [of(GitHub), of(GitLab)];
    assert!(printed(&all, RepoRef::full_name).is_err());
    assert_eq!(printed(&all, |r| whole(r, all.iter())), Ok(()));
}
