//! Whose move each row of the list is, and the one word it says. Law: `tests/oracle_stack_turn.rs`.

use crate::forge::{PrState, PullRequest};

use super::state::{BranchInfo, BranchState, approved_of};

/// Whose move a row is. The list's groups in flight, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Turn {
    Yours,
    Others,
    /// Nobody is asked anything yet: a draft, a pull request only here, a branch with none.
    NotReady,
    /// The host did not answer, and it may have a pull request.
    NotKnown,
    Done,
}

impl Turn {
    pub const ALL: [Turn; 5] = [Turn::Yours, Turn::Others, Turn::NotReady, Turn::NotKnown, Turn::Done];

    pub fn title(self) -> &'static str {
        match self {
            Turn::Yours => "Your turn",
            Turn::Others => "Waiting for others",
            Turn::NotReady => "Not ready yet",
            Turn::NotKnown => "Not known",
            Turn::Done => "Done",
        }
    }
}

/// What a row says of where it stands: the thing to do where the move is yours, else the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Word {
    Review,
    Resolve,
    Rebasing,
    Push,
    Fix,
    Pull,
    Restack,
    Retrack,
    /// What it sat on is gone, so it goes nowhere until it is put on another branch.
    ParentGone,
    Merge,
    Changes,
    Waiting,
    Open,
    Approved,
    Draft,
    Local,
    Branch,
    NotKnown,
    Merged,
    Declined,
}

impl Word {
    pub const ALL: [Word; 20] = [
        Word::Review,
        Word::Resolve,
        Word::Rebasing,
        Word::Push,
        Word::Fix,
        Word::Pull,
        Word::Restack,
        Word::Retrack,
        Word::ParentGone,
        Word::Merge,
        Word::Changes,
        Word::Waiting,
        Word::Open,
        Word::Approved,
        Word::Draft,
        Word::Local,
        Word::Branch,
        Word::NotKnown,
        Word::Merged,
        Word::Declined,
    ];

    pub fn turn(self) -> Turn {
        match self {
            Word::Review
            | Word::Resolve
            | Word::Rebasing
            | Word::Push
            | Word::Fix
            | Word::Pull
            | Word::Restack
            | Word::Retrack
            | Word::ParentGone
            | Word::Merge => Turn::Yours,
            Word::Changes | Word::Waiting | Word::Open | Word::Approved => Turn::Others,
            Word::Draft | Word::Local | Word::Branch => Turn::NotReady,
            Word::NotKnown => Turn::NotKnown,
            Word::Merged | Word::Declined => Turn::Done,
        }
    }

    pub fn says(self) -> &'static str {
        match self {
            Word::Review => "Review",
            Word::Resolve => "Resolve",
            Word::Rebasing => "Rebasing",
            Word::Push => "Push",
            Word::Fix => "Fix",
            Word::Pull => "Pull",
            Word::Restack => "Restack",
            Word::Retrack => "Re-track",
            Word::ParentGone => "Parent gone",
            Word::Merge => "Merge",
            Word::Changes => "Changes",
            Word::Waiting => "Waiting",
            Word::Open => "Open",
            Word::Approved => "Approved",
            Word::Draft => "Draft",
            Word::Local => "Local",
            Word::Branch => "Branch",
            Word::NotKnown => "Not known",
            Word::Merged => "Merged",
            Word::Declined => "Declined",
        }
    }

    /// What the one it is about waits for, said after its number. None where the word is about reviews and
    /// others have the move: what a stack's counts say is then all there is.
    fn of_one(self) -> Option<&'static str> {
        Some(match self {
            Word::Review => "waits for your review",
            Word::Resolve => "has conflicts to resolve",
            Word::Rebasing => "has a rebase to finish",
            Word::Push => "has commits to push",
            Word::Fix => "is yours to fix",
            Word::Pull => "has commits to pull",
            Word::Restack => "needs restack",
            Word::Retrack => "needs re-tracking",
            Word::ParentGone => "sat on a branch that is gone",
            Word::Merge => "is ready to merge",
            Word::Draft => "is a draft",
            Word::Local | Word::Branch => "has no pull request yet",
            Word::NotKnown => "may have a pull request: the host did not say",
            Word::Merged => "is merged",
            Word::Declined => "is declined",
            Word::Changes | Word::Waiting | Word::Open | Word::Approved => return None,
        })
    }

    /// Its row says how the reviews stand. Else something other than a review is in the way, or it is over.
    pub fn about_reviews(self) -> bool {
        use Word::*;
        matches!(self, Review | Fix | Changes | Waiting | Open | Approved | Merge)
    }
}

/// What a row says, and the branch of it that says so.
#[derive(Debug, Clone, Copy)]
pub struct Stands<'a> {
    pub word: Word,
    pub about: &'a BranchInfo,
    /// Every branch still to land is approved: only then is the word in the colour of success.
    pub all_approved: bool,
}

impl Stands<'_> {
    pub fn turn(&self) -> Turn {
        self.word.turn()
    }

    /// What the row of these says. One pull request says its word, and a stack how its reviews stand unless
    /// something else is in the way. `failed` are the pull requests a build of which failed, and `merging` is a
    /// running merge of its stack.
    pub fn short(&self, members: &[BranchInfo], failed: &[u64], merging: Option<Merging>) -> Short {
        if let Some(merging) = merging {
            return Short::Merging(merging);
        }
        if members.len() < 2 || !self.word.about_reviews() {
            return Short::Word(self.word);
        }
        let (approved, of) = approved_of(members);
        let fails = |i: &BranchInfo| i.pr.as_ref().is_some_and(|p| failed.contains(&p.id));
        let count =
            |is: &dyn Fn(&BranchInfo) -> bool| members.iter().filter(|i| i.in_review() && is(i)).count();
        let (changes, failed) = (count(&objected), count(&fails));
        Short::Reviews { approved, of, changes, failed, wrong: count(&|i| objected(i) || fails(i)) }
    }
}

/// How far the merge of a stack is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Merging {
    /// One after the other, and this many of it are merged.
    Each { merged: usize, of: usize },
    /// The host merges this many in one go, and says nothing until they are.
    AllAtOnce { of: usize },
}

/// What a row shows of where it stands, as short as it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Short {
    Word(Word),
    /// Of a stack's branches still to land, how many are approved, in how many changes are asked for, of how many
    /// a build failed, and in how many either.
    Reviews {
        approved: usize,
        of: usize,
        changes: usize,
        failed: usize,
        wrong: usize,
    },
    /// Its stack is being merged.
    Merging(Merging),
}

impl Short {
    /// The same for a stack, in full and with the one that needs something.
    pub fn in_full(self, says: &Stands<'_>) -> String {
        let name = match &says.about.pr {
            Some(pr) => format!("#{}", pr.id),
            None => says.about.branch.clone(),
        };
        let one = match says.word {
            Word::Local if says.about.facts.no_origin => {
                Some(format!("{name} is only here: the repository has no origin"))
            }
            Word::Draft if let BranchState::Outdated { onto, new, .. } = &says.about.state => {
                Some(format!("{name} is a draft, and {}", super::newer::has_new(onto, *new)))
            }
            word => word.of_one().map(|waits| format!("{name} {waits}")),
        };
        let counts = match self {
            Short::Merging(Merging::Each { merged, of }) => {
                return format!("merging, {merged} of {of} merged");
            }
            Short::Merging(Merging::AllAtOnce { of }) => return format!("merging {of} pull requests"),
            Short::Word(_) => [None, None, None],
            Short::Reviews { approved, of, changes, failed, .. } => {
                let objects = (changes > 0).then(|| format!("{changes} with changes requested"));
                let fails = (failed > 0).then(|| format!("{failed} with a failed build"));
                [Some(format!("{approved} of {of} approved")), objects, fails]
            }
        };
        counts.into_iter().chain([one]).flatten().collect::<Vec<_>>().join(", ")
    }
}

/// Somebody asks for changes, and is not asked again since.
fn objected(info: &BranchInfo) -> bool {
    info.pr.iter().flat_map(|p| &p.reviewers).any(|r| r.changes_requested && !r.unanswered())
}

/// A row of one branch, or of a stack, its first branch first. A stack speaks through the one whose move
/// comes first: yours before others', and of two alike one that is not approved yet.
pub fn stands(members: &[BranchInfo]) -> Option<Stands<'_>> {
    let (n, of) = approved_of(members);
    let word = |i| word_of(i, lands_first(members, i));
    let (word, about) =
        members.iter().map(|i| (word(i), i)).min_by_key(|(word, i)| (word.turn(), i.approved()))?;
    Some(Stands { word, about, all_approved: of > 0 && n == of })
}

/// What one branch of a row says by itself.
pub fn word_in(members: &[BranchInfo], at: usize) -> Word {
    word_of(&members[at], lands_first(members, &members[at]))
}

/// Nothing under it in its stack is still to land.
fn lands_first(members: &[BranchInfo], info: &BranchInfo) -> bool {
    let mut under = info.parent.as_deref();
    // As many steps as there are branches: a loop of parents ends too.
    for _ in members {
        let Some(below) = members.iter().find(|m| Some(m.branch.as_str()) == under) else { return true };
        if below.in_review() {
            return false;
        }
        under = below.parent.as_deref();
    }
    true
}

fn word_of(info: &BranchInfo, first: bool) -> Word {
    match info.state {
        BranchState::Merged => return Word::Merged,
        BranchState::Conflict => return Word::Rebasing,
        BranchState::TrunkAhead { .. } if info.facts.no_origin => return Word::Local,
        BranchState::TrunkAhead { .. } => return Word::Push,
        _ if !info.in_review() => return Word::Declined,
        _ if info.another().is_some() => return Word::Pull,
        _ => {}
    }
    let Some(pr) = info.pr.as_ref().filter(|p| p.state == PrState::Open) else {
        return match info.state {
            BranchState::Branch { .. } => Word::Branch,
            BranchState::NotKnown => Word::NotKnown,
            BranchState::ParentGone { .. } => Word::ParentGone,
            _ => Word::Local,
        };
    };
    if pr.draft {
        return Word::Draft;
    }
    match info.state {
        BranchState::Unpushed { .. } | BranchState::Outdated { ahead: 1.., .. } => return Word::Push,
        BranchState::Unmergeable { .. } => return Word::Resolve,
        _ => {}
    }
    if pr.waits_on_my_review() {
        return Word::Review;
    }
    if info.changes_requested() {
        return match (pr.author_is_me, objected(info)) {
            (false, true) => Word::Changes,
            (true, true) => Word::Fix,
            // Each who asked for changes is asked again: it waits on them.
            (_, false) => Word::Waiting,
        };
    }
    match info.stands_here() {
        BranchState::RemoteChanged | BranchState::Behind { .. } => Word::Pull,
        BranchState::NeedsUpdate => Word::Restack,
        BranchState::Diverged => Word::Retrack,
        BranchState::ParentGone { .. } => Word::ParentGone,
        _ if info.approved() && pr.author_is_me && first => Word::Merge,
        _ if info.approved() => Word::Approved,
        _ if pr.reviewers.is_empty() => Word::Open,
        _ => Word::Waiting,
    }
}

/// How somebody asked to review stands. Asked again after an answer, they have not answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Answer {
    Approved,
    Asked,
    Changes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked<'a> {
    pub name: &'a str,
    pub avatar: Option<&'a str>,
    pub is_me: bool,
    pub answer: Answer,
}

/// Everybody asked to review anything in a row, once each, in the order they were asked. Who asks for changes in
/// one says so, and only who approved all they were asked for has approved. What is merged or closed counts only
/// where nothing is left to land.
pub fn asked_in(members: &[BranchInfo]) -> Vec<Asked<'_>> {
    let left = members.iter().any(BranchInfo::in_review);
    let prs = members.iter().filter(|m| !left || m.in_review()).filter_map(|m| m.pr.as_ref());
    let mut out: Vec<Asked<'_>> = Vec::new();
    for r in prs.flat_map(|p: &PullRequest| &p.reviewers) {
        let answer = match (r.unanswered(), r.changes_requested) {
            (true, _) => Answer::Asked,
            (false, true) => Answer::Changes,
            (false, false) => Answer::Approved,
        };
        match out.iter_mut().find(|a| a.name == r.name) {
            Some(seen) => {
                seen.answer = seen.answer.max(answer);
                seen.avatar = seen.avatar.or(r.avatar.as_deref());
            }
            None => out.push(Asked { name: &r.name, avatar: r.avatar.as_deref(), is_me: r.is_me, answer }),
        }
    }
    out
}
