//! Law: every row of the list is in exactly one group, and the group says whose move it is: yours if anything in it
//! waits for you, else others' if anything in it is up for review, else not ready, else not known where the host did
//! not say whether it has a pull request, and done once nothing is left to land. Its word is true of the branch it names, and is never an approved one's while another of the same group is
//! not approved. A stack says how many of its branches still to land are approved and in how many changes are asked
//! for or a build failed, each branch once, or the one word of what else is in the way, or how far its merge is. The faces at its end are everybody asked in it, once each, as they stand now.
//!
//! Source: decided 2026-12-19 (the agenda) and 2026-12-22 (what a stack says), and `docs/ui-flow.md` "Whose move a pull
//! request is".
//! Domain: rows of up to five branches, each on trunk or on any one before it, with or without a pull request in any
//! state, a draft or not, mine or a teammate's, with any answers of me and of two others, asked again or not, and in
//! one of the ways a branch can be held up; and one pushed while its host does not answer.
//! Reference: `turn` asks plain questions of how each branch was made, never of a `BranchInfo`; `holds` is what each
//! word claims.
//! Production path: the groups, words and faces of the window's list (`stack::stands`, `stack::asked_in`).
//! Prove it rejects: `the_reference_refuses_a_wrong_group`.

mod oracle;

use murdock_core::forge::{PrState, PullRequest};
use murdock_core::stack::{
    Answer, BranchInfo, Facts, Merging, Short, Turn, Word, asked_in, of_pull_request, stands, state_of,
    word_in,
};
use proptest::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Not,
    Outdated,
    HostOnly,
    Restack,
    Conflicts,
    Rebasing,
    Diverged,
    ParentGone,
    Unpushed,
    /// Commits here that fast-forward the open pull request, whoever opened it.
    Ahead,
    Moved,
    Behind,
    Landed,
    /// Pushed, and the host did not answer whether it has a pull request.
    NotKnown,
}

/// What somebody asked to review said, and whether the host asks them once more after it.
type Said = (Option<bool>, bool);

#[derive(Debug, Clone)]
struct Made {
    pr: Option<PrState>,
    mine: bool,
    draft: bool,
    /// Me, Bea and Cy: `None` is not asked.
    people: [Option<Said>; 3],
    held: Held,
    /// The row it stands on, counted back from it.
    onto: usize,
    /// A build of its pull request failed.
    fails: bool,
}

impl Made {
    /// Nothing of it is left to land. A rebase that stopped is, whatever the host says of it.
    fn gone(&self) -> bool {
        let closed = !matches!(self.pr, None | Some(PrState::Open));
        self.held != Held::Rebasing && (self.held == Held::Landed || closed)
    }
    fn up(&self) -> bool {
        !self.gone() && self.pr == Some(PrState::Open) && !self.draft
    }
    fn not_known(&self) -> bool {
        self.held == Held::NotKnown && self.pr.is_none()
    }
    fn said(&self, what: bool) -> bool {
        self.people.iter().flatten().any(|(said, _)| *said == Some(what))
    }
    fn objects_still(&self) -> bool {
        self.people.iter().flatten().any(|(said, again)| *said == Some(false) && !again)
    }
    fn asks_me(&self) -> bool {
        !self.mine && self.people[0].is_some_and(|(said, again)| said.is_none() || again)
    }
    fn approved(&self) -> bool {
        self.up() && self.said(true) && !self.said(false)
    }
}

fn under(row: &[Made], at: usize) -> Vec<usize> {
    let (mut out, mut at) = (Vec::new(), at);
    while at > 0 && row[at].onto > 0 {
        at -= row[at].onto.min(at);
        out.push(at);
    }
    out
}

fn can_merge(row: &[Made], at: usize) -> bool {
    let m = &row[at];
    let free = matches!(m.held, Held::Not | Held::Outdated | Held::HostOnly | Held::NotKnown);
    m.mine && m.approved() && free && under(row, at).iter().all(|&u| row[u].gone())
}

fn turn(row: &[Made], at: usize) -> Turn {
    let m = &row[at];
    if m.held == Held::Rebasing {
        return Turn::Yours;
    }
    if m.gone() {
        return Turn::Done;
    }
    if m.not_known() {
        return Turn::NotKnown;
    }
    // With no pull request too: it goes nowhere until a person puts it somewhere.
    if m.pr.is_none() && m.held == Held::ParentGone {
        return Turn::Yours;
    }
    if !m.up() {
        return Turn::NotReady;
    }
    let questions = [
        m.held == Held::Ahead,
        m.mine && matches!(m.held, Held::Unpushed | Held::Conflicts),
        m.asks_me(),
        m.mine && m.objects_still(),
        m.mine
            && !m.said(false)
            && matches!(
                m.held,
                Held::Restack | Held::Moved | Held::Behind | Held::Diverged | Held::ParentGone
            ),
        can_merge(row, at),
    ];
    if questions.contains(&true) { Turn::Yours } else { Turn::Others }
}

/// Whether what the word claims is so.
fn holds(word: Word, row: &[Made], at: usize) -> bool {
    let m = &row[at];
    let mine = m.mine;
    match word {
        Word::Review => m.up() && m.asks_me(),
        Word::Resolve => mine && m.held == Held::Conflicts,
        Word::Rebasing => m.held == Held::Rebasing,
        Word::Push => matches!(m.held, Held::Unpushed | Held::Ahead),
        Word::Fix => mine && m.objects_still(),
        Word::Pull => mine && matches!(m.held, Held::Moved | Held::Behind),
        Word::Restack => mine && m.held == Held::Restack,
        Word::Retrack => mine && m.held == Held::Diverged,
        Word::ParentGone => (mine || m.pr.is_none()) && m.held == Held::ParentGone,
        Word::Merge => can_merge(row, at),
        Word::Changes => !mine && m.objects_still(),
        Word::Waiting => m.people.iter().flatten().count() > 0 && !m.approved(),
        Word::Open => m.up() && m.people.iter().all(Option::is_none),
        Word::Approved => m.approved(),
        Word::Draft => m.draft && m.pr == Some(PrState::Open),
        Word::Local | Word::Branch => m.pr.is_none() && !m.not_known() && m.held != Held::ParentGone,
        Word::NotKnown => m.not_known(),
        Word::Merged => m.held == Held::Landed || m.pr == Some(PrState::Merged),
        Word::Declined => m.pr == Some(PrState::Declined),
    }
}

/// Something other than a review is in the way, or nothing is left to do.
fn in_the_way(word: Word) -> bool {
    use Word::*;
    let mine = matches!(word, Resolve | Rebasing | Push | Pull | Restack | Retrack | ParentGone);
    mine || matches!(word, Draft | Local | Branch | NotKnown | Merged | Declined)
}

/// What the row says, where its word is this.
fn says_short(row: &[Made], word: Word) -> Short {
    if row.len() == 1 || in_the_way(word) {
        return Short::Word(word);
    }
    let left = || row.iter().filter(|m| !m.gone());
    Short::Reviews {
        approved: left().filter(|m| m.approved()).count(),
        of: left().count(),
        changes: left().filter(|m| m.pr.is_some() && m.objects_still()).count(),
        failed: left().filter(|m| m.pr.is_some() && m.fails).count(),
        wrong: left().filter(|m| m.pr.is_some() && (m.objects_still() || m.fails)).count(),
    }
}

const NAMES: [&str; 3] = ["Ada", "Bea", "Cy"];

fn faces(row: &[Made]) -> Vec<(usize, Answer)> {
    let left = row.iter().any(|m| !m.gone());
    let counts: Vec<&Made> = row.iter().filter(|m| !left || !m.gone()).collect();
    let mut out = Vec::new();
    for who in 0..3 {
        let said: Vec<Said> =
            counts.iter().filter(|m| m.pr.is_some()).filter_map(|m| m.people[who]).collect();
        let answer = match () {
            _ if said.is_empty() => continue,
            _ if said.contains(&(Some(false), false)) => Answer::Changes,
            _ if said.iter().all(|s| *s == (Some(true), false)) => Answer::Approved,
            _ => Answer::Asked,
        };
        out.push((who, answer));
    }
    out
}

fn info(row: &[Made], at: usize) -> BranchInfo {
    let m = &row[at];
    let people: Vec<_> = (0..3)
        .filter_map(|who| {
            let (said, again) = m.people[who]?;
            Some(serde_json::json!({ "name": NAMES[who], "approved": said == Some(true),
                "changes_requested": said == Some(false), "asked_again": said.is_some() && again,
                "is_me": who == 0 }))
        })
        .collect();
    let onto = under(row, at).first().map_or("main".to_string(), |u| format!("b{u}"));
    let approvals = m.people.iter().flatten().filter(|(said, _)| *said == Some(true)).count();
    let pr: PullRequest = serde_json::from_value(serde_json::json!({
        "id": at, "title": "A", "description": "", "state": m.pr.unwrap_or(PrState::Open),
        "author": if m.mine { "Ada" } else { "Dot" }, "author_is_me": m.mine,
        "source_branch": format!("b{at}"), "source_commit": null, "from_fork": false, "partial": false, "destination_branch": onto, "draft": m.draft,
        "comment_count": 0, "approvals": approvals, "reviewer_is_me": m.people[0].is_some(),
        "reviewers": people, "created_on": "", "updated_on": "", "url": null,
    }))
    .unwrap();
    let facts = Facts {
        placed: at.is_multiple_of(2),
        host_only: m.held == Held::HostOnly,
        outdated: m.held == Held::Outdated,
        needs_update: m.held == Held::Restack,
        conflicts: m.held == Held::Conflicts,
        in_conflict: m.held == Held::Rebasing,
        diverged: m.held == Held::Diverged,
        parent_gone: (m.held == Held::ParentGone).then(|| murdock_core::stack::ParentGone {
            parent: "x".into(),
            base: String::new(),
            onto: "main".into(),
            landed: false,
        }),
        unpushed: matches!(m.held, Held::Unpushed | Held::Ahead),
        fast_forward_pr: m.held == Held::Ahead,
        ahead: usize::from(matches!(m.held, Held::Unpushed | Held::Ahead)),
        remote_changed: m.held == Held::Moved,
        behind_origin: usize::from(m.held == Held::Behind),
        merged_by_git: m.held == Held::Landed,
        pr_not_known: m.held == Held::NotKnown,
        ..Facts::default()
    };
    let full = of_pull_request(&pr, "main");
    let pr = m.pr.map(|_| pr);
    BranchInfo { state: state_of(&facts, pr.as_ref()), facts, pr, ..full }
}

fn made() -> impl Strategy<Value = Made> {
    use Held::*;
    let state = prop::sample::select(vec![
        Some(PrState::Open),
        Some(PrState::Open),
        Some(PrState::Open),
        Some(PrState::Open),
        None,
        Some(PrState::Merged),
        Some(PrState::Declined),
    ]);
    let held = prop::sample::select(vec![
        Not, Not, Not, Not, Not, Not, Outdated, HostOnly, HostOnly, Restack, Conflicts, Rebasing, Diverged,
        ParentGone, Unpushed, Ahead, Moved, Behind, Landed, NotKnown, NotKnown,
    ]);
    let said = || {
        let said = prop::sample::select(vec![None, Some(true), Some(true), Some(false)]);
        prop::option::of((said, prop::bool::weighted(0.25)))
    };
    let flags = (state, any::<bool>(), prop::bool::weighted(0.15), prop::bool::weighted(0.25));
    (flags, (said(), said(), said()), held, 0usize..4).prop_map(
        |((pr, mine, draft, fails), (me, bea, cy), held, onto)| {
            // Nobody is asked to review their own.
            let me = me.filter(|_| !mine);
            Made { pr, mine, draft, people: [me, bea, cy], held, onto, fails }
        },
    )
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn each_row_is_in_the_one_group_that_says_whose_move_it_is(row in prop::collection::vec(made(), 1..6)) {
        let infos: Vec<BranchInfo> = (0..row.len()).map(|at| info(&row, at)).collect();
        let turns: Vec<Turn> = (0..row.len()).map(|at| turn(&row, at)).collect();
        for at in 0..row.len() {
            let word = word_in(&infos, at);
            prop_assert_eq!(word.turn(), turns[at], "{:?} of {:?}", word, infos[at].state);
            prop_assert!(holds(word, &row, at), "{:?} is not so: {:?}", word, row[at]);
        }
        let says = stands(&infos).expect("a row has a branch");
        prop_assert_eq!(Some(says.turn()), turns.iter().copied().min());
        let about = infos.iter().position(|i| i.branch == says.about.branch).unwrap();
        prop_assert_eq!(word_in(&infos, about), says.word);
        let waits = |at: usize| turns[at] == turns[about] && !row[at].approved();
        prop_assert!(!row[about].approved() || !(0..row.len()).any(waits), "{} speaks", about);
        let left: Vec<&Made> = row.iter().filter(|m| !m.gone()).collect();
        prop_assert_eq!(says.all_approved, !left.is_empty() && left.iter().all(|m| m.approved()));
    }

    #[test]
    fn a_stack_counts_its_reviews_unless_something_else_is_in_the_way(
        row in prop::collection::vec(made(), 1..6),
        merged in 0usize..5,
    ) {
        let infos: Vec<BranchInfo> = (0..row.len()).map(|at| info(&row, at)).collect();
        let says = stands(&infos).expect("a row has a branch");
        let failed: Vec<u64> = (0..row.len()).filter(|&at| row[at].fails).map(|at| at as u64).collect();
        let said = says.short(&infos, &failed, None);
        prop_assert_eq!(said, says_short(&row, says.word));
        if let Short::Reviews { approved, of, changes, failed, wrong } = said {
            prop_assert!(changes.max(failed) <= wrong && wrong <= of.min(changes + failed));
            prop_assert_eq!(approved == of, says.all_approved);
            prop_assert!(of > 0 && approved + changes <= of, "one branch is counted once");
        }
        for merging in [Merging::Each { merged, of: 5 }, Merging::AllAtOnce { of: 5 }] {
            prop_assert_eq!(says.short(&infos, &failed, Some(merging)), Short::Merging(merging));
        }
        // In full it names the one that waits for the person.
        let about = says.about.pr.as_ref().map_or(says.about.branch.clone(), |p| format!("#{}", p.id));
        let named = said.in_full(&says).contains(&format!("{} ", about));
        prop_assert!(says.turn() != Turn::Yours || named, "{} is not named", about);
    }

    #[test]
    fn the_faces_are_everybody_asked_in_it_once(row in prop::collection::vec(made(), 1..6)) {
        let infos: Vec<BranchInfo> = (0..row.len()).map(|at| info(&row, at)).collect();
        let mut shown: Vec<(usize, Answer)> = asked_in(&infos)
            .iter()
            .map(|a| (NAMES.iter().position(|n| *n == a.name).unwrap(), a.answer))
            .collect();
        shown.sort();
        prop_assert_eq!(shown, faces(&row));
    }
}

/// My open pull request, which Bea approved.
fn approved() -> Made {
    Made {
        pr: Some(PrState::Open),
        mine: true,
        draft: false,
        people: [None, Some((Some(true), false)), None],
        held: Held::Not,
        onto: 0,
        fails: false,
    }
}

#[test]
fn the_reference_refuses_a_wrong_group() {
    let approve = Some((Some(true), false));
    let open = approved();
    let asked = Made { mine: false, people: [Some((None, false)), None, None], ..open.clone() };
    let turns = |row: &[Made]| (0..row.len()).map(|at| turn(row, at)).collect::<Vec<_>>();
    assert_eq!(turns(std::slice::from_ref(&asked)), [Turn::Yours]);
    assert_eq!(turns(&[Made { draft: true, ..asked.clone() }]), [Turn::NotReady]);
    assert_eq!(turns(&[Made { people: [approve, None, None], ..asked }]), [Turn::Others]);
    let above = Made { onto: 1, ..open.clone() };
    assert_eq!(
        turns(&[open.clone(), above.clone()]),
        [Turn::Yours, Turn::Others],
        "what is under it lands first"
    );
    let objects = Made { people: [None, Some((Some(false), false)), None], ..above };
    let row = [open, objects];
    assert!(holds(Word::Merge, &row, 0) && holds(Word::Fix, &row, 1) && !holds(Word::Merge, &row, 1));
}

/// The pictures that were chosen, and what each says in full. Numbered from 0 here.
#[test]
fn what_a_stack_says_in_each_state() {
    let approved = approved();
    let above = Made { onto: 1, ..approved.clone() };
    let asked = Made { people: [None, Some((None, false)), None], ..above.clone() };
    let objects = Made { people: [None, Some((Some(false), false)), None], ..above.clone() };
    let again = Made { people: [None, Some((Some(false), true)), None], ..above.clone() };
    let landed = Made { pr: Some(PrState::Merged), ..approved.clone() };
    let theirs = |m: &Made| Made { mine: false, ..m.clone() };
    let says = |row: &[Made], merging| {
        let infos: Vec<BranchInfo> = (0..row.len()).map(|at| info(row, at)).collect();
        let says = stands(&infos).unwrap();
        let failed: Vec<u64> = (0..row.len()).filter(|&at| row[at].fails).map(|at| at as u64).collect();
        let short = says.short(&infos, &failed, merging);
        (short, short.in_full(&says))
    };
    let counts = |approved, of, changes| Short::Reviews { approved, of, changes, failed: 0, wrong: changes };
    let fails = |m: &Made| Made { fails: true, ..m.clone() };
    let [first, second] = [&approved, &above].map(Clone::clone);
    let cases = [
        (vec![first.clone(), second.clone()], counts(2, 2, 0), "2 of 2 approved, #0 is ready to merge"),
        (vec![first.clone(), asked.clone()], counts(1, 2, 0), "1 of 2 approved, #0 is ready to merge"),
        (
            vec![first.clone(), objects.clone(), asked.clone()],
            counts(1, 3, 1),
            "1 of 3 approved, 1 with changes requested, #1 is yours to fix",
        ),
        (
            vec![first.clone(), fails(&second)],
            Short::Reviews { approved: 2, of: 2, changes: 0, failed: 1, wrong: 1 },
            "2 of 2 approved, 1 with a failed build, #0 is ready to merge",
        ),
        (
            vec![first.clone(), fails(&objects)],
            Short::Reviews { approved: 1, of: 2, changes: 1, failed: 1, wrong: 1 },
            "1 of 2 approved, 1 with changes requested, 1 with a failed build, #1 is yours to fix",
        ),
        (vec![asked.clone(), again], counts(0, 2, 0), "0 of 2 approved"),
        (vec![theirs(&first), theirs(&second)], counts(2, 2, 0), "2 of 2 approved"),
        (
            vec![landed, second.clone(), asked.clone()],
            counts(1, 2, 0),
            "1 of 2 approved, #1 is ready to merge",
        ),
        (
            vec![asked.clone(), Made { held: Held::Restack, ..asked.clone() }],
            Short::Word(Word::Restack),
            "#1 needs restack",
        ),
        (
            vec![Made { draft: true, ..first.clone() }, Made { draft: true, ..asked }],
            Short::Word(Word::Draft),
            "#0 is a draft",
        ),
    ];
    for (row, short, full) in cases {
        assert_eq!(says(&row, None), (short, full.to_string()));
    }
    let row = [first, second];
    for (merging, full) in [
        (Merging::Each { merged: 1, of: 3 }, "merging, 1 of 3 merged"),
        (Merging::AllAtOnce { of: 3 }, "merging 3 pull requests"),
    ] {
        assert_eq!(says(&row, Some(merging)), (Short::Merging(merging), full.to_string()));
    }
}
