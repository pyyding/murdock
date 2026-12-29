//! A page's picture for its small tile (`docs/artifacts.md`, "On its tile"): the page is started as it is when it
//! is opened, by the same engine and behind the same walls, and stopped once it stands still. It is kept by what
//! the page says, so no page is drawn twice.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use image::RgbaImage;

use super::{Through, html_of};
use crate::change::ShownArtifact;

/// The window the page is drawn for, in its own points: a tile's shape, and as wide as a page is made for.
pub(super) const W: u32 = 960;
pub(super) const H: u32 = 600;

/// A page stands still when nothing of it changed for so long.
pub(super) const STILL: Duration = Duration::from_millis(400);
/// One that never does is taken as it is then.
pub(super) const AT_LAST: Duration = Duration::from_secs(3);
/// How long a page that runs may show nothing: the next tile waits for it.
pub(super) const SHOWS_WITHIN: Duration = Duration::from_secs(5);

/// How long until a page that gave no picture is tried again, which doubles each time: what the system lacked may come,
/// and one that never shows costs a while each time.
const AGAIN: Duration = Duration::from_secs(60);

struct Failed {
    times: u32,
    /// None: never again, for the page is why.
    until: Option<Instant>,
}

static FAILED: Mutex<Option<HashMap<u64, Failed>>> = Mutex::new(None);

fn gives_none(what: u64) -> bool {
    let failed = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
    failed.as_ref().and_then(|f| f.get(&what)).is_some_and(|f| f.until.is_none_or(|at| Instant::now() < at))
}

fn gave_none(what: u64, for_good: bool) {
    let mut failed = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
    let f = failed.get_or_insert_default().entry(what).or_insert(Failed { times: 0, until: None });
    f.until = (!for_good).then(|| Instant::now() + AGAIN * 2u32.pow(f.times.min(6)));
    f.times += 1;
}

pub(in crate::app) enum Found {
    /// Its picture, drawn before.
    Here(PathBuf),
    ToDraw(Draw),
    Nothing,
}

/// A page to be drawn.
#[derive(Clone)]
pub(in crate::app) struct Draw {
    pub(in crate::app) html: String,
    pub(in crate::app) dark: bool,
    id: u64,
    pub(in crate::app) to: PathBuf,
}

fn id(html: &str, dark: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (html, dark, W, H).hash(&mut h);
    h.finish()
}

impl Draw {
    /// Of a page that says nothing of dark colours there is one picture, which both looks have.
    fn of(cache: &Path, html: String, dark: bool) -> Draw {
        let dark = dark && html.contains("color-scheme");
        let id = id(&html, dark);
        let to = cache.join("pages").join(format!("{id:016x}.png"));
        Draw { html, dark, id, to }
    }

    /// Keep what was drawn. Not on the window's thread.
    pub(in crate::app) fn keep(&self, drawn: Result<RgbaImage, String>) -> Option<PathBuf> {
        let nothing = drawn.as_ref().is_ok_and(one_colour);
        let why = match drawn {
            Ok(_) if nothing => "the page drew nothing".into(),
            Ok(picture) => match self.write(&picture) {
                Ok(()) => return Some(self.to.clone()),
                Err(e) => format!("{e:#}"),
            },
            Err(why) => why,
        };
        tracing::info!(target: "murdock::ui", "an artifact's tile has no picture of its page: {why}");
        gave_none(self.id, nothing);
        None
    }

    fn write(&self, picture: &RgbaImage) -> Result<()> {
        let mut png = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut png, image::ImageFormat::Png)?;
        // Whole or not there: two windows may draw one page at once.
        murdock_core::disk::write_whole(&self.to, &png.into_inner())
    }
}

/// A page that shows only its ground has no picture to show.
pub(super) fn one_colour(picture: &RgbaImage) -> bool {
    let mut all = picture.pixels();
    let first = all.next();
    all.all(|p| Some(p) == first)
}

/// `s`'s picture, or what to draw for it. It reads the page, from the host too where it was not read before.
/// Not on the window's thread.
pub(in crate::app) fn find(s: &ShownArtifact, through: &Through, dark: bool) -> Found {
    let from_the_host = s.file.is_none() && s.a.page.is_some();
    if from_the_host && gives_none(s.key) {
        return Found::Nothing;
    }
    let html = match html_of(s, through) {
        Ok(html) => html,
        Err(e) => {
            if from_the_host {
                tracing::info!(target: "murdock::ui", "the page of an artifact's tile was not read: {e:#}");
                gave_none(s.key, false);
            }
            return Found::Nothing;
        }
    };
    let Some(cache) = murdock_core::brand::cache_dir() else { return Found::Nothing };
    let draw = Draw::of(&cache, html, dark);
    match draw.to.is_file() {
        true => Found::Here(draw.to),
        false if gives_none(draw.id) => Found::Nothing,
        false => Found::ToDraw(draw),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_without_dark_colours_has_one_picture_and_one_with_them_two() {
        let to = |html: &str, dark| Draw::of(Path::new("/c"), html.into(), dark).to;
        let plain = "<body style='background:#fff'>x";
        assert_eq!(to(plain, true), to(plain, false));
        let both = "<style>@media (prefers-color-scheme: dark) { body { background: #000 } }</style>x";
        assert_ne!(to(both, true), to(both, false));
        assert_ne!(to(plain, false), to(both, false), "another text is another picture");
    }

    #[test]
    fn a_page_that_drew_nothing_gives_no_picture_and_is_not_drawn_again() {
        let dir = tempfile::tempdir().unwrap();
        let draw = Draw::of(dir.path(), "<p>a page nobody else draws".into(), false);
        let mut picture = RgbaImage::from_pixel(8, 5, image::Rgba([255; 4]));
        picture.put_pixel(3, 3, image::Rgba([0, 0, 0, 255]));
        assert_eq!(draw.keep(Ok(picture.clone())), Some(draw.to.clone()));
        assert_eq!(image::open(&draw.to).unwrap().into_rgba8(), picture);
        assert_eq!(std::fs::read_dir(dir.path().join("pages")).unwrap().count(), 1);

        assert!(draw.keep(Err("no engine".into())).is_none());
        let until = || FAILED.lock().unwrap().as_ref().unwrap()[&draw.id].until;
        let first = until().expect("it may come");
        assert!(gives_none(draw.id), "but not at once");
        assert!(draw.keep(Err("no engine".into())).is_none());
        assert!(until().unwrap() > first + AGAIN / 2, "later each time");
        assert!(draw.keep(Ok(RgbaImage::from_pixel(8, 5, image::Rgba([255; 4])))).is_none());
        assert!(gives_none(draw.id) && until().is_none(), "never");
    }
}
