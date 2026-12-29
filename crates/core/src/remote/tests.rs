use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use super::client::{self, Error, Remote};
use super::grants::{Grants, Scope};
use super::machine::Machine;
use super::server::{Daemon, Owned, Running};
use crate::forge::ProviderKind;
use crate::forge::fake::FakeForge;
use crate::git::Git;
use crate::now;

const SECRET: &str = "s3cr3t-forge-token-do-not-leak";

fn git(at: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(at).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

struct World {
    _tmp: tempfile::TempDir,
    owner_dir: std::path::PathBuf,
    client_dir: std::path::PathBuf,
    origin: std::path::PathBuf,
    checkout: std::path::PathBuf,
    daemon: Option<Running>,
}

impl World {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let origin = tmp.path().join("origin.git");
        let checkout = tmp.path().join("studio-checkout");
        std::fs::create_dir_all(&checkout).unwrap();
        git(tmp.path(), &["init", "-q", "--bare", "-b", "main", origin.to_str().unwrap()]);
        git(&checkout, &["init", "-q", "-b", "main"]);
        git(&checkout, &["config", "user.email", "t@example.com"]);
        git(&checkout, &["config", "user.name", "t"]);
        git(&checkout, &["config", "http.extraHeader", &format!("Authorization: Bearer {SECRET}")]);
        git(&checkout, &["remote", "add", "origin", origin.to_str().unwrap()]);
        git(
            &checkout,
            &["remote", "add", "upstream", &format!("https://x:{SECRET}@example.com/acme/widgets.git")],
        );
        git(&checkout, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git(&checkout, &["push", "-q", "origin", "main"]);
        git(&checkout, &["switch", "-q", "-c", "feat/x"]);
        std::fs::write(checkout.join("x.txt"), "x\n").unwrap();
        git(&checkout, &["add", "x.txt"]);
        git(&checkout, &["commit", "-q", "-m", "Add x"]);
        git(&checkout, &["switch", "-q", "main"]);
        let git_there = crate::git::journal::Recording::unkept(Git::open(&checkout).unwrap());
        crate::stack::track(&git_there, "feat/x", "main").unwrap();

        let owner_dir = tmp.path().join("studio-config");
        let client_dir = tmp.path().join("laptop-config");
        Machine::load_or_create(&owner_dir, Some("studio")).unwrap();
        Machine::load_or_create(&client_dir, Some("laptop")).unwrap();
        let owned = vec![Owned {
            id: "acme/widgets".into(),
            git: Git::open(&checkout).unwrap(),
            forge: Arc::new(FakeForge::new(ProviderKind::Bitbucket)),
            account: Some("work".into()),
        }];
        let daemon =
            Daemon::new(owner_dir.clone(), Box::new(owned)).spawn("127.0.0.1:0".parse().unwrap()).unwrap();
        World { _tmp: tmp, owner_dir, client_dir, origin, checkout, daemon: Some(daemon) }
    }

    fn url(&self) -> String {
        format!("http://{}", self.daemon.as_ref().unwrap().addr)
    }

    fn pair(&self, scope: Scope) -> Remote {
        let code = Grants::at(&self.owner_dir).issue_code(scope, 600, now()).unwrap();
        let me = Machine::load_or_create(&self.client_dir, None).unwrap();
        client::pair(&self.url(), &code, &me).unwrap()
    }
}

fn refused(r: Result<impl std::fmt::Debug, Error>) -> u16 {
    match r {
        Err(Error::Refused { status, .. }) => status,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// There is nobody to ask there, so the push says what it would put back and does not go.
#[test]
fn a_paired_machine_puts_nothing_back_that_was_taken_off() {
    let w = World::new();
    let actor = w.pair(Scope::Act);
    client::push(&actor, "acme/widgets", "feat/x").unwrap();
    let said = |r: Result<super::api::PushResponse, Error>| match r {
        Err(Error::Refused { status: 409, message }) => message,
        other => panic!("{other:?}"),
    };
    let head = git(&w.checkout, &["rev-parse", "feat/x"]);
    git(&w.origin, &["update-ref", "refs/heads/feat/x", "feat/x^"]);
    let why = said(client::push(&actor, "acme/widgets", "feat/x"));
    assert!(why.contains(&head[..12]) && why.contains("\"Add x\""), "{why}");
    git(&w.origin, &["update-ref", "-d", "refs/heads/feat/x"]);
    let why = said(client::push(&actor, "acme/widgets", "feat/x"));
    assert!(why.contains("somebody deleted feat/x on origin"), "{why}");
    assert_eq!(git(&w.origin, &["for-each-ref", "--format=%(refname)", "refs/heads"]), "refs/heads/main");
}

#[test]
fn a_paired_machine_reads_live_and_its_push_runs_on_the_owner() {
    let w = World::new();
    let reader = w.pair(Scope::Read);
    assert_eq!(reader.name, "studio");

    let repos = client::repos(&reader).unwrap();
    assert_eq!(repos.machine.name, "studio");
    let repo = &repos.repos[0];
    assert_eq!(repo.id, "acme/widgets");
    assert_eq!(repo.error, None);
    assert!(repo.in_flight.iter().any(|r| r.branch == "feat/x"), "{:?}", repo.in_flight);
    assert_eq!(repo.local_prs.iter().map(|l| l.branch.as_str()).collect::<Vec<_>>(), ["feat/x"]);

    std::fs::write(w.checkout.join("y.txt"), "y\n").unwrap();
    git(&w.checkout, &["switch", "-q", "feat/x"]);
    git(&w.checkout, &["add", "y.txt"]);
    git(&w.checkout, &["commit", "-q", "-m", "Add y"]);
    git(&w.checkout, &["switch", "-q", "main"]);
    let again = client::repos(&reader).unwrap();
    assert_eq!(again.repos[0].local_prs[0].commits, 2);

    assert_eq!(refused(client::push(&reader, "acme/widgets", "feat/x")), 403);

    let actor = w.pair(Scope::Act);
    let pushed = client::push(&actor, "acme/widgets", "feat/x").unwrap();
    assert_eq!(pushed.machine.name, "studio");
    assert_eq!(Path::new(&pushed.checkout).canonicalize().unwrap(), w.checkout.canonicalize().unwrap());
    let head = git(&w.checkout, &["rev-parse", "feat/x"]);
    assert_eq!(git(&w.origin, &["rev-parse", "refs/heads/feat/x"]), head, "origin has the owner's head");

    assert_eq!(refused(client::push(&actor, "acme/other", "feat/x")), 404);
    assert_eq!(refused(client::push(&actor, "acme/widgets", "nope")), 404);
    assert_eq!(refused(client::push(&actor, "acme/widgets", "--delete")), 404);
}

#[test]
fn missing_unknown_and_revoked_tokens_are_refused() {
    let w = World::new();
    let r = w.pair(Scope::Act);
    let anon = Remote { token: String::new(), ..r.clone() };
    assert_eq!(refused(client::repos(&anon)), 401);
    let forged = Remote { token: "ggt_0000".into(), ..r.clone() };
    assert_eq!(refused(client::repos(&forged)), 401);

    let grant = Grants::at(&w.owner_dir).list().unwrap().pop().unwrap();
    Grants::at(&w.owner_dir).revoke(&grant.id, now()).unwrap();
    assert_eq!(refused(client::repos(&r)), 403);
    assert_eq!(refused(client::push(&r, "acme/widgets", "feat/x")), 403);
    assert!(git(&w.origin, &["branch", "--list", "feat/x"]).is_empty(), "nothing was pushed");

    let me = Machine::load_or_create(&w.client_dir, None).unwrap();
    assert_eq!(refused(client::pair(&w.url(), "ggp_made_up", &me)), 401);
}

#[test]
fn no_answer_carries_a_credential() {
    let w = World::new();
    let r = w.pair(Scope::Act);
    let grants = Grants::at(&w.owner_dir).list().unwrap();
    let daemon = Daemon::new(w.owner_dir.clone(), Box::new(Vec::<Owned>::new()));
    let auth = |path: &str, method: &str, body: &str| super::http::Request {
        method: method.into(),
        path: path.into(),
        bearer: Some(r.token.clone()),
        body: body.as_bytes().to_vec(),
        range: None,
        gzip: false,
        from_page: false,
    };
    let mut bodies = vec![
        client::probe(&w.url()).map(|m| serde_json::to_string(&m).unwrap()).unwrap(),
        serde_json::to_string(&client::repos(&r).unwrap()).unwrap(),
        serde_json::to_string(&client::push(&r, "acme/widgets", "feat/x").unwrap()).unwrap(),
    ];
    bodies.push(daemon.handle(&auth("/v1/repos", "GET", "")).body);
    bodies.push(daemon.handle(&auth("/v1/push", "POST", r#"{"repo":"x","branch":"y"}"#)).body);
    for body in &bodies {
        assert!(!body.contains(SECRET), "a forge credential left the owner: {body}");
        assert!(!body.contains(&r.token), "a bearer token was echoed: {body}");
        for g in &grants {
            assert!(!body.contains(&g.hash), "a grant hash left the owner: {body}");
        }
    }
}

#[test]
fn a_machine_that_does_not_answer_is_unavailable() {
    let mut w = World::new();
    let r = w.pair(Scope::Read);
    assert!(client::repos(&r).is_ok());
    w.daemon.take();
    match client::repos(&r) {
        Err(Error::Unavailable(_)) => {}
        other => panic!("expected unavailable, got {other:?}"),
    }
}

#[test]
fn usage_is_read_from_every_paired_machine_and_kept_through_a_machine_that_sleeps() {
    let mut w = World::new();
    let common = Git::open(&w.checkout).unwrap().git_common_dir().to_path_buf();
    crate::usage::record(
        &common,
        crate::usage::Event::Flow {
            flow: "push".into(),
            target: "feat/x".into(),
            outcome: "ok".into(),
            ms: 40,
        },
    );
    let remote = w.pair(Scope::Read);
    client::Remotes::at(&w.client_dir).put(remote.clone()).unwrap();

    let report = client::usage(&remote).unwrap();
    assert_eq!(report.machine.name, "studio");
    assert_eq!(report.repos.len(), 1);
    assert_eq!(
        report.repos[0].stats.flows.get("push"),
        Some(&crate::usage::Runs { ended: 1, unfinished: 0 })
    );

    let here = super::usage::here(&w.client_dir, &[]).unwrap();
    let all = super::usage::sync(&w.client_dir, here).unwrap();
    assert_eq!(
        all.iter().map(|m| (m.name.as_str(), m.here)).collect::<Vec<_>>(),
        [("laptop", true), ("studio", false)]
    );
    assert_eq!(all[1].total().flows_total(), crate::usage::Runs { ended: 1, unfinished: 0 });
    assert!(all[1].error.is_none());

    w.daemon.take();
    let here = super::usage::here(&w.client_dir, &[]).unwrap();
    let all = super::usage::sync(&w.client_dir, here).unwrap();
    assert!(all[1].error.as_deref().is_some_and(|e| e.starts_with("unavailable")), "{:?}", all[1].error);
}

#[test]
fn a_client_of_another_version_hears_which_side_to_update() {
    let w = World::new();
    let code = Grants::at(&w.owner_dir).issue_code(Scope::Read, 600, now()).unwrap();
    let ask = |path: &str| {
        let mut said =
            ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).build())
                .post(format!("{}{path}", w.url()))
                .send_json(serde_json::json!({ "code": code, "client": { "id": "p", "name": "phone" } }))
                .unwrap();
        (said.status().as_u16(), said.body_mut().read_to_string().unwrap())
    };
    let (status, said) = ask("/v2/pair");
    assert_eq!(status, 426);
    assert!(said.contains("studio runs"), "{said}");
    let (status, said) = ask("/v1/teleport");
    assert_eq!(status, 404);
    assert!(said.contains("the older of the two"), "{said}");
    assert_eq!(ask("/v1/pair").0, 200);
}
