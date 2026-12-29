//! The screens that bring a person's accounts and settings over from their other computer.

use crate::icon::{self, Icon};
use crate::select;
use crate::settings::widgets;
use crate::theme::Theme;
use crate::typo::{Role, Typeset};
use crate::ui::{Button, Control, Dialog, DialogWidth, button, control, dialog, empty_state, spinner_small};
use gpui::prelude::*;
use gpui::{App, ClickEvent, Div, FontWeight, SharedString, Stateful, Window, div, px};
use murdock_core::brand::NAME;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Act {
    Look,
    Ask(usize),
    Back,
    Folder,
    Open,
    Send,
    Refuse,
    Take,
    Again,
}

pub(in crate::app) type Press = Rc<dyn Fn(Act, &mut Window, &mut App)>;

fn on(press: &Press, act: Act) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let press = press.clone();
    move |_, window, cx| press(act, window, cx)
}

pub(in crate::app) struct Computer {
    pub name: SharedString,
    /// What it runs, and why it cannot be asked.
    pub system: SharedString,
    /// Whether the app answers there.
    pub open: bool,
}

/// Why no computer is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Missing {
    NoTailscale,
    TailscaleOff,
    Tagged,
    NobodyAnswers,
}

/// One line of what goes over, came over or stays.
pub(in crate::app) struct Line {
    pub what: SharedString,
    pub about: SharedString,
}

/// A folder on this computer, and how many clones of what came over are in it.
pub(in crate::app) struct Place {
    pub folder: SharedString,
    pub clones: SharedString,
}

fn page(id: &'static str) -> Dialog {
    dialog(id, DialogWidth::Medium)
}

fn back(press: &Press) -> Button {
    button("bring-back", "Back").small().on_click(on(press, Act::Back))
}

/// The row over the hosts in the first step of the first run.
pub(in crate::app) fn way_in(t: &Theme, press: &Press) -> Control {
    let name = "Bring it over from another computer";
    let row = row(
        t,
        "bring-way-in",
        Icon::Laptop,
        name,
        format!("Use {NAME} there already? Your accounts, repositories and settings come along"),
    )
    .rounded_lg()
    .border_1()
    .border_color(t.border)
    .cursor_pointer()
    .hover(|d| d.bg(t.ghost_hover))
    .child(icon::draw(Icon::ChevronRight, t.text_muted));
    control(t, row).named(gpui::Role::Button, Some(name.into())).on_click(on(press, Act::Look))
}

fn row(
    t: &Theme,
    id: impl Into<gpui::ElementId>,
    mark: Icon,
    name: impl IntoElement,
    about: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .child(icon::draw(mark, t.text_muted))
        .child(widgets::titled(t, name, about).flex_1().min_w_0())
}

pub(in crate::app) fn computers(t: &Theme, all: &[Computer], press: &Press) -> Div {
    let rows = all.iter().enumerate().map(|(ix, c)| {
        let ink = if c.open { t.text } else { t.text_muted };
        let name = div().text_color(ink).child(select::label(c.name.clone()));
        let row = row(t, ("bring-computer", ix), Icon::Laptop, name, c.system.clone());
        match c.open {
            false => row.into_any_element(),
            true => {
                let row = row
                    .cursor_pointer()
                    .hover(|d| d.bg(t.ghost_hover))
                    .child(icon::draw(Icon::ChevronRight, t.text_muted));
                control(t, row)
                    .named(gpui::Role::Button, Some(c.name.clone()))
                    .on_click(on(press, Act::Ask(ix)))
                    .into_any_element()
            }
        }
    });
    page("bring-computers")
        .title("Which computer?")
        .about("Your own computers on Tailscale. Pick one, then say yes on it.")
        .child(rows.fold(widgets::card(), |card, row| card.row(row)).draw(t))
        .lead(back(press))
        .action(button("bring-again", "Look again").small().outlined().on_click(on(press, Act::Look)))
        .page(t)
}

pub(in crate::app) fn none(t: &Theme, why: Missing, press: &Press) -> Div {
    let (title, about) = match why {
        Missing::NoTailscale => (
            "Tailscale is not on this computer",
            "Your computers find each other over it. Install it here and sign in as on the other one.".into(),
        ),
        Missing::TailscaleOff => (
            "Tailscale is off on this computer",
            "Your computers find each other over it. Turn it on here, signed in as on the other one.".into(),
        ),
        Missing::Tagged => (
            "Tailscale does not say whose this computer is",
            "It has a tag there, and a tagged computer is nobody's own. Sign in to Tailscale here as yourself."
                .into(),
        ),
        Missing::NobodyAnswers => (
            "No other computer of yours answers",
            format!("Open {NAME} on the one you use now, with Tailscale on."),
        ),
    };
    let again = button("bring-again", "Look again").primary().on_click(on(press, Act::Look));
    page("bring-none").child(empty_state(t, title, Some(about.into()), [again])).lead(back(press)).page(t)
}

/// The number both screens show, in the digits of the widest size there is.
fn number(t: &Theme, digits: &str) -> Div {
    let (a, b) = digits.split_at(digits.len() / 2);
    div()
        .flex()
        .justify_center()
        .gap_4()
        .py_4()
        .font_family(crate::theme::mono())
        .text_size(px(48.)) // scale: read from one screen to the other
        .line_height(px(56.)) // scale: the digits' own line
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text)
        .child(select::label(a.to_string()))
        .child(select::label(b.to_string()))
}

pub(in crate::app) fn waiting(t: &Theme, on_it: &str, digits: &str, press: &Press) -> Div {
    let waits = div()
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .typeset(t, Role::SmallMuted)
        .child(spinner_small(t.text_muted))
        .child(select::label(format!("Waiting for {on_it}")));
    page("bring-waiting")
        .title(format!("Say yes on {on_it}"))
        .about("It shows this number too. Nothing leaves it before you say yes there.")
        .child(number(t, digits))
        .child(waits)
        .action(button("bring-cancel", "Cancel").small().outlined().on_click(on(press, Act::Back)))
        .page(t)
}

fn lines(t: &Theme, of: &[Line]) -> Div {
    let line = |l: &Line| {
        div()
            .flex()
            .gap_4()
            .typeset(t, Role::Small)
            .child(
                div().w(px(LINE_W)).flex_none().text_color(t.text_muted).child(select::label(l.what.clone())),
            )
            .child(div().flex_1().min_w_0().child(select::read(l.about.clone())))
    };
    div().flex().flex_col().gap_2().children(of.iter().map(line))
}

const LINE_W: f32 = 104.; // grid: "Repositories", with room for a longer word

/// What the other computer asks, over whatever its window shows.
pub(in crate::app) fn ask(t: &Theme, from: &str, digits: &str, goes: &[Line], press: &Press) -> Div {
    dialog("bring-ask", DialogWidth::Narrow)
        .title(format!("Send your setup to {from}?"))
        .about("Only if you just asked for it there, and it shows this number.")
        .child(number(t, digits))
        .child(lines(t, goes))
        .child(
            div().typeset(t, Role::SmallMuted).child(select::read("This once. Folders and code stay here.")),
        )
        .action(
            button("bring-refuse", "Don't send")
                .small()
                .outlined()
                .answers()
                .on_click(on(press, Act::Refuse)),
        )
        .action(button("bring-send", "Send").small().primary().on_click(on(press, Act::Send)))
        .draw(t)
}

/// What it would do here, where something is set up already or what came runs commands.
pub(in crate::app) fn already(
    t: &Theme,
    from: &str,
    [runs, adds, changes, stays]: &[Vec<Line>; 4],
    set_up: bool,
    in_a_file: bool,
    press: &Press,
) -> Div {
    let part = |title: &'static str, of: &[Line]| {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pb_3()
            .child(div().typeset(t, Role::Label).child(select::label(title)))
            .child(lines(t, of))
    };
    let not_saved = format!("What {from} sent is not saved yet.");
    let (title, about, take) = match set_up {
        true => (
            "This computer is set up already",
            format!("{not_saved} No account here is replaced."),
            "Add and change",
        ),
        false => (
            "Commands came along",
            format!("{not_saved} Go on only if you know each command under “Runs commands”."),
            "Save it all",
        ),
    };
    page("bring-already")
        .title(title)
        .about(about)
        .when(!runs.is_empty(), |d| d.child(part("Runs commands", runs)))
        .when(!adds.is_empty(), |d| d.child(part("Added", adds)))
        .when(!changes.is_empty(), |d| d.child(part("Changed", changes)))
        .when(!stays.is_empty(), |d| d.child(part("Stays as it is", stays)))
        .when(in_a_file, |d| d.child(div().typeset(t, Role::SmallMuted).child(select::read(IN_A_FILE))))
        .action(button("bring-leave", "Leave it as it is").small().outlined().on_click(on(press, Act::Back)))
        .action(button("bring-take", take).small().primary().kbd("enter").on_click(on(press, Act::Take)))
        .page(t)
}

const IN_A_FILE: &str =
    "Without a system keychain, the tokens are kept in a file here that only you can read.";

pub(in crate::app) fn no_store(t: &Theme, from: &str, press: &Press) -> Div {
    page("bring-no-store")
        .title("This computer has no place for secrets")
        .about(format!("What {from} sent is not saved yet."))
        .child(select::read(IN_A_FILE))
        .action(button("bring-leave", "Leave it as it is").small().outlined().on_click(on(press, Act::Back)))
        .action(button("bring-take", "Keep them in a file").small().primary().on_click(on(press, Act::Take)))
        .page(t)
}

pub(in crate::app) fn busy(t: &Theme, says: &'static str, press: Option<&Press>) -> Div {
    let line = div()
        .flex()
        .items_center()
        .gap_2()
        .typeset(t, Role::BodyMuted)
        .child(spinner_small(t.text_muted))
        .child(select::label(says));
    let page = page("bring-busy").child(line);
    press.into_iter().fold(page, |page, press| page.lead(back(press))).page(t)
}

/// An ask that ended with nothing.
pub(in crate::app) fn over(t: &Theme, title: String, about: String, press: &Press) -> Div {
    let again = button("bring-ask-again", "Ask again").primary().on_click(on(press, Act::Again));
    page("bring-over").child(empty_state(t, title, Some(about.into()), [again])).lead(back(press)).page(t)
}

/// `found` is empty while nothing is found yet, and `looking` says whether more may come.
pub(in crate::app) fn done(
    t: &Theme,
    from: &str,
    came: &[Line],
    found: &[Place],
    looking: bool,
    rest: Option<SharedString>,
    press: &Press,
) -> Div {
    let place = |p: &Place| {
        div()
            .flex()
            .gap_4()
            .typeset(t, Role::Small)
            .child(
                div()
                    .w(px(LINE_W))
                    .flex_none()
                    .text_color(t.text_muted)
                    .child(select::label(p.clones.clone())),
            )
            .child(div().flex_1().min_w_0().child(select::read(p.folder.clone())))
    };
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().typeset(t, Role::Label).child(select::label("Your clones on this computer")))
        .when(looking, |d| d.child(spinner_small(t.text_muted)));
    let clones = div()
        .flex()
        .flex_col()
        .gap_2()
        .pt_4()
        .child(head)
        .children(found.iter().map(place))
        .children(rest.map(|says| div().typeset(t, Role::SmallMuted).child(select::read(says))));
    page("bring-done")
        .title("Everything is here")
        .about(format!("As on {from}. From now on each computer keeps its own settings."))
        .child(lines(t, came))
        .child(clones)
        .lead(button("bring-folder", "Look in another folder").small().on_click(on(press, Act::Folder)))
        .action(
            button("bring-open", "Show my pull requests")
                .small()
                .primary()
                .kbd("enter")
                .on_click(on(press, Act::Open)),
        )
        .page(t)
}
