//! The repository's own list of default reviewers, which counts only where the host has none or may not say.

use murdock_core::config::{Config, DefaultReviewer, PickedRepo, RepoRef};
use murdock_core::forge::ProviderKind;
use murdock_core::forge::fake::FakeForge;
use murdock_core::stack::asked::{self, By};

#[test]
fn the_repositorys_own_list_is_for_a_host_that_has_none_or_will_not_say() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary, before anything reads the environment.
    unsafe { std::env::set_var("HOME", home.path()) };
    let repo = RepoRef { provider: Some(ProviderKind::Bitbucket), workspace: "a".into(), repo: "b".into() };
    Config::pick_repo(&PickedRepo::of(repo.clone())).unwrap();
    let set = ["me", "t2"].map(|id| DefaultReviewer { id: id.into(), name: id.into() });
    Config::write_repo_reviewers(&repo, &set).unwrap();
    let asks = |default: &str, fails: bool| {
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        forge.asks_by_default(default);
        if fails {
            forge.refuse_next("default_reviewers", 1, "no access");
        }
        let to_ask = asked::by_default(&repo, &forge);
        (to_ask.names(), to_ask.by)
    };
    assert_eq!(asks("", false), ("t2".into(), By::Setting), "nobody asks themselves");
    assert_eq!(asks("Teammate One", true), ("t2".into(), By::Setting));
    assert_eq!(asks("Teammate One", false), ("Teammate One".into(), By::Host));
    assert_eq!(asks("me", false), (String::new(), By::Host));

    Config::write_repo_reviewers(&repo, &[]).unwrap();
    assert_eq!(asks("", false), (String::new(), By::Nobody));
}
