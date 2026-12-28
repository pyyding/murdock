use std::rc::Rc;

use gpui::{AnyElement, ClickEvent, Context, SharedString, Window, div, prelude::*};

use super::{
    Main,
    menu::{Does, Entry},
};
use crate::{
    icon::Icon,
    ui::{Button, button},
};

pub(super) type Run = Rc<dyn Fn(&mut Main, &mut Window, &mut Context<Main>)>;

#[derive(Clone)]
pub(super) struct Pick {
    pub label: SharedString,
    pub says: SharedString,
    pub icon: Icon,
    pub run: Run,
}

impl Pick {
    pub fn new(
        label: impl Into<SharedString>,
        says: impl Into<SharedString>,
        icon: Icon,
        run: impl Fn(&mut Main, &mut Window, &mut Context<Main>) + 'static,
    ) -> Pick {
        Pick { label: label.into(), says: says.into(), icon, run: Rc::new(run) }
    }

    fn entry(&self) -> Entry {
        let Pick { label, says, icon, run } = self.clone();
        Entry { label, icon: Some(icon), says: Some(says), does: Does::Run(run) }
    }
}

impl Main {
    /// `main` with the other ways to do it behind a small ▾, and what a menu has instead of them.
    pub(super) fn split(
        &self,
        key: &'static str,
        mut main: Button,
        picks: Vec<Pick>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<Entry>) {
        let ways = picks.iter().map(Pick::entry);
        let instead = main.stand().map(Entry::instead).into_iter().chain(ways).collect();
        if picks.is_empty() {
            return (main.into_any_element(), instead);
        }
        let ways = button((key, 0usize), "")
            .icon(Icon::Unfolded)
            .tooltip("Other ways, for this once")
            .pressed(busy)
            .raises()
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                let at = crate::popup::pressed(window);
                this.raise_entries(at, picks.iter().map(Pick::entry).collect(), window, cx)
            }));
        (div().flex().items_center().gap_0p5().child(main).child(ways).into_any_element(), instead)
    }
}
