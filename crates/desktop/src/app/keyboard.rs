//! Whatever opens over the page gives the keyboard back when it closes, and a dialog keeps it as long as it is
//! up: the kit does both (`murdock_kit::dialog`), told here, once a frame is up, what is over which page. So a card
//! neither remembers what had the keyboard nor gives it away as it closes.

use super::{Layer, Load, Main, Pane, selector::Place, tabs::DetailKey};
use gpui::{App, Context, Window};

pub(super) type Keyboard = murdock_kit::dialog::Dialogs<Layer, Front>;

#[derive(Clone, PartialEq)]
pub(super) struct Front {
    page: Option<DetailKey>,
    pane: Pane,
    file: Option<usize>,
    place: Place,
    settings: bool,
    history: bool,
}

/// What a card or a menu hangs over, and which of them are up.
#[derive(PartialEq)]
pub(super) struct Under {
    front: Front,
    /// The file in front, once it is read.
    path: Option<gpui::SharedString>,
    dialog: Option<Layer>,
    /// An artifact fills the window.
    filled: bool,
    /// The search in the code is open.
    find: bool,
}

/// What hangs over the page at one place of it.
const HANGS: [Layer; 6] =
    [Layer::Dropdown, Layer::Menu, Layer::Peek, Layer::ReviewerPick, Layer::Against, Layer::Reviewer];

pub(super) fn watch(focus: &gpui::FocusHandle, window: &Window, cx: &mut App) -> Keyboard {
    let dialogs = Layer::ALL.iter().copied().filter(|layer| layer.is_dialog());
    Keyboard::new(dialogs, focus.clone(), crate::field::typing, window, cx)
}

impl Main {
    fn front(&self) -> Front {
        Front {
            page: self.reading.detail_key.clone(),
            pane: self.reading.pane,
            // The file is the page only while its code is in front.
            file: self.reading.detail().filter(|_| self.reading.pane == Pane::Files).and_then(|c| match c {
                Load::Ready(c) => self.reading.detail_view.current_file(c),
                _ => None,
            }),
            place: self.nav.place.clone(),
            settings: self.settings.is_some(),
            history: self.history.history_view,
        }
    }

    fn path_in_front(&self) -> Option<gpui::SharedString> {
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let file = self.reading.detail_view.current_file(c)?;
        c.file_list.get(file).map(|f| f.path.clone())
    }

    /// A card or a menu goes with what it was opened over: another page, file, dialog or search took its place.
    pub(super) fn shut_left_behind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shut_fold_of_no_parent(cx);
        let mut under = Under {
            front: Front { file: None, ..self.front() },
            path: self.path_in_front(),
            dialog: self.dialog(),
            filled: self.reading.artifact_fills(),
            find: self.find_here(window, cx).is_some(),
        };
        // A page that has been read by now, or is read anew, is the same page.
        if let Some((was, _)) = &mut self.window.hangs {
            match &under.path {
                Some(_) => was.path = was.path.take().or_else(|| under.path.clone()),
                None => under.path = was.path.clone(),
            }
        }
        if let Some((_, up)) = self.window.hangs.take_if(|(was, _)| *was != under) {
            for layer in up.into_iter().filter(|l| self.is_up(*l)).collect::<Vec<_>>() {
                self.close_layer(layer, window, cx);
            }
        }
        let up: Vec<Layer> = HANGS.into_iter().filter(|l| self.is_up(*l)).collect();
        self.window.hangs = (!up.is_empty()).then_some((under, up));
    }

    /// One more repository is listed, or one less, and it is the same list all the same: what hangs over it stays.
    pub(super) fn still_over_the_list(&mut self) {
        if let Some((under, _)) = &mut self.window.hangs {
            under.front.place = self.nav.place.clone();
        }
    }

    /// For a field of the page that closes, or that has said all it was asked: the keys are the window's.
    pub(crate) fn leave_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window.keyboard.leave(true);
        window.focus(&self.focus, cx);
    }

    /// A key of the page goes on from a button the person had tabbed to, whose Enter is the page's again.
    pub(super) fn leave_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if murdock_kit::control::here(window) {
            self.leave_field(window, cx);
        }
    }

    /// Has the frame being drawn judged: who has the keyboard once it is up.
    pub(super) fn keyboard_follows(&mut self, window: &Window, cx: &mut Context<Self>) {
        let up = Layer::ALL.iter().copied().filter(|l| self.is_up(*l)).collect();
        self.window.keyboard.frame(up, self.front());
        crate::field::once_drawn(window, cx, Self::settle_keyboard);
    }

    pub(super) fn settle_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window.keyboard.settle(window, cx);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{Layer, Main, Pane, Read, detail::read::follows_writes::page_up, tabs::DetailKey};
    use crate::{
        change::Change,
        field::TextField,
        select::{Selection, Spot, column},
    };
    use gpui::{
        Context, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, Window, point, px,
    };
    use proptest::{prelude::*, test_runner::TestRunner};

    type Opens = fn(&mut Main, &mut Window, &mut Context<Main>);

    fn menu(m: &mut Main, window: &mut Window, cx: &mut Context<Main>) {
        let items = vec![(
            "Copy".into(),
            crate::app::menu::MenuAct::Copy { what: "name".into(), text: "feat".into() },
        )];
        m.raise_menu(gpui::point(gpui::px(300.), gpui::px(300.)), items, window, cx);
    }

    fn rewrite(m: &mut Main, _: &mut Window, _: &mut Context<Main>) {
        use murdock_core::stack::{RewritesShared, Shared};
        let refused = RewritesShared { branch: "main".into(), kind: Shared::Trunk, lost: Vec::new() };
        let branch = "main".into();
        m.running.rewrite.open(crate::app::stacksetup::RewriteAsk { repo: 0, branch, refused });
    }

    const OPENS: [(Layer, Opens); 9] = [
        (Layer::Palette, |m, window, cx| m.toggle_palette(window, cx)),
        (Layer::Keys, |m, _, _| m.window.keys_open = true),
        (Layer::About, |m, window, cx| m.open_about(window, cx)),
        (Layer::Menu, menu),
        (Layer::Dropdown, |m, window, cx| m.toggle_picker(window, cx)),
        (Layer::Review, |m, window, cx| m.open_review(None, window, cx)),
        (Layer::Merge, |m, _, cx| m.open_merge_preview(cx)),
        (Layer::Rewrite, rewrite),
        (Layer::Decline, |m, _, cx| m.ask_decline(0, m.reading.detail_pr().unwrap(), cx)),
    ];

    fn up(cx: &mut TestAppContext) -> (Entity<Main>, &mut VisualTestContext, Entity<TextField>, impl Drop) {
        let (main, cx, fake, _, dir) = page_up(cx);
        fake.set_draft("feat", false);
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        main.update_in(cx, |m, window, cx| {
            m.settings = None;
            m.open_composer(None, window, cx)
        });
        cx.run_until_parked();
        let comment = main.read_with(cx, |m, _| m.composer.as_ref().unwrap().input.clone());
        (main, cx, comment, dir)
    }

    fn open(main: &Entity<Main>, cx: &mut VisualTestContext, (layer, opens): (Layer, Opens)) {
        main.update_in(cx, |m, window, cx| {
            opens(m, window, cx);
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        main.read_with(cx, |m, _| assert!(m.top_layer() == Some(layer), "{layer:?} is up"));
    }

    fn typed(field: &Entity<TextField>, cx: &mut VisualTestContext) -> String {
        cx.simulate_input("x");
        cx.run_until_parked();
        field.update(cx, |f, cx| {
            let text = f.text(cx);
            f.set_text("", cx);
            text
        })
    }

    /// Changes the window, and lets it draw and settle.
    pub(in crate::app) fn does<R>(
        main: &gpui::Entity<Main>,
        cx: &mut VisualTestContext,
        f: impl FnOnce(&mut Main, &mut gpui::Window, &mut gpui::Context<Main>) -> R,
    ) -> R {
        let done = main.update_in(cx, |m, window, cx| {
            crate::frames::notify(cx);
            f(m, window, cx)
        });
        cx.run_until_parked();
        done
    }

    /// On the stack a window draws on: a debug build nests a page with a comment deeper than a test thread has.
    pub(in crate::app) fn as_the_window(test: impl FnOnce(&mut TestAppContext) + Send) {
        murdock_core::work::run(|| {
            let mut cx = TestAppContext::single();
            test(&mut cx);
            cx.run_until_parked();
            cx.update(|cx| cx.quit());
            cx.run_until_parked();
        });
    }

    /// Parts of a control that keep their places whatever its number, sign or state is.
    pub(in crate::app) struct Still {
        parts: Vec<&'static str>,
        pub(in crate::app) stood: Option<Vec<gpui::Bounds<gpui::Pixels>>>,
    }

    impl Still {
        pub(in crate::app) fn of(parts: &[&'static str]) -> Self {
            Self { parts: parts.to_vec(), stood: None }
        }

        /// Each part is there and stands where it did the first time.
        pub(in crate::app) fn holds(
            &mut self,
            cx: &mut VisualTestContext,
            when: impl std::fmt::Display,
        ) -> &[gpui::Bounds<gpui::Pixels>] {
            let stands = |p: &&'static str| cx.debug_bounds(p).unwrap_or_else(|| panic!("no {p}, {when}"));
            let now: Vec<_> = self.parts.iter().map(stands).collect();
            let stood = self.stood.get_or_insert_with(|| now.clone());
            for (part, (was, is)) in self.parts.iter().zip(stood.iter().zip(&now)) {
                assert_eq!(was, is, "{part} moved, {when}");
            }
            stood
        }
    }

    #[test]
    fn what_closes_gives_the_keyboard_back() {
        as_the_window(gives_back);
    }

    /// The law, for each dialog that can be opened here: it has the keyboard as it opens, and Tab goes round in it
    /// and comes back to where it was, the other way round with Shift.
    #[test]
    fn tab_stays_in_each_dialog_and_goes_round() {
        as_the_window(|cx| {
            let (main, cx, _, _dir) = up(cx);
            // Tab takes the row that is lit in the palette, which has nothing else to go to.
            let round = |layer: Layer| layer.is_dialog() && layer != Layer::Palette;
            for opens in OPENS.into_iter().filter(|(layer, _)| round(*layer)) {
                // The merge dialog takes the keyboard from nobody who is typing.
                main.update_in(cx, |m, window, cx| m.leave_field(window, cx));
                open(&main, cx, opens);
                let layer = opens.0;
                let at = |cx: &mut VisualTestContext| {
                    cx.update(|window, cx| {
                        let top =
                            murdock_kit::dialog::top(window).unwrap_or_else(|| panic!("{layer:?} is drawn"));
                        assert!(top.contains_focused(window, cx), "{layer:?} has the keyboard");
                        window.focused(cx)
                    })
                };
                let start = at(cx);
                let mut round = vec![start.clone()];
                let goes = |cx: &mut VisualTestContext, key| {
                    cx.simulate_keystrokes(key);
                    cx.run_until_parked();
                    at(cx)
                };
                loop {
                    let next = goes(cx, "tab");
                    if next == start {
                        break;
                    }
                    assert!(!round.contains(&next) && round.len() < 50, "{layer:?} goes round");
                    round.push(next);
                }
                round.reverse();
                for was in round {
                    assert!(goes(cx, "shift-tab") == was, "{layer:?} goes back the same way");
                }
                escapes(cx);
                cx.run_until_parked();
                main.read_with(cx, |m, _| assert!(m.top_layer() != Some(layer), "Escape closes {layer:?}"));
            }
        });
    }

    /// The next frame, so much later.
    pub(in crate::app) fn later(cx: &mut VisualTestContext, ms: u64) {
        cx.executor().advance_clock(std::time::Duration::from_millis(ms));
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.refresh();
        });
        cx.run_until_parked();
    }

    /// The law, for each dialog but the palette: closed, it is seen to go with what it said, while the
    /// keyboard is back already, and after its time nothing of it is left.
    #[test]
    fn each_dialog_goes_with_what_it_said() {
        as_the_window(|cx| {
            let (main, cx, comment, _dir) = up(cx);
            // The palette has no motion.
            let goes = |layer: Layer| layer.is_dialog() && layer != Layer::Palette;
            for opens in OPENS.into_iter().filter(|(layer, _)| goes(*layer)) {
                let layer = opens.0;
                open(&main, cx, opens);
                (0..10).for_each(|_| later(cx, 30));
                assert_eq!(cx.debug_bounds("leaves"), None, "{layer:?} is up");
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                assert!(cx.debug_bounds("leaves").is_some(), "{layer:?} is seen to go");
                assert_eq!(typed(&comment, cx), "x", "{layer:?} gave the keyboard back at once");
                later(cx, 30);
                assert!(cx.debug_bounds("leaves").is_some(), "{layer:?} is still on its way");
                (0..5).for_each(|_| later(cx, 30));
                assert_eq!(cx.debug_bounds("leaves"), None, "{layer:?} is gone");
                main.update(cx, |m, cx| {
                    m.sweep_dialogs(cx);
                    let left = m.about.drawn().is_some()
                        || m.sheet.drawn().is_some()
                        || m.running.rewrite.drawn().is_some()
                        || m.running.decline.drawn().is_some()
                        || m.running.merge.drawn().is_some();
                    assert!(!left, "nothing is kept of {layer:?}");
                });
            }
        });
    }

    /// The field of a picker says what it said until the picker is gone.
    #[test]
    fn a_picker_goes_with_the_words_of_its_field() {
        as_the_window(|cx| {
            let (main, cx, _, _dir) = up(cx);
            for typed in ["", "bil"] {
                open(&main, cx, OPENS[4]);
                (0..10).for_each(|_| later(cx, 30));
                cx.simulate_input(typed);
                later(cx, 30);
                let stood = cx.debug_bounds("field Find a repository");
                assert!(stood.is_some());
                cx.simulate_keystrokes("escape");
                for ms in [0, 30] {
                    later(cx, ms);
                    assert_eq!(cx.debug_bounds("field Find a repository"), stood);
                }
                (0..5).for_each(|_| later(cx, 30));
            }

            // A choice turns the window, and the rows of what leaves keep their marks.
            use super::super::{place::Place, selector::Pick};
            does(&main, cx, |m, _, cx| {
                m.switch_tab(None, cx);
                m.nav.place = Place::repo(0);
            });
            open(&main, cx, OPENS[4]);
            (0..10).for_each(|_| later(cx, 30));
            let place = |m: &Main| m.home.more_stands.shows(false, || None).unwrap().place.clone();
            let was = main.read_with(cx, |m, _| place(m));
            does(&main, cx, |m, window, cx| m.take_pick(Pick::All, window, cx));
            later(cx, 30);
            main.read_with(cx, |m, cx| {
                assert!(m.home.more.drawn(cx).is_some() && !m.home.more.is_up());
                assert!(m.place_shown() == Place::ALL && was != Place::ALL && place(m) == was);
            });
        });
    }

    #[derive(Debug, Clone)]
    enum Act {
        Opens(usize),
        Escape,
        /// The comment is folded away under what is over it.
        Folds,
        Turns(Pane),
        Tabs(&'static str),
    }

    fn acts() -> impl Strategy<Value = Vec<Act>> {
        let act = prop_oneof![
            4 => (0..OPENS.len()).prop_map(Act::Opens),
            3 => Just(Act::Escape),
            1 => Just(Act::Folds),
            1 => prop_oneof![Just(Pane::Overview), Just(Pane::Files)].prop_map(Act::Turns),
            2 => prop_oneof![Just("tab"), Just("shift-tab")].prop_map(Act::Tabs),
        ];
        prop::collection::vec(act, 1..9)
    }

    /// The law: whatever opened and closed over the page, in any order, a letter typed once nothing is up
    /// goes to the comment or, if that was folded or left meanwhile, to the window, whose keys then work.
    fn never_lost(cx: &mut TestAppContext, acts: &[Act]) {
        let (main, cx, comment, _dir) = up(cx);
        let only = |cx: &mut VisualTestContext| {
            let top = main.read_with(cx, |m, _| m.top_layer());
            top.is_none() || top == Some(Layer::Composer)
        };
        let mut kept = true;
        for act in acts {
            let over = !only(cx);
            main.update_in(cx, |m, window, cx| {
                match *act {
                    Act::Opens(n) => OPENS[n].1(m, window, cx),
                    Act::Folds if over => m.composer = None,
                    Act::Turns(pane) if over => m.reading.set_pane(pane),
                    _ => {}
                }
                crate::frames::notify(cx);
            });
            kept &= !matches!(act, Act::Tabs(_))
                && (!over || !matches!(act, Act::Folds | Act::Turns(Pane::Files)));
            if let Act::Tabs(key) = act {
                presses(cx, key);
            }
            if over && matches!(act, Act::Escape) {
                escapes(cx);
            }
            cx.run_until_parked();
        }
        for _ in 0..2 * OPENS.len() {
            if !only(cx) {
                escapes(cx);
                cx.run_until_parked();
            }
        }
        assert!(only(cx), "Escape closes all of it");
        if kept {
            assert_eq!(typed(&comment, cx), "x", "the comment has the keyboard");
            return;
        }
        cx.simulate_keystrokes("?");
        cx.run_until_parked();
        let there = cx.update(|window, cx| main.read(cx).focus.contains_focused(window, cx));
        assert!(there, "the keys reach the window");
    }

    /// Held, it repeats, and that closes nothing more.
    fn escapes(cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("escape");
        cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("escape").unwrap() });
    }

    #[test]
    fn whatever_opened_and_closed_the_keyboard_is_where_it_was() {
        let config = ProptestConfig { cases: 24, failure_persistence: None, ..Default::default() };
        let held = TestRunner::new(config).run(&acts(), |acts| {
            as_the_window(|cx| never_lost(cx, &acts));
            Ok(())
        });
        held.unwrap_or_else(|why| panic!("{why}"));
    }

    fn words(m: &mut Main, _: &mut gpui::Window, cx: &mut gpui::Context<Main>) {
        use murdock_core::{review::words::Unsent, stack::PrField};
        let Some(crate::app::Load::Ready(c)) = m.reading.detail_mut() else { return };
        c.words = Unsent::after(None, c.pr.as_ref().unwrap(), PrField::Title, Some("Another"));
        m.open_words(cx);
    }

    /// The law: ⌘W closes the one thing on top and leaves all under it, the window and its tabs too.
    #[test]
    fn closing_by_key_takes_only_what_lies_on_top() {
        as_the_window(|cx| {
            let (main, cx, _, _dir) = up(cx);
            main.update(cx, |m, cx| m.close_composer(cx));
            let seen = |m: &Main| {
                let up: Vec<Layer> = Layer::ALL.iter().copied().filter(|l| m.is_up(*l)).collect();
                let tabs: Vec<_> = m.tabs.iter().map(|t| t.id).collect();
                (up, m.front(), m.active, tabs, m.reading.artifact_fills())
            };
            let over: Vec<(String, Opens)> = OPENS
                .into_iter()
                .map(|(layer, opens)| (format!("{layer:?}"), opens))
                .chain([
                    ("Onboarding".into(), (|m, window, cx| m.open_onboarding(window, cx)) as Opens),
                    ("Settings".into(), |m, window, cx| m.open_settings(None, window, cx)),
                    ("History".into(), |m, window, cx| m.open_history(window, cx)),
                    ("Words".into(), words),
                ])
                .collect();
            let first = if cfg!(target_os = "macos") { "cmd-w" } else { "ctrl-w" };
            // The key may be another one.
            cx.update(|_, cx| cx.bind_keys([gpui::KeyBinding::new("alt-w", crate::CloseWindow, None)]));
            for (home, closes) in [(false, first), (true, "alt-w")] {
                if home {
                    does(&main, cx, |m, _, cx| m.switch_tab(None, cx));
                }
                for (what, opens) in &over {
                    // They are about the pull request in front.
                    if home && ["Review", "Merge", "Decline", "Words"].contains(&what.as_str()) {
                        continue;
                    }
                    let (windows, was) = (cx.windows().len(), main.read_with(cx, |m, _| seen(m)));
                    does(&main, cx, *opens);
                    assert!(main.read_with(cx, |m, _| seen(m)) != was, "{what} is up");
                    presses(cx, closes);
                    assert_eq!(cx.windows().len(), windows, "{what}, home {home}: the window went");
                    let now = main.read_with(cx, |m, _| seen(m));
                    assert!(now == was, "{what}, home {home}: more than it went, or it is still up");
                }
            }
            let windows = cx.windows().len();
            cx.simulate_keystrokes("secondary-w");
            cx.run_until_parked();
            assert_eq!(cx.windows().len(), windows - 1, "with nothing on top the window goes");
        });
    }

    /// What a screen reader cannot press or name of the frame drawn now.
    fn untold(cx: &mut VisualTestContext) -> Vec<String> {
        murdock_kit::control::heard_told();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let drawn = murdock_kit::control::heard_told();
        assert!(!drawn.is_empty(), "controls are drawn");
        let live = drawn.iter().filter(|one| one.press.is_some());
        let flat = |b: &gpui::Bounds<gpui::Pixels>| b.size.width <= px(1.) || b.size.height <= px(1.);
        let small = live.clone().filter(|one| one.name.is_none() || flat(&one.at));
        let mut out: Vec<_> = small.map(|one| format!("{:?} at {:?}", one.name, one.at)).collect();
        let tree = cx.update(|window, _| window.debug_a11y_tree_json()).expect("a screen reader is there");
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        let nodes = &tree["nodes"];
        let clicks = |node: &serde_json::Value| {
            node["aria"]["on_action"].as_array().is_some_and(|all| all.iter().any(|a| a == "Click"))
        };
        let is_control = |node: &serde_json::Value| node["element_id"].as_str().unwrap().contains("keys");
        let mut pressed = 0;
        for node in nodes.as_object().unwrap().values().filter(|node| clicks(node)) {
            pressed += usize::from(is_control(node));
            let name = &node["aria"]["label"];
            if name.as_str().is_none_or(str::is_empty) {
                out.push(format!("no name: {node}"));
            }
            let kids = node["children"].as_array().into_iter().flatten();
            let twice = |kid: &&serde_json::Value| {
                let kid = &nodes[kid.as_str().unwrap()];
                is_control(kid) && kid["aria"]["label"] == *name
            };
            out.extend(kids.filter(twice).map(|_| format!("told twice: {name}")));
        }
        if pressed != live.clone().count() {
            out.push(format!("{pressed} of {} can be pressed", live.count()));
        }
        out
    }

    /// The law: on every screen a screen reader finds each control that can be pressed, by a name and with a size.
    #[test]
    fn a_screen_reader_can_press_every_control() {
        as_the_window(|cx| {
            let mut wrong = Vec::new();
            {
                let (main, cx, _, _dir) = up(cx);
                cx.simulate_accessibility_activation();
                let mut looks = |what: &str, cx: &mut VisualTestContext| {
                    wrong.extend(untold(cx).into_iter().map(|one| format!("{what}: {one}")))
                };
                looks("the page", cx);
                for (layer, opens) in OPENS {
                    does(&main, cx, opens);
                    looks(&format!("{layer:?}"), cx);
                    escapes(cx);
                    cx.run_until_parked();
                }
                does(&main, cx, words);
                looks("Words", cx);
                escapes(cx);
                does(&main, cx, |m, _, cx| m.reading.open_files(cx));
                looks("the files", cx);
                does(&main, cx, |m, window, cx| m.open_history(window, cx));
                looks("History", cx);
                does(&main, cx, |m, _, cx| m.switch_tab(None, cx));
                looks("the list", cx);
                for section in crate::settings::LINKED {
                    does(&main, cx, |m, window, cx| {
                        m.open_settings(None, window, cx);
                        m.show_settings(section, cx);
                    });
                    looks(&format!("Settings, {section:?}"), cx);
                }
                does(&main, cx, |m, window, cx| m.open_onboarding(window, cx));
                looks("the first screen", cx);
            }
            {
                use crate::app::repository::tests::{has_clean_up, up};
                let (main, cx, _dir, _origin) = up(cx, &[("README.md", "# Shop\n\nSee [it](here.rs).\n")]);
                cx.simulate_accessibility_activation();
                does(&main, cx, |m, _, cx| m.open_repo(0, None, cx));
                does(&main, cx, |m, _, _| has_clean_up(m));
                assert!(cx.debug_bounds("clean-up").is_some());
                wrong.extend(untold(cx).into_iter().map(|one| format!("the repository: {one}")));
            }
            assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
        });
    }

    /// A screen reader's press does what a click does, and like a click nothing under a dialog.
    #[test]
    fn a_screen_reader_presses_nothing_under_a_dialog() {
        as_the_window(|cx| {
            let (main, cx, _, _dir) = up(cx);
            let press = |cx: &mut VisualTestContext, name: &str| {
                murdock_kit::control::heard_told();
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
                let all = murdock_kit::control::heard_told();
                let one = all.iter().find(|one| one.name.as_deref() == Some(name)).expect("it is drawn");
                let press = one.press.clone().expect("it is on");
                cx.update(|window, cx| press(window, cx));
                cx.run_until_parked();
                main.read_with(cx, |m, _| m.top_layer())
            };
            does(&main, cx, |m, window, cx| m.open_about(window, cx));
            assert_eq!(press(cx, "More actions"), Some(Layer::About), "nothing under it");
            escapes(cx);
            (0..8).for_each(|_| later(cx, 30));
            assert_eq!(press(cx, "More actions"), Some(Layer::Menu));
            escapes(cx);
            (0..8).for_each(|_| later(cx, 30));
            open(&main, cx, OPENS[6]);
            assert!(press(cx, "Cancel") != Some(Layer::Merge), "what stands in the dialog is pressed");
        });
    }

    #[test]
    fn the_ninth_key_goes_to_the_last_tab_however_many_there_are() {
        as_the_window(|cx| {
            let (main, cx, fake, first, _dir) = page_up(cx);
            cx.update(|_, cx| {
                cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())))
            });
            does(&main, cx, |m, _, _| m.settings = None);
            let ninth = |cx: &mut VisualTestContext| {
                cx.simulate_keystrokes("secondary-9");
                cx.run_until_parked();
                main.read_with(cx, |m, _| (m.active, m.history.history_view))
            };
            does(&main, cx, |m, _, cx| {
                m.switch_tab(None, cx);
                m.tabs.clear();
            });
            assert_eq!(ninth(cx), (None, false), "with none, the list stays");
            let more = [first, fake.open_as("ann", "two", "main"), fake.open_as("ann", "three", "main")];
            does(&main, cx, |m, _, cx| {
                more.into_iter().for_each(|id| m.open_pr(0, id, cx));
                m.switch_tab(Some(0), cx);
            });
            let last = main.read_with(cx, |m, _| m.tabs.len()) - 1;
            assert_eq!(ninth(cx), (Some(last), false));
            does(&main, cx, |m, window, cx| {
                m.open_history(window, cx);
                m.switch_tab(Some(0), cx);
            });
            assert!(ninth(cx).1, "History stands after them all");
        });
    }

    /// Writes in the code's search, then has `opens` put something up over the page.
    fn from_the_search(main: &Entity<Main>, cx: &mut VisualTestContext, opens: Opens) {
        main.update_in(cx, |m, window, cx| m.open_find(window, cx));
        cx.run_until_parked();
        assert!(cx.update(|window, cx| crate::field::typing(window, cx)));
        main.update_in(cx, opens);
        cx.run_until_parked();
    }

    /// A press of a key, let go again.
    fn presses(cx: &mut VisualTestContext, key: &'static str) {
        cx.simulate_keystrokes(key);
        cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
        cx.run_until_parked();
    }

    #[test]
    fn the_palette_over_a_picker_has_the_keys() {
        as_the_window(|cx| {
            let (main, cx, _, _dir) = up(cx);
            main.update_in(cx, |m, window, cx| m.toggle_picker(window, cx));
            cx.run_until_parked();
            let seen = |m: &Main| (m.home.more.is_up(), m.window.palette.is_some(), m.place_shown());
            let (up, _, place) = main.read_with(cx, |m, _| seen(m));
            assert!(up);
            main.update_in(cx, |m, window, cx| m.toggle_palette(window, cx));
            cx.run_until_parked();
            // Of its two rows the second is marked, and no key goes past the ends. The first goes on to a list
            // of its own.
            let at = |cx: &VisualTestContext| {
                main.read_with(cx, |m, _| m.window.palette.as_ref().unwrap().selected)
            };
            for (key, to) in [("down", 1), ("up", 0), ("up", 0), ("down", 1)] {
                presses(cx, key);
                assert_eq!(at(cx), to, "{key}");
            }
            assert_eq!(main.read_with(cx, |m, _| seen(m)), (false, true, place));
            presses(cx, "enter");
            main.read_with(cx, |m, _| assert!(m.window.palette.is_none(), "the keys were the palette's"));
        });
    }

    #[test]
    fn tab_reaches_a_button_of_the_page_enter_presses_it_and_the_arrows_are_the_pages_again() {
        as_the_window(|cx| {
            let (main, cx, _, _dir) = up(cx);
            main.update_in(cx, |m, window, cx| {
                m.composer = None;
                window.focus(&m.focus.clone(), cx);
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            let on = |cx: &mut VisualTestContext, button: &'static str| {
                let ring = cx.debug_bounds("ring").map(|ring| ring.center());
                let button = cx.debug_bounds(button).map(|b| b.center());
                button.is_some() && ring == button
            };
            let menu = "button more";
            for _ in 0..60 {
                if !on(cx, menu) {
                    presses(cx, "tab");
                }
            }
            assert!(on(cx, menu), "Tab comes to it");
            presses(cx, "enter");
            main.read_with(cx, |m, _| assert_eq!(m.top_layer(), Some(Layer::Menu), "Enter is the button's"));
            escapes(cx);
            cx.run_until_parked();
            assert!(on(cx, menu), "what it opened gave the keys back");
            presses(cx, "down");
            assert!(windows(&main, cx), "the page moves by its arrows");
            assert!(cx.debug_bounds("ring").is_none());
        });
    }

    /// The law: a card or a menu goes with what it was opened over, whatever takes its place.
    fn left_behind(cx: &mut TestAppContext) {
        let hung: [(Layer, Opens); 6] = [
            (Layer::Dropdown, |m, window, cx| m.toggle_picker(window, cx)),
            (Layer::Menu, menu),
            (Layer::Peek, |m, _, cx| {
                m.peek_name(crate::peek::Asked::of("Plan"), point(px(300.), px(300.)), cx)
            }),
            (Layer::ReviewerPick, |m, window, cx| m.open_reviewer_pick(0, None, window, cx)),
            (Layer::Against, |m, window, cx| m.open_against(window, cx)),
            (Layer::Reviewer, |m, window, cx| m.open_person("bo".into(), window, cx)),
        ];
        assert_eq!(hung.map(|(layer, _)| layer), super::HANGS);
        let goes: [(&str, Opens); 8] = [
            ("Back", |m, window, cx| m.page_back(window, cx)),
            ("the palette", |m, window, cx| m.toggle_palette(window, cx)),
            ("a search in the code", |m, window, cx| m.open_find(window, cx)),
            ("another page", |m, _, cx| {
                m.go_in_place(DetailKey::Commit { repo: 0, sha: "a".repeat(40) }, cx)
            }),
            ("the list", |m, _, cx| m.switch_tab(None, cx)),
            ("History", |m, window, cx| m.open_history(window, cx)),
            ("Settings", |m, window, cx| m.open_settings(None, window, cx)),
            ("a dialog", |m, window, cx| m.open_about(window, cx)),
        ];
        for (layer, opens) in hung {
            for (name, goes) in goes {
                let (main, cx, _, _dir) = up(cx);
                main.update(cx, |m, cx| {
                    m.composer = None;
                    let key = m.reading.detail_key.clone().unwrap();
                    m.tabs = vec![crate::app::tabs::Tab::new(key, Pane::Overview)];
                    m.active = Some(0);
                    m.reading.open_files(cx);
                });
                cx.run_until_parked();
                open(&main, cx, (layer, opens));
                cx.run_until_parked();
                main.update_in(cx, |m, window, cx| {
                    assert!(m.is_up(layer), "{layer:?} stays while nothing else comes");
                    goes(m, window, cx);
                    crate::frames::notify(cx);
                });
                cx.run_until_parked();
                assert!(main.read_with(cx, |m, _| !m.is_up(layer)), "{layer:?} under {name}");
            }
        }
    }

    #[test]
    fn a_card_goes_with_what_it_was_opened_over() {
        as_the_window(left_behind);
    }

    #[test]
    fn a_card_stays_while_the_page_under_it_is_read() {
        as_the_window(|cx| {
            let (main, cx, _, _dir) = up(cx);
            let page = crate::change::tests::pr_change(Vec::new());
            let key = DetailKey::Pr { repo: 0, id: page.pr.as_ref().unwrap().id };
            main.update(cx, |m, cx| {
                m.composer = None;
                m.reading.detail_key = Some(key.clone());
                m.reading.detail = Some(crate::app::Read::new());
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            open(&main, cx, (Layer::Dropdown, |m, window, cx| m.toggle_picker(window, cx)));
            cx.run_until_parked();
            main.update(cx, |m, cx| {
                assert!(
                    m.is_up(Layer::Dropdown)
                        && !matches!(m.reading.detail(), Some(crate::app::Load::Ready(_)))
                );
                m.deliver(&key, Ok(page), cx);
            });
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                assert!(matches!(m.reading.detail(), Some(crate::app::Load::Ready(_))));
                assert!(m.is_up(Layer::Dropdown), "nothing else took its place");
            });
        });
    }

    #[test]
    fn a_page_read_again_closes_the_menu_over_it() {
        as_the_window(|cx| {
            let (main, cx, _, _dir) = up(cx);
            open(&main, cx, (Layer::Menu, menu));
            main.update(cx, |m, cx| {
                let page = crate::change::tests::pr_change(Vec::new());
                let key = m.reading.detail_key.clone().unwrap();
                m.deliver(&key, Ok(page), cx);
            });
            cx.run_until_parked();
            main.read_with(cx, |m, _| assert!(m.top_layer() != Some(Layer::Menu), "its rows may be others"));
        });
    }

    fn windows(main: &Entity<Main>, cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked();
        main.update_in(cx, |m, window, _| m.focus.is_focused(window))
    }

    #[test]
    fn a_press_on_the_page_or_a_way_to_another_file_gives_the_window_the_keys() {
        as_the_window(|cx| {
            let (main, cx, _, _, _dir) = page_up(cx);
            let commit = crate::page::tests::commit_change();
            show(&main, cx, DetailKey::Commit { repo: 0, sha: "a".repeat(40) }, commit);
            main.update(cx, |m, cx| {
                m.reading.set_pane(Pane::Overview);
                crate::frames::notify(cx);
            });
            cx.run_until_parked();

            from_the_search(&main, cx, |m, window, cx| m.toggle_palette(window, cx));
            main.update(cx, |m, cx| {
                m.close_palette(cx);
                let (c, view) = m.reading.front().unwrap();
                view.open_file(0, 1, c);
            });
            assert!(windows(&main, cx), "the file it opened is read by keys");

            from_the_search(&main, cx, |m, window, cx| m.toggle_palette(window, cx));
            main.update(cx, |m, cx| {
                m.close_palette(cx);
                m.opening_done();
            });
            assert!(windows(&main, cx), "a link to the page that is up is read by keys");

            let page = crate::change::tests::pr_change(Vec::new());
            show(&main, cx, DetailKey::Pr { repo: 0, id: page.pr.as_ref().unwrap().id }, page);
            // What this made-up page could not read is said over the place pressed below.
            main.update(cx, |m, _| m.notices.toasts = Default::default());
            from_the_search(&main, cx, |m, window, cx| m.open_composer(None, window, cx));
            cx.simulate_click(point(px(1500.), px(1000.)), Modifiers::none());
            main.read_with(cx, |m, _| assert!(m.composer.is_none(), "an empty comment goes"));
            assert!(windows(&main, cx), "a press on the page is the window's");
        });
    }

    #[test]
    fn escape_puts_back_what_a_drag_changed() {
        as_the_window(puts_back);
    }

    /// Shows `change`, with two files open where it has an editor of its own.
    pub(in crate::app) fn show(
        main: &Entity<Main>,
        cx: &mut VisualTestContext,
        key: DetailKey,
        change: Change,
    ) {
        main.update(cx, |m, cx| {
            m.settings = None;
            m.reading.detail_key = Some(key.clone());
            m.reading.detail = Some(Read::new());
            m.deliver(&key, Ok(change), cx);
            m.reading.set_pane(Pane::Files);
            let (c, view) = m.reading.front().unwrap();
            match c.is_commit() {
                true => [1, 0].map(|file| view.open_file(0, file, c)),
                false => return m.reading.set_pane(Pane::Overview),
            };
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
    }

    /// Takes hold of `what`, drags it `by` and presses Escape with the button still down.
    fn stops(main: &Entity<Main>, cx: &mut VisualTestContext, what: &'static str, by: (f32, f32)) {
        let now = |cx: &mut VisualTestContext| {
            let drawn = ["tab-0", "tab-1"].map(|tab| cx.debug_bounds(tab));
            main.read_with(cx, |m, _| {
                let view = &m.reading.detail_view;
                let tabs: Vec<_> = view.panes.iter().map(|p| (p.open.clone(), p.active, p.cursor)).collect();
                let sizes = crate::page::dragged_sizes();
                let code = (m.code.selection, m.code.lines, m.code.drag);
                format!("{:?}", (sizes, view.page.offset(), tabs, drawn, code, &m.reading.detail_key))
            })
        };
        let drawn = cx.debug_bounds(what).unwrap_or_else(|| panic!("{what} is drawn"));
        // A line is taken by its number, left of the words.
        let left = point(drawn.left() + px(12.), drawn.center().y);
        let from = if what.starts_with("line") { left } else { drawn.center() };
        let mut before = now(cx);
        cx.simulate_mouse_move(from, None, Modifiers::none());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        if what.starts_with("tab") {
            // The press opened it, and it stays open.
            before = now(cx);
        }
        for part in [0.3, 0.7, 1.] {
            let to = point(from.x + px(by.0 * part), from.y + px(by.1 * part));
            cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
        }
        assert_ne!(now(cx), before, "{what} is dragged");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(now(cx), before, "{what} is put back");
        cx.simulate_mouse_move(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(from, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(now(cx), before, "{what} hears nothing of the rest");
        main.read_with(cx, |m, _| assert!(m.top_layer().is_none(), "{what} opened nothing"));
    }

    fn puts_back(cx: &mut TestAppContext) {
        let _alone = crate::page::SIZES.lock();
        let (main, cx, _, id, _dir) = page_up(cx);
        // What is put back is there at once.
        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        let mut pr = crate::change::tests::pr_change(Vec::new());
        pr.description = "Words to drag over, more of them than the pointer goes.".to_string().into();
        show(&main, cx, DetailKey::Pr { repo: 0, id }, pr);
        stops(&main, cx, "described-0", (30., 0.));
        let commit = crate::page::tests::commit_change();
        show(&main, cx, DetailKey::Commit { repo: 0, sha: "a".repeat(40) }, commit);
        // On a wide page the editor has no width of its own to drag.
        cx.simulate_resize(gpui::size(px(1440.), px(900.)));
        cx.run_until_parked();
        stops(&main, cx, "width-grip", (-90., 0.));
        stops(&main, cx, "files-grip", (30., 0.));
        let words = [1, 3].map(|byte| Spot { at: 2.into(), byte });
        main.update(cx, |m, _| m.code.selection = Some(Selection::all(column::code(0), words[0], words[1])));
        stops(&main, cx, "line-2", (0., 30.));
        stops(&main, cx, "tab-0", (70., 0.));
        // This one was not the tab in front.
        stops(&main, cx, "tab-1", (-70., 0.));
    }

    #[test]
    fn space_takes_a_tab_the_keyboard_stands_on_and_is_a_space_in_a_field() {
        as_the_window(|cx| {
            let (main, cx, _, _, _dir) = page_up(cx);
            cx.update(|_, cx| {
                cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default())))
            });
            let commit = crate::page::tests::commit_change();
            show(&main, cx, DetailKey::Commit { repo: 0, sha: "a".repeat(40) }, commit);
            let order = |cx: &mut VisualTestContext| {
                main.read_with(cx, |m, _| m.reading.detail_view.panes[0].open.clone())
            };
            cx.update(|window, cx| {
                window.activate_window();
                window.focus(&main.read(cx).focus.clone(), cx);
            });
            assert_eq!(order(cx), [0, 1]);
            cx.simulate_keystrokes("shift-tab space");
            crate::held::tests::up(cx, "space");
            cx.simulate_keystrokes("right");
            assert_eq!(order(cx), [0, 1], "nothing is written yet");
            cx.simulate_keystrokes("enter");
            assert_eq!(order(cx), [1, 0], "the file in front was moved");

            main.update_in(cx, |m, window, cx| m.open_find(window, cx));
            cx.run_until_parked();
            cx.simulate_keystrokes("a space b");
            cx.run_until_parked();
            let typed = cx.update(|window, cx| crate::field::typing(window, cx));
            assert!(typed && !murdock_kit::drag::held(), "a space typed in a field takes no tab");
        });
    }

    #[test]
    fn a_press_opens_a_tab_and_the_button_that_closes_it_never_drags() {
        as_the_window(|cx| {
            let (main, cx, _, _, _dir) = page_up(cx);
            cx.update(|_, cx| cx.set_reduce_motion(true));
            let commit = crate::page::tests::commit_change();
            show(&main, cx, DetailKey::Commit { repo: 0, sha: "a".repeat(40) }, commit);
            let now = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                main.read_with(cx, |m, _| {
                    let pane = &m.reading.detail_view.panes[0];
                    (pane.open.clone(), pane.active)
                })
            };
            let goes = |cx: &mut VisualTestContext, from: gpui::Point<gpui::Pixels>, far: f32| {
                cx.simulate_mouse_move(from, None, Modifiers::none());
                cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
                cx.run_until_parked();
                cx.simulate_mouse_move(from + point(px(far), px(0.)), MouseButton::Left, Modifiers::none());
                cx.run_until_parked();
                cx.simulate_mouse_up(from + point(px(far), px(0.)), MouseButton::Left, Modifiers::none());
            };
            assert_eq!(now(cx), (vec![0, 1], Some(0)));
            let behind = cx.debug_bounds("tab-1").expect("it is drawn").center();
            goes(cx, behind, 5.);
            assert_eq!(now(cx), (vec![0, 1], Some(1)), "a click that slipped opened it");

            let close = cx.debug_bounds("close-0").expect("it is drawn").center();
            goes(cx, close, 120.);
            assert_eq!(now(cx), (vec![0, 1], Some(1)), "let go elsewhere, it closes and moves nothing");
            cx.simulate_click(close, Modifiers::none());
            assert_eq!(now(cx), (vec![1], Some(1)), "let go on it, it closes the tab");
        });
    }

    fn gives_back(cx: &mut TestAppContext) {
        let (main, cx, comment, _dir) = up(cx);
        for what in OPENS {
            assert_eq!(typed(&comment, cx), "x", "the comment has the keyboard");
            open(&main, cx, what);
            // The merge card does not take it from somebody typing: their Enter would merge.
            let kept = if what.0 == Layer::Merge { "x" } else { "" };
            assert_eq!(typed(&comment, cx), kept, "{:?} has it", what.0);
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                assert!(m.top_layer() == Some(Layer::Composer), "{:?} is closed", what.0)
            });
            assert_eq!(typed(&comment, cx), "x", "{:?} gave it back", what.0);
        }
    }
}
