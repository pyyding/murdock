use gpui::{Div, IntoElement, ParentElement, Styled, div, px};
use murdock_core::forge::Verdict;
use std::rc::Rc;

use crate::app::review::{Item, Press, Told, View, card};
use crate::theme::Theme;

fn held(id: u64, at: &str, body: &str) -> Item {
    Item { id, body: body.into(), at: at.to_string().into(), reply: None, lost: false }
}

fn view(t: &Theme, items: Vec<Item>, words: &'static str) -> View {
    let field =
        div().w_full().min_h(px(64.)).p_2().rounded_md().border_1().border_color(t.border).child(words);
    View {
        items,
        edit: None,
        summary: field.into_any_element(),
        has_summary: !words.is_empty(),
        verdict: Some(Verdict::Approve),
        again: false,
        offered: vec![None, Some(Verdict::Approve), Some(Verdict::RequestChanges)],
        drafts: 0,
        sending: false,
        told: None,
        owed: false,
        denied: None,
        focus: None,
    }
}

pub(super) fn scene(t: &Theme) -> Div {
    let press: Press = Rc::new(|_, _, _| {});
    let two = vec![
        held(1, "src/retry.rs:41", "The backoff starts again at zero here, so a slow host is asked twice."),
        Item { reply: Some("Ada".into()), ..held(2, "src/queue.rs:12-18", "Agreed, one queue is enough.") },
    ];
    let mut ready = view(t, two.clone(), "Close. Two things before it goes in.");
    ready.drafts = 1;
    let mut stopped = view(t, two, "");
    stopped.items[0].lost = true;
    stopped.told = Some(Told {
        says: "1 of 3 comments sent. Verdict not sent.".into(),
        detail: Some("the host answered 500: try again later".into()),
        open: true,
        ..Default::default()
    });
    let mut again = view(t, Vec::new(), "Close. Two things before it goes in.");
    (again.verdict, again.again) = (None, true);
    again.told = Some(Told {
        says: "Carla Mendes pushed 1 new commit. Nothing was sent. Choose your verdict again.".into(),
        ..Default::default()
    });
    div()
        .flex()
        .items_start()
        .gap_8()
        .p_8()
        // grid: the cards at their own widths on one wide page.
        .min_w(px(1400.))
        .child(div().flex_none().child(card(t, ready, &press)))
        .child(div().flex_none().child(card(t, stopped, &press)))
        .child(div().flex_none().child(card(t, again, &press)))
}
