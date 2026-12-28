//! The commits and the files of a change by the keyboard, and what a screen reader is told on the way.

use super::{
    Load, Main,
    commitswitch::tests::{front, page_of, shows_page},
    detail::read::follows_writes::page_up,
    keyboard::tests::as_the_window,
};
use crate::{diffview::Side, keys};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::Value;

const FILES: [&str; 4] = ["src/app/one.rs", "src/app/two.rs", "src/lib.rs", "readme.txt"];

struct Read<'a> {
    main: Entity<Main>,
    cx: &'a mut VisualTestContext,
    _dir: tempfile::TempDir,
}

/// gpui builds the tree a screen reader reads only where one asked for it, or for the whole process by a variable,
/// so the test runs once more in one of its own.
fn with_a_screen_reader(name: &str, test: impl FnOnce(&mut Read) + Send) {
    const ASKS: &str = "GPUI_A11Y_ACTIVE";
    if std::env::var_os(ASKS).is_none() {
        let again = std::process::Command::new(murdock_core::brand::program().unwrap())
            .args(["--exact", &format!("app::list_keys::{name}"), "--nocapture"])
            .env(ASKS, "1")
            .output()
            .unwrap();
        let says = String::from_utf8_lossy(&again.stdout) + String::from_utf8_lossy(&again.stderr);
        assert!(again.status.success() && says.contains("1 passed"), "{says}");
        return;
    }
    as_the_window(|cx: &mut TestAppContext| {
        let (main, cx, _, _, _dir) = page_up(cx);
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            cx.bind_keys(keys::bindings(&keys::resolve(&Default::default())));
        });
        cx.simulate_resize(size(px(1440.), px(900.)));
        shows_page(&main, cx, 3, &|n| Some(page_of(n, &FILES)));
        test(&mut Read { main, cx, _dir });
    });
}

impl Read<'_> {
    fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            self.cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
            self.cx.run_until_parked();
        }
    }

    fn ringed(&mut self, part: &'static str) -> bool {
        let [ring, part] = ["ring", part].map(|name| self.cx.debug_bounds(name).map(|b| b.center()));
        // One with a line under it has the ring over that.
        ring.zip(part).is_some_and(|(ring, part)| ring.x == part.x && (ring.y - part.y).abs() <= px(1.))
    }

    fn tabs_to(&mut self, part: &'static str) {
        for _ in 0..60 {
            if self.ringed(part) {
                return;
            }
            self.keys("tab");
        }
        panic!("Tab never comes to {part}");
    }

    fn side(&mut self) -> Side {
        self.main.read_with(self.cx, |m, _| m.reading.detail_view.side())
    }

    fn front(&mut self) -> Option<usize> {
        front(&self.main, self.cx)
    }

    fn file(&mut self) -> Option<String> {
        self.main.read_with(self.cx, |m, _| {
            let Some(Load::Ready(c)) = m.reading.detail() else { return None };
            Some(c.file_list[m.reading.detail_view.current_file(c)?].path.to_string())
        })
    }

    fn all(&mut self) -> Value {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
        let told = self.cx.update(|window, _| window.debug_a11y_tree_json()).expect("it is read");
        serde_json::from_str(&told).unwrap()
    }

    /// Where the keyboard is, as it is told: what it is, its name and what else is said of it.
    fn told(&mut self) -> String {
        let all = self.all();
        let at = all["active_descendant_focus"].as_str().or(all["gpui_focus"].as_str());
        at.map_or("nothing".into(), |at| spoken(&all["nodes"][at]))
    }

    /// Everything of that kind there is, in its order.
    fn every(&mut self, role: &str) -> Vec<String> {
        fn walk(all: &Value, at: &str, role: &str, out: &mut Vec<String>) {
            let node = &all["nodes"][at];
            if node["aria"]["role"] == role {
                out.push(spoken(node));
            }
            let kids = node["children"].as_array().into_iter().flatten();
            kids.for_each(|kid| walk(all, kid.as_str().unwrap(), role, out));
        }
        let all = self.all();
        let mut out = Vec::new();
        walk(&all, all["root"].as_str().unwrap(), role, &mut out);
        out
    }
}

fn spoken(node: &Value) -> String {
    let aria = &node["aria"];
    let says = |what: &str| aria.get(what).map(|v| v.as_str().map_or_else(|| v.to_string(), String::from));
    let mut out = vec![says("role").unwrap_or_default(), says("label").unwrap_or_default()];
    for what in ["description", "expanded", "selected", "toggled", "level"] {
        out.extend(says(what).map(|v| format!("{what} {v}")));
    }
    if let (Some(at), Some(of)) = (says("position_in_set"), says("size_of_set")) {
        out.push(format!("{at} of {of}"));
    }
    out.join(" | ")
}

#[test]
fn the_commits_are_told_and_gone_through_by_the_keys() {
    with_a_screen_reader("the_commits_are_told_and_gone_through_by_the_keys", |r| {
        r.tabs_to("commits-pill");
        assert_eq!(r.told(), "Button | 3 commits");
        r.keys("enter");
        assert_eq!(r.front(), Some(0));
        let shut =
            "Button | Commit 1 of 3 | description Commit 0. Choose a commit or all changes | expanded false";
        assert!(r.ringed("commits-menu"), "the keyboard is on what says which one it is");
        assert_eq!(r.told(), shut);

        r.keys("enter");
        let first = "MenuItemRadio | Commit 0, commit 1 of 3, 0000000, Ada";
        assert!(r.told().starts_with(first) && r.told().ends_with("toggled True"), "{}", r.told());
        let rows = r.every("MenuItemRadio");
        assert!(rows[0].starts_with("MenuItemRadio | All changes, 3 commits") && rows.len() == 4, "{rows:?}");
        assert!(rows.iter().filter(|row| row.contains("toggled True")).count() == 1, "{rows:?}");
        r.keys("down");
        assert!(r.told().contains("commit 2 of 3"), "{}", r.told());
        r.keys("left right");
        assert!(r.told().contains("commit 2 of 3"), "these keys are not the menu's: {}", r.told());
        r.keys("pagedown");
        assert!(r.told().contains("commit 3 of 3"), "{}", r.told());
        r.keys("pageup");
        assert!(r.told().contains("All changes"), "{}", r.told());
        r.keys("escape");
        assert_eq!((r.told().as_str(), r.front()), (shut, Some(0)));

        // Tab chooses nothing and goes on, to either side.
        r.keys("enter down tab");
        assert_eq!((r.front(), r.told().as_str()), (Some(0), "Button | Next commit"));
        r.keys("enter");
        assert_eq!((r.front(), r.told().as_str()), (Some(1), "Button | Next commit"));
        r.keys("enter");
        assert_eq!(r.front(), Some(2));
        assert!(r.told().starts_with("Button | Commit 3 of 3"), "the arrow is off now: {}", r.told());
        r.keys("enter up up enter");
        assert_eq!(r.front(), Some(0));
        assert!(r.told().starts_with("Button | Commit 1 of 3"), "{}", r.told());

        r.keys("escape");
        assert_eq!((r.front(), r.told().as_str()), (None, "Button | 3 commits"), "back where it came from");
    });
}

#[test]
fn the_files_of_a_commit_are_told_and_gone_through_by_the_keys() {
    with_a_screen_reader("the_files_of_a_commit_are_told_and_gone_through_by_the_keys", |r| {
        r.tabs_to("commits-pill");
        r.keys("enter down");
        let window = format!("Group | {}", murdock_core::brand::NAME);
        assert_eq!((r.side(), r.told()), (Side::Page, window), "its page is read");
        r.keys("tab");
        let one =
            "TreeItem | src/app/one.rs, open, 1 addition, 1 deletion | selected true | level 3 | 1 of 2";
        assert_eq!((r.side(), r.told().as_str()), (Side::Tree, one));
        assert_eq!(
            r.every("TreeItem"),
            [
                "TreeItem | src | expanded true | level 1 | 1 of 2",
                "TreeItem | src/app | expanded true | level 2 | 1 of 2",
                one,
                "TreeItem | src/app/two.rs, 1 addition, 1 deletion | selected false | level 3 | 2 of 2",
                "TreeItem | src/lib.rs, 1 addition, 1 deletion | selected false | level 2 | 2 of 2",
                "TreeItem | readme.txt, 1 addition, 1 deletion | selected false | level 1 | 2 of 2",
            ]
        );
        assert_eq!(r.every("Tree"), ["Tree | Changed files"]);

        r.keys("down");
        assert_eq!(r.file().as_deref(), Some("src/app/two.rs"));
        r.keys("left");
        assert!(r.told().starts_with("TreeItem | src/app | expanded true"), "to its folder: {}", r.told());
        r.keys("left");
        let shut = "TreeItem | src/app, 2 additions, 2 deletions | expanded false | level 2 | 1 of 2";
        assert_eq!(r.told(), shut);
        r.keys("enter right");
        assert!(r.told().starts_with("TreeItem | src/app/one.rs"), "into it: {}", r.told());
        r.keys("end enter");
        assert_eq!(
            (r.side(), r.file().as_deref()),
            (Side::Code, Some("readme.txt")),
            "Enter goes into its code"
        );
        r.keys("tab");
        assert!(r.told().starts_with("TreeItem | readme.txt"), "and Tab back: {}", r.told());
        r.keys("right");
        assert_eq!(r.side(), Side::Code);

        r.keys("tab shift-tab");
        let tabs = r.every("Tab");
        assert!(r.told().starts_with("Tab | readme.txt | selected true"), "{} of {tabs:?}", r.told());
        r.keys("left");
        assert!(r.side() == Side::Tabs && r.told().contains("selected true"), "{}", r.told());
        r.keys("shift-tab");
        assert!(r.ringed("browse-changes"));
        assert_eq!(r.told(), "Tab | Changes | selected true | 1 of 2");
        assert!(r.every("TabList").contains(&"TabList | File view".into()));
        r.keys("tab");
        assert_eq!(r.side(), Side::Tree);
        assert!(r.told().starts_with("TreeItem"), "{}", r.told());
        r.keys("shift-tab shift-tab shift-tab");
        assert!(r.told().starts_with("Button | "), "the buttons before it: {}", r.told());
        assert_eq!(r.side(), Side::Page);
        r.keys("down");
        assert_eq!(r.side(), Side::Page, "and the page is read again");
    });
}

#[test]
fn changes_and_files_are_one_stop_the_arrows_go_between() {
    with_a_screen_reader("changes_and_files_are_one_stop_the_arrows_go_between", |r| {
        r.tabs_to("commits-pill");
        r.keys("enter down");
        r.main.update(r.cx, |m, _| {
            let Some(Load::Ready(c)) = m.reading.detail_mut() else { panic!("no page") };
            let paths = FILES.iter().chain(&["other.rs"]).map(|f| (*f).into()).collect::<Vec<_>>();
            c.browse.repo = Some(paths.into());
        });
        r.keys("tab shift-tab shift-tab right");
        assert_eq!(r.told(), "Tab | Files | selected true | 2 of 2");
        assert!(r.ringed("browse-files"));
        assert_eq!(r.every("Tree"), ["Tree | Repository files"]);
        r.keys("right");
        assert_eq!(r.told(), "Tab | Files | selected true | 2 of 2", "no further than the last");
        r.keys("tab");
        assert!(r.told().starts_with("TreeItem | src/app/one.rs"), "the file in front: {}", r.told());
        r.keys("shift-tab shift-tab left");
        assert_eq!(r.told(), "Tab | Changes | selected true | 1 of 2");

        for into in ["enter", "right"] {
            r.keys("right tab");
            while !r.told().starts_with("TreeItem | other.rs") {
                assert_eq!(r.side(), Side::Tree);
                r.keys("down");
            }
            r.keys(into);
            assert_eq!(r.side(), Side::Code, "{into} on a file the change has not goes into it as well");
            r.keys("tab shift-tab shift-tab left");
        }
    });
}

#[test]
fn a_commit_of_no_files_has_no_list_to_go_to() {
    with_a_screen_reader("a_commit_of_no_files_has_no_list_to_go_to", |r| {
        shows_page(&r.main, r.cx, 3, &|n| Some(page_of(n, &[])));
        r.tabs_to("commits-pill");
        r.keys("enter");
        r.tabs_to("browse-changes");
        r.keys("tab");
        assert!(!r.ringed("browse-changes") && r.side() == Side::Page, "{}", r.told());
    });
}

/// However the first commit was left, the number of them opens it to be read from its top.
#[test]
fn the_number_of_commits_opens_a_page_to_read() {
    with_a_screen_reader("the_number_of_commits_opens_a_page_to_read", |r| {
        r.tabs_to("commits-pill");
        r.keys("enter down tab");
        assert_eq!((r.front(), r.side()), (Some(0), Side::Tree));
        // The one stepped from stays open as it stood.
        let next = r.cx.debug_bounds("commit-next").unwrap().center();
        r.cx.simulate_click(next, Default::default());
        r.cx.run_until_parked();
        assert_eq!(r.front(), Some(1));
        r.keys("escape");
        assert_eq!(r.front(), None);
        r.tabs_to("commits-pill");
        r.keys("enter");
        assert_eq!((r.front(), r.side()), (Some(0), Side::Page));
    });
}

/// The same menu a right press raises, under the row.
#[test]
fn the_menu_of_a_file_comes_by_a_key() {
    with_a_screen_reader("the_menu_of_a_file_comes_by_a_key", |r| {
        r.tabs_to("commits-pill");
        r.keys("enter down");
        let up = |r: &mut Read| r.main.read_with(r.cx, |m, _| m.menu.is_up());
        r.keys("shift-f10");
        assert!(!up(r), "of a page of text there is none");
        for to in ["tab", "shift-tab"] {
            r.keys(to);
            r.keys("shift-f10");
            assert!(up(r), "{to}");
            r.keys("escape");
            assert!(!up(r));
        }
        r.keys("tab tab left shift-f10");
        assert!(!up(r), "nor of a folder: {}", r.told());
    });
}
