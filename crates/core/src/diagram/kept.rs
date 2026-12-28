//! Pictures of charts kept on this computer, for where one is shown as a picture: a comment, and the phone.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;

use super::picture::{self, Ground, Look};
use super::{Drawing, Refused};

/// The width of text a chart is drawn for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Comment,
    Phone,
}

impl Place {
    fn look(self, ground: Ground) -> Look {
        match self {
            Place::Comment => Look { ground, room: 516., clear: true },
            Place::Phone => Look { ground, room: 320., clear: false },
        }
    }
}

type Key = (String, Place, Ground);

static KEPT: Mutex<Option<HashMap<Key, PathBuf>>> = Mutex::new(None);

/// The addresses of charts that take too much work to lay out, once one was tried.
static TOO_LARGE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Whether the chart `source` was tried and is too large to draw.
pub fn too_large(source: &str) -> bool {
    let too_large = TOO_LARGE.lock().unwrap_or_else(|e| e.into_inner());
    !too_large.is_empty() && too_large.contains(&address(source))
}

/// What the address of a chart begins with.
pub const ADDRESS: &str = "chart:";

/// What stands for `source` where a picture's address does.
pub fn address(source: &str) -> String {
    format!("{ADDRESS}{}", &crate::remote::hash(source)[..32])
}

/// The picture at `address`, once it is made. Reads no file.
pub fn at(address: &str, place: Place, ground: Ground) -> Option<PathBuf> {
    let key = (address.strip_prefix(ADDRESS)?.to_string(), place, ground);
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&key).cloned()
}

/// Makes the pictures of every chart in `text` that can be drawn and have none yet, each laid out once.
pub fn make(text: &str, place: Place) {
    for chart in crate::forge::charts::found(text).into_iter().filter(|c| !too_large(&c.source)) {
        let address = address(&chart.source);
        let laid = OnceCell::new();
        for ground in [Ground::Light, Ground::Dark] {
            let lay = || laid.get_or_init(|| picture::laid(&chart.source, place.look(ground).room));
            if at(&address, place, ground).is_none()
                && let Err(e) = one(&chart.source, lay, &address, place, ground)
            {
                tracing::debug!(target: "murdock::review", "a diagram has no picture: {e:#}");
            }
        }
    }
}

fn one<'a>(
    source: &str,
    laid: impl FnOnce() -> &'a Result<Drawing, Refused>,
    address: &str,
    place: Place,
    ground: Ground,
) -> anyhow::Result<()> {
    use anyhow::Context as _;
    let name = address.trim_start_matches(ADDRESS);
    // Another version may draw it another way.
    let file = format!("{name}-{place:?}-{ground:?}-{}.png", env!("CARGO_PKG_VERSION"));
    let file = crate::brand::cache_dir().context("no cache folder")?.join("diagrams").join(file);
    if !file.is_file() {
        let drawing = laid().as_ref().map_err(|why| {
            if why.is_too_large() {
                TOO_LARGE.lock().unwrap_or_else(|e| e.into_inner()).insert(address.into());
            }
            anyhow::anyhow!(why.0.clone())
        })?;
        let png = picture::painted(drawing, source, place.look(ground));
        let png = png.map_err(|why| anyhow::anyhow!(why.0))?;
        crate::disk::write_whole(&file, &png)?;
    }
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    kept.get_or_insert_default().insert((name.into(), place, ground), file);
    Ok(())
}
