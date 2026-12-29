//! Every key of the app, for a Mac and for Linux both, whichever this is: the tests hold the two on either
//! (`keys/laws.rs`). What a key does while something of the kit has the keyboard is the kit's: a field, a menu,
//! a drag. A key that is said anywhere is read from here.

use std::collections::BTreeMap;

use gpui::KeyBinding;

use crate::{
    Back, CloseWindow, CommentHere, Copy, CopyFrame, CycleSpeed, ExpandAbove, ExpandBelow, ExpandFile,
    FileMenu, FindNext, FindOpen, FindPrev, FocusPane, FocusTabs, FoldFolder, FullScreen, GoBack, GoForward,
    Look, NextFile, NextHunk, NextTab, NextThread, Open, OpenFolder, OpenLink, OpenPalette, PlayPause,
    PrevFile, PrevHunk, PrevTab, PrevThread, Refresh, ReopenTab, RepoAfter, RepoBefore, SearchFiles,
    SeekBack, SeekForward, ShowKeys, Strike, StrikeRedo, StrikeUndo, ToStart, ToggleArtifacts, Walk,
    WalkLine, ZoomFit, ZoomIn, ZoomOut,
};
use murdock_kit::list::Step;

#[cfg(test)]
mod laws;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    App,
    Change,
    Editor,
    Player,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::App, Group::Change, Group::Editor, Group::Player];

    pub fn title(self) -> &'static str {
        match self {
            Group::App => "Everywhere",
            Group::Change => "Reading a change",
            Group::Editor => "In a focused editor",
            Group::Player => "Watching a recording",
        }
    }
}

const APP: Option<&str> = Some("Murdock");
pub const MODE: (&str, &str) = ("mode", "keys");

/// It has to be **this** rather than a `!typing` negation on the binding, because gpui matches
/// a predicate at any depth of the dispatch path (`KeyBindingContextPredicate::depth_of`): a
/// context on the root is live however deep the focus is under it, so a focused field cannot
/// shadow the root's `j` — only the root declining to publish the mode can.
const KEYS: Option<&str> = Some("Murdock && mode == keys");
/// The rows of a list, and the themes while Settings shows them.
const ROWS: Option<&str> = Some("Murdock && (mode == keys || themes)");
const SEARCH: Option<&str> = Some("Murdock && (mode == keys || settings)");
/// The list of pull requests is the page in front.
const LIST: Option<&str> = Some("Murdock && list && mode == keys");
/// A page of text is in front and has the keys.
const TEXT: Option<&str> = Some("Murdock && text && mode == keys");
const IDE: Option<&str> = Some("Murdock && ide && mode == keys");
const DEMO: Option<&str> = Some("Murdock && player && mode == keys");
/// A recording has the keys, or it is shown large and waits to be played.
const PLAY: Option<&str> = Some("Murdock && (player || film) && mode == keys");
/// The code has the keyboard, and not the files beside it.
const CODE: Option<&str> = Some("Murdock && code && mode == keys");
/// The arrows: through a recording, or from one artifact to the next.
const STEPS: Option<&str> = Some("Murdock && (player || artifacts) && mode == keys");
/// An artifact that zooms is in front. They are no letters, so they are live beside a comment being written.
const CLOSE: Option<&str> = Some("Murdock && zooms");
/// The same for a key of `[keys]` that types.
const CLOSE_TYPED: Option<&str> = Some("Murdock && zooms && mode == keys");

/// How near the person a context is. Where two have a key at once the nearer one takes it: a recording over the
/// page it is on, a page over what holds everywhere. Two that are as near may not share one (`clashes`).
fn nearness(context: Option<&str>) -> u8 {
    match context {
        LIST | TEXT | CODE | IDE => 1,
        DEMO | PLAY | STEPS | CLOSE => 2,
        _ => 0,
    }
}

/// Pages of which only one is in front.
const APART: [(Option<&str>, Option<&str>); 4] = [(LIST, TEXT), (LIST, CODE), (LIST, IDE), (TEXT, CODE)];

/// The keys of one act on each system.
#[derive(Clone, Copy)]
pub struct Keys {
    pub mac: &'static [&'static str],
    pub linux: &'static [&'static str],
}

impl Keys {
    pub fn on(self, os: Os) -> &'static [&'static str] {
        match os {
            Os::Mac => self.mac,
            Os::Other => self.linux,
        }
    }
}

const fn both(keys: &'static [&'static str]) -> Keys {
    Keys { mac: keys, linux: keys }
}

const fn each(mac: &'static [&'static str], linux: &'static [&'static str]) -> Keys {
    Keys { mac, linux }
}

/// On Linux ⌘ is Super, which the desktop keeps, so nothing there is on it.
macro_rules! cmd {
    ($($mac:literal / $linux:literal),+) => { each(&[$($mac),+], &[$($linux),+]) };
}

pub struct Shortcut {
    pub name: &'static str,
    pub keys: Keys,
    pub what: &'static str,
    pub group: Group,
    pub context: Option<&'static str>,
}

const fn s(name: &'static str, keys: Keys, what: &'static str, group: Group) -> Shortcut {
    Shortcut { name, keys, what, group, context: KEYS }
}

const fn m(name: &'static str, keys: Keys, what: &'static str, group: Group) -> Shortcut {
    Shortcut { name, keys, what, group, context: APP }
}

/// Of the whole app, whatever has the keyboard.
const fn a(name: &'static str, keys: Keys, what: &'static str) -> Shortcut {
    Shortcut { name, keys, what, group: Group::App, context: None }
}

const fn d(name: &'static str, keys: Keys, what: &'static str) -> Shortcut {
    Shortcut { name, keys, what, group: Group::Player, context: DEMO }
}

const fn e(name: &'static str, keys: Keys, what: &'static str, group: Group) -> Shortcut {
    Shortcut { name, keys, what, group, context: IDE }
}

const fn z(name: &'static str, keys: Keys, what: &'static str) -> Shortcut {
    Shortcut { name, keys, what, group: Group::Change, context: CLOSE }
}

const fn r(name: &'static str, keys: Keys, what: &'static str) -> Shortcut {
    Shortcut { name, keys, what, group: Group::App, context: ROWS }
}

const fn c(name: &'static str, keys: Keys, what: &'static str) -> Shortcut {
    Shortcut { name, keys, what, group: Group::Change, context: CODE }
}

const fn t(name: &'static str, keys: Keys, what: &'static str) -> Shortcut {
    Shortcut { name, keys, what, group: Group::Change, context: TEXT }
}

/// The kit hears it itself, so `[keys]` cannot move it.
const FIXED: &[&str] = &["send"];
/// A field's library has these keys too, for a search of its own that no field here has.
const OVER_FIELDS: &[&str] = &["find", "search-files"];
/// The first goes to the list, the others to the tabs.
const TABS: &str = "go-to-tab";
/// Its ninth goes to the last tab, as in a browser.
const LAST_TAB: usize = 8;

pub const SHORTCUTS: &[Shortcut] = &[
    r("down", both(&["j", "down"]), "Next row, or a few lines down the page or the code"),
    r("up", both(&["k", "up"]), "Previous row, or a few lines up"),
    r("first", each(&["home", "cmd-up"], &["home"]), "First row, or the top of the page or the code"),
    r("last", each(&["end", "cmd-down"], &["end"]), "Last row, or the end of the page or the code"),
    r("page-down", both(&["pagedown"]), "A page down the rows, the text or the code"),
    r("page-up", both(&["pageup"]), "A page up the rows, the text or the code"),
    s(
        "open",
        both(&["enter"]),
        "Open what is selected; in the file tree fold the folder, or go into the file's code",
        Group::App,
    ),
    Shortcut {
        name: "look",
        keys: both(&["space"]),
        what: "What the row in the list leaves out, or put it away",
        group: Group::App,
        context: LIST,
    },
    Shortcut { name: "back", keys: both(&["escape"]), what: "Back", group: Group::App, context: APP },
    s(
        "fold-folder",
        both(&["left"]),
        "Fold a folder of the file tree or go to the one it is in, or go to the tab before",
        Group::App,
    ),
    s(
        "open-folder",
        both(&["right"]),
        "Open a folder of the file tree, go into it or into the file's code, or go to the next tab",
        Group::App,
    ),
    Shortcut {
        name: "repository-before",
        keys: both(&["left"]),
        what: "The list of the repository before, in the row over it",
        group: Group::App,
        context: LIST,
    },
    Shortcut {
        name: "repository-after",
        keys: both(&["right"]),
        what: "The list of the next repository",
        group: Group::App,
        context: LIST,
    },
    m("refresh", cmd!("cmd-r" / "ctrl-r"), "Ask the host again", Group::App),
    m("open-link", cmd!("cmd-v" / "ctrl-v"), "Open the link on the clipboard", Group::App),
    m(
        "palette",
        cmd!("shift-cmd-o" / "ctrl-shift-o", "cmd-k" / "ctrl-k", "cmd-p" / "ctrl-p"),
        "Find a repository, pull request or branch",
        Group::App,
    ),
    m(
        "reopen-tab",
        cmd!("shift-cmd-t" / "ctrl-shift-t"),
        "Reopen the tab closed last; again for the one before",
        Group::App,
    ),
    m("go-back", each(&["alt-left", "cmd-["], &["alt-left", "ctrl-["]), "Back a page in the tab", Group::App),
    m(
        "go-forward",
        each(&["alt-right", "cmd-]"], &["alt-right", "ctrl-]"]),
        "Forward a page in the tab",
        Group::App,
    ),
    Shortcut {
        name: TABS,
        keys: each(
            &["cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9"],
            &["ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9"],
        ),
        what: "The list, a tab by its place, or by the ninth key the last tab",
        group: Group::App,
        context: APP,
    },
    a("close-tab", cmd!("cmd-w" / "ctrl-w"), "Close the tab, or the window"),
    m("settings", cmd!("cmd-," / "ctrl-,"), "Settings", Group::App),
    a("quit", cmd!("cmd-q" / "ctrl-q"), "Quit"),
    a("hide", each(&["cmd-h"], &[]), "Hide the window"),
    a("hide-others", each(&["alt-cmd-h"], &[]), "Hide every other app"),
    a("minimize", each(&["cmd-m"], &[]), "Put the window in the Dock"),
    a("window-full-screen", each(&["ctrl-cmd-f"], &[]), "The window over the whole screen, or back"),
    m("copy", cmd!("cmd-c" / "ctrl-c"), "Copy what is selected", Group::App),
    m(
        "send",
        cmd!("cmd-enter" / "ctrl-enter"),
        "Send what is written, or press a dialog's button",
        Group::App,
    ),
    m("select-all", cmd!("cmd-a" / "ctrl-a"), "Select the whole file's code", Group::App),
    s("keys", both(&["?"]), "This sheet", Group::App),
    Shortcut {
        name: "search",
        keys: both(&["/"]),
        what: "Search Settings, or filter the list",
        group: Group::App,
        context: SEARCH,
    },
    t("read-on", both(&["space"]), "On through the text, a page at a time"),
    t("read-back", both(&["shift-space"]), "Back up the text"),
    s("next-file", both(&["]", "l"]), "Next file of the change. On its page: open the code", Group::Change),
    s("prev-file", both(&["[", "h"]), "Previous file", Group::Change),
    s("next-hunk", both(&["n"]), "Next hunk", Group::Change),
    s("prev-hunk", both(&["p"]), "Previous hunk", Group::Change),
    c("next-line", both(&["down"]), "Next line of the code"),
    c("prev-line", both(&["up"]), "Previous line"),
    c("pick-down", both(&["shift-down"]), "Pick the lines from here down"),
    c("pick-up", both(&["shift-up"]), "Pick them upwards"),
    s("comment", both(&["c"]), "Comment on the line, on the picked ones, or on the change", Group::Change),
    s("next-thread", both(&["shift-n"]), "Next thread", Group::Change),
    s("prev-thread", both(&["shift-p"]), "Previous thread", Group::Change),
    s("stack-help", both(&["i"]), "Show stack merge help. Enter opens the guide", Group::Change),
    s(
        "focus-pane",
        both(&["tab"]),
        "The file tree, then the code and back; elsewhere the next button or field",
        Group::Change,
    ),
    s(
        "focus-tabs",
        both(&["shift-tab"]),
        "The file tabs, where Space takes one to move it, then Changes and Files, then the button before",
        Group::Change,
    ),
    s(
        "strike",
        both(&["backspace", "delete"]),
        "Strike out the picked or selected lines, or put them back",
        Group::Change,
    ),
    m("undo-strike", cmd!("cmd-z" / "ctrl-z"), "Take back the last strike", Group::Change),
    m(
        "redo-strike",
        each(&["shift-cmd-z"], &["ctrl-shift-z", "ctrl-y"]),
        "Strike it out again",
        Group::Change,
    ),
    s("artifacts", both(&["a"]), "Open or close the artifacts beside a pull request", Group::Change),
    z("zoom-in", cmd!("cmd-=" / "ctrl-=", "cmd-+" / "ctrl-+"), "Zoom in on the artifact in front"),
    z("zoom-out", cmd!("cmd--" / "ctrl--"), "Zoom out"),
    z("zoom-fit", cmd!("cmd-0" / "ctrl-0"), "Back to its first size"),
    s("expand-below", both(&["e"]), "Expand context under the hunk in view", Group::Change),
    s("expand-above", both(&["shift-e"]), "Expand context over it", Group::Change),
    s("expand-file", both(&["shift-x"]), "Show the whole file", Group::Change),
    s(
        "file-menu",
        each(&["shift-f10"], &["shift-f10", "menu"]),
        "What can be done with the file the tree or the tabs are on",
        Group::Change,
    ),
    m(
        "find",
        cmd!("cmd-f" / "ctrl-f"),
        "Find in the file showing, search Settings, or filter the list",
        Group::Change,
    ),
    m(
        "search-files",
        cmd!("shift-cmd-f" / "ctrl-shift-f"),
        "Search every file of the change's checkout",
        Group::Change,
    ),
    m("find-next", cmd!("cmd-g" / "ctrl-g"), "Next match", Group::Change),
    m("find-prev", cmd!("shift-cmd-g" / "ctrl-shift-g"), "Previous match", Group::Change),
    m("find-case", cmd!("alt-cmd-c" / "alt-c"), "Find: match case", Group::Change),
    m("find-word", cmd!("alt-cmd-w" / "alt-w"), "Find: whole word", Group::Change),
    m("find-regex", cmd!("alt-cmd-r" / "alt-r"), "Find: regular expression", Group::Change),
    e("next-tab", both(&["ctrl-tab"]), "Previously opened file", Group::Editor),
    e("prev-tab", both(&["ctrl-shift-tab"]), "Back the other way through opened files", Group::Editor),
    Shortcut {
        name: "play-pause",
        keys: both(&["space"]),
        what: "Play or pause the recording",
        group: Group::Player,
        context: PLAY,
    },
    Shortcut {
        name: "seek-back",
        keys: both(&["left"]),
        what: "A second back, or the artifact before",
        group: Group::Player,
        context: STEPS,
    },
    Shortcut {
        name: "seek-forward",
        keys: both(&["right"]),
        what: "A second on, or the next artifact",
        group: Group::Player,
        context: STEPS,
    },
    d("to-start", both(&["home"]), "Back to the start"),
    d("speed", both(&["s"]), "Play at 1×, 1.5× or 2×"),
    d("full-screen", both(&["f"]), "Full screen, or out of it"),
    d("copy-frame", both(&["c"]), "Copy the frame showing, to paste into the pull request"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Bound {
    pub name: &'static str,
    pub keys: Vec<String>,
    /// Which of the act's keys each of `keys` is, as written: a tab key says its tab by it.
    pub places: Vec<usize>,
    /// Bound as well, and not shown: this keyboard types one of `keys` in their place.
    /// With which of the act's keys it is.
    pub also: Vec<(usize, String)>,
    pub what: &'static str,
    pub group: Group,
    pub context: Option<&'static str>,
}

impl Bound {
    fn all(&self) -> impl Iterator<Item = &String> {
        self.keys.iter().chain(self.also.iter().map(|(_, key)| key))
    }

    pub fn pretty_for(&self, os: Os) -> String {
        let mut all = self.keys.iter().map(|k| pretty_for(k, os));
        match (self.name, all.len()) {
            (TABS, 3..) => {
                format!("{} … {}", all.next().unwrap_or_default(), all.next_back().unwrap_or_default())
            }
            _ => all.collect::<Vec<_>>().join("  "),
        }
    }

    pub fn pretty(&self) -> String {
        self.pretty_for(Os::current())
    }
}

/// The keys in effect, and what in `[keys]` could not be done as it is written.
#[derive(Default)]
pub struct Keyboard {
    pub bound: Vec<Bound>,
    pub wrong: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Other,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(target_os = "macos") { Os::Mac } else { Os::Other }
    }
}

pub(crate) fn primary(key: &str) -> String {
    pretty(&format!("secondary-{key}"))
}

/// The key that picks in a menu, which nobody can bind to something else.
pub(crate) fn enter() -> String {
    pretty("enter")
}

pub(crate) fn pretty(key: &str) -> String {
    pretty_for(key, Os::current())
}

/// The modifiers, and the key they are held with.
fn parts(key: &str) -> (&str, &str) {
    match key.strip_suffix("--") {
        Some(m) => (m, "-"),
        None => match key.rsplit_once('-') {
            Some((m, b)) if !b.is_empty() => (m, b),
            _ => ("", key),
        },
    }
}

pub(crate) fn pretty_for(key: &str, os: Os) -> String {
    let (mods, base) = parts(key);
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut sup = false;
    let mut fn_ = false;
    if !mods.is_empty() {
        for m in mods.split('-') {
            match m {
                "ctrl" | "control" => ctrl = true,
                "alt" | "option" => alt = true,
                "shift" => shift = true,
                "cmd" | "super" | "win" => sup = true,
                "fn" => fn_ = true,
                "secondary" => match os {
                    Os::Mac => sup = true,
                    Os::Other => ctrl = true,
                },
                _ => return key.to_string(),
            }
        }
    }
    let named = match (base, os) {
        ("enter", Os::Mac) => "↵",
        ("enter", Os::Other) => "Enter",
        ("escape" | "esc", _) => "Esc",
        ("up", _) => "↑",
        ("down", _) => "↓",
        ("left", _) => "←",
        ("right", _) => "→",
        ("tab", Os::Mac) => "⇥",
        ("tab", Os::Other) => "Tab",
        ("backspace", Os::Mac) => "⌫",
        ("backspace", Os::Other) => "Backspace",
        ("delete", Os::Mac) => "⌦",
        ("delete", Os::Other) => "Del",
        ("space", _) => "Space",
        ("home", _) => "Home",
        ("end", _) => "End",
        ("pageup", _) => "PgUp",
        ("pagedown", _) => "PgDn",
        ("menu", _) => "Menu",
        (other, _) => other,
    };
    let modified = ctrl || alt || shift || sup || fn_;
    let upper = modified && named.chars().count() == 1 || function_key(named);
    let base = if upper { named.to_uppercase() } else { named.to_string() };
    match os {
        Os::Mac => {
            let mut out = String::new();
            for (on, g) in [(fn_, "fn"), (ctrl, "⌃"), (alt, "⌥"), (shift, "⇧"), (sup, "⌘")] {
                if on {
                    out.push_str(g);
                }
            }
            out + &base
        }
        Os::Other => {
            let mut parts: Vec<&str> = Vec::new();
            for (on, w) in [(fn_, "Fn"), (sup, "Super"), (ctrl, "Ctrl"), (alt, "Alt"), (shift, "Shift")] {
                if on {
                    parts.push(w);
                }
            }
            parts.push(&base);
            parts.join("+")
        }
    }
}

/// One way to write a key: the modifiers in Apple's order, `secondary` as what it is here.
fn written(key: &str, os: Os) -> Result<String, String> {
    let on = match os {
        Os::Mac => gpui::OperatingSystem::Mac,
        Os::Other => gpui::OperatingSystem::Linux,
    };
    let mut all = Vec::new();
    for one in key.split_whitespace() {
        let k = gpui::Keystroke::parse_with_os(one, on).map_err(|_| format!("`{one}` is not a key"))?;
        let (held, base) = (k.modifiers, k.key.as_str());
        let sign = base.chars().count() == 1;
        if !sign && !NAMED.contains(&base) && !function_key(base) {
            return Err(format!("no key is called `{base}`"));
        }
        if held.shift && sign && base.to_lowercase() == base.to_uppercase() {
            return Err(format!("`{one}` is never pressed: write the sign that Shift makes of `{base}`"));
        }
        let mods = [
            (held.function, "fn-"),
            (held.control, "ctrl-"),
            (held.alt, "alt-"),
            (held.shift, "shift-"),
            (held.platform, "cmd-"),
        ];
        all.push(mods.iter().filter(|(on, _)| *on).map(|(_, m)| *m).collect::<String>() + base);
    }
    if all.is_empty() { Err("a key is missing".into()) } else { Ok(all.join(" ")) }
}

const NAMED: &[&str] = &[
    "enter",
    "escape",
    "tab",
    "space",
    "backspace",
    "delete",
    "insert",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
    "menu",
];

fn function_key(base: &str) -> bool {
    base.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=35).contains(&n))
}

/// Whether it writes or moves in a field, so that it may do nothing else while one has the keyboard.
fn types(key: &str, os: Os) -> bool {
    let first = key.split_whitespace().next().unwrap_or_default();
    let (mods, base) = parts(first);
    let holds = |m: &str| mods.split('-').any(|held| held == m);
    let signs = os == Os::Mac && holds("alt") && base.chars().count() == 1;
    base != "escape"
        && !function_key(base)
        && !["ctrl", "cmd", "fn"].into_iter().any(holds)
        && (signs || !holds("alt"))
}

/// The keys `[keys]` leaves in effect. An act named there has only those, and another that had one of them by
/// default loses it.
pub fn read(os: Os, config: &BTreeMap<String, murdock_core::config::Keys>) -> Keyboard {
    let mut wrong = Vec::new();
    let mut set: BTreeMap<&str, Vec<(usize, String)>> = BTreeMap::new();
    for (name, keys) in config {
        let Some(known) = SHORTCUTS.iter().find(|s| s.name == *name) else {
            wrong.push(format!("{name}: nothing is called that"));
            continue;
        };
        if FIXED.contains(&known.name) {
            wrong.push(format!("{name}: this key cannot be changed"));
            continue;
        }
        let mut good = Vec::new();
        for (place, key) in keys.all().iter().enumerate() {
            match written(key, os) {
                Ok(key) if known.name == "back" && types(&key, os) => wrong.push(format!(
                    "{name}: {} types in a field, and what this closes has fields",
                    pretty_for(&key, os)
                )),
                Ok(key) => good.push((place, key)),
                Err(why) => wrong.push(format!("{name}: {why}")),
            }
        }
        // One that cannot be read leaves the act the keys it had.
        if !good.is_empty() || keys.all().is_empty() {
            set.insert(known.name, good);
        }
    }
    let claimed: Vec<String> = set.values().flatten().map(|(_, key)| key.clone()).collect();
    let bound: Vec<Bound> = SHORTCUTS
        .iter()
        .map(|s| {
            let keys = match set.remove(s.name) {
                Some(keys) => keys,
                None => {
                    let own = s.keys.on(os).iter().map(|k| k.to_string()).enumerate();
                    own.filter(|(_, k)| FIXED.contains(&s.name) || !claimed.contains(k)).collect()
                }
            };
            let (places, keys) = keys.into_iter().unzip();
            Bound {
                name: s.name,
                keys,
                places,
                also: Vec::new(),
                what: s.what,
                group: s.group,
                context: s.context,
            }
        })
        .collect();
    wrong.extend(clashes(&bound).into_iter().map(|(key, one, other)| {
        format!("{} is both {one} and {other}, and only one of them hears it", pretty_for(&key, os))
    }));
    Keyboard { bound, wrong }
}

#[cfg(test)]
pub fn resolve(config: &BTreeMap<String, murdock_core::config::Keys>) -> Vec<Bound> {
    read(Os::current(), config).bound
}

/// Two acts that hear one key at the same time, neither of them nearer.
fn clashes(bound: &[Bound]) -> Vec<(String, &'static str, &'static str)> {
    let mut found = Vec::new();
    for (ix, one) in bound.iter().enumerate() {
        for other in &bound[ix + 1..] {
            let (a, b) = (one.context, other.context);
            if nearness(a) != nearness(b) || APART.contains(&(a, b)) || APART.contains(&(b, a)) {
                continue;
            }
            let shared = one.all().filter(|k| other.all().any(|o| o == *k));
            found.extend(shared.map(|key| (key.clone(), one.name, other.name)));
        }
    }
    found
}

/// Apple moves a ⌘ shortcut whose sign a keyboard types only with Option, or a digit only with Shift: ⌘[ is ⌘Ö
/// on a German one. `moved` says where to. The key as it is written goes on working too.
pub fn on_this_board(bound: &mut [Bound], moved: impl Fn(char) -> Option<char>) {
    let taken: Vec<String> = bound.iter().flat_map(|b| b.keys.clone()).collect();
    for b in bound.iter_mut() {
        for (ix, key) in b.keys.iter_mut().enumerate() {
            let (mods, base) = parts(key);
            let mut signs = base.chars();
            let (Some(sign), None) = (signs.next(), signs.next()) else { continue };
            if !mods.split('-').any(|m| m == "cmd") || !(sign.is_ascii_digit() || "[]".contains(sign)) {
                continue;
            }
            let Some(to) = moved(sign).map(|to| format!("{mods}-{to}")).filter(|to| !taken.contains(to))
            else {
                continue;
            };
            b.also.push((ix, std::mem::replace(key, to)));
        }
    }
}

pub fn bindings(bound: &[Bound]) -> Vec<KeyBinding> {
    let mut nearest_last: Vec<&Bound> = bound.iter().filter(|b| !FIXED.contains(&b.name)).collect();
    nearest_last.sort_by_key(|b| nearness(b.context));
    let mut out = Vec::new();
    for b in nearest_last {
        for (ix, key) in b.keys.iter().enumerate() {
            let context = match b.context {
                APP | None if types(key, Os::current()) => KEYS,
                CLOSE if types(key, Os::current()) => CLOSE_TYPED,
                context => context,
            };
            let ix = b.places[ix];
            out.extend(binding(b.name, ix, key, context));
            if OVER_FIELDS.contains(&b.name) && context == APP {
                out.extend(binding(b.name, ix, key, Some("Input")));
            }
        }
        // Each stands for the one shown in its place.
        out.extend(b.also.iter().filter_map(|(ix, key)| binding(b.name, b.places[*ix], key, b.context)));
    }
    out
}

/// Whether an act may stand in a Mac's menu bar. The bar takes the first key of an act also from a field, so one
/// that types would never be written again.
pub fn in_menu_bar(bound: &[Bound], name: &str) -> bool {
    bound.iter().any(|b| b.name == name && !b.keys.iter().any(|k| types(k, Os::Mac)))
}

pub fn host_os() -> gpui::OperatingSystem {
    if cfg!(target_os = "macos") {
        gpui::OperatingSystem::Mac
    } else if cfg!(target_os = "windows") {
        gpui::OperatingSystem::Windows
    } else {
        gpui::OperatingSystem::Linux
    }
}

/// `nth`: which of the act's keys it is.
fn binding(name: &str, nth: usize, key: &str, context: Option<&str>) -> Option<KeyBinding> {
    // gpui wants a binding's keystrokes for the life of the process. Bindings are made once,
    // at start, from a handful of short config strings, so keeping them is the whole cost.
    let key: &'static str = Box::leak(key.to_owned().into_boxed_str());
    Some(match name {
        "down" => KeyBinding::new(key, Walk(Step::Next), context),
        "up" => KeyBinding::new(key, Walk(Step::Back), context),
        "first" => KeyBinding::new(key, Walk(Step::First), context),
        "last" => KeyBinding::new(key, Walk(Step::Last), context),
        "page-down" => KeyBinding::new(key, Walk(Step::PageDown), context),
        "page-up" => KeyBinding::new(key, Walk(Step::PageUp), context),
        "read-on" => KeyBinding::new(key, Walk(Step::PageDown), context),
        "read-back" => KeyBinding::new(key, Walk(Step::PageUp), context),
        "open" => KeyBinding::new(key, Open, context),
        "back" => KeyBinding::new(key, Back, context),
        "fold-folder" => KeyBinding::new(key, FoldFolder, context),
        "open-folder" => KeyBinding::new(key, OpenFolder, context),
        "refresh" => KeyBinding::new(key, Refresh, context),
        "open-link" => KeyBinding::new(key, OpenLink, context),
        "palette" => KeyBinding::new(key, OpenPalette, context),
        "search-files" => KeyBinding::new(key, SearchFiles, context),
        "reopen-tab" => KeyBinding::new(key, ReopenTab, context),
        "keys" => KeyBinding::new(key, ShowKeys, context),
        "go-back" => KeyBinding::new(key, GoBack, context),
        "go-forward" => KeyBinding::new(key, GoForward, context),
        "select-all" => KeyBinding::new(key, crate::SelectAll, context),
        "next-file" => KeyBinding::new(key, NextFile, context),
        "prev-file" => KeyBinding::new(key, PrevFile, context),
        "next-hunk" => KeyBinding::new(key, NextHunk, context),
        "prev-hunk" => KeyBinding::new(key, PrevHunk, context),
        "next-thread" => KeyBinding::new(key, NextThread, context),
        "prev-thread" => KeyBinding::new(key, PrevThread, context),
        "stack-help" => KeyBinding::new(key, crate::StackHelp, context),
        "next-line" => KeyBinding::new(key, WalkLine { on: true, picks: false }, context),
        "prev-line" => KeyBinding::new(key, WalkLine { on: false, picks: false }, context),
        "pick-down" => KeyBinding::new(key, WalkLine { on: true, picks: true }, context),
        "pick-up" => KeyBinding::new(key, WalkLine { on: false, picks: true }, context),
        "comment" => KeyBinding::new(key, CommentHere, context),
        "focus-pane" => KeyBinding::new(key, FocusPane, context),
        "focus-tabs" => KeyBinding::new(key, FocusTabs, context),
        "strike" => KeyBinding::new(key, Strike, context),
        "undo-strike" => KeyBinding::new(key, StrikeUndo, context),
        "redo-strike" => KeyBinding::new(key, StrikeRedo, context),
        "expand-below" => KeyBinding::new(key, ExpandBelow, context),
        "expand-above" => KeyBinding::new(key, ExpandAbove, context),
        "expand-file" => KeyBinding::new(key, ExpandFile, context),
        "file-menu" => KeyBinding::new(key, FileMenu, context),
        "next-tab" => KeyBinding::new(key, NextTab, context),
        "prev-tab" => KeyBinding::new(key, PrevTab, context),
        "close-tab" => KeyBinding::new(key, CloseWindow, context),
        TABS if nth == 0 => KeyBinding::new(key, crate::GoTab::List, context),
        TABS if nth == LAST_TAB => KeyBinding::new(key, crate::GoTab::Last, context),
        TABS => KeyBinding::new(key, crate::GoTab::Tab(nth - 1), context),
        "settings" => KeyBinding::new(key, crate::OpenSettings, context),
        "quit" => KeyBinding::new(key, crate::Quit, context),
        "hide" => KeyBinding::new(key, crate::Hide, context),
        "hide-others" => KeyBinding::new(key, crate::HideOthers, context),
        "minimize" => KeyBinding::new(key, crate::Minimize, context),
        "window-full-screen" => KeyBinding::new(key, crate::WindowFullScreen, context),
        "copy" => KeyBinding::new(key, Copy, context),
        "find" => KeyBinding::new(key, FindOpen, context),
        "search" => KeyBinding::new(key, crate::SearchOpen, context),
        "find-next" => KeyBinding::new(key, FindNext, context),
        "find-prev" => KeyBinding::new(key, FindPrev, context),
        "find-case" => KeyBinding::new(key, crate::FindCase, context),
        "find-word" => KeyBinding::new(key, crate::FindWord, context),
        "find-regex" => KeyBinding::new(key, crate::FindRegex, context),
        "look" => KeyBinding::new(key, Look, context),
        "repository-before" => KeyBinding::new(key, RepoBefore, context),
        "repository-after" => KeyBinding::new(key, RepoAfter, context),
        "play-pause" => KeyBinding::new(key, PlayPause, context),
        "artifacts" => KeyBinding::new(key, ToggleArtifacts, context),
        "zoom-in" => KeyBinding::new(key, ZoomIn, context),
        "zoom-out" => KeyBinding::new(key, ZoomOut, context),
        "zoom-fit" => KeyBinding::new(key, ZoomFit, context),
        "seek-back" => KeyBinding::new(key, SeekBack, context),
        "seek-forward" => KeyBinding::new(key, SeekForward, context),
        "to-start" => KeyBinding::new(key, ToStart, context),
        "speed" => KeyBinding::new(key, CycleSpeed, context),
        "full-screen" => KeyBinding::new(key, FullScreen, context),
        "copy-frame" => KeyBinding::new(key, CopyFrame, context),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{KeyBindingContextPredicate, KeyContext};
    use murdock_core::config::Keys;

    fn keys_of<'a>(bound: &'a [Bound], name: &str) -> Vec<&'a str> {
        bound.iter().find(|b| b.name == name).map(|b| b.keys.iter().map(String::as_str).collect()).unwrap()
    }

    #[test]
    fn a_rebound_key_is_taken_from_whatever_had_it() {
        let mut cfg = BTreeMap::new();
        cfg.insert("next-file".into(), Keys::One("j".into()));
        cfg.insert("prev-file".into(), Keys::One("k".into()));
        let bound = resolve(&cfg);
        assert_eq!(keys_of(&bound, "next-file"), ["j"]);
        assert_eq!(keys_of(&bound, "down"), ["down"]);
        assert_eq!(keys_of(&bound, "up"), ["up"]);
        assert_eq!(keys_of(&bound, "next-hunk"), ["n"], "what nobody claimed is untouched");
    }

    #[test]
    fn closing_has_one_action_whichever_cmd_w_binding_answers() {
        let mut found = 0;
        for b in resolve(&BTreeMap::new()) {
            for key in b.keys.iter().filter(|k| *k == "cmd-w" || *k == "ctrl-w") {
                found += 1;
                let k = binding(b.name, 0, key, b.context).unwrap();
                assert_eq!(
                    k.action().name(),
                    "murdock::CloseWindow",
                    "{} is bound to another action",
                    b.name
                );
            }
        }
        assert!(found > 0, "the editor's close-tab binds ⌘W");
    }

    #[test]
    fn a_letter_fires_only_where_letters_are_legal_and_a_modified_key_fires_anywhere() {
        let p = |s: Option<&str>| KeyBindingContextPredicate::parse(s.unwrap()).unwrap();
        let root = |letters: bool| {
            let mut c = KeyContext::new_with_defaults(host_os());
            c.add("Murdock");
            if letters {
                c.set("mode", "keys");
            }
            c
        };
        let reading = [root(true)];
        assert!(p(KEYS).depth_of(&reading).is_some());
        assert!(p(APP).depth_of(&reading).is_some());
        let typing = [root(false), KeyContext::parse("Field").unwrap(), KeyContext::parse("Input").unwrap()];
        assert!(p(KEYS).depth_of(&typing).is_none(), "`e` types, it does not expand a hunk");
        assert!(p(APP).depth_of(&typing).is_some());
        let settings = [root(false)];
        assert!(p(KEYS).depth_of(&settings).is_none());
        let mut with_ide = root(true);
        with_ide.add("ide");
        assert!(p(IDE).depth_of(&[with_ide]).is_some());
        assert!(p(IDE).depth_of(&reading).is_none(), "no editor has been clicked into");
    }

    #[test]
    fn on_a_recording_the_arrows_and_space_are_the_players() {
        use gpui::Action as _;
        let keymap = gpui::Keymap::new(bindings(&resolve(&BTreeMap::new())));
        let mut root = KeyContext::new_with_defaults(host_os());
        root.add("Murdock");
        root.set("mode", "keys");
        let first = |key: &str, stack: &[KeyContext]| {
            let (found, _) =
                keymap.bindings_for_input(&[gpui::Keystroke::parse_with_os(key, host_os()).unwrap()], stack);
            found.first().map(|b| b.action().name())
        };
        assert_eq!(first("left", std::slice::from_ref(&root)), Some(FoldFolder.name()));
        let mut player = root.clone();
        player.add("player");
        assert_eq!(first("left", std::slice::from_ref(&player)), Some(SeekBack.name()));
        assert_eq!(first("right", std::slice::from_ref(&player)), Some(SeekForward.name()));
        assert_eq!(first("space", std::slice::from_ref(&player)), Some(PlayPause.name()));
        assert_eq!(first("home", std::slice::from_ref(&player)), Some(ToStart.name()));
        assert_eq!(first("home", std::slice::from_ref(&root)), Some(Walk(Step::First).name()));
        assert_eq!(first("space", std::slice::from_ref(&root)), None);
        let mut list = root.clone();
        list.add("list");
        assert_eq!(first("space", std::slice::from_ref(&list)), Some(Look.name()));
        let mut text = root.clone();
        text.add("text");
        assert_eq!(first("space", std::slice::from_ref(&text)), Some(Walk(Step::PageDown).name()));
        text.add("player");
        assert_eq!(
            first("space", std::slice::from_ref(&text)),
            Some(PlayPause.name()),
            "it is pressed on the page"
        );
        let mut waits = root.clone();
        ["text", "artifacts", "film"].into_iter().for_each(|c| waits.add(c));
        assert_eq!(first("space", std::slice::from_ref(&waits)), Some(PlayPause.name()), "it is shown large");
        assert_eq!(first("home", std::slice::from_ref(&waits)), Some(Walk(Step::First).name()));
        let mut beside = root.clone();
        beside.add("artifacts");
        assert_eq!(first("right", std::slice::from_ref(&beside)), Some(SeekForward.name()));
        assert_eq!(first("space", std::slice::from_ref(&beside)), None, "no recording has the keys");
        let mut code = root.clone();
        code.add("code");
        let line = WalkLine { on: true, picks: false }.name();
        assert_eq!(first("down", std::slice::from_ref(&code)), Some(line), "a line of the code");
        assert_eq!(first("j", std::slice::from_ref(&code)), Some(Walk(Step::Next).name()), "a few lines");
        assert_eq!(first("down", std::slice::from_ref(&root)), Some(Walk(Step::Next).name()));
        assert_eq!(first("left", std::slice::from_ref(&list)), Some(RepoBefore.name()));
        assert_eq!(first("right", std::slice::from_ref(&list)), Some(RepoAfter.name()));
    }

    #[test]
    fn every_shortcut_fires_somewhere_and_no_typeable_one_fires_into_a_field() {
        let stack = |mode: bool, ide: bool, field: bool, player: bool| {
            let mut root = KeyContext::new_with_defaults(host_os());
            root.add("Murdock");
            if mode {
                root.set("mode", "keys");
            }
            if ide {
                root.add("ide");
            }
            if player {
                root.add("player");
            }
            let mut out = vec![root];
            if field {
                out.extend([KeyContext::parse("Field").unwrap(), KeyContext::parse("Input").unwrap()]);
            }
            out
        };
        let reading = stack(true, false, false, false);
        let in_editor = stack(true, true, false, false);
        let typing = stack(false, false, true, false);
        let modal = stack(false, false, false, false);
        let watching = stack(true, false, false, true);
        let mut looking = reading.clone();
        looking[0].add("zooms");
        let mut at_home = reading.clone();
        at_home[0].add("list");
        let mut text = reading.clone();
        text[0].add("text");
        let mut code = reading.clone();
        code[0].add("code");
        let fires = |c: Option<&'static str>, at: &[KeyContext]| match c {
            Some(c) => KeyBindingContextPredicate::parse(c).unwrap().depth_of(at).is_some(),
            None => true,
        };
        let typeable = |key: &str| {
            let first = key.split_whitespace().next().unwrap_or(key);
            let m = gpui::Keystroke::parse_with_os(first, host_os()).unwrap().modifiers;
            first != "escape" && !(m.control || m.alt || m.platform || m.function)
        };

        for b in resolve(&BTreeMap::new()) {
            assert!(
                b.context.is_none()
                    || [APP, KEYS, ROWS, SEARCH, LIST, TEXT, CODE, IDE, DEMO, PLAY, STEPS, CLOSE]
                        .contains(&b.context),
                "{}: a context of its own, so nothing here knows where it fires",
                b.name
            );
            for key in &b.keys {
                assert!(
                    !(typeable(key) && fires(b.context, &typing)),
                    "{} fires on `{key}` while a field holds the keyboard",
                    b.name
                );
            }
            let anywhere =
                [&reading, &in_editor, &typing, &modal, &watching, &looking, &at_home, &text, &code]
                    .iter()
                    .any(|at| fires(b.context, at));
            assert!(anywhere, "{} fires nowhere at all", b.name);
            if b.context == IDE {
                assert!(!fires(b.context, &reading), "{} needs an editor clicked into", b.name);
            }
            if [DEMO, PLAY, STEPS, CLOSE].contains(&b.context) {
                assert!(!fires(b.context, &reading), "{} needs something large on screen", b.name);
            }
        }
    }

    #[test]
    fn the_mode_the_window_publishes_is_the_mode_the_letters_ask_for() {
        let mut root = KeyContext::new_with_defaults(host_os());
        root.add("Murdock");
        root.set(MODE.0, MODE.1);
        let p = KeyBindingContextPredicate::parse(KEYS.unwrap()).unwrap();
        assert!(p.depth_of(&[root]).is_some(), "the window publishes a mode nothing is bound to");
    }

    #[test]
    fn the_find_keys_answer_from_inside_the_query_field() {
        let mut root = KeyContext::new_with_defaults(host_os());
        root.add("Murdock");
        let typing = [root, KeyContext::parse("Field").unwrap(), KeyContext::parse("Input").unwrap()];
        for name in ["find", "find-next", "find-prev", "find-case", "find-word", "find-regex"] {
            let s = SHORTCUTS.iter().find(|s| s.name == name).expect(name);
            let p = KeyBindingContextPredicate::parse(s.context.unwrap()).unwrap();
            assert!(p.depth_of(&typing).is_some(), "{name} is dead in the field it is for");
        }
    }

    #[test]
    fn shortcuts_read_as_keys_a_mac_user_recognises() {
        let mac = |k| pretty_for(k, Os::Mac);
        assert_eq!(mac("cmd-r"), "⌘R");
        assert_eq!(mac("shift-e"), "⇧E");
        assert_eq!(mac("j"), "j", "a bare letter is the key you press, not a capital");
        assert_eq!(mac("ctrl-shift-tab"), "⌃⇧⇥");
        assert_eq!(mac("shift-cmd-g"), "⇧⌘G");
        assert_eq!(mac("cmd-shift-g"), "⇧⌘G", "in Apple's order whatever order it was written in");
        assert_eq!(mac("secondary-enter"), "⌘↵");
        assert_eq!(mac("]"), "]");
        assert_eq!(mac("escape"), "Esc");
    }

    #[test]
    fn shortcuts_read_as_a_linux_keyboard_prints_them() {
        let linux = |k| pretty_for(k, Os::Other);
        assert_eq!(linux("ctrl-r"), "Ctrl+R");
        assert_eq!(linux("ctrl-shift-g"), "Ctrl+Shift+G");
        assert_eq!(linux("secondary-enter"), "Ctrl+Enter");
        assert_eq!(linux("cmd-["), "Super+[");
        assert_eq!(linux("alt-left"), "Alt+←");
        assert_eq!(linux("cmd--"), "Super+-");
        assert_eq!(linux("j"), "j");
        assert_eq!(linux("press it again"), "press it again", "prose passes through");
    }

    #[test]
    fn no_shortcut_is_drawn_with_a_glyph_that_has_an_emoji_form() {
        const EMOJI: &[char] = &['↩', '↪', '↔', '↕', '⏏', '▶', '◀', '⏩', '⏪', '⌨', '⏎'];
        for b in resolve(&BTreeMap::new()) {
            for os in [Os::Mac, Os::Other] {
                for k in &b.keys {
                    let p = pretty_for(k, os);
                    assert!(!p.chars().any(|c| EMOJI.contains(&c) || c == '\u{fe0f}'), "{k} → {p}");
                }
            }
        }
    }
}
