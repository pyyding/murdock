use crate::{BYTES, Frame, Rect, SIDE, Size};

/// Why a frame is refused, and with it the program that said it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bad {
    /// Its sizes do not fit the memory, or what changed is not inside it.
    Size,
    /// It is bigger than the app ever asked for.
    Big,
    /// It came while the app was still to read the one before.
    Early,
    /// The picture has a new size and the frame is only a part of it.
    Part,
}

impl std::fmt::Display for Bad {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Bad::Size => "it sent a frame of an impossible size",
            Bad::Big => "it sent a bigger frame than it was asked for",
            Bad::Early => "it sent a frame out of turn",
            Bad::Part => "it sent a part of a frame there is no rest of",
        })
    }
}

impl Frame {
    /// Whether every pixel it names is in the shared memory. Nothing is read of a frame before this.
    pub fn lies_in_memory(&self) -> bool {
        let (w, h, c) = (self.w as u64, self.h as u64, self.changed);
        let side = |n: u32| (1..=SIDE).contains(&n);
        side(self.w)
            && side(self.h)
            && w * h * 4 <= BYTES as u64
            && c.w > 0
            && c.h > 0
            && c.x as u64 + c.w as u64 <= w
            && c.y as u64 + c.h as u64 <= h
    }

    /// Bytes from one row to the next.
    pub fn stride(&self) -> usize {
        self.w as usize * 4
    }

    /// Where the changed pixels start, and how far the last of them reaches from there.
    pub(crate) fn span(&self) -> (usize, usize) {
        let c = self.changed;
        let start = c.y as usize * self.stride() + c.x as usize * 4;
        (start, (c.h as usize - 1) * self.stride() + c.w as usize * 4)
    }
}

/// Whose the memory is: the program writes one frame, then it is the app's until the app says
/// `Asked::Took`. Both sides keep one.
#[derive(Debug, Default)]
pub struct Turns {
    unread: bool,
    size: (u32, u32),
    /// The widest, the highest and the sharpest the app asked for.
    most: (u32, u32, f64),
}

impl Turns {
    /// The app asks for this size. Frames of the sizes before are still on their way, and one between
    /// two sizes has the width of one and the scale of the other, so each way the most asked is the limit.
    pub fn asked(&mut self, size: Size) {
        let (w, h, scale) = self.most;
        self.most = (w.max(size.w), h.max(size.h), scale.max(size.scale));
    }

    fn too_big(&self, f: &Frame) -> bool {
        let (w, h, scale) = self.most;
        // WebKit rounds a part of a pixel up.
        let most = |n: u32| (n as f64 * scale).ceil() + 1.;
        f.w as f64 > most(w) || f.h as f64 > most(h)
    }

    /// A frame was written. It may be read when this says so, until `took`.
    pub fn frame(&mut self, f: &Frame) -> Result<(), Bad> {
        if self.unread {
            return Err(Bad::Early);
        }
        if !f.lies_in_memory() {
            return Err(Bad::Size);
        }
        if self.too_big(f) {
            return Err(Bad::Big);
        }
        let size = (f.w, f.h);
        if size != self.size && f.changed != (Rect { x: 0, y: 0, w: f.w, h: f.h }) {
            return Err(Bad::Part);
        }
        (self.unread, self.size) = (true, size);
        Ok(())
    }

    /// The app has read it.
    pub fn took(&mut self) {
        self.unread = false;
    }

    /// Whether the program may write.
    pub fn free(&self) -> bool {
        !self.unread
    }
}

/// The scale to ask for, so that a page of `w` by `h` points at it fits the memory: `scale`, or less.
pub fn fitting(w: u32, h: u32, scale: f64) -> f64 {
    let (w, h) = (w.max(1) as f64, h.max(1) as f64);
    let side = SIDE as f64 / w.max(h);
    // A pixel less each way: WebKit rounds a part of a pixel up.
    let room = ((BYTES / 4) as f64 / (w * h)).sqrt() * 0.999;
    scale.min(side).min(room)
}
