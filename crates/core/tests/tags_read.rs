//! Origin's tags are read into refs of our own: the person's are theirs, whatever their git is told to do with tags.

use murdock_core::brand::TAG_REFS;
use murdock_core::forge::kept::Merged;
use murdock_core::forge::{Forge as _, PrState, ProviderKind, PullRequest, fake::FakeForge};
use murdock_core::git::Git;
use murdock_core::session::Session;
use murdock_core::session::tags::{Other, Tags};

mod support;
use support::*;

fn names(git: &Git) -> Vec<(String, String)> {
    git.tags().unwrap().into_iter().map(|t| (t.name, t.commit)).collect()
}

#[test]
fn the_tags_of_origin_never_reach_refs_tags() {
    let (dir, work, git) = repo();
    let origin = dir.path().join("origin.git");
    let first = sh(&work, &["rev-parse", "HEAD"]);
    commit(&work, "b.txt", "two\n", "two");
    let second = sh(&work, &["rev-parse", "HEAD"]);
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["tag", "mine"]);
    sh(&work, &["tag", "moved"]);
    sh(&origin, &["tag", "moved", &first]);
    sh(&origin, &["tag", "-a", "v1", "-m", "One", "-m", "All of it.", &second]);
    sh(&origin, &["tag", "goes"]);
    // All of what a person may have told git to do with tags.
    sh(&work, &["config", "fetch.pruneTags", "true"]);
    sh(&work, &["config", "fetch.prune", "true"]);
    sh(&work, &["config", "remote.origin.tagOpt", "--tags"]);
    let theirs = sh(&work, &["for-each-ref", "refs/tags", "refs/remotes"]);

    git.fetch_tags().unwrap();
    assert_eq!(sh(&work, &["for-each-ref", "refs/tags", "refs/remotes"]), theirs);
    assert!(!work.join(".git/FETCH_HEAD").exists(), "a fetch of tags is no news of branches");
    let mut found = names(&git);
    found.sort();
    let is = |name: &str, at: &str| (name.to_string(), at.to_string());
    assert_eq!(found, [is("goes", &second), is("mine", &second), is("moved", &first), is("v1", &second)]);
    let v1 = git.tags().unwrap().into_iter().find(|t| t.name == "v1").unwrap();
    let said = git.tagged(&v1).unwrap().unwrap();
    assert_eq!((said.by.as_deref(), said.message.as_str()), (Some("t"), "One\n\nAll of it."));
    assert_eq!(git.tags_holding(&first).unwrap().len(), 4);
    assert_eq!(git.tags_holding(&second).unwrap().len(), 3);

    sh(&origin, &["tag", "-d", "goes"]);
    sh(&origin, &["tag", "-f", "moved", &second]);
    git.fetch_tags().unwrap();
    assert_eq!(sh(&work, &["for-each-ref", "refs/tags", "refs/remotes"]), theirs);
    assert!(names(&git).contains(&is("moved", &second)), "where it is now");
    assert!(!names(&git).iter().any(|(name, _)| name == "goes"));
}

#[test]
fn a_tag_of_a_tag_names_the_commit_and_one_of_a_folder_is_none() {
    let (_dir, work, git) = repo();
    let at = sh(&work, &["rev-parse", "HEAD"]);
    for words in [["inner", "HEAD"], ["middle", "inner"], ["outer", "middle"], ["folder", "HEAD^{tree}"]] {
        sh(&work, &["tag", "-a", "-m", "said", words[0], words[1]]);
    }
    let found = names(&git);
    assert_eq!(found.len(), 3);
    assert!(found.iter().all(|(_, commit)| *commit == at), "{found:?}");
    let outer = git.tags().unwrap().into_iter().find(|t| t.name == "outer").unwrap();
    assert_eq!(outer.subject, "init");
}

#[test]
fn a_tag_that_names_nobody_has_the_date_of_its_commit() {
    let (_dir, work, git) = repo();
    let at = sh(&work, &["rev-parse", "HEAD"]);
    std::fs::write(work.join("old"), format!("object {at}\ntype commit\ntag old\n\nFirst\n")).unwrap();
    let made = sh(&work, &["hash-object", "-t", "tag", "-w", "--literally", "old"]);
    sh(&work, &["update-ref", "refs/tags/old", &made]);
    let tag = git.tags().unwrap().remove(0);
    assert_eq!(tag.at.to_string(), sh(&work, &["log", "-1", "--format=%ct"]));
    let said = git.tagged(&tag).unwrap().unwrap();
    assert_eq!((said.by, said.at, said.message.as_str()), (None, tag.at, "First"));
}

/// A commit older than all that is known to have merged may have come in with a pull request, however new the other
/// side is. Where there is no host none did.
#[test]
fn what_merged_is_not_known_for_an_old_commit() {
    let (_dir, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "release"]);
    sh(&work, &["commit", "-q", "--allow-empty", "-m", "Old", "--date", "2024-01-01T00:00:00Z"]);
    let old = std::process::Command::new("git")
        .args(["commit", "-q", "--allow-empty", "--amend", "--no-edit"])
        .env("GIT_COMMITTER_DATE", "2024-01-01T00:00:00Z")
        .current_dir(&work)
        .status();
    assert!(old.unwrap().success());
    sh(&work, &["tag", "v1"]);
    let main = sh(&work, &["rev-parse", "main"]);
    let since = "2026-11-01T00:00:00Z".to_string();
    let tags = Tags::read(&git, &[&main], Some(Merged { prs: Vec::new(), since })).unwrap();
    let apart = |tags: &Tags| {
        let tag = tags.tag("v1").unwrap();
        tags.difference(&git, tag, Other::Branch("main".into()), Some(main.clone())).unwrap()
    };
    assert_eq!((apart(&tags).alone_in_all, apart(&tags).known_since.is_some()), (1, true));

    sh(&work, &["remote", "remove", "origin"]);
    let forge = std::sync::Arc::new(FakeForge::new(ProviderKind::Local));
    let session = Session::over(Git::open(&work).unwrap(), forge).unwrap();
    assert_eq!(apart(&session.tags().unwrap()).known_since, None);
}

#[test]
fn no_ref_of_ours_is_read_with_the_branches() {
    assert!(!TAG_REFS.starts_with(&format!("refs/{}/", murdock_core::brand::ID)));
}

fn merged(id: u64, at: usize) -> PullRequest {
    let forge = FakeForge::seeded(ProviderKind::GitHub);
    let any = forge.list_open_prs().unwrap().remove(0);
    let updated_on = format!("2026-11-{:02}T{:02}:00:00Z", at / 24 + 1, at % 24);
    PullRequest { id, state: PrState::Merged, updated_on, ..any }
}

/// Whatever merged after the date a record goes back to is in it, however many merged between two looks.
#[test]
fn what_merged_is_known_back_to_the_date_it_says() {
    for (looks, between) in [(3, 2), (3, 7), (4, 5), (2, 12)] {
        let mut all: Vec<PullRequest> = (0..9).map(|n| merged(n, n as usize)).collect();
        let mut known = None;
        for look in 0..looks {
            let newest = all.iter().rev().take(5).cloned().collect();
            let now = Merged::with(known, newest, 5);
            let since = now.since_secs().unwrap();
            let after = |p: &&PullRequest| {
                chrono::DateTime::parse_from_rfc3339(&p.updated_on).unwrap().timestamp() >= since
            };
            for pr in all.iter().filter(after) {
                assert!(
                    now.prs.iter().any(|p| p.id == pr.id),
                    "look {look} of {between}: #{} is not in it",
                    pr.id
                );
            }
            assert_eq!(
                now.without_a_gap(),
                all.iter().filter(after).count(),
                "older ones that are kept do not count"
            );
            known = Some(now);
            let had = all.len();
            all.extend((had..had + between).map(|n| merged(n as u64, n)));
        }
        let whole = Merged::with(known, all.iter().rev().cloned().collect(), 1000);
        assert!(whole.reaches(0) && whole.prs.len() == all.len());
    }
}
