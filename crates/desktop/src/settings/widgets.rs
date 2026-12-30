use crate::typo::{Role, Size, Typeset};
use gpui::{
    AnyElement, App, Div, ElementId, Entity, FontWeight, SharedString, Stateful, div, prelude::*, px,
};

use crate::app::ITEM_H;
use crate::field::TextField;
use crate::select;
use crate::theme::{Theme, mono};
use crate::ui::{Button, Control, Tone, control, control_row, meta, meta_clipped, tick_box};

pub const PANE_W: f32 = 620.;
pub const CARD_ROW_H: f32 = 44.;

pub fn pane() -> Div {
    div().flex().flex_col().gap_4().w_full().max_w(px(PANE_W))
}

pub fn pane_header(t: &Theme, title: impl Into<SharedString>, about: impl Into<SharedString>) -> Div {
    div().flex().flex_col().gap_1().child(div().typeset(t, Role::Heading).child(select::label(title))).map(
        |d| {
            let about = about.into();
            match about.is_empty() {
                true => d,
                false => d.child(div().typeset(t, Role::SmallMuted).child(select::read(about))),
            }
        },
    )
}

pub fn group_label(t: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .px_2()
        .pt_4()
        .pb_1()
        .flex_shrink_0()
        .type_size(Size::Meta)
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text_placeholder)
        .child(select::label(text))
}

pub fn nav_item(
    t: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    value: Option<SharedString>,
    selected: bool,
    brand: Option<&str>,
) -> Control {
    let label = label.into();
    let name = Some(label.clone());
    let item = item(id)
        .gap_2()
        .text_color(if selected { t.text } else { t.text_muted })
        .when(selected, |r| r.bg(t.ghost_selected))
        .hover(|s| s.bg(if selected { crate::ui::row_hover(t, true) } else { crate::ui::column_hover(t) }))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label))
        .children(brand.and_then(crate::icon::Icon::brand).map(|i| crate::icon::brand_mark(i, t.text_muted)))
        .children(value.map(|v| meta(t, v).max_w(px(88.)).overflow_hidden().text_ellipsis()));
    control(t, item).named(gpui::Role::Button, name).is_on(selected)
}

/// The box of an item in the column.
pub(super) fn item(id: impl Into<ElementId>) -> gpui::Stateful<Div> {
    div().id(id).flex().items_center().h(px(ITEM_H)).flex_shrink_0().px_1p5().rounded_md().cursor_pointer()
}

const BACK: &str = "Back to app";

pub fn back_item(t: &Theme, cx: &mut gpui::Context<crate::app::Main>) -> Control {
    let item = item("settings-back")
        .debug_selector(|| "settings-back".into())
        .gap_2()
        .text_color(t.text)
        .font_weight(FontWeight::MEDIUM)
        .hover(|s| s.bg(crate::ui::column_hover(t)))
        .child(crate::icon::draw(crate::icon::Icon::Back, t.text))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(BACK));
    control(t, item)
        .named(gpui::Role::Button, Some(BACK.into()))
        .on_click(cx.listener(|this, _, window, cx| this.leave_settings(window, cx)))
}

#[derive(Default)]
pub struct Card {
    heading: Option<SharedString>,
    rows: Vec<AnyElement>,
}

pub fn card() -> Card {
    Card::default()
}

impl Card {
    pub fn heading(mut self, text: impl Into<SharedString>) -> Self {
        self.heading = Some(text.into());
        self
    }

    pub fn row(mut self, row: impl IntoElement) -> Self {
        self.rows.push(row.into_any_element());
        self
    }

    pub fn draw(self, t: &Theme) -> Div {
        let mut body = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(t.border_variant);
        for (i, row) in self.rows.into_iter().enumerate() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .when(i > 0, |d| d.border_t_1().border_color(t.border_variant))
                    .child(row),
            );
        }
        match self.heading {
            None => body,
            Some(h) => div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap_1()
                .child(div().typeset(t, Role::Label).child(select::label(h)))
                .child(body),
        }
    }
}

thread_local! {
    static LIT: std::cell::RefCell<Option<(ElementId, gpui::ScrollAnchor)>> = const { std::cell::RefCell::new(None) };
}

pub fn lend_lit(lit: Option<(ElementId, gpui::ScrollAnchor)>) {
    LIT.with(|l| *l.borrow_mut() = lit);
}

fn lit(id: &ElementId) -> Option<gpui::ScrollAnchor> {
    LIT.with(|l| l.borrow().as_ref().filter(|(lit, _)| lit == id).map(|(_, a)| a.clone()))
}

pub fn mark_lit<E: StatefulInteractiveElement + Styled>(t: &Theme, el: E, id: &ElementId) -> E {
    match lit(id) {
        Some(anchor) => el.anchor_scroll(Some(anchor)).bg(t.search_lit()).rounded_md(),
        None => el,
    }
}

pub fn row(t: &Theme, id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    let id = id.into();
    let el = row_plain(t, id.clone(), selected);
    mark_lit(t, el, &id)
}

const ROW_LEAD_W: f32 = 240.; // scale: a repository's name and the end of its path

pub fn with_controls<E: Styled + ParentElement>(row: E, lead: Div, controls: Vec<gpui::AnyElement>) -> E {
    row.flex_wrap()
        .child(lead.flex_1().min_w(px(ROW_LEAD_W)))
        .child(div().flex().flex_wrap().items_center().gap_x_3().gap_y_1().max_w_full().children(controls))
}

fn row_plain(t: &Theme, id: ElementId, selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_3()
        .min_h(px(CARD_ROW_H))
        .px_3()
        .py_2()
        .when(selected, |r| r.bg(t.ghost_selected))
}

/// What a setting is, under its name: a label when it is given words.
pub fn titled(t: &Theme, name: impl IntoElement, about: impl Into<SharedString>) -> Div {
    titled_marked(t, None, name, about)
}

pub fn titled_marked(
    t: &Theme,
    brand: Option<&str>,
    name: impl IntoElement,
    about: impl Into<SharedString>,
) -> Div {
    let about = about.into();
    let name = div().text_color(t.text).child(name);
    let name = match brand {
        Some(id) => div().flex().items_center().gap_2().child(mark(id, t)).child(name),
        None => name,
    };
    div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(name).when(!about.is_empty(), |d| {
        d.child(div().typeset(t, Role::SmallMuted).child(select::read_ticked(about).pressed()))
    })
}

pub fn command(t: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .font_family(mono())
        .typeset(t, Role::Meta)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(select::read(text).pressed())
}

pub struct Field {
    label: SharedString,
    input: Entity<TextField>,
    wrong: Option<String>,
    hints: Vec<Hint>,
    action: Option<Button>,
    fills: bool,
}

enum Hint {
    Text(SharedString),
    Element(AnyElement),
}

pub fn tick(t: &Theme) -> impl IntoElement {
    crate::icon::draw(crate::icon::Icon::Check, t.text_accent).size(px(crate::icon::SIZE)).flex_none()
}

pub fn blank(input: &Entity<TextField>, cx: &App) -> bool {
    input.read(cx).text(cx).trim().is_empty()
}

pub fn field(label: impl Into<SharedString>, input: &Entity<TextField>) -> Field {
    Field {
        label: label.into(),
        input: input.clone(),
        wrong: None,
        hints: Vec::new(),
        action: None,
        fills: false,
    }
}

impl Field {
    /// What was wrong with what it was given.
    pub fn wrong(mut self, says: Option<String>) -> Self {
        self.wrong = says;
        self
    }

    pub fn hint(mut self, text: impl Into<SharedString>) -> Self {
        self.hints.push(Hint::Text(text.into()));
        self
    }

    pub fn hint_element(mut self, hint: impl IntoElement) -> Self {
        self.hints.push(Hint::Element(hint.into_any_element()));
        self
    }

    pub fn action(mut self, button: Button) -> Self {
        self.action = Some(button);
        self
    }

    /// It takes what room is left in the column it stands in.
    pub fn fills(mut self) -> Self {
        self.fills = true;
        self
    }

    pub fn draw(self, t: &Theme) -> Div {
        let lit = lit(&super::search::field_id(&self.label)).is_some();
        let label = div().typeset(t, Role::Label).child(select::label(self.label));
        let mut head = div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(20.))
            .child(div().flex_1().flex().child(crate::field::names(label, &self.input)));
        if let Some(action) = self.action {
            head = head.child(action);
        }
        let mut column = div()
            .flex()
            .flex_col()
            .gap_1()
            .when(lit, |c| c.bg(t.search_lit()).rounded_md().p_1())
            .when(self.fills, |c| c.flex_grow_1().flex_shrink_0())
            .child(head)
            .child(div().flex().w_full().when(self.fills, |c| c.flex_grow_1()).child(self.input))
            .children(self.wrong.map(|says| banner(t, Tone::Danger, says)));
        for hint in self.hints {
            column = match hint {
                Hint::Text(text) => column.child(note(t, text)),
                Hint::Element(el) => column.child(el),
            };
        }
        column
    }
}

pub fn banner(t: &Theme, tone: Tone, text: impl Into<SharedString>) -> Div {
    murdock_kit::mark::banner(tone.color(t), tone.tint(t), select::read_ticked(text)).type_size(Size::Small)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Problem {
    pub says: String,
    pub detail: Option<String>,
    pub retry: bool,
}

impl From<String> for Problem {
    fn from(says: String) -> Self {
        Self { says, ..Self::default() }
    }
}

impl From<&murdock_core::forge::probe::ProbeError> for Problem {
    fn from(e: &murdock_core::forge::probe::ProbeError) -> Self {
        let detail = e.detail().map(str::to_string);
        Self { says: e.to_string(), retry: detail.is_some(), detail }
    }
}

pub fn problem_banner(
    t: &Theme,
    p: &Problem,
    open: bool,
    retry: Option<Button>,
    turn: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Div {
    let line = banner(t, Tone::Danger, p.says.clone())
        .when(p.detail.is_some(), |d| {
            d.child(crate::ui::button("problem-details", "Details").small().selected(open).on_click(turn))
        })
        .children(retry.filter(|_| p.retry).map(|b| b.small().outlined()));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(line)
        .children(p.detail.clone().filter(|_| open).map(|said| div().px_3().child(note(t, said))))
}

pub fn note(t: &Theme, text: impl Into<SharedString>) -> Div {
    div().typeset(t, Role::Meta).text_color(t.text_muted).child(select::read_ticked(text).pressed())
}

pub fn add_item(
    t: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Control {
    let label = label.into();
    let name = Some(label.clone());
    let item = item(id)
        .gap_2()
        .text_color(t.text_accent)
        .when(selected, |r| r.bg(t.ghost_selected))
        .hover(|s| s.bg(crate::ui::column_hover(t)))
        .child(crate::icon::draw(crate::icon::Icon::Plus, t.text_accent).size(px(crate::icon::SIZE_SM)))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label));
    control(t, item).named(gpui::Role::Button, name)
}

/// A line of small text that opens what it is about.
pub fn meta_link(t: &Theme, id: impl Into<ElementId>, says: impl Into<SharedString>) -> Control {
    let (id, says) = (id.into(), says.into());
    let words = meta_clipped(t, "says", says.clone()).hover(|s| s.text_color(t.text));
    let el = div().id(id).min_w_0().cursor_pointer().child(words);
    control_row(t, el).named(gpui::Role::Button, Some(says))
}

/// One of a few, of which one is chosen.
pub fn pick_row(t: &Theme, id: impl Into<ElementId>, on: bool, name: impl Into<SharedString>) -> Control {
    let row = row(t, id, on).cursor_pointer().hover(|s| s.bg(t.ghost_hover));
    control(t, row).named(gpui::Role::RadioButton, Some(name.into())).is_on(on)
}

pub fn switch_row(
    t: &Theme,
    id: impl Into<ElementId>,
    on: bool,
    name: impl Into<SharedString>,
    about: impl Into<SharedString>,
) -> Control {
    let name = name.into();
    let row = row(t, id, false).hover(|s| s.bg(t.ghost_hover));
    tick_box(t, row, on, name.clone()).child(titled(t, select::label(name), about))
}

pub fn path_line(t: &Theme, path: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .font_family(mono())
        .typeset(t, Role::Meta)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .child(select::read(path).pressed())
}

pub fn button_line(button: impl IntoElement) -> Div {
    div().flex().flex_wrap().gap_2().child(button)
}

pub fn mark(id: &str, t: &Theme) -> Div {
    div()
        .size(px(crate::icon::SIZE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .children(crate::icon::Icon::brand(id).map(|i| crate::icon::brand_mark(i, t.text)))
}
