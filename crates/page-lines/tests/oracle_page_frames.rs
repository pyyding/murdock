//! Law: a page program gets a frame read only in its turn, only where all of it is in the shared memory
//! and no bigger than the app ever asked, and then the app sees the page's own pixels and no others,
//! whatever the program says.
//!
//! Source:           docs/artifacts.md, "Showing a page", "Inside the window on Linux"
//! Domain:           any sizes and any changed part, also ones that overflow; any order of frames, sizes
//!                   asked and answers; pictures up to 40 by 40 drawn part by part; any bytes as a line
//! Reference:        every corner worked out in `u128` from the sizes in the document; every size asked,
//!                   kept; the pixels read and written through a mapping of the test's own, each at the
//!                   place the document gives it; whether a line is JSON, asked of `serde_json` alone
//! Production path:  `Turns::frame` before `Memory::changed`, which the app's reader goes through for
//!                   every frame (`artifact_page/program.rs`), and `next_line` for every word
//! Prove it rejects: `the_law_can_fail` gives the reference a memory one row shorter
#![cfg(target_os = "linux")]

use std::os::fd::{AsFd as _, AsRawFd as _};

use murdock_page_lines::{
    Asked, BYTES, Bad, Frame, LONGEST, Memory, Rect, SIDE, Said, Size, Turns, fitting, line, next_line,
};
use proptest::prelude::*;

/// 8192 by 4320 pixels of 4 bytes, no side over 8192, and a part that has pixels and is in the picture.
fn all_in(f: &Frame, rows: u128) -> bool {
    let [w, h] = [f.w, f.h].map(u128::from);
    let [x, y, cw, ch] = [f.changed.x, f.changed.y, f.changed.w, f.changed.h].map(u128::from);
    let has_pixels = [w, h, cw, ch].iter().all(|n| *n != 0);
    has_pixels && w <= 8192 && h <= 8192 && x + cw <= w && y + ch <= h && w * h <= 8192 * rows
}

fn whole(w: u32, h: u32) -> Rect {
    Rect { x: 0, y: 0, w, h }
}

/// A number near something that matters, or any at all.
fn number() -> BoxedStrategy<u32> {
    prop_oneof![
        4 => 0u32..50,
        3 => prop::sample::select(vec![4319, 4320, 4321, 8191, 8192, 8193, u32::MAX, u32::MAX - 1, 1 << 30, 1 << 31]),
        2 => 1u32..=SIDE,
        1 => any::<u32>(),
    ]
    .boxed()
}

fn frame() -> impl Strategy<Value = Frame> {
    let part = (number(), number(), number(), number()).prop_map(|(x, y, w, h)| Rect { x, y, w, h });
    (number(), number(), prop::option::weighted(0.6, part), any::<u64>())
        .prop_map(|(w, h, part, input)| Frame { w, h, changed: part.unwrap_or(whole(w, h)), input })
}

/// What comes next: the app asks for a size, the program says a frame, or one again at the size before
/// it, or the app says `Took`.
#[derive(Debug, Clone)]
enum Step {
    /// A width and a height in points, and quarters of a pixel for each.
    Asks(u32, u32, u32),
    Says(Frame),
    Again(Rect),
    Took,
}

fn step() -> BoxedStrategy<Step> {
    let small = (0u32..30, 0u32..30, 0u32..30, 0u32..30).prop_map(|(x, y, w, h)| Rect { x, y, w, h });
    prop_oneof![
        3 => frame().prop_map(Step::Says),
        3 => small.prop_map(Step::Again),
        4 => Just(Step::Took),
        2 => asks(),
    ]
    .boxed()
}

fn asks() -> impl Strategy<Value = Step> {
    (number(), number(), 1u32..12).prop_map(|(w, h, quarters)| Step::Asks(w, h, quarters))
}

/// Mostly room for anything first, so that the other rules are what decides.
fn steps() -> impl Strategy<Value = Vec<Step>> {
    let first = prop_oneof![3 => Just(Step::Asks(SIDE, SIDE, 4)), 1 => asks()];
    (first, prop::collection::vec(step(), 1..40)).prop_map(|(first, mut steps)| {
        steps.insert(0, first);
        steps
    })
}

/// No wider than the widest asked at the sharpest asked, parts of a pixel rounded up and one over, and
/// so for the height.
fn was_asked(f: &Frame, asked: &[(u32, u32, u32)]) -> bool {
    let most = |side: fn(&(u32, u32, u32)) -> u32| {
        asked
            .iter()
            .flat_map(|a| asked.iter().map(move |b| (side(a) as u64 * b.2 as u64).div_ceil(4) + 1))
            .max()
    };
    f.w as u64 <= most(|a| a.0).unwrap_or(1) && f.h as u64 <= most(|a| a.1).unwrap_or(1)
}

/// The same memory, mapped by the test itself: what is where is worked out here and not by the crate.
struct Bare(*mut u8);

impl Bare {
    fn of(memory: &Memory) -> Bare {
        // SAFETY: a new mapping of the whole of it.
        let at = unsafe {
            let both = libc::PROT_READ | libc::PROT_WRITE;
            let fd = memory.as_fd().as_raw_fd();
            libc::mmap(std::ptr::null_mut(), BYTES, both, libc::MAP_SHARED, fd, 0)
        };
        assert_ne!(at, libc::MAP_FAILED);
        Bare(at.cast())
    }

    /// The first `n` pixels, four bytes each.
    fn pixels(&self, n: usize) -> Vec<[u8; 4]> {
        assert!(n * 4 <= BYTES);
        // SAFETY: inside the mapping by the line above, and nobody writes now.
        let bytes = unsafe { std::slice::from_raw_parts(self.0, n * 4) };
        bytes.as_chunks::<4>().0.to_vec()
    }
}

impl Drop for Bare {
    fn drop(&mut self) {
        // SAFETY: the mapping `of` made.
        unsafe { libc::munmap(self.0.cast(), BYTES) };
    }
}

#[derive(Debug, Clone)]
struct Drawing {
    size: (u32, u32),
    /// Parts by where they start and end, as shares of the picture, with the value they are filled from.
    parts: Vec<(prop::sample::Index, prop::sample::Index, prop::sample::Index, prop::sample::Index, u8)>,
    spare: usize,
}

fn drawing() -> impl Strategy<Value = Drawing> {
    let i = any::<prop::sample::Index>;
    let parts = prop::collection::vec((i(), i(), i(), i(), any::<u8>()), 1..6);
    ((1u32..40, 1u32..40), parts, 0usize..3).prop_map(|(size, parts, spare)| Drawing { size, parts, spare })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn a_frame_is_read_in_its_turn_and_in_the_memory_only(steps in steps()) {
        let (mut turns, mut unread, mut size) = (Turns::default(), false, (0, 0));
        let mut asked = Vec::new();
        for step in steps {
            let f = match step {
                Step::Took => {
                    turns.took();
                    unread = false;
                    continue;
                }
                Step::Asks(w, h, quarters) => {
                    turns.asked(Size { w, h, scale: quarters as f64 / 4. });
                    asked.push((w, h, quarters));
                    continue;
                }
                Step::Says(f) => f,
                Step::Again(changed) => Frame { w: size.0, h: size.1, changed, input: 0 },
            };
            let right = if unread {
                Err(Bad::Early)
            } else if !all_in(&f, 4320) {
                Err(Bad::Size)
            } else if !was_asked(&f, &asked) {
                Err(Bad::Big)
            } else if (f.w, f.h) != size && f.changed != whole(f.w, f.h) {
                Err(Bad::Part)
            } else {
                Ok(())
            };
            prop_assert_eq!(turns.frame(&f), right, "{:?}", f);
            if right.is_ok() {
                (unread, size) = (true, (f.w, f.h));
            }
            prop_assert_eq!(turns.free(), !unread);
        }
    }

    #[test]
    fn the_app_sees_the_pixels_the_page_drew_and_no_others(d in drawing()) {
        let app = Memory::create().unwrap();
        let mut page = Memory::open(app.as_fd().try_clone_to_owned().unwrap()).unwrap();
        let bare = Bare::of(&app);
        let (w, h) = d.size;
        // What the page drew, what the app has put together from what it read, both by plain index.
        let (mut drew, mut sees) = (vec![[0u8; 4]; (w * h) as usize], vec![[0u8; 4]; (w * h) as usize]);
        let mut turns = Turns::default();
        turns.asked(Size { w, h, scale: 1. });
        for (n, (x0, y0, x1, y1, from)) in d.parts.iter().enumerate() {
            let part = |a: &prop::sample::Index, b: &prop::sample::Index, n: u32| {
                let (a, b) = (a.index(n as usize) as u32, b.index(n as usize) as u32);
                (a.min(b), a.abs_diff(b) + 1)
            };
            let ((x, cw), (y, ch)) = (part(x0, x1, w), part(y0, y1, h));
            let changed = if n == 0 { whole(w, h) } else { Rect { x, y, w: cw, h: ch } };
            let f = Frame { w, h, changed, input: 0 };
            let row = changed.w as usize * 4 + d.spare * 4;
            let mut pixels = vec![0xEEu8; row * changed.h as usize];
            for py in 0..changed.h {
                for px in 0..changed.w {
                    let value = [*from, px as u8, py as u8, n as u8];
                    let at = py as usize * row + px as usize * 4;
                    pixels[at..at + 4].copy_from_slice(&value);
                    drew[((changed.y + py) * w + changed.x + px) as usize] = value;
                }
            }
            prop_assert!(page.put(&f, &pixels, row));
            prop_assert_eq!(&bare.pixels(drew.len()), &drew);
            prop_assert_eq!(turns.frame(&f), Ok(()));
            let read = app.changed(&f).unwrap();
            for py in 0..changed.h {
                for px in 0..changed.w {
                    let at = ((py * w + px) * 4) as usize;
                    sees[((changed.y + py) * w + changed.x + px) as usize] = read[at..at + 4].try_into().unwrap();
                }
            }
            // The last pixel read is the last one changed: not a byte past it.
            prop_assert_eq!(read.len(), (((changed.h - 1) * w + changed.w) * 4) as usize);
            turns.took();
            prop_assert_eq!(&sees, &drew);
        }
    }

    #[test]
    fn a_frame_outside_the_memory_gives_no_pixels(f in frame()) {
        let app = memory();
        prop_assert_eq!(app.changed(&f).is_some(), all_in(&f, 4320));
    }

    #[test]
    fn a_line_is_a_message_whole_or_the_end(bytes in prop::collection::vec(any::<u8>(), 0..200), n in any::<u64>()) {
        let said = Asked::Move { n, x: 1.5, y: -2., mods: 4 };
        let mut sent = line(&said).into_bytes();
        let length = sent.len();
        sent.extend(&bytes);
        let mut from = sent.as_slice();
        prop_assert_eq!(next_line::<Asked>(&mut from), Ok(Some((said, length))));
        let right = match bytes.iter().position(|b| *b == b'\n') {
            None => Ok(None),
            Some(end) => serde_json::from_slice::<Said>(&bytes[..end]).map(|said| Some((said, end + 1))).map_err(drop),
        };
        prop_assert_eq!(next_line::<Said>(&mut from).map_err(drop), right);
    }

    #[test]
    fn a_page_of_any_size_fits_at_the_scale_it_is_given(w in 1u32..20_000, h in 1u32..20_000, scale in 0.5f64..4.) {
        let fits = fitting(w, h, scale);
        let side = |n: u32| (n as f64 * fits).ceil() as u32;
        prop_assert!(fits > 0. && fits <= scale);
        let f = Frame { w: side(w), h: side(h), changed: whole(side(w), side(h)), input: 0 };
        prop_assert!(all_in(&f, 4320), "{w}x{h} at {fits} is {}x{}", f.w, f.h);
        // No less than is needed: a page that fits as it is stays sharp.
        let asked = [w, h].map(|n| n as f64 * scale);
        if asked.iter().all(|n| *n <= 8000.) && asked[0] * asked[1] <= 8000. * 4300. {
            prop_assert_eq!(fits, scale);
        }
    }
}

fn memory() -> &'static Memory {
    static ONE: std::sync::OnceLock<Memory> = std::sync::OnceLock::new();
    ONE.get_or_init(|| Memory::create().unwrap())
}

#[test]
fn the_program_cannot_take_the_memory_from_under_the_app() {
    let app = Memory::create().unwrap();
    let theirs = app.as_fd().try_clone_to_owned().unwrap();
    for size in [0, 4096, BYTES as i64 - 1, BYTES as i64 + 1] {
        // SAFETY: a descriptor of ours, and a size.
        assert_eq!(unsafe { libc::ftruncate(theirs.as_raw_fd(), size) }, -1, "{size}");
    }
    let none = libc::F_SEAL_WRITE | libc::F_SEAL_FUTURE_WRITE;
    // SAFETY: as above. No more seals either: they would end the app's own use of it.
    assert_eq!(unsafe { libc::fcntl(theirs.as_raw_fd(), libc::F_ADD_SEALS, none) }, -1);
    let small = std::fs::File::from(theirs);
    assert_eq!(small.metadata().unwrap().len(), BYTES as u64);
}

#[test]
fn a_line_with_no_end_is_given_up_on() {
    let mut endless = std::io::BufReader::new(std::io::repeat(b' '));
    assert!(next_line::<Said>(&mut endless).is_err());
    let longest = format!("\"{}\"\n", "a".repeat(LONGEST as usize - 3));
    let (text, read) = next_line::<String>(&mut longest.as_bytes()).unwrap().unwrap();
    assert_eq!((text.len() as u64, read as u64), (LONGEST - 3, LONGEST));
}

#[test]
fn the_law_can_fail() {
    let full = Frame { w: 8192, h: 4320, changed: whole(8192, 4320), input: 0 };
    let mut turns = Turns::default();
    assert_eq!(turns.frame(&full), Err(Bad::Big));
    turns.asked(Size { w: 4096, h: 2160, scale: 2. });
    assert_eq!(turns.frame(&full), Ok(()));
    assert!(all_in(&full, 4320) && !all_in(&full, 4319));
}
