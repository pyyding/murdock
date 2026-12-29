//! A picture that moves, a GIF or an animated WebP: a thread of its own unpacks it as it is played, never more than
//! `AHEAD` frames before they are due, and begins at the file's start again for each time round.
//!
//! The file is anybody's, and 49 kB can unpack to gigabytes: only one frame after another is ever unpacked, one of more
//! pixels than `MOST_PIXELS` stands still, and all of them together unpack on one core.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use gpui::RenderImage;
use image::Frame;
pub use murdock_frames::Moves;

/// The largest screen recordings are 4K, of 33 MB a frame.
const MOST_PIXELS: u64 = 3840 * 2160;
const AHEAD: usize = 2;
/// Frames in memory for one that plays: `AHEAD`, the one shown, the one due, the one that waits to be sent, and three
/// that the decoder draws in.
const HELD: usize = AHEAD + 6;
/// However small its frames, each has a thread.
const LEAST: usize = 4 << 20;
/// A frame that comes later than this moves all after it: it goes on from there, and catches up with nothing.
const LATE: Duration = Duration::from_millis(100);
/// Browsers take a time of this or less for one that was never set.
const UNSET: Duration = Duration::from_millis(10);
const UNSET_LASTS: Duration = Duration::from_millis(100);

/// What a file with frames has: the first one, and how it goes on.
#[derive(Clone)]
pub struct Opened {
    pub still: Arc<RenderImage>,
    pub moves: Option<Moves>,
}

/// Nothing, where the file is no picture of frames.
pub fn open(file: &Path) -> Result<Option<Opened>> {
    let opened = murdock_frames::open(file)?;
    Ok(opened.map(|(still, moves)| Opened { still: Shot::of(still).image, moves }))
}

pub fn too_large(moves: Moves) -> bool {
    moves.pixels > MOST_PIXELS
}

/// Bytes it takes while it plays.
pub fn weight(moves: Moves) -> usize {
    (moves.pixels as usize * 4 * HELD).max(LEAST)
}

struct Shot {
    image: Arc<RenderImage>,
    lasts: Duration,
}

impl Shot {
    fn of(frame: Frame) -> Self {
        let lasts = lasts(frame.delay().into());
        Self { image: Arc::new(RenderImage::new(vec![frame])), lasts }
    }
}

fn lasts(says: Duration) -> Duration {
    if says <= UNSET { UNSET_LASTS } else { says }
}

/// What a decoder says: its frames, and then nothing more. `Broken` is of a file whose frames cannot all be read.
enum Sent {
    Shot(Shot),
    Broken,
}

fn play(file: PathBuf, times: Option<u32>, tx: SyncSender<Sent>) {
    if let Err(e) = send_all(&file, times, &tx) {
        tracing::warn!(target: "murdock::ui", "picture {}: {e:#}", file.display());
        let _ = tx.send(Sent::Broken);
    }
}

fn send_all(file: &Path, times: Option<u32>, tx: &SyncSender<Sent>) -> Result<()> {
    static TURN: Mutex<()> = Mutex::new(());
    let mut round = 0;
    while times.is_none_or(|times| round < times) {
        let mut frames = murdock_frames::frames(file)?.context("it is another file now")?;
        let mut sent = 0;
        loop {
            let shot = {
                let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
                frames.read().transpose()?.map(Shot::of)
            };
            let Some(shot) = shot else { break };
            sent += 1;
            if tx.send(Sent::Shot(shot)).is_err() {
                return Ok(());
            }
        }
        ensure!(sent > 0, "it has no frames");
        if sent == 1 {
            break;
        }
        round += 1;
    }
    Ok(())
}

/// One that plays. It moves only when it is stepped: while nobody does, its decoder waits.
pub struct Reel {
    rx: Receiver<Sent>,
    next: Option<Sent>,
    shown: Option<Arc<RenderImage>>,
    /// When the frame shown has been there for its time.
    until: Option<Instant>,
    over: bool,
}

impl Reel {
    pub fn start(file: &Path, moves: Moves) -> Self {
        let (tx, rx) = sync_channel(AHEAD);
        let file = file.to_path_buf();
        // With no thread to be had it ends here, and stands still.
        if let Err(e) = murdock_core::work::try_spawn("reel", move || play(file, moves.times, tx)) {
            tracing::warn!(target: "murdock::ui", "a picture stands still: {e}");
        }
        Self::over(rx)
    }

    fn over(rx: Receiver<Sent>) -> Self {
        Self { rx, next: None, shown: None, until: None, over: false }
    }

    /// The frame to draw. Nothing before the first is there, and of a broken file.
    pub fn shown(&self) -> Option<&Arc<RenderImage>> {
        self.shown.as_ref()
    }

    pub fn into_shown(self) -> Option<Arc<RenderImage>> {
        self.shown
    }

    /// When it wants its next step, if it is not at its end.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        (!self.over).then(|| self.until.unwrap_or(now))
    }

    /// Whether a step now shows another frame, or tells that there is none.
    pub fn ready(&mut self, now: Instant) -> bool {
        if self.over || self.until.is_some_and(|until| now < until) {
            return false;
        }
        if self.next.is_none() {
            match self.rx.try_recv() {
                Ok(sent) => self.next = Some(sent),
                Err(TryRecvError::Empty) => {}
                // Its last frame stays.
                Err(TryRecvError::Disconnected) => self.over = true,
            }
        }
        self.next.is_some()
    }

    /// Shows what is due, and gives back the frame that was shown before.
    pub fn step(&mut self, now: Instant) -> Option<Arc<RenderImage>> {
        let mut before = None;
        while self.ready(now) {
            let old = match self.next.take()? {
                Sent::Shot(shot) => {
                    let on_time = self.until.filter(|until| now - *until < LATE);
                    self.until = Some(on_time.unwrap_or(now) + shot.lasts);
                    self.shown.replace(shot.image)
                }
                Sent::Broken => {
                    self.over = true;
                    self.shown.take()
                }
            };
            // What came and went within one step was never drawn.
            before = before.or(old);
        }
        before
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use gif::{Encoder, Repeat};

    const MS: Duration = Duration::from_millis(1);

    /// A GIF of one colour a frame, the red of which says which it is. Times are in hundredths, as the format has them.
    pub fn gif(side: u16, times: &[u16], repeat: Option<Repeat>) -> Vec<u8> {
        let mut out = Vec::new();
        let colours: Vec<u8> = (0..=255).flat_map(|n| [n, 0, 0]).collect();
        let mut encoder = Encoder::new(&mut out, side, side, &colours).unwrap();
        if let Some(repeat) = repeat {
            encoder.set_repeat(repeat).unwrap();
        }
        for (n, delay) in times.iter().enumerate() {
            let buffer = vec![n as u8; side as usize * side as usize].into();
            let frame = gif::Frame { width: side, height: side, delay: *delay, buffer, ..Default::default() };
            encoder.write_frame(&frame).unwrap();
        }
        drop(encoder);
        out
    }

    fn red(image: &RenderImage) -> u8 {
        image.as_bytes(0).unwrap()[2]
    }

    fn opened(bytes: &[u8]) -> (tempfile::TempDir, PathBuf, Result<Option<Opened>>) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.gif");
        std::fs::write(&file, bytes).unwrap();
        let opened = open(&file);
        (dir, file, opened)
    }

    /// Which frame is shown at every millisecond it changes, looked at once a millisecond.
    fn played(bytes: &[u8], up_to: Duration) -> Vec<(u128, u8)> {
        let (_dir, file, opened) = opened(bytes);
        let mut reel = Reel::start(&file, opened.unwrap().unwrap().moves.expect("it moves"));
        let begun = Instant::now();
        let (mut now, mut seen) = (begun, Vec::new());
        while now - begun < up_to {
            // The decoder's time is not the clock's here.
            while reel.next.is_none() && !reel.over && reel.until.is_none_or(|until| until <= now) {
                if !reel.ready(now) {
                    std::thread::yield_now();
                }
            }
            let old = reel.step(now);
            if let Some(image) = reel.shown() {
                let at = ((now - begun).as_millis(), red(image));
                if old.is_some() || seen.is_empty() {
                    seen.push(at);
                }
            }
            now += MS;
        }
        seen
    }

    #[test]
    fn each_frame_has_its_own_time_and_none_is_shorter_than_a_browser_has_it() {
        let seen = played(&gif(4, &[5, 0, 1, 2, 30], Some(Repeat::Infinite)), 700 * MS);
        assert_eq!(seen, [(0, 0), (50, 1), (150, 2), (250, 3), (270, 4), (570, 0), (620, 1)]);
    }

    #[test]
    fn it_is_played_as_often_as_the_file_says_and_ends_on_its_last_frame() {
        let rounds = |repeat| {
            let seen = played(&gif(4, &[2, 2], repeat), 400 * MS);
            (seen.iter().filter(|(_, frame)| *frame == 0).count(), seen.last().unwrap().1)
        };
        assert_eq!(rounds(None), (1, 1), "one that says nothing is played once");
        assert_eq!(rounds(Some(Repeat::Finite(2))), (3, 1), "and then two times more");
        assert_eq!(rounds(Some(Repeat::Infinite)).0, 10);
    }

    /// An animated WebP of one colour a frame, played twice.
    fn webp(side: u32, times: &[u32]) -> Vec<u8> {
        let chunk = |name: &[u8], data: &[u8]| [name, &(data.len() as u32).to_le_bytes(), data].concat();
        let small = |n: u32| n.to_le_bytes()[..3].to_vec();
        let edge = [small(side - 1), small(side - 1)].concat();
        let mut chunks = chunk(b"VP8X", &[vec![0x12, 0, 0, 0], edge.clone()].concat());
        chunks.extend(chunk(b"ANIM", &[0, 0, 0, 0, 2, 0]));
        for (n, ms) in times.iter().enumerate() {
            let mut alone = Vec::new();
            let picture = image::RgbaImage::from_pixel(side, side, image::Rgba([n as u8, 0, 0, 255]));
            let encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut alone);
            picture.write_with_encoder(encoder).unwrap();
            chunks.extend(chunk(b"ANMF", &[&[0; 6], &edge[..], &small(*ms), &[0], &alone[12..]].concat()));
        }
        chunk(b"RIFF", &[b"WEBP", &chunks[..]].concat())
    }

    #[test]
    fn an_animated_webp_plays_as_a_gif_does() {
        let bytes = webp(8, &[40, 0, 70]);
        assert_eq!(played(&bytes, 500 * MS), [(0, 0), (40, 1), (140, 2), (210, 0), (250, 1), (350, 2)]);
        assert_eq!(opened(&bytes[..bytes.len() - 3]).2.unwrap().unwrap().moves, None, "cut off");
    }

    #[test]
    fn one_nobody_steps_is_no_more_than_a_few_frames_ahead_and_goes_on_from_where_it_was() {
        let (_dir, file, opened) = opened(&gif(4, &[2; 200], None));
        let mut reel = Reel::start(&file, opened.unwrap().unwrap().moves.unwrap());
        let mut now = Instant::now();
        while reel.shown().is_none() {
            reel.step(now);
        }
        std::thread::sleep(50 * MS);
        now += Duration::from_secs(60);
        reel.step(now);
        assert_eq!(red(reel.shown().unwrap()), 1, "the minute it was not stepped is not caught up with");
        assert!(reel.due(now).unwrap() > now);
    }

    #[test]
    fn a_broken_a_cut_and_a_one_frame_file_stand_still() {
        let whole = gif(16, &[5; 6], Some(Repeat::Infinite));
        let moves = |bytes: &[u8]| opened(bytes).2.ok().flatten().map(|o| (red(&o.still), o.moves.is_some()));
        assert_eq!(moves(&whole), Some((0, true)));
        assert_eq!(moves(&gif(16, &[5], Some(Repeat::Infinite))), Some((0, false)));
        let last = whole.iter().rposition(|b| *b == 0x2c).unwrap();
        for cut in [last + 5, last + 14, whole.len() - 1] {
            assert_eq!(moves(&whole[..cut]), Some((0, false)), "cut at {cut} of {}", whole.len());
        }
        assert_eq!(moves(b"GIF89a"), None);
        assert_eq!(moves(b"no picture"), None);
        // Its blocks are whole, and what is in its last one is not.
        let mut broken = whole.clone();
        broken[last + 12..last + 16].fill(0xff);
        let (_dir, file, opened) = opened(&broken);
        let mut reel = Reel::start(&file, opened.unwrap().unwrap().moves.unwrap());
        let mut now = Instant::now();
        for _ in 0..2000 {
            reel.step(now);
            now += 5 * MS;
            if reel.over {
                break;
            }
            std::thread::sleep(MS / 10);
        }
        assert!(reel.over && reel.shown().is_none(), "it is back at its first frame");
    }

    /// 33 GB once it is unpacked.
    #[test]
    fn of_a_bomb_only_the_first_frame_is_unpacked() {
        let mut bomb = gif(8, &[5; 1000], Some(Repeat::Infinite));
        // Its frames stay small, and each would be drawn on a whole picture of 8192 × 1024.
        bomb[6..10].copy_from_slice(&[0, 32, 0, 4]);
        let before = Instant::now();
        let (_dir, file, opened) = opened(&bomb);
        assert!(before.elapsed() < Duration::from_secs(10));
        let opened = opened.unwrap().unwrap();
        let moves = opened.moves.unwrap();
        assert_eq!(opened.still.frame_count(), 1);
        assert!(too_large(moves), "8192 × 1024 is more than a 4K screen");
        assert!(weight(Moves { pixels: MOST_PIXELS, times: None }) < 300 << 20);
        // Played all the same it is held back by whoever looks at it.
        let mut reel = Reel::start(&file, moves);
        while !reel.ready(Instant::now()) {
            std::thread::sleep(MS);
        }
        std::thread::sleep(100 * MS);
        let waiting = std::iter::from_fn(|| reel.rx.try_recv().ok()).take(20).count();
        assert!(waiting <= AHEAD + 1, "{waiting} frames ahead");
        // And one no screen has is not unpacked at all.
        let mut huge = gif(8, &[5; 3], None);
        huge[6..10].fill(0xff);
        assert!(open_bytes(&huge).is_err());
    }

    fn open_bytes(bytes: &[u8]) -> Result<Option<Opened>> {
        opened(bytes).2
    }
}
