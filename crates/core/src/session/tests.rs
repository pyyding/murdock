use super::{
    Session,
    connect::{clone_of, discover, entry_at, local_picks, one_for_each_clone, open},
    load::{CommitRow, DraftDetail, LocalRead, commit_rows, draft_commits, read_ahead},
    reads::git_alone,
};
use crate::{
    config::Config,
    forge::{Forge, ProviderKind, PullRequest},
    git::Git,
    review::{Diff, Scope, ahead::Ahead},
    stack::BranchState,
};
use anyhow::Result;
use std::sync::Arc;

pub(super) fn run_local(path: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["-c", "user.email=t@example.com", "-c", "user.name=t"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn local_repository_reads_history_diffs_and_drafts_without_credentials() {
    let dir = tempfile::tempdir().unwrap();
    run_local(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("hello.txt"), "hello\n").unwrap();
    run_local(dir.path(), &["add", "."]);
    run_local(dir.path(), &["commit", "-qm", "First"]);
    let git = Git::open(dir.path()).unwrap();
    let identity = git.repository().unwrap();
    assert!(identity.is_local());
    let session = open(Config::default(), identity.clone(), Some(git.clone())).unwrap();
    assert!(session.forge.list_open_prs().unwrap().is_empty());
    let trunk = || crate::stack::trunk_ahead(&session.branch_status().unwrap().0).unwrap();
    assert_eq!(
        (trunk().says().as_str(), trunk().action(), trunk().parent),
        ("1 commit, no origin", None, None)
    );
    assert_eq!(session.checked_out().len(), 1);
    let DraftDetail { local, diff, commits, .. } = session.load_draft("main", None).unwrap();
    assert_eq!(local.commits, 1);
    assert_eq!(diff.files.len(), 1, "the root commit's content is readable");
    assert_eq!(commits.len(), 1);
    assert_eq!(session.branch_status().unwrap().0.trunk_unpushed, ["First"]);
    run_local(dir.path(), &["checkout", "-qb", "feature"]);
    std::fs::write(dir.path().join("hello.txt"), "hello world\n").unwrap();
    run_local(dir.path(), &["commit", "-qam", "Second"]);
    crate::stack::track(&crate::git::journal::Recording::unkept(git.clone()), "feature", "main").unwrap();
    let (rows, _) = session.branch_states().unwrap();
    assert!(
        rows.iter().any(|r| r.branch == "feature" && matches!(r.state, BranchState::Local { commits: 1 }))
    );
    assert_eq!(session.load_draft("feature", None).unwrap().diff.files.len(), 1);
    run_local(dir.path(), &["checkout", "-qb", "cut-from-feature"]);
    std::fs::write(dir.path().join("other.txt"), "other\n").unwrap();
    run_local(dir.path(), &["add", "other.txt"]);
    run_local(dir.path(), &["commit", "-qm", "Third"]);
    let files = session.load_draft("cut-from-feature", None).unwrap().diff.files;
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["other.txt"]);
    run_local(dir.path(), &["checkout", "-q", "feature"]);
    std::fs::write(dir.path().join("hello.txt"), "work in progress\n").unwrap();
    assert_eq!(session.load_uncommitted("feature").unwrap().diff.files.len(), 1);
    assert!(session.forge.approve(1, "abc").is_err(), "local writes cannot pretend to reach a host");
    assert!(!git.has_origin().unwrap());
    let kept = crate::git::journal::Recording::unkept(git.clone());
    for refused in [
        crate::stack::push_branch_with(&kept, None, "feature", &crate::stack::Yes::default()),
        crate::stack::push_trunk(&kept, "main", &[]),
    ] {
        assert_eq!(format!("{:#}", refused.unwrap_err()), crate::git::NO_ORIGIN);
    }
    git.add_origin("git@example.invalid:team/repo.git").unwrap();
    assert_eq!(session.load_draft("main", None).unwrap().diff.files.len(), 1);
    let reopened = open(Config::default(), identity, Some(git)).unwrap();
    assert!(reopened.repo.is_local());
}

#[test]
fn a_host_that_does_not_answer_leaves_the_list_to_git() {
    use crate::forge::fake::FakeForge;
    let (dir, git, _) = repo();
    run_local(dir.path(), &["remote", "add", "origin", "git@bitbucket.org:team/repo.git"]);
    crate::stack::track(&crate::git::journal::Recording::unkept(git.clone()), "feat", "main").unwrap();
    let session = open(Config::default(), git.repository().unwrap(), Some(git)).unwrap();
    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
    let session = Session { forge: fake.clone(), ..session };

    fake.fail_next("list_open_prs", 1, "503 Service Unavailable");
    let (rows, offline) = session.branch_states().expect("git still answers");
    assert_eq!(offline.as_ref().map(|d| d.said.as_str()), Some("503 Service Unavailable"));
    assert!(
        rows.iter().any(|r| r.branch == "feat" && matches!(r.state, BranchState::Local { commits: 2 })),
        "the tracked branch shows with its commits: {rows:?}"
    );

    let (_, offline) = session.branch_states().unwrap();
    assert_eq!(offline, None, "the next read that reaches the host is the host's again");
}

/// The command line's list and the window's call the same branches a base, and what a stack here says is not asked.
#[test]
fn the_open_pull_requests_have_the_bases_the_rows_have() {
    use crate::forge::fake::{FakeForge, opens};
    // Of the pull request that goes into `under`, which two others merged into already.
    let of = |tracked: Option<&str>, into: &str, change: &dyn Fn(&std::path::Path, &FakeForge)| {
        let (dir, git, _) = repo();
        let sh = |args: &[&str]| run_local(dir.path(), args);
        sh(&["remote", "add", "origin", "git@bitbucket.org:team/repo.git"]);
        for (b, from) in [("under", "main"), ("other", "main"), ("over", tracked.unwrap_or("under"))] {
            sh(&["checkout", "-qb", b, from]);
            std::fs::write(dir.path().join(b), b).unwrap();
            sh(&["add", b]);
            sh(&["commit", "-qm", b]);
        }
        sh(&["checkout", "-q", "main"]);
        let kept = crate::git::journal::Recording::unkept(git.clone());
        if let Some(on) = tracked {
            crate::stack::track(&kept, "under", "main").unwrap();
            crate::stack::track(&kept, "other", "main").unwrap();
            crate::stack::track(&kept, "over", on).unwrap();
        }
        let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
        for old in ["old-a", "old-b"] {
            fake.create_pr(&opens(old, "under")).unwrap();
            fake.set_state(old, crate::forge::PrState::Merged);
        }
        for (b, on) in [("under", "main"), ("other", "main"), ("over", into)] {
            fake.create_pr(&opens(b, on)).unwrap();
        }
        change(dir.path(), &fake);
        let session = || {
            let git = Git::open(dir.path()).unwrap();
            let session = open(Config::default(), git.repository().unwrap(), Some(git)).unwrap();
            Session { forge: fake.clone(), ..session }
        };
        let (rows, down) = session().branch_states().unwrap();
        assert_eq!(down, None);
        let stacked = rows.iter().any(|r| r.stacked && r.parent.as_deref() == Some("under"));
        let rows: std::collections::HashSet<String> =
            rows.into_iter().filter(|r| r.base).map(|r| r.branch).collect();
        let prs = fake.list_open_prs().unwrap();
        let before = fake.calls("list_prs");
        let (found, linked) = session().bases_of(&prs, true);
        assert_eq!(linked.contains("under"), stacked, "the list of pull requests parts what the rows do");
        (found, rows, fake.calls("list_prs") - before)
    };
    let nothing = |_: &std::path::Path, _: &FakeForge| {};
    let base = std::collections::HashSet::from(["under".to_string()]);

    let (found, rows, asked) = of(Some("under"), "under", &nothing);
    assert_eq!((&found, asked), (&rows, 0), "a stack one built is a stack, and the host is not asked");
    assert!(found.is_empty());

    let (found, rows, _) = of(None, "under", &nothing);
    assert_eq!((&found, &rows), (&base, &base), "tracked nowhere here");

    let theirs = |_: &std::path::Path, fake: &FakeForge| {
        fake.set_author("over", "Mate");
        fake.set_source_url("over", "https://example.invalid/mate/repo.git");
    };
    let (found, rows, _) = of(Some("under"), "under", &theirs);
    assert_eq!(found, rows, "a stranger's of that name");

    let mates = |_: &std::path::Path, fake: &FakeForge| {
        fake.open_as("Mate", "mates", "under");
    };
    let (found, rows, _) = of(Some("under"), "other", &mates);
    assert_eq!(found, rows, "a teammate's goes into the stack here");

    let not_here = |at: &std::path::Path, _: &FakeForge| run_local(at, &["branch", "-qD", "over"]);
    let (found, rows, _) = of(Some("under"), "under", &not_here);
    assert_eq!((&found, &rows), (&base, &base), "tracked, and the branch is deleted here");

    let parent_gone = |at: &std::path::Path, _: &FakeForge| run_local(at, &["branch", "-qD", "under"]);
    let (found, rows, _) = of(Some("under"), "under", &parent_gone);
    assert_eq!(found, rows, "what it is tracked on is gone here");

    // The window has it on `other`, where it is tracked. The list has it where its pull request goes.
    let (found, _, asked) = of(Some("other"), "under", &nothing);
    assert!(found == base && asked > 0, "{found:?}, asked {asked}");
}

#[test]
fn rejected_credentials_are_read_around_and_said() {
    let forge = crate::forge::fake::FakeForge::new(ProviderKind::Bitbucket);
    let rejected = |_: &dyn Forge| -> Result<()> {
        Err(crate::forge::bitbucket::HttpError { status: 401, url: String::new(), body: String::new() }
            .into())
    };
    let (_, down) = git_alone(&forge, |f: &dyn Forge| match f.kind() {
        ProviderKind::Local => Ok(()),
        _ => rejected(f),
    })
    .unwrap();
    assert!(down.is_some_and(|d| d.kind.is_credentials()), "the list keeps the work here and says why");
    let down = |f: &dyn Forge| -> Result<ProviderKind> {
        match f.kind() {
            ProviderKind::Local => Ok(ProviderKind::Local),
            _ => Err(crate::forge::bitbucket::HttpError {
                status: 503,
                url: String::new(),
                body: String::new(),
            }
            .into()),
        }
    };
    let (read, offline) = git_alone(&forge, down).unwrap();
    assert_eq!(read, ProviderKind::Local);
    assert!(offline.is_some());
}

#[test]
fn github_clones_are_discovered_under_their_own_connection() {
    let root = tempfile::tempdir().unwrap();
    let cfg = Config::parse(&format!(
        "places = [{:?}]\n[[connections]]\nname = \"bb\"\nprovider = \"bitbucket\"\nemail = \"e\"\ntoken = \"t\"\n\
         [[connections]]\nname = \"gh\"\nprovider = \"github\"\ntoken = \"t\"\nworkspaces = [\"ada\"]\n",
        root.path().to_str().unwrap())).unwrap();
    let path = root.path().join("example");
    std::fs::create_dir(&path).unwrap();
    run_local(&path, &["init", "-q", "-b", "main"]);
    run_local(&path, &["remote", "add", "origin", "git@github.com:ada/example.git"]);
    let found = discover(&cfg);
    let picks = local_picks(&cfg, &found);
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].connection.as_deref(), Some("gh"));
    assert_eq!(picks[0].repo.full_name(), "ada/example");
}

/// Two hosts can have repositories of one name. A listed one never gets the other's clone.
#[test]
fn a_repository_is_joined_only_with_a_clone_from_its_accounts_host() {
    let root = tempfile::tempdir().unwrap();
    let cfg = Config::parse(
        "[[connections]]\nname = \"gh\"\nprovider = \"github\"\n\
         [[connections]]\nname = \"own\"\nprovider = \"github\"\nhost = \"https://github.acme.dev:8443/api\"\n",
    )
    .unwrap();
    let repo = crate::git::parse_remote("git@github.com:acme/api.git").unwrap();
    let joined = |origin: &str, account: usize| {
        let at = root.path().join("api");
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir(&at).unwrap();
        run_local(&at, &["init", "-q", "-b", "main"]);
        run_local(&at, &["remote", "add", "origin", origin]);
        let found = crate::git::scan::scan(root.path(), 1);
        clone_of(Some(&cfg.connections[account]), &found, &repo).is_some()
    };
    for (origin, gh, own) in [
        ("git@github.com:acme/api.git", true, false),
        ("https://GitHub.com/acme/api", true, false),
        ("ssh://git@ssh.github.com:443/acme/api.git", true, false),
        ("git@github.com-work:acme/api.git", true, false),
        ("git@work:acme/api.git", true, true),
        ("https://ada@github.acme.dev:8443/acme/api.git", false, true),
        ("git@github.acme.dev:acme/api.git", false, true),
        ("git@github.other.dev:acme/api.git", false, false),
        ("https://github.com-work/acme/api.git", false, false),
        ("git@github.com:other/api.git", false, false),
    ] {
        assert_eq!((joined(origin, 0), joined(origin, 1)), (gh, own), "{origin}");
    }
}

#[test]
fn bitbucket_checkouts_are_available_without_manual_picks() {
    let root = tempfile::tempdir().unwrap();
    let cfg = Config::parse(&format!(
        "places = [{:?}]\n[[connections]]\nprovider = \"bitbucket\"\ntoken = \"test\"\n",
        root.path().to_str().unwrap(),
    ))
    .unwrap();
    let path = root.path().join("unpicked");
    std::fs::create_dir(&path).unwrap();
    run_local(&path, &["init", "-q", "-b", "main"]);
    run_local(&path, &["remote", "add", "origin", "git@bitbucket.org:team/unpicked.git"]);
    let picks = local_picks(&cfg, &discover(&cfg));
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].repo.full_name(), "team/unpicked");
    assert_eq!(picks[0].path.as_ref(), Some(&path));
}

#[test]
fn github_checkout_remains_readable_with_its_remote_identity() {
    let (dir, git, _) = repo();
    run_local(dir.path(), &["remote", "add", "origin", "git@github.com:ada/example.git"]);
    let identity = git.repository().unwrap();
    let session = open(Config::default(), identity.clone(), Some(git)).unwrap();
    assert_eq!(session.repo, identity);
    assert_eq!(session.repo.workspace_label(), "ada");
    assert!(session.local_only());
    assert!(session.forge.list_open_prs().unwrap().is_empty());
    assert!(session.load_draft("feat", None).is_ok());
}

#[test]
fn empty_local_repository_is_a_valid_session() {
    let dir = tempfile::tempdir().unwrap();
    run_local(dir.path(), &["init", "-q", "-b", "development"]);
    let git = Git::open(dir.path()).unwrap();
    let session = open(Config::default(), git.repository().unwrap(), Some(git)).unwrap();
    assert!(session.branch_states().unwrap().0.is_empty());
    assert_eq!(session.branch_status().unwrap().0.trunk, "development");
}

#[test]
fn a_new_unpushed_repository_under_a_connection_is_picked_on_the_next_scan() {
    let root = tempfile::tempdir().unwrap();
    let cfg = Config::parse(&format!("places = [{:?}]\n[[connections]]\nname = \"work\"\nprovider = \"bitbucket\"\nemail = \"e\"\ntoken = \"t\"\n", root.path().to_str().unwrap())).unwrap();
    assert!(local_picks(&cfg, &discover(&cfg)).is_empty());
    let path = root.path().join("new-repo");
    std::fs::create_dir(&path).unwrap();
    run_local(&path, &["init", "-q", "-b", "main"]);
    let picks = local_picks(&cfg, &discover(&cfg));
    assert_eq!(picks.len(), 1, "no commit, origin or push is needed");
    assert_eq!(picks[0].connection, None, "it has no host yet, so it is no account's");
    assert_eq!(picks[0].path.as_deref(), Some(path.as_path()));
    let mut cfg = cfg;
    cfg.repos.extend(picks);
    assert!(local_picks(&cfg, &discover(&cfg)).is_empty(), "a later scan doesn't duplicate it");
    run_local(&path, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let wt = root.path().join("new-repo-feature");
    run_local(&path, &["worktree", "add", "-qb", "feature", wt.to_str().unwrap()]);
    assert!(local_picks(&cfg, &discover(&cfg)).is_empty(), "a worktree is not another repository");
}

#[test]
fn a_clone_is_opened_once_whatever_its_origin_names() {
    let origins =
        ["/srv/git/web.git", "file:///srv/git/web.git", "ssh://git@git.lan/web.git", "web:web.git", ""];
    for origin in origins {
        let root = tempfile::tempdir().unwrap();
        let clone = root.path().join("web");
        std::fs::create_dir(&clone).unwrap();
        run_local(&clone, &["init", "-q", "-b", "main"]);
        run_local(&clone, &["commit", "-q", "--allow-empty", "-m", "first"]);
        if !origin.is_empty() {
            run_local(&clone, &["remote", "add", "origin", origin]);
        }
        let tree = root.path().join("web-feature");
        run_local(&clone, &["worktree", "add", "-qb", "feature", tree.to_str().unwrap()]);
        let by_itself = Git::open(&clone).unwrap().repository().unwrap();
        assert!(by_itself.is_local(), "{origin}");
        let config = |saved: bool| {
            let local = format!(
                "[[repos]]\nprovider = \"local\"\nworkspace = {:?}\nrepo = \"web\"\npath = {clone:?}\n",
                by_itself.workspace
            );
            Config::parse(&format!(
                "places = [{:?}]\n[[connections]]\nprovider = \"bitbucket\"\ntoken = \"t\"\n\
                 [[repos]]\nprovider = \"bitbucket\"\nworkspace = \"acme\"\nrepo = \"web\"\npath = {clone:?}\n{}",
                root.path(),
                if saved { local.as_str() } else { "" }
            ))
            .unwrap()
        };
        for at in [&clone, &tree] {
            let here = Git::open(at).unwrap().repository().unwrap();
            assert!(entry_at(&config(false).repos, &here).is_some(), "started in it: {origin}");
        }
        assert!(local_picks(&config(false), &discover(&config(false))).is_empty(), "{origin}");
        for saved in [false, true] {
            let cfg = config(saved);
            let open: Vec<_> = one_for_each_clone(&cfg.repos).iter().map(|p| p.repo.full_name()).collect();
            assert_eq!(open, ["acme/web"], "{origin}");
            let found = discover(&cfg);
            let mut its: Vec<_> =
                crate::git::checkouts_of(&found, &cfg.repos[0].repo).iter().map(|c| c.path.clone()).collect();
            its.sort();
            assert_eq!(its, [clone.clone(), tree.clone()], "its worktrees are known: {origin}");
        }
    }
}

#[test]
fn a_hidden_repository_under_a_connection_is_not_picked_again() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("notes");
    std::fs::create_dir(&path).unwrap();
    run_local(&path, &["init", "-q", "-b", "main"]);
    let file = root.path().join("config.toml");
    let text = |repos: &str| {
        format!(
            "places = [{:?}]\n[[connections]]\nname = \"work\"\nprovider = \"bitbucket\"\nemail = \"e\"\ntoken = \"t\"\n{repos}",
            root.path().to_str().unwrap()
        )
    };
    let repo = local_picks(&Config::parse(&text("")).unwrap(), &discover(&Config::parse(&text("")).unwrap()))
        .remove(0)
        .repo;
    let entry = format!(
        "[[repos]]\nprovider = \"local\"\nworkspace = {:?}\nrepo = \"notes\"\npath = {:?}\nsync = \"merge\"\n",
        repo.workspace,
        path.to_str().unwrap()
    );
    std::fs::write(&file, text(&entry)).unwrap();
    let read = || Config::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();

    crate::config::hide_repo_in(&file, &repo).unwrap();
    run_local(&path, &["commit", "-q", "--allow-empty", "-m", "work goes on"]);
    let cfg = read();
    assert!(local_picks(&cfg, &discover(&cfg)).is_empty(), "the scan leaves a hidden one alone");
    assert_eq!(cfg.shown().count(), 0);

    crate::config::show_repo_in(&file, &repo).unwrap();
    let cfg = read();
    assert_eq!(cfg.shown().count(), 1);
    assert!(cfg.picked(&repo).unwrap().sync.is_some(), "its settings were kept");

    std::fs::remove_dir_all(&path).unwrap();
    crate::config::hide_repo_in(&file, &repo).unwrap();
    assert!(read().repos.is_empty(), "with no checkout left there is nothing to hide");
}

fn repo() -> (tempfile::TempDir, Git, String) {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| run_local(dir.path(), args);
    run(&["init", "-q", "-b", "main"]);
    run(&["commit", "-q", "--allow-empty", "-m", "A"]);
    run(&["checkout", "-q", "-b", "feat"]);
    run(&["commit", "-q", "--allow-empty", "-m", "B"]);
    let git = Git::open(dir.path()).unwrap();
    let host = git.rev_parse("HEAD").unwrap();
    run(&["commit", "-q", "--allow-empty", "-m", "C"]);
    (dir, git, host)
}

fn listed(rows: &[CommitRow]) -> Vec<(&str, bool)> {
    rows.iter().map(|r| (r.commit.message.subject.as_str(), r.unpushed)).collect()
}

#[test]
fn commits_made_since_the_push_are_listed_and_marked() {
    let (_dir, git, host) = repo();
    let rows = commit_rows(&git, "main", &host, "feat", true).unwrap();
    assert_eq!(listed(&rows), [("B", false), ("C", true)]);
}

#[test]
fn a_rewritten_branch_lists_its_own_commits_every_one_unpushed() {
    let (dir, git, host) = repo();
    assert_eq!(listed(&commit_rows(&git, "main", &host, "theirs", false).unwrap()), [("B", false)]);

    run_local(dir.path(), &["reset", "-q", "--hard", "main"]);
    run_local(dir.path(), &["commit", "-q", "--allow-empty", "-m", "B'"]);
    assert_eq!(listed(&commit_rows(&git, "main", &host, "feat", true).unwrap()), [("B'", true)]);
}

#[test]
fn a_pushed_drafts_commits_since_the_push_are_marked_and_an_unpushed_drafts_are_not() {
    let (dir, git, host) = repo();
    assert_eq!(listed(&draft_commits(&git, "main", "feat")), [("B", false), ("C", false)]);
    run_local(dir.path(), &["update-ref", "refs/remotes/origin/feat", &host]);
    assert_eq!(listed(&draft_commits(&git, "main", "feat")), [("B", false), ("C", true)]);
}

#[test]
fn a_branch_sitting_exactly_where_it_was_pushed_marks_nothing() {
    let (dir, git, host) = repo();
    run_local(dir.path(), &["reset", "-q", "--hard", &host]);
    assert_eq!(listed(&commit_rows(&git, "main", &host, "feat", false).unwrap()), [("B", false)]);
}

fn pr(host: &str) -> PullRequest {
    PullRequest {
        id: 7,
        source_branch: "feat".into(),
        source_commit: Some(host.into()),
        ..crate::forge::fake::plain()
    }
}

fn ahead_repo(here: &[&[&str]]) -> (tempfile::TempDir, Git, String) {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| run_local(dir.path(), args);
    let write = |text: &str| std::fs::write(dir.path().join("f"), text).unwrap();
    run(&["init", "-q", "-b", "main"]);
    write("a\nb\nc\n");
    run(&["add", "f"]);
    run(&["commit", "-q", "-m", "A"]);
    run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    run(&["checkout", "-q", "-b", "feat"]);
    write("a\npushed\nb\nc\n");
    run(&["commit", "-q", "-am", "B"]);
    let git = Git::open(dir.path()).unwrap();
    let host = git.rev_parse("HEAD").unwrap();
    for args in here {
        if args[0] == "write" {
            write(args[1]);
        } else {
            run(args);
        }
    }
    (dir, git, host)
}

fn marked(diff: &Diff, ahead: &Ahead) -> Vec<String> {
    diff.files
        .iter()
        .flat_map(|f| f.hunks.iter().flat_map(|h| &h.lines).map(move |l| (f, l)))
        .filter(|(f, l)| ahead.unpushed(&f.path, l.kind, l.old_no, l.new_no))
        .map(|(_, l)| l.text.to_string())
        .collect()
}

#[test]
fn commits_since_the_push_are_read_into_the_diff_and_their_lines_marked() {
    let (_dir, git, host) =
        ahead_repo(&[&["write", "a\npushed\nb\nc\nnew\n"], &["commit", "-q", "-am", "C"]]);
    let host_diff = git.diff_pull_request_at(7, "origin/main", &host).unwrap().diff;
    let LocalRead { read, ahead } = read_ahead(&git, &pr(&host), &host, &host_diff).unwrap();
    assert_eq!(read.head, git.rev_parse("feat").unwrap());
    let diff = read.diff;
    assert_eq!(diff.scope, Scope::PullRequest(7));
    assert_eq!(diff.added(), 2);
    assert_eq!(marked(&diff, &ahead), ["new"]);
    assert!(!ahead.rewritten);
}

#[test]
fn a_rewritten_branch_marks_only_what_its_diff_adds_to_the_hosts() {
    let (_dir, git, host) = ahead_repo(&[
        &["reset", "-q", "--hard", "main"],
        &["write", "a\npushed\nb\nc\nnew\n"],
        &["commit", "-q", "-am", "B and C"],
    ]);
    let host_diff = git.diff_pull_request_at(7, "origin/main", &host).unwrap().diff;
    let LocalRead { read, ahead } = read_ahead(&git, &pr(&host), &host, &host_diff).unwrap();
    assert_eq!(marked(&read.diff, &ahead), ["new"]);
    assert!(ahead.rewritten);
}

#[test]
fn a_branch_level_with_or_behind_the_host_is_read_as_the_host_has_it() {
    let (_dir, git, host) = ahead_repo(&[]);
    let host_diff = git.diff_pull_request_at(7, "origin/main", &host).unwrap().diff;
    assert!(read_ahead(&git, &pr(&host), &host, &host_diff).is_none(), "level");
    let (_dir, git, host) = ahead_repo(&[&["reset", "-q", "--hard", "main"]]);
    assert!(read_ahead(&git, &pr(&host), &host, &host_diff).is_none(), "behind");
}

#[test]
fn git_reads_from_the_hosts_name_and_not_from_how_its_api_is_written() {
    use crate::forge::ProviderKind::{self, Bitbucket, GitHub, GitLab};
    let at = |provider: ProviderKind, host: Option<&str>| {
        let host = host.map(|h| format!("host = \"{h}\"\n")).unwrap_or_default();
        let cfg =
            crate::config::Config::parse(&format!("[[connections]]\nprovider = \"{provider}\"\n{host}"));
        let provider = Some(provider);
        super::address(
            &cfg.unwrap(),
            &crate::config::RepoRef { provider, workspace: "w".into(), repo: "r".into() },
        )
    };
    for (provider, host, want) in [
        (Bitbucket, None, "bitbucket.org"),
        (Bitbucket, Some("api.bitbucket.org"), "bitbucket.org"),
        (Bitbucket, Some("api.bitbucket.org/"), "bitbucket.org"),
        (GitHub, None, "github.com"),
        (GitLab, Some("gitlab.example.com"), "gitlab.example.com"),
        (GitLab, Some("https://gitlab.example.com/"), "gitlab.example.com"),
        (GitLab, Some("http://gitlab.example.com:8443"), "gitlab.example.com"),
    ] {
        assert_eq!(at(provider, host), format!("git@{want}:w/r.git"), "{host:?}");
    }
}

/// Agents keep theirs in `~/.t3/worktrees`, where the scan of the computer does not go.
#[test]
fn a_worktree_in_a_hidden_folder_is_one_of_the_checkouts() {
    let (dir, git, _) = repo();
    let hidden = tempfile::tempdir().unwrap();
    let at = |name: &str| hidden.path().canonicalize().unwrap().join(".agent/worktrees").join(name);
    let session = open(Config::default(), git.repository().unwrap(), Some(git.clone())).unwrap();
    let old = "2020-01-01T00:00:00Z";
    for name in ["old", "busy", "gone", "taken", "shut"] {
        run_local(dir.path(), &["worktree", "add", "-qb", name, at(name).to_str().unwrap(), "main"]);
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-C"])
            .arg(at(name))
            .args(["commit", "-q", "--allow-empty", "-m", name])
            .envs([("GIT_AUTHOR_DATE", old), ("GIT_COMMITTER_DATE", old)])
            .status();
        assert!(out.unwrap().success());
    }
    let here = |session: &Session| {
        let mut all: Vec<String> = session.checked_out().into_iter().map(|(branch, _)| branch).collect();
        all.sort();
        all
    };
    assert_eq!(here(&session), ["busy", "feat", "gone", "old", "shut", "taken"]);
    let rows = |session: &Session| {
        let (rows, _) = session.branch_states().unwrap();
        let mut rows: Vec<_> = rows.into_iter().map(|r| (r.branch, r.current)).collect();
        rows.sort();
        rows
    };
    let all = ["busy", "feat", "gone", "old", "shut", "taken"].map(|b| (b.to_string(), true));
    assert_eq!(rows(&session), all, "each has its row, however old it is");

    std::fs::write(at("busy").join("new.txt"), "new\n").unwrap();
    run_local(&at("busy"), &["add", "."]);
    assert_eq!(["busy", "old", "feat"].map(|b| session.uncommitted_files(b)), [1, 0, 0]);

    // Deleted by hand; another repository in its place; a drive that is away.
    std::fs::remove_dir_all(at("gone")).unwrap();
    std::fs::remove_dir_all(at("taken")).unwrap();
    std::fs::create_dir(at("taken")).unwrap();
    run_local(&at("taken"), &["init", "-q", "-b", "taken"]);
    run_local(dir.path(), &["worktree", "lock", at("shut").to_str().unwrap()]);
    std::fs::rename(at("shut"), at("elsewhere")).unwrap();
    std::fs::write(dir.path().join("mine.txt"), "mine\n").unwrap();
    run_local(dir.path(), &["add", "."]);
    assert_eq!(here(&session), ["busy", "feat", "old"]);
    for away in ["gone", "taken", "shut"] {
        assert_eq!(session.checkout_of(away), None, "{away}");
        assert_eq!(session.uncommitted_files(away), 0, "{away}: what the clone has is not of it");
        assert!(session.load_uncommitted(away).is_err(), "{away}");
    }
    assert_eq!(session.uncommitted_files("feat"), 1);
}
