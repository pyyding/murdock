mod about;
mod bring;
mod components;
mod description;
mod menus;
mod merge;
mod reports;
mod review;
pub(in crate::app) mod rows;
mod states;
mod tooltips;

use crate::{theme::Theme, ui::button};
use gpui::{
    App, Bounds, Context, IntoElement, Render, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};

pub(crate) struct Lab {
    context: menus::Raised,
    stack_help: crate::hover::Hover,
}

impl Lab {
    fn new() -> Lab {
        Lab { context: Default::default(), stack_help: crate::hover::Hover::soon() }
    }
}

impl Render for Lab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *Theme::of(window);
        murdock_kit::edge::new_frame();
        let root =
            div().size_full().flex().bg(t.background).text_color(t.text).font_family(crate::theme::SANS);
        match scene().as_str() {
            "about" => root.child(about::scene(&t)),
            "components" => root.child(components::scene(&t)),
            "states" => root.child(states::scene(&t)),
            "merge" => root.child(merge::scene(&t)),
            "stackhelp" => root.items_center().justify_center().child(
                div()
                    .flex()
                    .w(px(280.))
                    .child(super::stackhelp::offer(
                        murdock_core::forge::ProviderKind::Bitbucket,
                        &self.stack_help,
                        &t,
                        cx,
                    ))
                    .child(button("setup", "Set up").small()),
            ),
            "review" => root.child(review::scene(&t)),
            "menus" => root.child(crate::scroll::watch()).child(menus::scene(self, &t, window, cx)),
            "reports" => root.child(reports::scene(&t)),
            "tooltips" => root.child(tooltips::scene(&t, window, cx)),
            "description" => root.child(description::scene(&t, window, cx)),
            at if at.starts_with("bring") => root.child(bring::scene(at, &t)),
            "" | "rows" => root.child(rows::scene(&t)),
            other => root.items_center().justify_center().child(format!("There is no scene {other}")),
        }
    }
}

fn scene() -> String {
    std::env::args().nth(2).or_else(|| std::env::var("MURDOCK_LAB").ok()).unwrap_or_default()
}

pub(crate) fn open(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some(format!("{}-lab", crate::instance::app_id())),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("{} lab", crate::instance::title()).into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        |_, cx| cx.new(|_| Lab::new()),
    );
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    cx.spawn(async move |cx| {
        opened.await.expect("open the lab window");
        cx.update(|cx| cx.activate(true));
    })
    .detach();
}
