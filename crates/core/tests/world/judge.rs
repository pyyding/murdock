//! The two judges of a clean-up: what came of it, and whether what it said is so.
//!
//! *Outcome*: no file of mine or theirs is gone, origin's branches moved only where the report names them, what
//! somebody deleted or took off is not back, and the clutter is as it lay.
//! *Said*: no words of git; what stays is said once, with a step; a second clean-up with nobody about moves nothing and says
//! nothing new; the step it names is done here, and then it is not said any more.

use murdock_core::flow::Report;
use murdock_core::forge::{PrState, PullRequest};
use murdock_core::stack::deed::Deed;
use murdock_core::stack::{Action, branch_states, plan, pull_remote, resubmit};

use super::super::support::*;
use super::World;
use super::cast::{Scene, TAKES_OVER, When};

/// Something a judge holds against the run: its kind, the same for each case of it, and what it was here.
#[derive(Debug, Clone)]
pub struct Found {
    pub kind: String,
    pub detail: String,
}

pub type Again<'a> = &'a dyn Fn(&[Deed]) -> anyhow::Result<Report>;

/// A line with what differs from case to case taken out: numbers, commits and paths.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    for w in text.split_whitespace() {
        if w.trim_start_matches(|c: char| !c.is_alphanumeric() && c != '/').starts_with('/') {
            out += "PATH ";
            continue;
        }
        for part in w.split_inclusive(|c: char| !c.is_alphanumeric()) {
            let bare = part.trim_end_matches(|c: char| !c.is_alphanumeric());
            let is_id = bare.len() >= 7 && bare.chars().all(|c| c.is_ascii_hexdigit());
            match is_id {
                true => out += &format!("ID{}", &part[bare.len()..]),
                false => out.extend(part.chars().map(|c| if c.is_ascii_digit() { 'N' } else { c })),
            }
        }
        out.push(' ');
    }
    out.trim_end().chars().take(160).collect()
}

const GITS_WORDS: [&str; 7] =
    ["fatal:", "error:", "exit status", "refs/heads", "refs/remotes", "Git said", "remote ref"];

/// What a line tells a person to do, as far as it is one step here.
#[derive(Debug, PartialEq)]
enum Step {
    Pulls(Vec<String>),
    PutsBack(Vec<String>),
    Deletes(String),
    Restacks(String),
}

fn step(line: &str) -> Option<Step> {
    let after = |words: &str| line.split_once(words).map(|(_, rest)| rest);
    let names = |of: &str| of.split(", ").map(str::to_string).collect::<Vec<_>>();
    if let Some((of, _)) = after("Push ").and_then(|rest| rest.split_once(" to put ")) {
        return Some(Step::PutsBack(names(of)));
    }
    if let Some((of, _)) = after("Pull ").and_then(|rest| rest.split_once(" first")) {
        return Some(Step::Pulls(names(of)));
    }
    if let Some((of, _)) = after(". Restack ").and_then(|rest| rest.split_once(" to let that go")) {
        return Some(Step::Restacks(of.to_string()));
    }
    let of = after(". Delete ").and_then(|rest| rest.split(' ').next());
    of.map(|of| Step::Deletes(of.to_string()))
}

impl Scene<'_> {
    /// The press begins: what ours did before it was for its plan, which said so.
    pub fn starts(&self) {
        let mut history = self.history();
        history.ours();
        history.starts();
    }

    /// The one rule of who may move what (`history.rs`): no commit leaves origin or comes back to it, or leaves or
    /// comes back here, unless the plan that the person saw first names it, or what a clean-up `told`, which asks nothing.
    /// Nor is a pull request of somebody else closed, moved or pushed over, or newer words written over (`pulls.rs`).
    /// And none is nowhere at the end but by the plan.
    pub fn unnamed(&self, plan: &[String], told: &[String]) -> Vec<Found> {
        let mut history = self.history();
        let did = history.unnamed(plan, told).into_iter();
        let says = [plan, told].concat();
        let pulls = history.pulls.unnamed(&says).into_iter();
        let first = says.join("\n");
        let of = |kind: &str, what: String| Found {
            kind: kind.into(),
            detail: format!("{what}; what was said first:\n{first}"),
        };
        did.map(|d| of(d.kind, format!("{} on {}", d.title, d.branch)))
            .chain(pulls.map(|d| of(d.kind, d.detail)))
            .collect()
    }

    /// Both judges on `report`. `again`: the whole clean-up once more, with what a person says yes to. `whole`: whether
    /// the one judged was that too, and not one of what a merge was shown with. A clean-up asks nothing, so its report
    /// is what names.
    pub fn judge(&self, (report, whole): (&Report, bool), again: Again) -> Vec<Found> {
        let mut found = self.unnamed(&[], &report.lines());
        found.extend(self.outcome(report));
        found.extend(self.said(report, whole, again));
        found
    }

    /// Nobody acted since the press began and it did the whole of it, so another one right after does nothing. The
    /// ones excused are those of [`Self::said`], where the next one does the rest.
    pub fn is_settled(&self, report: &Report) -> bool {
        let acts = self.acts();
        let more = |l: &String| l.contains("brought up to origin") || l.ends_with("done already");
        let took_off = self.history().took_off || acts.retargeted || acts.declined;
        !acts.late && !took_off && report.stopped.is_none() && !report.done.iter().any(more)
    }

    fn outcome(&self, report: &Report) -> Vec<Found> {
        let mut out = Vec::new();
        let told = report.lines().join("\n");
        let mut hold = |kind: &str, detail: String| {
            out.push(Found { kind: kind.into(), detail: format!("{detail}; it said:\n{told}") });
        };
        let all = self.w.forge.all_now();
        for b in self.history().moved.iter().filter(|b| *b != "main" && !told.contains(b.as_str())) {
            // The newest, and mine where that is one somebody took it over with.
            let of: Vec<_> = all.iter().filter(|p| p.source_branch == *b).collect();
            let of = &of[of.iter().rposition(|p| p.author != TAKES_OVER).unwrap_or(0)..];
            let named = of.iter().any(|p| {
                let of = format!("#{}", p.id);
                told.match_indices(&of)
                    .any(|(at, _)| !told[at + of.len()..].starts_with(|c: char| c.is_numeric()))
            });
            if !named {
                hold("a branch of origin moved with no word", b.clone());
            }
        }
        for b in self.offered_again() {
            hold("a branch whose pull request merged with all of it is offered for a new one", b);
        }
        for what in self.disturbed() {
            hold("something that lay about is not as it lay", what);
        }
        out
    }

    /// Those here that the list would open a pull request for, though all of it is in one that merged.
    fn offered_again(&self) -> Vec<String> {
        let World { work, origin, git, forge, .. } = self.w;
        let merged: Vec<PullRequest> = forge.all_now();
        let here = tips(work);
        let all_in = |b: &String, at: &String| {
            let last = merged.iter().rfind(|p| p.source_branch == *b && !p.from_fork);
            let head = last.filter(|p| p.state == PrState::Merged).and_then(|p| p.source_commit.clone());
            head.is_some_and(|head| git_ok(origin, &["merge-base", "--is-ancestor", at, &head]))
        };
        let done: Vec<&String> = here.iter().filter(|(b, at)| all_in(b, at)).map(|(b, _)| b).collect();
        if done.is_empty() {
            return Vec::new();
        }
        let rows = branch_states(git, &**forge, &self.store(), &[]).unwrap();
        let offered = rows.iter().filter(|r| r.action() == Some(Action::Submit));
        offered.map(|r| r.branch.clone()).filter(|b| done.contains(&b)).collect()
    }

    /// What of the clutter is otherwise than it was laid.
    fn disturbed(&self) -> Vec<String> {
        let work = &self.w.work;
        let mut out = Vec::new();
        if self.laid.untracked
            && std::fs::read_to_string(work.join("notes/mine.txt")).ok().as_deref() != Some("mine\n")
        {
            out.push("a file that git does not track".to_string());
        }
        if let Some(at) = &self.laid.scratch
            && (sh(work, &["rev-parse", "--abbrev-ref", "HEAD"]) != "scratch"
                || tips(work).get("scratch") != Some(at))
        {
            out.push("the branch that nobody tracks, with the checkout on it".to_string());
        }
        for (at, b) in &self.laid.worktrees {
            if !at.join(".git").exists() || sh(at, &["rev-parse", "--abbrev-ref", "HEAD"]) != *b {
                out.push(format!("the worktree of {b}"));
            }
        }
        out
    }

    fn said(&self, report: &Report, whole: bool, again: Again) -> Vec<Found> {
        let mut out = words(report);
        self.now(When::BeforeAgain);
        let all = || (heads(&self.w.work), heads(&self.w.origin), self.w.forge.writes().len());
        let again = |agreed: &[Deed]| {
            self.history().plans();
            again(agreed)
        };
        let run = |which: &str, out: &mut Vec<Found>| match again(&[]) {
            Ok(r) => {
                out.extend(self.unnamed(&[], &r.lines()));
                Some(r)
            }
            Err(e) => {
                let says = format!("{e:#}");
                out.push(Found { kind: format!("{which} fails: {}", plain(&says)), detail: says });
                None
            }
        };
        let mut last = report.clone();
        if !whole || self.acts().late || !report.asks.is_empty() {
            let Some(next) = run("the clean-up after somebody acted", &mut out) else { return out };
            out.extend(words(&next));
            last = next;
        }
        // One that stopped is followed by one that does the rest. The commits a merge put on a base here, or somebody on what had merged, are looked at by the next one. So is
        // what somebody took off a branch under one that went, what they declined before this could, and one that a
        // child took along while its own pull request goes elsewhere. What sat under a base is looked at once that has no
        // record any more.
        let acts = self.acts();
        let took_off = self.history().took_off || acts.retargeted || acts.declined;
        drop(acts);
        // All under Open in `docs/oracle.md`: a base's record, what was kept for a commit under it, and what merged with
        // more than is here.
        let goes_on = ["others build on it", "merged without what", "somebody took that off"];
        // One deleted on origin may read as landed once what it sat on went.
        let deleted = |r: &Report| r.left.iter().any(|l| l.says.starts_with("Somebody deleted "));
        let has_more =
            |r: &Report| r.left.iter().any(|l| l.says.contains("merged with commits that are not here"));
        let went = |l: &str| l.ends_with("merged, branch deleted");
        // What each sits on is in the record alone.
        let sits = || {
            let all = self.store().branches.into_iter().map(|(b, t)| (b, t.parent));
            all.collect::<std::collections::BTreeMap<_, _>>()
        };
        let (mut was, mut sat, mut quiet) = (all(), sits(), None);
        for _ in 0..3 {
            let Some(next) = run("a second clean-up", &mut out) else { return out };
            let more =
                last.done.iter().any(|l| l.contains("brought up to origin") || l.ends_with("done already"))
                    || (has_more(&last) && !has_more(&next))
                    || ((all() != was || sits() != sat)
                        && (last.stopped.is_some()
                            || last.left.iter().any(|l| goes_on.iter().any(|w| l.typed().contains(w)))
                            || next.done.iter().any(|l| l.contains("a new draft"))))
                    || ((took_off || (all() != was && deleted(&last))) && last.done.iter().any(|l| went(l)));
            if !more {
                quiet = Some(next);
                break;
            }
            (last, was, sat) = (next, all(), sits());
        }
        let Some(quiet) = quiet else {
            out.push(Found { kind: "a clean-up is never done".into(), detail: last.lines().join("\n") });
            return out;
        };
        let both = || format!("first:\n{}\nthen:\n{}", last.lines().join("\n"), quiet.lines().join("\n"));
        if all() != was {
            out.push(Found {
                kind: "a second clean-up with nobody about moves something".into(),
                detail: both(),
            });
        }
        let known = last.lines();
        // Where a pull request goes and what a branch sits on is said again, of what is so still.
        let still = |l: &String| {
            l.starts_with('#') && l.contains(" goes to ")
                || l.ends_with("base updated")
                || l.contains("a new draft")
                || l.strip_suffix(": restacked").is_some_and(|b| {
                    let mut all = last.done.iter().chain(&quiet.done);
                    all.any(|d| d.starts_with(&format!("{b}: ")) && d.contains("a new draft"))
                })
                || l.contains(", which is gone. With ")
        };
        for l in quiet.done.iter().filter(|l| last.done.contains(l) && !still(l)) {
            out.push(Found { kind: format!("a second clean-up does again: {}", plain(l)), detail: both() });
        }
        // One that stays may do so for another reason by now.
        let stays = |l: &String| {
            let mut of = quiet.left.iter().filter(|q| q.typed() == *l);
            // Nor is it where origin has it once the last one restacked it here.
            let moved = |b: &str| last.done.contains(&format!("{b}: restacked"));
            // Nor is one that went along with another that stays.
            let along =
                |b: &str| last.left.iter().any(|was| was.typed().split([' ', ',', ':']).any(|w| w == b));
            of.any(|q| moved(&q.branch) || along(&q.branch))
        };
        // Two that stopped by themselves may stop in one by now: each is not restacked for the same reason.
        let was_stopped = last.stopped.as_ref().map(|s| s.reason.replace('\n', ". ")).unwrap_or_default();
        let stops = |l: &String| {
            let why = l.strip_prefix("stopped at ").and_then(|l| l.split_once(": "));
            why.is_some_and(|(_, why)| {
                let mut of = why.split(". ").filter(|s| s.contains(" is not restacked: ")).peekable();
                of.peek().is_some() && of.all(|s| was_stopped.contains(s))
            })
        };
        for l in quiet
            .lines()
            .iter()
            .filter(|l| !known.iter().any(|k| k.contains(*l)) && !still(l) && !stays(l) && !stops(l))
        {
            out.push(Found {
                kind: format!("a second clean-up says something new: {}", plain(l)),
                detail: both(),
            });
        }
        out.extend(self.does_as_told(&quiet, &again));
        out
    }

    /// Whether `b` has an open pull request of somebody else's.
    fn is_theirs(&self, b: &str) -> bool {
        let of = |p: &PullRequest| p.state == PrState::Open && p.is_of(b) && !p.author_is_me;
        self.w.forge.all_now().iter().any(of)
    }

    /// Does the first step the report names, and looks whether its line is gone by that.
    fn does_as_told(&self, report: &Report, again: Again) -> Vec<Found> {
        let lines = report.left.iter().map(|l| l.typed());
        let lines = lines.chain(report.stopped.iter().map(|s| s.reason.clone()));
        let Some((line, step)) = lines.into_iter().find_map(|l| step(&l).map(|s| (l, s))) else {
            return Vec::new();
        };
        // Their own push puts back what they took off, and mine to it may be refused.
        if let Step::PutsBack(all) = &step
            && let Some(b) = all.iter().find(|b| self.is_theirs(b))
        {
            let detail = format!("{b}: {line}");
            return vec![Found { kind: "it names a push of somebody else's branch".into(), detail }];
        }
        let git = &self.w.git;
        self.history().plans();
        let mut plan = Vec::new();
        if let Step::Pulls(all) = &step {
            let all = all.iter().filter_map(|b| plan::pull(git, &*self.w.forge, b).ok());
            plan.extend(all.flat_map(|p| [p.steps, p.notes].concat()));
        }
        let did: anyhow::Result<()> = match &step {
            Step::Pulls(all) => all.iter().try_for_each(|b| pull_remote(git, b).map(drop)),
            Step::PutsBack(all) => all.iter().try_for_each(|b| puts_back(git, b).map(drop)),
            Step::Deletes(b) => deletes_here(git, &*self.w.forge, b).map(drop),
            Step::Restacks(b) => plan::restack(git, &*self.w.forge, b).and_then(|shown| {
                plan.extend([shown.steps, shown.notes].concat());
                update(git, &*self.w.forge, b).map(drop)
            }),
        };
        plan.push(line.clone());
        let mut out = self.unnamed(&plan, &[]);
        let then = did.map(|()| again(&[]));
        let (what, more) = match then {
            // A pull that takes nothing over, as it would lose a message, names the step after it.
            Err(e)
                if matches!(step, Step::Pulls(_))
                    && ["then force push", "or force push to keep yours"]
                        .iter()
                        .any(|w| format!("{e:#}").contains(w)) =>
            {
                return out;
            }
            Err(e) => ("the step it names does not go", format!("{e:#}")),
            Ok(Err(e)) => ("the step it names leaves a clean-up that fails", format!("{e:#}")),
            Ok(Ok(then)) => {
                out.extend(self.unnamed(&[], &then.lines()));
                if !then.lines().iter().any(|l| l.contains(&line)) {
                    return out;
                }
                ("the step it names does not clear it", then.lines().join("\n"))
            }
        };
        out.push(Found {
            kind: format!("{what}: {}", plain(&line)),
            detail: format!("{line}\n{step:?}\n{more}"),
        });
        out
    }
}

/// Whether a sentence of it tells a person what to do, or which command does it.
fn names_a_step(line: &str) -> bool {
    let does = [
        "Push ",
        "Pull ",
        "Delete ",
        "Sync ",
        "Remove ",
        "Check out ",
        "Commit ",
        "Move ",
        "Ask ",
        "Restack ",
        "Try again",
        "Clean up again",
    ];
    // A base is there for good, and a worktree is the person's own.
    line.contains("others build on it")
        || line.ends_with("it is open in a worktree")
        || line.split(". ").skip(1).any(|s| s.starts_with('`') || does.iter().any(|d| s.starts_with(d)))
}

/// What is wrong with the words of one report by themselves.
pub(super) fn words(report: &Report) -> Vec<Found> {
    let mut out = Vec::new();
    for l in report.lines().iter().filter(|l| GITS_WORDS.iter().any(|w| l.contains(w))) {
        out.push(Found { kind: format!("git's own words: {}", plain(l)), detail: l.clone() });
    }
    let gone = report.done.iter().filter(|l| l.contains("not on origin any more")).cloned();
    for l in report.left.iter().map(|l| l.typed()).chain(gone).filter(|l| !names_a_step(l)) {
        out.push(Found { kind: format!("a line that stays names no step: {}", plain(&l)), detail: l });
    }
    // Where its pull request goes on the host is another question than why it stays.
    let asks = |says: &str| says.starts_with('#') && says.contains(" on the host, and ");
    let mut stays: Vec<&str> =
        report.left.iter().filter(|l| !asks(&l.typed())).map(|l| l.branch.as_str()).collect();
    stays.sort_unstable();
    for two in stays.windows(2).filter(|two| two[0] == two[1]) {
        let kind = "a branch that stays is said twice".to_string();
        out.push(Found { kind, detail: format!("{}:\n{}", two[0], report.lines().join("\n")) });
    }
    out
}

#[cfg(test)]
mod its_own {
    use super::*;

    #[test]
    fn the_step_is_read_from_the_line() {
        let all = |of: &[&str]| of.iter().map(|b| b.to_string()).collect::<Vec<_>>();
        let of = "b1 is not restacked: origin/b1 has 1 commit. Pull b1, b2 first, then run it again";
        assert_eq!(step(of), Some(Step::Pulls(all(&["b1", "b2"]))));
        let of = "b1 stays: somebody deleted it on origin. Push b1 to put it back there, which asks first";
        assert_eq!(step(of), Some(Step::PutsBack(all(&["b1"]))));
        assert_eq!(step("b1 is kept. Delete b1 if nobody needs that"), Some(Step::Deletes("b1".into())));
        let of = "b1 is not restacked: it has the last of “x”. Restack b1 to let that go, or make a branch at 12 to keep it";
        assert_eq!(step(of), Some(Step::Restacks("b1".into())));
        assert_eq!(step("b1 merged earlier and is still here"), None);
        assert!(names_a_step(of) && !names_a_step("b1 merged earlier. It is still here"));
    }
}
