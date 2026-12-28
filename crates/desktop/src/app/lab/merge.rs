use gpui::{Div, IntoElement, ParentElement, Styled, div, prelude::*, px};
use murdock_core::forge::BuildState;

use crate::{
    app::stackcard::{self, Builds, Data, Member, Read, Review},
    theme::Theme,
    typo::{Role, Typeset},
};

fn passed() -> Builds {
    Builds::Some { says: "builds passed".into(), state: BuildState::Passed }
}
fn running() -> Builds {
    Builds::Some { says: "1 running".into(), state: BuildState::Running }
}
fn failed() -> Builds {
    Builds::Some { says: "1 of 3 failed".into(), state: BuildState::Failed }
}
const OK: Review = Review { approved: true, changes_requested: false };
const ASKED: Review = Review { approved: false, changes_requested: true };
const PENDING: Review = Review { approved: false, changes_requested: false };

fn m(pr: u64, title: &str, builds: Builds, reviews: Vec<Review>) -> Member {
    Member { pr, title: title.into(), merged: false, builds, reviews, blocker: None }
}

fn data(read: Read, rows: Vec<Member>) -> Data {
    Data { trunk: "main".into(), how: "fast-forward".into(), read, rows }
}

fn usage(b: [Builds; 3], r: [Vec<Review>; 3]) -> Vec<Member> {
    let [b0, b1, b2] = b;
    let [r0, r1, r2] = r;
    vec![
        m(2236, "PAY-412 Usage page reads the new quota endpoint", b0, r0),
        m(2237, "Chart component accepts a ceiling line", b1, r1),
        m(2238, "PAY-412 Show the limit and when it resets", b2, r2),
    ]
}

fn scenes() -> Vec<(&'static str, &'static str, Data)> {
    vec![
        (
            "Ready",
            "Every build green, everyone approved: the stops filled, one line says so.",
            data(
                Read::Fresh("just now".into()),
                usage([passed(), passed(), passed()], [vec![OK], vec![OK, OK], vec![OK]]),
            ),
        ),
        (
            "Waiting",
            "A build still running and one with no review yet: amber, nothing blocks.",
            data(
                Read::Fresh("2 min ago".into()),
                usage([passed(), running(), passed()], [vec![OK], vec![OK], vec![PENDING]]),
            ),
        ),
        (
            "Not read",
            "The host gave no answer: what is known of the stack, and nothing said of its builds.",
            data(
                Read::Failed,
                usage([Builds::Loading, Builds::Loading, Builds::Loading], [vec![], vec![], vec![]]),
            ),
        ),
        (
            "Stops in the middle",
            "Changes asked for on the second: it lands one, the one above waits.",
            data(
                Read::Fresh("just now".into()),
                usage([passed(), passed(), passed()], [vec![OK], vec![OK, ASKED], vec![OK]]),
            ),
        ),
        (
            "Stops at the bottom",
            "The bottom one's build failed and the middle one is a draft: nothing lands.",
            data(Read::Fresh("40 s ago".into()), {
                let mut rows = usage([failed(), passed(), Builds::None], [vec![OK], vec![], vec![OK]]);
                rows[1].blocker = Some("still a draft".into());
                rows
            }),
        ),
        (
            "Loading",
            "Opened on a page that has not read them yet: the rows from the list, the rest placeholders.",
            data(
                Read::Loading,
                usage([Builds::Loading, Builds::Loading, Builds::Loading], [vec![], vec![], vec![]]),
            ),
        ),
        (
            "Refreshing",
            "Read 6 min ago: shown as it was while it is read again.",
            data(
                Read::Refreshing("6 min ago".into()),
                usage([passed(), running(), passed()], [vec![OK], vec![OK], vec![]]),
            ),
        ),
        (
            "GitHub",
            "The same card for a GitHub stack, which lands in one stack merge.",
            Data {
                trunk: "main".into(),
                how: "rebase · one merge".into(),
                read: Read::Fresh("just now".into()),
                rows: usage([passed(), passed(), passed()], [vec![OK], vec![OK, PENDING], vec![ASKED]]),
            },
        ),
        (
            "Long, with merged",
            "Two merged fold into one line; six open, four reviewers on one.",
            Data {
                trunk: "main".into(),
                how: "rebase".into(),
                read: Read::Fresh("just now".into()),
                rows: vec![
                    Member { merged: true, ..m(2201, "Settings route and an empty shell", passed(), vec![]) },
                    Member { merged: true, ..m(2202, "Move profile settings over", passed(), vec![]) },
                    m(2204, "Move billing settings over", passed(), vec![OK]),
                    m(2205, "Move API keys over", passed(), vec![OK, OK, PENDING, OK]),
                    m(2206, "Move members and roles over", passed(), vec![OK]),
                    m(2207, "Move integrations over", running(), vec![OK]),
                    m(
                        2208,
                        "Move danger zone over and make the confirm say what it deletes",
                        passed(),
                        vec![],
                    ),
                    m(2209, "Delete the old settings modal", Builds::None, vec![OK]),
                ],
            },
        ),
    ]
}

pub(super) fn scene(t: &Theme) -> impl IntoElement {
    let cells = scenes().into_iter().map(|(caption, note, d)| {
        div()
            .w(px(stackcard::W))
            .flex()
            .flex_col()
            .gap_2()
            .child(div().typeset(t, Role::Label).child(caption))
            .child(div().typeset(t, Role::SmallMuted).child(note))
            .child(stackcard::card(t, &d))
    });
    let grid: Div = div().flex().flex_wrap().gap(px(28.)).children(cells);
    div().id("lab-merge").size_full().overflow_y_scroll().p(px(32.)).child(grid)
}
