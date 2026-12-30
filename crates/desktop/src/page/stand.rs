//! Where the parts of a pull request's page stand, by the window's width and the artifacts panel alone:
//! nothing it reads can move them.

use super::{PAD, PROSE_W, SIDE_GAP, SIDE_W};

/// The room from which the list stands right of the text, and the narrowest window with a panel in it.
pub const ROOMY: f32 = 2. * PAD + PROSE_W + SIDE_GAP + SIDE_W;

/// The least the page keeps of a window when the panel is open, and the air right of the panel.
const ROOM_MIN: f32 = 760.;
pub const PANEL_AIR: f32 = 8.;

pub const PANEL_MIN: f32 = 420.;

/// The panel is open by itself where a second text fits beside the page, its edges with it.
const OPEN_FROM: f32 = ROOMY + PANEL_AIR + PROSE_W + 2. * 20.;

/// Between the two halves the list stands in under the text, and the text that has room for them.
pub const HALVES_GAP: f32 = 40.;
const HALVES_FROM: f32 = 600.;

/// The ways at the right of a repository's page, between them and the text, and between their groups.
pub const WAYS_W: f32 = 264.;
pub const WAYS_ASIDE: f32 = 48.;
pub const WAYS_GAP: f32 = 24.;
/// The least the text keeps with the ways beside it. With less they go under it.
const TEXT_LEAST: f32 = 520.;

/// The line between the files and the page.
const SEAM: f32 = 1.;

/// The same for a repository's page, whose files stand left of it and take `files` of the window.
pub fn stand_by_files(window: f32, files: f32) -> Stand {
    let room = window - files - SEAM;
    let whole = room - 2. * PAD;
    let beside = whole >= TEXT_LEAST + WAYS_ASIDE + WAYS_W;
    let text = if beside { whole - WAYS_ASIDE - WAYS_W } else { whole };
    Stand { panel: None, room, text: text.clamp(0., PROSE_W), beside }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stand {
    /// How wide the panel is, where it is open.
    pub panel: Option<f32>,
    /// What is left of the window for the page.
    pub room: f32,
    /// How wide the text is, and everything in it and under it.
    pub text: f32,
    /// The list is right of the text, else under it.
    pub beside: bool,
}

/// Whether the panel is open in a window this wide until somebody opens or closes it.
pub fn opens_by_itself(window: f32) -> bool {
    window >= OPEN_FROM
}

/// `open` is what the person wants of the panel and `dragged` how wide they left it.
pub fn stand(window: f32, open: bool, dragged: Option<f32>) -> Stand {
    let most = window - PANEL_AIR - ROOM_MIN;
    let own = if opens_by_itself(window) { window - PANEL_AIR - ROOMY } else { most };
    let panel = (open && window >= ROOMY).then(|| dragged.unwrap_or(own).min(most).max(PANEL_MIN));
    let room = window - panel.map_or(0., |w| w + PANEL_AIR);
    Stand { panel, room, text: (room - 2. * PAD).clamp(0., PROSE_W), beside: room >= ROOMY }
}

impl Stand {
    /// How wide each of the list's two columns under the text is; none where it is one column.
    pub fn halves(&self) -> Option<f32> {
        (self.text >= HALVES_FROM).then(|| ((self.text - HALVES_GAP) / 2.).floor())
    }

    /// The text, and the list where it stands beside it.
    pub fn frame(&self) -> f32 {
        if self.beside { self.text + SIDE_GAP + SIDE_W } else { self.text }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn the_page_keeps_its_room(window in 480f32..4000., open: bool, dragged in proptest::option::of(0f32..4000.)) {
            let s = stand(window, open, dragged);
            prop_assert_eq!(s.panel.is_some(), open && window >= ROOMY);
            prop_assert!((s.room + s.panel.map_or(0., |w| w + PANEL_AIR) - window).abs() < 0.01, "{:?}", s);
            prop_assert!(s.frame() + 2. * PAD <= s.room + 0.01, "the page stays inside its room: {:?}", s);
            if let Some(w) = s.panel {
                prop_assert!(w >= PANEL_MIN, "{:?}", s);
                prop_assert!(s.room >= ROOM_MIN, "the panel squeezes the text: {:?}", s);
            }
            prop_assert_eq!(s.beside, s.room >= ROOMY, "one rule, the panel open or closed");
            prop_assert!(!s.beside || s.text == PROSE_W, "beside the list the text is whole: {:?}", s);
        }

        #[test]
        fn the_text_and_the_ways_fit_beside_the_files(window in 480f32..4000., files in 130f32..460.) {
            let s = stand_by_files(window, files);
            let ways = if s.beside { WAYS_ASIDE + WAYS_W } else { 0. };
            prop_assert!(s.text + ways + 2. * PAD <= s.room.max(2. * PAD) + 0.01, "{:?}", s);
            prop_assert!(!s.beside || s.text >= TEXT_LEAST, "{:?}", s);
        }

        #[test]
        fn a_wider_window_or_a_narrower_panel_takes_nothing_from_the_page(
            window in 480f32..4000., more in 0f32..400., open: bool, dragged in PANEL_MIN..3000f32, less in 0f32..400.,
        ) {
            let s = stand(window, open, Some(dragged));
            let narrower = stand(window, open, Some(dragged - less));
            prop_assert!(narrower.room >= s.room && narrower.text >= s.text && narrower.beside >= s.beside);
            let shut = |w| stand(w, false, None);
            let (a, b) = (shut(window), shut(window + more));
            prop_assert!(b.text >= a.text && b.beside >= a.beside);
        }
    }

    #[test]
    fn where_each_column_stands() {
        let at = |w: f32, open| {
            let s = stand(w, open, None);
            (s.panel, s.text, s.beside)
        };
        assert_eq!(at(760., false), (None, 704., false));
        assert_eq!(at(1223., false), (None, 800., false));
        assert_eq!(at(1224., false), (None, 800., true));
        assert_eq!(at(1223., true), (None, 800., false), "no panel: an artifact fills the window");
        assert_eq!(at(1440., true), (Some(672.), 704., false));
        assert_eq!(at(2560., true), (Some(1328.), 800., true));
        assert!(!opens_by_itself(2071.) && opens_by_itself(2072.));
    }
}
