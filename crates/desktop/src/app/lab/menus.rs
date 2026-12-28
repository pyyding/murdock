use gpui::{AnyElement, Context, Div, ParentElement, Styled, Window, div, point, prelude::*, px};

use super::Lab;
use crate::{
    icon::Icon,
    menu::{self, Item, Menu, Shown},
    theme::Theme,
    ui::meta,
};

/// One that was raised by a right click, which hears the pointer and the keys.
#[derive(Default)]
pub(super) struct Raised(Shown<Vec<(Option<Icon>, &'static str)>>);

const CONTEXT: [(Option<Icon>, &str); 3] =
    [(Some(Icon::Copy), "Copy branch name"), (None, "Copy link"), (Some(Icon::Push), "Force push")];

/// One that stands in the scene.
fn card(t: &Theme, items: Div) -> AnyElement {
    crate::ui::raised(t).child(items).into_any_element()
}

fn split(t: &Theme) -> AnyElement {
    let way = |id, name, lit| menu::row(t, id, Some(menu::mark(t, Icon::Push)), name, lit);
    let items =
        menu::body(t).child(way("a", "Force push", false)).child(way("b", "Force push the stack (3)", true));
    card(t, items)
}

fn text(t: &Theme) -> AnyElement {
    let row = |name, key: &'static str, lit, on| menu::keyed(t, name, name, key.into(), lit, on);
    let items = menu::body(t)
        .child(row("Cut", "Ctrl+X", false, false))
        .child(row("Copy", "Ctrl+C", false, false))
        .child(row("Paste", "Ctrl+V", true, true))
        .child(row("Select all", "Ctrl+A", false, true));
    card(t, items)
}

fn searched(t: &Theme) -> AnyElement {
    let repo = |id, name: &'static str, lit| {
        let mark = crate::ui::repo_mark(name, None, crate::icon::SIZE_SM);
        menu::row(t, id, Some(mark), name, lit)
    };
    let all = menu::row(t, "all", Some(menu::mark(t, Icon::Stacks)), "All repositories", false);
    let items = menu::body(t)
        .w(px(260.))
        .child(menu::search(t, div().text_color(t.text_placeholder).child("Find a repository")))
        .child(all.child(menu::tick(t, true)))
        .child(repo("r1", "billing-api", true))
        .child(repo("r2", "ledger", false))
        .child(repo("r3", "web-console", false));
    card(t, items)
}

pub(super) fn scene(lab: &mut Lab, t: &Theme, window: &mut Window, cx: &mut Context<Lab>) -> Div {
    let shown = &mut lab.context.0;
    if !shown.is_up() {
        // grid: under its own name, left of the others.
        let menu = Menu::open(point(px(32.), px(60.)).into(), window, cx, |_, _, _| {});
        menu.lists(CONTEXT.iter().map(|(_, name)| Item::new(*name)).collect());
        shown.open(menu, CONTEXT.to_vec(), cx);
    }
    let raised = shown.drawn(cx).map(|(menu, items)| {
        let rows = items.iter().enumerate().map(|(ix, (icon, name))| {
            let mark = icon.map_or_else(menu::no_mark, |icon| menu::mark(t, icon));
            menu.item(ix, menu::row(t, ix, Some(mark), *name, menu.lit() == Some(ix)))
        });
        menu::hung(t, menu, menu::body(t).child(menu::rows(menu).children(rows)))
    });
    let cell =
        |name: &'static str, el: AnyElement| div().flex().flex_col().gap_2().child(meta(t, name)).child(el);
    div()
        .flex()
        .gap_8()
        .p_8()
        .items_start()
        .child(cell("Right click", div().w(px(menu::MIN_W)).into_any_element()))
        .child(cell("Push ▾", split(t)))
        .child(cell("A text field's own", text(t)))
        .child(cell("Repositories", searched(t)))
        .children(raised)
}
