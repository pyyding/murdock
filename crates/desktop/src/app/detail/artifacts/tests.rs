//! The page stands still while somebody reads it: only opening, closing, dragging or another window moves
//! what is on it.

use super::EDGE;
use super::looked::Seen;
use crate::app::detail::read::follows_writes::page_up;
use crate::app::{Load, Main, Read, tabs::DetailKey};
use crate::change::{Change, ShownArtifact, shown_artifacts};
use crate::page;
use crate::select::{Place, Selection, Spot, column};
use gpui::{
    Bounds, Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, TouchPhase, VisualTestContext, point, px, size,
};
use murdock_core::forge::artifacts::{Artifact, Kind, page::Stamp};
use murdock_core::session::BranchFile;

const TEXT: &str = "It was slow.\n\nIt is fast.\n\n| Plan | Limit |\n|---|---|\n| free | 60 |";
const SHOWN: &str =
    "Some words.\n\n![before](https://host/a.png)\n\n![after](https://host/b.png)\n\nThe end.";

fn artifact(name: &str, body: &str, kind: Kind) -> Artifact {
    Artifact {
        name: name.into(),
        kind,
        author: "ann".into(),
        commit: None,
        body: body.into(),
        page: None,
        author_id: None,
        updated: String::new(),
        comment: None,
        mine: false,
    }
}

struct Page<'a> {
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
    id: u64,
    _dir: tempfile::TempDir,
}

impl Page<'_> {
    fn says(&self, text: &str) -> Change {
        let mut change = crate::change::tests::pr_change(Vec::new());
        change.pr.as_mut().unwrap().title = "The title".into();
        change.description = text.to_string().into();
        change
    }

    fn lands(&mut self, change: Change) {
        let key = DetailKey::Pr { repo: 0, id: self.id };
        self.main.update(self.cx, |m, cx| {
            m.deliver(&key, Ok(change), cx);
            crate::frames::notify(cx);
        });
        self.cx.run_until_parked();
    }

    fn loads(&mut self) {
        let key = DetailKey::Pr { repo: 0, id: self.id };
        self.main.update(self.cx, |m, cx| {
            m.reading.detail_key = Some(key);
            m.reading.detail = Some(Read::new());
            crate::frames::notify(cx);
        });
        self.cx.run_until_parked();
    }

    fn wide(&mut self, w: f32, h: f32) {
        self.cx.simulate_resize(size(px(w), px(h)));
        self.cx.run_until_parked();
    }

    fn at(&mut self, what: &'static str) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(what)
    }

    /// Where everything on the page itself stands.
    fn places(&mut self) -> Vec<Option<Bounds<Pixels>>> {
        ["page-title", "described-0", "artifacts-closed"].map(|what| self.at(what)).to_vec()
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn panel(&mut self) -> Option<f32> {
        self.at("artifacts-panel").map(|b| b.size.width.into())
    }

    fn press(&mut self, at: Point<Pixels>, clicks: usize) {
        let button = MouseButton::Left;
        self.cx.simulate_event(MouseDownEvent {
            position: at,
            button,
            modifiers: Modifiers::none(),
            click_count: clicks,
            first_mouse: false,
        });
        self.cx.simulate_event(MouseUpEvent {
            position: at,
            button,
            modifiers: Modifiers::none(),
            click_count: clicks,
        });
        self.cx.run_until_parked();
    }
}

fn page<'a>(cx: &'a mut TestAppContext, text: &str, w: f32, h: f32) -> Page<'a> {
    let (main, cx, _, id, dir) = page_up(cx);
    cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
    main.update(cx, |m, _| (m.settings, m.onboarding) = (None, None));
    let mut page = Page { main, cx, id, _dir: dir };
    page.wide(w, h);
    let change = page.says(text);
    page.lands(change);
    page
}

/// A whole page painted, not only laid out, is too deep for a test's own stack in a debug build: the app
/// paints on the main thread, which has this much.
fn in_a_window(test: fn(&mut TestAppContext)) {
    murdock_core::work::on_stack(8 * 1024 * 1024, "window", || {
        let mut cx = TestAppContext::single();
        test(&mut cx);
        cx.run_until_parked();
        cx.quit();
    })
}

#[gpui::test]
fn one_that_comes_while_the_page_is_read_moves_nothing_on_it(cx: &mut TestAppContext) {
    for (text, w) in [(TEXT, 2560.), (SHOWN, 2560.), (TEXT, 1440.), (SHOWN, 1440.), (SHOWN, 760.)] {
        let mut page = page(cx, text, w, 1000.);
        let (before, panel) = (page.places(), page.panel());
        let comes = |m: &mut Main| {
            let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("it is read") };
            c.artifacts = Some(shown_artifacts(vec![artifact("Plan.md", "# Plan", Kind::Markdown)]));
        };
        page.main.update(page.cx, |m, cx| {
            comes(m);
            crate::frames::notify(cx);
        });
        page.cx.run_until_parked();
        assert_eq!(page.places(), before, "{w}");
        assert_eq!(page.panel(), panel, "{w}");
        let n = if text == SHOWN { 3 } else { 1 };
        assert_eq!(
            page.main.read_with(page.cx, |m, _| m.reading.arts.pieces.len()),
            n,
            "the strip counts it"
        );
    }
}

/// What stands on the page before its read is set in the page's own slots.
#[gpui::test]
fn a_page_that_arrives_late_finds_its_title_and_text_in_place(cx: &mut TestAppContext) {
    for w in [2560., 1440., 760.] {
        let mut page = page(cx, TEXT, w, 1000.);
        let places = ["page-title", "described-0"].map(|what| page.at(what).unwrap().origin);
        page.loads();
        assert_eq!(["known-title", "known-lines"].map(|what| page.at(what).unwrap().origin), places, "{w}");
    }
}

#[gpui::test]
fn a_page_read_again_keeps_the_panel_while_it_is_read(cx: &mut TestAppContext) {
    let mut page = page(cx, SHOWN, 2560., 1000.);
    let (panel, title) = (page.panel(), page.at("page-title").unwrap());
    page.loads();
    assert_eq!(page.panel(), panel, "as many as it had");
    assert_eq!(page.at("known-title").unwrap().origin, title.origin);
    let change = page.says(TEXT);
    page.lands(change);
    assert_eq!(page.panel(), None, "there are none any more");
}

#[gpui::test]
fn the_panel_opens_by_itself_only_where_a_second_text_fits_and_never_for_nothing(cx: &mut TestAppContext) {
    for (text, w, open) in [(SHOWN, 2560., true), (SHOWN, 1440., false), (TEXT, 2560., false)] {
        let mut page = page(cx, text, w, 1000.);
        assert_eq!(page.panel().is_some(), open, "{w}");
        assert_eq!(page.at("artifacts-closed").is_some(), !open && text == SHOWN, "{w}");
    }
}

#[gpui::test]
fn the_key_opens_and_closes_the_panel_but_types_in_a_field(cx: &mut TestAppContext) {
    let mut page = page(cx, SHOWN, 1440., 1000.);
    let closed = page.places();
    page.keys("a");
    assert!(page.panel().is_some());
    page.keys("escape");
    assert!(page.panel().is_some(), "Escape is not the panel's");
    page.keys("a");
    assert!(page.panel().is_none());
    assert_eq!(page.places(), closed, "as it was before");
    let main = page.main.clone();
    main.update_in(page.cx, |m, window, cx| m.open_composer(None, window, cx));
    page.cx.run_until_parked();
    page.keys("a");
    assert!(page.panel().is_none(), "somebody writes a comment");
}

#[test]
fn stepping_through_them_moves_only_the_panel() {
    in_a_window(|cx| {
        let mut page = page(cx, SHOWN, 2560., 1000.);
        let before = page.places();
        let chosen = |page: &mut Page| page.main.read_with(page.cx, |m, _| m.reading.chosen_at());
        page.keys("right");
        assert_eq!((chosen(&mut page), page.places()), (1, before.clone()));
        page.keys("right");
        assert_eq!((chosen(&mut page), page.places()), (0, before), "round and round");
    });
}

/// A commit opened from the page stands in front of it.
fn commit_over(page: &mut Page) {
    let key = DetailKey::Commit { repo: 0, sha: "a".repeat(40) };
    page.main.update(page.cx, |m, cx| {
        // The page stands in no tab yet, and nothing leads back to it.
        let (pr, read) = (m.reading.detail_key.clone().unwrap(), m.reading.detail.take());
        m.open_key(pr, cx);
        m.reading.detail = read;
        m.reading.keep(key.clone(), crate::page::tests::commit_change());
        m.go_in_place(key, cx);
    });
}

#[test]
fn the_page_under_a_swipe_shows_the_one_that_was_chosen() {
    in_a_window(|cx| {
        use crate::app::swipe::tests::{comes_to_rest, lifts, pulls};
        let mut page = page(cx, SHOWN, 2560., 1000.);
        page.keys("right");
        let places = page.places();
        commit_over(&mut page);
        page.cx.run_until_parked();
        pulls(page.cx, &[(60., 0.); 10]);
        page.cx.run_until_parked();
        let chosen = page.main.update(page.cx, |m, _| m.behind(|m| m.reading.chosen_at()));
        assert_eq!(chosen, Some(1));
        lifts(page.cx);
        comes_to_rest(page.cx);
        assert_eq!(page.places(), places);
    });
}

#[test]
fn its_edge_is_dragged_put_back_by_escape_and_reset_by_two_presses() {
    in_a_window(|cx| {
        let mut page = page(cx, SHOWN, 1800., 1000.);
        page.keys("a");
        let own = page.panel().unwrap();
        let edge = page.at("artifacts-edge").unwrap().center();
        let drag = |page: &mut Page, from: Point<Pixels>, by: f32| {
            page.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
            let to = point(from.x + px(by), from.y);
            page.cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
            page.cx.run_until_parked();
            to
        };
        let to = drag(&mut page, edge, 200.);
        assert_eq!(page.panel(), Some(own - 200.), "it follows the pointer");
        assert!(crate::drag::holds(EDGE));
        page.keys("escape");
        assert_eq!(page.panel(), Some(own));
        page.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        let kept = |page: &mut Page| page.main.read_with(page.cx, |m, _| m.prefs.ui.artifacts_width);
        assert_eq!(kept(&mut page), None, "what Escape put back is not kept");

        for (by, width) in [(200., own - 200.), (1500., page::PANEL_MIN), (-1700., own)] {
            let edge = page.at("artifacts-edge").unwrap().center();
            let to = drag(&mut page, edge, by);
            page.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
            page.cx.run_until_parked();
            assert_eq!(page.panel(), Some(width), "by {by}");
            assert_eq!(kept(&mut page), Some(width as u32), "it stays where it was left");
            let text = page.at("described-0").unwrap();
            assert!(
                text.left() >= px(page::PAD) && text.size.width >= px(700.),
                "the text keeps its room: {text:?}"
            );
        }
        let edge = page.at("artifacts-edge").unwrap().center();
        page.press(edge, 2);
        assert_eq!((kept(&mut page), page.panel()), (None, Some(own)));
    });
}

#[test]
fn one_fills_a_small_window_and_escape_goes_back_to_the_text() {
    in_a_window(|cx| {
        let mut page = page(cx, SHOWN, 760., 900.);
        let before = page.places();
        let tile = page.at("artifact-tile-1").unwrap().center();
        page.press(tile, 1);
        assert!(page.at("artifact-filling").is_some() && page.at("described-0").is_none());
        assert_eq!(page.main.read_with(page.cx, |m, _| m.reading.chosen_at()), 1);
        page.keys("escape");
        assert_eq!(page.places(), before);
    });
}

#[gpui::test]
fn markdown_and_html_stay_in_their_box_at_every_width(cx: &mut TestAppContext) {
    let table =
        format!("# Plan\n\n|{}\n|{}\n|{}", " a long name |".repeat(12), "---|".repeat(12), " 1 |".repeat(12));
    let long = format!("{table}\n\n```\n{}\n```\n\n{}", "let a = 1; ".repeat(60), "word ".repeat(400));
    for kind in [Kind::Markdown, Kind::Html] {
        for w in [760., 1000., 1300., 2560.] {
            let mut page = page(cx, SHOWN, w, 900.);
            let mut change = page.says("Nothing to see.");
            change.artifacts = Some(shown_artifacts(vec![artifact("Plan", &long, kind)]));
            page.loads();
            page.lands(change);
            page.main.update(page.cx, |m, cx| {
                // Its text: no page runs in a test.
                m.reading.arts.filled = true;
                crate::frames::notify(cx);
            });
            page.cx.run_until_parked();
            let (outer, paper) = (page.at("artifact-large").unwrap(), page.at("artifact-paper").unwrap());
            assert!(
                outer.left() >= px(0.) && outer.right() <= px(w) && outer.bottom() <= px(900.),
                "{w}: {outer:?}"
            );
            assert!(
                paper.left() >= outer.left() && paper.right() <= outer.right(),
                "{w}: {paper:?} in {outer:?}"
            );
        }
    }
}

#[test]
fn escape_ends_a_page_that_runs_in_the_panel_and_stays_on_the_pull_request() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1440., 900.);
        let mut change = page.says(TEXT);
        change.artifacts = Some(shown_artifacts(vec![artifact("Report", "<p>Fast", Kind::Html)]));
        let key = change.artifact_list()[0].key;
        page.loads();
        page.lands(change);
        page.keys("a");
        // As one that was asked for and is not up yet: no page runs in a test.
        page.main.update(page.cx, |m, _| {
            m.media.page = Some(crate::app::artifact_page::PageRun::new(key, false).0);
        });
        let runs = |page: &mut Page| page.main.read_with(page.cx, |m, _| m.media.page.is_some());
        page.keys("right");
        assert!(runs(&mut page));
        page.keys("escape");
        assert!(!runs(&mut page) && page.panel().is_some(), "the page ends, the panel stays");
    });
}

fn two_plans(page: &Page) -> Change {
    let mut change = page.says(TEXT);
    let plans = ["One.md", "Two.md"].map(|name| artifact(name, "# Plan", Kind::Markdown));
    change.artifacts = Some(shown_artifacts(plans.to_vec()));
    change
}

#[test]
fn a_link_opens_its_artifact_though_another_page_was_in_front() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let (mine, other) = (two_plans(&page), page.says(SHOWN));
        let key = DetailKey::Pr { repo: 0, id: page.id };
        let shown = |change: Change| {
            let mut read = Read::new();
            read.settle(Load::Ready(change));
            Some(read)
        };
        page.main.update(page.cx, |m, cx| {
            m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id: page.id + 1 });
            m.reading.detail = shown(other);
            crate::frames::notify(cx);
        });
        page.cx.run_until_parked();
        page.main.update(page.cx, |m, cx| {
            (m.reading.detail_key, m.reading.detail) = (Some(key), shown(mine));
            m.open_attachment(1, cx);
        });
        page.cx.run_until_parked();
        assert!(page.at("artifact-filling").is_some());
        assert_eq!(page.main.read_with(page.cx, |m, _| m.reading.chosen_at()), 1);
    });
}

#[test]
fn what_leads_to_the_page_leaves_the_artifact_over_it() {
    in_a_window(|cx| {
        let mut page = page(cx, SHOWN, 1200., 900.);
        let general = crate::change::tests::comment(1, "why?", None, None);
        let mut change = crate::change::tests::pr_change(vec![general]);
        change.description = SHOWN.to_string().into();
        page.lands(change);
        page.main.update(page.cx, |m, cx| m.toggle_artifacts(cx));
        page.cx.run_until_parked();
        assert!(page.at("artifact-filling").is_some());
        page.main.update(page.cx, |m, cx| m.step_thread(true, cx));
        page.cx.run_until_parked();
        assert!(!page.main.read_with(page.cx, |m, _| m.reading.artifact_fills()));
    });
}

#[gpui::test]
fn the_text_of_a_page_stays_once_it_ended(cx: &mut TestAppContext) {
    let mut page = page(cx, TEXT, 1440., 900.);
    let mut change = page.says(TEXT);
    let named = Artifact { page: Some("https://host/r.html".into()), ..artifact("Report", "", Kind::Html) };
    change.artifacts = Some(shown_artifacts(vec![named]));
    let shown = change.artifact_list()[0].clone();
    page.loads();
    page.lands(change);
    page.main.update(page.cx, |m, _| {
        let says = std::sync::Arc::new(crate::markdown::blocks("It is fast."));
        m.reading.arts.read_by_its_run(&shown, says.clone(), Stamp(None));
        assert_eq!(m.text_seen(&shown).len(), says.len());
    });
}

#[gpui::test]
fn artifacts_read_before_the_page_is_read_again_wait_for_it(cx: &mut TestAppContext) {
    let mut page = page(cx, TEXT, 1440., 900.);
    let key = DetailKey::Pr { repo: 0, id: page.id };
    let plans = two_plans(&page).artifacts.unwrap();
    page.main.update(page.cx, |m, _| {
        m.reading.rereading = Some(key.clone());
        m.reading.arts.early = Some((key.clone(), Ok(plans)));
        assert!(!m.land_artifacts(&key), "the page shown goes");
    });
    let change = page.says(TEXT);
    page.lands(change);
    assert_eq!(page.main.read_with(page.cx, |m, _| m.reading.arts.pieces.len()), 2, "not asked for again");
}

#[test]
fn a_long_table_is_copied_whole_and_only_what_shows_is_drawn() {
    in_a_window(|cx| {
        let mut page = page(cx, "Some words.", 2560., 1000.);
        let path = page._dir.path().join("usage.csv");
        let rows = (0..400).map(|i| format!("team-{i},{i}\n")).collect::<String>();
        std::fs::write(&path, format!("team,requests\n{rows}")).unwrap();
        let mut change = page.says("Some words.");
        let (title, branch) = ("Usage".into(), "feat".into());
        let artifact = BranchFile { path, title, branch, number: 1, used: vec![], stale: None, sent: None };
        change.kept_files.push(artifact);
        page.lands(change);
        page.keys("a");
        let room = page.at("artifact-large").expect("the table is shown");
        let column = column::artifact(0);
        let (from, to) = (point(room.left() + px(20.), room.top() + px(12.)), room.center());
        let drawn = murdock_kit::text::words(column).len();
        assert!((20..120).contains(&drawn), "{drawn} of 802 cells are drawn");

        page.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        page.cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        page.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        page.cx.run_until_parked();
        let copied = |page: &Page| page.main.read_with(page.cx, |m, _| m.selected_text(column));
        let taken = copied(&page).expect("the drag took some");
        assert!(taken.starts_with("team\trequests\nteam-0\t0\nteam-1\t1\n"), "{taken}");
        for by in [-9000., 9000.] {
            let delta = gpui::ScrollDelta::Pixels(point(px(0.), px(by)));
            page.cx.simulate_event(gpui::ScrollEvent { position: to, delta, ..Default::default() });
            page.cx.run_until_parked();
            assert_eq!(copied(&page).as_ref(), Some(&taken), "scrolled by {by}");
            let first = murdock_kit::text::said(column, Place::new(0, 0, 0));
            assert_eq!(first.is_some(), by > 0., "the first row shows only at the top");
        }

        let ends = [Spot { at: Place::new(0, 0, 0), byte: 0 }, Spot { at: Place::new(0, 400, 1), byte: 3 }];
        let all = Selection::all(column, ends[0], ends[1]);
        page.main.update(page.cx, |m, _| m.code.selection = Some(all));
        let all = copied(&page).unwrap();
        assert_eq!((all.lines().count(), all.lines().last()), (401, Some("team-399\t399")));
    })
}

impl Page<'_> {
    /// The page with this file kept with its change, and no artifact of the host's.
    fn keeps(&mut self, file: &str, holds: &[u8]) -> (std::path::PathBuf, ShownArtifact) {
        let (path, shown) = self.kept(file, holds);
        (path, shown.expect("a page or a document"))
    }

    fn kept(&mut self, file: &str, holds: &[u8]) -> (std::path::PathBuf, Option<ShownArtifact>) {
        let change = self.says(TEXT);
        self.kept_with(change, 1, file, holds)
    }

    /// The file kept as the `number`th with `change`.
    fn kept_with(
        &mut self,
        mut change: Change,
        number: usize,
        file: &str,
        holds: &[u8],
    ) -> (std::path::PathBuf, Option<ShownArtifact>) {
        let path = self.keep(&mut change, number, file, holds);
        let shown = change.kept.first().cloned();
        self.loads();
        self.lands(change);
        (path, shown)
    }

    fn keep(&self, change: &mut Change, number: usize, file: &str, holds: &[u8]) -> std::path::PathBuf {
        let path = self._dir.path().join(file);
        std::fs::write(&path, holds).unwrap();
        let (title, branch) = ("The report".into(), "feat".into());
        let artifact =
            BranchFile { path: path.clone(), title, branch, number, used: vec![], stale: None, sent: None };
        change.kept.extend(ShownArtifact::kept(&artifact));
        change.kept_files.push(artifact);
        path
    }

    fn reads(&self, s: &ShownArtifact) -> Vec<String> {
        let says = self.main.read_with(self.cx, |m, _| super::looked::first_lines(&m.text_seen(s), 9));
        says.iter().map(|line| line.to_string()).collect()
    }

    fn unread(&self, s: &ShownArtifact) -> Option<String> {
        self.main.read_with(self.cx, |m, _| m.reading.arts.unread(s).map(|why| why.to_string()))
    }

    /// `event` and the frame after it, with nothing that is read off the window's thread come yet.
    fn at_once(&mut self, event: gpui::PlatformInput) {
        self.cx.update(|window, cx| {
            window.dispatch_event(event, cx);
            window.draw(cx).clear(cx);
        });
    }

    /// Its tile pressed, as a person opens it.
    fn opens(&mut self) {
        let tile = self.at("artifact-tile-0").unwrap().center();
        self.press(tile, 1);
    }
}

#[test]
fn an_html_file_kept_with_the_change_runs_at_once_as_an_artifact_does() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let (path, shown) =
            page.keeps("report.HTM", b"<title>x</title><script>1</script><h1>Fast</h1><p>By half");
        assert_eq!(page.reads(&shown), ["Fast", "By half"], "its tile says what a page's does");
        let run = |page: &Page| {
            page.main.read_with(page.cx, |m, _| {
                m.media.page.as_ref().map(|r| (r.key, r.remote, crate::app::artifact_page::says(r)))
            })
        };
        assert_eq!(run(&page), None, "it waits for the person");
        std::fs::write(&path, "<h1>Faster</h1>").unwrap();
        page.opens();
        assert!(page.at("artifact-paper").is_some(), "its text, where the page cannot run");
        let (key, remote, says) = run(&page).expect("its page is started");
        assert_eq!((key, remote), (shown.key, false), "with no network");
        // The program that runs a page is not beside a test.
        let says = says.expect("it says why");
        assert!(says.starts_with("The page cannot run here ("), "{says}");
        assert_eq!(page.reads(&shown), ["Faster"], "as its file is now");
        page.keys("escape");
        page.keys("escape");
        std::fs::remove_file(&path).unwrap();
        page.opens();
        let says = run(&page).unwrap().2;
        assert_eq!(says.as_deref(), Some("The page could not be read: its file is not here any more"));
        assert!(page.reads(&shown).is_empty(), "nor does what it said before stand under that");
    });
}

/// The programs of a page are not beside a test, so the picture is handed over.
#[test]
fn a_pages_picture_comes_onto_its_tile_and_moves_nothing() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let (path, shown) = page.keeps("report.html", b"<h1>Fast</h1><p>By half");
        let says =
            page.at("artifact-tile-0-line-1").expect("without one it is called what the page calls itself");
        let was = (page.at("artifact-tile-0"), page.places());
        assert!(page.at("artifact-tile-0").unwrap().contains(&says.center()));
        let png = path.with_file_name("page.png");
        image::RgbaImage::new(960, 600).save(&png).unwrap();
        page.main.update(page.cx, |m, cx| {
            for dark in [false, true] {
                m.draws_as(shown.key, dark, &png, cx);
            }
        });
        page.cx.run_until_parked();
        assert!(page.at("artifact-tile-0-line-1").is_none(), "the picture stands in its place");
        assert_eq!((page.at("artifact-tile-0"), page.places()), was);
    });
}

#[test]
fn a_markdown_file_kept_with_the_change_reads_as_an_artifact_does() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let (path, shown) = page.keeps("notes.md", "\u{feff}# Plan\n\nBy *half*.".as_bytes());
        assert_eq!(page.reads(&shown), ["Plan", "By half."]);
        page.opens();
        assert!(page.at("artifact-paper").is_some() && page.unread(&shown).is_none());
        assert!(page.main.read_with(page.cx, |m, _| m.media.page.is_none()), "no page runs for it");
        for (now, reads, unread) in [
            (Some(b"# New plan".to_vec()), vec!["New plan"], None),
            (Some(vec![b'x'; (8 << 20) + 1]), vec![], Some("it is 9 MB, over the 8 MB this shows")),
            (None, vec![], Some("its file is not here any more")),
        ] {
            match now {
                Some(now) => std::fs::write(&path, now).unwrap(),
                None => std::fs::remove_file(&path).unwrap(),
            }
            page.keys("escape");
            page.opens();
            assert_eq!(
                (page.reads(&shown), page.unread(&shown).as_deref()),
                (reads.iter().map(|r| r.to_string()).collect(), unread)
            );
        }
    });
}

#[gpui::test]
fn no_word_of_the_hosts_names_a_file_on_this_computer(cx: &mut TestAppContext) {
    let mut page = page(cx, TEXT, 1440., 900.);
    let secret = page._dir.path().join("secret.html");
    std::fs::write(&secret, "<p>secret").unwrap();
    for named in [secret.display().to_string(), format!("file://{}", secret.display())] {
        let theirs = Artifact { page: Some(named.clone()), ..artifact("Report", "", Kind::Html) };
        let mut change = page.says(TEXT);
        change.artifacts = Some(shown_artifacts(vec![theirs]));
        let shown = change.artifact_list()[0].clone();
        page.lands(change);
        assert!(page.reads(&shown).is_empty(), "{named}");
        let through = page.main.read_with(page.cx, |m, _| m.page_through());
        assert!(crate::app::artifact_page::html_of(&shown, &through).is_err(), "{named}");
    }
}

#[test]
fn a_very_long_text_is_drawn_up_to_a_limit_and_says_that_it_goes_on() {
    let lines = |n: usize| (0..n).map(|i| format!("- line {i}\n")).collect::<String>();
    let last = |text: &str| {
        let read = crate::change::as_read(text);
        let last = super::looked::first_lines(&read, usize::MAX).pop().unwrap();
        (read.len(), last.to_string())
    };
    assert_eq!(last(&lines(2000)), (2000, "line 1999".into()));
    let goes_on = "It goes on: open the file for the rest.";
    assert_eq!(last(&lines(2001)), (2001, goes_on.into()));
    assert_eq!(last(&"é".repeat(300 * 1024)), (2, goes_on.into()), "cut between letters");
    let read = crate::change::as_read(&format!("one\n\n{}\n\ntwo", "word ".repeat(40_000)));
    let part = read[1].prose().unwrap().text.clone();
    assert!(part.ends_with('\u{2026}') && part.chars().count() == murdock_core::review::LONGEST_LINE + 1);
    assert_eq!(super::looked::first_lines(&read, usize::MAX).pop().unwrap().to_string(), goes_on);
}

#[test]
fn an_html_file_that_cannot_be_read_says_so_once_and_is_left_to_the_systems_app() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1440., 900.);
        let (path, shown) = page.keeps("report.html", b"<h1>Fast</h1>");
        page.keys("a");
        assert!(page.at("button artifact-browser").is_some());
        page.keys("a");
        std::fs::write(&path, vec![b'x'; (8 << 20) + 1]).unwrap();
        page.keys("a");
        assert_eq!(page.unread(&shown).as_deref(), Some("it is 9 MB, over the 8 MB this shows"));
        assert!(page.at("button artifact-browser").is_none() && page.at("button artifact-0-open").is_some());
        assert!(page.at("button artifact-run").is_none(), "nothing offers its text or its page");
    });
}

#[test]
fn a_long_document_of_the_hosts_is_drawn_whole() {
    let long = artifact("Plan", &"- a line\n".repeat(2500), Kind::Markdown);
    assert_eq!(shown_artifacts(vec![long])[0].reading.len(), 2500);
}

impl Page<'_> {
    fn found(&mut self, what: String) -> Option<Bounds<Pixels>> {
        self.at(what.leak())
    }

    /// One of every kind and state in the row, with names as long as people write them. How many there are.
    fn of_every_kind(&mut self) -> usize {
        let long = "The list with the banner open and three teams over their limit, after the header lands";
        let unbroken = "usage_rate_limits_phone_portrait_dark_theme_after_retry_header.png";
        let old = || Some("possibly out of date · 1 commit since".to_string());
        let files = [
            ("list.png", long, None, false),
            ("phone.png", unbroken, old(), true),
            ("gone.png", "Gone\nfrom here", old(), false),
            ("clip.mp4", "Clip", old(), false),
            ("usage.csv", long, old(), false),
            ("report.html", unbroken, old(), false),
            ("plan.md", "Plan", None, false),
            ("dump.a_very_long_ending_that_nobody_expects_here", "Dump", old(), true),
        ];
        let mut change = self.says("Some words.\n\n![before](https://host/a.png)\n\n![](https://host/b.mp4)");
        change.pr.as_mut().unwrap().source_commit = Some("bbbbbbb".into());
        for (number, (file, title, stale, sent)) in files.into_iter().enumerate() {
            let path = self._dir.path().join(file);
            let holds = "A first line that is longer than any tile is wide,\"two\nlines\",3\n".repeat(9);
            match file {
                "gone.png" => {}
                file if file.ends_with(".png") => image::RgbaImage::new(30, 60).save(&path).unwrap(),
                _ => std::fs::write(&path, holds).unwrap(),
            }
            let artifact = BranchFile {
                path,
                title: title.into(),
                branch: "feat".into(),
                number,
                used: vec![],
                stale,
                sent: sent.then(|| "https://host/x".into()),
            };
            change.kept.extend(ShownArtifact::kept(&artifact));
            change.kept_files.push(artifact);
        }
        let theirs = |commit: &str, name: &str| Artifact {
            commit: Some(commit.into()),
            ..artifact(name, &"Owner: Ann  \nDue: Friday\n\n".repeat(9), Kind::Markdown)
        };
        change.artifacts = Some(shown_artifacts(vec![theirs("aaaaaaa", long), theirs("bbbbbbb", "Plan")]));
        self.loads();
        self.lands(change);
        self.main.read_with(self.cx, |m, _| m.reading.arts.pieces.len())
    }
}

/// Windows and panels: the narrowest the panel gets, the usual one, a wide one, and no room for a panel.
const ROOMS: [(f32, Option<f32>); 4] =
    [(1300., Some(page::PANEL_MIN)), (1440., None), (2560., None), (700., None)];

fn within(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    inner.left() >= outer.left()
        && inner.right() <= outer.right()
        && inner.top() >= outer.top()
        && inner.bottom() <= outer.bottom()
}

#[test]
fn nothing_on_a_tile_lies_over_anything_else_or_leaves_it() {
    in_a_window(|cx| {
        for (w, panel) in ROOMS {
            let mut page = page(cx, TEXT, w, 1000.);
            page.main.update(page.cx, |m, _| m.reading.arts.width = panel);
            let n = page.of_every_kind();
            assert_eq!(n, 12, "every one has a tile");
            for opened in [false, true] {
                if opened {
                    page.opens();
                }
                let mut words = 0;
                for i in 0..n {
                    let tile = page.found(format!("artifact-tile-{i}")).unwrap();
                    let part = |page: &mut Page, what: &str| page.found(format!("artifact-tile-{i}-{what}"));
                    let [face, name, place] = ["face", "name", "where"].map(|p| part(&mut page, p).unwrap());
                    let lines: Vec<_> = (0..9).map_while(|k| part(&mut page, &format!("line-{k}"))).collect();
                    words += lines.len();
                    for (k, line) in lines.iter().enumerate() {
                        assert!(within(*line, face), "{w}: line {k} of tile {i}: {line:?} in {face:?}");
                    }
                    let down: Vec<_> = lines.iter().copied().chain([name, place]).collect();
                    for (k, two) in down.windows(2).enumerate() {
                        assert!(two[0].bottom() <= two[1].top(), "{w}: {k} of tile {i} lies over the next");
                    }
                    assert!(face.bottom() <= name.top(), "{w}: the name of tile {i} lies over its face");
                    for (what, part) in [("face", face), ("name", name), ("where", place)] {
                        assert!(within(part, tile), "{w}: the {what} of tile {i}: {part:?} in {tile:?}");
                    }
                }
                assert!(words > n, "{words} lines on the faces");
            }
        }
    });
}

#[test]
fn the_rows_bar_never_lies_on_its_words_and_a_row_that_fits_is_no_higher() {
    use crate::scroll::{PAD, ROOM};
    in_a_window(|cx| {
        let mut seen = [0, 0];
        for (w, panel) in ROOMS.into_iter().chain([(3000., None)]) {
            let mut page = page(cx, TEXT, w, 1000.);
            page.main.update(page.cx, |m, _| m.reading.arts.width = panel);
            let n = page.of_every_kind();
            for place in ["under the head", "in the panel", "over the page"] {
                match place {
                    "in the panel" => page.opens(),
                    "over the page" if page.at("artifact-filling").is_none() => {
                        page.main.update(page.cx, |m, cx| m.fill_artifact(cx));
                        page.cx.run_until_parked();
                    }
                    _ => {}
                }
                // Its own edge is the air of the ring, on every side.
                let row = page.at("artifacts-row").unwrap();
                let words = (0..n).map(|i| page.found(format!("artifact-tile-{i}-where")).unwrap().bottom());
                let words = words.fold(px(0.), |a, b| a.max(b));
                let runs_on = n as f32 * 172. - 12. > f32::from(row.size.width);
                let bar = row.bottom() - px(ROOM - PAD);
                assert!(!runs_on || words <= bar, "{w}, {place}: words to {words:?}, the bar from {bar:?}");
                assert!(runs_on || row.bottom() - words == px(4.), "{w}, {place}: {words:?} in {row:?}");
                if let Some(stage) = page.at("artifact-large").filter(|_| place == "in the panel") {
                    let panel = page.at("artifacts-panel").unwrap();
                    assert!(within(stage, panel), "{w}: {stage:?} in {panel:?}");
                }
                seen[usize::from(runs_on)] += 1;
            }
        }
        assert!(seen[0] > 0 && seen[1] > 2, "{seen:?} fit and run on");
    });
}

#[test]
fn the_one_in_front_stays_in_sight_however_wide_the_row_gets() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1800., 1000.);
        let n = page.of_every_kind();
        page.keys("a");
        // Within the row, and out of the fade of an edge that more lies past.
        let clear = |page: &mut Page, i: usize| {
            let row = page.at("artifacts-row").unwrap();
            let tile = page.found(format!("artifact-tile-{i}")).unwrap();
            let fade = |end: bool| if end { px(0.) } else { px(crate::scroll::FADE_W) };
            tile.left() - row.left() >= fade(i == 0) && row.right() - tile.right() >= fade(i == n - 1)
        };
        for i in [4, n - 1] {
            let id = page.main.read_with(page.cx, |m, _| m.reading.arts.pieces[i].id.clone());
            page.main.update(page.cx, |m, cx| m.open_artifact(id, cx));
            page.cx.run_until_parked();
            assert!(clear(&mut page, i), "{i} as it was chosen");
            let button = MouseButton::Left;
            // Narrower and let go, wider and put back.
            for (by, lets_go) in [(1500., true), (-600., false)] {
                let from = page.at("artifacts-edge").unwrap().center();
                let to = from + point(px(by), px(0.));
                page.cx.simulate_mouse_down(from, button, Modifiers::none());
                page.cx.simulate_mouse_move(to, button, Modifiers::none());
                page.cx.run_until_parked();
                assert!(clear(&mut page, i), "{i} while the edge is dragged by {by}");
                if !lets_go {
                    page.keys("escape");
                }
                page.cx.simulate_mouse_up(to, button, Modifiers::none());
                page.cx.run_until_parked();
                assert_eq!(page.panel(), Some(page::PANEL_MIN));
                assert!(clear(&mut page, i), "{i} after the edge was dragged by {by}");
            }
            let edge = page.at("artifacts-edge").unwrap().center();
            page.press(edge, 2);
            for w in [2400., page::ROOMY, 1800.] {
                page.wide(w, 1000.);
                assert!(page.panel().is_some() && clear(&mut page, i), "{i} in a window {w} wide");
            }
        }
    });
}

#[test]
fn the_name_of_the_one_in_front_is_cut_only_where_it_stands_alone() {
    in_a_window(|cx| {
        let (mut cut, mut alone, mut whole) = (0, 0, 0);
        for (w, panel) in ROOMS {
            let mut page = page(cx, TEXT, w, 1000.);
            page.main.update(page.cx, |m, _| m.reading.arts.width = panel);
            let n = page.of_every_kind();
            page.opens();
            for i in 0..n {
                let id = page.main.read_with(page.cx, |m, _| m.reading.arts.pieces[i].id.clone());
                page.main.update(page.cx, |m, cx| m.open_artifact(id, cx));
                page.cx.run_until_parked();
                let told = page.at("artifact-told").unwrap();
                let title = page.at("artifact-title").unwrap();
                let name = page.at("artifact-name").unwrap();
                assert!(within(title, told) && within(name, title), "{w}: {i}: {name:?} {title:?} {told:?}");
                let parts = ["artifact-old", "artifact-where", "artifact-count"].map(|part| page.at(part));
                let seen: Vec<_> =
                    parts.into_iter().flatten().filter(|part| part.top() < told.bottom()).collect();
                let all: Vec<_> = [title].into_iter().chain(seen.iter().copied()).collect();
                for two in all.windows(2) {
                    assert!(two[0].right() < two[1].left(), "{w}: {i}: {two:?}");
                }
                assert!(seen.iter().all(|part| within(*part, told)), "{w}: {i}: {seen:?} in {told:?}");
                // A test's letters are all as wide: 0.6 of their size.
                let letters =
                    page.main.read_with(page.cx, |m, _| m.reading.arts.pieces[i].name.chars().count());
                let is_cut = f32::from(name.size.width) + 1. < letters as f32 * 0.6 * crate::theme::FONT_SM;
                assert!(!is_cut || seen.is_empty(), "{w}: {i} is cut for what stands beside it: {seen:?}");
                let (row, tile) =
                    (page.at("artifacts-row").unwrap(), page.found(format!("artifact-tile-{i}")));
                let (left, right) = (tile.unwrap().left() - row.left(), row.right() - tile.unwrap().right());
                let clear = |end: bool| if end { px(0.) } else { px(crate::scroll::FADE_W) };
                let runs_on = n as f32 * 172. > f32::from(row.size.width);
                assert!(!runs_on || left >= clear(i == 0), "{w}: {i} is under the left edge's fade: {left}");
                assert!(!runs_on || right >= clear(i == n - 1), "{w}: {i} is under the right one's: {right}");
                cut += usize::from(is_cut);
                alone += usize::from(seen.is_empty());
                whole += usize::from(seen.len() == parts.iter().flatten().count());
            }
        }
        assert!(
            cut > 0 && alone >= cut && whole > 0,
            "{cut} cut, {alone} alone, {whole} with all beside them"
        );
    });
}

impl Page<'_> {
    /// The page with these pictures kept with its change, each this many pixels large.
    fn shows_pictures(&mut self, sizes: &[(u32, u32)]) {
        let mut change = self.says("Some words.");
        for (n, (w, h)) in sizes.iter().enumerate() {
            let path = self._dir.path().join(format!("shot-{n}.png"));
            image::RgbaImage::new(*w, *h).save(&path).unwrap();
            let (title, branch) = (format!("Shot {n}"), "feat".into());
            let artifact =
                BranchFile { path, title, branch, number: n + 1, used: vec![], stale: None, sent: None };
            change.kept_files.push(artifact);
        }
        self.lands(change);
        self.keys("a");
    }

    /// Where the picture shown large is drawn, and its room.
    fn picture(&mut self) -> (Bounds<Pixels>, Bounds<Pixels>) {
        (self.at("artifact-large").unwrap(), self.at("artifact-stage").unwrap())
    }

    /// Two fingers at `at`, in steps of `delta`.
    fn pinches(&mut self, at: Point<Pixels>, deltas: &[f32]) {
        use gpui::PinchEvent;
        let step = |phase, delta| PinchEvent { position: at, delta, phase, ..Default::default() };
        self.cx.simulate_event(step(TouchPhase::Started, 0.));
        for delta in deltas {
            self.cx.simulate_event(step(TouchPhase::Moved, *delta));
        }
        self.cx.simulate_event(step(TouchPhase::Ended, 0.));
        self.cx.run_until_parked();
    }

    fn scrolls(&mut self, at: Point<Pixels>, x: f32, y: f32) {
        let delta = gpui::ScrollDelta::Pixels(point(px(x), px(y)));
        self.cx.simulate_event(gpui::ScrollEvent { position: at, delta, ..Default::default() });
        self.cx.run_until_parked();
    }
}

/// How far across and down the picture `at` is, in parts of it.
fn part(picture: Bounds<Pixels>, at: Point<Pixels>) -> (f32, f32) {
    let from = at - picture.origin;
    (from.x / picture.size.width, from.y / picture.size.height)
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.003 && (a.1 - b.1).abs() < 0.003
}

#[test]
fn two_fingers_zoom_the_picture_where_they_are_and_move_it_to_its_edges() {
    in_a_window(|cx| {
        let mut page = page(cx, "Some words.", 2560., 1000.);
        page.shows_pictures(&[(3200, 2000), (3200, 1800)]);
        let (fit, room) = page.picture();
        let before = page.places();
        assert!(fit.left() >= room.left() && fit.right() <= room.right(), "{fit:?} in {room:?}");
        let at = fit.origin + point(fit.size.width * 0.3, fit.size.height * 0.4);
        page.pinches(at, &[0.5, 0.5, 0.5, 0.5]);
        let (near_, _) = page.picture();
        assert!(near_.size.width > fit.size.width * 2.5, "{near_:?}");
        assert!(near(part(near_, at), part(fit, at)), "the point stays: {near_:?}");

        page.scrolls(at, -60., -40.);
        let moved = page.picture().0;
        let by = moved.origin - near_.origin;
        assert!((by.x + px(60.)).abs() < px(1.) && (by.y + px(40.)).abs() < px(1.), "both ways: {by:?}");
        page.scrolls(at, 9000., 9000.);
        let first = page.picture().0;
        assert!((first.left() - room.left()).abs() < px(1.) && (first.top() - room.top()).abs() < px(1.));
        page.scrolls(at, -9000., -9000.);
        let last = page.picture().0;
        assert!(
            (last.right() - room.right()).abs() < px(1.) && (last.bottom() - room.bottom()).abs() < px(1.)
        );

        page.pinches(at, &[-0.4, -0.4, -0.4, -0.4]);
        assert_eq!(page.picture().0, fit, "and out again, as it fits");
        for chosen in [false, true] {
            assert_eq!(page.main.read_with(page.cx, |m, _| m.reading.arts.chosen.is_some()), chosen);
            page.pinches(at, &[1.]);
            page.keys("right");
            page.keys("left");
            assert_eq!(page.picture().0, fit, "another one was opened");
        }
        assert_eq!(page.places(), before, "nothing on the page moved");
    });
}

#[test]
fn a_press_fills_the_window_with_what_is_looked_at_and_two_there_go_to_its_own_size_and_back() {
    in_a_window(|cx| {
        let mut page = page(cx, "Some words.", 2000., 1000.);
        page.shows_pictures(&[(4800, 3000)]);
        let (fit, room) = page.picture();
        page.pinches(fit.center(), &[1.]);
        page.scrolls(fit.center(), -90., -70.);
        let looked = part(page.picture().0, room.center());
        page.press(room.center(), 1);
        page.press(room.center(), 2);
        let (large, all) = page.picture();
        assert!(page.at("artifact-filling").is_some() && all.size.width > room.size.width);
        assert!(near(part(large, all.center()), looked), "the same part of it: {looked:?}");
        page.keys("secondary-0");
        let fit = page.picture().0;
        assert!(fit.size.height <= all.size.height);
        let at = fit.origin + point(fit.size.width * 0.5, fit.size.height * 0.5);
        page.press(at, 1);
        page.press(at, 2);
        assert_eq!(page.picture().0.size.width, px(2400.), "at two pixels a point");
        assert!(page.main.read_with(page.cx, |m, _| m.media.viewer.is_none()));
        page.press(at, 1);
        page.press(at, 2);
        assert_eq!(page.picture().0, fit);
    });
}

#[test]
fn the_keys_zoom_what_is_in_front_and_nothing_else() {
    in_a_window(|cx| {
        let mut page = page(cx, "Some words.", 2560., 1000.);
        page.shows_pictures(&[(3200, 2000)]);
        let fit = page.picture().0;
        page.keys("secondary-=");
        page.keys("secondary-+");
        assert!(page.picture().0.size.width > fit.size.width * 1.5);
        page.keys("secondary--");
        page.keys("secondary--");
        page.keys("secondary--");
        assert_eq!(page.picture().0, fit, "never smaller than it fits");
        page.keys("a");
        page.keys("secondary-=");
        page.keys("a");
        assert_eq!(page.picture().0, fit, "it was not in front");
    });
}

/// The place of the text at `at`, and how high its line is.
fn read_at(at: Point<Pixels>) -> (Place, usize, Pixels) {
    let near = murdock_kit::text::nearest(column::artifact(0), at).expect("a text is there");
    (near.spot.at, near.spot.byte, near.shown.size.height)
}

#[test]
fn two_fingers_make_the_letters_of_a_document_larger_and_its_lines_wrap_again() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let long = "Every team sees how much is left before it is cut off. ".repeat(9);
        let some = |from: usize| (from..from + 12).map(|n| format!("{n}. {long}\n\n")).collect::<String>();
        let table = "| Team | Left |\n|---|--:|\n| checkout | 12 |\n| billing | 900 |\n\n";
        page.keeps("plan.md", format!("# Plan\n\n{}{table}{}", some(1), some(20)).as_bytes());
        page.opens();
        let sheet = page.at("artifact-large").unwrap();
        let paper = page.at("artifact-paper").unwrap();
        let cell = |page: &mut Page| page.at("cell-0-1-0").expect("the table is drawn");
        let to_middle = cell(&mut page).center().y - sheet.center().y;
        page.scrolls(sheet.center(), 0., -f32::from(to_middle));
        let was = cell(&mut page);
        let at = was.center();
        page.pinches(at, &[0.3, 0.3, 0.3]);
        let now = cell(&mut page);
        assert!((now.size.height / was.size.height - 1.9).abs() < 0.05, "{was:?} {now:?}");
        assert!(now.contains(&at), "the cell under the fingers stays there: {at:?} {now:?}");
        let grown = page.at("artifact-paper").unwrap();
        assert_eq!(
            (grown.left(), grown.size.width),
            (paper.left(), paper.size.width),
            "nothing goes sideways"
        );
        assert!(grown.size.height > paper.size.height * 2.5, "more lines, each higher: {grown:?}");

        let words = sheet.center() - point(px(0.), px(200.));
        let paragraph = read_at(words).0;
        page.pinches(words, &[-0.1, -0.1]);
        page.pinches(words, &[-0.2]);
        assert_eq!(read_at(words).0, paragraph, "nor does a paragraph as they come together");
        page.keys("secondary-0");
        assert_eq!(page.at("artifact-paper").unwrap().size, paper.size, "as it is written");
        page.keys("secondary-=");
        assert!(page.at("artifact-paper").unwrap().size.height > paper.size.height * 1.2);
        page.scrolls(sheet.center(), 0., 90000.);
        page.pinches(sheet.center(), &[-0.9, -0.9]);
        assert!(
            page.at("artifact-paper").unwrap().size.height > paper.size.height * 0.2,
            "letters stay letters"
        );
        assert_eq!(page.at("artifact-paper").unwrap().top(), paper.top());
    });
}

#[test]
fn two_fingers_make_a_table_larger_round_the_cell_under_them() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let rows = (0..400).map(|i| format!("team-{i},{i},a,b,c,d,e,f\n")).collect::<String>();
        page.kept("usage.csv", format!("team,requests,1,2,3,4,5,6\n{rows}").as_bytes());
        page.opens();
        let at = page.at("artifact-large").unwrap().center();
        page.scrolls(at, -100., -4000.);
        let (cell, _, high) = read_at(at);
        page.pinches(at, &[0.5]);
        let (now, _, higher) = read_at(at);
        assert_eq!(now, cell, "the same cell is under the fingers");
        assert!((higher / high - 1.5).abs() < 0.1, "{high:?} {higher:?}");
        page.scrolls(at, 0., -90000.);
        page.pinches(at, &[-0.6]);
        page.scrolls(at, -90000., 0.);
        let last = murdock_kit::text::words(column::artifact(0));
        let right = read_at(at + point(px(560.), px(0.)));
        assert_eq!(right.0.line, 7, "and its last column, which is past the edge");
        assert!(last.iter().any(|(at, _)| at.item == 400), "its end is drawn at once: {:?}", last.last());
    });
}

/// The keys of the page are those of what fills it, and never move the page that lies under it.
#[test]
fn the_keys_scroll_the_artifact_that_fills_the_page() {
    in_a_window(|cx| {
        let rows = |n: usize| (0..n).map(|i| format!("team-{i},{i}\n")).collect::<String>();
        let files = [
            ("plan.md", "A paragraph of the plan.\n\n".repeat(200)),
            ("usage.csv", rows(300)),
            ("run.log", rows(20_000)),
            ("tall.png", String::new()),
        ];
        for (file, holds) in files {
            let mut page = page(cx, TEXT, 1200., 700.);
            if file == "tall.png" {
                page.shows_pictures(&[(300, 4000)]);
            } else {
                page.kept(file, holds.as_bytes());
                page.opens();
            }
            page.main.update(page.cx, |m, cx| m.fill_artifact(cx));
            page.cx.run_until_parked();
            let at = |page: &Page| {
                page.main.read_with(page.cx, |m, _| {
                    let close = &m.reading.arts.close;
                    let scroll = if file == "plan.md" { close.lines.scroll() } else { &close.scroll };
                    let (down, end) = (scroll.offset().y, scroll.max_offset().y);
                    (-f32::from(down), f32::from(scroll.bounds().size.height), f32::from(end))
                })
            };
            if file == "tall.png" {
                page.keys("end");
                assert_eq!(at(&page).0, 0., "all of it is in sight");
                (0..6).for_each(|_| page.keys("secondary-="));
                page.keys("home");
            }
            let (_, seen, end) = at(&page);
            assert!(end > seen, "{file}: {end} of {seen}");
            page.keys("down");
            let line = at(&page).0;
            assert!((40. ..160.).contains(&line), "{file}, a few lines: {line}");
            page.keys("up");
            assert_eq!(at(&page).0, 0., "{file}");
            for (on, back) in [("pagedown", "pageup"), ("space", "shift-space")] {
                page.keys(on);
                let down = at(&page).0;
                assert!(down < seen - 15. && down > 0.8 * seen, "{file}, {on}: {down} of {seen}");
                page.keys(back);
                assert_eq!(at(&page).0, 0., "{file}, {back}");
            }
            page.keys("end");
            let under = page.main.read_with(page.cx, |m, _| m.reading.detail_view.overview.offset().y);
            assert_eq!(under, px(0.), "{file}: the page under it stands still");
            let (down, _, end) = at(&page);
            assert_eq!(down, end, "{file}");
            page.keys("space");
            assert_eq!(at(&page).0, end, "{file} stops at its end");
            page.keys("home");
            assert_eq!(at(&page).0, 0., "{file}");
        }
    });
}

#[test]
fn space_plays_the_recording_that_was_opened_and_reads_on_once_the_page_is_pressed() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1400., 700.);
        let mut change = page.says(&"A paragraph of the page.\n\n".repeat(200));
        page.keep(&mut change, 1, "demo.mp4", b"no film at all");
        page.loads();
        page.main.update(page.cx, |m, _| m.reading.description_whole = true);
        page.lands(change);
        page.keys("a");
        assert!(page.panel().is_some());
        let stands = |page: &Page| {
            page.main.read_with(page.cx, |m, _| {
                (m.media.film.is_some(), m.reading.detail_view.overview.offset().y < px(0.))
            })
        };
        assert_eq!(stands(&page), (false, false));
        page.keys("space");
        assert_eq!(stands(&page), (true, false), "it plays, and the page stands still");
        page.main.update(page.cx, |m, cx| m.media.close_film(cx));
        let beside = page.at("described-0").unwrap().origin - point(px(20.), px(0.));
        page.press(beside, 1);
        page.keys("space");
        assert_eq!(stands(&page), (false, true), "the page was pressed last");
        page.keys("home");
        page.main.update(page.cx, |m, cx| m.fill_artifact(cx));
        page.cx.run_until_parked();
        page.keys("space");
        assert_eq!(stands(&page), (true, false), "it fills the page");
    });
}

/// Of a table, without a frame between two steps, or low in the box of a short one.
#[test]
fn a_table_is_never_drawn_past_its_ends() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let rows = (0..400).map(|i| format!("team-{i},{i}\n")).collect::<String>();
        page.kept("usage.csv", format!("team,requests\n{rows}").as_bytes());
        page.opens();
        let at = page.at("artifact-large").unwrap().center();
        page.scrolls(at, 0., -90000.);
        let (cell, ..) = read_at(at);
        let step = |delta, phase| gpui::PinchEvent { position: at, delta, phase, ..Default::default() };
        page.main.update(page.cx, |m, cx| {
            m.pinch_artifact(&step(0.1, TouchPhase::Started), cx);
            m.pinch_artifact(&step(0.1, TouchPhase::Moved), cx);
            m.pinch_artifact(&step(0.1, TouchPhase::Moved), cx);
        });
        page.cx.run_until_parked();
        assert_eq!(read_at(at).0, cell, "three steps in one frame");

        page.keys("escape");
        page.kept("short.csv", b"team,requests\nfirst,1\nsecond,2\nthird,3\n");
        page.opens();
        let room = page.at("artifact-large").unwrap();
        let low = point(room.center().x, room.bottom() - px(40.));
        page.main.update(page.cx, |m, cx| {
            m.pinch_artifact(&gpui::PinchEvent { position: low, delta: 0.3, ..Default::default() }, cx);
            assert_eq!(m.reading.arts.close.scroll.offset(), point(px(0.), px(0.)), "it is all there");
        });
    });
}

#[test]
fn the_press_that_brings_a_picture_up_is_no_first_of_two_on_it() {
    in_a_window(|cx| {
        let mut page = page(cx, "Some words.", 760., 900.);
        page.shows_pictures(&[(3200, 2000), (3200, 2000)]);
        page.opens();
        let fit = page.picture().0;
        page.press(fit.center(), 2);
        assert_eq!(page.picture().0, fit, "its tile was pressed twice");
        page.press(fit.center(), 1);
        page.press(fit.center(), 2);
        assert!(page.picture().0.size.width > fit.size.width * 1.5);

        let path = page._dir.path().join("shot-0.png");
        page.main.update(page.cx, |m, cx| m.media.open_viewer(vec![path.clone()], path, cx));
        page.cx.run_until_parked();
        let fit = page.at("viewer-picture").unwrap();
        page.press(fit.center(), 2);
        assert_eq!(page.at("viewer-picture").unwrap(), fit, "nor in the viewer");
        page.press(fit.center(), 1);
        page.press(fit.center(), 2);
        assert!(page.at("viewer-picture").unwrap().size.width > fit.size.width * 1.5);
    });
}

#[test]
fn a_picture_in_the_viewer_keeps_its_middle_as_the_window_changes() {
    in_a_window(|cx| {
        let mut page = page(cx, "Some words.", 1600., 1000.);
        page.shows_pictures(&[(3200, 2000)]);
        let path = page._dir.path().join("shot-0.png");
        page.main.update(page.cx, |m, cx| m.media.open_viewer(vec![path.clone()], path, cx));
        page.cx.run_until_parked();
        page.pinches(point(px(500.), px(400.)), &[1., 1.]);
        let looked = part(page.at("viewer-picture").unwrap(), point(px(800.), px(500.)));
        page.wide(1000., 700.);
        let now = page.at("viewer-picture").unwrap();
        assert!(near(part(now, point(px(500.), px(350.))), looked), "{looked:?}: {now:?}");
        page.scrolls(point(px(500.), px(350.)), -20., 0.);
        let by = page.at("viewer-picture").unwrap().left() - now.left();
        assert!((by + px(20.)).abs() < px(1.), "and moves at once: {by:?}");
    });
}

impl Page<'_> {
    /// What the artifact in front draws, in order.
    fn drawn(&self) -> Vec<String> {
        murdock_kit::text::words(column::artifact(0))
            .into_iter()
            .map(|(_, said)| said.text.to_string())
            .collect()
    }

    fn selects(&mut self, from: Point<Pixels>, to: Point<Pixels>) -> String {
        self.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        self.cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        self.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        self.cx.run_until_parked();
        self.copied()
    }

    fn copied(&self) -> String {
        self.main
            .read_with(self.cx, |m, _| m.selected_text(column::artifact(0)))
            .expect("something is selected")
    }
}

#[test]
fn any_file_that_holds_a_text_opens_in_the_panel_and_one_that_does_not_keeps_its_button() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        for (file, holds, draws) in [
            ("run.log", &b"\x1b[32mok\x1b[0m one\r\n\r\ntwo\n"[..], vec!["ok one", "", "two"]),
            ("answer.json", b"{\n  \"a\": 1\n}", vec!["{", "  \"a\": 1", "}"]),
            ("Makefile", b"all:\n\techo", vec!["all:", "\techo"]),
        ] {
            page.kept(file, holds);
            page.opens();
            assert_eq!(page.drawn(), draws, "{file}");
            assert!(page.at("artifact-outside").is_none(), "{file} is read here");
            page.keys("escape");
        }
        let large = vec![b'x'; (8 << 20) + 1];
        for (file, holds, says) in [
            ("dump.bin", &b"PK\x03\x04\0\0"[..], None),
            ("large.log", &large, Some("It could not be read: it is 9 MB, over the 8 MB this shows.")),
            ("old.txt", b"caf\xe9 ", Some("It could not be read: its text is not UTF-8.")),
            ("empty.txt", b"\n", Some("Nothing to read here")),
        ] {
            page.kept(file, holds);
            page.opens();
            assert!(page.at("artifact-outside").is_some(), "{file}: the system's app may read it");
            assert_eq!(page.at("artifact-unread").is_some(), says.is_some(), "{file}");
            let why = page.main.read_with(page.cx, |m, _| m.no_lines(&m.reading.arts.pieces[0]));
            assert_eq!(why.as_deref(), says, "{file}");
            page.keys("escape");
        }
    });
}

/// Ten logs of 8 MB on one page are not all held in memory.
#[test]
fn a_long_log_is_read_whole_only_once_it_is_shown_large() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let log = |name: &str| (0..20_000).map(|n| format!("{name} {n}\n")).collect::<String>();
        let mut change = page.says(TEXT);
        let second = page.keep(&mut change, 1, "two.log", log("two").as_bytes());
        // The newest is the first tile.
        let (first, _) = page.kept_with(change, 2, "one.log", log("one").as_bytes());
        let seen = |page: &Page, file: &std::path::Path| {
            page.main.read_with(page.cx, |m, _| match m.reading.arts.looked.at(&file.to_string_lossy()) {
                Some(Seen::Start(of)) => (false, of.first(1)[0].to_string()),
                Some(Seen::Lines(of)) => (of.rows(80).len() == 20_000, of.first(1)[0].to_string()),
                _ => panic!("{file:?} was not looked at"),
            })
        };
        assert_eq!(seen(&page, &first), (false, "one 0".into()));
        assert_eq!(seen(&page, &second), (false, "two 0".into()));

        page.opens();
        assert_eq!(page.drawn()[0], "one 0");
        assert_eq!((seen(&page, &first).0, seen(&page, &second).0), (true, false));
        let mut change = page.says(TEXT);
        page.keep(&mut change, 1, "two.log", log("two").as_bytes());
        page.keep(&mut change, 2, "one.log", log("one").as_bytes());
        page.lands(change);
        assert!(seen(&page, &first).0, "it stays read when its page is read again");
        commit_over(&mut page);
        page.cx.run_until_parked();
        page.main.update_in(page.cx, |m, window, cx| m.go_up(window, cx));
        page.cx.run_until_parked();
        assert!(!seen(&page, &first).0, "a commit has nothing of it");
        page.opens();
        assert!(seen(&page, &first).0, "opened once more it is read once more");

        page.keys("right");
        assert_eq!((seen(&page, &first).0, seen(&page, &second).0), (false, true), "one at a time");
        let whole =
            page.main.read_with(page.cx, |m, _| match m.reading.arts.looked.at(&second.to_string_lossy()) {
                Some(Seen::Lines(of)) => std::sync::Arc::downgrade(of),
                _ => panic!("it is read whole"),
            });
        page.keys("escape");
        assert!(!seen(&page, &second).0, "closed, all of it goes");
        assert!(whole.upgrade().is_none(), "and nothing else holds it");
        page.opens();
        assert!(seen(&page, &first).0);
        page.main.update(page.cx, |m, cx| {
            (m.reading.detail_key, m.reading.detail) = (None, None);
            crate::frames::notify(cx);
        });
        page.cx.run_until_parked();
        assert!(!seen(&page, &first).0, "and with its page");
    });
}

#[test]
fn a_log_written_to_while_it_is_open_is_read_again_and_one_that_goes_says_so() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let log = |says: &str, n: usize| (0..n).map(|i| format!("{says} {i}\n")).collect::<String>();
        let (file, _) = page.kept("day.log", log("old", 20_000).as_bytes());
        page.opens();
        let writes = |page: &mut Page, holds: Option<String>| {
            match holds {
                Some(holds) => std::fs::write(&file, holds).unwrap(),
                None => std::fs::remove_file(&file).unwrap(),
            }
            page.cx.executor().advance_clock(super::looked::FOLLOWS);
            page.cx.run_until_parked();
        };
        let all = |page: &mut Page| {
            page.keys("secondary-a");
            page.copied()
        };
        let room = page.at("artifact-large").unwrap();
        let (from, to) = (room.origin + point(px(17.), px(16.)), room.center());
        let took = page.selects(from, to);
        page.scrolls(to, 0., -2_000.);
        let reads = page.drawn();

        writes(&mut page, Some(log("old", 25_000)));
        assert_eq!((page.drawn(), page.copied()), (reads, took), "it grew, and nothing moved");
        assert_eq!(all(&mut page), log("old", 25_000).trim_end());

        page.selects(from, to);
        page.scrolls(to, 0., -1e9);
        writes(&mut page, Some(log("new", 15_000)));
        let drawn = page.drawn();
        assert!(drawn.iter().all(|row| row.starts_with("new ")), "{drawn:?}");
        assert!(drawn.last().unwrap().starts_with("new 14999"), "it shrank, and shows its end");
        let selection = page.main.read_with(page.cx, |m, _| m.code.selection.is_some());
        assert!(!selection, "what was selected is not in it any more");
        assert_eq!(all(&mut page), log("new", 15_000).trim_end());

        // As a log is caught whose writer has sent one half of a letter.
        let half = [log("new", 15_000).as_bytes(), b"gr\xc3"].concat();
        std::fs::write(&file, half).unwrap();
        page.cx.executor().advance_clock(super::looked::FOLLOWS);
        page.cx.run_until_parked();
        assert_eq!(page.drawn(), drawn, "what can be read of it stands until the rest comes");
        writes(&mut page, Some(log("new", 15_000) + "gr\u{fc}n"));
        page.scrolls(to, 0., -1e9);
        assert_eq!(page.drawn().last().unwrap(), "gr\u{fc}n");

        writes(&mut page, None);
        assert_eq!(page.drawn(), [""; 0]);
        let why = |page: &Page| page.main.read_with(page.cx, |m, _| m.no_lines(&m.reading.arts.pieces[0]));
        assert_eq!(why(&page).as_deref(), Some("It could not be read: its file is not here any more."));
        writes(&mut page, Some("back".into()));
        assert_eq!(page.drawn(), ["back"]);
    });
}

#[test]
fn a_table_and_a_page_that_cannot_run_are_read_again_too() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let waits = |page: &mut Page| {
            page.cx.executor().advance_clock(super::looked::FOLLOWS);
            page.cx.run_until_parked();
        };
        let (table, _) = page.kept("usage.csv", b"team,n\nred,1\n");
        page.opens();
        std::fs::write(&table, "team,n\nblue,22\n").unwrap();
        waits(&mut page);
        assert_eq!(page.drawn(), ["team", "n", "blue", "22"]);
        page.keys("escape");

        let (html, shown) = page.keeps("report.html", b"<h1>Fast</h1>");
        page.opens();
        assert_eq!(page.reads(&shown), ["Fast"]);
        std::fs::write(&html, "<h1>Faster yet</h1>").unwrap();
        waits(&mut page);
        assert_eq!(page.reads(&shown), ["Faster yet"]);
        std::fs::remove_file(&html).unwrap();
        waits(&mut page);
        assert_eq!(page.reads(&shown), [""; 0]);
        assert_eq!(page.unread(&shown).as_deref(), Some("its file is not here any more"));
    });
}

#[test]
fn a_log_closed_and_opened_again_is_where_it_was_left() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let log = (0..20_000).map(|n| format!("line {n}\n")).collect::<String>();
        page.kept("day.log", log.as_bytes());
        let tile = page.at("artifact-tile-0").unwrap().center();
        page.opens();
        let room = page.at("artifact-large").unwrap().center();
        page.scrolls(room, 0., -300_000.);
        let left = page.drawn();
        assert!(!left[0].starts_with("line 0"), "{left:?}");
        page.keys("escape");
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        let down = MouseDownEvent { position: tile, button, modifiers, click_count: 1, first_mouse: false };
        page.at_once(down.to_platform_input());
        page.at_once(MouseUpEvent { position: tile, button, modifiers, click_count: 1 }.to_platform_input());
        assert!(page.at("artifact-large").is_some());
        assert_eq!(page.drawn(), [""; 0], "no other lines stand there meanwhile");
        page.cx.run_until_parked();
        assert_eq!(page.drawn(), left);
    });
}

#[test]
fn an_artifact_stepped_away_from_and_back_to_is_where_it_was_left() {
    in_a_window(|cx| {
        let log = (0..20_000).map(|n| format!("line {n}\n")).collect::<String>();
        let plan = (0..1500).map(|n| format!("- line {n}\n")).collect::<String>();
        let wide = (0..400).map(|n| format!("team-{n},{n},a,b,c,d,e,f\n")).collect::<String>();
        for (file, holds) in [("day.log", log), ("plan.md", plan), ("usage.csv", wide)] {
            let mut page = page(cx, TEXT, 1200., 900.);
            let mut change = page.says(TEXT);
            page.keep(&mut change, 1, file, holds.as_bytes());
            page.keep(&mut change, 2, "short.log", b"one\ntwo\n");
            page.loads();
            page.lands(change);
            page.opens();
            let stands = |page: &Page| {
                page.main.read_with(page.cx, |m, _| {
                    let close = &m.reading.arts.close;
                    (m.reading.chosen_at(), close.waits, close.scroll.offset(), close.lines.scroll().offset())
                })
            };
            let steps = |page: &mut Page, by| {
                page.main.update(page.cx, |m, cx| m.step_artifact(by, cx));
                page.cx.run_until_parked();
            };
            if page.main.read_with(page.cx, |m, _| m.reading.arts.pieces[0].id.contains("short")) {
                steps(&mut page, 1);
            } else {
                // As on a wide window, which shows the first before anybody chose.
                page.main.update(page.cx, |m, _| m.reading.arts.chosen = None);
            }
            let room = page.at("artifact-large").unwrap().center();
            page.scrolls(room, 0., -6_000.);
            let left = stands(&page);
            assert!(left.2.y < px(-1000.) || left.3.y < px(-1000.), "{file}: {left:?}");
            steps(&mut page, 1);
            let next = stands(&page);
            assert_eq!((next.2.y, next.3.y), (px(0.), px(0.)), "{file}: the next begins at its top");
            steps(&mut page, -1);
            assert_eq!(stands(&page), left, "{file}");
        }
    });
}

#[test]
fn a_table_with_more_columns_than_fit_fades_where_they_go_on() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let row = |n: usize| (0..12).map(|c| format!("r{n}c{c}")).collect::<Vec<_>>().join(",");
        let rows = (0..400).map(row).collect::<Vec<_>>().join("\n");
        page.kept("usage.csv", rows.as_bytes());
        let cells: Vec<String> = row(0).split(',').map(String::from).collect();
        assert_eq!(
            super::draw::on_a_tile(&cells),
            "r0c0  r0c1  r0c2",
            "its tile starts with the first column"
        );
        page.opens();
        let room = page.at("artifact-large").unwrap();
        let fades = |page: &mut Page| ["fades-left", "fades-right"].map(|edge| page.at(edge).is_some());
        assert_eq!(fades(&mut page), [false, true]);
        let edge = page.at("fades-right").unwrap();
        let high = edge.size.height + px(crate::scroll::ROOM);
        assert!((high - room.size.height).abs() < px(4.), "{edge:?} over its bar in {room:?}");
        page.scrolls(room.center(), 0., -9000.);
        let first = murdock_kit::text::said(column::artifact(0), Place::new(0, 0, 0));
        assert!(first.is_none(), "it scrolls down as well");
        page.scrolls(room.center(), -300., 0.);
        assert_eq!(fades(&mut page), [true, true]);
        page.scrolls(room.center(), -90_000., 0.);
        assert_eq!(fades(&mut page), [true, false]);
    });
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        page.kept("short.csv", b"team,n\nred,1\n");
        page.opens();
        let fades = ["fades-left", "fades-right"].map(|edge| page.at(edge).is_some());
        assert_eq!(fades, [false, false], "all of it shows");
    });
}

#[test]
fn a_part_of_the_first_column_that_does_not_fit_is_seen() {
    for cols in 1..12 {
        let rows = [vec![String::new(); cols]];
        for room in (240..2400).step_by(7).map(|room| room as f32) {
            let wide = super::draw::Sheet::of(&rows, room).size(1.).0;
            let part = (room / (wide / cols as f32)).fract();
            assert!(wide <= room || (part - 0.3).abs() < 0.01, "{part} of one of {cols} in {room}");
        }
    }
}

/// A tile draws six lines, and ten documents of 8 MB are not held for that.
#[test]
fn a_long_document_is_held_whole_only_while_it_is_shown_large() {
    in_a_window(|cx| {
        let lines = |n: usize| (0..n).map(|i| format!("- line {i}\n")).collect::<String>();
        let html = (0..1500).map(|i| format!("<p>line {i}</p>")).collect::<String>();
        for (file, holds) in [("plan.md", lines(1500)), ("report.html", html)] {
            let mut page = page(cx, TEXT, 1200., 900.);
            let (_, shown) = page.keeps(file, holds.as_bytes());
            let held = |page: &Page| page.main.read_with(page.cx, |m, _| m.text_seen(&shown));
            let begins = held(&page);
            assert!((60..200).contains(&begins.len()), "{} blocks of {file}", begins.len());
            page.opens();
            let all = held(&page);
            assert_eq!(all.len(), 1500, "{file}");
            assert_eq!(all[..begins.len()], begins[..], "nothing moves as the rest comes");
            page.keys("escape");
            page.keys("escape");
            assert_eq!(held(&page).len(), begins.len(), "{file} is closed");
        }
    });
}

#[test]
fn a_long_log_shows_how_it_begins_at_once_and_nothing_moves_as_the_rest_comes() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        // A line that is wrapped, one that is not, and a letter where the first read ends.
        let long = "é and it goes on ".repeat(20);
        let all: String =
            (0..20_000).map(|n| format!("{n} {}\n", if n % 7 == 0 { &long } else { "ok" })).collect();
        let (file, _) = page.kept("day.log", all.as_bytes());
        let begins = |page: &Page| {
            page.main.read_with(page.cx, |m, _| match m.reading.arts.looked.at(&file.to_string_lossy()) {
                Some(Seen::Start(of)) => Some(of.rows(80).len()),
                _ => None,
            })
        };
        assert!(begins(&page).is_some());

        let tile = page.at("artifact-tile-0").unwrap().center();
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        let down = MouseDownEvent { position: tile, button, modifiers, click_count: 1, first_mouse: false };
        page.at_once(down.to_platform_input());
        page.at_once(MouseUpEvent { position: tile, button, modifiers, click_count: 1 }.to_platform_input());
        assert!(begins(&page).is_some(), "the rest is still being read");
        let first = page.drawn();
        assert!(first.len() > 20 && all.starts_with(&first[0]), "{first:?}");

        let room = page.at("artifact-large").unwrap();
        let delta = gpui::ScrollDelta::Pixels(point(px(0.), px(-1_234.)));
        let wheel = gpui::ScrollEvent { position: room.center(), delta, ..Default::default() };
        page.at_once(wheel.to_platform_input());
        assert!(begins(&page).is_some(), "the rest is still being read");
        let stands = |page: &Page| page.main.read_with(page.cx, |m, _| m.reading.arts.close.scroll.offset());
        let (at, reads) = (stands(&page), page.drawn());
        assert_eq!(at.y, px(-1_234.));
        page.cx.update(|window, cx| window.dispatch_action(Box::new(crate::SelectAll), cx));
        assert!(page.main.read_with(page.cx, |m, _| m.code.selection.is_none()), "a part is not all of it");
        page.cx.run_until_parked();
        assert_eq!(begins(&page), None, "all of it is read");
        assert_eq!((stands(&page), page.drawn()), (at, reads), "and the same lines stand in the same place");
        page.scrolls(room.center(), 0., -1e9);
        assert!(page.drawn().iter().any(|row| row.starts_with("19999 ")), "down to its end");
    });
}

#[test]
fn a_long_log_that_cannot_be_read_whole_says_so_and_not_how_it_begins() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let mut holds = "ok\n".repeat(40_000).into_bytes();
        holds.extend(b"\xe9 ");
        page.kept("day.log", &holds);
        page.opens();
        // The change is read again with the log in front: both reads are asked for at once.
        let mut change = page.says(TEXT);
        page.keep(&mut change, 1, "day.log", &holds);
        page.lands(change);
        assert!(page.at("artifact-unread").is_some());
        assert_eq!(page.drawn(), [""; 0]);
    });
}

#[test]
fn a_long_log_draws_what_is_in_view_and_is_copied_whole() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let long = "and it goes on ".repeat(30);
        let all: String =
            (0..100_000).map(|n| format!("{n} {}\n", if n % 7 == 0 { &long } else { "ok" })).collect();
        page.kept("day.log", all.as_bytes());
        page.opens();
        let room = page.at("artifact-large").unwrap();
        let (from, to) = (room.origin + point(px(17.), px(16.)), room.center());
        assert!((20..80).contains(&page.drawn().len()), "{} are drawn", page.drawn().len());
        page.press(from + point(px(0.), px(40.)), 3);
        assert_eq!(
            page.copied(),
            all.lines().next().unwrap(),
            "three presses take the line, in all its rows"
        );
        let took = page.selects(from, to);
        assert!(
            all.starts_with(&took) && took.lines().count() > 8,
            "wrapped lines are copied as they are: {took:?}"
        );

        page.scrolls(to, 0., -19.);
        assert!(page.drawn()[0].starts_with("0 "), "the first row still shows its lower part");
        page.scrolls(to, 0., -1_981.);
        let (line, ..) = read_at(to);
        page.pinches(to, &[0.5]);
        assert_eq!(read_at(to).0.item, line.item, "the line under the fingers stays there");
        assert_eq!(page.copied(), took, "and what is selected stays so in other rows");
        page.pinches(to, &[-0.3]);
        page.wide(1500., 900.);
        assert_eq!(page.copied(), took, "nor does another width change it");

        page.scrolls(to, 0., -9_000_000.);
        let last = page.drawn();
        assert!(last.last().is_some_and(|l| l.starts_with("99999 ")), "{:?}", last.last());
        page.keys("secondary-a");
        assert_eq!(page.copied(), all.trim_end(), "all of it, and not what is drawn");
    });
}

/// The description has a first table too, and the button is not that one's.
#[test]
fn a_table_of_a_document_fills_the_window_with_itself() {
    in_a_window(|cx| {
        let mut page = page(cx, TEXT, 1200., 900.);
        let table = "| Region | Starts |\n|---|---|\n| eu-west | Monday |\n";
        page.keeps("plan.md", format!("# Plan\n\n{table}").as_bytes());
        page.opens();
        let grid = page.at("table-0").unwrap().center();
        page.cx.simulate_mouse_move(grid, None, Modifiers::none());
        page.cx.run_until_parked();
        let bar = page.at("table-bar-0").expect("its buttons").center();
        page.press(bar, 1);
        let says = || -> Vec<String> {
            let words = murdock_kit::text::words(column::table(0));
            words.into_iter().map(|(_, said)| said.text.to_string()).collect()
        };
        assert_eq!(says(), ["Region", "Starts", "eu-west", "Monday"]);

        let kept = page.main.read_with(page.cx, |m, _| match m.reading.detail() {
            Some(Load::Ready(c)) => (c.kept.clone(), c.kept_files.clone()),
            _ => unreachable!(),
        });
        let mut change = page.says(TEXT);
        (change.kept, change.kept_files) = kept;
        page.kept_with(change, 2, "other.md", b"| Other |\n|---|\n| one |\n");
        assert_eq!(says(), ["Region", "Starts", "eu-west", "Monday"], "one more artifact changes nothing");

        let change = page.says(TEXT);
        page.lands(change);
        assert_eq!(says(), [""; 0], "it goes with its document");
        assert!(page.main.read_with(page.cx, |m, _| m.dialog().is_none()), "and leaves nothing open");
    });
}

#[gpui::test]
fn a_readme_keeps_its_pictures_in_its_text(cx: &mut TestAppContext) {
    let (main, cx, _, _, _dir) = page_up(cx);
    let mut page = crate::repo_page::tests::made_up(&["README.md"], None);
    page.description = SHOWN.to_string().into();
    let count = |c: &Change| main.read_with(cx, |m, _| m.pieces_of(c).len());
    assert_eq!(count(&page), 0);
    page.repo = None;
    assert_eq!(count(&page), 2, "a change's stand among its artifacts");
}
