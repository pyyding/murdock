use std::io::{BufRead, Read as _};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// The longest line the app reads: a copied text, at the most.
pub const LONGEST: u64 = 4 * 1024 * 1024;

/// The page itself, the first line a program reads.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Page {
    pub scheme: String,
    pub policy: String,
    pub html: String,
    /// About the size it will be shown at: what a page measures as it loads is near what it gets.
    pub size: Size,
    /// Whether the window is dark, which a page may ask (`prefers-color-scheme`).
    pub dark: bool,
}

/// A page's size in its own points, and how many pixels it draws for each.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub w: u32,
    pub h: u32,
    pub scale: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// A frame in the shared memory: `w` by `h` BGRA pixels, rows top to bottom with nothing between them.
/// Only `changed` differs from the frame before it, and only those pixels are there to be read.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub changed: Rect,
    /// The last numbered input the engine was handed before it drew this.
    pub input: u64,
}

/// What the app asks of the program. Places are in the page's own points, modifiers are WPE's bits.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Asked {
    Size(Size),
    /// The last frame was read: the memory is the program's again.
    Took,
    Show(bool),
    /// The window is dark now, or light.
    Dark(bool),
    Focus(bool),
    Move {
        n: u64,
        x: f64,
        y: f64,
        mods: u32,
    },
    Leave,
    Press {
        n: u64,
        down: bool,
        button: u32,
        clicks: u32,
        x: f64,
        y: f64,
        mods: u32,
    },
    /// In points, the way the content moves.
    Scroll {
        n: u64,
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        wheel: bool,
        ended: bool,
        mods: u32,
    },
    /// An X keysym and an XKB keycode.
    Key {
        n: u64,
        down: bool,
        sym: u32,
        code: u32,
        mods: u32,
    },
    /// What a paste that follows will find.
    Clip(String),
    /// Text an input method finished, and text it is still composing.
    Typed(String),
    Composing(String),
}

/// What the program says.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Said {
    /// WPE WebKit is not here: how the system said so. Nothing ran.
    Missing(String),
    /// It is older than any this program knows: its version. Nothing ran.
    TooOld(String),
    /// The engine works: it drew an empty page into the memory, with this. Only now is the page loaded,
    /// so nothing said before can be its doing.
    Ready(String),
    /// The graphics card does not draw, or no longer: why. The program ends; the processor still may.
    NoCard(String),
    Frame(Frame),
    Cursor(String),
    Copied(String),
    /// Whether the page takes text now.
    Typing(bool),
    Caret(Rect),
    /// It cannot run, or it stopped: why.
    Refused(String),
}

/// `what` as the line that carries it.
pub fn line<T: Serialize>(what: &T) -> String {
    // A `T` of this crate always has a JSON form: no map keys, and no number JSON cannot write.
    serde_json::to_string(what).map(|l| l + "\n").unwrap_or_default()
}

/// The next message of `from` and its length: nothing at its end, or when it ends inside a line. A line
/// over `LONGEST`, or one that is no message, is an error, and whoever wrote it is not to be read further.
pub fn next_line<T: DeserializeOwned>(from: &mut impl BufRead) -> Result<Option<(T, usize)>, String> {
    let mut line = Vec::new();
    let read = from.by_ref().take(LONGEST + 1).read_until(b'\n', &mut line).map_err(|e| e.to_string())?;
    if read == 0 {
        return Ok(None);
    }
    if read as u64 > LONGEST {
        return Err("it wrote a line without an end".into());
    }
    if line.last() != Some(&b'\n') {
        return Ok(None);
    }
    serde_json::from_slice(&line)
        .map(|said| Some((said, read)))
        .map_err(|_| "it wrote what is no message".into())
}
