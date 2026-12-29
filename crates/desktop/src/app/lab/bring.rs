//! Bringing a setup over: `bring` is the way in, `bring-…` each screen after it.

use gpui::{Div, div, prelude::*};
use murdock_core::remote::bring::Ended;
use std::rc::Rc;

use crate::app::bring::ended;
use crate::app::bring::screens::{self as bring, Computer, Line, Missing, Place, Press};
use crate::app::onboarding::frame;
use crate::theme::Theme;

const OLD: &str = "desk";
const NEW: &str = "astrid-macbook";
const NUMBER: &str = "4719";

fn line(what: &str, about: &str) -> Line {
    Line { what: what.to_string().into(), about: about.to_string().into() }
}

fn goes() -> Vec<Line> {
    vec![
        line("Accounts", "acme on Bitbucket and personal on GitHub, with their tokens"),
        line("Tracker", "acme.atlassian.net, with its token"),
        line("Repositories", "14, with their settings and order"),
        line("Settings", "Theme, shortcuts and the rest"),
    ]
}

fn came() -> Vec<Line> {
    let mut all = goes();
    all[2].about = "14, with their settings".into();
    all
}

fn found(n: usize) -> Vec<Place> {
    let all = [("7 clones", "~/acme"), ("3 clones", "Your home folder"), ("1 clone", "~/oss")];
    let place = |(clones, folder): &(&str, &str)| Place {
        clones: clones.to_string().into(),
        folder: folder.to_string().into(),
    };
    all.iter().take(n).map(place).collect()
}

pub(super) fn scene(which: &str, t: &Theme) -> Div {
    let press: Press = Rc::new(|_, _, _| {});
    let whole = |page: Div| div().size_full().child(frame(t, None, page));
    let computer = |name: &str, system: &str, open| Computer {
        name: name.to_string().into(),
        system: system.to_string().into(),
        open,
    };
    match which {
        "bring-computers" => whole(bring::computers(
            t,
            &[computer(OLD, "Linux", true), computer("studio", "macOS", true), computer("old-thinkpad", &format!("Linux · {} is not open there", murdock_core::brand::NAME), false)],
            &press,
        )),
        "bring-waiting" => whole(bring::waiting(t, OLD, NUMBER, &press)),
        "bring-ask" => div()
            .size_full()
            .relative()
            .child(super::rows::list(t, 1360.).p_5())
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::black().opacity(0.35))
                    .child(bring::ask(t, NEW, NUMBER, &goes(), &press)),
            ),
        "bring-looking" => whole(bring::done(t, OLD, &came(), &found(1), true, None, &press)),
        "bring-done" => whole(bring::done(
            t,
            OLD,
            &came(),
            &found(3),
            false,
            Some("3 repositories have no clone here. You read them from the host, and can clone one when you need it.".into()),
            &press,
        )),
        "bring-already" => whole(bring::already(
            t,
            OLD,
            &[
                vec![line("Check", "lint: `just lint {files}`")],
                vec![line("Accounts", "personal on GitHub, with its token"), line("Repositories", "9")],
                vec![line("Theme", "Paper to GitHub Dark"), line("Shortcuts", "2 of yours here are bound as on desk")],
                vec![line("Accounts", "acme on Bitbucket, with the token it has here"), line("Repositories", "5, with their settings")],
            ],
            true,
            false,
            &press,
        )),
        "bring-commands" => whole(bring::already(
            t,
            OLD,
            &[
                vec![
                    line("Pictures", "acme go up with `put-it-up --to pictures.acme.example`"),
                    line("Editor", "`hx {path}:{line}:{column}`"),
                    line("Check", "lint: `just lint {files}`"),
                ],
                came(),
                vec![],
                vec![],
            ],
            false,
            false,
            &press,
        )),
        "bring-none" => whole(bring::none(t, Missing::NobodyAnswers, &press)),
        "bring-no" => whole(over(Ended::No, t, &press)),
        "bring-nobody" => whole(over(Ended::Nobody, t, &press)),
        "bring-no-store" => whole(bring::no_store(t, OLD, &press)),
        "bring-off" => whole(bring::none(t, Missing::TailscaleOff, &press)),
        _ => whole(div().child(bring::way_in(t, &press))),
    }
}

fn over(why: Ended, t: &Theme, press: &Press) -> Div {
    let (title, about) = ended(why, OLD);
    bring::over(t, title, about, press)
}
