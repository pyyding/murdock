//! `stack::fold`: a branch's commits into the branch under it, the branch gone, what sat on it
//! moved down, and the host told where the code went.

use murdock_core::flow::Report;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{CommentOn, Forge, InlineAnchor, Posting, PrState, ProviderKind};
use murdock_core::stack::fold::{Shape, plan, run};
use murdock_core::stack::{Store, track};

mod support;
use support::*;

#[test]
fn folding_squashes_into_a_one_commit_parent_moves_head_and_the_children_and_closes_the_pull_request() {
    let (_t, work, git) = repo();
    greek(&work, &git, true);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    let (pr_a, pr_b, pr_c) = (forge.pr("feat-a").id, forge.pr("feat-b").id, forge.pr("feat-c").id);
    sh(&work, &["checkout", "-q", "feat-b"]);
    let b_tree = sh(&work, &["rev-parse", "feat-b^{tree}"]);
    let at = |line: u32| Some(InlineAnchor::line("a.txt", Some(line), None));
    forge.comment_as("alice", pr_b, "shout it louder", at(3));
    let answered = forge.comment_as("bob", pr_b, "why", at(2));
    forge.comment(Posting::for_a_test(), pr_b, "because", &CommentOn::Reply(answered.id)).unwrap();

    let p = plan(&git, &forge, "feat-b").unwrap();
    // The host takes the first of them and its answer gets lost.
    forge.refuse_next("comment", 1, "lost");
    assert!(matches!(p.shape, Shape::Squash { .. }));
    assert_eq!(p.commits, vec!["b: shout beta"]);
    assert_eq!(p.children, vec!["feat-c"]);
    assert!(p.checked_out);
    assert_eq!((p.pr, p.parent_pr), (Some(pr_b), Some(pr_a)));
    assert_eq!(p.message.subject, "a: greek");
    assert_eq!(p.message.body, "- b: shout beta");

    let report = run(&git, &forge, &p, None).unwrap();
    assert!(report.stopped.is_none(), "{report:?}");
    assert!(report.gone, "{report:?}");
    assert_eq!(sh(&work, &["rev-parse", "feat-a^{tree}"]), b_tree);
    assert_eq!(git.subjects("main", "feat-a").unwrap(), vec!["a: greek"]);
    assert!(sh(&work, &["log", "-1", "--format=%b", "feat-a"]).contains("- b: shout beta"));
    assert!(!git.branch_exists("feat-b"));
    assert_eq!(git.current_branch().unwrap(), "feat-a");
    assert_eq!(sh(&work, &["status", "--porcelain"]), "");
    let store = Store::load(&git).unwrap();
    assert!(store.get("feat-b").is_none());
    assert_eq!(store.get("feat-c").unwrap().parent, "feat-a");
    assert!(git.is_ancestor("feat-a", "feat-c"));
    assert_eq!(sh(&work, &["show", "feat-c:c.txt"]), "sea");
    // The host: the child's pull request told once where its code went, then declined; the grandchild's now goes to the parent; both moved branches up.
    assert_eq!(forge.declined(), vec![pr_b]);
    let comments = forge.comments(pr_b).unwrap();
    let mine: Vec<&str> =
        comments.iter().filter(|c| c.author_is_me).map(|c| c.body.as_str()).collect::<Vec<_>>();
    assert_eq!(mine.len(), 2, "{mine:?}");
    assert!(
        mine.iter().all(|b| b == &"because" || b.starts_with(&format!("folded into #{pr_a} in "))),
        "{mine:?}"
    );
    assert!(!comments.iter().any(|c| c.parent.is_some() && c.body.starts_with("folded")));
    assert_eq!(forge.pr("feat-c").destination_branch, "feat-a");
    assert_eq!(forge.pr("feat-a").state, PrState::Open);
    assert_eq!(
        git.remote_tip("origin", "feat-a").as_deref(),
        Some(sh(&work, &["rev-parse", "feat-a"]).as_str())
    );
    assert_eq!(
        git.remote_tip("origin", "feat-c").as_deref(),
        Some(sh(&work, &["rev-parse", "feat-c"]).as_str())
    );
    assert!(report.done.iter().any(|l| l == "feat-a: folded and pushed"), "{report:?}");
    assert!(report.done.iter().any(|l| l == "#3 feat-c: restacked and pushed"), "{report:?}");
    assert!(report.done.iter().any(|l| l == &format!("#{pr_c} (feat-c) now goes to feat-a")), "{report:?}");
    assert_eq!(
        p.told(report).told(),
        "Folded #2 into #1 and pushed it. Restacked and pushed #3. Declined #2. #3 now targets feat-a"
    );
}

/// No host points a pull request at a branch it does not have. The step it names lets the fold go.
#[test]
fn a_fold_into_a_parent_that_is_not_on_origin_waits_for_it() {
    let (t, work, git) = repo();
    greek(&work, &git, true);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let origin = t.path().join("origin.git");
    forge.moves_refs(&origin);
    for (b, on) in [("feat-b", "feat-a"), ("feat-c", "feat-b")] {
        sh(&work, &["push", "-q", "origin", b]);
        forge.create_pr(&murdock_core::forge::fake::opens(b, on)).unwrap();
    }
    let (b, c) = (forge.pr("feat-b").id, forge.pr("feat-c").id);
    let before = (heads(&work), heads(&origin));
    let e = plan(&git, &forge, "feat-b").unwrap_err().to_string();
    let why = format!("#{c} would go to feat-a, which is not on origin. Push feat-a first");
    assert_eq!(e, format!("feat-b was not folded; nothing was changed: {why}"));
    assert_eq!((heads(&work), heads(&origin)), before);
    sh(&work, &["push", "-q", "origin", "feat-a"]);
    let report = run(&git, &forge, &plan(&git, &forge, "feat-b").unwrap(), None).unwrap();
    assert!(report.stopped.is_none(), "{report:?}");
    assert_eq!((forge.pr("feat-c").destination_branch.as_str(), forge.declined()), ("feat-a", vec![b]));
}

#[test]
fn a_parent_with_several_commits_keeps_them_and_gains_the_childs_as_they_are() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\n", "a: two");
    commit(&work, "a.txt", "one\ntwo\nthree\n", "a: three");
    sh(&work, &["checkout", "-q", "-b", "feat-b"]);
    commit(&work, "b.txt", "bee\n", "b: bee");
    track(&git, "feat-a", "main").unwrap();
    track(&git, "feat-b", "feat-a").unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let b_tip = sh(&work, &["rev-parse", "feat-b"]);

    let p = plan(&git, &forge, "feat-b").unwrap();
    assert_eq!(p.shape, Shape::Append);
    assert_eq!((p.pr, p.parent_pr), (None, None));
    let report = run(&git, &forge, &p, None).unwrap();
    assert!(report.stopped.is_none(), "{report:?}");
    assert_eq!(sh(&work, &["rev-parse", "feat-a"]), b_tip);
    assert_eq!(git.subjects("main", "feat-a").unwrap(), vec!["b: bee", "a: three", "a: two"]);
    assert!(!git.branch_exists("feat-b"));
    assert_eq!(git.current_branch().unwrap(), "feat-a");
    // Nothing on the host and nothing to push: the parent has no pull request yet.
    assert_eq!(forge.calls("decline"), 0);
    assert!(report.done.iter().any(|l| l == "feat-a: folded"), "{report:?}");
    assert_eq!(p.told(report).done, ["Folded feat-b into feat-a"]);
}

/// In a clone that has its trunk only as origin's.
#[test]
fn a_fold_names_the_commits_that_go_up_also_where_the_trunk_is_not_here() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    for (b, on) in [("feat-a", "main"), ("feat-b", "feat-a")] {
        sh(&work, &["checkout", "-q", "-b", b]);
        commit(&work, b, "x\n", b);
        track(&git, b, on).unwrap();
    }
    submit_up_to(&git, &forge, "feat-a", false, &asks_nobody(&git)).unwrap();
    sh(&work, &["branch", "-q", "-D", "main"]);
    let p = plan(&git, &forge, "feat-b").unwrap();
    assert_eq!(p.news, ["#1 gets your new commit: feat-b"]);
}

#[test]
fn a_fold_needs_a_stacked_parent_a_descending_child_and_tips_that_have_not_moved() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::Bitbucket);

    let err = plan(&git, &forge, "feat-a").unwrap_err().to_string();
    assert!(err.contains("sits on main"), "{err}");
    assert!(err.contains("merge it instead"), "{err}");

    let p = plan(&git, &forge, "feat-b").unwrap();
    commit(&work, "b.txt", "bee\nmore\n", "b: more");
    let err = run(&git, &forge, &p, None).unwrap_err().to_string();
    assert!(err.contains("changed since this was shown"), "{err}");
    assert!(git.branch_exists("feat-b"), "the refusal wrote nothing");

    sh(&work, &["checkout", "-q", "feat-a"]);
    commit(&work, "a.txt", "one\ntwo\nthree\n", "a: three");
    let err = plan(&git, &forge, "feat-b").unwrap_err().to_string();
    assert!(err.contains("does not descend from feat-a's tip"), "{err}");
}

/// As in a restack: a checkout goes with its branch, and where a person's own work is in the way nothing is folded.
#[test]
fn a_parent_that_is_checked_out_goes_with_the_fold() {
    for elsewhere in [false, true] {
        let (t, work, git) = repo();
        greek(&work, &git, false);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        sh(&work, &["checkout", "-q", if elsewhere { "main" } else { "feat-a" }]);
        let mut at = work.clone();
        if elsewhere {
            at = t.path().join("other");
            sh(&work, &["worktree", "add", "-q", at.to_str().unwrap(), "feat-a"]);
        }
        let p = plan(&git, &forge, "feat-b").unwrap();
        let was = sh(&work, &["for-each-ref", "refs/heads"]);
        std::fs::write(at.join("a.txt"), "mine\n").unwrap();
        for e in [plan(&git, &forge, "feat-b").unwrap_err(), run(&git, &forge, &p, None).unwrap_err()] {
            let e = e.to_string();
            assert!(e.contains("feat-a is checked out at") && e.contains("uncommitted a.txt"), "{e}");
            assert!(e.contains("nothing was changed") && !e.contains("check out"), "{e}");
        }
        assert_eq!(sh(&work, &["for-each-ref", "refs/heads"]), was);

        sh(&at, &["checkout", "-q", "--", "a.txt"]);
        std::fs::write(at.join("notes.txt"), "mine\n").unwrap();
        let report = run(&git, &forge, &p, None).unwrap();
        assert!(report.stopped.is_none(), "{report:?}");
        assert_eq!(sh(&at, &["rev-parse", "--abbrev-ref", "HEAD"]), "feat-a");
        assert_eq!(std::fs::read_to_string(at.join("a.txt")).unwrap(), "x\nalpha\nBETA\ngamma\n");
        assert_eq!(sh(&at, &["status", "--porcelain"]), "?? notes.txt");
        assert!(!git.branch_exists("feat-b"));
    }
}

/// Both would have the parent after it, and a commit in one would take back what the other one made. What the refusal
/// says to run works as it stands, also over work that is not committed there.
#[test]
fn a_fold_leaves_no_two_checkouts_on_the_parent() {
    let (t, work, git) = repo();
    greek(&work, &git, false);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    sh(&work, &["checkout", "-q", "feat-b"]);
    let p = plan(&git, &forge, "feat-b").unwrap();
    let other = t.path().join("the other");
    sh(&work, &["worktree", "add", "-q", other.to_str().unwrap(), "feat-a"]);
    std::fs::write(other.join("a.txt"), "mine\n").unwrap();
    stage(&other, "staged.txt", "mine too\n");
    std::fs::write(other.join("loose.txt"), "and this\n").unwrap();
    let unsaved = || (sh(&other, &["status", "--porcelain"]), sh(&other, &["diff", "HEAD"]));
    let (was, mine) = (sh(&work, &["for-each-ref"]), unsaved());
    let said = plan(&git, &forge, "feat-b").unwrap_err().to_string();
    assert!(said.starts_with("feat-a is open in another worktree"), "{said}");
    let tried = run(&git, &forge, &p, None).unwrap_err().to_string();
    assert_eq!(tried, format!("Nothing was changed. {said}"));
    assert_eq!(sh(&work, &["for-each-ref"]), was);
    assert_eq!(git.current_branch().unwrap(), "feat-b");

    let does = said.split('`').nth(1).unwrap();
    assert!(std::process::Command::new("sh").args(["-c", does]).status().unwrap().success(), "{said}");
    let report = run(&git, &forge, &p, None).unwrap();
    assert!(report.stopped.is_none(), "{report:?}");
    assert_eq!(git.current_branch().unwrap(), "feat-a");
    assert_eq!(sh(&work, &["status", "--porcelain"]), "");
    assert_eq!(unsaved(), mine);
    assert_eq!(sh(&other, &["rev-parse", "HEAD"]), p.parent_tip);
}

/// Taking that worktree off the branch would lose what was begun there, or do nothing: a rebase holds its branch.
#[test]
fn a_fold_says_first_what_is_in_progress_in_the_parents_worktree() {
    for (begins, says) in [
        (&["merge", "-q", "--no-commit", "--no-ff", "side"][..], "a merge or cherry-pick is in progress"),
        (&["rebase", "-q", "-x", "false", "main"], "a rebase is in progress"),
    ] {
        let (t, work, git) = repo();
        greek(&work, &git, false);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        sh(&work, &["checkout", "-q", "-b", "side", "main"]);
        commit(&work, "side.txt", "side\n", "side");
        sh(&work, &["checkout", "-q", "feat-b"]);
        let other = t.path().join("other");
        sh(&work, &["worktree", "add", "-q", other.to_str().unwrap(), "feat-a"]);
        std::process::Command::new("git").current_dir(&other).args(begins).output().unwrap();
        let said = plan(&git, &forge, "feat-b").unwrap_err().to_string();
        assert!(said.contains(says) && !said.contains("--detach"), "{said}");
    }
}

/// The fold would delete the branch the rebase writes when it is finished.
#[test]
fn a_branch_in_the_middle_of_a_rebase_is_not_folded() {
    let (t, work, git) = repo();
    greek(&work, &git, false);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let p = plan(&git, &forge, "feat-b").unwrap();
    let was = sh(&work, &["for-each-ref", "refs/heads"]);
    let other = t.path().join("other");
    sh(&work, &["worktree", "add", "-q", "--detach", other.to_str().unwrap(), "main"]);
    for at in [&work, &other] {
        sh(at, &["checkout", "-q", "feat-b"]);
        let todo = ["-c", "sequence.editor=echo break >", "rebase", "-i", "HEAD~1"];
        sh(at, &todo);
        for e in [plan(&git, &forge, "feat-b").unwrap_err(), run(&git, &forge, &p, None).unwrap_err()] {
            let e = e.to_string();
            assert!(e.contains("nothing was changed: a rebase is in progress"), "{e}");
        }
        sh(at, &["rebase", "--abort"]);
        sh(at, &["checkout", "-q", "--detach", "main"]);
        assert_eq!(sh(&work, &["for-each-ref", "refs/heads"]), was);
    }
}

#[test]
fn a_fold_that_tells_somebody_waits_for_origin_and_one_that_does_not_says_it_was_not_asked() {
    for shared in [true, false] {
        let (_t, work, git) = repo();
        two_level(&work, &git);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        if shared {
            submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        }
        let (p, writes) = (plan(&git, &forge, "feat-b").unwrap(), forge.writes().len());
        sh(&work, &["remote", "set-url", "origin", "/nowhere/at/all.git"]);
        assert_eq!(plan(&git, &forge, "feat-b").is_err(), shared, "it offers what it cannot do");
        let out = run(&git, &forge, &p, None);
        assert_eq!(forge.writes().len(), writes);
        assert_eq!(git.branch_exists("feat-b"), shared, "{out:?}");
        match out {
            Err(e) => assert!(shared && e.to_string().contains("nothing was changed"), "{e:#}"),
            Ok(r) => assert!(!shared && r.done.iter().any(|l| l.contains("origin")), "{r:?}"),
        }
    }
}

#[test]
fn a_commit_made_on_the_folded_branch_while_its_parent_is_pushed_keeps_it() {
    let (_t, work, git) = repo();
    greek(&work, &git, true);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    sh(&work, &["checkout", "-q", "feat-c"]);
    let p = plan(&git, &forge, "feat-c").unwrap();
    commits_while_it_pushes(&work, &work);

    let report = run(&git, &forge, &p, None).unwrap();
    assert!(report.stopped.is_none(), "{report:?}");
    assert!(report.done.iter().any(|l| l.starts_with("feat-c kept")), "{report:?}");
    let told = p.told(report).done;
    assert_eq!(told[0], "Folded #3 into #2 and pushed it");
    assert!(told.iter().any(|l| l.starts_with("feat-c kept")), "{told:?}");
    assert_eq!(git.current_branch().unwrap(), "feat-c");
    assert_eq!(sh(&work, &["status", "--porcelain"]), "");
    let store = Store::load(&git).unwrap();
    let kept = store.get("feat-c").unwrap();
    assert_eq!(kept.parent, "feat-b");
    assert_eq!(git.subjects(&kept.base, "feat-c").unwrap(), vec!["late"], "only that is its own now");
}

#[test]
fn a_fold_is_refused_when_planned_where_origin_has_a_commit_this_clone_does_not() {
    for (branch, fetched) in [("feat-b", false), ("feat-b", true), ("feat-a", false)] {
        let (t, work, git) = repo();
        two_level(&work, &git);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        let shown = plan(&git, &forge, "feat-b").unwrap();
        let origin = t.path().join("origin.git");
        mate_pushes(&origin, branch, ("theirs.txt", "theirs\n"), "A teammate's");
        if fetched {
            sh(&work, &["fetch", "-q", "origin"]);
        }
        let refs = || {
            let all = |at: &std::path::Path| sh(at, &["for-each-ref", "--format=%(refname) %(objectname)"]);
            (all(&work), all(&origin), forge.writes().len())
        };
        let before = refs();
        let e = plan(&git, &forge, "feat-b").unwrap_err().to_string();
        assert!(e.contains(&format!("origin/{branch} has 1 commit")) && e.contains("A teammate's"), "{e}");
        assert_eq!(refs(), before, "a plan writes nothing");
        let e = run(&git, &forge, &shown, None).unwrap_err().to_string();
        assert!(e.contains("A teammate's"), "{e}");
        assert_eq!(sh(&origin, &["log", "-1", "--format=%s", branch]), "A teammate's");
        assert_eq!((forge.calls("decline"), git.branch_exists("feat-b")), (0, true));
    }
}

#[test]
fn a_fold_puts_back_no_commit_that_somebody_took_off_on_origin() {
    for (branch, fetched) in [("feat-b", false), ("feat-b", true), ("feat-a", false), ("feat-a", true)] {
        let (t, work, git) = repo();
        two_level(&work, &git);
        for b in ["feat-a", "feat-b"] {
            sh(&work, &["checkout", "-q", b]);
            commit(&work, &format!("{b}-key.txt"), "key\n", &format!("{b}: a key"));
            restack(&git, "feat-a").unwrap();
        }
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
        let shown = plan(&git, &forge, "feat-b").unwrap();
        let origin = t.path().join("origin.git");
        let name = format!("refs/heads/{branch}");
        sh(&origin, &["update-ref", &name, &format!("{branch}^")]);
        if fetched {
            sh(&work, &["fetch", "-q", "origin"]);
        }
        let was = sh(&origin, &["for-each-ref"]);
        for e in [plan(&git, &forge, "feat-b").unwrap_err(), run(&git, &forge, &shown, None).unwrap_err()] {
            let e = e.to_string();
            assert!(
                e.contains(&format!("off origin/{branch}")) && e.contains(&format!("{branch}: a key")),
                "{e}"
            );
        }
        assert_eq!((sh(&origin, &["for-each-ref"]), forge.calls("decline")), (was, 0));
        // Put back on purpose, it folds. So does one whose own person took something off.
        puts_back(&git, branch).unwrap();
        plan(&git, &forge, "feat-b").unwrap();
        sh(&work, &["push", "-q", "-f", "origin", &format!("{branch}^:{name}")]);
        plan(&git, &forge, "feat-b").unwrap();
    }
}

struct World {
    t: tempfile::TempDir,
    work: std::path::PathBuf,
    origin: std::path::PathBuf,
    git: murdock_core::git::journal::Recording,
    forge: FakeForge,
}

fn heads(dir: &std::path::Path) -> Vec<(String, String)> {
    let all = sh(dir, &["for-each-ref", "--format=%(refname:strip=2) %(objectname)", "refs/heads"]);
    all.lines().filter_map(|l| l.split_once(' ')).map(|(b, at)| (b.into(), at.into())).collect()
}

/// `family` on the host, each with a pull request. beta is what gets folded, into alpha.
fn world(commits: [usize; 5]) -> World {
    let w = only_pushed(commits);
    submit_all(&w.git, &w.forge, &asks_nobody(&w.git)).unwrap();
    w
}

/// The same with no pull request.
fn only_pushed(commits: [usize; 5]) -> World {
    let (t, work, git) = repo();
    family(&work, &git, commits);
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let origin = t.path().join("origin.git");
    forge.moves_refs(&origin);
    FAMILY.iter().for_each(|(b, _)| drop(push_branch(&git, b).unwrap()));
    World { t, work, origin, git, forge }
}

impl World {
    fn fetch(&self) {
        sh(&self.work, &["fetch", "-q", "origin"]);
    }

    fn at(&self, branch: &str) -> String {
        sh(&self.work, &["rev-parse", branch])
    }

    fn files(&self, branch: &str) -> Vec<String> {
        sh(&self.origin, &["ls-tree", "--name-only", branch]).lines().map(str::to_string).collect()
    }

    fn all(&self) -> (String, String, usize) {
        let refs = |at: &std::path::Path| {
            sh(at, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"])
        };
        (refs(&self.work), refs(&self.origin), self.forge.writes().len())
    }

    /// Neither a new plan nor one `shown` before goes on, for `why`, and nothing is changed by it.
    fn refuses(&self, shown: &murdock_core::stack::fold::Plan, why: &[&str]) {
        let was = self.all();
        let es = [plan(&self.git, &self.forge, "beta").err(), run(&self.git, &self.forge, shown, None).err()];
        for e in es {
            let e = format!("{:#}", e.expect("it stops"));
            assert!(why.iter().all(|w| e.contains(w)), "{e}");
        }
        assert_eq!(self.all(), was);
    }
}

/// All a person is shown of it.
fn said(p: &murdock_core::stack::fold::Plan) -> String {
    let mut all = vec![p.describe()];
    all.extend(p.commits.iter().chain(&p.children).cloned());
    all.extend(p.costs().into_iter().chain(p.says_where()));
    all.join("\n")
}

#[test]
fn a_fold_names_every_branch_it_moves_with_the_commit_it_is_at() {
    for commits in [[1; 5], [2; 5]] {
        let w = world(commits);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        let before: Vec<_> = FAMILY.iter().map(|(b, _)| (*b, w.at(b))).collect();
        let r = run(&w.git, &w.forge, &p, None).unwrap();
        assert!(r.stopped.is_none(), "{r:?}");
        for (b, at) in before.iter().filter(|(b, _)| *b != "beta") {
            let goes = sh(&w.origin, &["rev-parse", b]) != *at;
            let named =
                said(&p).lines().any(|l| l.contains(b) && l.contains("push") && l.contains(&at[..12]));
            assert_eq!(goes, named, "{b}:\n{}", said(&p));
        }
    }
}

#[test]
fn a_fold_pushes_nothing_made_after_it_was_shown() {
    for branch in ["alpha", "gamma", "delta", "sigma"] {
        let w = world([1; 5]);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        sh(&w.work, &["checkout", "-q", branch]);
        adds(&w.work, "later");
        sh(&w.work, &["checkout", "-q", "main"]);
        let was = w.all();
        let e = run(&w.git, &w.forge, &p, None).map(|r| format!("{r:?}"));
        assert!(e.is_err(), "{branch}: {e:?}");
        assert_eq!(w.all(), was);
    }
}

#[test]
fn a_commit_made_while_origin_is_asked_is_not_folded() {
    let w = world([1; 5]);
    sh(&w.work, &["checkout", "-q", "beta"]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let (slow, once) = (w.work.join(".git/slow"), w.work.join(".git/once"));
    let late = "unset $(git rev-parse --local-env-vars); echo l > late; git add late; \
                git -c user.name=t -c user.email=t@example.com commit -q -m late";
    let body = format!(
        "#!/bin/sh\nif [ -e '{o}' ]; then rm '{o}'; (cd '{w}' && {late}) >&2; fi\nexec git-upload-pack \"$@\"\n",
        o = once.display(),
        w = w.work.display()
    );
    write_program(&slow, &body);
    std::fs::write(&once, "").unwrap();
    sh(&w.work, &["config", "remote.origin.uploadpack", slow.to_str().unwrap()]);
    run(&w.git, &w.forge, &p, None).ok();
    assert!(!once.exists());
    assert!(!w.files("alpha").contains(&"late".to_string()), "{:?}", w.files("alpha"));
    assert_eq!(sh(&w.work, &["log", "-1", "--format=%s", "beta"]), "late");
}

/// The same right after origin was asked: each goes as it was then, and the late one stays here.
#[test]
fn a_commit_made_after_origin_was_asked_goes_nowhere() {
    use murdock_core::git::fault::{Fate, during};
    for (branch, _) in FAMILY {
        let w = world([1; 5]);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        let (at, mut made) = (w.work.clone(), false);
        let fate = move |step: &str| {
            if step == "looked" && !std::mem::replace(&mut made, true) {
                sh(&at, &["checkout", "-q", branch]);
                adds(&at, "late");
                sh(&at, &["checkout", "-q", "main"]);
            }
            Fate::Go
        };
        during(fate, || run(&w.git, &w.forge, &p, None)).unwrap().ok();
        for (b, _) in FAMILY {
            assert!(!w.files(b).contains(&"late".to_string()), "{branch}: on {b}");
        }
        assert!(sh(&w.work, &["log", "--branches", "--format=%s"]).lines().any(|l| l == "late"), "{branch}");
    }
}

#[test]
fn a_fold_stops_for_what_was_taken_off_or_put_on_any_branch_it_pushes() {
    for (branch, last) in [
        ("alpha", "alpha-1"),
        ("beta", "beta-2"),
        ("gamma", "gamma-2"),
        ("delta", "delta-2"),
        ("sigma", "sigma-2"),
    ] {
        for fetched in [false, true] {
            let w = world([1, 2, 2, 2, 2]);
            let shown = plan(&w.git, &w.forge, "beta").unwrap();
            takes_off(&w.origin, branch);
            if fetched {
                w.fetch();
            }
            w.refuses(&shown, &[&format!("off origin/{branch}"), last]);
        }
        let w = world([2; 5]);
        let shown = plan(&w.git, &w.forge, "beta").unwrap();
        puts_on(&w.origin, branch, "theirs");
        w.refuses(&shown, &[&format!("origin/{branch} has 1 commit"), "theirs"]);
    }
}

/// The last step on origin is not the only one that counts.
#[test]
fn what_was_taken_off_in_an_earlier_push_stops_a_fold_too() {
    let w = world([3; 5]);
    let shown = plan(&w.git, &w.forge, "beta").unwrap();
    for _ in 0..2 {
        takes_off(&w.origin, "beta");
        w.fetch();
    }
    w.refuses(&shown, &["took 2 commits off", "beta-2", "beta-3"]);

    let w = world([2; 5]);
    let shown = plan(&w.git, &w.forge, "beta").unwrap();
    takes_off(&w.origin, "beta");
    w.fetch();
    puts_on(&w.origin, "beta", "theirs");
    w.fetch();
    takes_off(&w.origin, "beta");
    w.refuses(&shown, &["took 1 commit off", "beta-2"]);
}

/// One of the two is dropped here already.
#[test]
fn only_what_is_still_here_is_named_as_taken_off() {
    let w = world([3; 5]);
    let two = format!("refs/heads/beta={}", w.at("beta~2"));
    let (name, to) = two.split_once('=').unwrap();
    sh(&w.origin, &["update-ref", name, to]);
    sh(&w.work, &["checkout", "-q", "beta"]);
    sh(&w.work, &["rebase", "-q", "--onto", "beta~2", "beta~1"]);
    sh(&w.work, &["checkout", "-q", "main"]);
    let e = plan(&w.git, &w.forge, "beta").unwrap_err().to_string();
    assert!(e.contains("took 1 commit off") && e.contains("beta-3") && !e.contains("beta-2"), "{e}");
}

/// The same change under another ID is what was taken off.
#[test]
fn what_was_taken_off_is_found_after_a_restack_here() {
    let w = world([2; 5]);
    adds(&w.work, "trunk");
    restack(&w.git, "alpha").unwrap();
    takes_off(&w.origin, "beta");
    w.fetch();
    let e = plan(&w.git, &w.forge, "beta").unwrap_err().to_string();
    assert!(e.contains("took 1 commit off origin/beta") && e.contains("beta-2"), "{e}");
}

/// The parent here has dropped it, as the refusal says to, and what is folded into it still has it. Where nothing
/// is pushed it needs a yes too.
#[test]
fn what_the_parent_lost_comes_back_by_a_fold_only_where_the_plan_says_so() {
    for w in [world([2; 5]), only_pushed([2; 5])] {
        let lost = w.at("alpha");
        takes_off(&w.origin, "alpha");
        w.fetch();
        sh(&w.work, &["branch", "-f", "alpha", "origin/alpha"]);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        let says = format!("Puts {} \"alpha-2\" back on alpha, which lost it on origin", &lost[..12]);
        assert!(p.asks() && said(&p).contains(&says), "{}", said(&p));
        run(&w.git, &w.forge, &p, None).unwrap();
        assert!(sh(&w.work, &["ls-tree", "--name-only", "alpha"]).contains("alpha-2"));
        assert_eq!(w.files("alpha").contains(&"alpha-2".to_string()), p.pushes());
    }
}

/// What sits beside the folded branch cannot follow, so nothing goes, until it does as it was told.
#[test]
fn a_fold_that_could_not_be_whole_is_not_begun() {
    let w = world([1; 5]);
    sh(&w.work, &["checkout", "-q", "sigma"]);
    commit(&w.work, "beta-1", "another\n", "sigma: clashes");
    sh(&w.work, &["checkout", "-q", "main"]);
    let was = w.all();
    let e = plan(&w.git, &w.forge, "beta").unwrap_err().to_string();
    assert!(e.contains("sigma does not go onto alpha") && e.contains("Rebase sigma onto beta first"), "{e}");
    assert!(e.contains("“sigma: clashes” conflicts in beta-1"), "{e}");
    assert_eq!(w.all(), was);

    let w = world([1; 5]);
    let at = w.t.path().join("sigma");
    sh(&w.work, &["worktree", "add", "-q", at.to_str().unwrap(), "sigma"]);
    let shown = plan(&w.git, &w.forge, "beta").unwrap();
    std::fs::write(at.join("beta-1"), "not kept yet").unwrap();
    w.refuses(&shown, &["sigma is not restacked", "nothing was changed"]);
    std::fs::remove_file(at.join("beta-1")).unwrap();
    assert!(run(&w.git, &w.forge, &shown, None).unwrap().stopped.is_none());
    assert_eq!(sh(&at, &["status", "--porcelain"]), "");
}

/// Somebody puts the newest commit of `from` on `to` on origin and takes it off `from`.
fn moves_down(w: &World, from: &str, to: &str) {
    let (at, gone) = (w.t.path().join("mate"), sh(&w.origin, &["rev-parse", from]));
    sh(&w.origin, &["worktree", "add", "-q", "--detach", at.to_str().unwrap(), to]);
    sh(&at, &["cherry-pick", &gone]);
    let moved = sh(&at, &["rev-parse", "HEAD"]);
    sh(&w.origin, &["worktree", "remove", "--force", at.to_str().unwrap()]);
    sh(&w.origin, &["update-ref", &format!("refs/heads/{to}"), &moved]);
    takes_off(&w.origin, from);
}

/// Landed on trunk by itself, or moved down into what is under it, it is taken off nowhere.
#[test]
fn a_commit_that_went_under_the_branch_stops_no_fold() {
    for (from, to) in
        [("beta", "main"), ("beta", "alpha"), ("gamma", "beta"), ("delta", "beta"), ("sigma", "alpha")]
    {
        let w = world([1, 2, 2, 2, 2]);
        moves_down(&w, from, to);
        w.fetch();
        sh(&w.work, &["reset", "-q", "--hard", "origin/main"]);
        if to != "main" {
            sh(&w.work, &["branch", "-f", to, &format!("origin/{to}")]);
        }
        restack(&w.git, "alpha").unwrap();
        let p = plan(&w.git, &w.forge, "beta").unwrap_or_else(|e| panic!("{from} to {to}: {e:#}"));
        assert!(!said(&p).contains("back on"), "{from} to {to}: {}", said(&p));
    }
}

/// What is lost there and dropped here comes back on delta by way of gamma, which the fold puts it on.
#[test]
fn what_comes_back_through_a_branch_between_is_said_too() {
    let w = world([1, 2, 2, 2, 2]);
    let lost = w.at("delta");
    takes_off(&w.origin, "delta");
    w.fetch();
    sh(&w.work, &["branch", "-f", "delta", "origin/delta"]);
    sh(&w.work, &["checkout", "-q", "gamma"]);
    sh(&w.work, &["cherry-pick", &lost]);
    sh(&w.work, &["checkout", "-q", "main"]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    assert!(said(&p).contains("\"delta-2\" back on delta"), "{}", said(&p));
    run(&w.git, &w.forge, &p, None).unwrap();
    assert!(w.files("delta").contains(&"delta-2".to_string()));
}

/// The same with gamma put back on origin's by hand, which no fold moves: delta goes on that, so nothing comes back on it.
#[test]
fn what_does_not_come_back_past_a_branch_that_stays_is_not_said() {
    let w = world([2; 5]);
    let lost = w.at("delta");
    takes_off(&w.origin, "delta");
    w.fetch();
    sh(&w.work, &["branch", "-f", "delta", "origin/delta"]);
    sh(&w.work, &["checkout", "-q", "beta"]);
    sh(&w.work, &["cherry-pick", &lost]);
    sh(&w.work, &["checkout", "-q", "main"]);
    restack(&w.git, "alpha").unwrap();
    sh(&w.work, &["branch", "-f", "gamma", "origin/gamma"]);
    sh(&w.work, &["checkout", "-q", "gamma"]);
    adds(&w.work, "gamma-3");
    sh(&w.work, &["checkout", "-q", "main"]);
    sh(&w.work, &["branch", "-f", "delta", "origin/delta"]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    assert!(p.moves.iter().any(|m| m.branch == "delta"), "{:?}", p.moves);
    assert!(!said(&p).contains("back on delta"), "{}", said(&p));
    run(&w.git, &w.forge, &p, None).unwrap();
    assert!(!w.files("delta").contains(&"delta-2".to_string()));
}

/// It was there as two commits, the second one rebased by somebody else.
#[test]
fn one_change_that_was_there_twice_is_named_once() {
    let w = world([2; 5]);
    let at = w.t.path().join("mate");
    sh(&w.origin, &["worktree", "add", "-q", "--detach", at.to_str().unwrap(), "beta~2"]);
    adds(&at, "theirs");
    sh(&at, &["cherry-pick", "beta~1", "beta"]);
    let rebased = sh(&at, &["rev-parse", "HEAD"]);
    sh(&w.origin, &["worktree", "remove", "--force", at.to_str().unwrap()]);
    let was = w.at("beta~1");
    for to in [rebased, was] {
        sh(&w.origin, &["update-ref", "refs/heads/beta", &to]);
        w.fetch();
    }
    let e = plan(&w.git, &w.forge, "beta").unwrap_err().to_string();
    assert!(e.contains("took 1 commit off origin/beta"), "{e}");
}

/// Neither the branch the stack was made on nor every commit origin had is here for good.
#[test]
fn what_is_gone_here_does_not_break_the_look_back() {
    let w = world([2; 5]);
    puts_on(&w.origin, "beta", "theirs");
    w.fetch();
    let theirs = w.at("origin/beta");
    for _ in 0..2 {
        takes_off(&w.origin, "beta");
        w.fetch();
    }
    std::fs::remove_file(w.work.join(".git/objects").join(&theirs[..2]).join(&theirs[2..])).unwrap();
    let e = plan(&w.git, &w.forge, "beta").unwrap_err().to_string();
    assert!(e.contains("took 1 commit off origin/beta") && e.contains("beta-2"), "{e}");

    let w = only_pushed([1; 5]);
    sh(&w.work, &["branch", "release", "main"]);
    let mut store = Store::load(&w.git).unwrap();
    store.branches.get_mut("alpha").unwrap().parent = "release".into();
    store.save(&w.git, "on release").unwrap();
    sh(&w.work, &["branch", "-D", "release"]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    assert!(run(&w.git, &w.forge, &p, None).unwrap().stopped.is_none());
}

/// The same stack in a clone made since, where none of it was pushed from.
fn cloned(mut w: World) -> World {
    let at = w.t.path().join("clone");
    w.git = clones(&w.origin, &at);
    w.work = at;
    w
}

/// A clone writes down nothing of where origin's branches were, and a fetch only where they are then. The branch
/// here may not say either that it was made from origin's.
#[test]
fn what_was_taken_off_is_seen_in_a_clone_that_pushed_nothing() {
    let each = FAMILY.iter().flat_map(|(b, _)| [false, true].map(|fetched| (*b, fetched)));
    for (branch, fetched) in each {
        let w = cloned(world([1, 2, 2, 2, 2]));
        if branch != "delta" {
            let at = w.at(branch);
            sh(&w.work, &["branch", "-q", "-D", branch]);
            sh(&w.work, &["branch", "-q", branch, &at]);
        }
        let shown = plan(&w.git, &w.forge, "beta").unwrap();
        takes_off(&w.origin, branch);
        if fetched {
            w.fetch();
        }
        let last = if branch == "alpha" { "alpha-1".into() } else { format!("{branch}-2") };
        w.refuses(&shown, &["took 1 commit off", &format!("off origin/{branch}"), &last]);
    }
}

/// Nothing is left then of where it was on origin but what is noted here of the last push, or of how the branch
/// was made.
#[test]
fn what_was_taken_off_is_seen_on_a_branch_deleted_and_made_again() {
    for (cloned_since, branch) in [(false, "sigma"), (true, "sigma"), (true, "delta")] {
        let w = world([1, 2, 2, 2, 2]);
        let w = if cloned_since { cloned(w) } else { w };
        let shown = plan(&w.git, &w.forge, "beta").unwrap();
        made_again(&w.work, &w.origin, branch);
        for _ in 0..2 {
            w.refuses(&shown, &[&format!("took 1 commit off origin/{branch}"), &format!("{branch}-2")]);
            w.fetch();
        }
    }
}

/// Pushed by git itself, nothing is noted here of it either: only that the branch follows one on origin that was
/// heard of anew. The rest here is as everyday, and looks much the same.
#[test]
fn what_was_taken_off_is_seen_on_one_made_again_that_git_itself_pushed() {
    let pushed_by_git = || {
        let (t, work, git) = repo();
        family(&work, &git, [2; 5]);
        sh(&work, &["push", "-q", "-u", "origin", "alpha", "beta", "gamma", "delta", "sigma"]);
        let origin = t.path().join("origin.git");
        World { t, work, origin, git, forge: FakeForge::new(ProviderKind::Bitbucket) }
    };
    let w = pushed_by_git();
    let shown = plan(&w.git, &w.forge, "beta").unwrap();
    made_again(&w.work, &w.origin, "beta");
    for _ in 0..2 {
        w.refuses(&shown, &["took 1 commit off origin/beta", "beta-2"]);
        w.fetch();
    }

    let forgotten: &[&[&str]] = &[&["reflog", "expire", "--expire=now", "--all"]];
    let one_branch: &[&[&str]] = &[
        &["config", "remote.origin.fetch", "+refs/heads/main:refs/remotes/origin/main"],
        &["update-ref", "-d", "refs/remotes/origin/beta"],
    ];
    let follows_none: &[&[&str]] =
        &[&["branch", "--unset-upstream", "beta"], &["update-ref", "-d", "refs/remotes/origin/beta"]];
    let by_hand: &[&[&str]] = &[
        &["checkout", "-q", "--detach", "beta"],
        &["branch", "-q", "-D", "beta"],
        &["branch", "-q", "beta", "HEAD"],
        &["branch", "-q", "-u", "origin/beta", "beta"],
    ];
    for (how, does) in [
        ("forgotten", forgotten),
        ("one branch", one_branch),
        ("follows none", follows_none),
        ("a clone, made by hand", by_hand),
    ] {
        let w = pushed_by_git();
        let w = if how.starts_with("a clone") { cloned(w) } else { w };
        does.iter().for_each(|args| drop(sh(&w.work, args)));
        sh(&w.work, &["checkout", "-q", "beta"]);
        adds(&w.work, "mine");
        sh(&w.work, &["checkout", "-q", "main"]);
        plan(&w.git, &w.forge, "beta").unwrap_or_else(|e| panic!("{how}: {e:#}"));
    }
}

/// It is the commit its author wrote then, whatever became of its text here.
#[test]
fn what_was_taken_off_is_known_again_amended_here_or_restacked_beside_a_change() {
    for branch in ["beta", "sigma"] {
        let w = world([2; 5]);
        amends(&w.work, branch, "another subject");
        let shown = plan(&w.git, &w.forge, "beta").unwrap();
        takes_off(&w.origin, branch);
        w.refuses(&shown, &[&format!("took 1 commit off origin/{branch}"), &format!("{branch}-2")]);
    }

    let w = only_pushed([1; 5]);
    let lines = |three: &str, six: &str| format!("1\n2\n{three}\n4\n5\n{six}\n7\n8\n9\n");
    sh(&w.work, &["checkout", "-q", "alpha"]);
    commit(&w.work, "list", &lines("3", "6"), "a list");
    restack(&w.git, "alpha").unwrap();
    sh(&w.work, &["checkout", "-q", "sigma"]);
    commit(&w.work, "list", &lines("3", "six"), "six");
    sh(&w.work, &["checkout", "-q", "main"]);
    submit_all(&w.git, &w.forge, &asks_nobody(&w.git)).unwrap();
    sh(&w.work, &["checkout", "-q", "alpha"]);
    commit(&w.work, "list", &lines("three", "6"), "three");
    restack(&w.git, "alpha").unwrap();
    sh(&w.work, &["checkout", "-q", "main"]);
    let shown = plan(&w.git, &w.forge, "beta").unwrap();
    takes_off(&w.origin, "sigma");
    w.refuses(&shown, &["took 1 commit off origin/sigma", "six"]);
}

/// A script makes a whole stack in one second, and somebody who splits a commit may keep its time on both.
#[test]
fn commits_of_one_time_are_told_apart() {
    let at = "2026-12-01T10:00:00+00:00";
    let dated = |w: &World, branch: &str, names: &[&str]| {
        sh(&w.work, &["checkout", "-q", branch]);
        names.iter().for_each(|n| commit_dated(&w.work, n, n, n, at));
        sh(&w.work, &["checkout", "-q", "main"]);
        restack(&w.git, "alpha").unwrap();
    };
    // "one" is dropped in both places, and what is left is none of its.
    let w = only_pushed([1; 5]);
    dated(&w, "alpha", &["one"]);
    dated(&w, "beta", &["two", "three"]);
    submit_all(&w.git, &w.forge, &asks_nobody(&w.git)).unwrap();
    takes_off(&w.origin, "alpha");
    w.fetch();
    sh(&w.work, &["branch", "-f", "alpha", "origin/alpha"]);
    sh(&w.work, &["checkout", "-q", "beta"]);
    sh(&w.work, &["rebase", "-q", "--onto", "alpha", "beta~2"]);
    sh(&w.work, &["checkout", "-q", "main"]);
    dated(&w, "alpha", &["four"]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    assert!(p.puts_back.is_empty() && !said(&p).contains("one"), "{}", said(&p));

    // Of two that are alike but for their change, the one that is gone is the one named.
    let w = only_pushed([1; 5]);
    dated(&w, "sigma", &["one", "two"]);
    submit_all(&w.git, &w.forge, &asks_nobody(&w.git)).unwrap();
    let shown = plan(&w.git, &w.forge, "beta").unwrap();
    takes_off(&w.origin, "sigma");
    let gone = format!("that sigma here still has: {} \"two\"", &w.at("sigma")[..12]);
    w.refuses(&shown, &["took 1 commit off origin/sigma", &gone]);
}

/// Split, squashed or amended by a teammate and taken in here, nothing was taken off.
#[test]
fn a_commit_rewritten_on_origin_and_taken_in_here_stops_no_fold() {
    let squash: &[&[&str]] = &[&["reset", "-q", "--soft", "HEAD~2"], &["commit", "-q", "-C", "ORIG_HEAD~1"]];
    let split: &[&[&str]] = &[
        &["reset", "-q", "HEAD^"],
        &["add", "extra"],
        &["commit", "-q", "-C", "ORIG_HEAD"],
        &["add", "sigma-2"],
        &["commit", "-q", "-C", "ORIG_HEAD"],
    ];
    let amend: &[&[&str]] = &[&["rm", "-q", "extra"], &["commit", "-q", "--amend", "-m", "better"]];
    for (how, does) in [("squashed", squash), ("split", split), ("amended", amend)] {
        let w = only_pushed([2; 5]);
        sh(&w.work, &["checkout", "-q", "sigma"]);
        std::fs::write(w.work.join("extra"), "more").unwrap();
        sh(&w.work, &["add", "extra"]);
        sh(&w.work, &["commit", "-q", "--amend", "--no-edit"]);
        sh(&w.work, &["checkout", "-q", "main"]);
        submit_all(&w.git, &w.forge, &asks_nobody(&w.git)).unwrap();
        let mate = w.t.path().join("mate");
        sh(w.t.path(), &["clone", "-q", "-b", "sigma", w.origin.to_str().unwrap(), mate.to_str().unwrap()]);
        does.iter().for_each(|args| drop(sh(&mate, args)));
        sh(&mate, &["push", "-q", "-f", "origin", "sigma"]);
        murdock_core::stack::pull_remote(&w.git, "sigma").unwrap();
        let p = plan(&w.git, &w.forge, "beta").unwrap_or_else(|e| panic!("{how}: {e:#}"));
        assert!(p.puts_back.is_empty(), "{how}: {}", said(&p));
        assert!(run(&w.git, &w.forge, &p, None).unwrap().stopped.is_none(), "{how}");
    }
}

/// Every branch goes in one push or none does, and what is here goes back with it.
#[test]
fn a_fold_whose_push_is_refused_changes_nothing_here_or_there() {
    for of in ["", "alpha", "sigma"] {
        let w = world([1, 2, 2, 2, 2]);
        sh(&w.work, &["checkout", "-q", "beta"]);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        if of.is_empty() {
            let hook = "#!/bin/sh\n[ \"$1\" != refs/heads/sigma ]\n";
            write_hook(&w.origin.join("hooks/update"), hook);
        }
        let (origin, mut left) = (w.origin.clone(), heads(&w.origin));
        let (here, store) = (heads(&w.work), Store::load(&w.git).unwrap().branches);
        let seen = std::rc::Rc::new(std::cell::RefCell::new(left.clone()));
        let theirs = seen.clone();
        let e = run_and_meanwhile(&w, &p, move || {
            if !of.is_empty() {
                takes_off(&origin, of);
                *theirs.borrow_mut() = heads(&origin);
            }
        })
        .unwrap_err();
        left.clone_from(&seen.borrow());
        let said = format!("{e:#}");
        assert!(said.contains("beta was not folded; nothing was changed"), "{said}");
        assert!(said.contains(if of.is_empty() { "sigma" } else { of }), "{said}");
        assert_eq!((heads(&w.origin), heads(&w.work)), (left, here), "{of}");
        assert_eq!(Store::load(&w.git).unwrap().branches, store);
        assert_eq!(w.git.current_branch().unwrap(), "beta");
        assert_eq!(sh(&w.work, &["status", "--porcelain"]), "");
        assert!(w.forge.declined().is_empty() && w.forge.pr("gamma").destination_branch == "beta");
    }
}

/// It comes after git asked origin where they are, while a hook here runs.
#[test]
fn a_fold_names_the_branch_that_moved_while_a_hook_ran() {
    let w = world([1, 2, 2, 2, 2]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let here = heads(&w.work);
    let moves = format!("git -C '{}' update-ref refs/heads/sigma sigma^", w.origin.display());
    let hook = format!("#!/bin/sh\ncat > /dev/null\nunset $(git rev-parse --local-env-vars)\n{moves}\n");
    write_hook(&w.work.join(".git/hooks/pre-push"), &hook);
    let said = format!("{:#}", run(&w.git, &w.forge, &p, None).unwrap_err());
    assert!(said.contains("nothing was changed: sigma moved on origin after this began"), "{said}");
    assert_eq!(heads(&w.work), here);
}

/// Folds beta as it was shown, with `then` just before its push goes.
fn run_and_meanwhile(
    w: &World,
    p: &murdock_core::stack::fold::Plan,
    mut then: impl FnMut() + 'static,
) -> anyhow::Result<murdock_core::flow::Report> {
    use murdock_core::git::fault::{Fate, during};
    let mut waits = true;
    let fate = move |step: &str| {
        if step.split(' ').nth(3) == Some("push") && std::mem::take(&mut waits) {
            then();
        }
        Fate::Go
    };
    during(fate, || run(&w.git, &w.forge, p, None)).unwrap()
}

/// Runs what stands between two backticks.
fn does_as_told(w: &World, said: &str) {
    use murdock_core::stack::{Restacked, pull_remote};
    for told in said.split('`').skip(1).step_by(2) {
        let words: Vec<&str> = told.split(' ').skip(1).collect();
        match words[..] {
            ["pull", b] => drop(pull_remote(&w.git, b).unwrap_or_else(|e| panic!("{told}: {e:#}"))),
            ["restack", b] => {
                let done = restack(&w.git, b).unwrap();
                assert!(matches!(done, Restacked::Done(_)), "{told}: {done:?}");
            }
            ["sync"] => {
                let r =
                    murdock_core::stack::sync(&w.git, &w.forge).unwrap_or_else(|e| panic!("{told}: {e:#}"));
                assert!(r.stopped.is_none(), "{told}: {:?}", r.stopped);
            }
            // As in a terminal: the folder it names may need its quotes.
            _ => {
                let ran = std::process::Command::new("sh").args(["-c", told]).current_dir(&w.work).output();
                let ran = ran.unwrap();
                assert!(ran.status.success(), "{told}: {}", String::from_utf8_lossy(&ran.stderr));
            }
        }
    }
}

/// Origin takes none of it, so nothing of it moves here, whatever was made here meanwhile.
#[test]
fn a_refused_fold_moves_nothing_here_beside_a_commit_made_meanwhile() {
    let w = world([1, 2, 2, 2, 2]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let (origin, work, mut was) = (w.origin.clone(), w.work.clone(), heads(&w.work));
    let e = run_and_meanwhile(&w, &p, move || {
        takes_off(&origin, "sigma");
        sh(&work, &["checkout", "-q", "gamma"]);
        adds(&work, "late");
        sh(&work, &["checkout", "-q", "main"]);
    });
    let said = format!("{:#}", e.unwrap_err());
    assert!(said.contains("nothing was changed: sigma moved on origin after this began"), "{said}");
    assert_eq!(sh(&w.work, &["log", "-1", "--format=%s", "gamma"]), "late");
    was.iter_mut().filter(|(b, _)| b == "gamma").for_each(|(_, at)| *at = w.at("gamma"));
    assert_eq!(heads(&w.work), was);
}

/// The fold is on origin by then. The branch stays here with its commit, all the others move, and what it
/// says brings it level without taking the fold back.
#[test]
fn a_branch_changed_here_while_the_fold_went_stays_and_is_told_how() {
    for parent_has in [1, 2] {
        for branch in ["alpha", "gamma", "delta", "sigma"] {
            for ahead in [false, true] {
                let w = world([parent_has, 2, 2, 2, 2]);
                if ahead {
                    sh(&w.work, &["checkout", "-q", "alpha"]);
                    adds(&w.work, "not-pushed");
                    sh(&w.work, &["checkout", "-q", "main"]);
                    restack(&w.git, "alpha").unwrap();
                }
                let p = plan(&w.git, &w.forge, "beta").unwrap();
                if p.moves.iter().all(|m| m.branch != branch) {
                    assert!(matches!(p.shape, Shape::Append), "{:?}", p.moves);
                    continue;
                }
                let work = w.work.clone();
                let r = run_and_meanwhile(&w, &p, move || {
                    sh(&work, &["checkout", "-q", branch]);
                    adds(&work, "late");
                    sh(&work, &["checkout", "-q", "main"]);
                });
                let how = format!("{branch}, {parent_has}, {ahead}");
                let r = r.unwrap();
                let why = r.stopped.unwrap_or_else(|| panic!("{how}: {:?}", r.done)).reason;
                let there = sh(&w.origin, &["rev-parse", branch]);
                let late = format!("got {} \"late\" here meanwhile", &w.at(branch)[..12]);
                assert!(why.contains(&late), "{how}: {why}");
                assert!(why.contains(&format!("{branch} is at {} on origin", &there[..12])), "{how}: {why}");
                assert!(w.files("alpha").contains(&"beta-2".to_string()), "{how}");
                assert_eq!(w.forge.declined().len(), 1, "{how}: {why}");
                for b in p.moves.iter().map(|m| m.branch.as_str()).filter(|b| *b != branch) {
                    assert_eq!(w.at(b), sh(&w.origin, &["rev-parse", b]), "{how}: {b}: {why}");
                }
                assert_eq!(w.git.branch_exists("beta"), branch == "alpha", "{how}");
                if branch == "alpha" {
                    let e = push_branch(&w.git, "alpha").unwrap_err().to_string();
                    assert!(e.contains("origin"), "{e}");
                    assert!(w.files("alpha").contains(&"beta-2".to_string()), "a push took the fold back");
                }
                does_as_told(&w, &why);
                let subjects = w.git.subjects("main", branch).unwrap();
                assert_eq!(subjects.iter().filter(|s| *s == "late").count(), 1, "{how}: {subjects:?}");
                assert!(w.git.is_ancestor("alpha", branch), "{how}");
                assert!(branch != "alpha" || w.git.is_ancestor(&there, "alpha"), "{how}: {why}");
                submit_all(&w.git, &w.forge, &asks_nobody(&w.git)).unwrap();
                for (b, _) in FAMILY.iter().filter(|(b, _)| *b != "beta") {
                    assert_eq!(w.at(b), sh(&w.origin, &["rev-parse", b]), "{how}: {b}");
                }
                assert!(w.files("delta").contains(&"delta-2".to_string()), "{how}");
            }
        }
    }
}

/// What sits on a parent that could not take the fold here has it already: no sync takes it out of that again.
#[test]
fn what_sits_on_a_parent_the_fold_could_not_move_waits_for_it() {
    use murdock_core::stack::Restacked;
    let w = world([1, 2, 2, 2, 2]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let work = w.work.clone();
    run_and_meanwhile(&w, &p, move || {
        sh(&work, &["checkout", "-q", "alpha"]);
        adds(&work, "late");
        sh(&work, &["checkout", "-q", "main"]);
    })
    .unwrap();
    let (here, there) = (heads(&w.work), heads(&w.origin));
    let r = murdock_core::stack::sync(&w.git, &w.forge).unwrap();
    let why = r.stopped.unwrap_or_else(|| panic!("{:?}", r.done)).reason;
    assert!(why.contains("gamma is not restacked: a fold made"), "{why}");
    assert!(why.contains("with delta") && why.contains("Pull alpha first"), "{why}");
    let Restacked::Left { left, .. } = restack(&w.git, "sigma").unwrap() else { panic!("it moved") };
    assert!(left.iter().all(|l| l.branch == "sigma"), "{left:?}");
    assert_eq!((heads(&w.work), heads(&w.origin)), (here, there));

    does_as_told(&w, "`murdock pull alpha` `murdock restack alpha`");
    let r = murdock_core::stack::sync(&w.git, &w.forge).unwrap();
    assert!(r.stopped.is_none(), "{:?}", r.stopped);
    for b in ["gamma", "delta", "sigma"] {
        let has = w.git.subjects("main", b).unwrap();
        assert_eq!(has.iter().filter(|s| *s == "late").count(), 1, "{b}: {has:?}");
        assert!(w.files(b).contains(&"beta-2".to_string()), "{b}");
    }
}

/// An agent works on alpha in a folder of its own, and commits there while the fold goes.
fn an_agent_commits_on_alpha(w: &World) -> impl FnMut() + 'static {
    let (work, at) = (w.work.clone(), w.t.path().join("the agent's"));
    move || {
        sh(&work, &["worktree", "add", "-q", at.to_str().unwrap(), "alpha"]);
        adds(&at, "late");
    }
}

/// beta's code is in no alpha then. So its pull request stays, and so does all that has the fold, until alpha has it.
#[test]
fn a_parent_that_has_the_fold_nowhere_closes_no_pull_request() {
    use murdock_core::stack::Restacked;
    for on_origin in [true, false] {
        let w = world([1, 2, 2, 2, 2]);
        w.forge.set_state("alpha", PrState::Declined);
        if !on_origin {
            // Those that go to beta would go to alpha, and no host takes that.
            ["gamma", "sigma"].iter().for_each(|b| w.forge.set_state(b, PrState::Declined));
            sh(&w.origin, &["update-ref", "-d", "refs/heads/alpha"]);
            sh(&w.work, &["fetch", "-q", "--prune", "origin"]);
            sh(&w.work, &["branch", "-q", "--unset-upstream", "alpha"]);
            let mut store = Store::load(&w.git).unwrap();
            store.branches.get_mut("alpha").unwrap().upstream = None;
            store.save(&w.git, "never pushed").unwrap();
        }
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        let writes = w.forge.writes().len();
        let r = run_and_meanwhile(&w, &p, an_agent_commits_on_alpha(&w)).unwrap();
        let why = r.stopped.unwrap_or_else(|| panic!("{:?}", r.done)).reason;
        assert!(why.contains("No pull request was touched. Not done: "), "{why}");
        assert!(p.told(Report::ok(r.done)).done[0].starts_with("#2 is not folded into alpha here"));
        assert_eq!(w.forge.writes().len(), writes, "{why}");
        assert!(w.git.branch_exists("beta"), "{why}");

        let (here, there) = (heads(&w.work), heads(&w.origin));
        for b in ["gamma", "sigma", "alpha"] {
            let r = restack(&w.git, b).unwrap();
            assert!(matches!(&r, Restacked::Left { .. }), "{b}: {r:?}");
        }
        let r = murdock_core::stack::sync(&w.git, &w.forge).unwrap();
        let asks = r.stopped.unwrap_or_else(|| panic!("{:?}", r.done)).reason;
        assert_eq!((heads(&w.work), heads(&w.origin)), (here, there), "{asks}");
        assert!(w.files("delta").contains(&"beta-2".to_string()));

        // What sync asks for is what the fold said, and it works with the folder still there.
        let told = why.split('`').nth(1).unwrap();
        assert!(asks.contains(told), "{asks}");
        does_as_told(&w, &why);
        let r = murdock_core::stack::sync(&w.git, &w.forge).unwrap();
        assert!(r.stopped.is_none(), "{:?}", r.stopped);
        for b in ["alpha", "gamma", "delta", "sigma"] {
            let has = w.git.subjects("main", b).unwrap();
            assert_eq!(has.iter().filter(|s| *s == "late").count(), 1, "{b}: {has:?}");
            let files = sh(&w.work, &["ls-tree", "--name-only", b]);
            assert!(files.contains("beta-1") && files.contains("beta-2"), "{b}: {files}");
        }
    }
}

/// alpha, with no open pull request, got a commit while beta was folded into it, so it has the fold nowhere.
fn unfolded() -> World {
    let w = world([1, 2, 2, 2, 2]);
    w.forge.set_state("alpha", PrState::Declined);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let r = run_and_meanwhile(&w, &p, an_agent_commits_on_alpha(&w)).unwrap();
    assert!(r.stopped.is_some(), "{:?}", r.done);
    w
}

impl World {
    /// What sits on alpha has beta's code, here and on origin.
    fn keeps_the_fold(&self, how: &str) {
        for (at, b) in [(&self.work, "gamma"), (&self.work, "delta"), (&self.work, "sigma")]
            .into_iter()
            .chain([(&self.origin, "gamma"), (&self.origin, "delta")])
        {
            let files = sh(at, &["ls-tree", "--name-only", b]);
            assert!(files.contains("beta-1") && files.contains("beta-2"), "{how}: {b} in {at:?}: {files}");
        }
    }

    /// Why a sync stops, if it does. It takes the fold out of nothing.
    fn syncs(&self, how: &str) -> Option<String> {
        let r = murdock_core::stack::sync(&self.git, &self.forge).unwrap_or_else(|e| panic!("{how}: {e:#}"));
        self.keeps_the_fold(how);
        r.stopped.map(|s| s.reason)
    }

    /// The agent goes on as usual: alpha goes up and has an open pull request.
    fn alpha_opens(&self) {
        self.forge.set_state("alpha", PrState::Open);
        submit_up_to(&self.git, &self.forge, "alpha", false, &asks_nobody(&self.git)).unwrap();
    }

    fn alpha_merges(&self) {
        self.alpha_opens();
        merges(&self.origin, &self.forge, "alpha");
        sh(&self.origin, &["update-ref", "-d", "refs/heads/alpha"]);
    }

    fn no_folder_holds_alpha(&self) {
        let at = self.t.path().join("the agent's");
        sh(&self.work, &["worktree", "remove", "--force", at.to_str().unwrap()]);
    }
}

/// alpha lands without the fold. All that has beta's code keeps it, also where nothing else has it any more.
#[test]
fn a_parent_that_merges_without_the_fold_ends_no_wait() {
    for beta_goes in [false, true] {
        let w = unfolded();
        if beta_goes {
            w.forge.set_state("beta", PrState::Declined);
            deletes_here(&w.git, &w.forge, "beta").unwrap();
        }
        w.alpha_merges();
        let how = format!("beta goes: {beta_goes}");
        let why = w.syncs(&how).unwrap_or_else(|| panic!("{how}: it went on"));
        assert!(
            why.contains("gamma is not restacked: a fold made") && why.contains("rebase --onto"),
            "{why}"
        );
        assert_eq!(w.syncs(&how).as_ref(), Some(&why));
        does_as_told(&w, &why);
        assert_eq!(w.syncs(&how), None);
        assert!(w.files("delta").contains(&"beta-2".to_string()));
    }
}

/// A merge of alpha cannot be taken back, so it is refused before the host is asked, however it is pressed.
#[test]
fn a_parent_that_lacks_the_fold_is_not_merged() {
    use murdock_core::forge::{MergeRequest, rules::Merge};
    use murdock_core::stack::{branch_states, merge};
    let w = unfolded();
    w.alpha_opens();
    let infos = || branch_states(&w.git, &w.forge, &Store::load(&w.git).unwrap(), &[]).unwrap();
    let shown = merge::plan(&w.git, &w.forge, &infos(), "alpha").unwrap();
    let stop = shown.stop.clone().expect("it stops").describe();
    assert!(
        shown.steps.is_empty() && stop.contains("a fold made") && stop.contains("rebase --onto"),
        "{stop}"
    );
    let id = w.forge.pr("alpha").id;
    let one = merge::one(Some(&w.git), &w.forge, (id, "main"), &MergeRequest::default(), None, false);
    assert!(matches!(&one, Merge::Refused { why, .. } if why.to_string().contains("rebase --onto")));

    // Shown before the fold went.
    let mut store = Store::load(&w.git).unwrap();
    let waits = store.branches.get_mut("alpha").unwrap().not_here.take();
    store.save(&w.git, "before").unwrap();
    let before = merge::plan(&w.git, &w.forge, &infos(), "alpha").unwrap();
    assert_eq!(before.steps.len(), 1);
    store.branches.get_mut("alpha").unwrap().not_here = waits;
    store.save(&w.git, "after").unwrap();
    let r = merge::run_as(&w.git, &w.forge, &before, false).unwrap();
    assert!(r.stopped.is_some_and(|s| s.reason.contains("rebase --onto")));
    assert!(w.forge.merges().is_empty());

    does_as_told(&w, &stop);
    let shown = merge::plan(&w.git, &w.forge, &infos(), "alpha").unwrap();
    assert!(!shown.stop.is_some_and(|s| s.describe().contains("a fold made")));
}

/// Whatever becomes of alpha or of what sits on it, the wait goes on, or what ended it lost nothing.
fn ends_no_wait(hows: &[&str]) {
    use murdock_core::stack::{self, Restacked, left_reason, rename};
    let refused = |r: anyhow::Result<String>, how: &str| {
        let e = format!("{:#}", r.expect_err(how));
        assert!(e.contains("a fold made") && e.contains("rebase --onto"), "{how}: {e}");
    };
    for &how in hows {
        let w = unfolded();
        let mut stops = true;
        match how {
            "declined" => {}
            "reopened" => w.forge.set_state("alpha", PrState::Open),
            "tracked again" => drop(track(&w.git, "alpha", "main").unwrap()),
            "retargeted" => {
                sh(&w.work, &["branch", "low", "main"]);
                stack::retarget(&w.git, &w.forge, "alpha", "low", &goes_now(&w.forge, "alpha")).unwrap();
            }
            "renamed" => {
                let p = rename::plan(&w.git, Some(&w.forge), "alpha", "apple").unwrap();
                let r = rename::run(&w.git, Some(&w.forge), &p, true).unwrap();
                assert!(r.stopped.is_none(), "{:?}", r.stopped);
            }
            "deleted" => {
                let shown = stack::plan::delete(&w.git, &w.forge, "alpha").unwrap().blocked;
                refused(Err(anyhow::anyhow!(shown.unwrap_or_default())), how);
                refused(deletes_here(&w.git, &w.forge, "alpha"), how);
            }
            "cleaned up" => {
                w.no_folder_holds_alpha();
                sh(&w.work, &["checkout", "-q", "alpha"]);
                let status = stack::branch_status(&w.git, &w.forge).unwrap();
                sh(&w.work, &["checkout", "-q", "main"]);
                refused(stack::cleanup_merged_branch(&w.git, &status), how);
            }
            "its folder retired" => refused(
                stack::retire_worktree(&w.git, &w.forge, "alpha", &w.git.rev_parse("alpha").unwrap()),
                how,
            ),
            "deleted by git" => {
                w.no_folder_holds_alpha();
                sh(&w.work, &["branch", "-q", "-D", "alpha"]);
                let Restacked::Left { left, .. } = restack(&w.git, "alpha").unwrap() else { panic!("{how}") };
                w.keeps_the_fold(how);
                let why = left_reason(&left, "restack");
                assert!(why.contains("`git branch alpha "), "{why}");
                does_as_told(&w, &why);
                stops = false;
            }
            "trunk moved" => {
                adds(&w.work, "trunk");
                sh(&w.work, &["push", "-q", "origin", "main"]);
            }
            "gamma retargeted" => drop(track(&w.git, "gamma", "main").unwrap()),
            "another folded into it" => {
                sh(&w.work, &["checkout", "-q", "-b", "more", "alpha"]);
                adds(&w.work, "more-1");
                sh(&w.work, &["checkout", "-q", "main"]);
                track(&w.git, "more", "alpha").unwrap();
                w.no_folder_holds_alpha();
                refused(plan(&w.git, &w.forge, "more").map(|_| String::new()), how);
            }
            "folded itself" => {
                sh(&w.work, &["branch", "low", "main"]);
                track(&w.git, "low", "main").unwrap();
                track(&w.git, "alpha", "low").unwrap();
                w.no_folder_holds_alpha();
                refused(plan(&w.git, &w.forge, "alpha").map(|_| String::new()), how);
            }
            "beta folded again" | "beta renamed and folded again" => {
                w.no_folder_holds_alpha();
                let mut beta = "beta";
                if how != "beta folded again" {
                    let p = rename::plan(&w.git, Some(&w.forge), beta, "bet").unwrap();
                    beta = "bet";
                    assert!(rename::run(&w.git, Some(&w.forge), &p, true).unwrap().stopped.is_none());
                }
                restack(&w.git, beta).unwrap();
                let p = plan(&w.git, &w.forge, beta).unwrap();
                assert!(run(&w.git, &w.forge, &p, None).unwrap().stopped.is_none());
                stops = false;
            }
            _ => unreachable!("{how}"),
        }
        for b in ["alpha", "gamma", "sigma"] {
            drop(restack(&w.git, b));
            w.keeps_the_fold(how);
        }
        let why = w.syncs(how);
        assert_eq!(why.is_some(), stops, "{how}: {why:?}");
        assert_eq!(w.syncs(how), why, "{how}");
        if let Some(why) = why {
            does_as_told(&w, &why);
            assert_eq!(w.syncs(how), None, "{how}: {why}");
        }
    }
}

#[test]
fn a_parent_put_elsewhere_waits_on() {
    ends_no_wait(&["declined", "reopened", "tracked again", "retargeted", "renamed"]);
}

#[test]
fn a_parent_that_lacks_the_fold_is_not_taken_away() {
    ends_no_wait(&["deleted", "cleaned up", "its folder retired", "deleted by git"]);
}

#[test]
fn what_moves_around_the_parent_ends_no_wait() {
    ends_no_wait(&["trunk moved", "gamma retargeted", "another folded into it", "folded itself"]);
    ends_no_wait(&["beta folded again", "beta renamed and folded again"]);
}

/// gamma got a commit too, so it has not the fold here but what beta was. A restack would take that out of it.
#[test]
fn what_could_not_move_beside_its_parent_waits_too() {
    let w = world([1, 2, 2, 2, 2]);
    w.forge.set_state("alpha", PrState::Declined);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let (mut agent, work) = (an_agent_commits_on_alpha(&w), w.work.clone());
    let r = run_and_meanwhile(&w, &p, move || {
        agent();
        sh(&work, &["checkout", "-q", "gamma"]);
        adds(&work, "late-gamma");
        sh(&work, &["checkout", "-q", "main"]);
    });
    assert!(r.unwrap().stopped.is_some());
    let why = w.syncs("both").expect("it stops");
    does_as_told(&w, &why);
    assert_eq!(w.syncs("both"), None);
    assert!(w.files("gamma").contains(&"late-gamma".to_string()));
}

/// beta is folded, maybe twice, and stops each time. What got a commit meanwhile has what an earlier fold made, or
/// has it on origin alone. No sync takes that out of any of them.
fn keeps_what_stopped_folds_made(above: &str, commits: &[bool]) {
    let how = format!("{above} got a commit in {commits:?}");
    let w = world([1, 2, 2, 2, 2]);
    w.forge.set_state("alpha", PrState::Declined);
    let has_it = || {
        let all =
            [&w.work, &w.origin].into_iter().flat_map(|at| heads(at).into_iter().map(move |b| (at, b.0)));
        let has = |(at, b): &(&std::path::PathBuf, String)| {
            sh(at, &["ls-tree", "--name-only", b]).contains("beta-2")
        };
        all.filter(has).collect::<Vec<_>>()
    };
    for (nth, too) in commits.iter().enumerate() {
        restack(&w.git, "beta").unwrap();
        let p = plan(&w.git, &w.forge, "beta").unwrap_or_else(|e| panic!("{how}: {e:#}"));
        let (work, on) = (w.work.clone(), if *too { vec!["alpha", above] } else { vec!["alpha"] });
        let on: Vec<String> = on.into_iter().map(str::to_string).collect();
        let r = run_and_meanwhile(&w, &p, move || {
            for b in &on {
                sh(&work, &["checkout", "-q", b]);
                adds(&work, &format!("late-{b}-{nth}"));
            }
            sh(&work, &["checkout", "-q", "main"]);
        });
        assert!(r.unwrap().stopped.is_some(), "{how}");
    }
    let had = has_it();
    let syncs = || {
        let r = murdock_core::stack::sync(&w.git, &w.forge).unwrap_or_else(|e| panic!("{how}: {e:#}"));
        let has = has_it();
        let lost: Vec<_> = had.iter().filter(|b| !has.contains(b)).collect();
        assert!(lost.is_empty(), "{how}: taken out of {lost:?}: {:?}", r.done);
        r.stopped.map(|s| s.reason)
    };
    let why = syncs().unwrap_or_else(|| panic!("{how}: it went on"));
    does_as_told(&w, &why);
    assert_eq!(syncs(), None, "{how}");
    does_as_told(&w, &format!("`{} restack alpha`", murdock_core::brand::CLI));
    w.keeps_the_fold(&how);
    for b in ["alpha", "gamma", "delta", "sigma"] {
        let has = w.git.subjects("main", b).unwrap();
        for (nth, too) in commits.iter().enumerate() {
            let times = |of: &str| has.iter().filter(|h| **h == format!("late-{of}-{nth}")).count();
            let of_above = *too && (b == above || b == "delta" && above == "gamma");
            assert_eq!((times("alpha"), times(above)), (1, of_above.into()), "{how}: {b}: {has:?}");
        }
    }
}

#[test]
fn what_sits_on_the_first_of_two_stopped_folds_waits_too() {
    keeps_what_stopped_folds_made("gamma", &[false, true]);
    keeps_what_stopped_folds_made("gamma", &[true, true]);
}

#[test]
fn what_has_a_stopped_fold_on_origin_alone_keeps_it_there() {
    keeps_what_stopped_folds_made("sigma", &[true]);
    keeps_what_stopped_folds_made("sigma", &[true, true]);
    keeps_what_stopped_folds_made("sigma", &[false, true]);
}

/// Somebody pushes alpha as it is here over the fold that origin had.
#[test]
fn a_push_over_the_fold_ends_no_wait() {
    let w = world([1, 2, 2, 2, 2]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    run_and_meanwhile(&w, &p, an_agent_commits_on_alpha(&w)).unwrap();
    sh(&w.work, &["push", "-q", "--force", "origin", "alpha"]);
    let why = w.syncs("pushed over").expect("it stops");
    assert!(why.contains("rebase --onto"), "{why}");
    does_as_told(&w, &why);
    assert_eq!(w.syncs("pushed over"), None);
}

/// The same where origin has it: what the fold prints, and what sync asks for, go where alpha is checked out.
#[test]
fn what_brings_a_parent_level_names_the_folder_it_is_in() {
    for by_sync in [false, true] {
        let w = world([1, 2, 2, 2, 2]);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        let there = w.t.path().join("the agent's");
        let r = run_and_meanwhile(&w, &p, an_agent_commits_on_alpha(&w)).unwrap();
        let why = r.stopped.unwrap().reason;
        let asks = murdock_core::stack::sync(&w.git, &w.forge).unwrap().stopped.unwrap().reason;
        let says = format!("Pull alpha first, in {}, where it is checked out", there.display());
        assert!(asks.contains(&says), "{asks}");
        match by_sync {
            false => does_as_told(&w, &why),
            true => {
                murdock_core::stack::pull_remote(&unkept(&there), "alpha").unwrap();
                does_as_told(&w, "`murdock restack alpha`");
            }
        }
        let r = murdock_core::stack::sync(&w.git, &w.forge).unwrap();
        assert!(r.stopped.is_none(), "{:?}", r.stopped);
        for b in ["alpha", "gamma", "delta", "sigma"] {
            let has = w.git.subjects("main", b).unwrap();
            assert_eq!(has.iter().filter(|s| *s == "late").count(), 1, "{b}: {has:?}");
            let files = sh(&w.work, &["ls-tree", "--name-only", b]);
            assert!(files.contains("beta-1") && files.contains("beta-2"), "{b}: {files}");
        }
    }
}

/// Once alpha has had it, what is done to alpha after that is the person's own, and nothing waits any more.
#[test]
fn a_parent_brought_level_and_rewritten_stops_nothing() {
    let w = world([1, 2, 2, 2, 2]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let r = run_and_meanwhile(&w, &p, an_agent_commits_on_alpha(&w)).unwrap();
    let there = w.t.path().join("the agent's");
    does_as_told(&w, r.stopped.unwrap().reason.split(", then").next().unwrap());
    sh(&there, &["reset", "-q", "--soft", "main"]);
    sh(&there, &["commit", "-q", "-m", "all in one"]);
    let done = restack(&w.git, "alpha").unwrap();
    assert!(matches!(done, murdock_core::stack::Restacked::Done(_)), "{done:?}");
}

/// The person goes to another branch while the push runs. HEAD stays on that one, with its files as they were.
#[test]
fn a_fold_moves_no_head_that_left_the_branch_meanwhile() {
    for to in ["main", "gamma"] {
        let w = world([1, 2, 2, 2, 2]);
        sh(&w.work, &["checkout", "-q", "beta"]);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        assert!(p.checked_out);
        let work = w.work.clone();
        let r = run_and_meanwhile(&w, &p, move || drop(sh(&work, &["checkout", "-q", to]))).unwrap();
        assert!(r.stopped.is_none(), "{:?}", r.stopped);
        assert_eq!(w.git.current_branch().unwrap(), to);
        assert_eq!(sh(&w.work, &["status", "--porcelain"]), "");
        assert!(!w.git.branch_exists("beta"));
    }
}

/// The branch is all this checkout has then, so it stays.
#[test]
fn a_fold_moves_no_head_to_a_parent_that_another_worktree_took_meanwhile() {
    let w = world([1, 2, 2, 2, 2]);
    sh(&w.work, &["checkout", "-q", "beta"]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let (work, other) = (w.work.clone(), w.work.parent().unwrap().join("taken"));
    let at = other.clone();
    let takes = move || drop(sh(&work, &["worktree", "add", "-q", at.to_str().unwrap(), "alpha"]));
    let r = run_and_meanwhile(&w, &p, takes).unwrap();
    assert!(r.stopped.is_none(), "{:?}", r.stopped);
    assert!(r.done.iter().any(|l| l.starts_with("beta kept: alpha was checked out at")), "{r:?}");
    assert_eq!(w.git.current_branch().unwrap(), "beta");
    assert_eq!(sh(&other, &["symbolic-ref", "--short", "HEAD"]), "alpha");
    for at in [&w.work, &other] {
        assert_eq!(sh(at, &["status", "--porcelain"]), "");
    }
    assert_eq!(sh(&w.work, &["rev-parse", "alpha^{tree}"]), sh(&w.work, &["rev-parse", "beta^{tree}"]));
}

/// An agent took the folded branch up in a worktree of its own: it stays, and what is left of the fold is done.
#[test]
fn a_fold_keeps_a_branch_that_another_worktree_took_meanwhile() {
    let w = world([1, 2, 2, 2, 2]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let (work, at) = (w.work.clone(), w.work.parent().unwrap().join("taken"));
    let takes = move || drop(sh(&work, &["worktree", "add", "-q", at.to_str().unwrap(), "beta"]));
    let r = run_and_meanwhile(&w, &p, takes).unwrap();
    assert!(r.stopped.is_none(), "{:?}", r.stopped);
    assert!(r.done.iter().any(|l| l.starts_with("beta kept: it was checked out at")), "{r:?}");
    assert_ne!(w.forge.get_pr(p.pr.unwrap()).unwrap().state, PrState::Open, "{r:?}");
    let kept = Store::load(&w.git).unwrap().get("beta").cloned().unwrap();
    assert_eq!((kept.parent.as_str(), kept.base.as_str()), ("alpha", p.tip.as_str()));
}

/// It stands where it was, and git will not move the folder it is in.
#[test]
fn a_branch_whose_folder_cannot_move_stays_and_says_why() {
    for branch in ["alpha", "sigma"] {
        let w = world([1, 2, 2, 2, 2]);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        let (was, in_the_way, work) = (w.at(branch), w.work.join("beta-1"), w.work.clone());
        let at = in_the_way.clone();
        let r = run_and_meanwhile(&w, &p, move || {
            sh(&work, &["checkout", "-q", branch]);
            std::fs::write(&at, "mine").unwrap();
        });
        let why = r.unwrap().stopped.unwrap().reason;
        assert!(why.contains(&format!("{branch} is at")) && why.contains("beta-1"), "{why}");
        assert_eq!((w.at(branch), std::fs::read_to_string(&in_the_way).unwrap()), (was, "mine".into()));
        assert_eq!(w.git.branch_exists("beta"), branch == "alpha", "{why}");
        std::fs::remove_file(&in_the_way).unwrap();
        does_as_told(&w, &why);
        assert_eq!(w.at(branch), sh(&w.origin, &["rev-parse", branch]), "{why}");
    }
}

/// Origin is asked once more after the push: what somebody did to the folded branch meanwhile is named, no pull
/// request is touched, and the branch stays.
#[test]
fn what_somebody_did_to_the_folded_branch_while_it_went_is_named() {
    for has_pr in [true, false] {
        for did in ["put on", "taken off", "deleted"] {
            let w = only_pushed([1, 2, 2, 2, 2]);
            match has_pr {
                true => drop(submit_all(&w.git, &w.forge, &asks_nobody(&w.git)).unwrap()),
                false => drop(submit_up_to(&w.git, &w.forge, "alpha", false, &asks_nobody(&w.git)).unwrap()),
            }
            let (p, origin) = (plan(&w.git, &w.forge, "beta").unwrap(), w.origin.clone());
            let was = w.at("beta");
            let writes = w.forge.writes().len();
            // After origin took it, which `while_still` cannot hold.
            let lands = w.origin.join("hooks/post-receive");
            let at = match did {
                "put on" => {
                    puts_on(&origin, "beta", "theirs");
                    let theirs = sh(&origin, &["rev-parse", "beta"]);
                    sh(&origin, &["update-ref", "refs/heads/beta", &was]);
                    theirs
                }
                "taken off" => sh(&origin, &["rev-parse", "beta^"]),
                _ => String::new(),
            };
            let does = match at.is_empty() {
                true => "git update-ref -d refs/heads/beta".to_string(),
                false => format!("git update-ref refs/heads/beta {at}"),
            };
            write_hook(&lands, &format!("#!/bin/sh\ncat > /dev/null\n{does}\n"));
            let r = run(&w.git, &w.forge, &p, None).unwrap();
            let how = format!("{did}, {has_pr}");
            let why = r.stopped.unwrap_or_else(|| panic!("{how}: {:?}", r.done)).reason;
            let names = match did {
                "put on" => format!("somebody put {} \"theirs\" on beta", &at[..12]),
                "taken off" => format!("somebody took {} \"beta-2\" off beta", &was[..12]),
                _ => "somebody deleted beta on origin".to_string(),
            };
            assert!(why.contains(&names) && why.contains("No pull request was touched"), "{how}: {why}");
            assert_eq!(why.contains("#2 into alpha closes"), has_pr, "{how}: {why}");
            assert_eq!(w.forge.writes().len(), writes, "{how}");
            assert_eq!(w.at("beta"), was, "{how}");
            for b in if has_pr { &["alpha", "gamma", "delta", "sigma"][..] } else { &["alpha"] } {
                assert_eq!(w.at(b), sh(&w.origin, &["rev-parse", b]), "{how}: {b}");
            }
            if did == "put on" {
                does_as_told(&w, &why);
                assert_eq!(w.git.subjects("alpha", "beta").unwrap(), ["theirs"], "{why}");
            }
        }
    }
}

/// The host finds its head in the parent and calls it merged. A fold is done by that and no stop.
#[test]
fn a_folded_branch_that_the_host_merged_and_deleted_is_no_stop() {
    let w = std::rc::Rc::new(world([2; 5]));
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let deletes = "#!/bin/sh\ncat > /dev/null\ngit update-ref -d refs/heads/beta\n";
    write_hook(&w.origin.join("hooks/post-receive"), deletes);
    let host = w.clone();
    let r = run_and_meanwhile(&w, &p, move || host.forge.set_state("beta", PrState::Merged)).unwrap();
    assert!(r.stopped.is_none() && !w.git.branch_exists("beta"), "{r:?}");
}

#[test]
fn an_origin_that_takes_one_branch_at_a_time_gets_none_of_a_fold() {
    let w = world([1, 2, 2, 2, 2]);
    sh(&w.origin, &["config", "receive.advertiseAtomic", "false"]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let was = w.all();
    let said = format!("{:#}", run(&w.git, &w.forge, &p, None).unwrap_err());
    assert!(said.contains("nothing was changed") && said.contains("several branches in one push"), "{said}");
    assert_eq!(w.all(), was);
}

/// Where the folded branch or what sits on it was deleted there, a fold puts nothing back.
#[test]
fn a_fold_does_not_bring_back_a_branch_that_was_deleted_on_origin() {
    for branch in ["alpha", "gamma", "delta", "sigma"] {
        for fetched in [false, true] {
            let w = world([1, 2, 2, 2, 2]);
            let shown = plan(&w.git, &w.forge, "beta").unwrap();
            sh(&w.origin, &["update-ref", "-d", &format!("refs/heads/{branch}")]);
            if fetched {
                sh(&w.work, &["fetch", "-q", "--prune", "origin"]);
            }
            w.refuses(&shown, &[&format!("somebody deleted {branch} on origin")]);
        }
    }
}

/// The answer never came and origin cannot be asked: what is here stays, and nothing is said to be done.
#[test]
fn a_fold_whose_push_may_have_gone_is_kept_here_and_touches_no_pull_request() {
    for went in [true, false] {
        let w = world([1, 2, 2, 2, 2]);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        let origin = w.origin.clone();
        let mut r = None;
        unheard(&w.work, went, || {
            r = Some(run(&w.git, &w.forge, &p, None)?);
            Ok(())
        });
        let r = r.unwrap();
        let why = r.stopped.as_ref().unwrap().reason.clone();
        assert!(
            why.contains("may have taken this push") && why.contains("no pull request was touched"),
            "{why}"
        );
        assert!(why.contains("#2 into alpha closes") && why.contains("#3 goes to alpha"), "{why}");
        assert!(w.forge.declined().is_empty() && w.forge.pr("gamma").destination_branch == "beta");
        let sits = w.git.is_ancestor("alpha", "gamma") && w.git.is_ancestor("alpha", "sigma");
        assert!(sits && !w.git.branch_exists("beta"), "{why}");
        let is_there = ["alpha", "gamma", "sigma"].map(|b| sh(&origin, &["rev-parse", b]) == w.at(b));
        assert_eq!(is_there, [went; 3]);
        // Where it did land, that is from here, and no later push takes it for somebody else's.
        let pushed = Store::load(&w.git).unwrap().get("alpha").unwrap().pushed.last().unwrap().commit.clone();
        assert_eq!(pushed, w.at("alpha"));
        // As it says to go on.
        submit_all(&w.git, &w.forge, &asks_nobody(&w.git)).unwrap();
        assert!(["alpha", "gamma", "sigma"].iter().all(|b| sh(&origin, &["rev-parse", b]) == w.at(b)));
        assert_eq!(w.forge.pr("gamma").destination_branch, "alpha");
    }
}

#[test]
fn a_fold_stopped_at_a_pull_request_says_what_else_it_did_not_do() {
    for (how, so) in [("no", "which was not done"), ("timeout", "which may have been done")] {
        let w = world([1; 5]);
        let p = plan(&w.git, &w.forge, "beta").unwrap();
        w.forge.refuse_next("decline", 1, how);
        let r = run(&w.git, &w.forge, &p, None).unwrap();
        let why = r.stopped.unwrap().reason;
        assert!(why.contains("#2 into alpha closes") && why.contains(so), "{why}");
        assert!(why.ends_with("Not done either: #3 goes to alpha instead of beta"), "{why}");
        let is_there = |b: &&str| w.at(b) == sh(&w.origin, &["rev-parse", b]);
        assert!(["alpha", "gamma", "delta", "sigma"].iter().all(is_there));
    }
}

/// alpha lacks the fold then, and a push of all would send it without.
#[test]
fn a_fold_whose_answer_was_lost_levels_the_parent_before_it_pushes() {
    let w = world([1, 2, 2, 2, 2]);
    let p = plan(&w.git, &w.forge, "beta").unwrap();
    let answer = w.t.path().join("answer");
    write_hook(
        &answer,
        "#!/bin/sh\ngit receive-pack --advertise-refs \"$1\"\ncat > /dev/null\nmv \"$1\" \"$1.aside\"\nexit 1\n",
    );
    sh(&w.work, &["config", "remote.origin.receivepack", answer.to_str().unwrap()]);
    let r = run_and_meanwhile(&w, &p, an_agent_commits_on_alpha(&w)).unwrap();
    std::fs::rename(w.t.path().join("origin.git.aside"), &w.origin).unwrap();
    sh(&w.work, &["config", "--unset", "remote.origin.receivepack"]);
    let why = r.stopped.unwrap().reason;
    let at = |s: &str| why.find(s).unwrap_or_else(|| panic!("no {s}: {why}"));
    assert!(at("rebase --onto") < at("restack alpha") && at("restack alpha") < at("push --all"), "{why}");
    assert!(at("push --all") < at("do the rest on the host after that"), "{why}");
}
