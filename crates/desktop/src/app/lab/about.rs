use gpui::{Div, ParentElement, Styled, div};
use std::rc::Rc;

use crate::app::about::{Press, card};
use crate::theme::Theme;

pub(super) fn scene(t: &Theme) -> Div {
    let facts = [
        ("Version", "0.2.0, your own build".to_string()),
        ("Commit", "bb8a6d7, with uncommitted changes".into()),
        ("Built", "2026-12-14 09:12 UTC".into()),
        ("System", "Ubuntu 24.04.1 LTS, x86_64".into()),
    ];
    let press: Press = Rc::new(|_, _, _| {});
    let card = card(t, &facts, true, &press);
    div().size_full().flex().items_center().justify_center().child(card)
}
