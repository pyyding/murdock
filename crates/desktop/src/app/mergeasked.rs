//! A merge the host was asked for and has not made, kept until the host shows how it went.
//! Nothing is written for it meanwhile. It is looked at again on every read of its repository's
//! list and, while its card is open, every few seconds. What follows a landing is what follows
//! one seen at once (`after_landing`, `catch_up`).

use super::{
    AgentPrompt, Main, OrGone, Resume, guess::Guess, ops::StackOp, tasks::TaskMove, toasts::ToastAct,
};
use crate::off::Off;
use gpui::Context;
use murdock_core::{
    flow::{Asked, Next, Report},
    forge::{
        ErrorKind,
        rules::{self, Merge},
    },
    notice::{Said, Tone},
    stack::{
        effect::Agreed,
        said::{Landed, Told},
    },
    text,
    usage::Event,
};
use std::time::{Duration, Instant};

const LOOK: Duration = Duration::from_secs(5);

pub(super) struct AskedMerge {
    key: u64,
    pub(super) repo: usize,
    asked: Asked,
    /// What kept a second request from going through, else empty.
    why: String,
    /// The pull request on the host: what the card's button says, and where it goes.
    pub(super) open: Option<(String, String)>,
    pub(super) card: Option<u64>,
    then: Then,
    looking: bool,
}

/// What follows a merge that is not known yet, once it is.
pub(super) struct Then {
    /// What a landing is counted under: the pull request, or the branch a stack merge was asked for.
    pub(super) target: String,
    /// The stack is merged whole once these land: of how many.
    pub(super) whole: Option<usize>,
    pub(super) moving: Option<TaskMove>,
    /// The branch of the last one that landed before it: its sync waits too.
    pub(super) held_sync: Option<String>,
    /// Every one the host has shown merged since the press, the lowest first.
    pub(super) landed: Vec<u64>,
    /// What the card showed of what follows. A yes to somebody else's pull requests does not last until then.
    pub(super) agreed: Agreed,
}

/// A merge from here that ended, which its sync says again with what that did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MergeSaid {
    pub(super) landed: Landed,
    /// The top one of a stack that stopped, whose Merge goes on.
    pub(super) again: Option<u64>,
    /// The pull request it was started on.
    pub(super) on: u64,
}

impl MergeSaid {
    fn full(&self, said: &Said) -> String {
        let Some(rest) = &said.detail else { return said.title.clone() };
        let mark = if self.landed.stopped.is_some() { ':' } else { '.' };
        format!("{}{mark} {rest}", said.title)
    }
}

/// Pull requests the host shows merged.
pub(super) struct Landing {
    pub(super) target: String,
    pub(super) prs: Vec<u64>,
    pub(super) whole: Option<usize>,
    /// The guess that already took them off the list, where one was made when the merge was sent.
    pub(super) gone: Option<u64>,
}

impl super::state::Cards {
    pub(super) fn asked_on(&self, repo: usize, card: u64) -> Option<&AskedMerge> {
        self.asked.iter().find(|a| a.repo == repo && a.card == Some(card))
    }

    /// What is asked for again is followed by that request, and no longer by the kept one.
    pub(super) fn let_go(&mut self, repo: usize, prs: &[u64]) {
        self.asked.retain(|a| a.repo != repo || !a.asked.names(prs));
    }
}

impl AskedMerge {
    /// The lowest one the host has not shown merged.
    pub(super) fn first(&self) -> Option<u64> {
        self.asked.prs.first().map(|(id, _)| *id)
    }

    /// Said once, on the card, as long ago as it is now.
    pub(super) fn says(&self) -> String {
        self.asked.says(&self.why)
    }
}

/// One pull request that did not merge, in the words of a stack's.
fn no_merge(id: u64, why: &str) -> Told {
    let wrong = Some(murdock_core::notice::plain_sentence(why));
    Told { title: format!("#{id} did not merge"), wrong, did: Vec::new() }
}

impl Main {
    /// The merge of one pull request was refused.
    pub(super) fn did_not_merge(&mut self, repo: usize, id: u64, e: &anyhow::Error) {
        self.cards.merge_told((repo, id), &[], no_merge(id, &format!("{e:#}")), None);
        self.fail_kind(format!("#{id} did not merge: {e:#}"), ErrorKind::of(e));
    }

    fn fail_merge(&mut self, says: String, on: (usize, u64)) {
        self.record_on(says.clone().into(), true, Some(on));
        self.notices.settled(on);
        if !self.cards.merge_up(on.0, on.1) {
            self.toast_failure(Tone::Error, &says, None, None);
            self.notices.opens(&says, on);
        }
    }

    /// The waiting card's "Ask again": the host is read first, and only while it still shows the merge
    /// open does the merge card come up for it (`asked_looked`).
    pub(super) fn merge_again(&mut self, repo: usize, card: u64, cx: &mut Context<Self>) {
        let Some(asked) = self.cards.asked_on(repo, card) else { return };
        self.running.ask_again = asked.asked.prs.last().map(|(id, _)| (repo, *id));
        self.cards.close_card(cx);
        self.look_asked(repo, cx);
    }

    /// Counted, the row gone and its tasks moved: the same whenever the host shows them merged.
    pub(super) fn after_landing(
        &mut self,
        repo: usize,
        landing: Landing,
        moving: Option<TaskMove>,
        cx: &mut Context<Self>,
    ) {
        let Landing { target, prs, whole, gone } = landing;
        let gone =
            gone.unwrap_or_else(|| self.guess(repo, Guess::Gone { prs: prs.clone(), branches: Vec::new() }));
        self.cards.guesses.confirm(gone, Instant::now());
        self.record_usage(repo, Event::Merged { target: target.clone(), pull_requests: prs.len() });
        if let Some(moving) = moving.and_then(|m| m.landed(&prs)) {
            self.move_merged_tasks(repo, moving, cx);
        }
        if let Some(n) = whole {
            self.record_usage(repo, Event::StackMerged { target, pull_requests: n });
        }
    }

    /// The checkout follows what merged, from `branch`, and goes by what was `agreed` (`StackOp::Sync`); with nothing merged the list is
    /// read again. `after` is said at once, and once more with what the checkout did in the same toast.
    pub(super) fn catch_up(
        &mut self,
        repo: usize,
        branch: Option<String>,
        agreed: Option<Agreed>,
        after: Option<MergeSaid>,
        cx: &mut Context<Self>,
    ) {
        if let Some(after) = &after {
            self.landed(repo, after);
        }
        let has_git = self.repos.session(repo).is_some_and(|s| s.git.is_some());
        match branch.filter(|_| has_git) {
            Some(branch) => self.stack_op(
                repo,
                StackOp::Sync { branch, agreed: agreed.map(Box::new), after: after.map(Box::new) },
                cx,
            ),
            None => self.after_write(repo, true, cx),
        }
    }

    fn landed(&mut self, repo: usize, after: &MergeSaid) {
        let said = after.landed.says(None);
        let failed = after.landed.stopped.is_some();
        self.record_on(after.full(&said).into(), failed, failed.then_some((repo, after.on)));
        let resume = after.again.map(|pr| Resume::Merge { repo, pr });
        self.cards.merge_told((repo, after.on), &after.landed.prs, after.landed.told(None), resume.clone());
        resume.iter().for_each(|r| self.carry_on(r.clone()));
        self.tell_landed(repo, after, said, resume.map(ToastAct::Resume), false);
    }

    /// The sync after a merge ended. A merge offers no Undo, and so neither does this: what merged stays merged.
    pub(super) fn landed_and_synced(
        &mut self,
        repo: usize,
        after: &MergeSaid,
        report: &Report,
        again: StackOp,
        cx: &mut Context<Self>,
    ) {
        self.running.way_back = None;
        self.notices.retract(&after.full(&after.landed.says(None)));
        let mut act = after.again.map(|pr| ToastAct::Resume(Resume::Merge { repo, pr }));
        if !report.is_nothing() {
            let partial = report.is_partial();
            self.record_on(report.told().into(), partial, partial.then_some((repo, after.on)));
            self.has_left(report);
        }
        match report.stopped.as_ref().map(|s| &s.next) {
            Some(next @ Next::Resolve { brief, .. }) => {
                if let Some(last) = self.history.activity.last_mut() {
                    last.prompt = AgentPrompt::to_resolve(next);
                }
                act = Some(ToastAct::CopyBrief(brief.clone()));
            }
            Some(Next::Again) if act.is_none() => {
                let resume = Resume::Op(repo, again);
                self.carry_on(resume.clone());
                act = Some(ToastAct::Resume(resume));
            }
            None if act.is_none() => {
                if let Some(left) = report.left.iter().find(|l| l.cleans) {
                    let resume = Resume::CleanUp { repo, branch: left.branch.clone() };
                    self.carry_on(resume.clone());
                    act = Some(ToastAct::Resume(resume));
                }
            }
            _ => {}
        }
        let resume = match &act {
            Some(ToastAct::Resume(resume)) => Some(resume.clone()),
            _ => None,
        };
        self.cards.merge_told((repo, after.on), &after.landed.prs, after.landed.told(Some(report)), resume);
        self.tell_landed(repo, after, after.landed.says(Some(report)), act, report.is_partial());
        crate::frames::notify(cx);
    }

    /// Where the window of the merge is up it says this itself.
    fn tell_landed(
        &mut self,
        repo: usize,
        after: &MergeSaid,
        said: Said,
        act: Option<ToastAct>,
        partial: bool,
    ) {
        self.notices.settled((repo, after.on));
        if self.cards.merge_up(repo, after.on) {
            return;
        }
        let failed = partial || after.landed.stopped.is_some();
        let tone = if failed { Tone::Error } else { Tone::Success };
        let last = self.history.activity.last().filter(|_| failed);
        let prompt = last.and_then(|a| a.prompt.as_ref()).map(|p| p.text().to_string());
        let full = after.full(&said);
        self.notices.tell_landed(tone, &full, said, prompt, act);
        if failed {
            self.notices.opens(&full, (repo, after.on));
        }
    }

    /// Keeps a merge the host has and has not made. One short line says so. The card says the rest.
    pub(super) fn keep_asked(
        &mut self,
        repo: usize,
        asked: Asked,
        why: String,
        mut then: Then,
        cx: &mut Context<Self>,
    ) {
        let Some(&(first, _)) = asked.prs.first() else { return };
        let host = self.repos.session(repo).map(|s| s.forge.kind().label()).unwrap_or_default();
        let url = (self.repos.get(repo))
            .and_then(|r| r.read.ready())
            .and_then(|rows| rows.iter().filter_map(|i| i.pr.as_ref()).find(|p| p.id == first))
            .and_then(|p| p.url.clone());
        self.cards.asked_seq += 1;
        let key = self.cards.asked_seq;
        then.agreed.deeds.clear();
        self.cards.asked.retain(|a| a.repo != repo || a.asked.prs != asked.prs);
        self.cards.asked.push(AskedMerge {
            key,
            repo,
            asked,
            why,
            open: url.map(|url| (format!("Open #{first} on {host}"), url)),
            card: self.cards.live_id(repo),
            then,
            looking: false,
        });
        let on = self.cards.live_id(repo).and_then(|card| self.cards.started_on(repo, card));
        self.waits(format!("#{first}: not known yet whether it merged"), on.map(|pr| (repo, pr)));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let kept = this
                    .update(cx, |this, cx| {
                        let Some(a) = this.cards.asked.iter().find(|a| a.key == key) else { return false };
                        let (repo, card) = (a.repo, a.card);
                        let shown = this.cards.flow_card.as_ref().map(|c| c.id());
                        if card.is_some() && card == shown {
                            this.look_asked(repo, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !kept {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads again what the host shows of every merge kept for `repo`. Nothing is sent.
    pub(super) fn look_asked(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(repo) else { return };
        let due = self.cards.asked.iter_mut().filter(|a| a.repo == repo && !a.looking);
        let due: Vec<(u64, Asked)> = due
            .map(|a| {
                a.looking = true;
                (a.key, a.asked.clone())
            })
            .collect();
        for (key, asked) in due {
            let session = session.clone();
            cx.spawn(async move |this, cx| {
                let looked = cx
                    .background_executor()
                    .off(move || rules::look_again(session.forge.as_ref(), &asked))
                    .await;
                this.update(cx, |this, cx| this.asked_looked(key, looked, cx)).or_gone();
            })
            .detach();
        }
    }

    fn asked_looked(&mut self, key: u64, looked: Merge, cx: &mut Context<Self>) {
        let Some(at) = self.cards.asked.iter().position(|a| a.key == key) else { return };
        self.cards.asked[at].looking = false;
        let (landed, left, refused) = match looked {
            Merge::Landed(all) => (all, None, None),
            Merge::Unknown { landed, asked, .. } => (landed, Some(asked), None),
            Merge::Refused { landed, why } => (landed, None, Some(format!("{why:#}"))),
        };
        let repo = self.cards.asked[at].repo;
        if !landed.is_empty() {
            let prs: Vec<u64> = landed.iter().map(|p| p.id).collect();
            let kept = &mut self.cards.asked[at].then;
            kept.held_sync = landed.last().map(|p| p.source_branch.clone());
            kept.landed.extend(&prs);
            let whole = kept.whole.filter(|_| left.is_none() && refused.is_none());
            let (target, moving) = (kept.target.clone(), kept.moving.clone());
            self.mark_merged(repo, &prs);
            if let Some(card) = self.cards.asked[at].card {
                let landed = self.cards.asked[at].then.landed.clone();
                self.cards.merged_so_far(card, landed);
            }
            self.after_landing(repo, Landing { target, prs, whole, gone: None }, moving, cx);
        }
        if let Some(left) = left {
            // The rest is still with the host, and so nothing is written yet.
            let wants = self.running.ask_again.filter(|(r, id)| {
                *r == repo && self.running.merge.is_none() && left.prs.iter().any(|(pr, _)| pr == id)
            });
            self.cards.asked[at].asked = left;
            if let Some((_, id)) = wants {
                self.running.pending_merge = wants;
                self.open_pr(repo, id, cx);
            }
            crate::frames::notify(cx);
            return;
        }
        let kept = self.cards.asked.remove(at);
        self.running.ask_again = None;
        let names: Vec<String> = kept.then.landed.iter().map(|id| format!("#{id}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let says = match (&refused, kept.asked.prs.get(landed.len())) {
            (Some(why), Some((id, _))) => format!("#{id} did not merge: {why}"),
            (Some(why), None) => format!("It did not merge: {why}"),
            (None, _) => format!("Merged {} into {}", text::and(&names), kept.asked.base),
        };
        let refused_at = refused.as_ref().and(kept.asked.prs.get(landed.len()));
        self.cards.run_asked_settled(&kept, refused_at.map(|(id, _)| (*id, says.as_str())));
        let on = kept.card.and_then(|card| self.cards.started_on(repo, card));
        if let Some(card) = kept.card {
            self.cards.end_asked(card, refused.as_deref(), &says);
        }
        let prs = kept.then.landed;
        let on = on.or(prs.first().copied());
        let on = on.or(refused_at.map(|(id, _)| *id)).unwrap_or_default();
        let stopped = refused.zip(refused_at).map(|(why, (id, _))| (*id, String::new(), why));
        let after = match stopped {
            stopped if !prs.is_empty() => Some(MergeSaid {
                landed: Landed { stopped, ..Landed::all(prs, &*kept.asked.base) },
                again: None,
                on,
            }),
            stopped => {
                if let Some((id, _, why)) = stopped {
                    self.cards.merge_told((repo, on), &[], no_merge(id, &why), None);
                }
                self.fail_merge(says, (repo, on));
                None
            }
        };
        self.catch_up(repo, kept.then.held_sync, Some(kept.then.agreed), after, cx);
        crate::frames::notify(cx);
    }
}
