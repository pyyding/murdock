//! What holds of every key, on a Mac and on Linux, whichever this is.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use gpui::{Entity, FocusHandle, KeyContext, Keystroke, TestAppContext, Window, div, prelude::*};
use murdock_core::config;
use regex::Regex;

use super::*;
use crate::field::TextField;

const BOTH: [Os; 2] = [Os::Mac, Os::Other];

fn table(os: Os) -> Vec<Bound> {
    read(os, &BTreeMap::new()).bound
}

fn all(os: Os) -> Vec<(&'static str, &'static str, Option<&'static str>)> {
    SHORTCUTS.iter().flat_map(|s| s.keys.on(os).iter().map(|k| (s.name, *k, s.context))).collect()
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn text(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn files(under: &str, ends: &str) -> Vec<(String, String)> {
    let (mut found, mut open) = (Vec::new(), vec![root().join(under)]);
    while let Some(at) = open.pop() {
        if at.is_dir() {
            open.extend(std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().path()));
        } else if at.to_string_lossy().ends_with(ends) {
            found.push((at.display().to_string(), std::fs::read_to_string(&at).unwrap()));
        }
    }
    assert!(!found.is_empty(), "nothing under {under}");
    found
}

fn config(says: &[(&str, &[&str])]) -> BTreeMap<String, config::Keys> {
    let many = |keys: &[&str]| config::Keys::Many(keys.iter().map(|k| k.to_string()).collect());
    says.iter().map(|(name, keys)| (name.to_string(), many(keys))).collect()
}

#[test]
fn every_act_has_a_key_and_each_is_written_the_one_way() {
    /// Linux's desktop does these itself.
    const ON_A_MAC: [&str; 4] = ["hide", "hide-others", "minimize", "window-full-screen"];
    for os in BOTH {
        for s in SHORTCUTS {
            assert_eq!(
                s.keys.on(os).is_empty(),
                os == Os::Other && ON_A_MAC.contains(&s.name),
                "{} {os:?}",
                s.name
            );
            assert!(
                FIXED.contains(&s.name) || binding(s.name, 0, "f1", s.context).is_some(),
                "{} does nothing",
                s.name
            );
        }
        for (name, key, _) in all(os) {
            assert_eq!(written(key, os).as_deref(), Ok(key), "{name}");
        }
        assert_eq!(all(os).iter().filter(|(name, ..)| *name == TABS).count(), 9);
    }
    let names: BTreeSet<_> = SHORTCUTS.iter().map(|s| s.name).collect();
    assert_eq!(names.len(), SHORTCUTS.len(), "a name is there twice");
}

#[test]
fn no_two_live_at_once_on_one_key() {
    for os in BOTH {
        assert_eq!(clashes(&table(os)), [], "{os:?}");
    }
}

/// What the window can publish at once (`Main::render`), as the contexts of `keys.rs` read it.
#[test]
fn the_nearest_act_is_the_one_that_hears_a_shared_key() {
    let pages: [&[&str]; 6] = [&["list"], &["text"], &["code"], &["code", "ide"], &["ide"], &["text", "ide"]];
    let over: [&[&str]; 6] =
        [&[], &["player"], &["film"], &["artifacts"], &["artifacts", "player"], &["zooms"]];
    let bound = table(Os::current());
    let keymap = gpui::Keymap::new(bindings(&bound));
    for (page, over) in pages.iter().flat_map(|p| over.iter().map(move |o| (p, o))) {
        let mut at = KeyContext::new_with_defaults(host_os());
        at.add("Murdock");
        at.set(MODE.0, MODE.1);
        page.iter().chain(*over).for_each(|c| at.add(*c));
        let at = [at];
        for (name, key, context) in all(Os::current()) {
            let live = |c: Option<&str>| {
                c.is_none_or(|c| gpui::KeyBindingContextPredicate::parse(c).unwrap().eval(&at))
            };
            if FIXED.contains(&name) || !live(context) {
                continue;
            }
            let hears =
                keymap.bindings_for_input(&[Keystroke::parse_with_os(key, host_os()).unwrap()], &at).0;
            let nearest = all(Os::current())
                .into_iter()
                .filter(|(_, k, c)| *k == key && live(*c))
                .max_by_key(|(_, _, c)| nearness(*c))
                .unwrap();
            let nth = SHORTCUTS
                .iter()
                .find(|s| s.name == nearest.0)
                .unwrap()
                .keys
                .on(Os::current())
                .iter()
                .position(|k| *k == key);
            let does = binding(nearest.0, nth.unwrap(), key, nearest.2).unwrap();
            assert!(
                hears[0].action().partial_eq(does.action()),
                "{key} at {page:?} {over:?} is not {}",
                nearest.0
            );
        }
    }
}

/// What the system or the desktop takes, and which act of ours carries it out where the app has to.
/// Mac: support.apple.com/102650 and the Shortcuts pane. Linux: the defaults of GNOME, KDE, Hyprland and IBus.
const MAC_KEEPS: &[(&str, Option<&str>)] = &[
    ("cmd-q", Some("quit")),
    ("cmd-w", Some("close-tab")),
    ("cmd-,", Some("settings")),
    ("cmd-h", Some("hide")),
    ("alt-cmd-h", Some("hide-others")),
    ("cmd-m", Some("minimize")),
    ("ctrl-cmd-f", Some("window-full-screen")),
    ("cmd-`", None),
    ("cmd-~", None),
    ("cmd-tab", None),
    ("shift-cmd-tab", None),
    ("cmd-space", None),
    ("alt-cmd-space", None),
    ("ctrl-space", None),
    ("ctrl-alt-space", None),
    ("ctrl-cmd-space", None),
    ("ctrl-up", None),
    ("ctrl-down", None),
    ("ctrl-left", None),
    ("ctrl-right", None),
    ("cmd-?", None),
    ("cmd-#", None),
    ("cmd-$", None),
    ("cmd-%", None),
    ("shift-cmd-q", None),
    ("ctrl-cmd-q", None),
    ("alt-cmd-d", None),
    ("alt-cmd-m", None),
    ("alt-cmd-escape", None),
];
const LINUX_KEEPS: &[&str] = &[
    "alt-tab",
    "shift-alt-tab",
    "alt-escape",
    "alt-space",
    "alt-`",
    "ctrl-space",
    "ctrl-escape",
    "ctrl-shift-escape",
    "ctrl-shift-u",
    "ctrl-shift-e",
];

#[test]
fn no_act_is_on_a_key_the_system_keeps() {
    for (name, key, _) in all(Os::Mac) {
        let kept = MAC_KEEPS.iter().find(|(k, _)| *k == key);
        assert!(kept.is_none_or(|(_, does)| *does == Some(name)), "{name}: macOS keeps {key}");
    }
    for (key, does) in MAC_KEEPS.iter().filter_map(|(key, does)| Some((key, (*does)?))) {
        let s = SHORTCUTS.iter().find(|s| s.name == does).unwrap();
        assert!(s.keys.mac.contains(key), "macOS leaves {key} to the app");
    }
    for (name, key, _) in all(Os::Other) {
        let (mods, base) = parts(key);
        let held: Vec<&str> = mods.split('-').collect();
        assert!(!held.contains(&"cmd"), "{name}: the desktop keeps Super, {key}");
        assert!(
            !(held.contains(&"ctrl") && held.contains(&"alt")),
            "{name}: the desktop keeps Ctrl+Alt, {key}"
        );
        assert!(!(held.contains(&"alt") && function_key(base)), "{name}: the desktop keeps {key}");
        assert!(!LINUX_KEEPS.contains(&key), "{name}: the desktop keeps {key}");
    }
}

#[test]
fn what_hands_know_is_there() {
    let known = [
        ("palette", ["cmd-k", "ctrl-k"]),
        ("palette", ["cmd-p", "ctrl-p"]),
        ("find", ["cmd-f", "ctrl-f"]),
        ("find-next", ["cmd-g", "ctrl-g"]),
        ("settings", ["cmd-,", "ctrl-,"]),
        ("refresh", ["cmd-r", "ctrl-r"]),
        ("go-back", ["cmd-[", "alt-left"]),
        ("go-forward", ["cmd-]", "alt-right"]),
        ("undo-strike", ["cmd-z", "ctrl-z"]),
        ("redo-strike", ["shift-cmd-z", "ctrl-y"]),
        ("copy", ["cmd-c", "ctrl-c"]),
        ("send", ["cmd-enter", "ctrl-enter"]),
        ("quit", ["cmd-q", "ctrl-q"]),
        ("close-tab", ["cmd-w", "ctrl-w"]),
        ("reopen-tab", ["shift-cmd-t", "ctrl-shift-t"]),
        ("go-to-tab", ["cmd-1", "ctrl-1"]),
    ];
    for (name, keys) in known {
        for (os, key) in BOTH.into_iter().zip(keys) {
            assert!(all(os).iter().any(|(n, k, _)| (*n, *k) == (name, key)), "{name} is not on {key}");
        }
    }
}

/// The signs of ours that a layout types with AltGr alone, from xkeyboard-config (`xkbcli compile-keymap`). All
/// others there are plain or with Shift. gpui reads a letter that is not Latin by its place, `[` and `]` too.
const LINUX_LAYOUTS: &[(&str, &str)] = &[
    ("us gb br lv pl ro ru gr il", ""),
    ("de fr es it pt ch se no dk fi ee cz sk hu si hr tr is be ca ua bg", "[]"),
    ("lt", "+0123456789="),
];

/// Where Apple moves a ⌘ shortcut of a sign the layout does not type plainly (gpui's `get_key_equivalents`).
const MAC_LAYOUTS: &[(&str, &[(char, char)])] = &[
    ("US, British, Polish Pro", &[]),
    ("German", &[('[', 'ö'), (']', 'ä'), ('=', '*')]),
    ("Swedish, Finnish", &[('[', 'ö'), (']', 'ä'), ('=', '`')]),
    ("Norwegian", &[('[', 'ø'), (']', 'æ'), ('=', '`')]),
    ("Danish", &[('[', 'æ'), (']', 'ø'), ('=', '`')]),
    ("Spanish", &[('[', 'ñ'), (']', '´'), ('=', '*')]),
    ("Italian", &[('[', 'ò'), (']', 'à'), ('=', '*')]),
    ("Portuguese", &[('[', 'ç'), (']', '~'), ('=', '*')]),
    ("Swiss German", &[('[', 'ö'), (']', 'ä'), ('=', '¨'), ('+', '!')]),
    ("Polish", &[('[', 'ó'), (']', '('), ('=', '['), ('+', ']'), (',', '.')]),
    ("Lithuanian", &[('=', 'ž'), ('+', 'Ž'), ('1', 'ą'), ('2', 'č'), ('9', 'ų'), ('0', 'ū')]),
    (
        "French",
        &[
            ('[', '^'),
            (']', '$'),
            ('1', '&'),
            ('2', 'é'),
            ('3', '"'),
            ('4', '\''),
            ('5', '('),
            ('6', '§'),
            ('7', 'è'),
            ('8', '!'),
            ('9', 'ç'),
            ('0', 'à'),
        ],
    ),
    ("Czech", &[('[', 'ú'), (']', ')'), ('+', '%'), ('1', '+'), ('2', 'ě'), ('9', 'í'), ('0', 'é')]),
];

/// No act hangs on a sign that needs AltGr together with Ctrl: it has a second key. A bare one may, AltGr or ⌥ is
/// then all that is held. Lithuanian types every digit so, and there the tabs and the zoom are Ctrl+AltGr.
#[test]
fn every_act_can_be_pressed_on_the_common_keyboards() {
    for (layouts, altgr) in LINUX_LAYOUTS {
        for s in SHORTCUTS
            .iter()
            .filter(|s| !s.keys.linux.is_empty() && s.name != TABS && !s.name.starts_with("zoom"))
        {
            let plain = s.keys.linux.iter().any(|k| {
                let (mods, base) = parts(k);
                mods.is_empty() || !altgr.contains(base) || base.chars().count() > 1
            });
            assert!(plain, "{} on {layouts}", s.name);
        }
    }
    for (layout, moves) in MAC_LAYOUTS {
        let mut bound = table(Os::Mac);
        let before = bound.clone();
        on_this_board(&mut bound, |c| moves.iter().find(|(from, _)| *from == c).map(|(_, to)| *to));
        assert_eq!(clashes(&bound), [], "{layout}");
        for (b, was) in bound.iter().zip(&before) {
            let still = was.keys.iter().all(|k| b.all().any(|now| now == k));
            assert!(still && b.keys.len() == was.keys.len(), "{}: {layout} loses a key", b.name);
            let typed = b.keys.iter().any(|k| {
                let (mods, base) = parts(k);
                let sign = Some(base).filter(|b| b.chars().count() == 1).and_then(|b| b.chars().next());
                !mods.contains("cmd")
                    || !"[]".contains(sign.unwrap_or('a'))
                    || moves.iter().any(|(_, to)| Some(*to) == sign)
                    || !moves.iter().any(|(from, _)| Some(*from) == sign)
            });
            assert!(typed, "{}: not to be typed on {layout}", b.name);
        }
        let back = bound.iter().find(|b| b.name == "go-back").unwrap();
        let to = moves.iter().find(|(from, _)| *from == '[').map_or('[', |(_, to)| *to);
        assert_eq!(back.keys, ["alt-left".to_string(), format!("cmd-{to}")], "{layout}");
    }
}

#[test]
fn a_moved_tab_key_still_goes_to_its_tab() {
    let mut bound = table(Os::Mac);
    // The second would land on a key that is taken, and stays.
    on_this_board(&mut bound, |c| {
        [('1', '&'), ('2', 'k'), ('3', '"')].iter().find(|(f, _)| *f == c).map(|(_, t)| *t)
    });
    let made = bindings(&bound);
    for (key, to) in [("cmd-1", 0), ("cmd-&", 0), ("cmd-2", 1), ("cmd-3", 2), ("cmd-\"", 2)] {
        let typed = [Keystroke::parse(key).unwrap()];
        let does = made.iter().find(|b| b.match_keystrokes(&typed) == Some(false)).expect(key);
        let want = if to == 0 { crate::GoTab::List } else { crate::GoTab::Tab(to - 1) };
        assert!(does.action().partial_eq(&want), "{key}");
    }
}

/// What the library's field does by itself, on either system, read in its source: this computer has only one half.
fn fields_own(os: Os) -> Vec<(String, String)> {
    let version = Regex::new(r#"gpui-base = \{ version = "=([\d.]+)""#).unwrap();
    let manifest = text("crates/desktop/kit/Cargo.toml");
    let named = format!("gpui-base-{}/src/input/base/state.rs", &version.captures(&manifest).unwrap()[1]);
    let cargo = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    // no folder: cargo's own, to read the library's source.
    let cargo = cargo.unwrap_or_else(|| Path::new(&std::env::var_os("HOME").unwrap()).join(".cargo"));
    let source =
        std::fs::read_dir(cargo.join("registry/src")).unwrap().map(|e| e.unwrap().path().join(&named));
    let source = source.into_iter().find(|p| p.exists()).unwrap_or_else(|| panic!("no {named} in {cargo:?}"));
    let source = std::fs::read_to_string(source).unwrap();
    let init = &source[source.find("pub(crate) fn init(").unwrap()..];
    let init = &init[..init.find("\n}\n").unwrap()];
    let one = Regex::new(r#"(?:#\[cfg\((.+)\)\]\s+)?KeyBinding::new\(\s*"([^"]+)",\s*(\w+)"#).unwrap();
    let mac = os == Os::Mac;
    let found: Vec<_> = one
        .captures_iter(init)
        .filter(|c| match c.get(1).map_or("", |m| m.as_str()) {
            "" | r#"any(target_os = "macos", target_os = "linux")"# => true,
            r#"target_os = "macos""# => mac,
            r#"not(target_os = "macos")"# | r#"not(any(target_os = "macos", target_os = "windows"))"# => !mac,
            r#"target_os = "windows""# | r#"not(any(target_os = "macos", target_os = "linux"))"# => false,
            other => panic!("on which system is {other}?"),
        })
        .map(|c| (written(&c[2], os).unwrap(), c[3].to_string()))
        .collect();
    assert!(found.len() > 40, "{os:?}: {}", found.len());
    found
}

struct Page {
    field: Entity<TextField>,
    focus: FocusHandle,
    acts: Vec<(&'static str, Box<dyn gpui::Action>)>,
}

thread_local! {
    static HEARD: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut page = div().size_full().track_focus(&self.focus).key_context("Murdock");
        for (name, act) in &self.acts {
            let name = *name;
            page.interactivity()
                .on_boxed_action(&**act, move |_, _, _| HEARD.with_borrow_mut(|h| h.push(name)));
        }
        page.child(self.field.clone())
    }
}

/// In the middle of a text, and of one line or many, a key that writes or moves there does only that.
#[gpui::test]
fn a_field_keeps_its_keys_with_either_systems_table(cx: &mut TestAppContext) {
    cx.update(crate::field::init);
    for (os, lines) in BOTH.into_iter().flat_map(|os| [(os, false), (os, true)]) {
        let own = fields_own(os);
        cx.update(|cx| {
            cx.clear_key_bindings();
            let names: Vec<&str> = cx.all_action_names().to_vec();
            let made = own.iter().filter(|(_, act)| act != "Enter").map(|(key, act)| {
                let ends = format!("::{act}");
                let mut named = names.iter().filter(|n| n.ends_with(&ends));
                let name = named.clone().find(|n| n.starts_with("input")).or_else(|| named.next());
                let act = cx.build_action(name.unwrap_or_else(|| panic!("no act {act}")), None).unwrap();
                gpui::KeyBinding::load(
                    key,
                    act,
                    Some(std::rc::Rc::new(gpui::KeyBindingContextPredicate::parse("Input").unwrap())),
                    false,
                    None,
                    cx,
                )
                .unwrap()
            });
            let made: Vec<_> = made.collect();
            cx.bind_keys(made);
            cx.bind_keys(bindings(&table(os)));
        });
        let (page, cx) = cx.add_window_view(|_, cx| Page {
            field: cx.new(|cx| {
                if lines { TextField::new("here", cx) } else { TextField::new("here", cx).single_line() }
            }),
            focus: cx.focus_handle(),
            acts: SHORTCUTS
                .iter()
                .filter_map(|s| Some((s.name, binding(s.name, 0, "f1", None)?.action().boxed_clone())))
                .collect(),
        });
        let field = page.read_with(cx, |p, _| p.field.clone());
        cx.run_until_parked();
        cx.update(|window, cx| window.focus(&field.read(cx).focus_handle.clone(), cx));
        cx.run_until_parked();
        for (name, key, context) in all(os) {
            if !(context.is_none() || context == APP)
                || FIXED.contains(&name)
                || [TABS, "back"].contains(&name)
            {
                continue;
            }
            field.update(cx, |f, cx| f.set_text("one two three", cx));
            let left = if os == Os::Mac { "alt-left" } else { "ctrl-left" };
            cx.simulate_keystrokes(left);
            HEARD.take();
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            let heard = HEARD.take();
            let fields = own.iter().any(|(k, _)| k == key);
            let passed_on = match name {
                // It finds in the page, and there is nothing picked to copy.
                "find" | "search-files" | "copy" => true,
                // None of our fields indents, and a browser goes back a page there.
                "go-back" | "go-forward" => parts(key).1.len() == 1,
                _ => false,
            };
            let want: &[&str] = if fields && !passed_on { &[] } else { &[name] };
            assert_eq!(heard, want, "{key} ({name}) on {os:?}, many lines: {lines}");
        }
    }
}

#[test]
fn nothing_that_types_fires_from_a_field() {
    for os in BOTH {
        for (name, key, context) in all(os) {
            assert!(!types(key, os) || !(context.is_none() || context == APP), "{name}: {key} types, {os:?}");
        }
    }
    let letters = [
        ("r", true),
        ("alt-r", true),
        ("cmd-r", false),
        ("escape", false),
        ("f5", false),
        ("alt-left", true),
    ];
    for (key, typed) in letters {
        assert_eq!(types(key, Os::Mac), typed && key != "alt-left", "{key}");
    }
    assert!(!types("alt-r", Os::Other));
    let bound = read(Os::current(), &config(&[("refresh", &["r"])])).bound;
    let made = bindings(&bound);
    let does = made.iter().find(|b| b.action().partial_eq(&Refresh)).unwrap();
    assert_eq!(
        does.predicate().unwrap().to_string(),
        gpui::KeyBindingContextPredicate::parse(KEYS.unwrap()).unwrap().to_string()
    );
}

#[test]
fn a_config_that_cannot_be_done_is_said_and_never_ends_the_app() {
    let wrong = |says: &[(&str, &[&str])]| {
        let read = read(Os::Other, &config(says));
        bindings(&read.bound);
        read.wrong
    };
    assert_eq!(wrong(&[]), [""; 0]);
    assert_eq!(wrong(&[("next-file", &["j"]), ("prev-file", &["k"])]), [""; 0], "the example of the docs");
    assert_eq!(
        wrong(&[("next-hunk", &["x"]), ("comment", &["x"])]),
        ["x is both next-hunk and comment, and only one of them hears it"]
    );
    assert_eq!(wrong(&[("look", &["x"]), ("next-line", &["x"])]), [""; 0], "never at once");
    assert_eq!(wrong(&[("refresh", &["secondary-r"])]), [""; 0], "it ended the app as it started");
    assert_eq!(wrong(&[("fly", &["f"])]), ["fly: nothing is called that"]);
    assert_eq!(wrong(&[("down", &["pgdn"])]), ["down: no key is called `pgdn`"]);
    assert_eq!(wrong(&[("down", &[""])]), ["down: a key is missing"]);
    assert_eq!(
        wrong(&[("down", &["shift-/"])]),
        ["down: `shift-/` is never pressed: write the sign that Shift makes of `/`"]
    );
    assert_eq!(wrong(&[("send", &["f"])]), ["send: this key cannot be changed"]);
    let same = read(Os::Mac, &config(&[("refresh", &["cmd-shift-o"])])).bound;
    let keys = |name: &str| same.iter().find(|b| b.name == name).unwrap().keys.clone();
    assert_eq!(
        (keys("refresh"), keys("palette")),
        (vec!["shift-cmd-o".into()], vec!["cmd-k".into(), "cmd-p".into()])
    );
    let taken = wrong(&[("comment", &["ctrl-enter"])]);
    assert_eq!(taken, ["Ctrl+Enter is both send and comment, and only one of them hears it"]);
}

/// The shortcuts of `docs/ui-flow.md`, as the table has them.
fn page() -> String {
    let mut out = String::from("| name | does | Mac | Linux |\n|---|---|---|---|\n");
    for (mac, linux) in table(Os::Mac).iter().zip(table(Os::Other)) {
        let cell = |keys: String| if keys.is_empty() { String::new() } else { format!("`{keys}`") };
        let (mac_keys, linux) = (cell(mac.pretty_for(Os::Mac)), cell(linux.pretty_for(Os::Other)));
        out += &format!("| `{}` | {} | {mac_keys} | {linux} |\n", mac.name, mac.what);
    }
    out
}

#[test]
fn the_page_in_docs_is_the_table() {
    let path = "docs/ui-flow.md";
    let there = text(path);
    let from = there.find("| name | does | Mac | Linux |").expect("the table in Shortcuts");
    let to = from + there[from..].find("\n\n").unwrap() + 1;
    if std::env::var_os("MURDOCK_BLESS").is_some() {
        std::fs::write(root().join(path), format!("{}{}{}", &there[..from], page(), &there[to..])).unwrap();
        return;
    }
    assert!(
        there[from..to] == page(),
        "{path} is behind keys.rs: MURDOCK_BLESS=1 just test --bin murdock -- keys::laws"
    );
}

/// The rows of the site's tables of keys, and the acts each is about.
const SITE: &[(&str, &[&str])] = &[
    ("`home` `end`", &["first", "last"]),
    ("`page up` `page down`", &["page-up", "page-down"]),
    ("`space` `shift-space`", &["read-on", "read-back"]),
    ("`]` `[`", &["next-file", "prev-file"]),
    ("`l` `h`", &["next-file", "prev-file"]),
    ("`n` `p`", &["next-hunk", "prev-hunk"]),
    ("`shift-n` `shift-p`", &["next-thread", "prev-thread"]),
    ("`↓` `↑`", &["next-line", "prev-line"]),
    ("`c`", &["comment"]),
    ("`tab`", &["focus-pane"]),
    ("`enter`", &["open"]),
    ("`←` `→`", &["fold-folder", "open-folder"]),
    ("`shift-tab`", &["focus-tabs"]),
    ("`e` `shift-e`", &["expand-below", "expand-above"]),
    ("`shift-x`", &["expand-file"]),
    ("`a`", &["artifacts"]),
    ("`i`", &["stack-help"]),
    ("`?`", &["keys"]),
];

/// Every key written in words is one of the table's, and in a table of keys it is that act's.
#[test]
fn the_keys_said_in_the_docs_and_on_the_site_are_in_the_table() {
    let plain = |said: &str| {
        said.replace("page up", "pageup")
            .replace("page down", "pagedown")
            .replace('↓', "down")
            .replace('↑', "up")
            .replace('←', "left")
            .replace('→', "right")
    };
    let mut rows = 0;
    let mut pages = files("site/src/content/docs", ".md");
    pages.extend(files("docs", ".md"));
    pages.extend(files(".claude/skills/verify-murdock", ".md"));
    let of = |os: Os| -> BTreeSet<String> {
        let own = fields_own(os).into_iter().map(|(key, _)| key);
        own.chain(all(os).iter().map(|(_, k, _)| k.to_string()))
            .map(|k| pretty_for(&k, os).replace('↵', "Enter"))
            .collect()
    };
    let (macs, linuxes) = (of(Os::Mac), of(Os::Other));
    let mac = Regex::new(r"[⌃⌥⇧]*⌘(Enter|[^\s`*,.;:)-]|,)").unwrap();
    let linux = Regex::new(r"(?:Ctrl|Alt|Super)\+(?:Shift\+)?(?:Enter|Tab|[^\s`*]|,)").unwrap();
    let quoted = Regex::new("`([^`]+)`").unwrap();
    for (path, page) in &pages {
        for (n, line) in page.lines().enumerate() {
            for said in mac.find_iter(line) {
                assert!(
                    macs.contains(&said.as_str().replace('↵', "Enter")),
                    "{path}:{}: {} is no key on a Mac",
                    n + 1,
                    said.as_str()
                );
            }
            for said in linux.find_iter(line) {
                assert!(
                    linuxes.contains(&said.as_str().replace('↵', "Enter")),
                    "{path}:{}: {} is no key on Linux",
                    n + 1,
                    said.as_str()
                );
            }
        }
        for table in page.split("| Key |").skip(1).filter(|_| path.contains("/site/")) {
            for row in table.lines().skip(2).take_while(|l| l.starts_with('|')) {
                let cell = row.split('|').nth(1).unwrap().trim();
                let acts = SITE
                    .iter()
                    .find(|(said, _)| *said == cell)
                    .unwrap_or_else(|| panic!("{path}: {cell} is about which act?"));
                let keys: Vec<String> = quoted.captures_iter(cell).map(|c| plain(&c[1])).collect();
                for (key, act) in keys.iter().zip(acts.1) {
                    let s = SHORTCUTS.iter().find(|s| s.name == *act).unwrap();
                    assert!(
                        BOTH.iter().all(|os| s.keys.on(*os).contains(&key.as_str())),
                        "{path}: {act} is not on {key}"
                    );
                }
                rows += 1;
            }
        }
    }
    assert!(rows >= SITE.len(), "the tables are not read: {rows}");
}

/// Every act has a line of the sheet, and every act a line of code asks the key of is one of the table's.
#[test]
fn the_sheet_has_every_act_and_the_buttons_ask_for_real_ones() {
    for b in table(Os::Mac) {
        assert!(
            Group::ALL.contains(&b.group) && !b.what.is_empty() && !b.pretty_for(Os::Mac).is_empty(),
            "{}",
            b.name
        );
    }
    let asks = Regex::new(r#"\b(?:shortcut|pressing)\("([^"]+)"\)"#).unwrap();
    let mut asked = 0;
    for (path, source) in files("crates/desktop/src", ".rs") {
        for name in asks.captures_iter(&source) {
            assert!(SHORTCUTS.iter().any(|s| s.name == &name[1]), "{path}: no act is called {}", &name[1]);
            asked += 1;
        }
    }
    assert!(asked > 20, "{asked}");
}

#[test]
fn the_sending_key_is_the_kits() {
    let sends = SHORTCUTS.iter().find(|s| s.name == "send").unwrap();
    for os in BOTH {
        assert_eq!(sends.keys.on(os), [written("secondary-enter", os).unwrap()]);
    }
}

#[test]
fn a_tab_key_that_is_taken_leaves_the_others_their_tabs() {
    let ctrl = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    let of = |says: &[(&str, &[&str])], key: &str| {
        let typed = [Keystroke::parse_with_os(&format!("{ctrl}-{key}"), host_os()).unwrap()];
        let made = bindings(&read(Os::current(), &config(says)).bound);
        made.iter()
            .find(|b| b.match_keystrokes(&typed) == Some(false))
            .map(|b| b.action().boxed_clone())
            .unwrap()
    };
    let three = format!("{ctrl}-3");
    let taken: &[(&str, &[&str])] = &[("refresh", &[&three])];
    assert!(of(taken, "3").partial_eq(&Refresh));
    assert!(of(taken, "4").partial_eq(&crate::GoTab::Tab(2)));
    assert!(of(taken, "8").partial_eq(&crate::GoTab::Tab(6)));
    assert!(of(taken, "9").partial_eq(&crate::GoTab::Last));
    let (one, four) = (format!("{ctrl}-1"), format!("{ctrl}-4"));
    let unread: &[(&str, &[&str])] = &[(TABS, &[&one, "nokey", &four])];
    assert!(of(unread, "4").partial_eq(&crate::GoTab::Tab(1)), "the third of them, as written");
}

/// Of every act, whatever `[keys]` puts it on.
#[test]
fn no_key_of_the_config_that_types_is_heard_in_a_field_or_by_the_menu_bar() {
    let mut typing = KeyContext::new_with_defaults(host_os());
    ["Murdock", "zooms", "player", "film", "artifacts"].into_iter().for_each(|c| typing.add(c));
    let at = [typing, KeyContext::parse("Field").unwrap(), KeyContext::parse("Input").unwrap()];
    for s in SHORTCUTS.iter().filter(|s| !FIXED.contains(&s.name)) {
        let says = config(&[(s.name, &["q"])]);
        let read = read(Os::current(), &says);
        let keymap = gpui::Keymap::new(bindings(&read.bound));
        let heard = keymap.bindings_for_input(&[Keystroke::parse("q").unwrap()], &at).0;
        assert!(heard.is_empty(), "{} takes a letter out of a field", s.name);
        assert_eq!(in_menu_bar(&read.bound, s.name), s.name == "back", "{}", s.name);
        assert_eq!(!read.wrong.is_empty(), s.name == "back", "{}: {:?}", s.name, read.wrong);
    }
    assert!(!in_menu_bar(&table(Os::Mac), "keys"));
}
