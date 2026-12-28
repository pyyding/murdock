//! Whom the push of a local pull request asks to review it: exactly the ones its plan named. They are
//! the ones chosen for it, else the host's default reviewers, else the repository's own list. The
//! pull request opens whatever the host says to them.

use murdock_core::config::RepoRef;
use murdock_core::flow::{Next, Report};
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, Member, ProviderKind, PullRequest};
use murdock_core::git::Git;
use murdock_core::git::journal::Recording;
use murdock_core::stack::asked::{self, By, ToAsk, rechosen};
use murdock_core::stack::plan::{self, Plan};
use murdock_core::stack::{Opened, Store, Submitted, rename, submit_local, submit_stack};
use proptest::prelude::*;

mod support;
use support::*;

fn host(default: &str) -> FakeForge {
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    forge.asks_by_default(default);
    forge
}

fn member(forge: &FakeForge, name: &str) -> Member {
    forge.members().unwrap().into_iter().find(|m| m.name == name).unwrap()
}

fn names(pr: &PullRequest) -> Vec<&str> {
    pr.reviewers.iter().map(|r| r.name.as_str()).collect()
}

fn planned(git: &Git, forge: &FakeForge) -> Plan {
    plan::push(git, forge, "feat-a", Some("main")).unwrap()
}

fn pushed(git: &Recording, forge: &FakeForge, plan: &Plan) -> Report<Submitted> {
    submit_local(git, forge, "feat-a", "main", false, &plan.asks).unwrap()
}

fn opened(done: &Report<Submitted>) -> &Opened {
    match &done.done[..] {
        [Submitted::Created(o)] => o,
        other => panic!("one opened, not {other:?}, {:?}", done.stopped),
    }
}

fn says(plan: &Plan) -> Vec<String> {
    plan.says(false).into_iter().filter(|n| n.contains("to review it")).collect()
}

fn waits(git: &Git, pr: &PullRequest) -> Vec<String> {
    asked::waiting(git, pr).unwrap().into_iter().map(|m| m.name).collect()
}

#[test]
fn a_new_pull_request_asks_the_hosts_default_reviewers_in_the_call_that_opens_it() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = host("Teammate One,me,Teammate Two");
    let plan = planned(&git, &forge);
    assert_eq!(
        says(&plan),
        ["feat-a asks Teammate One and Teammate Two to review it"],
        "nobody asks themselves"
    );

    let done = pushed(&git, &forge, &plan);
    assert_eq!(names(&opened(&done).pr), ["Teammate One", "Teammate Two"]);
    assert_eq!((forge.calls("create_pr"), forge.calls("set_reviewers")), (1, 0));

    // Pushed again, it asks nobody anew: who reviews an open one is the host's.
    let again = plan::push(&git, &forge, "feat-a", None).unwrap();
    assert!(again.asks.is_empty() && says(&again).is_empty());
}

#[test]
fn a_stack_pushed_in_one_go_asks_for_each_one_what_its_plan_says_of_it() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = host("Teammate One");
    asked::choose(&git, &forge, "feat-b", "feat-a", &member(&forge, "Teammate Two"), true).unwrap();
    let plan = plan::push_stack(&git, &forge, "feat-b").unwrap();
    let said =
        ["feat-a asks Teammate One to review it", "feat-b asks Teammate One and Teammate Two to review it"];
    assert_eq!(says(&plan), said);
    submit_stack(&git, &forge, "feat-b", false, &plan.asks).unwrap();
    assert_eq!(names(&forge.pr("feat-a")), ["Teammate One"]);
    assert_eq!(names(&forge.pr("feat-b")), ["Teammate One", "Teammate Two"]);
}

#[test]
fn whom_somebody_chose_is_kept_beside_the_title_and_goes_up_instead() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = host("Teammate One");
    let (one, two) = (member(&forge, "Teammate One"), member(&forge, "Teammate Two"));
    let kept = || Store::load(&git).unwrap().get("feat-a").unwrap().reviewers.clone();
    let choose = |who: &Member, add| asked::choose(&git, &forge, "feat-a", "main", who, add).unwrap().0;

    assert_eq!(choose(&two, true), Some(vec![one.clone(), two.clone()]), "it starts from the default ones");
    assert_eq!(choose(&one, false), Some(vec![two.clone()]));
    assert_eq!(kept(), Some(vec![two.clone()]));
    assert_eq!(Store::history(&git, 1).unwrap()[0].1, "pr reviewers of feat-a: does not ask Teammate One");

    // Nobody is a choice too, and one the person took off does not come back.
    choose(&two, false);
    assert_eq!(kept(), Some(vec![]));
    let done = pushed(&git, &forge, &planned(&git, &forge));
    assert!(opened(&done).pr.reviewers.is_empty());
    assert_eq!(kept(), None, "from here on they are the host's");

    let me = asked::choose(&git, &forge, "feat-b", "feat-a", &member(&forge, "me"), true);
    assert_eq!(me.unwrap_err().to_string(), "feat-b is yours, so somebody else reviews it");
}

#[test]
fn choosing_for_a_branch_murdock_did_not_know_tracks_it() {
    let (_t, work, git) = repo();
    sh(&work, &["checkout", "-q", "-b", "loose", "main"]);
    commit(&work, "d.txt", "dee\n", "loose: add dee");
    let forge = host("");
    asked::choose(&git, &forge, "loose", "main", &member(&forge, "Teammate Two"), true).unwrap();
    let store = Store::load(&git).unwrap();
    assert_eq!(store.get("loose").unwrap().parent, "main");
    assert_eq!(asked::of(&git, &forge, &store, "loose").names(), "Teammate Two");
}

#[test]
fn one_the_host_refuses_is_said_in_plain_words_and_the_others_are_asked() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = host("Teammate One,Someone Gone,Teammate Two");
    let done = pushed(&git, &forge, &planned(&git, &forge));
    let Opened { pr, unasked } = opened(&done);
    assert_eq!(names(pr), ["Teammate One", "Teammate Two"]);
    assert_eq!(unasked, &["Someone Gone was not asked to review it: their Bitbucket account is not active"]);
}

#[test]
fn a_rename_asks_the_reviewers_the_host_still_takes_and_names_the_others() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = host("Teammate One,Teammate Two");
    pushed(&git, &forge, &planned(&git, &forge));
    forge.leaves("t2");
    let plan = rename::plan(&git, Some(&forge), "feat-a", "feat-z").unwrap();
    let done = rename::run(&git, Some(&forge), &plan, true).unwrap();
    assert_eq!(names(&forge.pr("feat-z")), ["Teammate One"]);
    let left = "Teammate Two was not asked to review it: their Bitbucket account is not active";
    assert!(done.done.iter().any(|l| l == left), "{:?}", done);
}

/// A host that was not read when the plan was made is not read again for the push: nobody saw that list.
#[test]
fn default_reviewers_that_could_not_be_read_are_said_by_the_plan_and_nobody_is_asked() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = host("Teammate One");
    forge.refuse_next("default_reviewers", 1, "no access");
    let plan = planned(&git, &forge);
    let [said] = &says(&plan)[..] else { panic!("{:?}", plan.notes) };
    assert!(
        said.starts_with("feat-a asks nobody to review it: the default reviewers could not be read: "),
        "{said}"
    );
    assert!(opened(&pushed(&git, &forge, &plan)).pr.reviewers.is_empty());
    assert_eq!(forge.calls("default_reviewers"), 1);
}

/// The steps of a push that can fail once the pull request may be open, on a host that takes the
/// reviewers with it and on one that is asked after.
#[test]
fn nothing_that_fails_leaves_reviewers_unasked_and_unsaid() {
    let both = ["Teammate One", "Teammate Two"];
    for kind in [ProviderKind::Bitbucket, ProviderKind::GitHub] {
        for fails in [
            "",
            "create_pr timeout",
            "create_pr lost",
            "set_reviewers timeout",
            "set_reviewers lost",
            "store",
        ] {
            let (_t, work, git) = repo();
            two_level(&work, &git);
            let forge = FakeForge::new(kind);
            forge.asks_by_default("Teammate One");
            asked::choose(&git, &forge, "feat-a", "main", &member(&forge, "Teammate Two"), true).unwrap();
            let plan = planned(&git, &forge);
            if fails == "store" {
                let lock = work.join(".git/refs/murdock/data.lock");
                forge.before_next("create_pr", 1, move || std::fs::write(lock, "").unwrap());
            } else if let Some((call, how)) = fails.split_once(' ') {
                forge.refuse_next(call, 1, how);
            }
            let done = pushed(&git, &forge, &plan);
            let open = forge.list_open_prs().unwrap();
            let on_host: Vec<&str> = open.iter().flat_map(names).collect();
            let at = format!("{kind} {fails}: {done:?}");
            let in_one_call = kind == ProviderKind::Bitbucket;
            let stopped = done.stopped.as_ref().map(|s| s.describe()).unwrap_or_default();
            match fails {
                "create_pr timeout" => assert!(open.is_empty() && !stopped.is_empty(), "{at}"),
                // The answer was lost, so this push cannot say whom it asked; it says that it stopped.
                "create_pr lost" => assert!((on_host == both) == in_one_call && !stopped.is_empty(), "{at}"),
                "set_reviewers timeout" if !in_one_call => {
                    let said = &opened(&done).unasked;
                    assert!(on_host.is_empty() && said.len() == 1, "{at}");
                    assert!(
                        said[0].starts_with("Teammate One and Teammate Two were not asked to review it: "),
                        "{at}"
                    );
                    assert_eq!(forge.calls("set_reviewers"), 1);
                }
                "store" => assert!(on_host == both && stopped.contains("#1 is open"), "{at}"),
                _ => assert!(on_host == both && opened(&done).unasked.is_empty(), "{at}"),
            }
        }
    }
}

fn people(ids: &[usize]) -> Vec<Member> {
    let one =
        |i: &usize| Member { id: i.to_string(), name: i.to_string(), avatar: None, handle: String::new() };
    ids.iter().map(one).collect()
}

/// What can happen between the plan a person reads and the push they say yes to.
#[derive(Debug, Clone)]
enum Meanwhile {
    Chosen(&'static str, bool),
    HostSays(&'static str),
    HostFails,
}

fn meanwhile() -> impl Strategy<Value = Meanwhile> {
    let name = || prop::sample::select(&["Teammate One", "Teammate Two"][..]);
    let lists =
        ["", "Teammate One", "Teammate Two", "Teammate One,Teammate Two", "Teammate One,Someone Gone"];
    prop_oneof![
        (name(), any::<bool>()).prop_map(|(who, add)| Meanwhile::Chosen(who, add)),
        prop::sample::select(lists.to_vec()).prop_map(Meanwhile::HostSays),
        Just(Meanwhile::HostFails),
    ]
}

fn happens(git: &Recording, forge: &FakeForge, all: &[Meanwhile]) {
    for m in all {
        match m {
            Meanwhile::Chosen(who, add) => {
                asked::choose(git, forge, "feat-a", "main", &member(forge, who), *add).unwrap();
            }
            Meanwhile::HostSays(list) => forge.asks_by_default(list),
            Meanwhile::HostFails => forge.refuse_next("default_reviewers", 1, "timeout"),
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    /// The people asked, and the ones said to be left out, are the people the plan named, once. A choice
    /// made since stops the push. A draft asks nobody on a host that would tell them at once; there
    /// marking it ready asks them.
    #[test]
    fn a_push_asks_whom_its_plan_named(
        kind in prop::sample::select(&ProviderKind::ALL[..]),
        draft: bool,
        before in prop::collection::vec(meanwhile(), 0..4),
        after in prop::collection::vec(meanwhile(), 0..4),
    ) {
        let (_t, work, git) = repo();
        two_level(&work, &git);
        let forge = FakeForge::new(kind);
        forge.asks_by_default("Teammate One");
        happens(&git, &forge, &before);
        let mut plan = planned(&git, &forge);
        let chosen = || Store::load(&git).unwrap().get("feat-a").unwrap().reviewers.clone();
        let was = chosen();
        happens(&git, &forge, &after);
        let other = was != chosen();
        let push = |plan: &Plan| submit_local(&git, &forge, "feat-a", "main", draft, &plan.asks).unwrap();
        let mut done = push(&plan);
        prop_assert_eq!(done.stopped.is_some(), other);
        if let Some(stop) = &done.stopped {
            prop_assert!(stop.next == Next::Again && forge.calls("create_pr") == 0 && done.done.is_empty());
            prop_assert!(git.remote_tip("origin", "feat-a").is_none(), "nothing is sent");
            plan = planned(&git, &forge);
            done = push(&plan);
        }
        let mut named: Vec<String> = plan.asks["feat-a"].people.iter().map(|m| m.name.clone()).collect();
        let mut o = opened(&done).clone();
        if draft && kind.tells_on_drafts() {
            prop_assert!(o.pr.reviewers.is_empty() && o.unasked.is_empty() && forge.calls("set_reviewers") == 0);
            prop_assert_eq!(&waits(&git, &o.pr), &named);
            let ids: Vec<&str> = plan.asks["feat-a"].people.iter().map(|m| m.id.as_str()).collect();
            o = asked::ready(Some(&git), &forge, &o.pr, &ids).unwrap();
            prop_assert!(!o.pr.draft);
        }
        prop_assert_eq!(waits(&git, &o.pr), Vec::<String>::new());
        prop_assert!(forge.calls("set_reviewers") <= 1);
        named.retain(|n| n != "Someone Gone");
        let pr = forge.pr("feat-a");
        prop_assert_eq!(names(&pr), named.iter().map(String::as_str).collect::<Vec<_>>());
        prop_assert_eq!(o.unasked.len(), plan.asks["feat-a"].people.len() - named.len());
    }
}

#[test]
fn a_push_stops_at_a_pull_request_its_plan_did_not_name() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = host("Teammate One");
    let done = pushed(&git, &forge, &Plan::default());
    assert_eq!(done.stopped.unwrap().reason, "the plan did not open a pull request from feat-a");
    assert!(git.remote_tip("origin", "feat-a").is_none() && forge.list_open_prs().unwrap().is_empty());
}

#[test]
fn somebody_added_to_a_draft_is_asked_when_it_is_marked_ready_and_not_before() {
    let (_t, work, git) = repo();
    two_level(&work, &git);
    let forge = FakeForge::new(ProviderKind::GitHub);
    forge.asks_by_default("Teammate One");
    let (one, two) = (member(&forge, "Teammate One").id, member(&forge, "Teammate Two").id);
    let plan = planned(&git, &forge);
    assert_eq!(plan.says(true), ["feat-a asks Teammate One to review it once it is marked ready"]);
    submit_local(&git, &forge, "feat-a", "main", true, &plan.asks).unwrap();
    let now = || forge.pr("feat-a");
    let change = |add: &[&str], off: &[&str]| asked::change(Some(&git), &forge, &now(), add, off).unwrap();
    change(&[&two], &[]);
    assert_eq!(waits(&git, &now()), ["Teammate One", "Teammate Two"]);
    change(&[], &[&one]);
    assert_eq!((waits(&git, &now()), forge.calls("set_reviewers")), (vec!["Teammate Two".to_string()], 0));

    let ready = |named: &[&str]| asked::ready(Some(&git), &forge, &now(), named);
    let shown = ready(&[&one]).unwrap_err().to_string();
    assert!(shown.starts_with("marking #1 ready asks Teammate Two, which is not what was shown"), "{shown}");
    assert!(now().draft, "nothing is written for a list nobody saw");

    forge.refuse_next("set_reviewers", 1, "timeout");
    let failed = ready(&[&two]).unwrap_err().to_string();
    assert_eq!(failed, "#1 is ready for review, and asking Teammate Two failed");
    assert!(!now().draft && now().reviewers.is_empty());
    assert_eq!(waits(&git, &now()), ["Teammate Two"], "as when somebody marks it ready elsewhere");
    ready(&[&two]).unwrap();
    assert_eq!((names(&now()), waits(&git, &now())), (vec!["Teammate Two"], vec![]));

    forge.set_draft("feat-a", true);
    forge.set_author("feat-a", "Teammate One");
    let theirs = asked::change(Some(&git), &forge, &now(), &[&one], &[]).unwrap_err().to_string();
    assert!(theirs.starts_with("#1 is a draft, and GitHub tells a reviewer at once"), "{theirs}");
}

proptest! {
    /// Choosing turns one person on or off, and only a choice that is the default ones is none.
    #[test]
    fn a_choice_changes_one_person_and_comes_back_to_the_default_ones(
        default in prop::sample::subsequence(vec![0usize, 1, 2, 3], 0..4),
        read: bool,
        presses in prop::collection::vec((0usize..4, any::<bool>()), 1..8),
    ) {
        let by = if read { By::Host } else { By::Unread("timed out".into()) };
        let default = ToAsk { people: people(&default), by };
        let on = |chosen: &Option<Vec<Member>>| -> std::collections::BTreeSet<String> {
            chosen.as_ref().unwrap_or(&default.people).iter().map(|m| m.id.clone()).collect()
        };
        let mut chosen = None;
        for (who, add) in presses {
            let mut want = on(&chosen);
            if add { want.insert(who.to_string()); } else { want.remove(&who.to_string()); }
            chosen = rechosen(&default, chosen.as_deref(), &people(&[who])[0], add);
            prop_assert_eq!(on(&chosen), want.clone());
            prop_assert_eq!(chosen.is_none(), read && want == on(&None));
        }
    }
}

#[test]
fn a_repository_without_a_host_asks_nobody() {
    let repo = RepoRef { provider: Some(ProviderKind::Local), workspace: "a".into(), repo: "b".into() };
    let forge = FakeForge::new(ProviderKind::Local);
    assert_eq!(asked::by_default(&repo, &forge), ToAsk { people: vec![], by: By::Nobody });
}
