//! The two judges of a clean-up: what came of it, and whether what it said is so.
//!
//! *Outcome*: no file of mine or theirs is gone, origin's branches moved only where the report names them, what
//! somebody deleted or took off is not back, and the clutter is as it lay.
//! *Said*: no words of git; what stays is said once, with a step; a second clean-up with nobody about moves nothing and says
//! nothing new; the step it names is done here, and then it is not said any more.

use std::collections::{BTreeMap, BTreeSet};

use murdock_core::flow::Report;
use murdock_core::forge::{PrState, PullRequest};
use murdock_core::stack::deed::Deed;
use murdock_core::stack::{Action, branch_states, delete_branch, pull_remote};

use super::super::support::*;
use super::cast::{Scene, When};
use super::{World, files};

/// Something a judge holds against the run: its kind, the same for each case of it, and what it was here.
#[derive(Debug, Clone)]
pub struct Found {
    pub kind: String,
    pub detail: String,
}

/// How things stood as the press began.
#[derive(Debug)]
pub struct Before {
    origin: BTreeMap<String, String>,
    /// Every file on a branch here.
    mine: BTreeSet<String>,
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
    let of = after(". Delete ").and_then(|rest| rest.split(' ').next());
    of.map(|of| Step::Deletes(of.to_string()))
}

impl Scene<'_> {
    pub fn before(&self) -> Before {
        let here = tips(&self.w.work);
        let mine = here.values().flat_map(|at| files(&self.w.work, at)).collect();
        Before { origin: tips(&self.w.origin), mine }
    }

    /// Both judges on `report`. `again`: the whole clean-up once more, with what a person says yes to. `whole`: whether
    /// the one judged was that too, and not one of what a merge was shown with.
    pub fn judge(&self, before: &Before, (report, whole): (&Report, bool), again: Again) -> Vec<Found> {
        let mut found = self.outcome(before, report);
        found.extend(self.said(before, report, whole, again));
        found
    }

    /// Nobody acted since the press began and it did the whole of it, so another one right after does nothing. The
    /// ones excused are those of [`Self::said`], where the next one does the rest.
    pub fn is_settled(&self, report: &Report) -> bool {
        let acts = self.acts();
        let more = |l: &String| l.contains("brought up to origin") || l.ends_with("done already");
        let took_off = !acts.off.is_empty() || acts.retargeted || acts.declined;
        !acts.late && !took_off && report.stopped.is_none() && !report.done.iter().any(more)
    }

    /// Work that was on a branch before the press and is on none now, or somebody else's that origin has no more.
    fn lost(&self, before: &Before, report: &Report) -> Vec<Found> {
        let told = report.lines().join("\n");
        let found = |kind: &str, detail: String| Found {
            kind: kind.into(),
            detail: format!("{detail}; it said:\n{told}"),
        };
        let all = |at: &std::path::Path| -> BTreeSet<String> {
            tips(at).values().flat_map(|tip| files(at, tip)).collect()
        };
        let (on_mine, on_origin) = (all(&self.w.work), all(&self.w.origin));
        let acts = self.acts();
        // What they took off or deleted while this ran is theirs to answer for. What was off before, this could see.
        let gone = before
            .mine
            .iter()
            .filter(|f| !on_mine.contains(*f) && !on_origin.contains(*f) && !acts.went.contains(*f));
        let gone = gone.map(|f| found("my work is on no branch any more", f.clone()));
        let theirs = acts.on.iter().filter(|(b, f)| !acts.deleted.contains(b) && !on_origin.contains(f));
        let theirs = theirs.map(|(b, f)| {
            found("somebody else's work is on no branch of origin any more", format!("{f} on {b}"))
        });
        gone.chain(theirs).collect()
    }

    fn outcome(&self, before: &Before, report: &Report) -> Vec<Found> {
        let mut out = self.lost(before, report);
        let told = report.lines().join("\n");
        let mut hold = |kind: &str, detail: String| {
            out.push(Found { kind: kind.into(), detail: format!("{detail}; it said:\n{told}") });
        };
        let there = tips(&self.w.origin);
        let there_has: BTreeMap<&String, BTreeSet<String>> =
            there.iter().map(|(b, at)| (b, files(&self.w.origin, at))).collect();
        let acts = self.acts();

        let store = self.store();
        // One that merged and is sent again on purpose gets a pull request of its own.
        let opened = |b: &String| {
            let all = self.w.forge.all_now().into_iter().filter(|p| p.source_branch == *b && !p.from_fork);
            let [.., was, new] = &all.collect::<Vec<_>>()[..] else { return false };
            acts.deleted.contains(b)
                && was.state == PrState::Merged
                && told.contains(&format!("Opened #{} ", new.id))
        };
        for (b, f) in &acts.off {
            let under = store.ancestors(b).into_iter().chain(["main".to_string()]);
            let has = |b: &String| there_has.get(b).is_some_and(|all| all.contains(f));
            if has(b) && !opened(b) && !under.into_iter().any(|u| has(&u)) {
                hold("what somebody took off is back on origin", format!("{f} on {b}"));
            }
        }
        for b in acts.deleted.iter().filter(|b| there.contains_key(*b) && !opened(b)) {
            hold("a branch that somebody deleted is on origin again", b.clone());
        }
        for (b, at) in &there {
            let ours = before.origin.get(b) != Some(at) && acts.left.get(b) != Some(at);
            let named = self.w.forge.all_now().iter().rfind(|p| p.source_branch == *b).is_some_and(|p| {
                let of = format!("#{}", p.id);
                told.match_indices(&of)
                    .any(|(at, _)| !told[at + of.len()..].starts_with(|c: char| c.is_numeric()))
            });
            if ours && b != "main" && !told.contains(b.as_str()) && !named {
                hold("a branch of origin moved with no word", b.clone());
            }
        }
        drop(acts);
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

    fn said(&self, before: &Before, report: &Report, whole: bool, again: Again) -> Vec<Found> {
        let mut out = words(report);
        self.now(When::BeforeAgain);
        let all = || (heads(&self.w.work), heads(&self.w.origin), self.w.forge.writes().len());
        let run = |which: &str, out: &mut Vec<Found>| match again(&[]) {
            Ok(r) => Some(r),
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
        let took_off = !acts.off.is_empty() || acts.retargeted || acts.declined;
        drop(acts);
        // One deleted on origin may read as landed once what it sat on went.
        let deleted = |r: &Report| r.left.iter().any(|l| l.says.starts_with("Somebody deleted "));
        let went = |l: &str| l.ends_with("merged, branch deleted");
        let (mut was, mut quiet) = (all(), None);
        for _ in 0..3 {
            let Some(next) = run("a second clean-up", &mut out) else { return out };
            // One that is allowed to move something loses nothing either.
            let lost = self.lost(before, &next);
            if !lost.is_empty() {
                out.extend(lost);
                return out;
            }
            let more =
                last.done.iter().any(|l| l.contains("brought up to origin") || l.ends_with("done already"))
                    || (all() != was
                        && (last.stopped.is_some()
                            || last.left.iter().any(|l| l.says.contains("others build on it"))
                            || next.done.iter().any(|l| l.contains("a new draft"))))
                    || ((took_off || (all() != was && deleted(&last))) && last.done.iter().any(|l| went(l)));
            if !more {
                quiet = Some(next);
                break;
            }
            (last, was) = (next, all());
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
            of.any(|q| moved(&q.branch) || last.left.iter().any(|was| was.branch == q.branch))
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
        out.extend(self.does_as_told(&quiet, again));
        out
    }

    /// Does the first step the report names, and looks whether its line is gone by that.
    fn does_as_told(&self, report: &Report, again: Again) -> Vec<Found> {
        let lines = report.left.iter().map(|l| l.typed());
        let lines = lines.chain(report.stopped.iter().map(|s| s.reason.clone()));
        let Some((line, step)) = lines.into_iter().find_map(|l| step(&l).map(|s| (l, s))) else {
            return Vec::new();
        };
        let git = &self.w.git;
        let did: anyhow::Result<()> = match &step {
            Step::Pulls(all) => all.iter().try_for_each(|b| pull_remote(git, b).map(drop)),
            Step::PutsBack(all) => all.iter().try_for_each(|b| puts_back(git, b).map(drop)),
            Step::Deletes(b) => delete_branch(git, &*self.w.forge, b).map(drop),
        };
        let found = |what: &str, more: String| {
            vec![Found {
                kind: format!("{what}: {}", plain(&line)),
                detail: format!("{line}\n{step:?}\n{more}"),
            }]
        };
        if let Err(e) = did {
            // A pull that takes nothing over, as it would lose a message, names the step after it.
            if format!("{e:#}").contains("then force push") {
                return Vec::new();
            }
            return found("the step it names does not go", format!("{e:#}"));
        }
        match again(&[]) {
            Err(e) => found("the step it names leaves a clean-up that fails", format!("{e:#}")),
            Ok(then) if then.lines().iter().any(|l| l.contains(&line)) => {
                found("the step it names does not clear it", then.lines().join("\n"))
            }
            Ok(_) => Vec::new(),
        }
    }
}

/// Whether a sentence of it tells a person what to do, or which command does it.
fn names_a_step(line: &str) -> bool {
    let does =
        ["Push ", "Pull ", "Delete ", "Sync ", "Remove ", "Check out ", "Commit ", "Move ", "Try again"];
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
    let mut stays: Vec<&str> = report.left.iter().map(|l| l.branch.as_str()).collect();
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
        assert_eq!(step("b1 merged earlier and is still here"), None);
        assert!(names_a_step(of) && !names_a_step("b1 merged earlier. It is still here"));
    }
}
