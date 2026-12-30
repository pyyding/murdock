//! The push that waits for a person: its pull request goes to one branch on the host, and its branch sits on another
//! here. Both answers stand on its card, and the one pressed is written down before the push is read once more.

use super::super::runner::{OpKind, OpSpec};
use super::super::undo;
use super::*;
use murdock_core::stack::{
    placed::{Question, goes_with},
    track_known,
};

impl FlowCard {
    /// What it asks: by the plan where that is read, and by the row of its branch until then.
    fn question(&self) -> Option<&Question> {
        match self.plan.as_ref().or(self.was.as_ref()) {
            Some(read) => read.as_ref().ok()?.question.as_ref(),
            None => self.known.as_ref(),
        }
    }

    pub(super) fn asks(&self) -> Option<String> {
        self.question().map(Question::asks)
    }

    /// It was answered, and nothing is left to push: the answer was all there was to do.
    pub(super) fn is_done_by_its_answer(&mut self) -> bool {
        let answered = std::mem::take(&mut self.answered);
        answered && matches!(&self.plan, Some(Ok(p)) if p.blocked.is_none() && p.steps.is_empty())
    }
}

impl Main {
    /// What the row of what `work` pushes knows of already.
    pub(super) fn asked_of(&self, repo: usize, work: &Work) -> Option<Question> {
        self.info_of(repo, work.pushes()?)?.facts.question.clone()
    }

    fn answer_with(&mut self, onto: String, cx: &mut Context<Self>) {
        let Some(card) = self.cards.flow_card.as_mut().filter(|c| !c.answered && c.work.is_some()) else {
            return;
        };
        let Some(q) = card.question().cloned() else { return };
        let (repo, id) = (card.repo, card.id);
        let Some(session) = self.repos.session(repo) else { return };
        card.answered = true;
        // The answers stand until the push is read as it is after them.
        if card.plan.is_none() && card.was.is_none() {
            card.was =
                Some(Ok(Plan { blocked: Some(q.to_string()), question: Some(q.clone()), ..Plan::default() }));
        }
        let what = format!("put {} on {onto}", q.branch);
        let spec = OpSpec {
            guesses: Vec::new(),
            also: Vec::new(),
            flow: "track",
            target: q.branch.clone(),
            label: what.clone(),
            kind: OpKind::Act,
            repo,
            branch: Some(q.branch.clone()),
        };
        let says = match onto == q.here {
            true => format!("{} stays on {onto}", q.branch),
            false => format!("{} sits on {onto} here now", q.branch),
        };
        let work = move || {
            let git = session.git_for(&q.branch)?;
            let forge = session.forge.clone();
            undo::recorded(&git, what, |git| track_known(git, Some(forge.as_ref()), &q.branch, &onto))?;
            goes_with(&git, forge.as_ref(), &onto)
        };
        let done = move |this: &mut Self, result: anyhow::Result<_>, cx: &mut Context<Self>| {
            match result {
                Ok(whole) => {
                    this.said_done(repo, says, None, cx);
                    this.push_on(id, whole, cx);
                }
                Err(e) => {
                    let card = this.cards.flow_card.as_mut().filter(|c| c.id == id);
                    card.into_iter().for_each(|c| c.answered = false);
                    this.fail_with("track", &e);
                }
            }
            this.after_write(repo, false, cx);
        };
        self.run_op(spec, work, done, cx);
        crate::frames::notify(cx);
    }

    /// Reads the push of the card once more, now that it is answered: the `whole` stack where it cannot go alone.
    fn push_on(&mut self, id: u64, whole: bool, cx: &mut Context<Self>) {
        let Some(old) = self.cards.flow_card.take_if(|c| c.id == id) else { return };
        let said = old.said();
        let Some(mut work) = old.work else { return };
        if let Some(top) = work.pushes().filter(|_| whole).map(String::from) {
            work = Work::PushStack { top };
        }
        self.propose(old.repo, work, cx);
        if let Some(card) = self.cards.flow_card.as_mut() {
            // Its button may say less now, and keeps its size.
            card.may_say = old.may_say;
            (card.was, card.was_said, card.known) = (old.plan.or(old.was), Some(said), None);
            (card.answered, card.then_decline, card.high) = (true, old.then_decline, old.high);
        }
    }
}

/// The two answers, under the question.
pub(super) fn answers(card: &FlowCard, t: &Theme, cx: &mut Context<Main>) -> Option<Div> {
    let q = card.question().filter(|q| !q.unfetched)?;
    let costs = format!(
        "Kept, #{pr} moves onto {} with this push. Followed, #{pr} stays where it is.",
        newer::short(&q.here),
        pr = q.pr,
    );
    let ids = ["flow-keep", "flow-follow"];
    let press = q.answers().into_iter().zip(ids).map(|((onto, label), id)| {
        button(id, label)
            .small()
            .outlined()
            .pressed(card.answered)
            .tooltip(format!("{} on {onto}", q.branch))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.answer_with(onto.clone(), cx)))
    });
    let row = div().flex().flex_wrap().gap_2().children(press);
    Some(
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap_3()
            .pb_3()
            .child(div().typeset(t, Role::SmallMuted).child(select::read(costs)))
            .child(row),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        detail::read::follows_writes::lists, ops::asked_merge_wiring as wiring, tabs::DetailKey,
    };
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use murdock_core::forge::{Forge, PrState, fake::FakeForge, fake::opens};
    use murdock_core::git::Git;
    use murdock_core::stack::{Store, branch_states};

    const ANSWERS: [&str; 2] = ["button flow-keep", "button flow-follow"];

    /// main ← low ← top, whose pull request goes to main. It was put on low here, and nothing says which came first.
    fn asked(dir: &tempfile::TempDir, fake: &FakeForge) -> (Git, u64) {
        let git = wiring::stacked_here(dir, &["low", "top"]);
        let bare = dir.path().join("origin.git");
        let sh = |args: &[&str]| crate::app::line_written_on::git(dir.path(), args, "");
        sh(&["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
        sh(&["remote", "add", "origin", bare.to_str().unwrap()]);
        sh(&["push", "-q", "origin", "main", "low", "top"]);
        fake.moves_refs(&bare);
        fake.create_pr(&opens("low", "main")).unwrap();
        let id = fake.create_pr(&opens("top", "main")).unwrap().id;
        let store = Store::load(&git).unwrap();
        assert_eq!(store.get("top").unwrap().parent, "low");
        (git, id)
    }

    fn reads(main: &gpui::Entity<Main>, cx: &mut VisualTestContext, git: &Git, fake: &FakeForge, id: u64) {
        let rows = branch_states(git, fake, &Store::load(git).unwrap(), &[]).unwrap();
        main.update(cx, |m, _| {
            m.settings = None;
            lists(m, rows, None);
            m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id });
        });
    }

    fn card<T>(main: &gpui::Entity<Main>, cx: &VisualTestContext, of: impl Fn(&FlowCard) -> T) -> Option<T> {
        main.read_with(cx, |m, _| m.cards.flow_card.as_ref().map(of))
    }

    fn press(cx: &mut VisualTestContext, what: &'static str) {
        let at = cx.debug_bounds(what).unwrap_or_else(|| panic!("no {what}")).center();
        cx.simulate_click(at, Modifiers::none());
    }

    /// Whether or not its row knew, both answers stand on the card and no command does. Kept, the same card goes on to the
    /// push that points the pull request here. Following leaves nothing to push, and the card goes.
    #[gpui::test]
    fn either_answer_goes_on_to_the_push(cx: &mut TestAppContext) {
        for (known, keeps) in [(true, true), (true, false), (false, true), (false, false)] {
            let (main, cx, fake, _, dir) = wiring::window(cx);
            let (git, id) = asked(&dir, &fake);
            if known {
                reads(&main, cx, &git, &fake, id);
            }
            let work = Work::Push { branch: ("top".into(), None), draft: false };
            main.update(cx, |m, cx| {
                m.settings = None;
                m.propose(0, work, cx);
            });
            let first = card(&main, cx, FlowCard::asks).unwrap();
            assert_eq!(first.is_some(), known, "its first frame");
            cx.run_until_parked();
            let says = card(&main, cx, FlowCard::asks).unwrap().unwrap();
            let asks =
                format!("#{id} goes to main on the host, and top sits on low here. Which one is right?");
            assert_eq!(says, asks);
            let foot = ["button flow-run", "button flow-cancel"];
            let stood = foot.map(|b| cx.debug_bounds(b));

            press(cx, ANSWERS[usize::from(!keeps)]);
            cx.run_until_parked();
            let on = Store::load(&git).unwrap().get("top").unwrap().parent.clone();
            let plan = card(&main, cx, |c| c.plan.clone().unwrap().unwrap());
            if !keeps {
                assert_eq!((on.as_str(), plan), ("main", None), "nothing is left to push");
                continue;
            }
            assert_eq!((on.as_str(), foot.map(|b| cx.debug_bounds(b))), ("low", stood));
            let plan = plan.expect("the push it was of");
            assert_eq!((plan.blocked, plan.steps), (None, vec![format!("Point #{id} at low")]));
            assert!(ANSWERS.iter().all(|b| cx.debug_bounds(b).is_none()));
            press(cx, "button flow-run");
            cx.run_until_parked();
            assert_eq!(fake.pr("top").destination_branch, "low");
            assert_eq!(fake.pr("low").state, PrState::Open);
        }
    }

    /// Kept on a branch that was never pushed, both go up by the same card, and its buttons stay where they were.
    #[gpui::test]
    fn what_it_is_kept_on_goes_up_with_it(cx: &mut TestAppContext) {
        let (main, cx, fake, _, dir) = wiring::window(cx);
        let (git, id) = asked(&dir, &fake);
        let low = fake.pr("low").id;
        fake.ended(low, PrState::Declined, &git.rev_parse("low").unwrap());
        reads(&main, cx, &git, &fake, id);
        main.update(cx, |m, cx| m.propose(0, Work::ForcePush { branch: "top".into() }, cx));
        cx.run_until_parked();
        let foot = ["button flow-run", "button flow-cancel"];
        let stood = foot.map(|b| cx.debug_bounds(b));
        press(cx, ANSWERS[0]);
        cx.run_until_parked();
        let plan = card(&main, cx, |c| c.plan.clone().unwrap().unwrap()).unwrap();
        let steps = ["Open the pull request from low onto main".to_string(), format!("Point #{id} at low")];
        assert_eq!((plan.blocked, &plan.steps[..]), (None, &steps[..]));
        assert_eq!(foot.map(|b| cx.debug_bounds(b)), stood);
    }

    /// One that cannot be written down leaves the question up, to be answered again.
    #[gpui::test]
    fn an_answer_that_fails_can_be_given_again(cx: &mut TestAppContext) {
        let (main, cx, fake, _, dir) = wiring::window(cx);
        let (git, id) = asked(&dir, &fake);
        reads(&main, cx, &git, &fake, id);
        main.update(cx, |m, cx| m.propose(0, Work::PushStack { top: "top".into() }, cx));
        cx.run_until_parked();
        crate::app::line_written_on::git(dir.path(), &["branch", "-m", "top", "gone"], "");
        press(cx, ANSWERS[1]);
        cx.run_until_parked();
        assert_eq!(card(&main, cx, |c| (c.answered, c.asks().is_some())), Some((false, true)));
    }
}
