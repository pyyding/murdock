//! GPUI rasterises an SVG and paints it as a single-colour mask, so whatever colour the file
//! names is discarded and `text_color` is what shows: an icon inherits the colour of whatever
//! draws it.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, Result, SharedString, Svg, prelude::*, px, svg};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "assets"]
#[include = "icons/*.svg"]
#[include = "appicon/*.png"]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Self::get(path).map(|f| f.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter().filter(|p| p.starts_with(path)).map(SharedString::from).collect())
    }
}

pub const SIZE: f32 = 14.;

pub const SIZE_SM: f32 = 12.;

/// Each icon with its file in `assets/icons`.
macro_rules! icons {
    ($($(#[$says:meta])* $name:ident => $file:literal,)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Icon {
            $($(#[$says])* $name,)+
        }

        #[cfg(test)]
        const ALL: &[Icon] = &[$(Icon::$name),+];

        impl Icon {
            fn file(self) -> &'static str {
                match self {
                    $(Icon::$name => concat!("icons/", $file, ".svg"),)+
                }
            }
        }
    };
}

icons! {
    Close => "x",
    T3 => "t3",
    Folded => "caret-right",
    Unfolded => "caret-down",
    Refresh => "refresh-cw",
    Restart => "rotate-ccw",
    Stacks => "layers",
    MoreAbove => "chevron-up",
    MoreBelow => "chevron-down",
    WholeFile => "unfold-vertical",
    Plus => "plus",
    Branch => "git-branch",
    Tag => "tag",
    PrLocal => "git-pull-request-create",
    PrDraft => "git-pull-request-draft",
    PrOpen => "git-pull-request",
    PrApproved => "circle-check",
    PrMerged => "git-merge",
    PrDeclined => "git-pull-request-closed",
    Unpushed => "arrow-up-from-line",
    Conflict => "triangle-alert",
    RemoteChanged => "cloud-alert",
    Diverged => "git-fork",
    ReviewRequested => "eye",
    Passed => "circle-check",
    Failed => "circle-x",
    Running => "circle-dashed",
    Stopped => "circle-slash",
    Unknown => "circle-question-mark",
    Push => "arrow-up-from-line",
    Pull => "arrow-down-to-line",
    Merge => "git-merge",
    Comment => "message-square",
    Switch => "chevrons-up-down",
    Settings => "settings",
    Back => "arrow-left",
    Expand => "maximize-2",
    Shrink => "minimize-2",
    Check => "check",
    Info => "info",
    Search => "search",
    More => "ellipsis-vertical",
    Laptop => "laptop",
    Copy => "copy",
    Mention => "at-sign",
    History => "history",
    Picture => "image",
    Code => "code",
    External => "external-link",
    Web => "globe",
    Edit => "square-pen",
    Folder => "folder-open",
    Terminal => "terminal",
    // Products Murdock works with, by their own mark: `brand` picks one by the id the config names it
    // with. Where each is from and its licence is in scripts/licences.py.
    BrandGitHub => "brand-github",
    BrandBitbucket => "brand-bitbucket",
    BrandGitLab => "brand-gitlab",
    BrandJira => "brand-jira",
    BrandZed => "brand-zedindustries",
    BrandIntelliJ => "brand-intellijidea",
    BrandWebStorm => "brand-webstorm",
    BrandCursor => "brand-cursor",
    BrandVsCode => "brand-vscode",

    Delete => "trash",
    Play => "play",
    Pause => "pause",
    ToStart => "skip-back",
    Enter => "corner-down-left",
    Backspace => "delete",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    /// In a badge a few pixels wide, drawn bolder than the others.
    Tick => "tick",
    Bang => "bang",
}

impl Icon {
    pub fn brand(id: &str) -> Option<Self> {
        Some(match id.to_ascii_lowercase().as_str() {
            "github" => Icon::BrandGitHub,
            "bitbucket" => Icon::BrandBitbucket,
            "gitlab" => Icon::BrandGitLab,
            "jira" => Icon::BrandJira,
            "zed" => Icon::BrandZed,
            "intellij" => Icon::BrandIntelliJ,
            "webstorm" => Icon::BrandWebStorm,
            "cursor" => Icon::BrandCursor,
            "vscode" => Icon::BrandVsCode,
            "t3" => Icon::T3,
            _ => return None,
        })
    }

    pub fn brand_color(self) -> Option<&'static str> {
        Some(match self {
            Icon::BrandBitbucket => "icons/brand-bitbucket-color.svg",
            Icon::BrandGitLab => "icons/brand-gitlab-color.svg",
            Icon::BrandJira => "icons/brand-jira-color.svg",
            Icon::BrandZed => "icons/brand-zedindustries-color.svg",
            Icon::BrandVsCode => "icons/brand-vscode.svg",
            _ => return None,
        })
    }

    pub fn fold(collapsed: bool) -> Self {
        if collapsed { Icon::Folded } else { Icon::Unfolded }
    }
}

pub fn brand_mark(i: Icon, color: Hsla) -> gpui::AnyElement {
    match i.brand_color() {
        Some(f) => gpui::img(f).size(px(SIZE)).flex_none().into_any_element(),
        None => draw(i, color).into_any_element(),
    }
}

pub fn draw(i: Icon, color: Hsla) -> Svg {
    svg().path(i.file()).size(px(SIZE)).flex_none().text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paints(g: &usvg::Group) -> bool {
        g.children().iter().any(|n| match n {
            usvg::Node::Path(p) => p.fill().is_some() || p.stroke().is_some(),
            usvg::Node::Group(inner) => paints(inner),
            _ => false,
        })
    }

    #[test]
    fn every_icon_has_a_file() {
        for &i in ALL {
            assert!(Assets::get(i.file()).is_some(), "{i:?} has no file at {}", i.file());
        }
    }

    #[test]
    fn every_icon_paints_something() {
        for &i in ALL {
            let f = Assets::get(i.file()).expect("vendored");
            let tree = usvg::Tree::from_data(&f.data, &usvg::Options::default())
                .unwrap_or_else(|e| panic!("{i:?} is not readable as SVG: {e}"));
            assert!(paints(tree.root()), "{i:?} parses but paints nothing");
        }
    }

    #[test]
    fn every_colour_mark_has_a_file() {
        for &i in ALL {
            if let Some(f) = i.brand_color() {
                let data = Assets::get(f).unwrap_or_else(|| panic!("{i:?} has no colour file at {f}"));
                usvg::Tree::from_data(&data.data, &usvg::Options::default())
                    .unwrap_or_else(|e| panic!("{f} is not readable as SVG: {e}"));
            }
        }
    }

    #[test]
    fn fold_picks_by_state() {
        assert_eq!(Icon::fold(true), Icon::Folded);
        assert_eq!(Icon::fold(false), Icon::Unfolded);
    }
}
