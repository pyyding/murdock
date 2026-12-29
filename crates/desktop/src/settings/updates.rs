use std::sync::Arc;

use gpui::{Context, Div, Pixels, SharedString, canvas, div, point, prelude::*, px, size};

use super::{Section, Settings};
use crate::app::Main;
use crate::released;
use crate::select::{self, Said, Tie};
use crate::settings::widgets::*;
use crate::theme::*;
use crate::typo::{Role, Typeset};
use crate::ui::{Tips, button};
use crate::update::Commit;
use murdock_core::brand::{CLI, NAME};
use murdock_core::update::{News, built::VERSION, bundled};

const SHOWN: usize = 10;
const GET: &str = "What you get";

impl Settings {
    pub(super) fn updates_value(&self) -> &'static str {
        match released::updater() {
            Ok(_) if released::auto() => "automatic",
            Ok(_) => "when asked",
            Err(_) if crate::update::source().is_some() && released::from_checkout() => "checkout",
            Err(_) => "off",
        }
    }

    pub(super) fn updates_pane(&self, t: &Theme, waiting: &Arc<[Commit]>, cx: &mut Context<Main>) -> Div {
        let s = Section::Updates;
        let says = released::says();
        let checkout = crate::update::source().map(|(path, _)| path);
        let (about, button) = match (released::updater(), &checkout) {
            (Ok(_), _) => {
                let button = match says.ready {
                    true => button("updates-restart", "Restart")
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.restart_to_update(cx))),
                    false => button("updates-look", "Check now")
                        .outlined()
                        .on_click(cx.listener(|this, _, _, cx| this.check_updates_now(cx))),
                };
                (says.line.unwrap_or_else(|| "Not looked for a new version yet".into()), Some(button))
            }
            (Err(_), Some(_)) if !released::from_checkout() => (
                "This build is from a checkout, and updates come from releases: install the released app to get them".into(),
                None,
            ),
            (Err(why), _) => (murdock_core::text::capital(&why.to_string()), None),
        };
        let this = card().row(
            row(t, "updates-version", false)
                .child(titled(t, select::read(format!("{NAME} {VERSION}")), about))
                .children(button),
        );
        let mut pane = pane().child(pane_header(t, s.title(), s.about())).child(this.draw(t));
        if !says.news.is_empty() {
            pane = pane.child(news(t, GET, &says.news));
        }
        if released::updater().is_ok() {
            let auto = released::auto();
            let switch = switch_row(
                t,
                "updates-auto",
                auto,
                "Update automatically",
                "A new version is fetched when it is out, checked and tried, and goes in when you quit or restart",
            )
            .on_click(cx.listener(move |this, _, _, cx| this.pick_auto_update(!auto, cx)));
            pane = pane.child(card().row(switch).draw(t)).child(note(
                t,
                format!(
                    "Every version is signed, and one that does not start twice is taken back out by \
                     itself. `{CLI} update` does the same from a terminal, and `{CLI} update --back` \
                     returns to the version before."
                ),
            ));
        } else if let Some(path) = checkout {
            let on = released::from_checkout();
            let switch = switch_row(
                t,
                "updates-checkout",
                on,
                "Update from the checkout",
                format!("New commits on main are pulled into `{}` and built there", path.display()),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.pick_updates_from_checkout(!on, cx)));
            pane = pane
                .child(card().row(switch).draw(t))
                .child(note(t, "Off is saved as `[ui] updates = \"releases\"`."));
        }
        // Under the switch, which hundreds of commits would push out of sight.
        if !waiting.is_empty() {
            let all = row(t, "updates-waiting", false).debug_selector(|| "row updates-waiting".into());
            let all = all.child(all_commits(t, waiting));
            pane = pane.child(card().heading(GET).row(all).draw(t));
        }
        pane.child(news(t, "What's new", &bundled()[..bundled().len().min(SHOWN)]))
    }
}

fn news(t: &Theme, heading: &'static str, news: &[News]) -> Div {
    let mut versions = card().heading(heading);
    for n in news {
        let id = SharedString::from(format!("news-{heading}-{}", n.version));
        versions = versions.row(row(t, id, false).child(notes(t, Some(n.version.to_string()), &n.notes)));
    }
    versions.draw(t)
}

pub(crate) fn notes(t: &Theme, name: Option<String>, notes: &[String]) -> Div {
    let notes = notes.iter().map(|l| line(t, div().child("·"), select::read_ticked(l.clone())));
    lines()
        .children(name.map(|n| div().typeset(t, Role::Small).child(select::read(n).apart())))
        .children(notes)
}

/// Each with its short hash, as they are given.
pub(crate) fn commits(t: &Theme, commits: &[Commit]) -> Div {
    lines().children(commits.iter().map(|c| {
        let hash = div().flex_none().font_family(mono()).child(select::read(c.sha.clone()));
        line(t, hash, select::read(c.subject.clone()).beside())
    }))
}

/// What is copied of a commit: its hash, and on the same line what it says.
pub(crate) fn said(c: &Commit) -> [Said; 2] {
    [c.sha.clone().into(), Said { tie: Tie::Space, ..c.subject.clone().into() }]
}

/// grid: a line of small text, and as far to the next as between notes.
const COMMIT_H: f32 = 24.;

/// The same for hundreds of them: a line each, and only those in sight are drawn.
fn all_commits(t: &Theme, all: &Arc<[Commit]>) -> Div {
    let (many, t, commits) = (all.len(), *t, all.clone());
    let row = move |i: usize| {
        let [sha, subject] = said(&commits[i]);
        let read = |nth: usize, said| select::read_at(select::column::WAITS, i * 2 + nth, said);
        let says = div().id(("waits", i)).flex_1().min_w_0().truncate();
        div()
            .debug_selector(move || format!("waits {i}"))
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .typeset(&t, Role::SmallMuted)
            .child(div().flex_none().font_family(mono()).child(read(0, sha)))
            .child(says.tip_when_cut(subject.text.clone()).child(read(1, subject)))
            .into_any_element()
    };
    let rows = canvas(
        move |all, window, cx| {
            let seen = window.content_mask().bounds.intersect(&all);
            let nth = |y: Pixels| (y - all.top()) / px(COMMIT_H);
            // Rounding may go one past the last.
            let shown = nth(seen.top()).floor() as usize..(nth(seen.bottom()).ceil() as usize).min(many);
            let one = size(all.size.width, px(COMMIT_H));
            shown
                .map(|i| {
                    let mut row = row(i);
                    let at = all.origin + point(px(0.), px(COMMIT_H * i as f32));
                    row.prepaint_as_root(at, one.map(Into::into), window, cx);
                    row
                })
                .collect::<Vec<_>>()
        },
        |_, rows, window, cx| rows.into_iter().for_each(|mut row| row.paint(window, cx)),
    );
    select::grounded(
        select::column::WAITS,
        div().flex_1().min_w_0().h(px(COMMIT_H * many as f32)).child(rows.size_full()),
    )
}

fn lines() -> Div {
    div().flex().flex_col().flex_1().min_w_0().gap_1()
}

fn line(t: &Theme, lead: Div, says: select::Read) -> Div {
    div().flex().gap_2().typeset(t, Role::SmallMuted).child(lead).child(div().flex_1().min_w_0().child(says))
}
