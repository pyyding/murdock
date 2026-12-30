//! What is said where the branch a pull request goes to has commits that it has not, and what a press then does. The
//! window, the phone and the command line all say it by this.

use super::{BranchInfo, BranchState, offers, placed::Question, plan::Plan};
use crate::config::SyncHow;
use crate::forge::PrState;
use crate::text::plural;

/// `new` is how many, where that is known.
pub fn has_new(onto: &str, new: Option<usize>) -> String {
    match new {
        Some(n) => format!("{onto} has {n} new commit{}", plural(n)),
        None => format!("{onto} has new commits"),
    }
}

/// A name longer than this is cut in its middle, where there is one line for it.
const SHORT: usize = 28;

/// `name` as one line has room for it: both its ends say which it is.
pub fn short(name: &str) -> String {
    let letters: Vec<char> = name.chars().collect();
    if letters.len() <= SHORT {
        return name.into();
    }
    if let (Some((first, _)), Some((_, last))) = (name.split_once('/'), name.rsplit_once('/')) {
        let cut = format!("{first}/…/{last}");
        if cut.chars().count() <= SHORT {
            return cut;
        }
    }
    let half = (SHORT - 1) / 2;
    let of = |part: &[char]| part.iter().collect::<String>();
    format!("{}…{}", of(&letters[..half]), of(&letters[letters.len() - half..]))
}

/// The button beside what was said of the base.
pub fn preview(how: SyncHow) -> &'static str {
    match how {
        SyncHow::Rebase => "Preview rebase",
        SyncHow::Merge => "Preview merge into this branch",
    }
}

/// The same where nothing beside it names the base, as in a menu.
pub fn preview_of(how: SyncHow, onto: &str) -> String {
    preview_whole(how, &short(onto))
}

/// The same with the base by its whole name.
pub fn preview_whole(how: SyncHow, onto: &str) -> String {
    match how {
        SyncHow::Rebase => format!("Preview rebase onto {onto}"),
        SyncHow::Merge => format!("Preview merge from {onto}"),
    }
}

pub fn title(how: SyncHow, branch: &str, onto: &str) -> String {
    match how {
        SyncHow::Rebase => format!("Rebase {branch} onto {onto}"),
        SyncHow::Merge => format!("Merge {onto} into {branch}"),
    }
}

/// `forced`: what is pushed replaces what origin has.
pub fn tip(how: SyncHow, (branch, onto): (&str, &str), forced: bool) -> String {
    let does = title(how, branch, onto);
    match how {
        SyncHow::Rebase => format!("{does}, then force push. Review each branch before you confirm."),
        SyncHow::Merge => {
            let push = if forced { "force push" } else { "push" };
            format!("{does}, then {push} {branch}. Review the steps before you confirm.")
        }
    }
}

/// The button that does `plan`, or that would where it is not read or cannot run.
pub fn verb(how: SyncHow, plan: Option<&Plan>) -> &'static str {
    let runs = plan.filter(|p| p.blocked.is_none() && !p.steps.is_empty());
    let (moves, forces) = runs.map_or((true, how == SyncHow::Rebase), |p| (p.moves, p.forces));
    match (how, moves, forces) {
        (_, false, false) => "Push",
        (_, false, true) => "Force push",
        (SyncHow::Rebase, _, false) => "Rebase and push",
        (SyncHow::Rebase, _, true) => "Rebase and force push",
        (SyncHow::Merge, _, false) => "Merge and push",
        (SyncHow::Merge, _, true) => "Merge and force push",
    }
}

/// Where a press on Restack moves one that conflicts with where it goes.
pub fn restack_tip(branch: &str, onto: &str) -> String {
    format!("{}, then force push. {NOTHING_CHANGES}", title(SyncHow::Rebase, branch, onto))
}

pub const NOTHING_CHANGES: &str = "If there’s a conflict, nothing changes.";

/// The list's sentence of one that waits for a push, or that its base has moved on from.
pub fn sentence(info: &BranchInfo) -> Option<String> {
    let unsent = info.state.unsent();
    let (draft, base) = match &info.state {
        BranchState::Outdated { onto, draft, new, .. } => (*draft, Some(format!("{}.", has_new(onto, *new)))),
        _ => {
            unsent?;
            (false, info.clashes_with().map(|onto| format!("This branch conflicts with {onto}.")))
        }
    };
    let push = unsent.map(|n| match info.facts.rewrites {
        true => "Rewritten here. Force push replaces the version on origin.".into(),
        false => format!("{n} commit{} to push.", plural(n)),
    });
    let said: Vec<String> = draft.then(|| "Draft.".into()).into_iter().chain(push).chain(base).collect();
    Some(said.join(" "))
}

/// What a page says of the base of its pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newer {
    pub onto: String,
    pub says: String,
    /// Whether the button is beside it. What origin has of the branch itself comes first, and no rebase starts
    /// while another is unfinished.
    pub offers: bool,
    /// What it asks instead, which its button then opens.
    pub asks: Option<Question>,
}

/// The button beside a question, and what the one that pushes says besides.
pub const CHOOSE: &str = "Choose…";

pub fn asks_first(q: &Question) -> String {
    format!("Asks first where #{} goes: {} as here, or {} as on the host", q.pr, q.here, q.there)
}

/// None too where something else says it: a base that merged, and a conflict with no push waiting, which has Restack.
pub fn newer(infos: &[&BranchInfo], info: &BranchInfo) -> Option<Newer> {
    let pr = info.pr.as_ref().filter(|p| p.author_is_me && p.state == PrState::Open)?;
    if offers::parent_merged(infos, info).is_some() {
        return None;
    }
    let onto = pr.destination_branch.clone();
    if let Some(q) = &info.facts.question {
        let says = format!("Goes to {} on the host, sits on {} here", short(&q.there), short(&q.here));
        return Some(Newer { onto, says, offers: false, asks: Some(q.clone()) });
    }
    let has = |new| has_new(&short(&onto), new);
    let (says, offers) = match &info.state {
        BranchState::Outdated { new, .. } => (has(*new), true),
        BranchState::Behind { .. } | BranchState::RemoteChanged if info.facts.outdated => {
            (has(info.facts.base_new), false)
        }
        _ => {
            info.clashes_with().filter(|_| info.state.unsent().is_some())?;
            (format!("This branch conflicts with {}", short(&onto)), true)
        }
    };
    Some(Newer { says, offers: offers && !info.facts.rebase_here, onto, asks: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: &str = "release/2026/q4/billing-v2";
    const LONGER: &str = "release/2026/q4/enterprise/billing-v2";

    #[test]
    fn it_says_how_many_where_that_is_known() {
        assert_eq!(has_new("main", Some(1)), "main has 1 new commit");
        assert_eq!(has_new("main", Some(3)), "main has 3 new commits");
        assert_eq!(has_new("main", None), "main has new commits");
        assert_eq!(has_new(&short(LONGER), Some(3)), "release/…/billing-v2 has 3 new commits");
    }

    #[test]
    fn only_the_middle_of_a_long_name_goes() {
        assert_eq!((short("main"), short(LONG)), ("main".into(), LONG.into()));
        let flat = short("the-branch-everybody-has-worked-on-since-spring");
        assert!(flat.starts_with("the-branch") && flat.ends_with("since-spring"), "{flat}");
        for name in [LONGER, &"ä".repeat(60), &format!("a/{}/b", "x/".repeat(40))] {
            assert!(short(name).chars().count() <= SHORT, "{name}");
        }
    }

    #[test]
    fn each_way_is_said_by_its_own_name() {
        use SyncHow::{Merge, Rebase};
        assert_eq!([preview(Rebase), preview(Merge)], ["Preview rebase", "Preview merge into this branch"]);
        assert_eq!(preview_of(Rebase, "main"), "Preview rebase onto main");
        assert_eq!(preview_of(Rebase, LONGER), "Preview rebase onto release/…/billing-v2");
        assert_eq!(preview_of(Merge, "main"), "Preview merge from main");
        assert_eq!(title(Rebase, "limits", LONGER), format!("Rebase limits onto {LONGER}"));
        assert_eq!(title(Merge, "limits", "main"), "Merge main into limits");
        let at = ("limits", "main");
        assert_eq!(
            tip(Rebase, at, false),
            "Rebase limits onto main, then force push. Review each branch before you confirm."
        );
        assert_eq!(
            [tip(Merge, at, false), tip(Merge, at, true)],
            [
                "Merge main into limits, then push limits. Review the steps before you confirm.",
                "Merge main into limits, then force push limits. Review the steps before you confirm.",
            ]
        );
        let runs = |moves, forces| Plan { steps: vec!["a step".into()], moves, forces, ..Plan::default() };
        assert_eq!(verb(Rebase, Some(&runs(true, true))), "Rebase and force push");
        assert_eq!(verb(Merge, Some(&runs(true, false))), "Merge and push");
        assert_eq!(verb(Merge, Some(&runs(true, true))), "Merge and force push");
        assert_eq!(verb(Rebase, Some(&runs(false, true))), "Force push");
        let cannot = Plan::blocked("its worktree is at work");
        assert_eq!(verb(Merge, Some(&cannot)), "Merge and push");
        assert_eq!([verb(Rebase, None), verb(Rebase, Some(&cannot))], ["Rebase and force push"; 2]);
    }
}
