use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

macro_rules! roles {
    ($m:ident) => {
        $m!(
            [
                background,
                surface,
                elevated,
                editor,
                tab_bar,
                tab_active,
                border,
                border_variant,
                border_focused,
                text,
                text_muted,
                text_placeholder,
                text_accent,
                text_disabled,
                text_on_accent,
                element_hover,
                ghost_hover,
                ghost_selected,
                accent,
                selection,
                purple,
                created,
                deleted,
                error,
                warning,
                success,
                info,
                hint,
                error_bg,
                warning_bg,
                success_bg,
                info_bg,
                hint_bg,
                diff_added_bg,
                diff_removed_bg,
                diff_added_word,
                diff_removed_word,
                struck,
                line_number,
                find_match,
                find_current
            ],
            [
                keyword,
                type_,
                function,
                property,
                string,
                number,
                constant,
                comment,
                variable,
                operator,
                punctuation,
                tag,
                attribute
            ]
        )
    };
}

pub(crate) mod contrast;
#[cfg(test)]
mod floor;
pub mod list_pane;
mod motion;
pub(crate) mod user;

use gpui::{Hsla, Window, WindowAppearance};

use crate::highlight::Token;

pub const FONT_UI: f32 = 13.;
pub const FONT_SM: f32 = 12.;
pub const FONT_XS: f32 = 11.;
pub const FONT_LG: f32 = 15.;
pub const FONT_LIST: f32 = 14.;
pub const FONT_MONO: f32 = 12.;
pub fn mono() -> &'static str {
    static FACE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FACE.get_or_init(|| {
        if cfg!(target_os = "macos") {
            return "Menlo".into();
        }
        std::process::Command::new("fc-match")
            .args(["-f", "%{family[0]}", "monospace"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| "DejaVu Sans Mono".into())
    })
}
/// GPUI resolves this to the platform's own UI font — San Francisco on macOS — so the app
/// reads as native everywhere without naming a family per platform.
pub const SANS: &str = ".SystemUIFont";

/// The app's text in `family`, with the figures it sets every number in: each as wide as the next,
/// so a column of numbers lines up. The window's root draws with this and whatever measures text
/// before it is drawn measures with it, so a measured width is the drawn one.
pub fn font(family: &'static str) -> gpui::Font {
    gpui::Font {
        features: gpui::FontFeatures::new([(gpui::FontFeatureTag::expect_valid(*b"tnum"), 1)]),
        ..gpui::font(family)
    }
}

pub const FONT_PROSE: f32 = 15.;
/// How high a line of it stands.
pub const PROSE_LINE: f32 = FONT_PROSE * 1.65;
pub const DESCRIPTION_LINE: f32 = 24.;
pub const FONT_STEP: f32 = 20.;
pub const FONT_PAGE: f32 = 22.;

pub const ROW_H: f32 = 24.;
pub const DIFF_ROW_H: f32 = 20.;
pub const BRANCH_ROW_H: f32 = 38.;
pub const TAB_H: f32 = 30.;

/// The window's top strip, down to the page under it.
pub const STRIP_H: f32 = 36.;
/// The most that anything in it is high, so each has the same space over and under it.
pub const STRIP_ITEM_H: f32 = 24.;
pub const TRAFFIC_LEFT: f32 = 13.;
const TRAFFIC_DOT: f32 = 14.;
const TRAFFIC_PITCH: f32 = 20.;
const TRAFFIC_CLEARANCE: f32 = 22.;
pub const TRAFFIC_W: f32 = 2. * TRAFFIC_PITCH + TRAFFIC_DOT + TRAFFIC_CLEARANCE;

// recursion: a code theme is `derive`d with none of its own (`user::build`, and every static
// here has none), so a theme is two levels; deep test: a_code_theme_has_none_of_its_own
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub background: Hsla,
    pub surface: Hsla,
    pub elevated: Hsla,
    pub editor: Hsla,
    pub tab_bar: Hsla,
    pub tab_active: Hsla,

    pub border: Hsla,
    pub border_variant: Hsla,
    pub border_focused: Hsla,

    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_placeholder: Hsla,
    pub text_accent: Hsla,
    pub text_disabled: Hsla,
    pub text_on_accent: Hsla,

    pub element_hover: Hsla,
    pub ghost_hover: Hsla,
    pub ghost_selected: Hsla,

    pub accent: Hsla,
    pub selection: Hsla,
    pub purple: Hsla,

    pub created: Hsla,
    pub deleted: Hsla,
    pub error: Hsla,
    pub warning: Hsla,
    pub success: Hsla,
    pub info: Hsla,
    pub hint: Hsla,
    pub error_bg: Hsla,
    pub warning_bg: Hsla,
    pub success_bg: Hsla,
    pub info_bg: Hsla,
    pub hint_bg: Hsla,

    pub diff_added_bg: Hsla,
    pub diff_removed_bg: Hsla,
    pub diff_added_word: Hsla,
    pub diff_removed_word: Hsla,
    pub struck: Hsla,
    pub line_number: Hsla,

    pub find_match: Hsla,
    pub find_current: Hsla,

    pub syntax: Syntax,

    pub code: Option<&'static Theme>,
}

#[derive(Debug, Clone, Copy)]
pub struct Syntax {
    pub keyword: Hsla,
    pub type_: Hsla,
    pub function: Hsla,
    pub property: Hsla,
    pub string: Hsla,
    pub number: Hsla,
    pub constant: Hsla,
    pub comment: Hsla,
    pub variable: Hsla,
    pub operator: Hsla,
    pub punctuation: Hsla,
    pub tag: Hsla,
    pub attribute: Hsla,
}

impl Syntax {
    pub fn of(&self, token: Token) -> Hsla {
        match token {
            Token::Keyword => self.keyword,
            Token::Type => self.type_,
            Token::Function => self.function,
            Token::Property => self.property,
            Token::String => self.string,
            Token::Number => self.number,
            Token::Constant => self.constant,
            Token::Comment => self.comment,
            Token::Variable => self.variable,
            Token::Operator => self.operator,
            Token::Punctuation => self.punctuation,
            Token::Tag => self.tag,
            Token::Attribute => self.attribute,
        }
    }
}

impl Theme {
    pub fn code(&self) -> &Theme {
        self.code.unwrap_or(self)
    }

    /// What a box round code is filled with: the ink, thin, so that it stands as far from the page's own ground as
    /// from a sheet on it. `element_hover` is a colour picked for one of them, and can be the other's.
    pub fn code_ground(&self) -> Hsla {
        self.text.opacity(0.07)
    }

    pub fn search_lit(&self) -> Hsla {
        self.accent.opacity(0.18)
    }

    pub fn skeleton(&self) -> Hsla {
        self.text.opacity(0.06)
    }

    /// What fills a button that is switched off, where it is filled while it is on: never the colour that calls.
    pub fn off_fill(&self) -> Hsla {
        self.text.opacity(0.14)
    }
}

pub struct Named {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub dark: bool,
    pub palette: &'static Theme,
    pub motion_ms: u32,
    pub file: Option<&'static str>,
}

macro_rules! built_in {
    ($($id:literal),* $(,)?) => {
        [$(($id, include_str!(concat!("../themes/", $id, ".json")))),*]
    };
}

/// Each is written as a person's own theme is, and says every colour itself. The first is the default.
const BUILT_IN: [(&str, &str); 10] = built_in![
    "paper",
    "folio",
    "iris",
    "overcast",
    "guava",
    "github-dark",
    "reactor",
    "chamois",
    "pitch",
    "abyss",
];

pub static THEMES: LazyLock<Vec<Named>> = LazyLock::new(|| {
    let read = |(id, json)| user::built_in(id, json).unwrap_or_else(|e| panic!("themes/{id}.json: {e:#}"));
    BUILT_IN.into_iter().map(read).collect()
});

/// The default, and what a light theme file leaves unsaid.
pub static PAPER: LazyLock<&'static Theme> = LazyLock::new(|| known("paper").palette);
/// What a dark theme file leaves unsaid.
pub static GITHUB_DARK: LazyLock<&'static Theme> = LazyLock::new(|| known("github-dark").palette);

fn known(id: &str) -> &'static Named {
    THEMES.iter().find(|t| t.id == id).expect("a built-in theme")
}

/// The theme asked for: its id, and the theme where there is one by that id.
struct Pick {
    id: String,
    named: Option<&'static Named>,
}

static PICK: Mutex<Option<Pick>> = Mutex::new(None);
/// Whether the system asks for dark, as the window last heard.
static SYSTEM_DARK: AtomicBool = AtomicBool::new(false);

pub fn all() -> impl Iterator<Item = &'static Named> {
    THEMES.iter().chain(user::loaded())
}

fn find(id: &str) -> Option<&'static Named> {
    all().find(|t| t.id == id)
}

pub fn pick(id: &str) {
    let named = find(id);
    if named.is_none() {
        tracing::warn!(target: "murdock::ui", "no theme {id:?}: {} instead", stand_in(system_dark()).id);
    }
    *PICK.lock().unwrap() = Some(Pick { id: id.to_string(), named });
}

pub(crate) fn repick() {
    if let Some(pick) = PICK.lock().unwrap().as_mut() {
        pick.named = find(&pick.id);
    }
}

pub fn picked() -> &'static Named {
    picked_on(system_dark())
}

fn picked_on(dark: bool) -> &'static Named {
    match PICK.lock().unwrap().as_ref() {
        Some(pick) => pick.named.unwrap_or_else(|| stand_in(dark)),
        None => &THEMES[0],
    }
}

/// For a theme that is not there.
fn stand_in(dark: bool) -> &'static Named {
    known(if dark { "github-dark" } else { "paper" })
}

fn system_dark() -> bool {
    SYSTEM_DARK.load(Ordering::Relaxed)
}

fn picked_in(window: &Window) -> &'static Named {
    let dark = matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
    SYSTEM_DARK.store(dark, Ordering::Relaxed);
    picked()
}

/// Whether `window` is drawn in a dark theme.
pub fn dark(window: &Window) -> bool {
    picked_in(window).dark
}

impl Theme {
    pub fn of(window: &Window) -> &'static Theme {
        let named = picked_in(window);
        let (shown, moving) = motion::frame(named.palette, named.motion_ms);
        if moving {
            // Not `request_animation_frame`: that panics outside drawing, and a click asks here too.
            window.on_next_frame(|window, _| window.refresh());
        }
        shown
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Held by a test that picks a theme.
    pub(crate) static TURN: Mutex<()> = Mutex::new(());

    /// Nothing is left to what fills in a person's own file.
    #[test]
    fn a_built_in_theme_says_every_colour() {
        for (id, json) in BUILT_IN {
            let file: user::File = serde_json::from_str(json).unwrap();
            for colors in [Some(&file.colors), file.code.as_ref().map(|c| &c.colors)].into_iter().flatten() {
                let unsaid: Vec<String> = user::role_names()
                    .into_iter()
                    .filter(|r| !matches!(r.as_str(), "editor" | "accent") && !colors.contains_key(r))
                    .collect();
                assert!(unsaid.is_empty(), "{id}: {unsaid:?}");
            }
        }
    }

    #[test]
    fn a_theme_that_is_not_there_is_paper_or_github_dark_as_the_system_asks() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let on = || [false, true].map(|dark| picked_on(dark).id);
        pick("reactor");
        assert_eq!(on(), ["reactor"; 2]);
        pick("nonsense");
        assert_eq!(on(), ["paper", "github-dark"]);
        pick("paper");
        assert_eq!(on(), ["paper"; 2], "a dark system does not move a theme that is there");
        *PICK.lock().unwrap() = None;
        assert_eq!(on(), ["paper"; 2], "nor the default");
    }

    #[gpui::test]
    fn a_click_during_a_fade_may_ask_for_the_theme(cx: &mut gpui::TestAppContext) {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let cx = cx.add_empty_window();
        cx.update(|window, _| {
            pick("paper");
            Theme::of(window);
            pick("guava");
            let shown = Theme::of(window);
            assert!(!std::ptr::eq(shown, picked_in(window).palette), "no fade to ask in");
        });
        pick("paper");
    }
}
