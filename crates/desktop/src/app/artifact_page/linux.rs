//! Linux: the page is drawn off screen by a program of its own with the system's WPE WebKit, and shown
//! inside the panel (`drawn`). Where the system has none, one too old or one that does not work, it runs in
//! a window of its own (`helper`), and the panel says what would bring it inside.

use std::rc::Rc;
use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};
use gpui::{AnyElement, App, AppContext as _, Entity, IntoElement as _, Pixels, Window};
use murdock_page_lines::{Size, fitting};

use super::drawn::{Drawn, Line};
use super::helper::{Helper, beside_the_app};
use super::program::{New, NotHere, Program};
use super::setup::ENGINE;
use super::{READY_WITHIN, give_up_the_card};
use crate::app::detail::artifacts::Zoom;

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
        stop: &AtomicBool,
    ) -> Result<Launched> {
        let side = |p: Pixels| f32::from(p).floor().max(1.) as u32;
        let (w, h) = (side(size.width), side(size.height));
        let size = Size { w, h, scale: fitting(w, h, scale as f64) };
        let (new, started) = match beside_the_app("page-inline") {
            Some(program) => {
                let new = New { program, title, html, remote, card, size };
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
        Ok(Launched::Apart(Helper::start(&new.0, &new.1, remote, stop)?, why))
    }

    /// Whether a page would run inside the panel: an empty one is started, all the way to its first frame. On
    /// the processor, which a page falls back to.
    pub(super) fn would_run() -> Result<(), NotHere> {
        let program = beside_the_app("page-inline").ok_or_else(|| NotHere::Broken(NO_PROGRAM.into()))?;
        let size = Size { w: 64, h: 64, scale: 1. };
        let new =
            New { program, title: String::new(), html: String::new(), remote: false, card: false, size };
        Program::start(&new, READY_WITHIN, &AtomicBool::new(false)).map(drop)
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

    /// WPE WebKit has no event for two fingers and no call that magnifies a page.
    pub(in crate::app) fn zooms(&self) -> bool {
        false
    }

    pub(in crate::app) fn zoom(&self, _to: Zoom) {}

    /// What the panel says while it runs: what is enforced, no more.
    pub(in crate::app) fn runs(&self, remote: bool) -> String {
        match self {
            Page::Inside { .. } if remote => "The page runs with what other sites serve it.".into(),
            Page::Inside { .. } => "The page runs with other sites kept out.".into(),
            Page::Apart { window, why } => format!("{} {why}", window.runs(remote)),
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

impl Drop for Page {
    fn drop(&mut self) {
        if let Page::Inside { line, .. } = self {
            line.close();
        }
    }
}
