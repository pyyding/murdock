//! The keys of every list, pressed in the window.

use super::{
    Load, Main, Pane, Read, detail::read::follows_writes::page_up, keyboard::tests::as_the_window,
    selector::Place, tabs::DetailKey,
};

use gpui::{Entity, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size};
use murdock_core::{forge::Forge, forge::fake::FakeForge, session::CommitRow, stack::of_pull_request};
use std::sync::Arc;

type Up<'a> = (Entity<Main>, &'a mut VisualTestContext, Arc<FakeForge>, tempfile::TempDir);

/// The list at home, of forty-one pull requests of one group.
fn at_home(cx: &mut TestAppContext) -> Up<'_> {
    let (main, cx, fake, _, dir) = page_up(cx);
    cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
    let ids: Vec<u64> = (0..41).map(|n| fake.open_as("ann", &format!("b{n}"), "main")).collect();
    main.update(cx, |m, _| {
        m.settings = None;
        (m.reading.detail_key, m.reading.detail) = (None, None);
        m.nav.place = Place::repo(0);
    });
    cx.simulate_resize(size(px(1440.), px(700.)));
    reads(&main, cx, &fake, &ids);
    (main, cx, fake, dir)
}

pub(super) fn reads(main: &Entity<Main>, cx: &mut VisualTestContext, fake: &FakeForge, ids: &[u64]) {
    let infos: Vec<_> = ids.iter().map(|id| of_pull_request(&fake.get_pr(*id).unwrap(), "main")).collect();
    main.update(cx, |m, cx| {
        m.repos.iter_mut().for_each(|r| r.read = Read::held(Load::Ready(infos.clone())));
        m.rebuild_list();
        crate::frames::notify(cx);
    });
    cx.run_until_parked();
}

/// The pull requests listed, top to bottom, with the row each is.
fn listed(main: &Entity<Main>, cx: &VisualTestContext) -> Vec<(usize, u64)> {
    main.read_with(cx, |m, _| {
        let Load::Ready(rows) = m.home.shown() else { return Vec::new() };
        let id = |r: &super::list::Row| Some(r.branches().first()?.pr.as_ref()?.id);
        rows.iter().enumerate().filter_map(|(ix, r)| Some((ix, id(r)?))).collect()
    })
}

fn marked(main: &Entity<Main>, cx: &VisualTestContext) -> usize {
    main.read_with(cx, |m, _| m.home.cursor.resting())
}

fn presses(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        crate::held::tests::up(cx, key);
    }
    cx.run_until_parked();
}

/// The same, all of them in the group they are in, which it opens as a person does.
fn in_the_group(cx: &mut TestAppContext) -> Up<'_> {
    let (main, cx, fake, dir) = at_home(cx);
    presses(cx, "end enter");
    assert_eq!(listed(&main, cx).len(), 41);
    (main, cx, fake, dir)
}

/// At home the keys go from the last row shown to "View all", never onto one that is not shown. The group stays
/// open around a pull request that is opened from it, and the way back from it is where it was opened.
#[test]
fn the_keys_open_a_long_group_and_leave_it() {
    as_the_window(|cx| {
        let (main, cx, _, _dir) = at_home(cx);
        let stands = |cx: &VisualTestContext| {
            main.read_with(cx, |m, _| {
                let alone = m.home.list_filter.alone.map(|a| a.count);
                (alone, m.home.cursor.resting(), m.home.scroll.offset().y)
            })
        };
        let rows = listed(&main, cx);
        assert_eq!(rows.len(), 5, "the group is cut");
        for (ix, _) in &rows {
            assert_eq!(marked(&main, cx), *ix);
            presses(cx, "down");
        }
        // In a low window the row is far down.
        cx.simulate_resize(size(px(1440.), px(260.)));
        presses(cx, "down");
        let left = stands(cx);
        assert_eq!((left.0, left.1), (None, rows[4].0 + 1), "on View all, and no further");
        assert!(left.2 < px(0.));

        for back in ["escape", "arrow", "mouse"] {
            presses(cx, "enter");
            assert_eq!(stands(cx), (Some(41), 0, px(0.)), "all of it, from its top");
            presses(cx, "end");
            let at = stands(cx);
            presses(cx, "enter");
            assert!(main.read_with(cx, |m, _| !m.at_home()), "a pull request is open");
            presses(cx, "escape");
            assert_eq!(stands(cx), at, "back in the group, where it was left");
            match back {
                "escape" => presses(cx, "escape"),
                "arrow" => {
                    let way = cx.debug_bounds("button leave-group").expect("the way back").center();
                    cx.simulate_click(way, gpui::Modifiers::none());
                    // The pointer is then on a row of its own.
                    main.update(cx, |m, _| m.home.cursor.land(left.1));
                }
                _ => main.update_in(cx, |m, window, cx| m.page_back(window, cx)),
            }
            cx.run_until_parked();
            assert_eq!(stands(cx), left, "{back}");
        }
        // A search in the group is left first.
        presses(cx, "enter");
        main.update_in(cx, |m, window, cx| m.search_list(window, cx));
        cx.simulate_input("b40");
        cx.run_until_parked();
        assert_eq!((listed(&main, cx).len(), stands(cx).0), (1, Some(41)), "the count is of the group");
        presses(cx, "escape");
        assert_eq!((listed(&main, cx).len(), stands(cx).0), (41, Some(41)));
        presses(cx, "escape");
        assert_eq!(stands(cx), left);
    });
}

/// The repository's page counts what it has in flight, not what the list shows of it.
#[test]
fn a_repositorys_page_counts_what_the_list_leaves_out() {
    as_the_window(|cx| {
        let (main, cx, _, _dir) = at_home(cx);
        assert_eq!((listed(&main, cx).len(), main.read_with(cx, |m, _| m.ways_of(0).len())), (5, 41));
    });
}

/// Whatever was scrolled, another list starts at its top.
#[test]
fn a_changed_list_opens_at_its_top() {
    as_the_window(|cx| {
        let (main, cx, _, _dir) = in_the_group(cx);
        use super::filter::{Reach, View};
        use murdock_core::forge::filter::Filter;
        type Changes = fn(&mut Main, &mut gpui::Context<Main>);
        // The first of them leave a group that is shown alone.
        const LEAVE: usize = 4;
        let ways: [(&str, Changes); LEAVE + 2] = [
            ("a view", |m, cx| m.set_view(View::Merged, cx)),
            ("and back", |m, cx| m.set_view(View::InFlight, cx)),
            ("every repository", |m, cx| m.set_place(Place::ALL, cx)),
            ("a connection", |m, cx| m.scope_to(None, cx)),
            ("the branches of origin", |m, cx| m.set_reach(Reach::Remote, cx)),
            ("narrowed", |m, cx| m.set_refine(Filter::parse("author:ann"), cx)),
        ];
        for (n, (what, changes)) in ways.into_iter().enumerate() {
            main.update(cx, |m, cx| {
                if n < LEAVE {
                    m.view_group(murdock_core::stack::Turn::Yours, cx);
                }
                m.home.scroll.set_offset(point(px(0.), px(-400.)));
                changes(m, cx);
                assert_eq!(m.home.scroll.offset().y, px(0.), "{what}");
                assert_eq!(m.home.list_filter.alone, None, "{what}");
            });
        }
    });
}

#[test]
fn the_keys_walk_the_list_at_home() {
    as_the_window(|cx| {
        let (main, cx, _, _dir) = in_the_group(cx);
        let rows: Vec<usize> = listed(&main, cx).into_iter().map(|(ix, _)| ix).collect();
        let (first, last) = (rows[0], rows[rows.len() - 1]);
        let down = |cx: &VisualTestContext| main.read_with(cx, |m, _| -f32::from(m.home.scroll.offset().y));
        let in_view = |cx: &VisualTestContext| {
            main.read_with(cx, |m, _| {
                let Load::Ready(rows) = m.home.shown() else { panic!("no list") };
                let (tops, ix) = (super::groups::Tops::of(rows), m.home.cursor.resting());
                let from = -f32::from(m.home.scroll.offset().y);
                let to = from + f32::from(m.home.scroll.bounds().size.height);
                assert!(tops.top(ix) >= from - 0.5 && tops.top(ix + 1) <= to + 0.5, "row {ix} is in view");
            })
        };
        for (key, at) in [("end", last), ("down", last), ("home", first), ("up", first)] {
            presses(cx, key);
            assert_eq!(marked(&main, cx), at, "{key}");
            in_view(cx);
        }
        presses(cx, "pagedown");
        let page = marked(&main, cx);
        assert!((4..30).contains(&(page - first)), "a page is what is seen: {page}");
        in_view(cx);
        presses(cx, "pagedown");
        in_view(cx);
        presses(cx, "pageup pageup");
        assert_eq!(marked(&main, cx), first, "as far back as it went");

        presses(cx, "down down");
        let (at, was) = (marked(&main, cx), down(cx));
        let wheel = ScrollEvent {
            position: point(px(700.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-300.))),
            ..Default::default()
        };
        cx.simulate_event(wheel);
        cx.run_until_parked();
        assert!(down(cx) > was + 100., "the wheel scrolls it");
        assert_eq!(marked(&main, cx), at, "and leaves the mark");
        presses(cx, "down");
        in_view(cx);
    });
}

#[test]
fn a_row_that_goes_gives_its_mark_to_the_next() {
    as_the_window(|cx| {
        let (main, cx, fake, _dir) = in_the_group(cx);
        presses(cx, "down down down down");
        let mut ids: Vec<u64> = listed(&main, cx).into_iter().map(|(_, id)| id).collect();
        let of = |cx: &VisualTestContext| {
            let at = marked(&main, cx);
            listed(&main, cx).into_iter().find(|(ix, _)| *ix == at).map(|(_, id)| id)
        };
        let was = ids.iter().position(|id| Some(*id) == of(cx)).unwrap();
        // The next one goes with it.
        let to = ids[was + 2];
        ids.drain(was..was + 2);
        reads(&main, cx, &fake, &ids);
        assert_eq!(of(cx), Some(to));
        presses(cx, "end");
        let last = ids.pop();
        assert_eq!(of(cx), last);
        reads(&main, cx, &fake, &ids);
        assert_eq!(of(cx), ids.last().copied(), "there is none after it");
    });
}

pub(super) fn commit(n: usize) -> CommitRow {
    use murdock_core::git::{Commit, CommitMessage};
    CommitRow {
        commit: Commit {
            sha: format!("{n:040x}"),
            author: "Ada".into(),
            date: String::new(),
            message: CommitMessage { subject: format!("Commit {n}"), body: String::new() },
        },
        unpushed: false,
    }
}

/// A pull request with more to read than its page shows, in front, and how far down it is.
fn reading(cx: &mut TestAppContext) -> (Up<'_>, impl Fn(&VisualTestContext) -> f32) {
    let (main, cx, fake, id, dir) = page_up(cx);
    cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
    main.update(cx, |m, cx| {
        let mut c = crate::change::tests::pr_change(Vec::new());
        c.pr = Some(fake.get_pr(id).unwrap());
        c.description = "Words to scroll past.\n\n".repeat(120).into();
        (m.settings, m.reading.description_whole) = (None, true);
        m.deliver(&DetailKey::Pr { repo: 0, id }, Ok(c), cx);
        m.reading.set_pane(Pane::Overview);
        crate::frames::notify(cx);
    });
    cx.simulate_resize(size(px(1440.), px(700.)));
    cx.run_until_parked();
    let page = main.clone();
    let down = move |cx: &VisualTestContext| {
        page.read_with(cx, |m, _| -f32::from(m.reading.detail_view.overview.offset().y))
    };
    ((main, cx, fake, dir), down)
}

#[test]
fn the_keys_scroll_the_page_of_a_pull_request() {
    as_the_window(|cx| {
        let ((main, cx, ..), down) = reading(cx);
        let (seen, end) = main.read_with(cx, |m, _| {
            let page = &m.reading.detail_view.overview;
            (f32::from(page.bounds().size.height), f32::from(page.max_offset().y))
        });
        assert!(end > 3. * seen, "{end}, {seen}");
        presses(cx, "down");
        let line = down(cx);
        assert!((40. ..160.).contains(&line), "a few lines: {line}");
        presses(cx, "up");
        assert_eq!(down(cx), 0.);
        for (on, back) in [("pagedown", "pageup"), ("space", "shift-space")] {
            presses(cx, on);
            let page = down(cx);
            assert!(page < seen - 20. && page > 0.8 * seen, "{on}: {page} of {seen}");
            presses(cx, back);
            assert_eq!(down(cx), 0., "{back}");
            presses(cx, back);
            assert_eq!(down(cx), 0., "{back} at the top");
        }
        presses(cx, "end");
        assert_eq!(down(cx), end);
        presses(cx, "space");
        assert_eq!(down(cx), end, "it stops at its end");
        presses(cx, "home");
        assert_eq!(down(cx), 0.);
        main.read_with(cx, |m, _| assert!(m.reading.pane == Pane::Overview));
    });
}

/// Everything else that hears these keys hears them alone.
#[test]
fn a_key_of_what_is_on_the_page_or_over_it_does_not_scroll_it() {
    as_the_window(|cx| {
        let ((main, cx, ..), down) = reading(cx);
        let all = ["down", "pagedown", "space", "shift-space", "end"];
        type Does = fn(&mut Main, &mut gpui::Window, &mut gpui::Context<Main>);
        let over: [(&str, Does); 5] = [
            ("a comment", |m, window, cx| m.open_composer(None, window, cx)),
            ("a menu", |m, window, cx| {
                let copy = super::menu::MenuAct::Copy { what: "name".into(), text: "feat".into() };
                m.raise_menu(point(px(300.), px(300.)), vec![("Copy".into(), copy)], window, cx)
            }),
            ("a dialog", |m, window, cx| m.open_review(None, window, cx)),
            ("Settings", |m, window, cx| m.open_settings(None, window, cx)),
            ("History", |m, window, cx| m.open_history(window, cx)),
        ];
        for (what, opens) in over {
            for key in all {
                main.update_in(cx, |m, window, cx| {
                    opens(m, window, cx);
                    crate::frames::notify(cx);
                });
                cx.run_until_parked();
                let was = down(cx);
                presses(cx, key);
                crate::held::tests::up(cx, key);
                assert_eq!(down(cx), was, "{key} in {what}");
                main.update_in(cx, |m, window, cx| {
                    (m.composer, m.settings) = (None, None);
                    m.sheet.shut();
                    m.menu = Default::default();
                    m.close_history(cx);
                    m.leave_field(window, cx);
                    m.reading.detail_view.overview.set_offset(Default::default());
                    crate::frames::notify(cx);
                });
                cx.run_until_parked();
            }
        }
        presses(cx, "tab");
        assert!(cx.debug_bounds("ring").is_some(), "a control has the keyboard");
        let was = down(cx);
        presses(cx, "space");
        assert_eq!(down(cx), was, "Space presses it");
    });
}
