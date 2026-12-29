use gpui::{App, Div, ParentElement, Styled, Window, div, px};

use murdock_core::update::News;

use crate::{
    app::update::{Says, Waits},
    theme::Theme,
    ui::{Tip, meta, raised, tip_ground, tip_words},
};

const CASES: &[(&str, Option<&str>, &[&str])] = &[
    ("Refresh", Some("secondary-r"), &[]),
    ("Merge", None, &[]),
    (
        "Merge this change and the two under it into main, once their builds have passed",
        Some("secondary-shift-enter"),
        &[],
    ),
    (
        "Open /home/someone/code/murdock/.git/murdock/attachments/0193f2a1-7c4e-7b3e-9a1d-5f2e8c6b4a10/walkthrough.mp4",
        None,
        &[],
    ),
    (
        "Builds",
        None,
        &[
            "pipeline #4127 · lint, test, build-docker-image-for-staging-and-production-environments",
            "2 failed",
        ],
    ),
    (
        "The host refused it: 403 Forbidden — the token for this connection may not write pull request comments",
        None,
        &[],
    ),
    (
        "Comment",
        Some("secondary-enter"),
        &["Posts to Bitbucket and notifies the author and every reviewer on this pull request"],
    ),
];

pub(super) fn scene(t: &Theme, window: &mut Window, cx: &App) -> Div {
    let mut col = div().flex().flex_col().gap(px(24.)).p(px(32.));
    for (text, keys, rows) in CASES {
        let tip = Tip::of(*text).keys(*keys).rows(rows.iter().copied());
        let view = tip_ground(t).child(tip_words(window, &tip));
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(meta(t, text.chars().take(40).collect::<String>()))
                .child(div().flex().child(view)),
        );
    }
    let version = |v: &str, notes: &[&str]| News {
        version: v.parse().expect("a version"),
        notes: notes.iter().map(|n| n.to_string()).collect(),
    };
    let news = [
        version(
            "0.3.0",
            &[
                "Comments are sent while you go on reading, and one the host did not take is kept with the reason beside it",
                "The list opens twice as fast",
            ],
        ),
        version("0.2.0", &["Stacks merge in one press", "A branch whose parent moved restacks by itself"]),
    ];
    for (head, about, news) in [
        ("Murdock 0.3.0 is ready", "Press to restart into it. It also goes in when you quit.", &news[..]),
        ("Murdock 0.3.0", "Getting 0.3.0 · 43 %", &news[..1]),
    ] {
        let says = Says { head: head.into(), about: vec![about.into()], waits: Waits::News(news.to_vec()) };
        let card = says.draw(t, &cx.focus_handle(), |_, _, _| {});
        col = col.child(div().flex().child(raised(t).child(card)));
    }
    col
}
