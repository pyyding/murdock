//! A program of somebody else's that the app works with, for a person who never heard of it: what it is, why
//! it is wanted here, and a link to its home. Every pane that names one draws it with `line`.

use gpui::{Div, SharedString, div, prelude::*};

use super::widgets::titled;
use crate::theme::Theme;
use crate::ui::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Package {
    /// As this system calls it.
    pub(crate) name: &'static str,
    pub(crate) what: &'static str,
    pub(crate) why: &'static str,
    /// Its own site or repository.
    pub(crate) home: &'static str,
}

impl Package {
    pub(crate) fn about(&self) -> String {
        format!("{} {}", self.what, self.why)
    }

    /// Where the link goes, short enough for a button.
    fn site(&self) -> &'static str {
        let address = self.home.trim_start_matches("https://");
        address.split_once('/').map_or(address, |(site, _)| site)
    }

    /// Its name and words with the link beside them, to stand in a row.
    pub(super) fn line(&self, t: &Theme) -> Div {
        let url = self.home;
        let link = button(SharedString::from(format!("{} {url}", self.name)), self.site())
            .small()
            .tone(Tone::Accent)
            .tooltip(url)
            .on_click(move |_, _, cx| cx.open_url(url));
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_3()
            .child(titled(t, self.name, self.about()))
            .child(link)
    }

    #[cfg(test)]
    pub(crate) fn assert_whole(&self) {
        assert!(self.what.ends_with('.') && self.why.ends_with('.'), "{self:?}");
        assert!(self.home.starts_with("https://") && self.site().contains('.'), "{self:?}");
    }
}

#[cfg(test)]
mod tests {
    use crate::settings::t3;

    #[test]
    fn every_program_a_pane_names_says_what_it_is_why_and_where_it_lives() {
        t3::T3_CODE.assert_whole();
        assert_eq!(t3::T3_CODE.site(), "t3.codes");
    }
}
