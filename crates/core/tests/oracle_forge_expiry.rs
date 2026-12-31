//! Law: an action may be refused while the same token still works. Only a refused token expires.
//! Source: docs/permissions.md and docs/ui-flow.md, "An expired token".
//! Domain: the three adapters' write methods, every non-baseline action at the latch, 401 and 403.
//! Reference: the fake host independently answers the write and a fresh account read.
//! Production path: the HTTP clients, then expiry::through_as as called by Cached::host.
//! Prove it rejects: the same write refusal with opposite account answers must give opposite results.

mod oracle;
use murdock_bitbucket::testing::{route, route_then, serve};
use murdock_core::config::RepoRef;
use murdock_core::forge::{
    CommentOn, ErrorKind, Forge, MergeRequest, Posting, ProviderKind, access::Action, bitbucket::Bitbucket,
    expiry, github::GitHub, gitlab::GitLab,
};
use proptest::prelude::*;

fn client(kind: ProviderKind, base: &str) -> Box<dyn Forge> {
    let repo = RepoRef { provider: Some(kind), workspace: "w".into(), repo: "r".into() };
    match kind {
        ProviderKind::Bitbucket => Box::new(Bitbucket::with_base_url(base, repo, "a@example.com", "test")),
        ProviderKind::GitHub => Box::new(GitHub::with_base_url(base, base, repo, "test")),
        ProviderKind::GitLab => Box::new(GitLab::with_base_url(base, base, repo, "test")),
        _ => unreachable!(),
    }
}

const USER: &str = r#"{"username":"a","login":"a","id":1,"uuid":"a","display_name":"a"}"#;

fn refusal(kind: ProviderKind, verb: usize, status: u16, account: u16, message: &str) -> anyhow::Error {
    let (post, edit, method) = match kind {
        ProviderKind::Bitbucket => (
            "/repositories/w/r/pullrequests/7/comments",
            "/repositories/w/r/pullrequests/7/comments/5",
            "PUT",
        ),
        ProviderKind::GitHub => ("/repos/w/r/issues/7/comments", "/repos/w/r/pulls/comments/5", "PATCH"),
        ProviderKind::GitLab => {
            ("/projects/w%2Fr/merge_requests/7/notes", "/projects/w%2Fr/merge_requests/7/notes/5", "PUT")
        }
        _ => unreachable!(),
    };
    let (method, path) = [("POST", post), (method, edit), ("DELETE", edit)][verb];
    let server = serve(|_| {
        vec![
            route(method, path, status, serde_json::json!({"message":message}).to_string()),
            route("GET", "/user", account, USER),
            // GitHub is asked first which pull request the comment is on.
            route("GET", "/repos/w/r/pulls/comments/5", 200, r#"{"pull_request_url":"/repos/w/r/pulls/7"}"#),
        ]
    });
    let forge = client(kind, &server.base);
    let error = match verb {
        0 => forge.comment(Posting::for_a_test(), 7, "hello", &CommentOn::Change).unwrap_err(),
        1 => forge.update_comment(7, 5, "hello").unwrap_err(),
        _ => forge.delete_comment(7, 5).unwrap_err(),
    };
    assert_eq!(server.find_all(method, path).len(), 1);
    assert!(ErrorKind::refused(&error), "{error:#}");
    error
}

// Paths outside ordinary JSON comments: a merge returning a poll handle, a PUT and multipart.
#[test]
fn the_other_write_paths_also_check_the_account_once() {
    for (kind, method, path) in [
        (ProviderKind::Bitbucket, "POST", "/repositories/w/r/pullrequests/7/merge"),
        (ProviderKind::GitHub, "PUT", "/repos/w/r/pulls/7/merge"),
        (ProviderKind::GitLab, "POST", "/projects/w%2Fr/uploads"),
    ] {
        let server = serve(|_| {
            vec![
                route("GET", "/repos/w/r/pulls/7", 200, "{}"),
                route(method, path, 401, "{}"),
                route("GET", "/user", 200, USER),
            ]
        });
        let forge = client(kind, &server.base);
        let err = if kind == ProviderKind::GitLab {
            let file = tempfile::NamedTempFile::new().unwrap();
            forge.upload_picture(file.path()).unwrap_err()
        } else {
            forge.merge(7, &MergeRequest::default()).unwrap_err()
        };
        assert_eq!(server.find_all(method, path).len(), 1);
        assert_eq!(server.find_all("GET", "/user").len(), 1);
        assert!(ErrorKind::refused(&err) && !ErrorKind::of(&err).is_credentials(), "{err:#}");
    }
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]
    #[test]
    fn only_a_rejected_account_is_auth(i in 0..3usize, verb in 0..3usize, account in prop::sample::select(vec![200u16,401,403,500])) {
        let error = refusal(ProviderKind::ALL[i], verb, 401, account, "Unauthorized");
        prop_assert_eq!(ErrorKind::of(&error) == ErrorKind::Auth, account == 401);
    }
}

#[test]
fn an_old_account_answer_cannot_vouch_for_a_token_today() {
    let server = serve(|_| {
        vec![
            route("POST", "/projects/w%2Fr/merge_requests/7/approve", 401, "{}"),
            route_then("GET", "/user", &[(200, USER), (401, "{}")]),
        ]
    });
    let forge = client(ProviderKind::GitLab, &server.base);
    assert!(forge.me().is_some());
    assert_eq!(ErrorKind::of(&forge.approve(7, "abc").unwrap_err()), ErrorKind::Auth);
}

// Both the permission ledger and the expiry latch persist across processes. Give this test its own home.
#[test]
fn every_action_keeps_the_connection_when_only_it_is_refused() {
    const CHILD: &str = "ORACLE_EXPIRY_HOME";
    if std::env::var_os(CHILD).is_none() {
        let home = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(murdock_core::brand::program().unwrap())
            .env("HOME", home.path())
            .env(CHILD, home.path())
            .args(["--exact", "every_action_keeps_the_connection_when_only_it_is_refused"])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    assert_eq!(std::env::var_os(CHILD), std::env::var_os("HOME"));
    for kind in ProviderKind::ALL {
        for action in Action::all().filter(|a| !a.is_baseline()) {
            for (status, account, message) in [
                (403, 200, "no permission"),
                (403, 200, "API rate limit exceeded"),
                (401, 200, "Unauthorized"),
                (401, 401, "Unauthorized"),
            ] {
                let key = format!("{kind}-{action:?}-{status}-{account}-{message}");
                let result: anyhow::Result<()> =
                    expiry::through_as(Some(&key), Some("w/r"), Some(action), || {
                        Err(refusal(kind, 2, status, account, message))
                    });
                assert!(result.is_err());
                assert_eq!(expiry::guard(Some(&key)).is_err(), account == 401, "{key}");
            }
        }
    }
}

#[test]
fn a_rate_limit_is_neither_a_scope_nor_an_expired_token() {
    let e = refusal(ProviderKind::GitHub, 2, 403, 200, "API rate limit exceeded");
    assert!(!ErrorKind::of(&e).is_credentials());
    assert!(
        murdock_core::forge::access::read_refusal(&e, murdock_core::forge::access::Action::Approve).is_none()
    );
}
