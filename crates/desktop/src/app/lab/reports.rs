use gpui::{Div, ParentElement, Styled, div};
use std::rc::Rc;

use crate::app::reports::{Press, crash_card, lines};
use crate::theme::Theme;

const CRASH: &str = "arch      x86_64\nat        2026-12-14T09:12:05Z\ncommit    bb8a6d7\nos        Ubuntu 24.04.1 LTS\nplatform  linux\nthread    main\nversion   0.2.0\n\n\
message\npanicked at /murdock/crates/desktop/src/app/list.rs:1204:17: index out of bounds: the len is 3 but the index is 3\n\n\
backtrace\n   0: std::backtrace::Backtrace::create\n   1: murdock::logging::install_panic_hook::{{closure}}\n   2: core::panicking::panic_bounds_check\n             at /rustc/20ddd01/library/core/src/panicking.rs:280:5\n   3: murdock::app::list::Main::row\n             at /murdock/crates/desktop/src/app/list.rs:1204:17\n   4: gpui::elements::uniform_list::UniformList::prepaint\n";

pub(super) fn scene(t: &Theme) -> Div {
    let press: Press = Rc::new(|_, _, _| {});
    div().flex().items_start().p_8().child(div().flex_none().child(crash_card(t, &lines(CRASH, 86), &press)))
}
