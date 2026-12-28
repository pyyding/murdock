//! Decoded pictures. gpui keeps each picture it ever drew, decoded, and its texture beside it: a screenshot is a
//! hundred kilobytes in its file and nine megabytes in each of the two. Here they get a limit, and the one longest
//! unseen goes first. One that is on the screen never goes, nor a small one while there is a large one to go: every face
//! on the list would be drawn anew after a few screenshots, to win next to nothing.
//!
//! On the screen is what a scroll or a crop leaves of the page, and as much again on each side of it. The pictures of a
//! page beyond that are read ahead as long as there is room, and are the last to go.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, Element, GlobalElementId, Img, ImgResourceLoader, InspectorElementId,
    IntoElement, LayoutId, Pixels, Refineable, Resource, Style, StyleRefinement, Styled, StyledImage, Window,
};

/// Decoded bytes, and as many again in textures: some seven screenshots of a large window.
const MOST: usize = 64 << 20;
/// A face or a logo is under this.
const SMALL: usize = 1 << 20;
/// What one is taken for until it is decoded: a large screenshot of a phone.
const UNREAD: usize = 14 << 20;

struct Shown {
    most: usize,
    small: usize,
    frame: u64,
    pictures: HashMap<Arc<Path>, Seen>,
}

#[derive(Default)]
struct Seen {
    /// The last frame it was on the screen, and the last its page was.
    near: u64,
    laid: u64,
    held: bool,
    weight: Option<usize>,
}

thread_local! {
    static SHOWN: RefCell<Shown> =
        RefCell::new(Shown { most: MOST, small: SMALL, frame: 1, pictures: HashMap::new() });
}

/// The picture in a file. Its size is its style's to say, as it may not be read yet.
pub fn img(file: impl Into<Arc<Path>>) -> Picture {
    let file = file.into();
    Picture { img: Some(gpui::img(file.clone())), style: StyleRefinement::default(), file }
}

pub struct Picture {
    file: Arc<Path>,
    style: StyleRefinement,
    /// Until it is drawn.
    img: Option<Img>,
}

impl Styled for Picture {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl StyledImage for Picture {
    fn image_style(&mut self) -> &mut gpui::ImageStyle {
        self.img.as_mut().expect("it is styled before it is drawn").image_style()
    }
}

impl Element for Picture {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.refine(&self.style);
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let mask = window.content_mask().bounds;
        let mut around = mask;
        around.origin.x -= mask.size.width;
        around.origin.y -= mask.size.height;
        around.size = mask.size.map(|side| side * 3.);
        let near = around.intersects(&bounds);
        let drawn = near && !bounds.is_empty() && mask.intersects(&bounds);
        if SHOWN.with_borrow_mut(|shown| shown.wants(&self.file, near)) && !drawn {
            window.use_asset::<ImgResourceLoader>(&Resource::Path(self.file.clone()), cx);
        }
        if !drawn {
            return None;
        }
        let mut img = self.img.take()?;
        *img.style() = std::mem::take(&mut self.style);
        // Said, it is not the picture's own, by which a tall one would grow out of its place.
        img.style().aspect_ratio = Some(bounds.size.width / bounds.size.height);
        let mut img =
            img.relative().inset_0().m_0().w(bounds.size.width).h(bounds.size.height).into_any_element();
        let laid = img.layout_as_root(bounds.size.map(Into::into), window, cx);
        debug_assert!((laid.height - bounds.size.height).abs() < gpui::px(1.), "{laid:?} in {bounds:?}");
        img.prepaint_at(bounds.origin, window, cx);
        Some(img)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        img: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(img) = img {
            img.paint(window, cx);
        }
    }
}

/// As a frame begins: what the last one drew is what is on the screen.
pub fn begin(window: &mut Window, cx: &mut App) {
    let gone = SHOWN.with_borrow_mut(|shown| {
        for (file, seen) in shown.pictures.iter_mut().filter(|(_, seen)| seen.held && seen.weight.is_none()) {
            seen.weight = weight(file, cx);
        }
        let gone = shown.past();
        shown.frame += 1;
        gone
    });
    for file in gone {
        let source = Resource::Path(file);
        let picture = cx.fetch_asset::<ImgResourceLoader>(&source);
        cx.remove_asset::<ImgResourceLoader>(&source);
        if let Some(Ok(picture)) = picture {
            cx.drop_image(picture, Some(window));
        }
    }
}

fn weight(file: &Arc<Path>, cx: &mut App) -> Option<usize> {
    let picture = cx.fetch_asset::<ImgResourceLoader>(&Resource::Path(file.clone()))?;
    let bytes =
        |p: Arc<gpui::RenderImage>| (0..p.frame_count()).filter_map(|n| p.as_bytes(n)).map(<[u8]>::len).sum();
    Some(picture.map_or(0, bytes))
}

impl Shown {
    /// Whether to have it: it is on the screen, is there already, or there is room beside what the page has.
    fn wants(&mut self, file: &Arc<Path>, near: bool) -> bool {
        let frame = self.frame;
        let known = self.pictures.get(file);
        let have = known.is_some_and(|seen| seen.held);
        let room = || {
            let page = self.pictures.values().filter(|seen| seen.held && seen.laid + 1 >= frame);
            let page: usize = page.map(|seen| seen.weight.unwrap_or(UNREAD)).sum();
            page + known.and_then(|seen| seen.weight).unwrap_or(UNREAD) <= self.most
        };
        let held = near || have || room();
        let seen = self.pictures.entry(file.clone()).or_default();
        seen.laid = frame;
        seen.held = held;
        if near {
            seen.near = frame;
        }
        held
    }

    /// What has to go for the rest to be within the limit.
    fn past(&mut self) -> Vec<Arc<Path>> {
        let mut held: usize =
            self.pictures.values().filter(|seen| seen.held).filter_map(|seen| seen.weight).sum();
        if held <= self.most {
            return Vec::new();
        }
        let unseen = |(file, seen): (&Arc<Path>, &Seen)| {
            let weight = seen.weight.filter(|w| *w > 0 && seen.held && seen.near < self.frame)?;
            // This page's go last, however small the others are: it reads ahead by its own alone, and would read
            // again and again what went for the sake of another's.
            Some((seen.laid == self.frame, weight < self.small, seen.laid, seen.near, weight, file.clone()))
        };
        let mut unseen: Vec<_> = self.pictures.iter().filter_map(unseen).collect();
        unseen.sort_unstable();
        let mut gone = Vec::new();
        for (.., weight, file) in unseen {
            if held <= self.most {
                break;
            }
            held -= weight;
            if let Some(seen) = self.pictures.get_mut(&file) {
                seen.held = false;
            }
            gone.push(file);
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, IntoElement, Render, TestAppContext, div, prelude::*, px};

    const ONE: usize = 100 * 100 * 4;

    fn within(most: usize) {
        SHOWN.set(Shown { most, small: ONE / 2, frame: 1, pictures: HashMap::new() });
    }

    struct Page(Vec<Arc<Path>>);

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            begin(window, cx);
            div().size_full().children(self.0.iter().map(|file| img(file.clone()).size(px(50.))))
        }
    }

    #[gpui::test]
    fn pictures_stay_within_their_limit_and_the_one_longest_unseen_goes_first(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<Arc<Path>> = (0..7)
            .map(|n| {
                let file = dir.path().join(format!("{n}.png"));
                let side = if n == 6 { 20 } else { 100 };
                image::RgbaImage::from_pixel(side, side, image::Rgba([n, 0, 0, 255])).save(&file).unwrap();
                Arc::from(file)
            })
            .collect();
        within(2 * ONE);
        let (page, cx) = cx.add_window_view(|_, _| Page(Vec::new()));
        let mut held_after = |shown: &[usize]| {
            // One frame asks for them, one draws them, and one lets go of what was too much.
            for _ in 0..3 {
                page.update(cx, |page, cx| {
                    page.0 = shown.iter().map(|n| files[*n].clone()).collect();
                    cx.notify();
                });
                cx.run_until_parked();
            }
            let held = |n: &usize| {
                cx.read(|cx| cx.has_asset::<ImgResourceLoader>(&Resource::Path(files[*n].clone())))
            };
            (0..files.len()).filter(held).collect::<Vec<_>>()
        };
        assert_eq!(held_after(&[0]), [0]);
        assert_eq!(held_after(&[1]), [0, 1]);
        assert_eq!(held_after(&[2]), [1, 2], "the first was longest unseen");
        assert_eq!(held_after(&[1]), [1, 2], "one within the limit is still there to go back to");
        assert_eq!(held_after(&[3]), [1, 3]);
        assert_eq!(held_after(&[3, 4, 5]), [3, 4, 5], "what is on the screen stays, however much it is");
        assert_eq!(held_after(&[6]), [5, 6], "a face counts too");
        assert_eq!(held_after(&[1]), [1, 6], "and stays while there is a screenshot to go");
    }

    #[gpui::test]
    fn pictures_that_are_scrolled_away_are_not_on_the_screen(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<Arc<Path>> = (0..7)
            .map(|n| {
                let file = dir.path().join(format!("{n}.png"));
                // As tall as a phone's: it is drawn within its place.
                image::RgbaImage::from_pixel(50, 200, image::Rgba([n, 0, 0, 255])).save(&file).unwrap();
                Arc::from(file)
            })
            .collect();
        within(2 * ONE);
        let shown = files.clone();
        let (page, cx) =
            cx.add_window_view(|_, _| Scrolled { files: shown, scrolled: 0., frames: 0, side: 50. });
        let mut held_at = |scrolled: f32| {
            for _ in 0..5 {
                page.update(cx, |page, cx| {
                    page.scrolled = scrolled;
                    cx.notify();
                });
                cx.run_until_parked();
            }
            let held = |n: &usize| {
                cx.read(|cx| cx.has_asset::<ImgResourceLoader>(&Resource::Path(files[*n].clone())))
            };
            (0..files.len()).filter(held).collect::<Vec<_>>()
        };
        assert_eq!(held_at(0.), [0, 1], "the one in the box and the next");
        assert_eq!(held_at(150.), [2, 3, 4], "with one on each side, however much they are");
        assert_eq!(held_at(300.), [5, 6]);
        // With room for all of the page it is read ahead, and nothing is let go to be read again.
        within(6 * UNREAD);
        assert_eq!(held_at(0.), [0, 1, 2, 3, 4, 5, 6]);
        let frames = page.update(cx, |page, _| page.frames);
        cx.run_until_parked();
        assert_eq!(page.update(cx, |page, _| page.frames), frames);
    }

    /// A page of pictures `side` high, in a box of 50.
    struct Scrolled {
        files: Vec<Arc<Path>>,
        scrolled: f32,
        frames: usize,
        side: f32,
    }
    impl Render for Scrolled {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            begin(window, cx);
            self.frames += 1;
            let side = self.side;
            let pictures = self.files.iter().map(|file| img(file.clone()).size(px(side)).flex_shrink_0());
            div()
                .size(px(50.))
                .overflow_hidden()
                .child(div().relative().top(px(-self.scrolled)).flex().flex_col().children(pictures))
        }
    }
    fn made(dir: &Path, name: &str, side: u32) -> Arc<Path> {
        let file = dir.join(format!("{name}.png"));
        image::RgbaImage::from_pixel(side, side, image::Rgba([9, 0, 0, 255])).save(&file).unwrap();
        Arc::from(file)
    }

    /// Faces of the list are held; then a page whose pictures alone fit the limit, but not beside the faces.
    #[gpui::test]
    fn a_page_at_rest_draws_no_more(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let faces: Vec<_> = (0..3).map(|n| made(dir.path(), &format!("face{n}"), 40)).collect();
        let shots: Vec<_> = (0..4).map(|n| made(dir.path(), &format!("shot{n}"), 100)).collect();
        // Four shots fill the limit but for 1,000 bytes; the faces are 6,400 each.
        within(4 * ONE + 1000);
        // What is unread is taken for 14 MB: they are known from an earlier look at each.
        let (page, cx) =
            cx.add_window_view(|_, _| Scrolled { files: faces, scrolled: 0., frames: 0, side: 50. });
        cx.run_until_parked();
        for shot in &shots {
            for _ in 0..3 {
                let shot = shot.clone();
                page.update(cx, |p, cx| {
                    p.files = vec![shot];
                    cx.notify();
                });
                cx.run_until_parked();
            }
        }
        let before = page.update(cx, |p, cx| {
            p.files = shots;
            cx.notify();
            p.frames
        });
        for _ in 0..4000 {
            if !cx.executor().tick() {
                break;
            }
        }
        let after = page.update(cx, |p, _| p.frames);
        assert!(after - before < 12, "it goes on for ever: {} frames", after - before);
    }

    /// Any pages after one another, any limit, broken and missing files among them: each comes to rest, with nothing on
    /// the screen left empty.
    #[gpui::test]
    fn any_page_comes_to_rest(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let mut all: Vec<_> =
            (0..24).map(|n| made(dir.path(), &format!("r{n}"), [20, 40, 69, 72, 100, 140][n % 6])).collect();
        let broken = dir.path().join("broken.png");
        std::fs::write(&broken, "no picture").unwrap();
        all.push(Arc::from(broken));
        all.push(Arc::from(dir.path().join("missing.png")));
        let (page, cx) =
            cx.add_window_view(|_, _| Scrolled { files: vec![], scrolled: 0., frames: 0, side: 50. });
        let mut seed = 7u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let (mut loops, mut empty) = (0, 0);
        for _ in 0..40 {
            within(ONE + next(8 * ONE));
            for _ in 0..10 {
                let files: Vec<_> = (0..1 + next(9)).map(|_| all[next(all.len())].clone()).collect();
                let at = next(files.len()) as f32 * 50.;
                let shown = files.clone();
                let before = page.update(cx, |p, cx| {
                    p.files = shown;
                    p.scrolled = at;
                    cx.notify();
                    p.frames
                });
                for _ in 0..3000 {
                    if !cx.executor().tick() {
                        break;
                    }
                }
                if page.update(cx, |p, _| p.frames) - before > 60 {
                    loops += 1;
                }
                let source = Resource::Path(files[(at / 50.) as usize].clone());
                match cx.update(|_, cx| cx.fetch_asset::<ImgResourceLoader>(&source)) {
                    Some(Ok(got)) => {
                        if !cx.update(|w, _| w.has_image_atlas_entry(&got)) {
                            empty += 1
                        }
                    }
                    Some(Err(_)) => {}
                    None => empty += 1,
                }
            }
        }
        assert_eq!((loops, empty), (0, 0));
    }

    /// Over the counts alone, so any sizes will do: pages after one another, some with a picture larger than the limit or
    /// with more than the limit of their own, their pictures decoded in any order. A page's own go only as one of them turns
    /// out larger than it was taken for, which each does once, and then each is read again once at the most. After that
    /// nothing is read, however often the page is drawn.
    #[test]
    fn a_page_reads_its_pictures_a_bounded_number_of_times() {
        for seed in 1..=4000u64 {
            let mut state = seed;
            let mut next = |n: usize| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (state >> 33) as usize % n
            };
            let most = (1 + next(80)) << 20;
            let mut shown = Shown { most, small: SMALL, frame: 1, pictures: HashMap::new() };
            let all: Vec<(Arc<Path>, usize)> = (0..14)
                .map(|n| {
                    let weight = match next(4) {
                        0 => next(SMALL),
                        1 => next(100 << 20),
                        _ => next(20 << 20),
                    };
                    (Arc::from(Path::new(&n.to_string())), weight)
                })
                .collect();
            let mut decoding = Vec::new();
            for _ in 0..1 + next(5) {
                let page: Vec<_> = (0..1 + next(12)).map(|_| (next(all.len()), next(3) == 0)).collect();
                let mut reads = 0;
                // Gone on before all is decoded, now and then.
                let stays = if next(3) == 0 { next(6) } else { usize::MAX };
                let mut draw = |shown: &mut Shown, decoding: &mut Vec<usize>| {
                    let gone = shown.past();
                    decoding.retain(|n| !gone.contains(&all[*n].0));
                    shown.frame += 1;
                    for (n, near) in &page {
                        let held = shown.pictures.get(&all[*n].0).is_some_and(|seen| seen.held);
                        if shown.wants(&all[*n].0, *near) && !held {
                            reads += 1;
                            decoding.push(*n);
                        }
                    }
                    reads
                };
                draw(&mut shown, &mut decoding);
                let mut drawn = 0;
                while !decoding.is_empty() && drawn < stays {
                    let n = decoding.swap_remove(next(decoding.len()));
                    shown.pictures.get_mut(&all[n].0).unwrap().weight = Some(all[n].1);
                    let reads = draw(&mut shown, &mut decoding);
                    drawn += 1;
                    let most = page.len() * (page.len() + 1);
                    assert!(
                        reads <= most && drawn <= most + all.len(),
                        "seed {seed}: {reads} reads of {page:?}"
                    );
                }
                if !decoding.is_empty() {
                    continue;
                }
                let reads = draw(&mut shown, &mut decoding);
                for _ in 0..5 {
                    assert_eq!(draw(&mut shown, &mut decoding), reads, "seed {seed}: at rest it reads on");
                }
                assert!(page.iter().all(|(n, near)| !near || shown.pictures[&all[*n].0].held), "seed {seed}");
            }
        }
    }
}
