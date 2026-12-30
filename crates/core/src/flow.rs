use std::ops::Deref;
use std::path::PathBuf;

use crate::stack::{deed::Deed, effect::Tips};
use crate::trace::Outcome;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report<S = String> {
    pub done: Vec<S>,
    pub stopped: Option<Stopped>,
    /// What it left undone, because nobody has said yes to it.
    pub asks: Vec<Deed>,
    /// What stays as it was and is no failure, where a person may wonder.
    pub left: Vec<Left>,
    /// Where a merge left the branches that it moved here.
    pub moved: Tips,
    /// A fold left nothing of the folded one: its branch here is deleted, and its pull request is closed.
    pub gone: bool,
}

/// A branch that a run kept on purpose, or could not bring up to date. What broke is a [`Stopped`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub branch: String,
    /// One sentence for a person, with no full stop.
    pub says: String,
    /// Whether a sync that somebody asks for follows it.
    pub cleans: bool,
    /// The command that does it by hand, and when. Too long for a window.
    pub by_hand: Option<String>,
    /// The same with every reason, where a window says less.
    pub at_length: Option<String>,
}

impl Left {
    pub fn of(branch: impl Into<String>, says: impl Into<String>) -> Self {
        Self { branch: branch.into(), says: says.into(), cleans: false, by_hand: None, at_length: None }
    }

    /// The same where no button stands beside it.
    pub fn typed(&self) -> String {
        match &self.by_hand {
            _ if self.cleans => format!("{}. `{} sync` cleans it up", self.says, crate::brand::CLI),
            Some(by_hand) => format!("{}. {by_hand}", self.says),
            None => self.at_length.as_ref().unwrap_or(&self.says).clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    pub at: Option<String>,
    pub reason: String,
    pub next: Next,
}

/// A merge a host was asked for and had not made when it was last read: the pull requests, bottom
/// first, each with the commit it was asked at, the branch they were to land on, when (seconds since
/// 1970), and what the host has done since, "Bitbucket has not answered". It is settled by reading the
/// host again (`forge::rules::look_again`). Only a person's "Ask again" sends a second request
/// (`stack::merge::run_as`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Asked {
    pub prs: Vec<(u64, Option<String>)>,
    pub base: String,
    pub at: u64,
    pub yet: Box<str>,
}

impl Asked {
    pub fn names(&self, ids: &[u64]) -> bool {
        self.prs.iter().any(|(id, _)| ids.contains(id))
    }

    /// The one sentence for it, in the window, the command line and on the phone: "Asked 12 minutes
    /// ago, and Bitbucket has not answered. #1 may still merge." `why` goes before it: what kept a
    /// second request from going through.
    pub fn says(&self, why: &str) -> String {
        let asked = match why.trim_end_matches('.') {
            "" => "Asked".to_string(),
            why => format!("{why}. First asked"),
        };
        let names: Vec<String> = self.prs.iter().map(|(id, _)| format!("#{id}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        format!("{asked} {}, and {}. {} may still merge.", self.ago(), self.yet, crate::text::and(&names))
    }

    fn ago(&self) -> String {
        let (n, unit) = match crate::now().saturating_sub(self.at) / 60 {
            0 => return "just now".into(),
            mins @ ..60 => (mins, "minute"),
            mins @ ..2880 => (mins / 60, "hour"),
            mins => (mins / 1440, "day"),
        };
        format!("{n} {unit}{} ago", crate::text::plural(n as usize))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Again,
    ByHand,
    /// What it did is here, and a push sends it.
    Push,
    /// A merge the host may still make: nothing is known, and nothing may be written, until the
    /// host is read again.
    CheckHost(Asked),
    /// Something the plan was read from moved before the first step, so nothing ran. The new plan is
    /// shown, and only a yes to that one runs.
    PlanAgain,
    Resolve {
        brief: String,
        by_hand: Box<ByHand>,
    },
}

/// A conflict that a person resolves with git, as the window shows it and as its `brief` tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByHand {
    /// The checkout to do it in.
    pub path: PathBuf,
    pub files: Vec<String>,
    /// Each file with the lines that clash, as git merges them.
    pub clash: String,
    /// The command that begins it, and the one that goes on once the files are resolved and staged.
    pub begin: String,
    pub go_on: String,
}

impl<S> Report<S> {
    pub fn ok(done: Vec<S>) -> Self {
        Self { done, stopped: None, asks: Vec::new(), left: Vec::new(), moved: Tips::new(), gone: false }
    }

    pub fn stopped(done: Vec<S>, stopped: Stopped) -> Self {
        Self {
            done,
            stopped: Some(stopped),
            asks: Vec::new(),
            left: Vec::new(),
            moved: Tips::new(),
            gone: false,
        }
    }

    pub fn is_partial(&self) -> bool {
        self.stopped.is_some()
    }

    pub fn outcome(&self) -> Outcome {
        if self.is_partial() { Outcome::Partial } else { Outcome::Ok }
    }

    /// Nothing ran, as what the plan was read from is otherwise now: what moved.
    pub fn plan_again(&self) -> Option<&str> {
        self.stopped.as_ref().filter(|s| s.next == Next::PlanAgain).map(|s| s.reason.as_str())
    }

    /// The merge it stopped at, which the host may still make.
    pub fn asked(&self) -> Option<&Asked> {
        match &self.stopped.as_ref()?.next {
            Next::CheckHost(asked) => Some(asked),
            _ => None,
        }
    }

    pub fn extend(&mut self, other: Report<S>) {
        self.done.extend(other.done);
        self.asks.extend(other.asks);
        self.left.extend(other.left);
        self.moved.extend(other.moved);
        if self.stopped.is_none() {
            self.stopped = other.stopped;
        }
    }
}

impl Report<String> {
    /// The same after a person was `shown` what it would leave: where it left that and stopped at nothing else, it
    /// did all it said, and what is left is told with the rest.
    pub fn as_shown(mut self, shown: &[String]) -> Self {
        let Some(stop) = self.stopped.take() else { return self };
        let (said, git) = stop.reason.split_once(crate::notice::GIT_SAID).unwrap_or((&stop.reason, ""));
        let mut lines = said.lines();
        let first = lines.next().unwrap_or_default().to_string();
        let agreed = |line: &&str| {
            let why = line.split_once(": ").filter(|(at, _)| at.starts_with("Stopped at "));
            why.is_some_and(|(_, why)| shown.iter().any(|s| s == why))
        };
        let (left, mut stays): (Vec<&str>, Vec<&str>) = lines.partition(agreed);
        let named = |why: &str| Left::of(why.split(' ').next().unwrap_or_default(), why);
        let left: Vec<Left> = left.iter().filter_map(|l| Some(named(l.split_once(": ")?.1))).collect();
        if stays.is_empty() && stop.next == Next::ByHand && shown.contains(&first) {
            self.left.push(named(&first));
        } else {
            stays.insert(0, &first);
            let mut reason = stays.join("\n");
            if !git.is_empty() {
                reason = format!("{reason}{}{git}", crate::notice::GIT_SAID);
            }
            self.stopped = Some(Stopped { at: stop.at.clone(), reason, next: stop.next.clone() });
        }
        self.left.extend(left);
        self
    }

    pub fn lines(&self) -> Vec<String> {
        let mut out = self.done.clone();
        out.extend(self.left.iter().map(Left::typed));
        if let Some(s) = &self.stopped {
            out.push(s.describe());
        }
        out
    }

    pub fn describe(&self) -> String {
        self.lines().join("; ")
    }

    /// What a person is told of it, where `lines` is the run's own log. What stopped it, and each that it left,
    /// has a line of its own.
    pub fn told(&self) -> String {
        use crate::stack::said;
        let mut done = self.done.clone();
        // The stop says it, with why.
        if self.stopped.as_ref().is_some_and(|s| s.next == Next::Push) {
            done.retain(|l| !l.ends_with(said::NOT_PUSHED));
        }
        let whole = |s: &str| s.trim_end_matches('.').to_string();
        let done: Vec<String> = said::receipts(&done).iter().map(|s| whole(s)).collect();
        let stop = self.stopped.as_ref().map(|s| crate::notice::capitalised(&whole(&s.told())));
        let left = self.left.iter().map(|l| whole(&l.says));
        let lines = [done.join(". ")].into_iter().chain(stop).chain(left);
        let lines = lines.filter(|l| !l.is_empty());
        lines.reduce(|all, line| crate::notice::joined(&all, &line)).unwrap_or_default()
    }

    pub fn is_nothing(&self) -> bool {
        self.done.is_empty() && self.left.is_empty() && self.stopped.is_none()
    }
}

impl<S> Deref for Report<S> {
    type Target = Vec<S>;

    fn deref(&self) -> &Vec<S> {
        &self.done
    }
}

impl Stopped {
    pub fn at(at: impl Into<String>, reason: impl Into<String>, next: Next) -> Self {
        Self { at: Some(at.into()), reason: reason.into(), next }
    }

    /// One stop that says both, and is at the one there is something to resolve in.
    pub fn and(self, more: Self) -> Self {
        let (mut all, more) = match more.next {
            Next::Resolve { .. } if !matches!(self.next, Next::Resolve { .. }) => (more, self),
            _ => (self, more),
        };
        all.reason = crate::notice::joined(&all.reason, &crate::notice::capitalised(&more.told()));
        all
    }

    pub fn describe(&self) -> String {
        if self.next == Next::PlanAgain {
            return format!("nothing was merged: {}", self.reason);
        }
        let where_ = match &self.at {
            Some(at) => format!("stopped at {at}: "),
            None => "stopped: ".to_string(),
        };
        let then = if self.next == Next::Again { " — run it again to carry on" } else { "" };
        format!("{where_}{}{then}", self.why())
    }

    /// `describe` for a person, who reads that it stopped where what did not go is said.
    pub fn told(&self) -> String {
        if self.next == Next::Push { self.why() } else { self.describe() }
    }

    pub fn why(&self) -> String {
        match &self.next {
            Next::CheckHost(asked) => asked.says(&self.reason),
            _ => self.reason.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What was shown comes out of a stop that says more, in either order, and all of what is told keeps its line.
    #[test]
    fn what_a_card_said_it_would_leave_is_not_what_stopped_it() {
        let away = "restacked #7, not pushed: origin does not answer. Git said: git push failed: x";
        let push = Stopped { at: None, reason: away.into(), next: Next::Push };
        let left = |b: &str| Stopped::at(b, format!("{b} is not restacked: it moved"), Next::ByHand);
        let done = vec!["#7 export-1: restacked, not pushed".to_string()];
        let (shown, both) = ([left("b").reason, left("c").reason], push.and(left("b")));
        let report = Report::stopped(done.clone(), both.clone()).as_shown(&shown);
        let stop = report.stopped.clone().unwrap();
        assert_eq!((stop.reason.as_str(), stop.next), (away, Next::Push), "git's words stay at the end");
        let says = "Restacked #7, not pushed: origin does not answer\nb is not restacked: it moved";
        assert_eq!(crate::notice::plain(&report.told()), says);
        assert!(report.told().ends_with(". Git said: git push failed: x"));
        let untold = Report::stopped(done, both).as_shown(&[]);
        assert!(
            crate::notice::plain(&untold.told()).ends_with("\nStopped at b: b is not restacked: it moved")
        );
        let all = Report::stopped(Vec::new(), left("b").and(left("c"))).as_shown(&shown);
        let left: Vec<String> = all.left.iter().map(|l| l.says.clone()).collect();
        assert_eq!((left, all.stopped), (shown.to_vec(), None));
    }

    #[test]
    fn a_waiting_merge_says_how_long_ago_it_was_asked() {
        let asked = |secs| Asked {
            prs: vec![(1, None), (2, None)],
            base: "main".into(),
            at: crate::now() - secs,
            yet: "Bitbucket has not answered".into(),
        };
        for (secs, ago) in [
            (20, "just now"),
            (65, "1 minute ago"),
            (3 * 3600 + 5, "3 hours ago"),
            (3 * 86400 + 5, "3 days ago"),
        ] {
            assert_eq!(asked(secs).ago(), ago);
        }
        let stop = |why| Stopped::at("a", why, Next::CheckHost(asked(125))).describe();
        let says = "sked 2 minutes ago, and Bitbucket has not answered. #1 and #2 may still merge.";
        assert_eq!(stop(""), format!("stopped at a: A{says}"));
        assert_eq!(stop("409 not now."), format!("stopped at a: 409 not now. First a{says}"));
    }

    #[test]
    fn a_report_says_what_landed_and_where_it_stopped() {
        let r: Report = Report::stopped(
            vec!["merged #1".into(), "merged #2".into()],
            Stopped::at("feat-c", "the host said no", Next::Again),
        );
        assert!(r.is_partial());
        assert_eq!(r.outcome(), Outcome::Partial);
        assert_eq!(r.len(), 2, "the steps that landed read like a list");
        assert_eq!(
            r.lines().last().unwrap(),
            "stopped at feat-c: the host said no — run it again to carry on"
        );
        assert!(Report::<String>::ok(vec![]).is_nothing());
    }

    #[test]
    fn a_report_carries_the_steps_of_the_flow_after_it_and_its_first_stop() {
        let mut r: Report = Report::ok(vec!["merged #1".into()]);
        r.extend(Report::stopped(vec!["retargeted #2".into()], Stopped::at("feat-b", "no", Next::ByHand)));
        r.extend(Report::stopped(vec![], Stopped::at("feat-c", "later", Next::Again)));
        assert_eq!(*r, ["merged #1", "retargeted #2"]);
        assert_eq!(r.stopped.and_then(|s| s.at).as_deref(), Some("feat-b"));
    }
}
