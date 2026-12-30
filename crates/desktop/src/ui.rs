use crate::typo::{Role, Size, Typeset};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, FontWeight, Hsla,
    LineCap, MouseButton, ObjectFit, PathStyle, Pixels, Point, SharedString, Stateful, StrokeOptions,
    StyledImage, Window, div, prelude::*, px, relative,
};

use crate::icon::{self, Icon};
use crate::pictures::img;
use crate::pictures::still;
use crate::select::{self, Place as At, Selection};
use crate::theme::{FONT_SM, FONT_XS, ROW_H, SANS, Theme, mono};
use murdock_core::diagram::kept;
use murdock_core::diagram::picture::Ground;
pub use murdock_kit::control::Control;
use murdock_kit::control::Ring as KeyRing;
use murdock_kit::hover;
use murdock_kit::mark;
pub use murdock_kit::mark::{PILL_H, dot, hollow};
use murdock_kit::popup::{self, Popup};

pub use murdock_kit::dialog::Dialog as Modal;

pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub fn row_hover(t: &Theme, selected: bool) -> Hsla {
    if !selected {
        return t.ghost_hover;
    }
    let (on, off) = (t.ghost_selected, t.ghost_hover);
    Hsla { l: (on.l + (on.l - off.l)).clamp(0., 1.), a: (on.a + (on.a - off.a)).clamp(0., 1.), ..on }
}

pub fn column_hover(t: &Theme) -> Hsla {
    // tone: half the selected fill, for the pointer over a row that is not selected.
    t.ghost_selected.opacity(0.5)
}

/// What a button, and a small one, keeps between its edge and its words.
pub const BUTTON_PAD: f32 = 8.;
pub const SMALL_PAD: f32 = 6.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonStyle {
    Primary,
    Outlined,
    /// One of a few joined in one outline (`segments`).
    Segment,
    #[default]
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
    Info,
    Purple,
}

impl Tone {
    pub fn color(self, t: &Theme) -> Hsla {
        match self {
            Tone::Neutral => t.text_muted,
            Tone::Accent => t.text_accent,
            Tone::Success => t.success,
            Tone::Warning => t.warning,
            Tone::Danger => t.error,
            Tone::Info => t.info,
            Tone::Purple => t.purple,
        }
    }

    pub fn tint(self, t: &Theme) -> Hsla {
        match self {
            Tone::Neutral => t.element_hover,
            Tone::Accent | Tone::Info => t.info_bg,
            Tone::Success => t.success_bg,
            Tone::Warning => t.warning_bg,
            Tone::Danger => t.error_bg,
            // tone: purple has no _bg role; this is its tint.
            Tone::Purple => t.purple.opacity(0.15),
        }
    }
}

/// How much of a button that is switched off is drawn.
pub const OFF: f32 = 0.6;

fn pressed(hover: Hsla) -> Hsla {
    if hover.a < 1. {
        Hsla { a: (hover.a * 1.6).min(1.), ..hover }
    } else {
        Hsla { l: if hover.l > 0.5 { hover.l - 0.06 } else { hover.l + 0.06 }, ..hover }
    }
}

const SWAP: Duration = Duration::from_millis(180);

fn icon_swap(to: Icon, from: Icon, tick: u64, fg: Hsla, sz: f32) -> AnyElement {
    if tick == 0 {
        return icon::draw(to, fg).size(px(sz)).flex_none().into_any_element();
    }
    // scale: an icon leaves and enters at a little under its size, never from nothing.
    let at = move |d: f32| px(sz * (0.6 + 0.4 * d));
    let layer = || div().absolute().inset_0().flex().items_center().justify_center();
    let ease = || Animation::new(SWAP).with_easing(gpui::ease_out_quint());
    div()
        .relative()
        .flex_none()
        .size(px(sz))
        .child(layer().child(icon::draw(from, fg).with_animation(
            ("swap-out", tick as usize),
            ease(),
            move |el, d| el.size(at(1. - d)).opacity(1. - d),
        )))
        .child(
            layer().child(icon::draw(to, fg).with_animation(
                ("swap-in", tick as usize),
                ease(),
                move |el, d| el.size(at(d)).opacity(d),
            )),
        )
        .into_any_element()
}

pub const BRANCH_W: f32 = 220.;

/// A button's words and its press, without the button.
pub struct Stand {
    pub label: SharedString,
    pub icon: Option<Icon>,
    pub press: Rc<ClickHandler>,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    style: ButtonStyle,
    tone: Option<Tone>,
    selected: bool,
    strong: bool,
    spoken: Option<SharedString>,
    small: bool,
    disabled: bool,
    pressed: bool,
    loading: bool,
    busy: bool,
    kbd: Option<SharedString>,
    kbd_hidden: bool,
    sends: bool,
    tooltip: Option<SharedString>,
    shortcut: Option<SharedString>,
    mono: bool,
    on_code: bool,
    max_w: Option<f32>,
    room_for: Vec<SharedString>,
    trailing: Option<Icon>,
    swap: Option<(Icon, u64)>,
    on_click: Option<ClickHandler>,
    raises: bool,
    only_if: Option<std::rc::Rc<dyn Fn() -> bool>>,
    struck: bool,
    focus: Option<FocusHandle>,
    answers: bool,
    unfolds: Option<bool>,
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button {
        id: id.into(),
        label: label.into(),
        raises: false,
        icon: None,
        swap: None,
        style: ButtonStyle::Ghost,
        tone: None,
        selected: false,
        strong: false,
        spoken: None,
        small: false,
        disabled: false,
        pressed: false,
        loading: false,
        busy: false,
        kbd: None,
        kbd_hidden: false,
        sends: false,
        tooltip: None,
        shortcut: None,
        mono: false,
        on_code: false,
        max_w: None,
        room_for: Vec::new(),
        trailing: None,
        struck: false,
        focus: None,
        answers: false,
        unfolds: None,
        on_click: None,
        only_if: None,
    }
}

impl Button {
    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    pub fn primary(self) -> Self {
        self.style(ButtonStyle::Primary)
    }

    pub fn outlined(self) -> Self {
        self.style(ButtonStyle::Outlined)
    }

    pub fn tone(self, tone: Tone) -> Self {
        self.when_tone(true, tone)
    }

    pub fn when_tone(mut self, on: bool, tone: Tone) -> Self {
        debug_assert_ne!(tone, Tone::Success, "a button is never green: success is an outcome (`Tone`)");
        if on {
            self.tone = Some(tone);
        }
        self
    }

    pub fn struck(mut self, on: bool) -> Self {
        self.struck = on;
        self
    }

    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }

    /// Its name in words, for a screen reader, where what it shows is only a number.
    pub fn spoken(mut self, name: impl Into<SharedString>) -> Self {
        self.spoken = Some(name.into());
        self
    }

    /// Whether a screen reader hears it as the chosen one.
    fn says_chosen(&self) -> bool {
        self.selected || self.pressed || self.strong
    }

    pub fn strong(mut self, on: bool) -> Self {
        self.strong = on;
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }

    pub fn swap_from(mut self, from: Icon, tick: u64) -> Self {
        self.swap = Some((from, tick));
        self
    }

    pub fn trailing(mut self, i: Icon) -> Self {
        self.trailing = Some(i);
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn on_code(mut self) -> Self {
        self.on_code = true;
        self
    }

    pub fn max_w(mut self, w: f32) -> Self {
        self.max_w = Some(w);
        self
    }

    /// It is as wide as the widest of these, whichever it says now and however it is drawn.
    pub fn room_for(mut self, words: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.room_for = words.into_iter().map(Into::into).collect();
        self
    }

    #[cfg(test)]
    pub fn name(&self) -> Option<String> {
        (!self.disabled).then(|| self.id.to_string())
    }

    /// What it says and does now, for a menu to have where it has no room itself.
    pub fn stand(&mut self) -> Option<Stand> {
        if self.disabled || self.pressed || self.busy || self.loading || self.label.is_empty() {
            return None;
        }
        let press = Rc::new(self.on_click.take()?);
        let own = press.clone();
        self.on_click = Some(Box::new(move |ev, window, cx| own(ev, window, cx)));
        Some(Stand { label: self.label.clone(), icon: self.icon, press })
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn disabled_because(mut self, why: Option<impl Into<SharedString>>) -> Self {
        if let Some(why) = why {
            self.disabled = true;
            self.tooltip = Some(why.into());
        }
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self.pressed |= loading;
        self
    }

    /// It does nothing for now, and what is drawn over it says why: it looks as it does at rest.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }

    /// It is pressed and waits for what `after` names, or could: it is as wide either way. Said last, as its own words
    /// and tooltip make room.
    pub fn waits(mut self, after: Option<String>) -> Self {
        const WAITING: &str = "Waiting";
        self.room_for = vec![self.label.clone(), WAITING.into()];
        if let Some(after) = after {
            (self.label, self.tooltip, self.pressed) = (WAITING.into(), Some(after.into()), true);
        }
        self
    }

    pub fn kbd(mut self, keys: impl Into<SharedString>) -> Self {
        self.kbd = Some(keys.into());
        self
    }

    /// Whether its key is drawn. The room for it stays.
    pub fn kbd_shown(mut self, shown: bool) -> Self {
        self.kbd_hidden = !shown;
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// The name of an act of the table (`keys.rs`), whose key its tooltip then shows.
    pub fn shortcut(mut self, act: &str) -> Self {
        self.shortcut = crate::app::shortcut(act).map(Into::into);
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    /// It shows Ctrl+Enter, ⌘Enter on a Mac, and in a dialog that key presses it from anywhere. On the page the
    /// field beside it says `InputEvent::Submit`.
    pub fn sends(mut self) -> Self {
        self.kbd = crate::app::shortcut("send").map(Into::into);
        self.sends = true;
        self
    }

    /// Enter presses it as its dialog opens, whichever is drawn as the main one.
    pub fn answers(mut self) -> Self {
        self.answers = true;
        self
    }

    /// It shows or hides what stands under it, which is `open` now.
    pub fn unfolds(mut self, open: bool) -> Self {
        self.unfolds = Some(open);
        self
    }

    /// It opens a menu, as soon as it is down.
    pub fn raises(self) -> Self {
        self.raises_if(true)
    }

    /// The same, where there is something to choose. Else the click does the one thing there is.
    pub fn raises_if(mut self, choice: bool) -> Self {
        self.raises = choice;
        self
    }

    pub(crate) fn only_if(mut self, meant: impl Fn() -> bool + 'static) -> Self {
        self.only_if = Some(std::rc::Rc::new(meant));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let t = *Theme::of(window);
        let t = if self.on_code { *t.code() } else { t };
        let tone = self.tone;
        let inert = self.disabled || self.pressed || self.busy;
        // One at work keeps its colour: it is about to be what it says.
        let off = self.disabled && !self.loading && !self.busy;
        let (fg, bg, hover_bg, border): (Hsla, Option<Hsla>, Hsla, Option<Hsla>) = match self.style {
            ButtonStyle::Primary if off => (t.text_muted, Some(t.off_fill()), t.ghost_hover, None),
            ButtonStyle::Primary => {
                let fill = tone.map(|k| k.color(&t)).unwrap_or(t.accent);
                (t.text_on_accent, Some(fill), fill.opacity(0.85), None)
            }
            ButtonStyle::Outlined => {
                let fg = tone.map(|k| k.color(&t)).unwrap_or(t.text);
                let edge = tone.map(|k| k.color(&t).opacity(0.5)).unwrap_or(t.border);
                (fg, None, tone.map(|k| k.tint(&t)).unwrap_or(t.ghost_hover), Some(edge))
            }
            ButtonStyle::Segment => {
                // On, it is filled and ringed in the accent; off, it has the ink of a tab not chosen.
                let lit = tone.map(|k| k.color(&t)).unwrap_or(t.text_accent);
                (
                    if self.selected { t.text } else { t.text_muted },
                    None,
                    t.ghost_hover,
                    Some(if self.selected { lit } else { gpui::transparent_black() }),
                )
            }
            ButtonStyle::Ghost => {
                let fg = tone.map(|k| k.color(&t)).unwrap_or(t.text_muted);
                (fg, None, tone.map(|k| k.tint(&t)).unwrap_or(t.ghost_hover), None)
            }
        };
        let held = !self.room_for.is_empty();
        let (bg, hover_bg, border) = match (self.selected, self.pressed) {
            (_, true) if self.style == ButtonStyle::Primary => (bg.map(|b| b.opacity(0.7)), hover_bg, border),
            (true, _) if self.style == ButtonStyle::Segment => {
                let lit = tone.map(|k| k.color(&t)).unwrap_or(t.text_accent);
                (Some(lit.opacity(0.2)), lit.opacity(0.3), border)
            }
            (true, _) | (_, true) => (Some(t.ghost_selected), row_hover(&t, true), None),
            _ => (bg, hover_bg, border),
        };
        // One without an edge would be narrower by it.
        let border = border.or(held.then(gpui::transparent_black));
        let fg =
            if self.selected && !self.pressed && self.style == ButtonStyle::Primary { t.text } else { fg };
        let fg = if self.disabled && self.style != ButtonStyle::Primary { t.text_muted } else { fg };
        let fg = if self.strong { t.text } else { fg };
        let chosen = self.says_chosen();
        let clipped = self.max_w.is_some() && !self.label.is_empty();
        let tooltip =
            self.tooltip.or_else(|| (self.shortcut.is_some() || clipped).then(|| self.label.clone()));
        let (font, py, px_, h) =
            if self.small { (FONT_XS, 1., SMALL_PAD, 20.) } else { (FONT_SM, 3., BUTTON_PAD, 24.) };
        let edge = if border.is_some() { 1. } else { 0. };
        let pr = if self.kbd.is_some() { (h - KBD_H) / 2. - edge } else { px_ };
        // What takes something away for good is never under an Enter that was meant for the press before.
        let answers = self.answers || self.style == ButtonStyle::Primary && tone != Some(Tone::Danger);
        let a11y_id = SharedString::from(self.id.to_string());
        let name = a11y_id.clone();
        let shown = if self.label.is_empty() { tooltip.clone() } else { Some(self.label.clone()) };
        let a11y_name = self.spoken.or(shown);
        let mut el = div()
            .id(self.id)
            .role(gpui::Role::Button)
            .debug_selector(|| format!("button {a11y_id}"))
            .accessibility_id(a11y_id)
            .when_some(a11y_name.clone(), |b, name| b.aria_label(name))
            .when_some(self.shortcut.clone(), |b, keys| b.aria_keyshortcuts(keys))
            .when(chosen, |b| b.aria_selected(true))
            .flex()
            .items_center()
            .justify_center()
            .when_some(self.max_w, |b, w| b.max_w(px(w)).min_w_0())
            .when(self.max_w.is_none(), |b| b.flex_shrink_0())
            .gap_1p5()
            .h(px(h))
            .py(px(py))
            .pl(px(px_))
            .pr(px(pr))
            .rounded_md()
            .whitespace_nowrap()
            // scale: FONT_XS or FONT_SM, picked with the button's height above.
            .text_size(px(font))
            .text_color(fg)
            .when(self.mono, |b| b.font_family(mono()))
            .when(self.style == ButtonStyle::Primary || self.strong, |b| b.font_weight(FontWeight::MEDIUM))
            .when_some(bg, |b, bg| b.bg(bg))
            .when_some(border, |b, edge| b.border_1().border_color(edge))
            .when(self.disabled, |b| b.opacity(OFF));
        if !inert {
            // A press answers at once, one step past the hover: GPUI draws no transform on a
            // div, so the step is in the fill rather than a scale.
            el = el.cursor_pointer().hover(move |s| s.bg(hover_bg)).active(move |s| s.bg(pressed(hover_bg)));
        }
        let spin_over_label = self.loading && self.icon.is_none();
        if spin_over_label {
            el = el.relative().text_color(gpui::transparent_black()).child(
                div().absolute().inset_0().flex().items_center().justify_center().child(if self.small {
                    spinner_small(fg).into_any_element()
                } else {
                    spinner(fg).into_any_element()
                }),
            );
        }
        let sz = if self.small { icon::SIZE_SM } else { icon::SIZE };
        let icon = self.icon.map(|i| match self.swap {
            _ if self.loading => swirl(fg, sz).into_any_element(),
            Some((from, tick)) => icon_swap(i, from, tick, fg, sz).into_any_element(),
            None => icon::draw(i, fg).size(px(sz)).flex_none().into_any_element(),
        });
        // Where room is kept its icon goes with the words, in the middle of that.
        let (icon, inner) = if held { (None, icon) } else { (icon, None) };
        el = el.children(icon);
        if held {
            let beside = inner.is_some();
            let line = || div().flex().items_center().gap_1p5().when(clipped, |d| d.max_w_full());
            let cut = |words| match clipped {
                true => div().min_w_0().overflow_hidden().text_ellipsis().child(words).into_any_element(),
                false => SharedString::into_any_element(words),
            };
            let bold = |words| {
                let icon = beside.then(|| div().w(px(sz)).flex_none());
                line().h_0().invisible().font_weight(FontWeight::MEDIUM).children(icon).child(cut(words))
            };
            let own = bold(self.label.clone());
            let says =
                line().debug_selector(|| format!("says {name}")).children(inner).child(cut(self.label));
            let all =
                div().when(clipped, |d| d.min_w_0()).flex().flex_col().items_center().child(says).child(own);
            el = el.child(all.children(self.room_for.into_iter().map(bold)));
        } else if clipped {
            el = el.child(div().min_w_0().overflow_hidden().text_ellipsis().child(self.label));
        } else if self.struck && !self.label.is_empty() {
            el = el.child(div().line_through().child(self.label));
        } else if !self.label.is_empty() {
            el = el.child(self.label);
        }
        if let Some(i) = self.trailing {
            el = el.child(icon::draw(i, fg).size(px(sz)).flex_none());
        }
        if let Some(keys) = self.kbd {
            let lit = self.style == ButtonStyle::Primary && !off;
            let chip_fg = if lit { t.text_on_accent } else { t.text_muted };
            let chip = kbd_chip(keys, chip_fg, chip_fg.opacity(0.12));
            el = el.child(chip.when(self.kbd_hidden, |chip| chip.invisible()));
        }
        if let Some(text) = tooltip {
            el = el.tip(Tip::of(text).keys(self.shortcut));
        }
        // glyph: the corner of `rounded_md`.
        let ring = KeyRing::around(t.border_focused, edge, 6.);
        let control = Control::new(el, ring).named(gpui::Role::Button, a11y_name).off(inert);
        let control = if answers { control.answers(self.answers) } else { control };
        let control = match self.raises {
            true => control.raises(edge, t.text),
            false => control,
        };
        control
            .sends(self.sends)
            .when_some(self.unfolds, |control, open| control.expanded(open))
            .when_some(self.focus, |control, keys| control.focus(&keys))
            .when_some(self.only_if, |control, meant| control.only_if(meant))
            .when_some(self.on_click, |control, does| control.on_click(does))
    }
}

/// Which row the keys are on, laid over it so nothing in it moves.
pub fn key_ring(t: &Theme) -> Div {
    div().absolute().inset_0().border_1().border_color(t.border_focused)
}

/// What is no button and is pressed as a whole all the same, as a tick box and a row that opens something are.
pub fn control(t: &Theme, el: Stateful<Div>) -> Control {
    // glyph: the corner of `rounded_md`.
    Control::new(el, KeyRing::within(t.border_focused, 6.))
}

/// The same for a row whose words start and end at its very edges.
pub fn control_row(t: &Theme, el: Stateful<Div>) -> Control {
    // glyph: the corner of `rounded_md`.
    Control::new(el, KeyRing::beside(t.border_focused, 6.))
}

/// A few buttons joined in one outline, parted by a line: a press on one answers for them together.
pub fn segments(t: &Theme, of: Vec<Button>) -> Div {
    let joined = div().relative().flex().flex_none().items_center();
    // The outline lies under its segments, so the one that is on closes over it.
    let joined = joined.child(div().absolute().inset_0().rounded_md().border_1().border_color(t.border));
    of.into_iter().enumerate().fold(joined, |joined, (ix, one)| {
        joined
            .when(ix > 0, |d| {
                // glyph: as tall as the words beside it.
                d.child(div().w(px(1.)).h(px(12.)).bg(t.border))
            })
            .child(one.style(ButtonStyle::Segment))
    })
}

/// What a tooltip says: its words, the keys that do the same, and more lines under them.
#[derive(Clone)]
pub struct Tip {
    text: SharedString,
    keys: Option<SharedString>,
    rows: Vec<SharedString>,
    beside: bool,
}

impl Tip {
    pub fn of(text: impl Into<SharedString>) -> Self {
        Self { text: text.into(), keys: None, rows: Vec::new(), beside: false }
    }

    pub fn keys(self, keys: Option<impl Into<SharedString>>) -> Self {
        Self { keys: keys.map(Into::into), ..self }
    }

    pub fn rows(self, rows: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        Self { rows: rows.into_iter().map(Into::into).collect(), ..self }
    }

    /// Beside what it names, which is too high for it to stand over.
    pub fn beside(self) -> Self {
        Self { beside: true, ..self }
    }
}

impl From<&'static str> for Tip {
    fn from(text: &'static str) -> Self {
        Tip::of(text)
    }
}

impl From<String> for Tip {
    fn from(text: String) -> Self {
        Tip::of(text)
    }
}

impl From<SharedString> for Tip {
    fn from(text: SharedString) -> Self {
        Tip::of(text)
    }
}

pub trait Tips: StatefulInteractiveElement + ParentElement {
    fn tip(self, tip: impl Into<Tip>) -> Self {
        self.tip_where(tip, false)
    }

    /// `stood_on`: the keyboard stands on this one, and what it has shows with no pointer.
    fn tip_where(self, tip: impl Into<Tip>, stood_on: bool) -> Self {
        let tip = tip.into();
        hover::tip_where(self, tip.beside, stood_on, move |window, _| {
            let t = *Theme::of(window);
            (tip_ground(&t), tip_words(window, &tip))
        })
    }

    /// The whole of `text`, which is all this says, while it is cut short.
    fn tip_when_cut(self, text: impl Into<SharedString>) -> Self {
        let tip = Tip::of(text);
        hover::tip_when_cut(self, tip.text.clone(), move |window, _| {
            let t = *Theme::of(window);
            (tip_ground(&t), tip_words(window, &tip))
        })
    }
}

impl<E: StatefulInteractiveElement + ParentElement> Tips for E {}

/// Its corners are rounded less than a card's, as it is one line high.
pub fn tip_ground(t: &Theme) -> Div {
    raised(t).rounded_md()
}

const KBD_H: f32 = 16.;

fn kbd_chip(keys: SharedString, fg: Hsla, bg: Hsla) -> Div {
    let keys = keys.split_whitespace().map(crate::keys::pretty).collect::<Vec<_>>().join(" ");
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(KBD_H))
        .min_w(px(KBD_H))
        .px_1()
        .rounded_sm()
        .bg(bg)
        .type_size(Size::Meta)
        .line_height(px(KBD_H))
        .text_color(fg)
        .child(keys)
}

pub fn kbd(t: &Theme, keys: impl Into<SharedString>) -> Div {
    kbd_chip(keys.into(), t.text_muted, t.element_hover)
}

const TOOLTIP_W: f32 = 320.;

pub fn tip_words(window: &mut Window, Tip { text, keys, rows, .. }: &Tip) -> Div {
    let t = *Theme::of(window);
    // Text wraps only inside a definite width, and a `max_w` alone lets a sentence run past the box. So it is
    // given one: its widest line as shaped (the head with its chip, every row), at most `TOOLTIP_W`.
    let measure = |text: &SharedString| -> f32 {
        // `shape_line` takes one line and panics on more, and a tooltip may hold several.
        text.lines()
            .map(|line| {
                let run = gpui::TextRun {
                    len: line.len(),
                    font: crate::theme::font(SANS),
                    color: t.text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped =
                    window.text_system().shape_line(line.to_string().into(), px(FONT_SM), &[run], None);
                f32::from(shaped.width)
            })
            .fold(0., f32::max)
    };
    let pretty: Option<SharedString> = keys
        .as_ref()
        .map(|k| k.split_whitespace().map(crate::keys::pretty).collect::<Vec<_>>().join(" ").into());
    // scale: the chip's px_1 either side, and the gap_2 before it.
    let chip = pretty.as_ref().map(|k| (measure(k) + 4. + 4.).max(KBD_H) + 8.);
    let head = measure(text) + chip.unwrap_or(0.);
    let widest = rows.iter().map(&measure).fold(head, f32::max);
    // scale: px_2 either side; +1 so a line shaped at exactly the width does not wrap on rounding.
    let width = (widest + 16. + 1.).min(TOOLTIP_W);
    div()
        .font_family(SANS)
        .flex()
        .flex_col()
        .w(px(width))
        .overflow_hidden()
        .px_2()
        .py_1()
        .typeset(&t, Role::Small)
        .child(
            div()
                .flex()
                .w_full()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(text.clone()))
                .children(keys.clone().map(|k| kbd(&t, k))),
        )
        .children(rows.iter().map(|row| div().w_full().text_color(t.text_muted).child(row.clone())))
}

#[derive(IntoElement)]
pub struct Pill {
    text: SharedString,
    tone: Tone,
    dot: bool,
    outlined: bool,
    icon: Option<Icon>,
    tooltip: Option<SharedString>,
    max_w: Option<f32>,
    read: bool,
}

pub fn pill(text: impl Into<SharedString>, tone: Tone) -> Pill {
    Pill {
        text: text.into(),
        tone,
        dot: true,
        outlined: false,
        icon: None,
        tooltip: None,
        max_w: None,
        read: false,
    }
}

impl Pill {
    /// It says what a person copies: an error, a branch.
    pub fn read(mut self) -> Self {
        self.read = true;
        self
    }

    pub fn no_dot(mut self) -> Self {
        self.dot = false;
        self
    }

    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self.dot = false;
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    pub fn max_w(mut self, w: f32) -> Self {
        self.max_w = Some(w);
        self
    }

    pub fn outlined(mut self) -> Self {
        self.outlined = true;
        self
    }
}

impl RenderOnce for Pill {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = Theme::of(window);
        let fg = self.tone.color(t);
        let words = match self.read {
            true => select::read(self.text.clone()).pressed().beside().into_any_element(),
            false => select::label(self.text.clone()).into_any_element(),
        };
        let lead = match self.icon {
            Some(i) => Some(icon::draw(i, fg).size(px(icon::SIZE_SM)).flex_none().into_any_element()),
            None => self.dot.then(|| dot(fg).into_any_element()),
        };
        let stands = if self.outlined { mark::Stands::Edged } else { mark::Stands::On(self.tone.tint(t)) };
        let el = mark::pill(fg, stands, self.max_w, lead, words).type_size(Size::Meta);
        let tooltip = self.tooltip.or_else(|| self.max_w.map(|_| self.text.clone()));
        match tooltip {
            Some(tip_text) => {
                el.id(ElementId::Name(format!("pill-{}", self.text).into())).tip(tip_text).into_any_element()
            }
            None => el.into_any_element(),
        }
    }
}

pub fn spinner(color: Hsla) -> impl IntoElement {
    swirl(color, icon::SIZE)
}

pub fn spinner_small(color: Hsla) -> impl IntoElement {
    swirl(color, icon::SIZE_SM)
}

const SWIRL_TURN: f32 = 2.;
const SWIRL_DASH: f32 = 1.5;
const SWIRL_LOOP: f32 = 6.;

fn swirl(color: Hsla, size: f32) -> impl IntoElement {
    looping();
    div().flex_none().size(px(size)).child(
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| paint_swirl(bounds, clock() % SWIRL_LOOP, color, window),
        )
        .size_full(),
    )
}

/// What runs, beside an icon that stays itself: three quarters of a ring, always as long.
pub fn turning_arc(color: Hsla, size: f32, still: bool) -> impl IntoElement {
    if !still {
        looping();
    }
    div().flex_none().size(px(size)).child(
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let turn = if still { 0. } else { (clock() / ARC_TURN).fract() };
                let ring = Ring::new(bounds, turn * std::f32::consts::TAU, size * 0.2);
                ring.arc(0., 0.75 * std::f32::consts::TAU, color, window);
            },
        )
        .size_full(),
    )
}

const ARC_TURN: f32 = 1.4;

pub const TICK: Duration = Duration::from_millis(33);

static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);
static LOOPING: AtomicBool = AtomicBool::new(false);

fn clock() -> f32 {
    static HELD: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    match HELD.get_or_init(|| std::env::var("MURDOCK_CLOCK").ok().and_then(|v| v.parse().ok())) {
        Some(s) => *s,
        None => EPOCH.elapsed().as_secs_f32(),
    }
}

pub(crate) fn looping() {
    LOOPING.store(true, Ordering::Relaxed);
}

pub fn take_looping() -> bool {
    LOOPING.swap(false, Ordering::Relaxed)
}

fn swirl_dash(t: f32) -> (f32, f32, f32) {
    const KEYS: [(f32, f32, f32); 3] = [(1., 800., 0.), (400., 400., 200.), (800., 1., 800.)];
    let u = t / SWIRL_DASH;
    let f = u.fract();
    let f = if (u as u32) % 2 == 1 { 1. - f } else { f };
    let (a, b, k) = if f < 0.5 { (KEYS[0], KEYS[1], f * 2.) } else { (KEYS[1], KEYS[2], f * 2. - 1.) };
    let k = gpui::ease_in_out(k);
    let at = |x: f32, y: f32| x + (y - x) * k;
    (at(a.0, b.0), at(a.1, b.1), at(a.2, b.2))
}

const SWIRL_RADIUS: f32 = 200.;
const SWIRL_CIRCUMFERENCE: f32 = std::f32::consts::TAU * SWIRL_RADIUS;

fn swirl_arcs(dash: f32, gap: f32, offset: f32) -> Vec<(f32, f32)> {
    let period = dash + gap;
    let mut arcs = Vec::new();
    let mut start = -offset.rem_euclid(period);
    while start < SWIRL_CIRCUMFERENCE {
        let (from, to) = (start.max(0.), (start + dash).min(SWIRL_CIRCUMFERENCE));
        if to > from {
            arcs.push((from, to));
        }
        start += period;
    }
    arcs
}

/// A ring turned by `turn`, and parts of it painted with round ends.
pub(crate) struct Ring {
    center: Point<Pixels>,
    r: f32,
    turn: f32,
    stroke: f32,
}

impl Ring {
    pub(crate) fn new(bounds: gpui::Bounds<Pixels>, turn: f32, stroke: f32) -> Ring {
        let side = f32::from(bounds.size.width.min(bounds.size.height));
        Ring { center: bounds.center(), r: (side - stroke) / 2., turn, stroke }
    }

    pub(crate) fn arc(&self, from: f32, to: f32, color: Hsla, window: &mut Window) {
        let Ring { center, r, turn, stroke } = *self;
        let at = |along: f32| {
            let a = turn + along;
            Point::new(center.x + px(r * a.cos()), center.y + px(r * a.sin()))
        };
        let steps = (((to - from) * r).ceil() as usize).max(1);
        // One path with its ends: dots laid on them showed twice in a colour that is seen through.
        let round = StrokeOptions { line_width: stroke, line_cap: LineCap::Round, ..Default::default() };
        let mut path = gpui::PathBuilder::default().with_style(PathStyle::Stroke(round));
        path.move_to(at(from));
        for i in 1..=steps {
            path.line_to(at(from + (to - from) * i as f32 / steps as f32));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
}

fn paint_swirl(bounds: gpui::Bounds<Pixels>, t: f32, color: Hsla, window: &mut Window) {
    let side = f32::from(bounds.size.width.min(bounds.size.height));
    let r = side * 0.4;
    let turn = (t / SWIRL_TURN).fract() * std::f32::consts::TAU;
    let ring = Ring { center: bounds.center(), r, turn, stroke: r / 4. };
    let (dash, gap, offset) = swirl_dash(t);
    for (from, to) in swirl_arcs(dash, gap, offset) {
        ring.arc(from / SWIRL_RADIUS, to / SWIRL_RADIUS, color, window);
    }
}

const SHIMMER_BAND: f32 = 0.22;
const SHIMMER_SPACE_W: f32 = 3.;

fn between(a: Hsla, b: Hsla, level: f32) -> Hsla {
    let at = |x: f32, y: f32| x + (y - x) * level;
    Hsla { h: at(a.h, b.h), s: at(a.s, b.s), l: at(a.l, b.l), a: at(a.a, b.a) }
}

pub fn shimmer(text: impl Into<SharedString>, base: Hsla, lit: Hsla) -> impl IntoElement {
    let text: SharedString = text.into();
    let n = text.chars().count().max(1) as f32;
    let delta = (clock() / 1.5).fract();
    let mut row = div().flex().flex_row().whitespace_nowrap().text_color(base);
    for (i, ch) in text.chars().enumerate() {
        let phase = i as f32 / n;
        row = row.child(
            div().min_w(px(SHIMMER_SPACE_W)).child(SharedString::from(ch.to_string())).text_color({
                let along = (delta - phase).rem_euclid(1.);
                let level = if along < SHIMMER_BAND { 1. - along / SHIMMER_BAND } else { 0. };
                between(base, lit, level)
            }),
        );
    }
    looping();
    row
}

pub fn waiting_dots() -> usize {
    looping();
    ((clock() / 0.4) as usize) % 4
}

const SKELETON_SWEEP: f32 = 1.2;
const SKELETON_REST: f32 = 0.6;
const SKELETON_BAND: f32 = 0.45;

pub fn skeleton_block_at(t: &Theme, site: &'static str) -> Div {
    looping();
    crate::frames::skeleton(site);
    let u = clock() % (SKELETON_SWEEP + SKELETON_REST);
    let lead = if u < SKELETON_SWEEP {
        gpui::ease_in_out(u / SKELETON_SWEEP) * (1. + SKELETON_BAND) - SKELETON_BAND
    } else {
        2.
    };
    let lit = t.skeleton();
    // tone: the sweep's clear end.
    let clear = t.text.opacity(0.);
    let half = SKELETON_BAND / 2.;
    let wash = |from: Hsla, to: Hsla| {
        gpui::linear_gradient(
            90.,
            gpui::LinearColorStop { color: from, percentage: 0. },
            gpui::LinearColorStop { color: to, percentage: 1. },
        )
    };
    div()
        .relative()
        .overflow_hidden()
        .rounded_md()
        .bg(t.skeleton())
        .child(
            div().absolute().top_0().bottom_0().left(relative(lead)).w(relative(half)).bg(wash(clear, lit)),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(lead + half))
                .w(relative(half))
                .bg(wash(lit, clear)),
        )
}

pub fn skeleton_row_at(t: &Theme, row_h: f32, site: &'static str) -> impl IntoElement {
    div().h(px(row_h)).px_2().py_1().child(skeleton_block_at(t, site).size_full())
}

/// From nothing at the top into `ground` at the foot.
pub fn fading(ground: Hsla) -> gpui::Background {
    gpui::linear_gradient(
        180.,
        gpui::linear_color_stop(ground.opacity(0.), 0.),
        gpui::linear_color_stop(ground, 1.),
    )
}

/// The foot of a text that goes on: its last `line` and a half fade into the `ground` it stands on.
pub fn fade(ground: Hsla, line: gpui::Pixels) -> Div {
    div().absolute().left_0().right_0().bottom_0().h(line * 1.5).bg(fading(ground))
}

/// The top of what is scrolled under the strip, on the same `ground`: no letter is cut through in the open.
pub fn fade_top(ground: Hsla, h: f32) -> Div {
    let into = gpui::linear_gradient(
        180.,
        gpui::linear_color_stop(ground, 0.),
        gpui::linear_color_stop(ground.opacity(0.), 1.),
    );
    div().absolute().left_0().right_0().top_0().h(px(h)).bg(into)
}

pub const HOLD_BACK: Duration = Duration::from_millis(300);

pub fn held_back(id: impl Into<ElementId>, el: Div) -> impl IntoElement {
    el.with_animation(id.into(), Animation::new(HOLD_BACK), |el, d| el.opacity(if d < 1. { 0. } else { 1. }))
}

pub fn skeleton_list(t: &Theme, rows: usize, row_h: f32, site: &'static str) -> impl IntoElement {
    let mut col = div().flex().flex_col().w_full();
    for _ in 0..rows {
        col = col.child(skeleton_row_at(t, row_h, site));
    }
    col
}

pub fn empty_state(
    t: &Theme,
    words: impl Into<SharedString>,
    body: Option<SharedString>,
    actions: impl IntoIterator<Item = Button>,
) -> Div {
    let title = div().type_size(Size::Title).font_weight(FontWeight::MEDIUM).text_color(t.text);
    let body = body.map(|b| div().typeset(t, Role::BodyMuted).child(select::label(b)).into_any_element());
    let actions = actions.into_iter().map(IntoElement::into_any_element).collect();
    mark::empty(title.child(select::label(words)), body, actions)
}

pub fn error_state(
    t: &Theme,
    what: &str,
    msg: &str,
    actions: Vec<Button>,
    sel: Option<&Selection>,
    on: &crate::app::Handler<select::Drag>,
) -> AnyElement {
    let within = select::Within { column: select::column::ERROR, sel, on };
    let mut lines = select::ground(crate::scroll::y(div().id("error")), within.column, on)
        .flex()
        .flex_col()
        .gap_0p5()
        .p_3()
        .max_h(px(240.))
        .font_family(mono())
        .type_size(Size::Meta)
        .rounded_md()
        .border_1()
        .border_color(t.border_variant);
    for (i, line) in msg.lines().enumerate() {
        let colour = if line.starts_with("── ") { t.text_placeholder } else { t.text_muted };
        lines = lines
            .child(select::prose(t, within, At::new(1, i, 0), line.to_string()).w_full().text_color(colour));
    }
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(crate::icon::draw(crate::icon::Icon::Failed, t.error).size(px(crate::icon::SIZE_SM)))
                .child(
                    select::prose(t, within, At::new(0, 0, 0), what.to_string())
                        .typeset(t, Role::Body)
                        .font_weight(FontWeight::MEDIUM),
                ),
        )
        .when(!actions.is_empty(), |d| d.child(div().flex().gap_2().children(actions)))
        .child(lines)
        .into_any_element()
}

/// The edge is all there is of an empty box: it is held to the floor of what has to be seen.
pub(crate) fn box_edge(t: &Theme, on: bool) -> Hsla {
    if on { t.accent } else { t.text_placeholder }
}

pub fn checkbox(t: &Theme, on: bool) -> Div {
    div()
        .w(px(14.))
        .h(px(14.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .border_1()
        .border_color(box_edge(t, on))
        .when(on, |d| d.bg(t.accent).child(div().w(px(6.)).h(px(6.)).rounded_sm().bg(t.text_on_accent)))
}

pub fn labeled_checkbox(
    t: &Theme,
    id: impl Into<ElementId>,
    on: bool,
    label: impl Into<SharedString>,
) -> Control {
    let label = label.into();
    let el = div().id(id).flex().items_center().gap_2().typeset(t, Role::SmallMuted);
    tick_box(t, el.hover(|s| s.text_color(t.text)), on, label.clone()).child(div().min_w_0().child(label))
}

/// `el` with a tick box first in it, pressed as a whole.
pub fn tick_box(t: &Theme, el: Stateful<Div>, on: bool, name: impl Into<SharedString>) -> Control {
    let name = name.into();
    let el = el.role(gpui::Role::CheckBox).aria_label(name.clone()).aria_toggled(on.into());
    control(t, el.cursor_pointer().child(checkbox(t, on))).named(gpui::Role::CheckBox, Some(name))
}

/// `card` in the middle of the dimmed window, for `Main` to draw as one of its layers.
pub fn modal(t: &Theme, card: impl Styled + IntoElement + 'static, layer: usize) -> Modal {
    over_page(t, card, t.elevated, layer)
}

/// The same for what is shown large, on the page's ground: `card` is made of `large_card`.
pub fn modal_large(t: &Theme, card: Stateful<Div>, layer: usize) -> Modal {
    over_page(t, card, t.background, layer)
}

fn over_page(t: &Theme, card: impl Styled + IntoElement + 'static, ground: Hsla, layer: usize) -> Modal {
    let ink = t.text;
    Modal::new(layer, gpui::black().opacity(0.35), card, move || popup::ground(ground, ink))
}

pub fn large_card(t: &Theme) -> Div {
    popup::ground(t.background, t.text).occlude()
}

pub fn modal_card(t: &Theme) -> Div {
    raised(t).occlude().p_5()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DialogWidth {
    Narrow,
    Medium,
    Wide,
}

impl DialogWidth {
    pub fn px(self) -> f32 {
        match self {
            DialogWidth::Narrow => 440., // grid: the confirm width every ask shares
            DialogWidth::Medium => 640., // grid: a plan's rows with their notes
            DialogWidth::Wide => 920.,   // grid: a 420 px checklist beside a picture of the stack
        }
    }
}

pub struct Dialog {
    width: DialogWidth,
    id: &'static str,
    title: Option<AnyElement>,
    about: Option<AnyElement>,
    scroll: Option<gpui::ScrollHandle>,
    body: Vec<AnyElement>,
    lead: Vec<AnyElement>,
    why: Option<AnyElement>,
    actions: Vec<AnyElement>,
    high: Option<f32>,
    warns: Option<AnyElement>,
}

/// What a dialog says over its body: words are read, and so can be selected.
pub struct Says(AnyElement);

macro_rules! says {
    ($draws:expr; $($of:ty),*) => {
        $(impl From<$of> for Says {
            fn from(of: $of) -> Self {
                Says($draws(of).into_any_element())
            }
        })*
    };
}

says!(select::read; &'static str, String, SharedString);
says!(std::convert::identity; AnyElement, Div, Stateful<Div>);

pub fn dialog(id: &'static str, width: DialogWidth) -> Dialog {
    Dialog {
        width,
        id,
        title: None,
        about: None,
        scroll: None,
        body: Vec::new(),
        lead: Vec::new(),
        why: None,
        actions: Vec::new(),
        high: None,
        warns: None,
    }
}

impl gpui::prelude::FluentBuilder for Dialog {}

impl Dialog {
    /// How far down the body is, for keys that scroll it.
    pub fn scrolls(mut self, by: &gpui::ScrollHandle) -> Self {
        self.scroll = Some(by.clone());
        self
    }

    pub fn title(mut self, title: impl Into<Says>) -> Self {
        self.title = Some(title.into().0);
        self
    }

    pub fn about(mut self, about: impl Into<Says>) -> Self {
        self.about = Some(about.into().0);
        self
    }

    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.body.push(el.into_any_element());
        self
    }

    pub fn children(mut self, els: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.body.extend(els.into_iter().map(IntoElement::into_any_element));
        self
    }

    pub fn lead(mut self, el: impl IntoElement) -> Self {
        self.lead.push(el.into_any_element());
        self
    }

    pub fn leads(mut self, els: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.lead.extend(els.into_iter().map(IntoElement::into_any_element));
        self
    }

    /// Why the main button is off, beside it: the foot never scrolls away. It has its two lines also with nothing
    /// to say, so no button moves as a reason comes or goes; only one that needs a third line makes it taller.
    pub fn why(mut self, why: Option<(String, Hsla)>) -> Self {
        // grid: a line of the small size.
        let line = px(crate::theme::FONT_SM * 1.5);
        let says = why.map(|(says, ink)| div().text_color(ink).child(select::read(says)));
        let slot = div().type_size(crate::typo::Size::Small).line_height(line).min_h(line * 2.);
        self.why = Some(slot.flex().flex_col().justify_center().children(says).into_any_element());
        self
    }

    /// As high as this from its first frame, or as the window has room for. What comes later scrolls in its body, and its
    /// buttons stay where they were: a third line beside them, and what it warns of, take from the body.
    pub fn high(mut self, px: f32) -> Self {
        self.high = Some(px);
        self
    }

    /// Over the buttons, where it does not scroll away.
    pub fn warns(mut self, el: Option<impl IntoElement>) -> Self {
        self.warns = el.map(IntoElement::into_any_element);
        self
    }

    pub fn action(mut self, el: impl IntoElement) -> Self {
        self.actions.push(el.into_any_element());
        self
    }

    pub fn actions(mut self, els: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.actions.extend(els.into_iter().map(IntoElement::into_any_element));
        self
    }

    pub fn draw(self, t: &Theme) -> Div {
        let width = self.width.px();
        modal_card(t)
            .w(px(width))
            .max_w(gpui::relative(0.95))
            .max_h(gpui::relative(0.85))
            .when_some(self.high, |card, high| card.h(px(high)))
            .flex()
            .flex_col()
            .gap_4()
            .typeset(t, Role::Body)
            .children(self.parts(t, false))
    }

    pub fn page(self, t: &Theme) -> Div {
        let width = self.width.px();
        div()
            .w(px(width))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_5()
            .typeset(t, Role::Body)
            .children(self.parts(t, true))
    }

    fn parts(self, t: &Theme, page: bool) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let read = murdock_kit::text::Page::new(select::column::card(self.id));
        if self.title.is_some() || self.about.is_some() {
            let head = div()
                .flex()
                .flex_col()
                .gap_1()
                .flex_none()
                .children(self.title.map(|title| {
                    div()
                        .typeset(t, Role::Heading)
                        .when(page, |d| d.type_size(crate::typo::Size::Title))
                        .child(title)
                }))
                .children(self.about.map(|a| div().typeset(t, Role::SmallMuted).child(a)));
            out.push(select::piece(&read, head).into_any_element());
        }
        let body = crate::scroll::y(div().id(SharedString::from(format!("{}-body", self.id))));
        let body = match &self.scroll {
            Some(by) => body.track(by),
            None => body,
        };
        let body = body
            .flex()
            .flex_col()
            .gap_3()
            .when(page, |d| d.flex_initial())
            .when(!page, |d| d.flex_1())
            .min_h_0()
            .children(self.body);
        out.push(select::piece(&read, body).into_any_element());
        out.extend(self.warns.map(|el| div().flex_none().child(el).into_any_element()));
        let held = self.high.is_some();
        // grid: two lines of the small size.
        let foot = px(crate::theme::FONT_SM * 3.);
        let actions = match held {
            true => {
                let row = div().flex().flex_none().items_center().gap_2().h(foot).children(self.actions);
                vec![row.into_any_element()]
            }
            false => self.actions,
        };
        if !self.lead.is_empty() || !actions.is_empty() {
            let lead = match self.why {
                Some(why) => {
                    div().flex_1().min_w_0().flex().flex_col().gap_1().child(why).children(self.lead)
                }
                None => {
                    let lead = div().flex_1().min_w_0().flex().items_center().gap_2();
                    lead.when(held, |lead| lead.h(foot)).children(self.lead)
                }
            };
            out.push(
                read.reads(
                    div()
                        .flex()
                        .flex_none()
                        .when(!held, |foot| foot.items_center())
                        .when(held, |foot| foot.items_end())
                        .gap_2()
                        .pt_4()
                        .border_t_1()
                        .border_color(t.border)
                        .child(lead)
                        .children(actions),
                )
                .into_any_element(),
            );
        }
        out
    }
}

/// What everything raised stands on: menus, cards, tooltips, notices. No other place draws a shadow of its own.
pub fn raised(t: &Theme) -> Div {
    popup::ground(t.elevated, t.text)
}

pub fn muted(t: &Theme, text: impl Into<SharedString>) -> Div {
    div().typeset(t, Role::BodyMuted).child(select::read(text))
}

pub fn lit(t: &Theme, text: impl Into<SharedString>, on: &[std::ops::Range<usize>]) -> gpui::StyledText {
    let style = gpui::HighlightStyle { color: Some(t.text_accent), ..Default::default() };
    gpui::StyledText::new(text).with_highlights(on.iter().map(|r| (r.clone(), style)))
}

pub fn search_field(t: &Theme, focused: bool, input: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .h(px(24.))
        .px_1p5()
        .rounded_md()
        .border_1()
        .border_color(if focused { t.border_focused } else { t.border })
        .child(icon::draw(Icon::Search, t.text_muted).size(px(icon::SIZE_SM)).flex_none())
        .child(div().flex_1().min_w_0().type_size(Size::Meta).child(input))
}

/// A label when it is given words. What a person copies is given as `select::read`.
pub fn meta(t: &Theme, says: impl IntoElement) -> Div {
    div().typeset(t, Role::Meta).whitespace_nowrap().child(says)
}

/// What stands before an item of a list: `step` wide, or more where the list's widest number, of `digits`, asks for
/// it. A number ends `gap` before the text whatever its own width.
pub fn list_mark(t: &Theme, says: impl Into<SharedString>, digits: usize, step: f32, gap: f32) -> Div {
    let says = says.into();
    let slot = list_slot(digits, step, gap).text_color(t.text_muted);
    if digits == 0 {
        return slot.child(says);
    }
    let name = says.clone();
    let number =
        div().debug_selector(move || format!("mark {name}")).absolute().top_0().right(px(gap)).child(says);
    slot.child(number)
}

/// The room `list_mark` takes, with nothing in it: an item under a number begins after that number's.
pub fn list_slot(digits: usize, step: f32, gap: f32) -> Div {
    let slot = div().flex_shrink_0().whitespace_nowrap();
    if digits == 0 {
        return slot.w(px(step));
    }
    // Not drawn: it holds the place the list's widest number takes.
    let widest = div().invisible().child(format!("{}.", "0".repeat(digits)));
    slot.relative().min_w(px(step)).pr(px(gap)).child(widest)
}

pub fn meta_clipped(t: &Theme, id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(id)
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .typeset(t, Role::Meta)
        .whitespace_nowrap()
        .tip(text.clone())
        .child(select::read(text).pressed())
}

pub fn list_row(t: &Theme, id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    let hover = row_hover(t, selected);
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(ROW_H))
        .px_3()
        .gap_2()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, select::keep_off)
        .when(selected, |d| d.bg(t.ghost_selected))
        .hover(move |s| s.bg(hover))
}

/// What is on a raised card. Where the window has no room for all of `body` it scrolls, unless it is `min_h_0` and
/// has parts of its own that do.
fn fits(id: &'static str, body: impl IntoElement) -> Div {
    let el = div().id(id).debug_selector(move || format!("{id} scrolls"));
    let body = crate::scroll::y(el).flex().flex_col().min_h_0().child(body);
    div().debug_selector(move || id.into()).child(body)
}

/// A card that comes with the pointer or by a press, at what it belongs to or `at` a place of its own.
pub fn hover_card(
    t: &Theme,
    hover: &murdock_kit::hover::Hover,
    at: Option<popup::Spot>,
    id: &'static str,
    body: impl IntoElement,
) -> AnyElement {
    hover.hang_at(at, raised(t), fits(id, body))
}

/// A card that a press anywhere else closes.
pub fn popover(t: &Theme, card: &Popup, body: Div) -> AnyElement {
    let body = select::page(select::column::card("popover"), body);
    card.hang(raised(t), fits("popover", body).typeset(t, Role::Small))
}

pub fn picture(size: f32, path: &Arc<Path>, fallback: impl Fn() -> AnyElement + 'static) -> AnyElement {
    still(path.clone())
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .rounded_sm()
        .object_fit(ObjectFit::Cover)
        .with_fallback(fallback)
        .into_any_element()
}

const PICTURE_MAX_W: f32 = 520.;
const HIDPI_SHOT_W: u32 = 1600;
const PICTURE_MAX_H: f32 = 380.;
/// A chart is read, not looked at: made as low as a screenshot, its text would be too small.
const CHART_MAX_H: f32 = 900.;

/// The picture at `url`, or the chart's at its address in `diagram::kept`.
pub fn hosted_picture(t: &Theme, url: &str, room: Option<u32>) -> Option<AnyElement> {
    let ground = if t.background.l < 0.5 { Ground::Dark } else { Ground::Light };
    sized_picture(&picture_key(url, ground), room, || picture_file(url, ground))
}

/// Of a picture that is not here yet nothing says how large it is. Most are screenshots, wider than high, so what is
/// under one moves least from the height of such a one.
const COMING_H: f32 = PICTURE_MAX_W * 9. / 16.;

/// A recording of a comment is as wide as a picture of one, in a frame of one shape: nothing moves once it is read.
pub fn film_frame(el: impl IntoElement) -> Div {
    div().w(px(PICTURE_MAX_W)).max_w_full().child(el)
}

pub fn film_height(room: u32) -> f32 {
    COMING_H * shrunk(PICTURE_MAX_W, room)
}

/// The room a picture of a comment takes until it is read, and none for one that will not come.
pub fn coming_picture(t: &Theme, url: &str, room: Option<u32>) -> Option<AnyElement> {
    let h = coming_height(url, room.unwrap_or(u32::MAX))?;
    let frame = div().w(px(h * 16. / 9.)).max_w_full().rounded_md().bg(t.skeleton());
    Some(if room.is_some() { frame.h(px(h)) } else { frame.aspect_ratio(16. / 9.) }.into_any_element())
}

pub fn coming_height(url: &str, room: u32) -> Option<f32> {
    murdock_core::artifact_files::coming(url).then(|| film_height(room))
}

/// The same as large as it is asked to be, and never larger than it would be unasked.
pub fn asked_picture(t: &Theme, url: &str, asked: crate::markdown::Asked) -> Option<AnyElement> {
    use crate::markdown::Asked;
    let ground = if t.background.l < 0.5 { Ground::Dark } else { Ground::Light };
    let (path, w, h) = picture_size(&picture_key(url, ground), || picture_file(url, ground))?;
    let frame = match asked {
        Asked::Wide(wide) => div().w(px((wide as f32).min(w))).max_w_full(),
        Asked::High(high) => div().w(px((w * high as f32 / h).min(w))).max_w_full(),
        Asked::Part(part) => div().w(gpui::relative(part as f32 / 100.)).max_w(px(w)),
    };
    let picture = img(path).size_full().object_fit(ObjectFit::Contain);
    Some(frame.aspect_ratio(w / h).child(picture).into_any_element())
}

fn picture_key(url: &str, ground: Ground) -> String {
    match url.starts_with(kept::ADDRESS) && ground == Ground::Dark {
        true => format!("{url} dark"),
        false => url.to_string(),
    }
}

fn picture_file(url: &str, ground: Ground) -> Option<PathBuf> {
    match url.starts_with(kept::ADDRESS) {
        true => kept::at(url, kept::Place::Comment, ground),
        false => murdock_core::artifact_files::cached(url),
    }
}

pub fn local_picture(path: &Path) -> Option<AnyElement> {
    let key = path.to_string_lossy().to_string();
    sized_picture(&key, None, || Some(path.to_path_buf()))
}

fn sized_picture(key: &str, room: Option<u32>, find: impl FnOnce() -> Option<PathBuf>) -> Option<AnyElement> {
    let (path, w, h) = picture_size(key, find)?;
    let picture = img(path).size_full().rounded_md().object_fit(ObjectFit::Contain);
    let frame = match room {
        Some(room) => div().w(px(w * shrunk(w, room))).h(px(h * shrunk(w, room))),
        None => div().w(px(w)).max_w_full().aspect_ratio(w / h),
    };
    Some(frame.child(picture).into_any_element())
}

fn shrunk(w: f32, room: u32) -> f32 {
    (room as f32 / w).min(1.)
}

pub fn picture_height(url: &str, room: u32) -> Option<f32> {
    // A chart is as large on either ground.
    picture_size(url, || picture_file(url, Ground::Light)).map(|(_, w, h)| h * shrunk(w, room))
}

fn picture_size(key: &str, find: impl FnOnce() -> Option<PathBuf>) -> Option<(Arc<Path>, f32, f32)> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    type Sized = (Arc<Path>, f32, f32);
    thread_local! {
        static SEEN: RefCell<HashMap<String, Sized>> = RefCell::new(HashMap::new());
    }
    SEEN.with(|seen| {
        if let Some(hit) = seen.borrow().get(key) {
            return Some(hit.clone());
        }
        let path = find()?;
        let (w, h) = murdock_core::artifact_files::picture_size(&path)?;
        let chart = key.starts_with(kept::ADDRESS);
        let scale = if chart || w >= HIDPI_SHOT_W { 0.5 } else { 1.0 };
        let most = if chart { CHART_MAX_H } else { PICTURE_MAX_H };
        let (w, h) = (w as f32 * scale, h as f32 * scale);
        let fit = (PICTURE_MAX_W / w).min(most / h).min(1.0);
        let hit = (Arc::<Path>::from(path), w * fit, h * fit);
        seen.borrow_mut().insert(key.to_string(), hit.clone());
        Some(hit)
    })
}

pub fn face_of(url: Option<&str>) -> Option<Arc<Path>> {
    url.and_then(murdock_core::forge::avatar::cached).map(Arc::from)
}

pub fn avatar(t: &Theme, name: &str, size: f32, picture: Option<&Arc<Path>>) -> AnyElement {
    let Some(path) = picture else { return initials(t, name, size).into_any_element() };
    let (theme, name) = (*t, name.to_string());
    still(path.clone())
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        // An image is painted with the style's corner radii, so this rounds the picture
        // itself — `overflow_hidden` would not, a content mask being a rectangle.
        .rounded_full()
        .object_fit(ObjectFit::Cover)
        .with_fallback(move || initials(&theme, &name, size).into_any_element())
        .into_any_element()
}

/// A colour for each person, read on its own disc on every sheet a face stands on, and never one that
/// could be taken for the theme's red or green, which say how a pull request stands.
fn person_ink(t: &Theme, name: &str) -> Hsla {
    use crate::theme::contrast::{WCAG_AA, apart, over, ratio};
    // Blue, cyan, violet, orange, pink.
    const HUES: [f32; 5] = [215., 190., 262., 30., 315.];
    let dark = t.background.l < 0.5;
    let light = |step: u8| if dark { 0.68 + 0.02 * step as f32 } else { 0.4 - 0.02 * step as f32 };
    let reads = |ink: &Hsla| {
        [t.background, t.surface, t.elevated].into_iter().all(|sheet| {
            let disc = over(disc(*ink), sheet.into());
            ratio(over(*ink, disc), disc) >= WCAG_AA
        })
    };
    let inks = HUES.into_iter().filter_map(|hue| {
        let ink = (0..16).map(|step| gpui::hsla(hue / 360., 0.8, light(step), 1.)).find(reads)?;
        [t.error, t.success].iter().all(|state| apart(ink.into(), (*state).into()) >= NO_STATE).then_some(ink)
    });
    let inks: Vec<Hsla> = inks.collect();
    let nth = name.bytes().map(|b| b as usize).sum::<usize>();
    inks.get(nth % inks.len().max(1)).copied().unwrap_or(t.text_muted)
}

/// How far a person's colour keeps from a state's, as `contrast::apart` measures it.
const NO_STATE: f32 = 0.1;

/// What a person's initial stands on.
fn disc(ink: Hsla) -> Hsla {
    // tone: the tint of a badge.
    ink.opacity(0.18)
}

fn initials(t: &Theme, name: &str, size: f32) -> Div {
    let initial = name.chars().find(|c| c.is_alphanumeric()).unwrap_or('?').to_uppercase().to_string();
    let hue = person_ink(t, name);
    div()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(disc(hue))
        // glyph: an initial sized to its circle.
        .text_size(px(size * 0.62))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(hue)
        .child(initial)
}

pub fn repo_mark(name: &str, pic: Option<&Arc<Path>>, size: f32) -> AnyElement {
    let hue = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 360;
    let initial = name.chars().find(|c| c.is_alphanumeric()).unwrap_or('?').to_uppercase().to_string();
    let tile = move || {
        div()
            .size(px(size))
            .flex_none()
            .rounded(px(3.))
            .bg(gpui::hsla(hue as f32 / 360., 0.45, 0.42, 1.))
            // glyph: the mark's letter, sized to its tile.
            .text_size(px(size * 0.62))
            .line_height(px(size))
            .text_center()
            // glyph: the mark's letter, white on its hue; bold so it holds at 9 px.
            .font_weight(FontWeight::BOLD)
            .text_color(gpui::white())
            .child(initial.clone())
            .into_any_element()
    };
    match pic {
        Some(path) => picture(size, path, tile),
        None => tile(),
    }
}

#[cfg(test)]
mod chosen {
    use super::*;

    #[test]
    fn a_chosen_tab_says_so_though_it_is_drawn_without_a_fill() {
        assert!(button("tab", "Merged").strong(true).says_chosen());
        assert!(button("on", "Mine").selected(true).says_chosen());
        assert!(!button("off", "Mine").strong(false).says_chosen());
    }
}

#[cfg(test)]
mod people {
    use super::*;
    use crate::theme::{
        THEMES,
        contrast::{WCAG_AA, apart, over, ratio},
    };

    #[test]
    fn a_persons_colour_reads_and_is_none_that_says_how_a_pull_request_stands() {
        for named in THEMES.iter() {
            let t = named.palette;
            let mut seen: Vec<Hsla> = Vec::new();
            // One name for each of the colours there are, and more.
            for name in ["a", "b", "c", "d", "e", "f", "g"] {
                let ink = person_ink(t, name);
                if !seen.contains(&ink) {
                    seen.push(ink);
                }
                for (on, sheet) in
                    [("background", t.background), ("surface", t.surface), ("elevated", t.elevated)]
                {
                    let disc = over(disc(ink), sheet.into());
                    let reads = ratio(over(ink, disc), disc);
                    assert!(reads >= WCAG_AA, "{} {name} on {on}: {reads:.2}", named.id);
                }
                for (state, colour) in [("error", t.error), ("success", t.success)] {
                    let far = apart(ink.into(), colour.into());
                    assert!(far >= NO_STATE, "{} {name}: {far:.3} from {state}", named.id);
                }
            }
            assert!(seen.len() >= 3, "{}: people share {} colours", named.id, seen.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swirl_goes_from_a_dot_to_two_arcs_to_nearly_the_whole_circle_and_back() {
        let dots = swirl_arcs(1., 800., 0.);
        assert_eq!(dots, vec![(0., 1.), (801., 802.)]);

        let (dash, gap, offset) = swirl_dash(SWIRL_DASH / 2.);
        assert_eq!((dash, gap, offset), (400., 400., 200.));
        let arcs = swirl_arcs(dash, gap, offset);
        assert_eq!(arcs.len(), 2);
        assert_eq!(arcs[0], (0., 200.));

        let (dash, gap, _) = swirl_dash(SWIRL_DASH);
        assert_eq!((dash, gap), (800., 1.));
        let drawn: f32 = swirl_arcs(dash, gap, 800.).iter().map(|(a, b)| b - a).sum();
        assert!(drawn > SWIRL_CIRCUMFERENCE - 3.);

        assert_eq!(swirl_dash(2. * SWIRL_DASH), swirl_dash(0.));
    }
}

thread_local! {
    /// The text a [`copy_button`] copied last, and when: what turns that button to Copied.
    static COPIED: Cell<Option<(u64, Instant)>> = const { Cell::new(None) };
}

/// How long a copy button says Copied.
const COPIED_FOR: Duration = Duration::from_secs(2);

fn copied_key(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The one button that copies a prompt for a person's agent: it puts `text` on the clipboard and
/// says Copied for a moment, with the text on its tooltip. Every copy of the same text says so.
pub fn copy_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    text: impl Into<SharedString>,
) -> Button {
    let text: SharedString = text.into();
    let key = copied_key(&text);
    let copied = COPIED.with(|c| c.get()).is_some_and(|(k, at)| k == key && at.elapsed() < COPIED_FOR);
    let label: SharedString = if copied { "Copied".into() } else { label.into() };
    button(id, label)
        .small()
        .outlined()
        .icon(if copied { Icon::Check } else { Icon::Copy })
        .tooltip(text.clone())
        .on_click(move |_, window, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_string()));
            COPIED.with(|c| c.set(Some((key, Instant::now()))));
            window.refresh();
            let handle = window.window_handle();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(COPIED_FOR).await;
                let _ = handle.update(cx, |_, window, _| window.refresh());
            })
            .detach();
        })
}
