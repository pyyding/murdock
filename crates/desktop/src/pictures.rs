//! Decoded pictures. gpui keeps each picture it ever drew, decoded, and its texture beside it: a screenshot is a
//! hundred kilobytes in its file and nine megabytes in each of the two. Here they get a limit, and the one longest
//! unseen goes first. One that is on the screen never goes, nor a small one while there is a large one to go: every face
//! on the list would be drawn anew after a few screenshots, to win next to nothing.
//!
//! On the screen is what a scroll or a crop leaves of the page, and as much again on each side of it. The pictures of a
//! page beyond that are read ahead as long as there is room, and are the last to go.
//!
//! One that moves plays while it is seen (`reel`): on the screen, under no dialog, in the window in front. One timer
//! asks for the frame in which the next of them is due, and with none seen there is no timer.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::reel::{self, Opened, Reel};
use gpui::{
    AnyElement, App, Asset, Bounds, Element, EntityId, GlobalElementId, ImageCacheError, ImageSource, Img,
    ImgResourceLoader, InspectorElementId, IntoElement, LayoutId, Pixels, Refineable, RenderImage, Resource,
    Style, StyleRefinement, Styled, StyledImage, Task, Window,
};
use murdock_kit::dialog;

/// Decoded bytes, and as many again in textures: some seven screenshots of a large window.
const MOST: usize = 64 << 20;
/// A face or a logo is under this.
const SMALL: usize = 1 << 20;
/// What one is taken for until it is decoded: a large screenshot of a phone.
const UNREAD: usize = 14 << 20;
/// What those that play may take together: one of 4K, or some 25 of an ordinary size.
const PLAYING: usize = 288 << 20;
/// One not seen for this long begins anew.
const FORGOTTEN: Duration = Duration::from_secs(10);
/// How soon a frame that was due and not unpacked is looked for again.
const SOON: Duration = Duration::from_millis(8);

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

#[derive(Default)]
struct Playing {
    reels: HashMap<Arc<Path>, Runs>,
    /// Those that move in the frame being drawn, and how many dialogs were drawn before each.
    drawn: Vec<(Arc<Path>, usize)>,
    /// Pressed, where nothing moves by itself.
    asked: HashSet<Arc<Path>>,
    /// Asks for the next frame.
    next: Option<Task<()>>,
    /// Somebody waits for `FORGOTTEN` to be over.
    forgets: bool,
}

struct Runs {
    reel: Reel,
    weight: usize,
    /// It plays in the frame drawn last.
    seen: bool,
    /// It is in that frame, if only standing under a dialog.
    drawn: bool,
    /// Since when it is not.
    left: Instant,
}

thread_local! {
    static MOVING: RefCell<Playing> = RefCell::default();
}

/// A picture as it is read. gpui's own reader unpacks every frame of one that moves before it shows the first.
enum Read {}

impl Asset for Read {
    type Source = Arc<Path>;
    type Output = Result<Opened, ImageCacheError>;

    fn load(file: Arc<Path>, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let others = ImgResourceLoader::load(Resource::Path(file.clone()), cx);
        async move {
            match reel::open(&file) {
                Ok(Some(opened)) => Ok(opened),
                Ok(None) => others.await.map(|still| Opened { still, moves: None }),
                Err(e) => {
                    tracing::warn!(target: "murdock::ui", "picture {}: {e:#}", file.display());
                    Err(e.into())
                }
            }
        }
    }
}

/// The picture in a file. Its size is its style's to say, as it may not be read yet.
pub fn img(file: impl Into<Arc<Path>>) -> Picture {
    picture(file.into(), true)
}

/// The same without its movement: a face, or a small picture that leads to the large one.
pub fn still(file: impl Into<Arc<Path>>) -> Picture {
    picture(file.into(), false)
}

fn picture(file: Arc<Path>, moves: bool) -> Picture {
    let of = file.clone();
    let source = ImageSource::Custom(Arc::new(move |window, cx| {
        let read = window.use_asset::<Read>(&of, cx)?;
        let frame = || MOVING.with_borrow(|m| m.reels.get(&of)?.reel.shown().cloned()).filter(|_| moves);
        Some(read.map(|opened| frame().unwrap_or(opened.still)))
    }));
    Picture { img: Some(gpui::img(source)), style: StyleRefinement::default(), file, moves }
}

pub struct Picture {
    file: Arc<Path>,
    moves: bool,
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
            window.use_asset::<Read>(&self.file, cx);
        }
        if !drawn {
            return None;
        }
        if self.moves {
            seen(&self.file, window, cx);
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

/// `file` is drawn, on the screen. Once all of the frame is, those that move play on.
fn seen(file: &Arc<Path>, window: &mut Window, cx: &mut App) {
    let Some(Ok(Opened { moves: Some(_), .. })) = cx.fetch_asset::<Read>(file) else { return };
    let first = MOVING.with_borrow_mut(|m| {
        m.drawn.push((file.clone(), dialog::drawn()));
        m.drawn.len() == 1
    });
    if first {
        let view = window.current_view();
        window.defer(cx, move |window, cx| play_on(view, window, cx));
    }
}

fn play_on(view: EntityId, window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    let in_front = window.is_window_active() && window.is_visible();
    let mut drawn = MOVING.with_borrow_mut(|m| std::mem::take(&mut m.drawn));
    MOVING.with_borrow_mut(|m| {
        for (file, _) in &drawn {
            if let Some(runs) = m.reels.get_mut(file) {
                runs.drawn = true;
            }
        }
    });
    drawn.retain(|(_, under)| in_front && *under == dialog::drawn());
    let mut plays: Vec<(Arc<Path>, reel::Moves)> = Vec::new();
    for (file, _) in drawn {
        let Some(Ok(Opened { moves: Some(moves), .. })) = cx.fetch_asset::<Read>(&file) else { continue };
        let still = cx.reduce_motion() && !MOVING.with_borrow(|m| m.asked.contains(&file));
        if !still && !reel::too_large(moves) {
            plays.push((file, moves));
        }
    }
    let gone = MOVING.with_borrow_mut(|m| m.play(&plays, now));
    gone.into_iter().for_each(|image| cx.drop_image(image, Some(window)));
    let due = |now| MOVING.with_borrow(|m| m.seen().filter_map(|runs| runs.reel.due(now)).min());
    if due(now).is_none() {
        return;
    }
    let next = window.spawn(cx, async move |cx| {
        loop {
            let now = cx.background_executor().now();
            if MOVING.with_borrow_mut(|m| m.reels.values_mut().any(|r| r.seen && r.reel.ready(now))) {
                let _ = cx.update(|_, cx| cx.notify(view));
                return;
            }
            let Some(due) = due(now) else { return };
            cx.background_executor().timer(due.saturating_duration_since(now).max(SOON)).await;
        }
    });
    MOVING.with_borrow_mut(|m| m.next = Some(next));
}

impl Playing {
    fn seen(&self) -> impl Iterator<Item = &Runs> {
        self.reels.values().filter(|runs| runs.seen)
    }

    fn weight(&self) -> usize {
        self.reels.values().map(|runs| runs.weight).sum()
    }

    /// These are seen: each plays on, or begins if there is room. The frames of those that went for it.
    fn play(&mut self, files: &[(Arc<Path>, reel::Moves)], now: Instant) -> Vec<Arc<RenderImage>> {
        // First those that play: none of them makes room for another.
        for (file, _) in files {
            if let Some(runs) = self.reels.get_mut(file) {
                (runs.seen, runs.drawn) = (true, true);
            }
        }
        let mut gone = Vec::new();
        for (file, moves) in files {
            let weight = reel::weight(*moves);
            if self.reels.contains_key(file) {
                continue;
            }
            gone.extend(self.make_room(weight));
            if self.weight() + weight <= PLAYING {
                let reel = Reel::start(file, *moves);
                self.reels.insert(file.clone(), Runs { reel, weight, seen: true, drawn: true, left: now });
            }
        }
        gone
    }

    /// Ends those longest unseen until there is room for `more`, and gives back the frames they showed.
    fn make_room(&mut self, more: usize) -> Vec<Arc<RenderImage>> {
        let mut gone = Vec::new();
        while self.weight() + more > PLAYING {
            let unseen = self.reels.iter().filter(|(_, runs)| !runs.drawn).min_by_key(|(_, runs)| runs.left);
            let Some(file) = unseen.map(|(file, _)| file.clone()) else { break };
            gone.extend(self.end(&file));
        }
        gone
    }

    fn end(&mut self, file: &Arc<Path>) -> Option<Arc<RenderImage>> {
        self.asked.remove(file);
        self.reels.remove(file)?.reel.into_shown()
    }

    /// As a frame begins: what was seen in the last one goes on. The frames that no longer show.
    fn step(&mut self, now: Instant) -> Vec<Arc<RenderImage>> {
        self.next = None;
        self.drawn.clear();
        let step = |runs: &mut Runs| {
            if std::mem::take(&mut runs.drawn) {
                runs.left = now;
            }
            std::mem::take(&mut runs.seen).then(|| runs.reel.step(now)).flatten()
        };
        self.reels.values_mut().filter_map(step).collect()
    }

    /// Ends what was not drawn for `FORGOTTEN`. The frames it showed, and when the next is to end.
    fn forget(&mut self, now: Instant) -> (Vec<Arc<RenderImage>>, Option<Instant>) {
        let gone = |runs: &Runs| (!runs.drawn).then(|| runs.left + FORGOTTEN);
        let over = self.reels.iter().filter(|(_, runs)| gone(runs).is_some_and(|at| at <= now));
        let over: Vec<_> = over.map(|(file, _)| file.clone()).collect();
        let frames = over.iter().filter_map(|file| self.end(file)).collect();
        (frames, self.reels.values().filter_map(gone).min())
    }
}

/// Once a frame is drawn: whatever is not in it ends after a while, whether or not another is ever drawn.
fn forget_the_unseen(window: &mut Window, cx: &mut App) {
    if MOVING.with_borrow(|m| m.forgets || m.reels.values().all(|runs| runs.drawn)) {
        return;
    }
    MOVING.with_borrow_mut(|m| m.forgets = true);
    let waits = window.spawn(cx, async move |cx| {
        loop {
            let now = cx.background_executor().now();
            let (gone, next) = MOVING.with_borrow_mut(|m| m.forget(now));
            let _ = cx.update(|window, cx| {
                gone.into_iter().for_each(|image| cx.drop_image(image, Some(window)));
            });
            let Some(next) = next else { break };
            cx.background_executor().timer(next.saturating_duration_since(now)).await;
        }
        MOVING.with_borrow_mut(|m| m.forgets = false);
    });
    waits.detach();
}

/// What a press on a picture does before what else it is for.
#[derive(Debug, PartialEq, Eq)]
pub enum Press {
    Opens,
    /// It stood still, as nothing here moves by itself, and plays now.
    Plays,
    /// It moves, and is too large to do so here.
    TooLarge,
}

/// What a press would do.
pub fn hears(file: &Path, cx: &mut App) -> Press {
    match moves(file, cx) {
        Some(moves) if reel::too_large(moves) => Press::TooLarge,
        Some(_) if cx.reduce_motion() && !MOVING.with_borrow(|m| m.asked.contains(file)) => Press::Plays,
        _ => Press::Opens,
    }
}

pub fn pressed(file: &Path, cx: &mut App) -> Press {
    let press = hears(file, cx);
    if press == Press::Plays {
        plays(file);
    }
    press
}

/// It was asked for: it plays where nothing moves by itself, too.
pub fn plays(file: &Path) {
    MOVING.with_borrow_mut(|m| m.asked.insert(Arc::from(file)));
}

fn moves(file: &Path, cx: &mut App) -> Option<reel::Moves> {
    // One that is not here is not read for this.
    SHOWN.with_borrow(|shown| shown.pictures.get(file).filter(|seen| seen.held).map(|_| ()))?;
    cx.fetch_asset::<Read>(&Arc::from(file))?.ok()?.moves
}

/// As a frame begins: what the last one drew is what is on the screen.
pub fn begin(window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    for image in MOVING.with_borrow_mut(|m| m.step(now)) {
        cx.drop_image(image, Some(window));
    }
    if MOVING.with_borrow(|m| !m.reels.is_empty()) {
        window.defer(cx, forget_the_unseen);
    }
    let gone = SHOWN.with_borrow_mut(|shown| {
        for (file, seen) in shown.pictures.iter_mut().filter(|(_, seen)| seen.held && seen.weight.is_none()) {
            seen.weight = weight(file, cx);
        }
        let gone = shown.past();
        shown.frame += 1;
        gone
    });
    for file in gone {
        let picture = cx.fetch_asset::<Read>(&file);
        cx.remove_asset::<Read>(&file);
        if let Some(Ok(picture)) = picture {
            cx.drop_image(picture.still, Some(window));
        }
    }
}

fn weight(file: &Arc<Path>, cx: &mut App) -> Option<usize> {
    let picture = cx.fetch_asset::<Read>(file)?;
    Some(picture.ok().and_then(|p| p.still.as_bytes(0).map(<[u8]>::len)).unwrap_or(0))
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
            let held = |n: &usize| cx.read(|cx| cx.has_asset::<Read>(&files[*n]));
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
            let held = |n: &usize| cx.read(|cx| cx.has_asset::<Read>(&files[*n]));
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
                let source = files[(at / 50.) as usize].clone();
                match cx.update(|_, cx| cx.fetch_asset::<Read>(&source)) {
                    Some(Ok(got)) => {
                        if !cx.update(|w, _| w.has_image_atlas_entry(&got.still)) {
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

    /// A GIF 100 wide in a box of 50, which may be scrolled past it, under a dialog or not.
    struct Film {
        file: Arc<Path>,
        scrolled: f32,
        dialog: bool,
        frames: usize,
        dialogs: dialog::Dialogs<usize, usize>,
    }
    impl Render for Film {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            begin(window, cx);
            self.frames += 1;
            let card = dialog::Dialog::new(1, gpui::black(), div().size(px(9.)), div).still();
            self.dialogs.frame(self.dialog.then_some(0).into_iter().collect(), 0);
            let card = self.dialogs.draws(cx)(0, self.dialog.then_some(card));
            let picture = img(self.file.clone()).size(px(50.)).flex_shrink_0();
            let page = div().relative().top(px(-self.scrolled)).child(picture);
            div().size(px(50.)).overflow_hidden().child(page).children(card)
        }
    }

    struct Watched<'a> {
        film: gpui::Entity<Film>,
        cx: &'a mut gpui::VisualTestContext,
        _dir: tempfile::TempDir,
    }

    impl Watched<'_> {
        /// Lets `ms` go by, and says how many frames the window drew in it.
        fn after(&mut self, ms: u64) -> usize {
            let before = self.film.update(self.cx, |film, _| film.frames);
            for _ in 0..ms / 10 {
                self.cx.executor().advance_clock(Duration::from_millis(10));
                // The decoder is a thread of the system's, and the clock is not: it stands until what is due is there.
                let now = self.cx.executor().now();
                let waits = |runs: &mut Runs| {
                    runs.seen && runs.reel.due(now).is_some_and(|due| due <= now) && !runs.reel.ready(now)
                };
                for _ in 0..20_000 {
                    if !MOVING.with_borrow_mut(|m| m.reels.values_mut().any(waits)) {
                        break;
                    }
                    std::thread::sleep(Duration::from_micros(100));
                }
                self.cx.run_until_parked();
            }
            self.film.update(self.cx, |film, _| film.frames) - before
        }

        fn now(&mut self, change: impl FnOnce(&mut Film)) {
            self.film.update(self.cx, |film, cx| {
                change(film);
                cx.notify();
            });
            self.after(50);
        }

        fn shown(&self) -> bool {
            MOVING.with_borrow(|m| m.reels.values().any(|runs| runs.reel.shown().is_some()))
        }
    }

    fn watch(cx: &mut TestAppContext, still: bool, bytes: Vec<u8>) -> Watched<'_> {
        SHOWN.set(Shown { most: MOST, small: SMALL, frame: 1, pictures: HashMap::new() });
        MOVING.set(Playing::default());
        cx.update(|cx| cx.set_reduce_motion(still));
        let dir = tempfile::tempdir().unwrap();
        let file: Arc<Path> = Arc::from(dir.path().join("a.gif"));
        std::fs::write(&file, bytes).unwrap();
        let (film, cx) = cx.add_window_view(|window, cx| Film {
            file,
            scrolled: 0.,
            dialog: false,
            frames: 0,
            dialogs: dialog::Dialogs::new(0..1, cx.focus_handle(), |_, _| false, window, cx),
        });
        cx.update(|window, _| window.activate_window());
        let mut watched = Watched { film, cx, _dir: dir };
        watched.after(100);
        watched
    }

    /// Ten frames a second, for ever.
    fn tenth(times: usize) -> Vec<u8> {
        reel::tests::gif(8, &vec![10; times], Some(gif::Repeat::Infinite))
    }

    #[gpui::test]
    fn a_gif_plays_while_it_is_seen_and_asks_for_no_frame_when_it_is_not(cx: &mut TestAppContext) {
        let mut film = watch(cx, false, tenth(5));
        let drawn = film.after(1000);
        assert!((9..=11).contains(&drawn), "{drawn} frames for the ten that were due");
        film.now(|film| film.scrolled = 60.);
        assert_eq!(film.after(1000), 0, "scrolled away");
        film.now(|film| film.scrolled = 0.);
        assert!(film.after(500) >= 4, "and back");
        film.now(|film| film.dialog = true);
        assert_eq!(film.after(1000), 0, "under a dialog");
        film.now(|film| film.dialog = false);
        assert!(film.after(500) >= 4, "and out of it");
        film.cx.deactivate_window();
        film.now(|_| ());
        assert_eq!(film.after(1000), 0, "in a window behind another");
    }

    #[gpui::test]
    fn one_that_is_long_unseen_is_let_go_of(cx: &mut TestAppContext) {
        let mut film = watch(cx, false, tenth(5));
        assert!(film.shown());
        film.now(|film| film.scrolled = 60.);
        assert!(film.shown(), "it goes on from there, if it is soon back");
        assert_eq!(film.after(11_000), 0);
        assert_eq!(MOVING.with_borrow(|m| m.weight()), 0, "without another frame");
        film.now(|film| film.scrolled = 0.);
        film.now(|film| film.dialog = true);
        film.after(11_000);
        assert!(film.shown(), "one under a dialog is still on the screen, with the frame it stopped at");
    }

    #[test]
    fn what_plays_stays_within_its_limit_and_none_that_is_seen_makes_room() {
        let dir = tempfile::tempdir().unwrap();
        let moves = reel::Moves { times: None, pixels: 3840 * 2160 };
        let all: Vec<_> = (0..3)
            .map(|n| {
                let file = dir.path().join(format!("{n}.gif"));
                std::fs::write(&file, tenth(3)).unwrap();
                (Arc::from(file), moves)
            })
            .collect();
        let (mut playing, now) = (Playing::default(), Instant::now());
        let held = |p: &Playing| all.iter().map(|(file, _)| p.reels.contains_key(file)).collect::<Vec<_>>();
        playing.play(&all, now);
        assert_eq!(held(&playing), [true, false, false], "one of 4K, and no room for another");
        playing.step(now);
        playing.play(&[all[1].clone(), all[0].clone()], now);
        assert_eq!(held(&playing), [true, false, false], "the first is seen still");
        playing.step(now);
        playing.play(&all[1..], now);
        assert_eq!(held(&playing), [false, true, false]);
        assert!(playing.weight() <= PLAYING);
    }

    #[gpui::test]
    fn with_reduce_motion_it_plays_once_it_is_pressed(cx: &mut TestAppContext) {
        let mut film = watch(cx, true, tenth(5));
        assert_eq!((film.after(1000), film.shown()), (0, false));
        let file = film.film.update(film.cx, |film, _| film.file.clone());
        let press = |film: &mut Watched| film.cx.update(|_, cx| pressed(&file, cx));
        assert_eq!(press(&mut film), Press::Plays);
        film.now(|_| ());
        assert!(film.after(1000) >= 9);
        assert_eq!(press(&mut film), Press::Opens, "and the next press is what a press on a picture is");
    }

    #[gpui::test]
    fn a_still_picture_and_one_too_large_ask_for_no_frame(cx: &mut TestAppContext) {
        let mut film = watch(cx, false, tenth(1));
        let file = film.film.update(film.cx, |film, _| film.file.clone());
        assert_eq!(film.after(1000), 0);
        assert_eq!(film.cx.update(|_, cx| pressed(&file, cx)), Press::Opens);
        let mut large = tenth(3);
        large[6..10].copy_from_slice(&[0, 32, 0, 4]);
        let mut film = watch(film.cx, false, large);
        let file = film.film.update(film.cx, |film, _| film.file.clone());
        assert_eq!((film.after(1000), film.shown()), (0, false));
        assert_eq!(film.cx.update(|_, cx| pressed(&file, cx)), Press::TooLarge);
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
