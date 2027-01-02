//! Linux: the page is drawn off screen by a program of its own with the system's WPE WebKit, and shown
//! inside the panel (`drawn`). Where the system has none, one too old or one that does not work, it runs in
//! a window of its own (`helper`), and the panel says what would bring it inside.

use std::rc::Rc;
use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, AsyncApp, Entity, IntoElement as _, Pixels, Window,
};
use image::RgbaImage;
use murdock_page_lines::{Size, fitting};

use super::drawn::{Drawn, Line};
use super::helper::{Helper, beside_the_app};
use super::program::{New, NotHere, Program, may_be_the_cards};
use super::setup::ENGINE;
use super::still::{self, Draw};
use super::{READY_WITHIN, give_up_the_card};
use crate::app::detail::artifacts::Zoom;
use crate::off::Off as _;

const NO_PROGRAM: &str = "its program is not installed beside the app";

/// A running page. Dropped, it is stopped.
pub(in crate::app) enum Page {
    Inside {
        view: Entity<Drawn>,
        line: Rc<Line>,
    },
    /// And why it is not inside.
    Apart {
        window: Helper,
        why: String,
    },
}

/// A page that runs and is not in the window yet.
pub(in crate::app) enum Launched {
    Inside(Box<Program>, Size),
    Apart(Helper, String),
}

impl Page {
    pub(in crate::app) const STARTING: &str = "Starting the page…";

    /// Start the page's program and wait until its engine works, or the window of its own is there. Not on
    /// the window's thread. `size` and `scale` are about what the page will have.
    pub(in crate::app) fn launch(
        title: String,
        html: String,
        remote: bool,
        card: bool,
        (size, scale): (gpui::Size<Pixels>, f32),
        dark: bool,
        stop: &AtomicBool,
    ) -> Result<Launched> {
        let side = |p: Pixels| f32::from(p).floor().max(1.) as u32;
        let (w, h) = (side(size.width), side(size.height));
        let size = Size { w, h, scale: fitting(w, h, scale as f64) };
        let (new, started) = match beside_the_app("page-inline") {
            Some(program) => {
                let new = New { program, title, html, remote, card, size, dark };
                let started = Program::start(&new, READY_WITHIN, stop);
                if started.as_ref().is_ok_and(|p| card && !p.card) {
                    give_up_the_card();
                }
                ((new.title, new.html), started)
            }
            None => ((title, html), Err(NotHere::Broken(NO_PROGRAM.into()))),
        };
        let (log, why) = match started {
            Ok(program) => return Ok(Launched::Inside(Box::new(program), size)),
            Err(NotHere::Closed) => bail!("closed before it started"),
            Err(NotHere::Missing(why)) => (why, format!("WPE WebKit {ENGINE} or later would show it here.")),
            Err(NotHere::TooOld(v)) => {
                (format!("WPE WebKit {v} is too old"), format!("WPE WebKit {v} is too old to show it here."))
            }
            Err(NotHere::Broken(why)) => (why.clone(), format!("It cannot be shown here: {why}.")),
        };
        tracing::warn!(target: "murdock::ui", "artifact page gets a window of its own: {log}");
        Ok(Launched::Apart(Helper::start(&new.0, &new.1, remote, dark, stop)?, why))
    }

    /// Whether a page would run inside the panel: an empty one is started, all the way to its first frame. On
    /// the processor, which a page falls back to.
    pub(super) fn would_run() -> Result<(), NotHere> {
        let program = beside_the_app("page-inline").ok_or_else(|| NotHere::Broken(NO_PROGRAM.into()))?;
        let size = Size { w: 64, h: 64, scale: 1. };
        let (title, html) = (String::new(), String::new());
        let new = New { program, title, html, remote: false, card: false, size, dark: false };
        Program::start(&new, READY_WITHIN, &AtomicBool::new(false)).map(drop)
    }

    /// A picture of the page for its tile, drawn by the program that draws it in the panel.
    pub(in crate::app) async fn still(
        draw: Draw,
        card: bool,
        _window: AnyWindowHandle,
        cx: &mut AsyncApp,
    ) -> Result<RgbaImage, String> {
        cx.background_executor().off(move || still_of(&draw, card)).await
    }

    /// Put the page in `window`.
    pub(in crate::app) fn open(it: Launched, window: &mut Window, cx: &mut App) -> Result<Page> {
        Ok(match it {
            Launched::Apart(window, why) => Page::Apart { window, why },
            Launched::Inside(program, size) => {
                let line = Rc::new(Line::default());
                let view = cx.new(|cx| Drawn::new(*program, size, line.clone(), window, cx));
                Page::Inside { view, line }
            }
        })
    }

    /// The page itself, where it runs inside the panel.
    pub(in crate::app) fn inside(&self) -> Option<AnyElement> {
        match self {
            Page::Inside { view, .. } => Some(view.clone().into_any_element()),
            Page::Apart { .. } => None,
        }
    }

    /// Whether the panel shows it now.
    pub(in crate::app) fn show(&self, on: bool, cx: &mut App) {
        if let Page::Inside { view, .. } = self {
            view.update(cx, |d: &mut Drawn, _| d.show(on));
        }
    }

    /// Tell it whether the window is dark now, which a page may ask.
    pub(in crate::app) fn look(&mut self, dark: bool, cx: &mut App) {
        match self {
            Page::Inside { view, .. } => view.read(cx).look(dark),
            Page::Apart { window, .. } => window.look(dark),
        }
    }

    /// WPE WebKit has no event for two fingers and no call that magnifies a page.
    pub(in crate::app) fn zooms(&self) -> bool {
        false
    }

    pub(in crate::app) fn zoom(&self, _to: Zoom) {}

    /// What the panel says while it runs: what is enforced, no more. Nothing where other sites are kept out of a
    /// page in the panel.
    pub(in crate::app) fn runs(&self, remote: bool) -> Option<String> {
        match self {
            Page::Inside { .. } => remote.then(|| "The page runs with what other sites serve it.".into()),
            Page::Apart { window, why } => Some(format!("{} {why}", window.runs(remote))),
        }
    }

    /// Whether the page has the keyboard: then only Escape is Murdock's.
    pub(in crate::app) fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        matches!(self, Page::Inside { view, .. } if view.read(cx).focus.is_focused(window))
    }

    /// Whether the page is there to see. The one apart says ready only once it is.
    pub(in crate::app) fn shows(&self) -> bool {
        match self {
            Page::Inside { line, .. } => line.shows(),
            Page::Apart { .. } => true,
        }
    }

    /// Whether it stopped with the graphics card, for a reason that may be the card's.
    pub(in crate::app) fn card_lost(&self) -> bool {
        matches!(self, Page::Inside { line, .. } if line.card_lost())
    }

    /// Why the running page stopped, once it has.
    pub(in crate::app) fn news(&mut self) -> Option<String> {
        match self {
            Page::Inside { line, .. } => line.news(),
            Page::Apart { window, .. } => window.news(),
        }
    }
}

fn still_of(draw: &Draw, card: bool) -> Result<RgbaImage, String> {
    let program = beside_the_app("page-inline").ok_or_else(|| NO_PROGRAM.to_string())?;
    let size = Size { w: still::W, h: still::H, scale: 1. };
    let (title, html) = (String::new(), draw.html.clone());
    let mut new = New { program, title, html, remote: false, card, size, dark: draw.dark };
    let drawn = |new: &New| {
        let program = Program::start(new, READY_WITHIN, &AtomicBool::new(false))
            .map_err(|e| (format!("{e:?}"), false))?;
        if new.card && !program.card {
            give_up_the_card();
        }
        program.stands_still().map_err(|why| {
            let the_cards = program.card && may_be_the_cards(&why);
            (why, the_cards)
        })
    };
    match drawn(&new) {
        Err((_, true)) => {}
        done => return done.map_err(|(why, _)| why),
    }
    new.card = false;
    let without = drawn(&new).map_err(|(why, _)| why)?;
    // Nobody opened this page, so the card is at fault only where the page does well without it.
    give_up_the_card();
    Ok(without)
}

impl Drop for Page {
    fn drop(&mut self) {
        if let Page::Inside { line, .. } = self {
            line.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::program::write::write_program;
    use super::super::{PageRun, Shown};
    use super::*;

    /// A page is told of each theme's look, as it starts and when it changes, once.
    #[gpui::test]
    fn a_page_is_told_the_look_of_the_theme(cx: &mut gpui::TestAppContext) {
        let _turn = crate::theme::tests::TURN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (program, heard) = (dir.path().join("page"), dir.path().join("heard"));
        let script = format!("#!/bin/sh\necho '{{\"Ready\":\"x\"}}'\nexec cat > '{}'\n", heard.display());
        write_program(&program, &script);
        let cx = cx.add_empty_window();
        let mut looks = Vec::new();
        for first in ["paper", "github-dark"] {
            crate::theme::pick(first);
            let dark = cx.update(|window, _| crate::theme::dark(window));
            let size = Size { w: 10, h: 10, scale: 1. };
            let (program, title, html) = (program.clone(), "t".into(), "<p>hi</p>".into());
            let new = New { program, title, html, remote: false, card: false, size, dark };
            let started = Program::start(&new, READY_WITHIN, &AtomicBool::new(false)).unwrap();
            let launched = Launched::Inside(Box::new(started), size);
            let page = cx.update(|window, cx| Page::open(launched, window, cx)).unwrap();
            let mut run = PageRun::new(0, false).0;
            (run.shown, run.dark) = (Shown::Running(page), dark);
            looks.clear();
            looks.push(dark);
            for theme in crate::theme::THEMES.iter() {
                crate::theme::pick(theme.id);
                cx.update(|window, cx| run.look(crate::theme::dark(window), cx));
                assert_eq!(theme.dark, theme.palette.background.l < 0.5, "{}", theme.id);
                looks.push(theme.dark);
            }
            looks.dedup();
            let told = || -> Vec<bool> {
                let said = std::fs::read_to_string(&heard).unwrap_or_default();
                let said = said.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok());
                said.filter_map(|l| l.get("dark").or(l.get("Dark"))?.as_bool()).collect()
            };
            let since = std::time::Instant::now();
            while told().len() < looks.len() && since.elapsed() < READY_WITHIN {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(told(), looks, "from {first}");
        }
        crate::theme::pick("paper");
    }
}
