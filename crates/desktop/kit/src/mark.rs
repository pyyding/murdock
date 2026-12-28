//! What says a state at a glance: a dot, a pill, a banner, and the page with nothing on it. They are given their
//! colours and their words, and answer no press.

use gpui::{AnyElement, Div, Hsla, div, prelude::*, px};

/// How high a pill is, in a line of text.
pub const PILL_H: f32 = 18.;

const DOT: f32 = 6.;
/// The widest an empty page's words run.
const EMPTY_W: f32 = 360.;

pub fn dot(ink: Hsla) -> Div {
    small().bg(ink)
}

/// The same with nothing in it, for what is not there yet.
pub fn hollow(ink: Hsla) -> Div {
    small().border_1().border_color(ink)
}

fn small() -> Div {
    div().flex_none().size(px(DOT)).rounded_full()
}

#[derive(Clone, Copy, Debug)]
pub enum Stands {
    /// On this ground.
    On(Hsla),
    /// In a line of its own colour, on whatever lies under it.
    Edged,
}

/// A word or two in a line, in `ink`. One with a `max_w` cuts its words short.
pub fn pill(
    ink: Hsla,
    stands: Stands,
    max_w: Option<f32>,
    lead: Option<AnyElement>,
    words: AnyElement,
) -> Div {
    let el = div()
        .flex()
        .items_center()
        .gap_1()
        .h(px(PILL_H))
        .px_1p5()
        .rounded(px(4.))
        .whitespace_nowrap()
        .text_color(ink)
        .children(lead);
    let el = match stands {
        Stands::On(ground) => el.bg(ground),
        Stands::Edged => el.border_1().border_color(ink.opacity(0.5)),
    };
    match max_w {
        None => el.child(words),
        Some(w) => {
            el.max_w(px(w)).min_w_0().child(div().min_w_0().overflow_hidden().text_ellipsis().child(words))
        }
    }
}

/// A sentence over a page or under a field. What can be done about it goes after the words, as its child.
pub fn banner(ink: Hsla, ground: Hsla, words: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(ground)
        .border_1()
        .border_color(ink.opacity(0.35))
        .text_color(ink)
        .child(dot(ink))
        .child(div().flex_1().min_w_0().child(words))
}

/// A page with nothing on it: what is so, why, and what can be done about it.
pub fn empty(title: impl IntoElement, body: Option<AnyElement>, actions: Vec<AnyElement>) -> Div {
    let does = (!actions.is_empty())
        .then(|| div().pt_2().flex().flex_wrap().justify_center().gap_2().children(actions));
    div().flex().flex_1().min_w_0().items_center().justify_center().p_8().child(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .w_full()
            .max_w(px(EMPTY_W))
            .text_center()
            .child(title)
            .children(body.map(|body| div().w_full().child(body)))
            .children(does),
    )
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, Context, Pixels, Render, TestAppContext, Window, black, white};
    use proptest::prelude::*;

    use super::*;

    const BUTTON: f32 = 70.;

    struct Page {
        w: f32,
        words: String,
        most: Option<f32>,
        act: bool,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let button = || div().flex_none().w(px(BUTTON)).h(px(20.)).debug_selector(|| "button".into());
            let words =
                |name: &'static str| div().debug_selector(move || name.into()).child(self.words.clone());
            let said = banner(black(), white(), words("said")).debug_selector(|| "banner".into());
            let pill = pill(black(), Stands::Edged, self.most, None, words("in the pill").into_any_element());
            div()
                .flex()
                .flex_col()
                .items_start()
                .w(px(self.w))
                .child(said.w_full().when(self.act, |d| d.child(button())))
                .child(pill.debug_selector(|| "pill".into()))
        }
    }

    fn holds(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
        let slack = px(0.5);
        inner.left() >= outer.left() - slack
            && inner.right() <= outer.right() + slack
            && inner.top() >= outer.top() - slack
            && inner.bottom() <= outer.bottom() + slack
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 60, ..Default::default() })]
        /// However long a sentence and however narrow the page, a banner holds all of its words and its button
        /// beside them, and a pill is as high as every other and no wider than it may be.
        #[test]
        fn what_is_said_stays_in_what_it_is_said_on(
            w in 220f32..900.,
            words in 1usize..40,
            most in proptest::option::of(40f32..300.),
            act in any::<bool>(),
        ) {
            let mut app = TestAppContext::single();
            let words = vec!["words"; words].join(" ");
            let (_, cx) = app.add_window_view(|_, _| Page { w, words, most, act });
            cx.run_until_parked();
            let at = |name: &'static str, cx: &mut gpui::VisualTestContext| cx.debug_bounds(name);
            let (banner, said) = (at("banner", cx).expect("drawn"), at("said", cx).expect("drawn"));
            prop_assert!(holds(banner, said), "{said:?} in {banner:?}");
            prop_assert!((f32::from(banner.size.width) - w).abs() < 1.);
            if let Some(button) = at("button", cx) {
                prop_assert!(holds(banner, button) && button.left() >= said.right(), "{button:?} in {banner:?}");
                prop_assert_eq!(f32::from(button.size.width), BUTTON);
            }
            let pill = at("pill", cx).expect("drawn");
            prop_assert_eq!(f32::from(pill.size.height), PILL_H);
            if let Some(most) = most {
                prop_assert!(f32::from(pill.size.width) <= most + 0.5, "{pill:?}");
            }
            cx.update(|_, cx| cx.quit());
        }
    }
}
