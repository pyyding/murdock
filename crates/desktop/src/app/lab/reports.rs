use gpui::{App, Div, ParentElement, Styled, div, px};
use std::rc::Rc;

use crate::app::reports::{Form, Press, crash_card, feedback_card, lines};
use crate::theme::Theme;

const LOG: &str = "2026-12-14 09:12:03.118 DEBUG murdock::http: GET <url> ms=182 status=200\n\
2026-12-14 09:12:03.301  INFO murdock::timing: scan <path> ms=14\n\
2026-12-14 09:12:04.027  WARN murdock::ui: the host did not answer; read from git alone\n\
2026-12-14 09:12:04.113 DEBUG murdock::git: git merge-base --is-ancestor <secret> ms=3 ok=true\n";

const CRASH: &str = "arch      x86_64\nat        2026-12-14T09:12:05Z\ncommit    bb8a6d7\nos        Ubuntu 24.04.1 LTS\nplatform  linux\nthread    main\nversion   0.2.0\n\n\
message\npanicked at /murdock/crates/desktop/src/app/list.rs:1204:17: index out of bounds: the len is 3 but the index is 3\n\n\
backtrace\n   0: std::backtrace::Backtrace::create\n   1: murdock::logging::install_panic_hook::{{closure}}\n   2: core::panicking::panic_bounds_check\n             at /rustc/20ddd01/library/core/src/panicking.rs:280:5\n   3: murdock::app::list::Main::row\n             at /murdock/crates/desktop/src/app/list.rs:1204:17\n   4: gpui::elements::uniform_list::UniformList::prepaint\n";

pub(super) struct Cards {
    empty: Form,
    written: Form,
}

impl Cards {
    pub(super) fn new(cx: &mut App) -> Cards {
        let mut written = Form::new(cx);
        let text = "The list jumps to the top when I come back from a pull request.\n\nIt started after I opened a second repository.";
        written.message.update(cx, |f, cx| f.set_text(text, cx));
        written.email.update(cx, |f, cx| f.set_text("ada@example.com", cx));
        (written.ticked, written.log, written.seen) = (true, Some((LOG.into(), lines(LOG, 56))), true);
        Cards { empty: Form::new(cx), written }
    }
}

pub(super) fn scene(t: &Theme, cards: &Cards, cx: &App) -> Div {
    let press: Press = Rc::new(|_, _, _| {});
    div()
        .flex()
        .items_start()
        .gap_8()
        .p_8()
        // grid: the three cards at their own widths on one wide page.
        .min_w(px(1700.))
        .child(div().flex_none().child(feedback_card(t, &cards.empty, &press, cx)))
        .child(div().flex_none().child(feedback_card(t, &cards.written, &press, cx)))
        .child(div().flex_none().child(crash_card(t, &lines(CRASH, 86), &press)))
}
