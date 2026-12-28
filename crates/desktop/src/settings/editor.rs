use gpui::{Context, Div, SharedString, div, prelude::*, px};

use super::{Section, Settings};
use crate::app::Main;
use crate::editor::{EDITORS, picked};
use crate::settings::widgets::*;
use crate::theme::Theme;
use crate::ui::*;

impl Settings {
    pub(super) fn editor_pane(&self, t: &Theme, cx: &mut Context<Main>) -> Div {
        let mut list = card();
        for e in EDITORS {
            let (id, on) = (e.id, e.id == picked().id);
            let row_id = SharedString::from(format!("editor-{id}"));
            list = match id == "custom" {
                true => list.row(
                    row(t, row_id, on)
                        .child(
                            div()
                                .w(px(140.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_color(t.text)
                                .child(mark(id, t))
                                .child(crate::select::label(e.name)),
                        )
                        .child(div().flex_1().min_w_0().flex().child(self.editor_command.clone()))
                        .child(
                            button("editor-custom-use", if on { "Save" } else { "Use" })
                                .small()
                                .tone(Tone::Accent)
                                .kbd("enter")
                                .on_click(cx.listener(move |this, _, _, cx| this.pick_editor(id, cx))),
                        ),
                ),
                false => list.row(
                    pick_row(t, row_id, on, e.name)
                        .child(
                            titled_marked(t, Some(id), e.name, "")
                                .when(!e.command.is_empty(), |d| d.child(command(t, e.command))),
                        )
                        .when(on, |r| r.child(tick(t)))
                        .on_click(cx.listener(move |this, _, _, cx| this.pick_editor(id, cx))),
                ),
            };
        }
        let s = Section::Editor;
        pane()
            .child(pane_header(t, s.title(), s.about()))
            .child(list.draw(t))
            .child(note(t, "Saved as `[ui] editor`."))
    }
}
