//! Law: a push of my own branch is never refused over a stranger's pull request, one from a repository that is
//! neither origin nor mine, and asks first exactly where that one is open and goes elsewhere, and
//! either it has the name of a branch that the push makes on origin, or a commit that goes up is in it. The plan
//! then names it and counts the commits that others wrote. With no yes nothing changes, with one it goes, and the
//! next push asks nothing.
//!
//! Source: decided 2026-12-22; `docs/stacking-model.md` decision 7, "A stranger's work is asked about".
//! Domain: a branch cut from main, from a teammate's branch, or from bob's as he had it; one to four of: a commit
//! of mine, one under another address, a teammate's commit picked, their branch merged in, main merged in or
//! rebased on, bob's merged in with a fast-forward or without, bob's commit picked, a push by hand, an amend, my
//! fork rebased on the project; renamed or not, tracked before or not. bob's pull request with the same name or
//! another, open, merged or declined, into main or into mine; he pushed again since or not. Beside it a merged one
//! of the same name from somebody else, and a bot's from the project's main to mine. On each host; one branch or all.
//! Held apart: commits of his that got another ID here, which nothing claims; an `upstream` with another name; a
//! fold (`oracle_stack_fold`); a sync (`oracle_stack_sync`).
//! Reference: the commits that go, as sets of IDs read from the repositories of origin, the project and bob.
//! Production path: `stack::plan::{push, push_all}`, `stack::{submit_current_branch, submit_all}`.
//! Prove it rejects: a closed one that counts, a name that counts where origin has the branch, his commits left
//! out, and a pull request into mine that counts each fail it.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, PrState, ProviderKind};
use murdock_core::stack::{PutsBack, fold, plan, track};
use proptest::prelude::*;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum From {
    Main,
    Teammates,
    Bobs,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Do {
    Mine,
    OtherAddress,
    PickTeammates,
    MergeTeammates,
    MergeMain,
    RebaseMain,
    TakeBobs { ff: bool },
    PickBobs,
    PushByHand,
    Amend,
    RebaseProject,
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    from: From,
    does: Vec<Do>,
    renamed: bool,
    tracked: bool,
    all: bool,
    same_name: bool,
    theirs: PrState,
    into_mine: bool,
    pushed_again: bool,
    old: bool,
}

fn case() -> impl Strategy<Value = Case> {
    let does = prop_oneof![
        3 => Just(Do::Mine),
        1 => Just(Do::OtherAddress),
        1 => Just(Do::PickTeammates),
        1 => Just(Do::MergeTeammates),
        1 => Just(Do::MergeMain),
        1 => Just(Do::RebaseMain),
        2 => any::<bool>().prop_map(|ff| Do::TakeBobs { ff }),
        1 => Just(Do::PickBobs),
        2 => Just(Do::PushByHand),
        1 => Just(Do::Amend),
        1 => Just(Do::RebaseProject),
    ];
    (
        prop::sample::select(ProviderKind::ALL.to_vec()),
        prop_oneof![3 => Just(From::Main), 1 => Just(From::Teammates), 2 => Just(From::Bobs)],
        prop::collection::vec(does, 1..=4),
        any::<[bool; 4]>(),
        prop_oneof![3 => Just(PrState::Open), 1 => Just(PrState::Merged), 1 => Just(PrState::Declined)],
        prop::bool::weighted(0.2),
        any::<[bool; 2]>(),
    )
        .prop_map(
            |(
                host,
                from,
                does,
                [renamed, tracked, all, same_name],
                theirs,
                into_mine,
                [pushed_again, old],
            )| {
                Case {
                    host,
                    from,
                    does,
                    renamed,
                    tracked,
                    all: all && tracked,
                    same_name,
                    theirs,
                    into_mine,
                    pushed_again,
                    old,
                }
            },
        )
}

fn by(dir: &Path, who: &str, file: &str) {
    std::fs::write(dir.join(file), file).unwrap();
    sh(dir, &["add", file]);
    sh(dir, &["commit", "-q", "--author", &format!("{who} <{who}@example.com>"), "-m", file]);
}

fn ids(dir: &Path, of: &str) -> BTreeSet<String> {
    sh(dir, &["rev-list", of, "--"]).lines().map(str::to_string).collect()
}

fn pushes(c: &Case) -> Result<(), TestCaseError> {
    let (t, work, git) = repo();
    let origin = t.path().join("origin.git");
    let forge = FakeForge::new(c.host);
    forge.moves_refs(&origin);
    // `sh` commits as t@example.com, whatever the repository says.
    sh(&work, &["config", "user.email", "t@example.com"]);
    let clone = |name: &str| {
        sh(t.path(), &["clone", "-q", origin.to_str().unwrap(), name]);
        t.path().join(name)
    };
    let (ann, bob, project) = (clone("ann"), clone("bob"), clone("project"));
    sh(&ann, &["checkout", "-q", "-b", "anns"]);
    by(&ann, "ann", "anns-1");
    sh(&ann, &["push", "-q", "origin", "anns"]);
    sh(&ann, &["checkout", "-q", "main"]);
    sh(&bob, &["checkout", "-q", "-b", "fix-login"]);
    by(&bob, "bob", "bobs-1");
    by(&bob, "bob", "bobs-2");
    by(&project, "eve", "project-1");
    sh(&work, &["remote", "add", "upstream", project.to_str().unwrap()]);
    sh(&work, &["fetch", "-q", bob.to_str().unwrap(), "fix-login:refs/taken/bobs"]);
    sh(&work, &["fetch", "-q", "--all"]);

    let mine = if c.same_name { "fix-login" } else { "my-fix" };
    let first = if c.renamed { "wip" } else { mine };
    let start = match c.from {
        From::Main => "main",
        From::Teammates => "origin/anns",
        From::Bobs => "refs/taken/bobs",
    };
    sh(&work, &["checkout", "-q", "--no-track", "-b", first, start]);
    if c.from == From::Main {
        by(&work, "t", "mine-0");
    }
    if c.renamed {
        sh(&work, &["branch", "-m", mine]);
    }
    if c.tracked {
        track(&git, mine, "main").unwrap();
    }
    let mut done = BTreeSet::new();
    for (n, does) in c.does.iter().enumerate() {
        let once = done.insert(format!("{does:?}"));
        match does {
            Do::Mine => by(&work, "t", &format!("mine-{}", n + 1)),
            Do::OtherAddress => by(&work, "me", &format!("mine-{}", n + 1)),
            Do::PickTeammates if once && !work.join("anns-1").exists() => {
                drop(sh(&work, &["cherry-pick", "origin/anns"]))
            }
            Do::MergeTeammates if !done.contains("PickTeammates") => {
                sh(&work, &["merge", "-q", "--no-edit", "origin/anns"]);
            }
            Do::MergeMain | Do::RebaseMain if once => {
                by(&ann, "ann", &format!("main-{n}"));
                sh(&ann, &["push", "-q", "origin", "main"]);
                sh(&work, &["fetch", "-q", "origin"]);
                match does {
                    Do::MergeMain => sh(&work, &["merge", "-q", "--no-edit", "origin/main"]),
                    _ => sh(&work, &["rebase", "-q", "origin/main"]),
                };
            }
            Do::TakeBobs { ff } if !done.contains("PickBobs") => {
                let how = if *ff { "--ff" } else { "--no-ff" };
                sh(&work, &["merge", "-q", how, "--no-edit", "refs/taken/bobs"]);
            }
            Do::PickBobs if once && !work.join("bobs-1").exists() => {
                sh(&work, &["cherry-pick", "refs/taken/bobs~1"]);
            }
            Do::PushByHand => drop(sh(&work, &["push", "-q", "--force", "origin", mine])),
            Do::Amend => {
                let said = format!("amended {n}");
                sh(&work, &["commit", "-q", "--amend", "-m", &said]);
            }
            Do::RebaseProject if once => drop(sh(&work, &["rebase", "-q", "upstream/main"])),
            _ => {}
        }
    }

    if c.pushed_again {
        by(&bob, "bob", "bobs-3");
    }
    let id = forge.open_from_fork("bob", "fix-login", if c.into_mine { mine } else { "main" });
    forge.set_source_commit("fix-login", &sh(&bob, &["rev-parse", "HEAD"]));
    forge.set_state("fix-login", c.theirs);
    if c.old {
        // Somebody's of long ago, which had what my branch has now.
        let old = forge.open_from_fork("eve", mine, "main");
        forge.ended(old, PrState::Merged, &sh(&work, &["rev-parse", "HEAD"]));
    }
    forge.open_from_fork("pull[bot]", "main", "main");
    forge.set_source_commit("main", &sh(&project, &["rev-parse", "HEAD"]));

    let there: BTreeSet<String> = ids(&origin, "--all").union(&ids(&project, "--all")).cloned().collect();
    let goes: BTreeSet<String> = ids(&work, "HEAD").difference(&there).cloned().collect();
    let tip = sh(&work, &["rev-parse", "HEAD"]);
    let refs = || sh(&origin, &["for-each-ref"]);
    let on_origin = git.remote_tip("origin", mine);
    let makes_it = c.same_name && !on_origin.as_ref().is_some_and(|at| ids(&work, "HEAD").contains(at));
    let has_his = !c.pushed_again && goes.iter().any(|g| ids(&bob, "HEAD").contains(g));
    let asks = c.theirs == PrState::Open && !c.into_mine && (makes_it || has_his);

    let shown = match c.all {
        true => plan::push_all(&git, &forge).unwrap(),
        false => plan::push(&git, &forge, mine, None).unwrap(),
    };
    prop_assert_eq!(&shown.blocked, &None, "refused");
    let about: Vec<&String> = shown.notes.iter().filter(|n| plan::asks_first(n)).collect();
    // Named and not asked about: it goes into mine, which loses commits on origin.
    let loses = on_origin.is_some_and(|at| !ids(&work, "HEAD").contains(&at));
    let says = format!("{mine}: bob's open #{id} goes into it, and may show other commits then");
    let (named, about): (Vec<&String>, Vec<&String>) = about.into_iter().partition(|n| **n == says);
    prop_assert_eq!(
        named.len(),
        usize::from(c.theirs == PrState::Open && c.into_mine && loses),
        "{:?}",
        shown
    );
    prop_assert_eq!(about.len(), usize::from(asks), "{:?}", shown);
    if asks {
        let me = |sha: &&String| sh(&work, &["show", "-s", "--format=%ae", sha]) == "t@example.com";
        let others = goes.iter().filter(|g| !me(g)).count();
        let count = match (goes.len(), others) {
            (0, _) => "No new commit goes up".to_string(),
            (1, _) => "The one commit that goes up is by ".to_string(),
            (n, 0) => format!("The {n} commits that go up are by you"),
            (n, _) => format!("Of the {n} commits that go up, {others} by "),
        };
        let by = if others > 0 || goes.is_empty() { "" } else { "by you" };
        let says = about[0];
        let who = says.contains(&format!("bob's open #{id} ")) && says.starts_with(mine);
        prop_assert!(who && says.contains(&count) && says.contains(by), "{says}; {count}{by}");
    }

    let push = |asks: &murdock_core::stack::asked::Asks| match c.all {
        true => submit_all(&git, &forge, asks),
        false => submit_current_branch(&git, &forge, None, false, asks),
    };
    let ours = || forge.list_open_prs().unwrap().into_iter().filter(|p| p.author_is_me).count();
    let was = refs();
    if asks {
        let e = push(&asks_nobody(&git)).unwrap_err();
        prop_assert!(e.is::<PutsBack>() && format!("{e:#}").contains(&format!("#{id}")), "{e:#}");
        prop_assert_eq!((refs(), ours()), (was, 0), "it asked and went");
    }
    let mut told = asks_nobody(&git);
    told.puts_back = shown.asks.puts_back;
    let went = push(&told);
    prop_assert!(went.as_ref().is_ok_and(|r| r.stopped.is_none()), "{went:?}");
    prop_assert_eq!((sh(&origin, &["rev-parse", mine]), ours()), (tip, 1), "{:?}", went);
    prop_assert_eq!(forge.get_pr(id).unwrap().state, c.theirs);

    by(&work, "t", "one-more");
    let again = push(&asks_nobody(&git));
    prop_assert!(again.as_ref().is_ok_and(|r| r.stopped.is_none()), "asked twice: {again:?}");
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_push_of_mine_goes_and_asks_only_about_a_strangers_open_pull_request(c in case()) {
        pushes(&c)?;
    }

    #[test]
    fn and_so_does_the_other_half_of_the_cases(c in case()) {
        pushes(&c)?;
    }
}

/// bob's open one goes to `under`, which is mine, and his commit is on what sits on it. That is asked about, by its
/// name or not, until `under` has his commit too: then it went there as he meant it.
#[test]
fn one_into_the_branch_under_it_is_taken_in_only_where_that_has_its_commits() {
    for (name, took) in [("fix-login", false), ("try-it", false), ("try-it", true)] {
        let (t, work, git) = repo();
        let (forge, origin) = (FakeForge::new(ProviderKind::GitHub), t.path().join("origin.git"));
        forge.moves_refs(&origin);
        sh(&work, &["checkout", "-q", "-b", "under", "main"]);
        by(&work, "t", "mine-1");
        track(&git, "under", "main").unwrap();
        submit_current_branch(&git, &forge, None, false, &asks_nobody(&git)).unwrap();
        sh(&work, &["checkout", "-q", "-b", name]);
        by(&work, "bob", "bobs-1");
        track(&git, name, "under").unwrap();
        forge.open_from_fork("bob", "fix-login", "under");
        forge.set_source_commit("fix-login", &sh(&work, &["rev-parse", "HEAD"]));
        if took {
            sh(&work, &["branch", "-f", "under", name]);
            by(&work, "t", "mine-2");
        }
        let went = submit_all(&git, &forge, &asks_nobody(&git));
        let his = sh(&origin, &["log", "--all", "--author=bob@example.com", "--format=%s"]);
        assert_eq!(went.is_err_and(|e| e.is::<PutsBack>()), !took, "{name}");
        assert_eq!(his.is_empty(), !took, "{name}: {his}");
    }
}

/// bob's commit is on the branch that is folded. A fold sends it, so it asks as a push does, and goes with the yes.
#[test]
fn a_fold_asks_about_a_strangers_commit() {
    let (t, work, git) = repo();
    let (forge, origin) = (FakeForge::new(ProviderKind::GitHub), t.path().join("origin.git"));
    forge.moves_refs(&origin);
    for (b, on) in [("low", "main"), ("high", "low")] {
        sh(&work, &["checkout", "-q", "-b", b, on]);
        by(&work, "t", b);
        track(&git, b, on).unwrap();
    }
    submit_all(&git, &forge, &asks_nobody(&git)).unwrap();
    by(&work, "bob", "bobs-1");
    let id = forge.open_from_fork("bob", "fix-login", "main");
    forge.set_source_commit("fix-login", &sh(&work, &["rev-parse", "HEAD"]));
    let plan = fold::plan(&git, &forge, "high").unwrap();
    let about: Vec<u64> = plan.puts_back.iter().filter_map(|b| Some(b.theirs.as_ref()?.pr)).collect();
    assert_eq!(about, [id], "{plan:?}");
}

/// A partial clone holds no commit of a stranger's, and a push asks origin for none of them.
#[test]
fn a_partial_clone_fetches_nothing_of_a_strangers() {
    let (t, work, _) = repo();
    let (forge, origin) = (FakeForge::new(ProviderKind::GitHub), t.path().join("origin.git"));
    for (k, v) in [("uploadpack.allowFilter", "true"), ("uploadpack.allowAnySHA1InWant", "true")] {
        sh(&origin, &["config", k, v]);
    }
    sh(&work, &["checkout", "-q", "-b", "theirs"]);
    by(&work, "bob", "bobs-1");
    sh(&work, &["push", "-q", "origin", "HEAD:refs/pull/1/head"]);
    let id = forge.open_from_fork("bob", "theirs", "main");
    let head = sh(&work, &["rev-parse", "HEAD"]);
    // The whole ID, which `set_source_commit` cuts.
    forge.ended(id, PrState::Open, &head);
    let url = format!("file://{}", origin.display());
    sh(t.path(), &["clone", "-q", "--filter=blob:none", &url, "partial"]);
    let at = t.path().join("partial");
    sh(&at, &["config", "user.email", "t@example.com"]);
    sh(&at, &["config", "user.name", "t"]);
    sh(&at, &["checkout", "-q", "-b", "mine"]);
    by(&at, "t", "mine-1");
    let git = unkept(&at);
    track(&git, "mine", "main").unwrap();
    let packs = || {
        let all = std::fs::read_dir(at.join(".git/objects/pack")).unwrap();
        all.filter(|f| f.as_ref().unwrap().path().extension().is_some_and(|x| x == "pack")).count()
    };
    let was = packs();
    plan::push(&git, &forge, "mine", None).unwrap();
    assert_eq!(packs(), was, "it fetched a stranger's commit");
}
