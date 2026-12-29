//! The frames of a GIF or an animated WebP, unpacked one after another as they are asked for, for gpui to draw.
//!
//! The file is anybody's, and 49 kB can unpack to gigabytes: never more than one frame is unpacked here, and none of
//! more than `FRAME_BYTES`.

use std::fs::File;
use std::io::{BufReader, Read as _};
use std::path::Path;

use anyhow::{Result, bail, ensure};
use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
use image::metadata::LoopCount;
use image::{AnimationDecoder as _, Frame, ImageDecoder as _, ImageError, ImageFormat, Limits};

/// What gpui reads of any picture's file, and unpacks for one frame.
const FILE_BYTES: u64 = 128 << 20;
const FRAME_BYTES: u64 = 128 << 20;
/// So many frames at the start of a file may be broken before it is.
const BROKEN: usize = 100;

/// How a picture goes on after its first frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moves {
    /// How often it is played, or without an end.
    pub times: Option<u32>,
    /// Of one frame.
    pub pixels: u64,
}

/// The first frame of a GIF or an animated WebP, and how it goes on if it does. Nothing, where the file is neither.
pub fn open(file: &Path) -> Result<Option<(Frame, Option<Moves>)>> {
    let Some(Frames { pixels, plays, mut frames }) = frames(file)? else { return Ok(None) };
    let mut broken = 0;
    let still = loop {
        match frames.next() {
            Some(Ok(frame)) => break drawn(frame),
            Some(Err(ImageError::Limits(e))) => bail!("a frame is too large: {e}"),
            Some(Err(_)) if broken < BROKEN => broken += 1,
            _ => bail!("no frame of it can be read"),
        }
    };
    let times = match plays {
        Some(plays) => whole_webp(file)?.then_some(plays),
        None => whole_gif(file),
    };
    let moves = times.filter(|_| broken == 0).map(|times| Moves { times, pixels });
    Ok(Some((still, moves)))
}

pub struct Frames {
    pixels: u64,
    /// How often a WebP says it is played.
    plays: Option<Option<u32>>,
    frames: image::Frames<'static>,
}

impl Frames {
    /// The next one, until there are no more.
    pub fn read(&mut self) -> Option<Result<Frame>> {
        Some(self.frames.next()?.map(drawn).map_err(Into::into))
    }
}

/// gpui draws BGRA.
fn drawn(mut frame: Frame) -> Frame {
    frame.buffer_mut().as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    frame
}

/// The frames from the first one on.
pub fn frames(file: &Path) -> Result<Option<Frames>> {
    // A named pipe would be waited on for ever.
    let about = std::fs::metadata(file)?;
    ensure!(about.is_file() && about.len() <= FILE_BYTES, "not a file, or one of more than 128 MB");
    let mut head = Vec::new();
    File::open(file)?.take(16).read_to_end(&mut head)?;
    let read = BufReader::new(File::open(file)?);
    let pixels = |(w, h): (u32, u32)| w as u64 * h as u64;
    let fits = |pixels: u64| pixels > 0 && pixels * 4 <= FRAME_BYTES;
    match image::guess_format(&head) {
        Ok(ImageFormat::Gif) => {
            let mut gif = GifDecoder::new(read)?;
            let pixels = pixels(gif.dimensions());
            ensure!(fits(pixels), "a frame is too large");
            // A frame can be larger than the picture, and the decoder holds it and up to two of those.
            let mut limits = Limits::no_limits();
            limits.max_alloc = Some(pixels * 8 + FRAME_BYTES.min(pixels.max(1 << 20) * 4));
            gif.set_limits(limits)?;
            Ok(Some(Frames { pixels, plays: None, frames: gif.into_frames() }))
        }
        Ok(ImageFormat::WebP) => {
            let mut webp = WebPDecoder::new(read)?;
            if !webp.has_animation() {
                return Ok(None);
            }
            let pixels = pixels(webp.dimensions());
            ensure!(fits(pixels), "a frame is too large");
            webp.set_background_color(image::Rgba([0; 4]))?;
            let plays = match webp.loop_count() {
                LoopCount::Infinite => None,
                LoopCount::Finite(n) => Some(n.get()),
            };
            Ok(Some(Frames { pixels, plays: Some(plays), frames: webp.into_frames() }))
        }
        _ => Ok(None),
    }
}

/// How often a GIF is played, if it is there to its end and has more than one frame. None of them is unpacked.
fn whole_gif(file: &Path) -> Option<Option<u32>> {
    let mut blocks = gif::DecodeOptions::new();
    blocks.skip_frame_decoding(true);
    let mut gif = blocks.read_info(BufReader::new(File::open(file).ok()?)).ok()?;
    let mut frames = 0;
    while gif.next_frame_info().ok()?.is_some() {
        frames += 1;
    }
    let times = match gif.repeat() {
        gif::Repeat::Infinite => None,
        // It says how often it is played again.
        gif::Repeat::Finite(again) => Some(again as u32 + 1),
    };
    (frames > 1).then_some(times)
}

fn whole_webp(file: &Path) -> Result<bool> {
    let mut head = [0; 8];
    let mut read = File::open(file)?;
    read.read_exact(&mut head)?;
    let says = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    Ok(says as u64 + 8 <= read.metadata()?.len())
}
