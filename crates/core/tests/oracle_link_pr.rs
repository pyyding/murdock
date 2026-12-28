//! Law: a pull request's link is read back as the same repository and the same pull request or branch; what git lets no
//! branch be called, and any other text, is no such link, and nothing makes reading one panic.
//!
//! Source: decided 2026-12-28 (links an agent can write, also of local pull requests), and `git check-ref-format`.
//! Domain: hosts with and without a dot, names with every mark a host allows, nested GitLab groups, folders with any
//! character, branches with slashes, `#`, `%`, quotes and other scripts; and texts put together of a link's own parts.
//! Held apart: a branch called `@`, which git takes and then reads as HEAD, so no link names it.
//! Reference: git itself for what may be a branch; the form as it is written in `docs/ui-flow.md` for the rest.
//! Production path: `Place::url`, behind `link` and Copy the link, and `link::parse`, behind every link that is opened.
//! Prove it rejects: `git_and_the_link_agree_on_what_a_branch_may_be`, `what_is_no_link`.

mod oracle;

use std::path::Path;

use murdock_core::brand::LINK;
use murdock_core::config::RepoRef;
use murdock_core::forge::ProviderKind;
use murdock_core::link::{Link, Place, Which, parse};
use proptest::prelude::*;

fn hosted() -> impl Strategy<Value = Place> {
    let host =
        prop::sample::select(vec!["bitbucket.org", "github.com", "gitlab.com", "git.acme-9.dev", "gitlab"]);
    let name = "[A-Za-z0-9_][A-Za-z0-9_.~-]{0,6}|pull|12|local|pr";
    (host, prop::collection::vec(name, 2..5)).prop_map(|(host, mut names)| {
        let repo = names.pop().unwrap();
        let provider = ProviderKind::from_host(host);
        Place::on(host, RepoRef { provider, workspace: names.join("/"), repo })
    })
}

fn local() -> impl Strategy<Value = Place> {
    prop::collection::vec("[^/\\x00-\\x1f\\x7f-\\u{9f}]{1,8}", 1..5)
        .prop_filter("a folder's own name", |all| all.iter().all(|p| p != "." && p != ".."))
        .prop_map(|all| Place::local(RepoRef::local_named(Path::new(&format!("/{}/.git", all.join("/"))))))
}

fn branch() -> impl Strategy<Value = String> {
    let part = prop::sample::select(vec![
        "feat", "a#b", "50%", "%2F", "%", "ü", "修复", "it's", "(x)", "[", "a&b=c", "12", "+", "🎉", "a.b",
        "\"", "x@y",
    ]);
    let part = part.prop_filter("git's own rule", |p| !p.contains('['));
    prop::collection::vec(prop::collection::vec(part, 1..3).prop_map(|p| p.concat()), 1..4)
        .prop_map(|p| p.join("/"))
}

fn git_takes(name: &str) -> bool {
    let ran =
        std::process::Command::new("git").args(["check-ref-format", "--branch", name]).output().unwrap();
    ran.status.success() && ran.stdout.strip_suffix(b"\n") == Some(name.as_bytes())
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_link_comes_back_as_what_it_was_made_of(
        hosted in hosted(), local in local(), branch in branch(), id in 1u64..
    ) {
        for (at, which) in [
            (&hosted, Which::Number(id)),
            (&hosted, Which::Branch(branch.clone())),
            (&local, Which::Branch(branch.clone())),
        ] {
            let url = at.url(&which);
            prop_assert_eq!(parse(&url).unwrap(), Link::Pr { at: at.clone(), which }, "{}", url);
            let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~/:%".contains(&b);
            prop_assert!(url.bytes().all(plain), "a chat would cut it: {}", url);
        }
    }

    /// Whatever is taken says it again in a link that means the same, and holds nothing that a path, a ref or a host
    /// could not be.
    #[test]
    fn other_text_is_no_link_and_never_panics(
        parts in prop::collection::vec(prop::sample::select(vec![
            "github.com", "local", "acme", "webapp", "12", "0", "012", "+1", ":", "/", "/", "/", "..", ".", "%", "%2F",
            "%2e%2e", "%00", "%0a", "%ff", "%3A", "-x", "--upload-pack=x", "é", " ", "?", "#", "@{", "~1", "^", "\\",
            "feat", ".lock", "18446744073709551616", "$(id)", "user@",
        ]), 0..12),
        noise in ".{0,24}",
    ) {
        for text in [format!("{LINK}pr/{}", parts.concat()), format!("{LINK}{noise}"), format!("{LINK}pr{noise}"), noise] {
            let Ok(Link::Pr { at, which }) = parse(&text) else { continue };
            prop_assert_eq!(parse(&at.url(&which)).unwrap(), Link::Pr { at: at.clone(), which: which.clone() });
            if let Which::Branch(name) = &which {
                prop_assert!(git_takes(name), "{:?} in {:?}", name, text);
            }
            let repo = &at.repo;
            let named = if repo.is_local() { &repo.workspace[1..] } else { &format!("{}/{}", repo.workspace, repo.repo) };
            for part in named.split('/') {
                let odd = part.is_empty() || part == "." || part == ".." || part.contains(char::is_control);
                prop_assert!(!odd, "{:?} in {:?}", part, text);
            }
            prop_assert!(!at.host().starts_with('-') && !at.host().contains(['@', '/', ':', '%']), "{}", text);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 400, ..oracle::config() })]

    /// Both ways: a branch git takes is never refused either.
    #[test]
    fn git_and_the_link_agree_on_what_a_branch_may_be(
        parts in prop::collection::vec(prop::sample::select(vec![
            "a", "a", "/", ".", "..", ".lock", "@", "{", "~", "^", ":", "?", "*", "[", "\\", " ", "-", "\u{7f}", "\u{1}",
            "\u{85}", "é", "#", "%", "HEAD", "]",
        ]), 1..6),
    ) {
        let name = parts.concat();
        let at = Place::on("github.com", RepoRef { provider: Some(ProviderKind::GitHub), workspace: "a".into(), repo: "b".into() });
        let which = Which::Branch(name.clone());
        let read = parse(&at.url(&which)).is_ok_and(|link| link == Link::Pr { at, which });
        prop_assert_eq!(read, name != "@" && git_takes(&name), "{:?}", name);
    }
}

#[test]
fn what_is_no_link() {
    let long = format!("github.com/acme/webapp:{}", "a".repeat(9000));
    for text in [
        "",
        "12",
        "github.com/webapp/12",
        "github.com/acme/webapp",
        "github.com/acme/webapp/0",
        "github.com/acme/webapp/012",
        "github.com/acme/webapp/+1",
        "github.com/acme/webapp/12?x=1",
        "github.com/acme/webapp/12#overview",
        "github.com/acme/webapp/12/",
        "github.com/acme/../webapp/12",
        "github.com/ac%2Fme/webapp/12",
        "github.com/acme/webapp:",
        "github.com/acme/webapp:-f",
        "github.com/acme/webapp:a..b",
        "github.com/acme/webapp:a%0ab",
        "github.com/acme/webapp:%ff",
        "github.com/acme/webapp:100%",
        "me@github.com/acme/webapp/12",
        "github.com:22/acme/webapp/12",
        "local/home/me/app/.git",
        "local/home/../app/.git:x",
        "local/home/%2e%2e/app:x",
        "local:x",
        "-x.com/acme/webapp/12",
        &long,
    ] {
        assert!(parse(&format!("{LINK}pr/{text}")).is_err(), "{text}");
    }
}

/// The window reads 8192 bytes of a link: what was cut there names another branch, and is no link.
#[test]
fn a_link_that_was_cut_is_no_link() {
    let at = Place::on(
        "github.com",
        RepoRef { provider: Some(ProviderKind::GitHub), workspace: "a".into(), repo: "b".into() },
    );
    let whole = at.url(&Which::Branch("x".repeat(9000)));
    assert!(parse(&whole[..8192]).is_err());
    assert!(parse(&whole[..8191]).is_ok());
}
