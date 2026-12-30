//! What a git question costs in processes, counted through `trace::Flow` — the numbers behind
//! `docs/robustness.md` C2 and C3, kept here so they cannot creep back up.

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, ProviderKind};
use murdock_core::git::Git;
use murdock_core::stack::{
    Store, branch_states, branch_status, branches as all_branches, plan, restack, swallowed, tidy, track,
};
use murdock_core::trace::{Flow, Outcome};

mod support;
use support::*;

/// `landed_prefix` costs a handful of processes whatever the branch's length: a question to git for
/// every commit of the range would make a restack of a long branch read as hung.
#[test]
fn the_landed_prefix_of_a_long_branch_costs_a_fixed_handful_of_processes() {
    let cost = |commits: usize, old: bool| {
        let (_t, work, git) = repo();
        sh(&work, &["checkout", "-q", "-b", "feat"]);
        for i in 0..commits {
            commit(&work, &format!("f{i}.txt"), "x\n", &format!("feat: {i}"));
        }
        track(&git, "feat", "main").unwrap();
        // The parent moves on, so the restack has a prefix question to ask.
        sh(&work, &["checkout", "-q", "main"]);
        commit(&work, "m.txt", "m\n", "main: moves on");
        sh(&work, &["checkout", "-q", "feat"]);
        let base = Store::load(&git).unwrap().get("feat").unwrap().base.clone();
        let asked = Git::open(git.root()).unwrap();
        let asked = if old { asked.as_old(None) } else { asked };

        let flow = Flow::start("test", "landed_prefix");
        let landed = asked.landed_prefix("feat", "main", &base).unwrap();
        let cost = flow.cost();
        flow.end(Outcome::Ok);
        assert_eq!(landed, None, "nothing of feat is in main");
        assert!(
            matches!(restack(&git, "feat").unwrap(), murdock_core::stack::Restacked::Done(d) if d == ["feat"])
        );
        cost.git()
    };
    // A git before 2.40 has no word for the base of a merge, and is given commits that have it in common.
    for (old, most) in [(false, 9), (true, 8)] {
        let few = cost(5, old);
        assert!(few <= most && few == cost(30, old), "{few}");
    }
}

/// The in-memory merge that decides `conflicts with main` is asked on every list load for
/// every branch behind an open pull request of mine; its answer only changes when a tip moves.
#[test]
fn whether_two_tips_conflict_is_asked_of_git_once_per_pair() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "a.txt", "one\nfeat\n", "feat: two");
    sh(&work, &["checkout", "-q", "main"]);
    commit(&work, "a.txt", "one\nmain\n", "main: two");
    let (main, feat) = (sh(&work, &["rev-parse", "main"]), sh(&work, &["rev-parse", "feat"]));

    let flow = Flow::start("test", "would_conflict");
    assert!(git.would_conflict_at(&main, &feat).unwrap(), "the same line changed both ways");
    let first = flow.cost().git();
    assert!(git.would_conflict_at(&main, &feat).unwrap());
    assert_eq!(flow.cost().git(), first, "the second answer is the memo's");
    // A clone of the handle shares the memo: the session hands clones to its readers.
    assert!(git.clone().would_conflict_at(&main, &feat).unwrap());
    assert_eq!(flow.cost().git(), first);
    flow.end(Outcome::Ok);
}

/// The tidy of every refresh asked four processes for each branch, and left a commit behind for each.
#[test]
fn a_tidy_asks_nothing_of_a_branch_where_nothing_moved_and_leaves_one_commit_where_it_asks() {
    let (_t, work, git) = repo();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let cost = || {
        let flow = Flow::start("test", "tidy");
        tidy(&git, &forge).unwrap();
        let cost = flow.cost().git();
        flow.end(Outcome::Ok);
        cost
    };
    let costs = [1, 2, 3, 4].map(|n| {
        let branch = format!("feat-{n}");
        sh(&work, &["checkout", "-q", "-b", &branch, "main"]);
        adds(&work, &branch);
        track(&git, &branch, "main").unwrap();
        // A new one is asked once whether it stands on its base.
        cost();
        cost()
    });
    assert_eq!(costs, [costs[0]; 4]);

    sh(&work, &["checkout", "-q", "main"]);
    adds(&work, "main-moves");
    let probe = |on: &str| {
        let base = Store::load(&git).unwrap().get(on).unwrap().base.clone();
        git.is_merged_into(on, "main", &base).unwrap()
    };
    assert!(!probe("feat-1"));
    let made = sh(&work, &["fsck", "--unreachable", "--no-reflogs"]);
    let made: Vec<&str> = made.lines().filter_map(|l| l.strip_prefix("unreachable commit ")).collect();
    let [made] = made[..] else { panic!("{made:?}") };
    // Not the time of day, by which the same question a second later made another.
    assert_eq!(sh(&work, &["log", "-1", "--format=%at %ct", made]), "4102444800 4102444800");
}

/// Whether a branch that others land on is a base was asked of git twice for each, though the commits it has over
/// trunk, which are read for all in one go, say that it is none.
#[test]
fn the_list_costs_the_same_however_many_short_branches_others_land_on() {
    let cost = |stacks: usize, not_here: bool| {
        let (_t, work, git) = repo();
        for n in 0..stacks {
            let (under, over) = (format!("under-{n}"), format!("over-{n}"));
            sh(&work, &["checkout", "-q", "-b", &under, "main"]);
            adds(&work, &under);
            sh(&work, &["checkout", "-q", "-b", &over]);
            adds(&work, &over);
            track(&git, &under, "main").unwrap();
            track(&git, &over, &under).unwrap();
        }
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        if not_here {
            forge.create_pr(&opens("theirs", "main")).unwrap();
            forge.create_pr(&opens("on-theirs", "theirs")).unwrap();
        }
        let store = Store::load(&git).unwrap();
        let flow = Flow::start("test", "list");
        let rows = branch_states(&git, &forge, &store, &[]).unwrap();
        let cost = flow.cost().git();
        flow.end(Outcome::Ok);
        assert!(rows.len() == 2 * (stacks + not_here as usize) && rows.iter().all(|r| !r.base));
        cost
    };
    assert_eq!(cost(2, false), cost(6, false));
    let one = cost(2, true) - cost(2, false);
    assert!(
        one <= 3,
        "a branch that is not here cost {one}: a remote, a tag and a commit of its name are looked for"
    );
}

/// A Mac's git cannot count for each branch, and was started for each: 1,095 times for a list of 300.
#[test]
fn an_old_git_is_started_no_more_often_for_more_branches() {
    let cost = |branches: usize| {
        let (_t, work, git) = repo();
        for n in 0..branches {
            sh(&work, &["checkout", "-q", "-b", &format!("own-{n}"), "main"]);
            adds(&work, &format!("own-{n}"));
        }
        sh(&work, &["push", "-q", "origin", "--all"]);
        let git = Git::open(git.root()).unwrap().as_old(None);
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let store = Store::load(&git).unwrap();
        let flow = Flow::start("test", "list");
        let rows = branch_states(&git, &forge, &store, &[]).unwrap();
        let list = flow.cost().git();
        assert_eq!(branch_status(&git, &forge).unwrap().merged_away, Vec::<String>::new());
        let status = flow.cost().git() - list;
        assert_eq!(all_branches(&git, &store).unwrap().len(), branches);
        let cost = (list, status, flow.cost().git() - list - status);
        flow.end(Outcome::Ok);
        assert!(rows.len() == branches && rows.iter().all(|r| r.destinations.contains(&"main".into())));
        cost
    };
    assert_eq!(cost(4), cost(25));
}

/// Branches that landed and stay, as a worktree holds them, were asked of every place of every untracked one: 3,610
/// processes for 30 and 20.
#[test]
fn the_list_costs_the_same_however_many_landed_branches_stay() {
    let cost = |kept: usize| {
        let (t, work, git) = repo();
        for n in 0..kept {
            let branch = format!("done-{n}");
            sh(&work, &["checkout", "-q", "-b", &branch, "main"]);
            adds(&work, &branch);
            track(&git, &branch, "main").unwrap();
            sh(&work, &["checkout", "-q", "main"]);
            sh(&work, &["merge", "-q", "--ff-only", &branch]);
            let at = t.path().join(&branch);
            sh(&work, &["worktree", "add", "-q", "--no-checkout", at.to_str().unwrap(), &branch]);
        }
        for n in 0..4 {
            sh(&work, &["checkout", "-q", "-b", &format!("own-{n}"), "main"]);
            adds(&work, &format!("own-{n}"));
        }
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let store = Store::load(&git).unwrap();
        let flow = Flow::start("test", "list");
        let rows = branch_states(&git, &forge, &store, &[]).unwrap();
        let cost = flow.cost().git();
        flow.end(Outcome::Ok);
        assert_eq!(rows.iter().filter(|r| r.facts.merged_by_git).count(), kept);
        assert_eq!(rows.iter().filter(|r| r.destinations.contains(&"main".to_string())).count(), 4);
        cost
    };
    assert_eq!(cost(5), cost(30));
}

/// A branch from far back made the history longer than is read, so that every other pair was asked of git.
#[test]
fn one_branch_far_back_leaves_the_others_their_history() {
    let cost = |far_back: bool| {
        let (_t, work, git) = repo();
        let mut said = String::new();
        for n in 0..20_050 {
            let from = if n == 0 { "from refs/heads/main^0\n" } else { "" };
            let at = 1_700_000_000 + n * 3600;
            said += &format!(
                "commit refs/heads/long\ncommitter T <t@example.com> {at} +0000\ndata 1\nc\n{from}\n"
            );
        }
        let mut import = std::process::Command::new("git");
        import.arg("-C").arg(&work).args(["fast-import", "--quiet"]).stdin(std::process::Stdio::piped());
        let mut import = import.spawn().unwrap();
        std::io::Write::write_all(&mut import.stdin.take().unwrap(), said.as_bytes()).unwrap();
        assert!(import.wait().unwrap().success());
        sh(&work, &["reset", "-q", "--hard", "long"]);
        sh(&work, &["branch", "-q", "-D", "long"]);
        sh(&work, &["push", "-q", "origin", "main"]);
        let landed = (1..=10).map(|n| (format!("landed-{n}"), format!("main~{n}")));
        for (branch, at) in landed.chain(far_back.then(|| ("far-back".into(), "main~20045".into()))) {
            sh(&work, &["branch", "-q", &branch, &at]);
            track(&git, &branch, "main").unwrap();
        }
        sh(&work, &["checkout", "-q", "-b", "own", "main"]);
        adds(&work, "own");
        let flow = Flow::start("test", "push");
        assert_eq!(swallowed(&git, &Store::load(&git).unwrap(), "own", "main").unwrap(), None);
        let cost = flow.cost().git();
        flow.end(Outcome::Ok);
        cost
    };
    let (without, with) = (cost(false), cost(true));
    // How far a history goes, and the one asked alone, in the branch and in where it goes.
    assert!(with <= without + 3, "{without}, and with one far back {with}");
}

/// Each branch of a push was asked of every tracked one, three processes and more for each.
#[test]
fn a_push_of_a_stack_costs_the_same_however_many_others_are_tracked() {
    let cost = |others: usize| {
        let (_t, work, git) = repo();
        for n in 0..others {
            let branch = format!("other-{n}");
            sh(&work, &["checkout", "-q", "-b", &branch, "main"]);
            adds(&work, &branch);
            track(&git, &branch, "main").unwrap();
        }
        sh(&work, &["checkout", "-q", "main"]);
        let mut under = "main".to_string();
        for branch in ["one", "two", "three"] {
            sh(&work, &["checkout", "-q", "-b", branch]);
            adds(&work, branch);
            track(&git, branch, &under).unwrap();
            under = branch.to_string();
        }
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let flow = Flow::start("test", "push");
        let plan = plan::push_stack(&git, &forge, "three").unwrap();
        let cost = flow.cost().git();
        flow.end(Outcome::Ok);
        assert!(plan.blocked.is_none(), "{plan:?}");
        cost
    };
    assert_eq!(cost(2), cost(20));
}

/// Every refresh asked again whether each branch has landed, though nothing had moved, and tidying and the list asked it
/// at the same time, each for itself.
#[test]
fn whether_a_branch_landed_is_asked_of_git_once_until_one_of_them_moves() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    adds(&work, "feat");
    let base = sh(&work, &["rev-parse", "main"]);
    sh(&work, &["checkout", "-q", "main"]);
    adds(&work, "main-moves");
    let cost = |times: usize| {
        let asked = vec![("feat".to_string(), "main".to_string(), base.clone()); times];
        // The refs are read before, as whoever asks has read them.
        git.rev_parse("main").unwrap();
        let flow = Flow::start("test", "landed");
        let said: Vec<bool> = git.merged_among(&asked).into_iter().map(Result::unwrap).collect();
        let cost = flow.cost().git();
        flow.end(Outcome::Ok);
        assert!(said.iter().all(|s| *s == said[0]));
        (said[0], cost)
    };
    let (landed, first) = cost(8);
    assert!(!landed && first <= 4, "eight that ask the same at once cost {first}");
    assert_eq!(cost(1), (false, 0), "nothing moved");
    sh(&work, &["merge", "-q", "--squash", "feat"]);
    sh(&work, &["commit", "-q", "-m", "feat as one"]);
    assert!(cost(1).0, "main has it now");
    assert_eq!(cost(1), (true, 0));
    sh(&work, &["checkout", "-q", "feat"]);
    adds(&work, "more");
    assert!(!cost(1).0, "feat has one more");
}
