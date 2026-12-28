//! A repository with no host whose clone gains an origin is promoted, and whose it is then is worked
//! out for its host: the connection whose root held it, on another host, is not kept.

use murdock_core::config::{Config, PickedRepo, RepoRef};
use murdock_core::forge::ProviderKind;
use murdock_core::secrets;

fn git(dir: &std::path::Path, args: &[&str]) {
    let ok = std::process::Command::new("git").args(args).current_dir(dir).status().unwrap().success();
    assert!(ok, "git {args:?}");
}

#[test]
fn a_promoted_repository_is_bound_for_its_new_host() {
    let home = tempfile::tempdir().unwrap().keep();
    // SAFETY: the only test in this binary, before anything reads the environment.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var(murdock_core::forge::registry::FORGE_ENV, "fake");
    }
    std::env::set_current_dir(&home).unwrap();
    let clone = home.join("src/x");
    std::fs::create_dir_all(&clone).unwrap();
    git(&clone, &["init", "-q"]);
    let path = murdock_core::config::default_path().unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let roots = |r: &str| home.join(r).display().to_string();
    std::fs::write(
        &path,
        format!(
            "[[connections]]\nname = \"bb\"\nprovider = \"bitbucket\"\nemail = \"e\"\nroot = \"{}\"\n\
             [[connections]]\nname = \"gh\"\nprovider = \"github\"\nroot = \"{}\"\n",
            roots("src"),
            roots("elsewhere")
        ),
    )
    .unwrap();
    for id in ["bb", "gh"] {
        secrets::set(&secrets::forge_account(id), "t").unwrap();
    }
    let local = RepoRef::local(&clone.join(".git"));
    Config::pick_repo(&PickedRepo {
        connection: Some("bb".into()),
        path: Some(clone.clone()),
        ..PickedRepo::of(local)
    })
    .unwrap();

    git(&clone, &["remote", "add", "origin", "git@github.com:acme/x.git"]);
    murdock_core::session::connect_all().unwrap();

    let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let github = RepoRef { provider: Some(ProviderKind::GitHub), workspace: "acme".into(), repo: "x".into() };
    let entry = cfg.picked(&github).expect("promoted to its host");
    assert_eq!(entry.connection.as_deref(), Some("gh"), "{cfg:?}");
    assert!(cfg.repos.iter().all(|p| !p.repo.is_local()), "the entry with no host is gone");
}
