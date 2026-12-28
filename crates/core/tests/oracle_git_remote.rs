//! Law: a remote url names the repository its host keeps, or nothing (`git::parse_remote`).
//!
//! Source: `docs/oracle.md` 2026-12-05 (Decided) — `owner/repo` from any common url shape, the
//! provider when the host reveals it; a remote on this disk (`file://`, a path) and a layout no
//! supported host uses (Azure's `_git`) name no hosted repository, so the scan reads them as local
//! rather than guess one on the configured host; `forge/gitlab.rs` — a GitLab workspace is the
//! whole namespace path, nested groups included.
//! Domain: scp, `ssh://` (with a port), `https://` (with a user) forms; `.git` and a trailing
//! `/`; one to three owner segments, a `_` leading a name; Bitbucket, GitHub, GitLab, a
//! self-hosted GitLab and an ssh alias; `file://` urls with and without `localhost`, plain
//! paths with a `:` in them, an empty segment, and Azure's `_git` layout.
//! Reference: `expected` below builds the answer from the parts the url was made of.
//! Production path: `murdock_core::git::remote_address`, read by `reach map`, and
//! `murdock_core::git::parse_remote`, read by the checkout scan and
//! `Git::repository` for every repository Murdock opens.
//! Prove it rejects: `the_reference_tells_a_wrong_answer_apart`.

mod oracle;

use murdock_core::config::RepoRef;
use murdock_core::forge::ProviderKind;
use murdock_core::git::{parse_remote, remote_address};
use proptest::prelude::*;

#[derive(Debug, Clone, Copy)]
enum Host {
    Bitbucket,
    GitHub,
    GitLab,
    SelfHostedGitLab,
    Alias,
}

impl Host {
    fn name(self) -> &'static str {
        match self {
            Host::Bitbucket => "bitbucket.org",
            Host::GitHub => "github.com",
            Host::GitLab => "gitlab.com",
            Host::SelfHostedGitLab => "gitlab.example.com",
            Host::Alias => "work-alias",
        }
    }
    fn provider(self) -> Option<ProviderKind> {
        match self {
            Host::Bitbucket => Some(ProviderKind::Bitbucket),
            Host::GitHub => Some(ProviderKind::GitHub),
            Host::GitLab | Host::SelfHostedGitLab => Some(ProviderKind::GitLab),
            Host::Alias => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Form {
    Scp,
    Ssh,
    SshPort,
    Https,
    HttpsUser,
}

#[derive(Debug, Clone)]
struct Remote {
    host: Host,
    form: Form,
    owner: Vec<String>,
    repo: String,
    dot_git: bool,
    slash: bool,
}

impl Remote {
    fn url(&self) -> String {
        let path =
            format!("{}/{}{}", self.owner.join("/"), self.repo, if self.dot_git { ".git" } else { "" });
        let h = self.host.name();
        let url = match self.form {
            Form::Scp => format!("git@{h}:{path}"),
            Form::Ssh => format!("ssh://git@{h}/{path}"),
            Form::SshPort => format!("ssh://git@{h}:2222/{path}"),
            Form::Https => format!("https://{h}/{path}"),
            Form::HttpsUser => format!("https://someone@{h}/{path}"),
        };
        if self.slash { url + "/" } else { url }
    }
}

fn segment() -> impl Strategy<Value = String> {
    "_?[a-z][a-z0-9-]{0,7}"
}

fn remote() -> impl Strategy<Value = Remote> {
    (
        prop_oneof![
            Just(Host::Bitbucket),
            Just(Host::GitHub),
            Just(Host::GitLab),
            Just(Host::SelfHostedGitLab),
            Just(Host::Alias)
        ],
        prop_oneof![
            Just(Form::Scp),
            Just(Form::Ssh),
            Just(Form::SshPort),
            Just(Form::Https),
            Just(Form::HttpsUser)
        ],
        prop::collection::vec(segment(), 1..=3),
        segment(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(host, form, owner, repo, dot_git, slash)| Remote {
            host,
            form,
            owner,
            repo,
            dot_git,
            slash,
        })
}

/// The repository the url was made from: the whole owner path where the host keeps groups in
/// groups (GitLab), one owner where it does not; more segments than the host has is no
/// repository of it.
fn expected(r: &Remote) -> Option<RepoRef> {
    let nests = matches!(r.host.provider(), Some(ProviderKind::GitLab));
    if r.owner.len() > 1 && !nests {
        return None;
    }
    Some(RepoRef { provider: r.host.provider(), workspace: r.owner.join("/"), repo: r.repo.clone() })
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_hosted_remote_names_the_repository_it_was_made_from(r in remote()) {
        prop_assert_eq!(parse_remote(&r.url()), expected(&r), "{}", r.url());
    }

    #[test]
    fn every_spelling_of_one_remote_names_one_repository(r in remote()) {
        let answers: Vec<_> = [Form::Scp, Form::Ssh, Form::SshPort, Form::Https, Form::HttpsUser]
            .into_iter()
            .map(|form| parse_remote(&Remote { form, ..r.clone() }.url()))
            .collect();
        prop_assert!(answers.windows(2).all(|w| w[0] == w[1]), "{answers:?}");
    }

    #[test]
    fn a_remote_on_this_disk_names_no_hosted_repository(
        dirs in prop::collection::vec(segment(), 1..=4),
        form in 0..4u8,
    ) {
        let path = format!("/{}", dirs.join("/"));
        let url = match form {
            0 => path,
            1 => format!("file://{path}"),
            2 => format!("file://localhost{path}"),
            // A colon in a directory name is not an scp host.
            _ => format!("{path}:v2/{}", dirs[0]),
        };
        prop_assert_eq!(parse_remote(&url), None, "{}", url);
        prop_assert_eq!(remote_address(&url), None, "{}", url);
    }

    #[test]
    fn an_empty_segment_names_nothing(r in remote(), at in any::<prop::sample::Index>()) {
        let mut r = r;
        // Inside the path: a leading `/` is how scp writes an absolute path, and is the same
        // repository.
        let i = 1 + at.index(r.owner.len());
        r.owner.insert(i, String::new());
        prop_assert_eq!(parse_remote(&r.url()), None, "{}", r.url());
    }

    /// What is written down for others (`reach map`): the host and the path, and never who asked.
    #[test]
    fn an_address_is_one_for_every_spelling_and_holds_no_secret(
        r in remote(), port in any::<bool>(), user in "[A-Z]{4,8}",
        secret in "[A-Z0-9:/?#@%=]{6,20}", query in any::<bool>(),
    ) {
        let path = format!("{}/{}", r.owner.join("/"), r.repo);
        let right = Some(format!("{}/{path}", r.host.name()));
        prop_assert_eq!(remote_address(&r.url()), right.clone(), "{}", r.url());
        let h = r.host.name();
        let port = if port { ":8443" } else { "" };
        let query = if query { format!("?token={secret}") } else { String::new() };
        let url = format!("https://{user}:{secret}@{h}{port}/{path}.git{query}");
        let said = remote_address(&url);
        prop_assert!(said.is_none() || said == right, "{url} says {said:?}");
        let plain = !secret.contains(['/', '?', '#', '@']) && query.is_empty();
        prop_assert!(!plain || said.is_some(), "{url} is refused");
    }

    #[test]
    fn a_layout_no_supported_host_uses_names_nothing(
        org in segment(), project in segment(), repo in segment(),
    ) {
        let url = format!("https://dev.azure.com/{org}/{project}/_git/{repo}");
        prop_assert_eq!(parse_remote(&url), None, "{}", url);
    }
}

#[test]
fn the_reference_tells_a_wrong_answer_apart() {
    let r = Remote {
        host: Host::GitLab,
        form: Form::Scp,
        owner: vec!["grp".into(), "sub".into()],
        repo: "proj".into(),
        dot_git: true,
        slash: false,
    };
    let right = expected(&r).unwrap();
    assert_eq!(right.workspace, "grp/sub");
    assert_ne!(Some(RepoRef { workspace: "sub".into(), ..right.clone() }), expected(&r));
    let github = Remote { host: Host::GitHub, ..r };
    assert_eq!(expected(&github), None, "GitHub keeps no group in a group");
}
