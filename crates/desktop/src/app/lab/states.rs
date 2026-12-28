use gpui::{AnyElement, Div, IntoElement, ParentElement, SharedString, Styled, div, px};
use std::sync::Arc;

use crate::{
    app::toasts::toast_face,
    icon::Icon,
    select,
    theme::{FONT_XS, Theme},
    ui::{button, empty_state, error_state, meta},
};

const COL_W: f32 = 340.;

pub(super) fn scene(t: &Theme) -> Div {
    let on: crate::app::Handler<select::Drag> = Arc::new(|_, _, _| {});
    let failed = "acme/billing-api: git rev-parse --show-toplevel failed: fatal: not a git repository \
                  (or any of the parent directories): .git";
    let columns = div()
        .flex()
        .gap(px(24.))
        .child(column(
            t,
            "List · no repositories",
            empty_state(
                t,
                "No repositories yet",
                Some("Connect an account to see its pull requests, or open a repository that is on this computer.".into()),
                [
                    button("lab-st-connect", "Connect an account").primary(),
                    button("lab-st-local", "Open a local repository").outlined(),
                ],
            )
            .into_any_element(),
        ))
        .child(column(
            t,
            "List · nothing in flight",
            empty_state(
                t,
                "Nothing in flight in opened repositories",
                Some("A pull request — yours or a teammate's — and a branch with commits of its own both show up here.".into()),
                Some(button("lab-st-refresh", "Refresh").icon(Icon::Refresh).outlined().shortcut("refresh")),
            )
            .into_any_element(),
        ))
        .child(column(
            t,
            "List · failed to load",
            error_state(
                t,
                "Could not read the pull requests",
                failed,
                vec![
                    button("lab-st-retry", "Retry").primary(),
                    button("lab-st-open", "Open settings").outlined(),
                    button("lab-st-copy", "Copy the message"),
                ],
                None,
                &on,
            ),
        ))
        .child(column(t, "List · loading", crate::app::list::pending_rows(t, 440., true, "lab")));
    div().size_full().relative().flex().flex_col().gap(px(24.)).p(px(32.)).child(columns).child(toasts(t))
}

fn column(t: &Theme, title: &str, body: AnyElement) -> Div {
    div().w(px(COL_W)).flex_none().flex().flex_col().gap(px(8.)).child(meta(t, title.to_string())).child(
        div()
            .h(px(560.))
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(t.border_variant)
            .bg(t.editor)
            .overflow_hidden()
            .child(body),
    )
}

fn toasts(t: &Theme) -> Div {
    let one = |id: usize, tone, title: &str, detail: &str, count: u32, act: Option<&str>, failed: bool| {
        let mut buttons: Vec<AnyElement> = Vec::new();
        if let Some(a) = act {
            buttons.push(button(("lab-toast-act", id), a.to_string()).small().outlined().into_any_element());
        }
        if failed {
            buttons.push(button(("lab-toast-copy", id), "").icon(Icon::Copy).small().into_any_element());
        }
        buttons.push(button(("lab-toast-close", id), "").icon(Icon::Close).small().into_any_element());
        let bump = (count > 1).then(|| {
            div()
                .flex_none()
                .px_1()
                .rounded_sm()
                .text_size(px(FONT_XS))
                .child(format!("×{count}"))
                .into_any_element()
        });
        let title: SharedString = title.to_string().into();
        toast_face(
            t,
            id,
            tone,
            title,
            Some(detail.to_string().into()),
            bump,
            detail.to_string().into(),
            buttons,
        )
    };
    div()
        .absolute()
        .right(px(12.))
        .bottom(px(16.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(meta(t, "Toasts".to_string()))
        .child(one(
            1,
            t.error,
            "Approve failed",
            "Bitbucket: 401 token expired",
            1,
            Some("Update token"),
            true,
        ))
        .child(one(
            2,
            t.error,
            "Couldn't move PAY-412 to In review",
            "Jira: 400 no transition named In review",
            3,
            None,
            true,
        ))
        .child(one(
            3,
            t.warning,
            "Reading #1187 timed out",
            "kept what was on screen; it will be read again",
            1,
            Some("Refresh"),
            true,
        ))
        .child(one(
            5,
            t.error,
            "Push failed",
            "! [rejected] pay-412-retry -> pay-412-retry (fetch first): the remote has commits this branch does not; pull them in, then push again",
            1,
            Some("Resume"),
            true,
        ))
        .child(one(
            4,
            t.success,
            "Merged #1183 into main",
            "pay-398-invoice-list is deleted on the host",
            1,
            None,
            false,
        ))
}
