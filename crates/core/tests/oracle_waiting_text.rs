//! Law:              A new title or description of an open pull request waits here while its branch has commits that are
//!                   not pushed, unless it was to go now; else it goes at once. A push from here takes it along, and
//!                   nothing else does. It goes only over the text it was written on: what somebody else wrote on the
//!                   host is never written over, and what I wrote is on the host, or waits, until I throw it away.
//! Source:           the owner's yes to #61 (2026-12-29): the text goes with the push, and nobody's edit is lost.
//! Domain:           a title and a description apart; commits, rewrites, pushes of the app's (plain, of the stack, over
//!                   origin's, a restack) and of plain git; a teammate's edits at the host; one the host refuses; send
//!                   now, throw away, take mine.
//! Reference:        for each field what the host has, what waits and what that was written on, kept by hand.
//! Production path:  `words::write`, which the window, the command line and the phone call, and the pushes of `stack`.
//! Prove it rejects: `the_rule_in_one_story`, by hand; with the look at the host taken out of `send` the law fails.

use murdock_core::forge::{Forge, ProviderKind, fake::FakeForge};
use murdock_core::git::journal::Recording;
use murdock_core::review::words::{self, Edit, Seen, Wrote};
use murdock_core::stack::PrField::{self, Description, Title};
use murdock_core::stack::{plan, push_over_seen, resubmit, submit_stack};
use proptest::prelude::*;
use std::path::Path;

mod oracle;
mod support;
use support::*;

#[derive(Debug, Clone)]
enum Step {
    Write { title: bool, now: bool, refused: bool },
    Commit,
    Amend,
    Push(Way),
    Theirs { title: bool },
    Send,
    Discard { title: bool },
    UseMine { title: bool },
}

#[derive(Debug, Clone, Copy)]
enum Way {
    App,
    Stack,
    Over,
    Restack,
    Git,
    /// The commits go and the host refuses the text.
    TextRefused,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let way = prop_oneof![
        4 => Just(Way::App),
        1 => Just(Way::Stack),
        1 => Just(Way::Over),
        1 => Just(Way::Restack),
        2 => Just(Way::Git),
        1 => Just(Way::TextRefused),
    ];
    let step = prop_oneof![
        6 => (any::<bool>(), prop::bool::weighted(0.2), prop::bool::weighted(0.15))
            .prop_map(|(title, now, refused)| Step::Write { title, now, refused }),
        4 => Just(Step::Commit),
        1 => Just(Step::Amend),
        5 => way.prop_map(Step::Push),
        2 => any::<bool>().prop_map(|title| Step::Theirs { title }),
        1 => Just(Step::Send),
        1 => any::<bool>().prop_map(|title| Step::Discard { title }),
        2 => any::<bool>().prop_map(|title| Step::UseMine { title }),
    ];
    prop::collection::vec(step, 3..11)
}

/// One field as it should be.
#[derive(Debug, Clone, Default, PartialEq)]
struct Model {
    host: String,
    waits: Option<(String, String)>,
}

impl Model {
    fn goes(&mut self) {
        if let Some((text, was)) = self.waits.clone()
            && was == self.host
        {
            (self.host, self.waits) = (text, None);
        }
    }
}

const FIELDS: [PrField; 2] = [Title, Description];

fn at(title: bool) -> (usize, PrField) {
    if title { (0, Title) } else { (1, Description) }
}

struct World {
    _t: tempfile::TempDir,
    work: std::path::PathBuf,
    git: Recording,
    forge: FakeForge,
    id: u64,
    model: [Model; 2],
    unpushed: bool,
    n: usize,
}

impl World {
    fn up() -> Self {
        let (_t, work, git, forge) = pushed(ProviderKind::GitHub);
        let pr = forge.pr("feat-b");
        let model = [pr.title.clone(), pr.written().to_string()].map(|host| Model { host, waits: None });
        Self { _t, work, git, forge, id: pr.id, model, unpushed: false, n: 0 }
    }

    fn next(&mut self, whose: &str) -> String {
        self.n += 1;
        format!("{whose} {}", self.n)
    }

    fn write(&self, field: PrField, text: &str, now: bool) -> anyhow::Result<Wrote> {
        let edit = Edit { field, text, read: &[], now, cwd: Path::new(&self.work) };
        words::write(&self.git, &self.forge, self.id, &edit, &mut |_| {})
    }

    /// The commit is where the host looks for it: the fake one does not read origin.
    fn origin_moved(&self) {
        self.forge.set_head(self.id, &sh(&self.work, &["rev-parse", "origin/feat-b"]));
    }

    fn run(&mut self, step: &Step) {
        match step {
            Step::Commit => {
                let name = self.next("c");
                commit(&self.work, &format!("{name}.txt"), "more\n", &name);
                self.unpushed = true;
            }
            Step::Amend => {
                let name = self.next("amended");
                sh(&self.work, &["commit", "-q", "--amend", "-m", &name]);
                self.unpushed = true;
            }
            Step::Theirs { title } => {
                let ((i, field), text) = (at(*title), self.next("theirs"));
                match field {
                    Title => self.forge.update_pr_text(self.id, Some(&text), None),
                    Description => self.forge.update_pr_text(self.id, None, Some(&text)),
                }
                .unwrap();
                self.model[i].host = text;
            }
            Step::Write { title, now, refused } => {
                let ((i, field), text) = (at(*title), self.next("mine"));
                let m = &mut self.model[i];
                let was = m.waits.as_ref().map_or(m.host.clone(), |(_, was)| was.clone());
                let waits = was != m.host || (self.unpushed && !now);
                if *refused {
                    self.forge.refuse_next("update_pr_text", 1, "403 no");
                }
                let before = self.model[i].clone();
                let wrote = self.write(field, &text, *now);
                self.forge.forget_failures();
                let m = &mut self.model[i];
                match (waits, refused) {
                    (true, _) => {
                        assert!(matches!(wrote, Ok(Wrote::Waits(_))), "it waits");
                        m.waits = Some((text, was));
                    }
                    (false, true) => {
                        assert!(wrote.is_err());
                        *m = before;
                    }
                    (false, false) => {
                        assert!(matches!(wrote, Ok(Wrote::Sent { .. })), "it goes");
                        *m = Model { host: text, waits: None };
                    }
                }
            }
            Step::Push(way) => self.push(*way),
            Step::Send => {
                words::send(&self.git, &self.forge, self.id).unwrap();
                self.model.iter_mut().for_each(Model::goes);
            }
            Step::Discard { title } => {
                let (i, field) = at(*title);
                let Some((mine, _)) = self.model[i].waits.take() else { return };
                let seen = Seen { field, mine: &mine, host: "" };
                words::discard(&self.git, &self.forge, self.id, &[seen]).unwrap();
            }
            Step::UseMine { title } => {
                let (i, field) = at(*title);
                let host = self.model[i].host.clone();
                let Some((mine, was)) = self.model[i].waits.as_mut() else { return };
                *was = host.clone();
                let seen = Seen { field, mine, host: &host };
                let pr = self.forge.get_pr(self.id).unwrap();
                words::use_mine(&self.git, &self.forge, &pr, &[seen]).unwrap();
                if !self.unpushed {
                    self.model.iter_mut().for_each(Model::goes);
                }
            }
        }
    }

    fn push(&mut self, way: Way) {
        let (git, forge) = (&self.git, &self.forge);
        let asks = asks_nobody(git);
        let named =
            |steps: &[String]| steps.iter().filter(|s| s.contains("Update the")).cloned().collect::<String>();
        let goes: Vec<&str> = FIELDS
            .iter()
            .zip(&self.model)
            .filter(|(_, m)| m.waits.as_ref().is_some_and(|(_, was)| *was == m.host))
            .map(|(f, _)| f.label())
            .collect();
        let step = match goes.is_empty() {
            true => String::new(),
            false => format!("Update the {} of #{}", goes.join(" and "), self.id),
        };
        let mut takes = true;
        match way {
            Way::Git => {
                sh(&self.work, &["push", "-q", "--force", "origin", "feat-b"]);
                takes = false;
            }
            Way::App => {
                let plan = plan::push(git, forge, "feat-b", None).unwrap();
                assert_eq!(named(&plan.steps), step, "the plan says it");
                resubmit(git, forge, "feat-b", false, &plan.asks).unwrap();
            }
            Way::Stack => {
                submit_stack(git, forge, "feat-b", false, &asks).unwrap();
            }
            Way::Over => {
                let plan = plan::push_over(git, Some(forge), "feat-b").unwrap();
                assert_eq!(named(&plan.steps), step, "the plan says it");
                push_over_seen(git, Some(forge), "feat-b", &origin_at(git, "feat-b"), &Default::default())
                    .unwrap();
            }
            Way::Restack => {
                // The parent moved, so there is something to restack.
                let on = sh(&self.work, &["commit-tree", "feat-a^{tree}", "-p", "feat-a", "-m", "a: more"]);
                sh(&self.work, &["update-ref", "refs/heads/feat-a", &on]);
                sh(&self.work, &["push", "-q", "origin", "feat-a"]);
                assert!(!update(git, forge, "feat-b").unwrap().done.is_empty());
            }
            Way::TextRefused => {
                forge.refuse_next("update_pr_text", 1, "403 no");
                resubmit(git, forge, "feat-b", false, &asks).unwrap();
                forge.forget_failures();
                takes = false;
            }
        }
        self.origin_moved();
        self.unpushed = false;
        if takes {
            self.model.iter_mut().for_each(Model::goes);
        }
    }

    fn check(&self) {
        let pr = self.forge.get_pr(self.id).unwrap();
        let unsent = words::unsent(&self.git, &self.forge, &pr).unwrap();
        for (i, field) in FIELDS.into_iter().enumerate() {
            let m = &self.model[i];
            assert_eq!(words::on_host(&pr, field), m.host, "the host's {field:?}");
            let waits = unsent.as_ref().and_then(|u| u.of(field));
            assert_eq!(
                waits.map(|w| &w.text),
                m.waits.as_ref().map(|(t, _)| t),
                "what waits of the {field:?}"
            );
            if let (Some(w), Some((_, was))) = (waits, &m.waits) {
                assert_eq!(w.changed, *was != m.host, "whether a person picks");
            }
        }
        if let Some(u) = unsent {
            assert_eq!(u.pushes, self.unpushed);
        }
    }
}

proptest! {
    // Each case is a repository with an origin and a few pushes.
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 48, ..oracle::config() })]

    #[test]
    fn it_waits_for_the_push_and_goes_over_nobodys_text(steps in steps()) {
        let mut w = World::up();
        for step in &steps {
            w.run(step);
            w.check();
        }
    }
}

/// The owner's case, then a teammate's edit in between.
#[test]
fn the_rule_in_one_story() {
    let mut w = World::up();
    commit(&w.work, "new.txt", "new\n", "b: the admin panel");
    w.unpushed = true;
    let wrote = w.write(Description, "Admins see it", false).unwrap();
    let Wrote::Waits(u) = &wrote else { panic!("it waits") };
    assert_eq!(u.says(), "Reviewers don’t see this description yet. It goes out when you push.");
    assert_eq!(wrote.says(w.id, Description), "#2: description saved here. It goes out when you push");
    assert_eq!(w.forge.calls("update_pr_text"), 0, "nobody reads of code that is not there");

    let done = resubmit(&w.git, &w.forge, "feat-b", false, &asks_nobody(&w.git)).unwrap();
    let said = murdock_core::stack::said::push_sentence(&done);
    assert_eq!(said.as_deref(), Some("Pushed #2 with its new description"));
    assert_eq!(w.forge.pr("feat-b").written(), "Admins see it");
    w.origin_moved();

    commit(&w.work, "newer.txt", "new\n", "b: more");
    w.write(Description, "Admins see all of it", false).unwrap();
    w.forge.update_pr_text(w.id, None, Some("Astrid was here")).unwrap();
    let plan = plan::push(&w.git, &w.forge, "feat-b", None).unwrap();
    assert!(!plan.steps.iter().any(|s| s.contains("Update")), "{:?}", plan.steps);
    let done = resubmit(&w.git, &w.forge, "feat-b", false, &plan.asks).unwrap();
    assert_eq!(w.forge.pr("feat-b").written(), "Astrid was here", "never written over");
    let stays: Vec<&String> = done.iter().flat_map(|s| s.unasked()).collect();
    assert!(stays[0].contains("somebody changed the description on the host"), "{stays:?}");
}

/// A plan stands for the text it named: another written since stops the push.
#[test]
fn a_text_written_after_the_plan_stops_what_it_planned() {
    let w = World::up();
    commit(&w.work, "new.txt", "new\n", "b: new");
    let plan = plan::push(&w.git, &w.forge, "feat-b", None).unwrap();
    let pin = plan.pin.unwrap();
    pin.check(&w.git).unwrap();
    w.write(Title, "Another title", false).unwrap();
    assert!(pin.check(&w.git).unwrap_err().is::<plan::Moved>());
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Copy {
    None,
    Same,
    OnTop,
    /// The host's was rewritten since.
    Old,
}

/// Whoever opened it: it is written where the host says I may or has not said, only over what was read, only that
/// field, and it waits for no commits but ones that a push can take.
fn whoever_opened_it(host: ProviderKind) {
    for copy in [Copy::None, Copy::Same, Copy::OnTop, Copy::Old] {
        let (_t, work, git, forge) = pushed(host);
        let id = forge.pr("feat-b").id;
        match copy {
            Copy::None => {
                sh(&work, &["checkout", "-q", "main"]);
                sh(&work, &["branch", "-q", "-D", "feat-b"]);
            }
            Copy::Same => {}
            Copy::OnTop => commit(&work, "new.txt", "new\n", "b: new"),
            Copy::Old => {
                let old = sh(&work, &["rev-parse", "HEAD"]);
                sh(&work, &["commit", "-q", "--amend", "-m", "rewritten"]);
                sh(&work, &["push", "-q", "--force", "origin", "feat-b"]);
                sh(&work, &["reset", "-q", "--hard", &old]);
            }
        }
        forge.set_head(id, &sh(&work, &["rev-parse", "origin/feat-b"]));
        let mut n = 0;
        // Last mine, as `set_author` has no way back.
        for theirs in [false, true] {
            if theirs {
                forge.set_author("feat-b", "Astrid");
            }
            for (says, field, changed) in ["", "edits", "edits=no", "unread"]
                .into_iter()
                .flat_map(|says| FIELDS.map(|f| (says, f)))
                .flat_map(|(says, f)| [false, true].map(|changed| (says, f, changed)))
            {
                n += 1;
                let case = format!("{host} {copy:?} theirs {theirs} {says:?} {field:?} changed {changed}");
                forge.require("");
                let put = |text: &str| match field {
                    Title => forge.update_pr_text(id, Some(text), None).unwrap(),
                    Description => forge.update_pr_text(id, None, Some(text)).unwrap(),
                };
                let read = format!("read {n}");
                put(&read);
                if changed {
                    put(&format!("Astrid's {n}"));
                }
                let before = forge.get_pr(id).unwrap();
                match says {
                    "unread" => forge.refuse_next("merge_rules", 1, "500 no"),
                    says => forge.require(says),
                }
                let mine = format!("mine {n}");
                let edit = Edit { field, text: &mine, read: &[&read], now: false, cwd: &work };
                let wrote = words::write(&git, &forge, id, &edit, &mut |_| {});
                forge.forget_failures();
                let after = forge.get_pr(id).unwrap();
                let unsent = words::unsent(&git, &forge, &after).unwrap();
                let waits = copy == Copy::OnTop || (copy == Copy::Old && !theirs);
                let sent = says != "edits=no" && !changed && !waits;
                let mut expected = before.clone();
                if sent {
                    match field {
                        Title => expected.title = mine.clone(),
                        Description => expected.description = mine.clone(),
                    }
                    expected.updated_on = after.updated_on.clone();
                }
                assert_eq!(after, expected, "{case}");
                assert_eq!(matches!(wrote, Ok(Wrote::Sent { .. })), sent, "{case}");
                if says == "edits=no" && theirs {
                    let why = wrote.err().map(|e| e.to_string()).unwrap_or_default();
                    assert!(why.contains("does not let you change"), "{case}: {why}");
                    assert_eq!(unsent, None, "{case}");
                } else if changed || waits {
                    let held = unsent.as_ref().and_then(|u| u.of(field)).unwrap_or_else(|| panic!("{case}"));
                    assert_eq!((held.text.as_str(), held.changed), (mine.as_str(), changed), "{case}");
                    let seen = Seen { field, mine: &mine, host: "" };
                    words::discard(&git, &forge, id, &[seen]).unwrap();
                }
            }
        }
    }
}

#[test]
fn whoever_opened_it_on_bitbucket() {
    whoever_opened_it(ProviderKind::Bitbucket);
}

#[test]
fn whoever_opened_it_on_github() {
    whoever_opened_it(ProviderKind::GitHub);
}

#[test]
fn whoever_opened_it_on_gitlab() {
    whoever_opened_it(ProviderKind::GitLab);
}

#[test]
fn only_a_no_or_a_closed_one_is_not_open_for_writing() {
    use murdock_core::forge::{PrState, rules::MergeRules};
    let (_t, _, _, forge) = pushed(ProviderKind::Bitbucket);
    let mut pr = forge.pr("feat-b");
    for (state, may_edit, mine) in [PrState::Open, PrState::Merged, PrState::Declined]
        .into_iter()
        .flat_map(|s| [None, Some(true), Some(false)].map(|e| (s, e)))
        .flat_map(|(s, e)| [true, false].map(|mine| (s, e, mine)))
    {
        (pr.state, pr.author_is_me) = (state, mine);
        let rules = MergeRules { may_edit, ..Default::default() };
        let may = state == PrState::Open && may_edit != Some(false);
        assert_eq!(words::editable(&pr, Some(&rules)), may, "{state:?} {may_edit:?} mine {mine}");
        assert_eq!(words::editable(&pr, None), state == PrState::Open);
    }
}

/// The editor was open on a text that somebody has written over since, here or on the host.
#[test]
fn what_was_not_read_is_not_written_over() {
    let w = World::up();
    let write = |read: &str| {
        let edit = Edit { field: Description, text: "Mine", read: &[read], now: true, cwd: &w.work };
        words::write(&w.git, &w.forge, w.id, &edit, &mut |_| {})
    };
    let read = w.forge.pr("feat-b").written().to_string();
    w.forge.update_pr_text(w.id, None, Some("Astrid was here")).unwrap();
    let Wrote::Waits(u) = write(&read).unwrap() else { panic!("both stay") };
    assert_eq!(u.says(), "Somebody changed the description after you wrote yours. Yours stays here.");
    assert_eq!(w.forge.pr("feat-b").written(), "Astrid was here");
    assert!(write("an older one of mine").is_err(), "an agent saved another here since");
    push_over(&w.git, "feat-b").ok();
    assert_eq!(w.forge.pr("feat-b").written(), "Astrid was here");
}

/// A picture for the description waits in it, and goes up with it, once.
#[test]
fn a_picture_waits_in_the_description() {
    use murdock_core::review::kept_files;
    let w = World::up();
    commit(&w.work, "new.txt", "new\n", "b: new");
    let png = w.work.join("after.png");
    std::fs::write(&png, bytes("after.png", "1")).unwrap();
    kept_files::add(&w.git, "feat-b", &png, Some("After"), true).unwrap();
    let done = kept_files::publish(&w.git, &w.forge, "feat-b", w.id).unwrap();
    assert!(done.held && done.sent.is_empty());
    assert_eq!((w.forge.calls("upload_picture"), w.forge.calls("update_pr_text")), (0, 0));
    std::fs::remove_file(&png).unwrap();

    resubmit(&w.git, &w.forge, "feat-b", false, &asks_nobody(&w.git)).unwrap();
    let text = w.forge.pr("feat-b").written().to_string();
    assert!(text.contains("https://bitbucket.org/") && !text.contains("file://"), "{text}");
    kept_files::publish(&w.git, &w.forge, "feat-b", w.id).unwrap();
    assert_eq!((w.forge.calls("upload_picture"), w.forge.calls("update_pr_text")), (1, 1));
}

/// A picture for a description I may not change goes nowhere, by itself or in a text that was kept while I might.
#[test]
fn no_file_goes_up_for_words_the_host_keeps_from_me() {
    use murdock_core::review::kept_files;
    let (_t, work, git, forge) = pushed(ProviderKind::Bitbucket);
    let id = forge.pr("feat-b").id;
    forge.set_author("feat-b", "Astrid");
    forge.set_head(id, &sh(&work, &["rev-parse", "origin/feat-b"]));
    let png = work.join("after.png");
    std::fs::write(&png, bytes("after.png", "1")).unwrap();
    forge.require("edits=no");
    kept_files::add(&git, "feat-b", &png, Some("After"), true).unwrap();
    let done = kept_files::publish(&git, &forge, "feat-b", id).unwrap();
    assert!(done.waiting.is_some_and(|why| why.contains("does not let you change")) && done.sent.is_empty());

    forge.require("");
    commit(&work, "new.txt", "new\n", "b: new");
    let edit = Edit { field: Description, text: "Why ![](after.png)", read: &[], now: false, cwd: &work };
    assert!(matches!(words::write(&git, &forge, id, &edit, &mut |_| {}), Ok(Wrote::Waits(_))));
    forge.require("edits=no");
    let why = words::send(&git, &forge, id).unwrap_err().to_string();
    assert!(why.contains("does not let you change the description"), "{why}");
    assert_eq!((forge.calls("upload_picture"), forge.calls("update_pr_text")), (0, 0));
    assert!(words::unsent(&git, &forge, &forge.pr("feat-b")).unwrap().is_some());
}

/// A fold and a rename push too: what waits goes with them, and their plans name it.
#[test]
fn a_fold_and_a_rename_take_it_along() {
    use murdock_core::stack::{fold, rename};
    let w = World::up();
    sh(&w.work, &["checkout", "-q", "feat-a"]);
    commit(&w.work, "new.txt", "new\n", "a: new");
    sh(&w.work, &["checkout", "-q", "feat-b"]);
    update(&w.git, &w.forge, "feat-b").unwrap();
    let below = w.forge.pr("feat-a").id;
    let edit = Edit { field: Description, text: "With b in it", read: &[], now: false, cwd: &w.work };
    let Wrote::Waits(_) = words::write(&w.git, &w.forge, below, &edit, &mut |_| {}).unwrap() else {
        panic!("it waits")
    };
    let plan = fold::plan(&w.git, &w.forge, "feat-b").unwrap();
    let step = format!("Update the description of #{below}");
    assert!(plan.steps().contains(&step) && plan.costs().contains(&step), "{plan:?}");
    let done = fold::run(&w.git, &w.forge, &plan, None).unwrap();
    assert!(done.done.contains(&format!("#{below}: reviewers see the new description")), "{done:?}");
    assert_eq!(w.forge.pr("feat-a").written(), "With b in it");

    commit(&w.work, "newer.txt", "new\n", "a: newer");
    w.forge.set_head(below, &sh(&w.work, &["rev-parse", "origin/feat-a"]));
    let edit = Edit { text: "Under its new name", ..edit };
    words::write(&w.git, &w.forge, below, &edit, &mut |_| {}).unwrap();
    let forge: Option<&dyn Forge> = Some(&w.forge);
    let plan = rename::plan(&w.git, forge, "feat-a", "feat-z").unwrap();
    let says = "The new description you wrote here goes into it";
    assert!(plan.steps().iter().any(|s| s == says), "{:?}", plan.steps());
    // The run that closes the old one does not hear of it, and the next one sends what waits.
    w.forge.refuse_next("decline", 1, "lost");
    assert!(rename::run(&w.git, forge, &plan, true).unwrap().stopped.is_some());
    let plan = rename::plan(&w.git, forge, "feat-a", "feat-z").unwrap();
    assert!(rename::run(&w.git, forge, &plan, true).unwrap().stopped.is_none());
    let new = w.forge.pr("feat-z");
    assert_eq!(new.written(), "Under its new name");
    assert_eq!(words::unsent(&w.git, &w.forge, &new).unwrap(), None);
}

/// It got to the host another way: what is written next was written on that, and nobody else wrote.
#[test]
fn what_reached_the_host_by_hand_waits_no_more() {
    use murdock_core::review::kept_files;
    let w = World::up();
    commit(&w.work, "new.txt", "new\n", "b: new");
    w.write(Description, "Mine", false).unwrap();
    w.forge.update_pr_text(w.id, None, Some("Mine")).unwrap();
    let Wrote::Waits(u) = w.write(Description, "Mine again", false).unwrap() else { panic!("it waits") };
    assert!(!u.changed(), "{u:?}");

    w.forge.update_pr_text(w.id, None, Some("Mine again")).unwrap();
    let png = w.work.join("after.png");
    std::fs::write(&png, bytes("after.png", "1")).unwrap();
    kept_files::add(&w.git, "feat-b", &png, Some("After"), true).unwrap();
    assert!(kept_files::publish(&w.git, &w.forge, "feat-b", w.id).unwrap().held);
    let u = words::unsent(&w.git, &w.forge, &w.forge.pr("feat-b")).unwrap().unwrap();
    assert!(!u.changed() && u.description.unwrap().text.starts_with("Mine again\n\n!["));
}

#[test]
fn nothing_goes_to_one_that_is_closed() {
    let w = World::up();
    commit(&w.work, "new.txt", "new\n", "b: new");
    w.write(Description, "Mine", false).unwrap();
    w.forge.update_pr_text(w.id, None, Some("Theirs")).unwrap();
    w.forge.decline(w.id, None).unwrap();
    let pr = w.forge.pr("feat-b");
    let seen = [Seen { field: Description, mine: "Mine", host: "Theirs" }];
    assert!(words::use_mine(&w.git, &w.forge, &pr, &seen).is_err());
    assert!(words::send(&w.git, &w.forge, w.id).is_err());
    assert_eq!(w.forge.get_pr(w.id).unwrap().written(), "Theirs");
}

/// One whose stored file is gone holds up no other.
#[test]
fn a_picture_that_is_gone_stops_no_other() {
    use murdock_core::review::kept_files;
    let w = World::up();
    commit(&w.work, "new.txt", "new\n", "b: new");
    let add = |name: &str| {
        let png = w.work.join(name);
        std::fs::write(&png, bytes(name, name)).unwrap();
        kept_files::add(&w.git, "feat-b", &png, None, true).unwrap()
    };
    let (gone, _) = (add("gone.png"), add("here.png"));
    std::fs::remove_file(kept_files::path(&w.git, &gone).unwrap()).unwrap();
    let done = kept_files::publish(&w.git, &w.forge, "feat-b", w.id).unwrap();
    assert!(done.held && done.waiting.is_some(), "{done:?}");
    let u = words::unsent(&w.git, &w.forge, &w.forge.pr("feat-b")).unwrap().unwrap();
    assert_eq!(u.description.unwrap().text.matches("![").count(), 1);
}

fn waits(host: &str, mine: &str) -> words::Waits {
    words::Waits { text: mine.into(), host: host.into(), changed: false }
}

proptest! {
    #![proptest_config(oracle::config())]

    /// Both texts are whole in the view of the two, and a line is unmarked only where both have it.
    #[test]
    fn both_texts_are_whole_beside_each_other(host in "([ab]{0,2}\n){0,6}[ab]", mine in "([ab]{0,2}\n){0,6}[ab]") {
        let rows = waits(&host, &mine).beside();
        let side = |of: fn(&words::Beside) -> &Option<String>| {
            rows.iter().filter_map(|r| of(r).clone()).collect::<Vec<_>>().join("\n")
        };
        prop_assert_eq!(side(|r| &r.host), host.clone());
        prop_assert_eq!(side(|r| &r.mine), mine.clone());
        prop_assert_eq!(rows.iter().any(|r| r.differs()), host != mine);
        prop_assert!(rows.iter().all(|r| r.host.is_some() || r.mine.is_some()));
    }
}
