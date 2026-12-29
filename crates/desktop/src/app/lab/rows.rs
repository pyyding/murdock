//! The list's rows in every state they have, each with its card.

use gpui::{Div, ParentElement, Styled, Window, div, prelude::*, px};
use murdock_core::forge::{PrState, PullRequest, Reviewer};
use murdock_core::stack::{BranchInfo, BranchState, Merging};

use crate::app::{
    groups::{Placed, grouped},
    list::{Fill, Row},
    related::{Card, FLOAT_W, Line, Open, Pick, card},
    row::{Look, Place, head, row},
};
use crate::theme::Theme;

const W: f32 = 800.;
const ME: &str = "Astrid";

/// A pull request: its number (0 for a branch that has none), its title, whose, and who was asked: `+` before
/// a name approved it, `!` asks for changes.
fn pr(id: u64, title: &str, by: &str, asked: &[&str], comments: u64) -> BranchInfo {
    let branch = title.to_lowercase().replace([' ', ',', '\''], "-");
    let updated = "2026-11-18T09:00:00Z";
    let mine = by == ME;
    let who = |said: &&str| Reviewer {
        id: None,
        name: said.trim_start_matches(['+', '!']).into(),
        approved: said.starts_with('+'),
        changes_requested: said.starts_with('!'),
        asked_again: false,
        is_me: said.ends_with(ME),
        avatar: None,
    };
    let reviewers: Vec<Reviewer> = asked.iter().map(who).collect();
    let approved = reviewers.iter().filter(|r| r.approved).count() as u64;
    let state = match mine {
        true => BranchState::Open { approved: approved > 0, draft: false },
        false => BranchState::Theirs {
            author: by.into(),
            review_requested: reviewers.iter().any(|r| r.is_me),
            draft: false,
        },
    };
    BranchInfo {
        branch: branch.clone(),
        parent: Some("main".into()),
        title: title.into(),
        subject: title.into(),
        updated: updated.into(),
        pr: (id > 0).then(|| PullRequest {
            id,
            title: title.into(),
            author: by.into(),
            author_is_me: mine,
            source_branch: branch,
            comment_count: comments,
            approvals: approved,
            reviewer_is_me: reviewers.iter().any(|r| r.is_me),
            reviewers,
            created_on: updated.into(),
            updated_on: updated.into(),
            ..murdock_core::forge::fake::plain()
        }),
        state,
        destinations: vec!["main".into()],
        offer: false,
        worktree: None,
        behind: false,
        current: false,
        stacked: false,
        base: false,
        facts: Default::default(),
        origin_only: Vec::new(),
    }
}

fn with(mut info: BranchInfo, state: BranchState) -> BranchInfo {
    if let Some(pr) = info.pr.as_mut() {
        pr.draft = matches!(
            state,
            BranchState::Open { draft: true, .. } | BranchState::Outdated { draft: true, .. }
        );
        pr.state = match state {
            BranchState::Merged => PrState::Merged,
            BranchState::Declined => PrState::Declined,
            _ => PrState::Open,
        };
    }
    info.facts.local = true;
    info.facts.placed = matches!(state, BranchState::Local { .. } | BranchState::NotKnown);
    BranchInfo { state, ..info }
}

fn stack(mut of: Vec<BranchInfo>) -> Vec<BranchInfo> {
    for at in 1..of.len() {
        of[at].parent = Some(of[at - 1].branch.clone());
        of[at].stacked = true;
    }
    of
}

pub(in crate::app) const REPOS: [&str; 4] =
    ["billing-api", "web-console", "ledger", "customer-data-retention-service"];

/// Each row with its repository.
pub(in crate::app) fn samples() -> Vec<(usize, Vec<BranchInfo>)> {
    let one = |repo: usize, info: BranchInfo| (repo, vec![info]);
    let draft = BranchState::Open { approved: false, draft: true };
    let onto = || "main".to_string();
    vec![
        (
            3,
            stack(vec![
                pr(
                    1204,
                    "RET-1180 A workspace that leaves has its data deleted after the agreed number of days, in every region",
                    ME,
                    &["+Carla Mendes", "+Aino Laine"],
                    20,
                ),
                pr(
                    1205,
                    "RET-1180 Every region runs it",
                    ME,
                    &["!Jonas Berg", "!Aino Laine", "Carla Mendes"],
                    4,
                ),
                pr(1206, "RET-1180 The letter", ME, &["Tomas Ilves"], 0),
                with(pr(1209, "RET-1180 The switch in settings", ME, &[], 0), draft.clone()),
            ]),
        ),
        one(
            0,
            pr(
                3,
                "Chart tooltips show dates in the workspace's timezone",
                "Carla Mendes",
                &["Astrid", "+Aino Laine"],
                1,
            ),
        ),
        one(
            0,
            pr(
                21,
                "PAY-433 Ask for a tax number where the country needs one",
                ME,
                &["!Aino Laine", "+Carla Mendes"],
                3,
            ),
        ),
        one(2, pr(18, "Lock a month once it is closed", ME, &["+Jonas Berg"], 1)),
        one(
            1,
            with(
                pr(17, "Icons are components, one file each", ME, &["Jonas Berg"], 0),
                BranchState::Unmergeable { onto: onto() },
            ),
        ),
        one(
            1,
            with(
                pr(16, "Saved views can be shared with the team", ME, &["Carla Mendes"], 0),
                BranchState::Unpushed { ahead: 2 },
            ),
        ),
        (
            0,
            stack(vec![
                pr(31, "PAY-460 Plans live in one table", "Carla Mendes", &["+Jonas Berg"], 0),
                pr(32, "PAY-460 Read plans from it", "Carla Mendes", &["+Jonas Berg"], 0),
                pr(33, "PAY-460 Move the old plans over", "Carla Mendes", &["Aino Laine"], 0),
                pr(34, "PAY-460 Drop the old columns", "Carla Mendes", &["Aino Laine"], 0),
            ]),
        ),
        one(
            0,
            pr(
                29,
                "Money is whole cents everywhere, never a float",
                "Jonas Berg",
                &["Aino Laine", "Carla Mendes", "Tomas Ilves"],
                0,
            ),
        ),
        one(
            1,
            pr(
                28,
                "PAY-460 The plans page reads the new table, shows each change on a line of its own, and says when it is out of date",
                "Aino Laine",
                &["+Carla Mendes"],
                0,
            ),
        ),
        one(0, pr(27, "Typo", "Tomas Ilves", &[], 0)),
        one(1, with(pr(0, "try-a-command-palette", ME, &[], 0), BranchState::Branch { commits: 1 })),
        one(
            2,
            with(
                pr(0, "Round half to even when a cent is split", ME, &[], 0),
                BranchState::Local { commits: 4 },
            ),
        ),
        one(0, with(pr(4, "PAY-398 Empty state when a workspace has no invoices yet", ME, &[], 0), draft)),
        one(
            0,
            with(
                pr(5, "PAY-402 Say when an invoice was last sent", ME, &[], 0),
                BranchState::Outdated { onto: onto(), ahead: 0, draft: true, new: Some(3) },
            ),
        ),
        one(
            0,
            with(
                pr(
                    24,
                    "Remove the old CSV export nobody has called since March",
                    "Carla Mendes",
                    &["+Jonas Berg"],
                    0,
                ),
                BranchState::Merged,
            ),
        ),
        one(
            0,
            with(pr(22, "Try a second cache in front of the plans table", ME, &[], 6), BranchState::Declined),
        ),
    ]
}

/// A stack this high: so many approved, then so many with changes asked for, and the rest waiting.
pub(in crate::app) fn reviewed(approved: usize, of: usize, changes: usize) -> Vec<BranchInfo> {
    let asked = |at: usize| match at {
        at if at < approved => "+Jonas Berg",
        at if at < approved + changes => "!Jonas Berg",
        _ => "Jonas Berg",
    };
    stack((0..of).map(|at| pr(40 + at as u64, "Read plans from one table", ME, &[asked(at)], 1)).collect())
}

/// A stack in each state its row has a word of its own for.
pub(in crate::app) fn stacks() -> Vec<(usize, Vec<BranchInfo>)> {
    let held = |state: fn() -> BranchState| {
        let [first, second] =
            [51, 52].map(|id| pr(id, "Entries keep their currency", ME, &["Jonas Berg"], 0));
        stack(vec![first, with(second, state())])
    };
    let drafts = [61, 62].map(|id| {
        with(pr(id, "The new totals", ME, &[], 0), BranchState::Open { approved: false, draft: true })
    });
    let late = [63, 64].map(|id| {
        let state = BranchState::Outdated { onto: "main".into(), ahead: 1, draft: true, new: None };
        with(pr(id, "The old totals", ME, &[], 0), state)
    });
    let unread = ["pay-470-totals", "pay-470-letters"]
        .map(|branch| with(pr(0, branch, ME, &[], 0), BranchState::NotKnown));
    vec![
        (0, reviewed(3, 3, 0)),
        (0, reviewed(1, 3, 0)),
        (0, reviewed(1, 4, 1)),
        (0, reviewed(9, 12, 2)),
        (2, held(|| BranchState::NeedsUpdate)),
        (2, held(|| BranchState::Diverged)),
        (2, held(|| BranchState::RemoteChanged)),
        (2, held(|| BranchState::Unpushed { ahead: 1 })),
        (2, held(|| BranchState::Unmergeable { onto: "main".into() })),
        (1, stack(drafts.into())),
        (1, stack(late.into())),
        (0, stack(unread.into())),
    ]
}

fn rows() -> Vec<Row> {
    let rows: Vec<Row> = samples()
        .into_iter()
        .chain(stacks())
        .map(|(repo, mut members)| match members.len() {
            1 => Row::Branch { repo, info: Box::new(members.remove(0)) },
            _ => Row::Stack { repo, members },
        })
        .collect();
    grouped(&rows, &mut Placed::new(), &Default::default(), true, None)
}

fn card_of(rows: &[Row], ix: usize) -> Card {
    let row = &rows[ix];
    let task = |i: &BranchInfo| i.title.split(' ').next().filter(|w| w.contains('-')).map(str::to_string);
    let named = row.branches().iter().find_map(task);
    let lines = rows.iter().filter(|r| r.repo() != row.repo()).filter_map(|r| {
        let info = r.branches().iter().find(|i| named.is_some() && task(i) == named)?.clone();
        Some(Line { repo: REPOS[r.repo()?].into(), picture: None, at: r.repo()?, info })
    });
    Card {
        repo: row.repo().map(|r| REPOS[r].to_string()).unwrap_or_default(),
        picture: None,
        own: row.branches().to_vec(),
        lines: lines.collect(),
    }
}

/// The list alone, `w` wide.
pub(super) fn list(t: &Theme, w: f32) -> Div {
    let rows = rows();
    let drawn = rows.iter().enumerate().map(|(ix, of)| match of {
        Row::Head(of) => head(t, ix, of),
        of => {
            let place = Place { name: REPOS[of.repo().unwrap_or(0)], picture: None, alone: false };
            let mut look = Look::of(of.branches(), place, w);
            // The first as the list starts on it, then one under the pointer, one under the keys, one at work.
            look.fill = match ix {
                1 => Fill::Marked,
                3 => Fill::Cursor,
                5 => Fill::Keys,
                _ => Fill::None,
            };
            look.busy = ix == 6;
            let plans = of.branches()[0].pr.as_ref().is_some_and(|p| p.id == 31);
            look.merging = plans.then_some(Merging::Each { merged: 1, of: 4 });
            row(t, ix, look)
        }
    });
    div().w(px(w)).flex_none().flex().flex_col().children(drawn)
}

pub(super) fn scene(t: &Theme) -> Div {
    let rows = rows();
    let cards = rows.iter().enumerate().filter(|(_, r)| !r.branches().is_empty()).map(|(ix, _)| {
        let open: Open = std::rc::Rc::new(|_: &Pick, _: &mut Window, _: &mut gpui::App| {});
        div().flex_none().w(px(FLOAT_W)).child(crate::ui::raised(t).child(card(
            t,
            ix,
            card_of(&rows, ix),
            open,
        )))
    });
    let cards = div().flex().flex_wrap().gap(px(16.)).children(cards);
    let cards = div().id("lab-cards").flex_1().h_full().overflow_y_scroll().child(cards);
    div().size_full().flex().gap(px(24.)).p(px(20.)).child(list(t, W)).child(cards)
}
