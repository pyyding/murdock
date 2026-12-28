use gpui::{AnyElement, Div, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, div, px};

use crate::{
    app::update::{Step, ringed},
    icon::Icon,
    theme::{FONT_SM, ROW_H, Theme},
    ui::{
        ButtonStyle, Tone, button, checkbox, empty_state, kbd, labeled_checkbox, meta, modal_card, pill,
        skeleton_list, spinner_small,
    },
};

pub(super) fn scene(t: &Theme) -> Div {
    let left = div()
        .flex()
        .flex_col()
        .gap(px(24.))
        .w(px(560.))
        .flex_none()
        .child(section(t, "Buttons · primary", buttons(ButtonStyle::Primary)))
        .child(section(t, "Buttons · outlined", buttons(ButtonStyle::Outlined)))
        .child(section(t, "Buttons · ghost", buttons(ButtonStyle::Ghost)))
        .child(section(t, "Buttons · small", small_buttons()))
        .child(section(t, "A new version, step by step", update_ways(t)))
        .child(section(t, "Pills", pills()))
        .child(section(t, "Checkboxes and keys", checks(t)))
        .child(section(t, "Fields", fields(t)));
    let right = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(24.))
        .child(section(t, "Loading", vec![skeleton_list(t, 3, ROW_H, "lab").into_any_element()]))
        .child(section(t, "Empty", vec![empty(t)]))
        .child(section(t, "Modal card", vec![card(t)]));
    div().size_full().flex().gap(px(40.)).p(px(32.)).child(left).child(right)
}

fn section(t: &Theme, title: &str, samples: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(meta(t, title.to_string()))
        .child(div().flex().flex_wrap().items_center().gap(px(8.)).children(samples))
}

fn buttons(style: ButtonStyle) -> Vec<AnyElement> {
    let id = |s: &str| SharedString::from(format!("lab-{style:?}-{s}"));
    vec![
        button(id("rest"), "Merge").style(style).into_any_element(),
        button(id("icon"), "Push").icon(Icon::Push).style(style).into_any_element(),
        button(id("kbd"), "Comment").style(style).sends().into_any_element(),
        button(id("menu"), "Request changes").style(style).trailing(Icon::Unfolded).into_any_element(),
        button(id("accent"), "Approve").style(style).tone(Tone::Accent).into_any_element(),
        button(id("danger"), "Decline").style(style).tone(Tone::Danger).into_any_element(),
        button(id("warning"), "Force push").style(style).tone(Tone::Warning).into_any_element(),
        button(id("selected"), "Commits").style(style).selected(true).into_any_element(),
        button(id("pressed"), "Merging").style(style).pressed(true).into_any_element(),
        button(id("disabled"), "Merge").style(style).disabled(true).into_any_element(),
        button(id("long"), "pay-412-usage-rate-limits-and-the-banner-on-the-dashboard")
            .style(style)
            .mono()
            .max_w(180.)
            .into_any_element(),
        button(id("only-icon"), "").icon(Icon::Refresh).style(style).tooltip("Refresh").into_any_element(),
    ]
}

/// Offered, asked for, 2, 40 and 100 % here, ready, restarting, failed.
fn update_ways(t: &Theme) -> Vec<AnyElement> {
    let way =
        |step: Step, share: Option<f32>| ringed(step.way(), share.map(|share| crate::ring::ring(t, share)));
    let running = [0., 0.02, 0.4, 1.].map(|share| way(Step::Running, Some(share)));
    let ends = [Step::Restart, Step::Restarting, Step::Failed(Vec::new())].map(|step| way(step, None));
    let ways = std::iter::once(way(Step::Offer, None)).chain(running).chain(ends);
    ways.enumerate().map(|(n, way)| div().id(("lab-update", n)).child(way).into_any_element()).collect()
}

fn small_buttons() -> Vec<AnyElement> {
    vec![
        button("lab-s-sel", "In flight").small().selected(true).into_any_element(),
        button("lab-s-ghost", "Merged").small().into_any_element(),
        button("lab-s-menu", "More").small().trailing(Icon::Unfolded).into_any_element(),
        button("lab-s-out", "Mine 9").small().outlined().into_any_element(),
        button("lab-s-prim", "Create PR").small().primary().into_any_element(),
        button("lab-s-del", "Delete branch").small().outlined().tone(Tone::Danger).into_any_element(),
        button("lab-s-dis", "Restack").small().outlined().disabled(true).into_any_element(),
    ]
}

fn pills() -> Vec<AnyElement> {
    vec![
        pill("Open", Tone::Accent).into_any_element(),
        pill("Draft", Tone::Neutral).into_any_element(),
        pill("Approved", Tone::Success).icon(Icon::PrApproved).into_any_element(),
        pill("Changes requested", Tone::Warning).into_any_element(),
        pill("Conflict", Tone::Danger).into_any_element(),
        pill("Merged", Tone::Purple).into_any_element(),
        pill("Building", Tone::Info).into_any_element(),
        pill("main", Tone::Neutral).no_dot().into_any_element(),
        pill("Carla Mendes", Tone::Neutral).no_dot().outlined().into_any_element(),
        pill("feature/pay-412-per-workspace-rate-limits", Tone::Neutral)
            .no_dot()
            .max_w(160.)
            .into_any_element(),
    ]
}

fn checks(t: &Theme) -> Vec<AnyElement> {
    vec![
        checkbox(t, false).into_any_element(),
        checkbox(t, true).into_any_element(),
        labeled_checkbox(t, "lab-cb-off", false, "Delete the branch after merging").into_any_element(),
        labeled_checkbox(t, "lab-cb-on", true, "Close the task").into_any_element(),
        kbd(t, "secondary-k").into_any_element(),
        kbd(t, "shift-secondary-p").into_any_element(),
        div().child(spinner_small(t.text_muted)).into_any_element(),
    ]
}

fn fields(t: &Theme) -> Vec<AnyElement> {
    let field = |focused: bool, text: &str, placeholder: bool| {
        div()
            .w(px(250.))
            .child(crate::ui::search_field(
                t,
                focused,
                div()
                    .text_color(if placeholder { t.text_placeholder } else { t.text })
                    .child(text.to_string()),
            ))
            .into_any_element()
    };
    vec![
        field(false, "Filter by title, branch or #", true),
        field(true, "rate limit", false),
        div()
            .w(px(250.))
            .h(px(24.))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(t.error)
            .text_size(px(FONT_SM))
            .child("not-a-branch name")
            .into_any_element(),
    ]
}

fn empty(t: &Theme) -> AnyElement {
    div()
        .h(px(220.))
        .w_full()
        .flex()
        .rounded_lg()
        .border_1()
        .border_color(t.border_variant)
        .child(empty_state(
            t,
            "Nothing in flight",
            Some("Branches with commits of their own and pull requests waiting on you show up here.".into()),
            Some(button("lab-empty-new", "Create a branch").outlined()),
        ))
        .into_any_element()
}

fn card(t: &Theme) -> AnyElement {
    modal_card(t)
        .w(px(360.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(div().font_weight(gpui::FontWeight::MEDIUM).child("Decline #1187?"))
        .child(
            div()
                .text_size(px(FONT_SM))
                .text_color(t.text_muted)
                .child("The pull request closes on the host. The branch and its commits stay."),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(button("lab-m-cancel", "Cancel"))
                .child(button("lab-m-ok", "Decline").primary().tone(Tone::Danger)),
        )
        .into_any_element()
}
