//! A recording playing in the window: in the description where it stands, or large over the window. What
//! decodes it and keeps its time is `player`. Where that cannot read the file, the system's player has it.

use super::media::{Face, face_of};
use super::player::{self, Player};
use super::{DetailKey, Main, Pane};
use crate::icon::Icon;
use crate::off::Off;
use crate::rule::{Along, Parts};
use crate::theme::{Theme, mono};
use crate::typo::{Role, Typeset};
use crate::ui::{Modal, button, held_back, meta};
use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, ClickEvent, Context, Div, ImageSource, MouseButton, MouseDownEvent};
use gpui::{MouseMoveEvent, ObjectFit, Pixels, RenderImage, SharedString, Window, div, img, px, relative};
use std::cell::Cell;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const SCRUB: &str = "recording";
const SCRUB_SEGMENTS: usize = 160;

pub(super) struct Film {
    pub(super) player: Player,
    file: PathBuf,
    title: String,
    /// Where it was pressed: it plays there and nowhere else, also where the same file is shown twice.
    pub(super) at: Spot,
    /// It was on the screen when last drawn.
    seen: Rc<Cell<bool>>,
    /// It was in the frame before the one being drawn, which says so of itself only at its end.
    stood: bool,
    /// A frame of it is being copied: a held key starts no second one.
    copying: Rc<Cell<bool>>,
    /// The page it was started on. Elsewhere it ends.
    key: Option<DetailKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Spot {
    /// The description, or the artifact it is there, which stands in one of the two.
    Text,
    /// A block of a comment, wherever that is drawn.
    Comment(u64, usize),
}

/// What a recording is called, also where nobody named it.
pub(super) fn film_title(alt: &str) -> &str {
    if matches!(alt, "" | "picture" | "recording") { "the recording" } else { alt }
}

/// Let go of an image once no window is being drawn: one that is keeps its copy otherwise.
fn forget(old: Option<Arc<RenderImage>>, cx: &mut Context<Main>) {
    if let Some(old) = old {
        cx.defer(move |cx| cx.drop_image(old, None));
    }
}

impl Main {
    /// Plays `file`, decoded at least `width` pixels wide.
    fn play(&mut self, file: PathBuf, title: String, at: Spot, width: u32, cx: &mut Context<Self>) {
        let key = self.reading.detail_key.clone();
        let same = |f: &&mut Film| f.file == file && f.at == at && f.key == key;
        if let Some(film) = self.media.film.as_mut().filter(same) {
            film.player.widen(width);
            if !film.player.playing {
                film.player.toggle();
            }
        } else {
            self.media.close_film(cx);
            let player = Player::open(&file, width);
            self.media.film = Some(Film {
                player,
                file,
                title,
                at,
                seen: Rc::new(Cell::new(true)),
                stood: true,
                copying: Rc::default(),
                key,
            });
        }
        self.media.run_film(cx);
        crate::frames::notify(cx);
    }

    /// A recording ends with the page it was started on. Before every frame, which says anew whether it is seen: one
    /// that is not drawn, as its row or its pane is gone, is not.
    pub(super) fn settle_film(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(film) = &mut self.media.film {
            film.stood = film.seen.replace(false);
            // The keys follow it out of sight and back.
            cx.on_next_frame(window, |this, _, cx| {
                if this.media.film.as_ref().is_some_and(|f| f.stood != f.seen.get()) {
                    crate::frames::notify(cx);
                }
            });
        }
        if self.media.film.as_ref().is_some_and(|f| f.key != self.reading.detail_key) {
            self.media.close_film(cx);
            self.media.film_full = false;
        }
    }

    /// The keys, Escape among them, are the recording's where it stands. Beside the code, which has its own for the
    /// same, only while it is seen.
    pub(super) fn film_has_keys(&self) -> bool {
        let beside = |f: &Film| f.at != Spot::Text && f.stood && self.code_in_front();
        let here = |f: &Film| self.reading.pane == Pane::Overview || beside(f);
        self.media.film_engaged && self.media.film.as_ref().is_some_and(here)
    }

    /// A recording is shown large, was opened or chosen last, and does not have the keys yet: Space plays it.
    pub(super) fn film_waits(&self) -> bool {
        let last = self.media.film_engaged || self.reading.artifact_fills();
        last && self.on_the_page() && !self.film_has_keys() && self.reading.large_film_of().is_some()
    }

    pub(super) fn play_or_pause(&mut self, cx: &mut Context<Self>) {
        if self.film_waits()
            && let Some((url, title)) = self.reading.large_film_of()
        {
            return self.press_film(&url, &title, Spot::Text, cx);
        }
        self.media.film_do(cx, Player::toggle);
    }

    /// Plays the recording at `url`, or opens it where its file is not here.
    pub(super) fn press_film(&mut self, url: &str, title: &str, at: Spot, cx: &mut Context<Self>) {
        match face_of(url.strip_prefix("file://").unwrap_or(url)) {
            Some(Face::Made { file, width, .. }) => {
                self.media.film_engaged = true;
                self.play(file, title.to_string(), at, width, cx)
            }
            _ => cx.open_url(url),
        }
    }

    fn hand_to_the_system(&mut self, why: &str, cx: &mut Context<Self>) {
        let Some((file, title)) = self.media.film.as_ref().map(|f| (f.file.clone(), f.title.clone())) else {
            return;
        };
        self.media.close_film(cx);
        self.media.film_full = false;
        cx.open_with_system(&named(&file));
        self.answer(format!("{title} is opened in the system's player: {why}"));
        crate::frames::notify(cx);
    }

    /// Opens `file` with the system's app. Ours does not play beside it.
    pub(super) fn open_outside(&mut self, file: &Path, cx: &mut Context<Self>) {
        self.media.film_do(cx, |p| p.playing = false);
        cx.open_with_system(&named(file));
    }

    pub(super) fn copy_frame(&mut self, cx: &mut Context<Self>) {
        let Some(film) = self.media.film.as_ref() else { return };
        let Some((at, _)) = film.player.shown() else { return };
        if film.copying.replace(true) {
            return;
        }
        let (file, at, copying) = (film.file.clone(), *at, film.copying.clone());
        self.note(format!("copying the frame at {}…", clock(at)));
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let cut = move || {
                static COPIES: AtomicU64 = AtomicU64::new(0);
                let (app, n) = (std::process::id(), COPIES.fetch_add(1, Ordering::Relaxed));
                let out =
                    std::env::temp_dir().join(format!("{}-frame-{app}-{n}.png", murdock_core::brand::ID));
                let taken =
                    player::still(&file, &[at], None, &out).and_then(|()| crate::clip::take_image(&out));
                let _ = std::fs::remove_file(&out);
                taken
            };
            let cut = cx.background_executor().off(cut).await;
            copying.set(false);
            let _ = this.update(cx, |this, cx| {
                match cut {
                    Ok(left) => {
                        left.into_iter().for_each(|image| cx.write_to_clipboard(image));
                        this.answer(format!("copied the frame at {}", clock(at)));
                    }
                    Err(e) => this.fail(format!("could not copy the frame: {e:#}")),
                }
                crate::frames::notify(cx);
            });
        })
        .detach();
    }

    /// The recording that plays at `at`, if it is `file`.
    pub(super) fn film_in_text(
        &self,
        file: &Path,
        at: Spot,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let is = |f: &Film| f.file == file && f.at == at;
        let here = !self.media.film_full && self.media.film.as_ref().is_some_and(is);
        here.then(|| self.film_stage(false, t, cx)).flatten()
    }

    pub(super) fn film_full_screen(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Modal> {
        let film = self.media.film.as_ref().filter(|_| self.draws_layer(super::Layer::DemoFull, cx))?;
        let actions = self.file_actions("film", &film.file, false, None, None, cx);
        let body = div().flex().flex_1().min_h_0().children(self.film_stage(true, t, cx));
        Some(self.modal(film.title.clone(), actions, body, t, cx))
    }

    /// The picture with the bar under it when it is `large`, and over its foot in the text, where the
    /// text must not move.
    pub(super) fn film_stage(&self, large: bool, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let film = self.media.film.as_ref()?;
        let still = || match face_of(&film.file.to_string_lossy()) {
            Some(Face::Made { frame, .. }) => frame.map(ImageSource::from),
            _ => None,
        };
        let picture = match film.player.shown().map(|(_, p)| ImageSource::Render(p.clone())).or_else(still) {
            Some(shown) => img(shown).size_full().object_fit(ObjectFit::Contain).into_any_element(),
            None => {
                held_back("film-loading", div().child(meta(t, "Reading the recording…"))).into_any_element()
            }
        };
        let seen = film.seen.clone();
        let watch = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            seen.set(window.content_mask().bounds.intersects(&bounds));
        };
        let watch = gpui::canvas(watch, |_, _, _, _| {}).absolute().inset_0();
        let screen = div()
            .id("film")
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, _| this.media.film_engaged = true),
            )
            .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.media.film_do(cx, Player::toggle);
                if ev.click_count() == 2 {
                    this.media.film_large(cx);
                }
            }))
            .child(picture)
            // On its way out it does not say whether the one in the text is seen.
            .when(large == self.media.film_full, |screen| screen.child(watch));
        let bar = self.film_bar(film, large, t, cx);
        if large {
            let column = div().flex().flex_col().flex_1().min_w_0().min_h_0().gap_2();
            return Some(column.child(screen.flex_1().min_h_0().w_full()).child(bar).into_any_element());
        }
        let bar = bar.absolute().bottom_0().left_0().right_0().px_2().py_1().bg(t.elevated);
        let screen = screen.size_full();
        let key = SharedString::from("film");
        Some(match film.player.playing {
            true => crate::reveal::over(screen, key, bar).into_any_element(),
            false => screen.child(bar).into_any_element(),
        })
    }

    fn film_bar(&self, film: &Film, large: bool, t: &Theme, cx: &mut Context<Self>) -> Div {
        let p = &film.player;
        let time = match p.length {
            Some(end) => format!("{} / {}", clock(p.pos_ms), clock(end)),
            None => clock(p.pos_ms),
        };
        let file = film.file.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            // The picture under it plays and pauses on a press.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.media.film_engaged = true;
                    cx.stop_propagation()
                }),
            )
            .child(
                button("film-play", "")
                    .icon(if p.playing { Icon::Pause } else { Icon::Play })
                    .small()
                    .tooltip(if p.playing { "Pause (space)" } else { "Play (space)" })
                    .on_click(cx.listener(|this, _, _, cx| this.media.film_do(cx, Player::toggle))),
            )
            .child(
                button("film-to-start", "")
                    .icon(Icon::ToStart)
                    .small()
                    .tooltip("Back to the start (home)")
                    .on_click(cx.listener(|this, _, _, cx| this.media.film_do(cx, |p| p.seek(0)))),
            )
            .child(div().flex_none().font_family(mono()).typeset(t, Role::SmallMuted).child(time))
            .child(self.scrubber(p.pos_ms, p.length, t, cx))
            .child(
                button("film-speed", format!("{}×", p.speed))
                    .small()
                    .tooltip("Speed (s)")
                    .on_click(cx.listener(|this, _, _, cx| this.media.film_do(cx, Player::cycle_speed))),
            )
            .child(
                button("film-copy-frame", "")
                    .icon(Icon::Copy)
                    .small()
                    .tooltip("Copy this frame, to paste into the pull request (c)")
                    .on_click(cx.listener(|this, _, _, cx| this.copy_frame(cx))),
            )
            // Large, the window over it has a button that opens it.
            .when(!large || p.sound, |d| {
                d.child(
                    button("film-outside", if p.sound { "Play with sound" } else { "" })
                        .icon(Icon::External)
                        .small()
                        .tooltip("Open it in the system's player")
                        .on_click(cx.listener(move |this, _, _, cx| this.open_outside(&file, cx))),
                )
            })
            .child(
                button("film-large", "")
                    .icon(if large { Icon::Shrink } else { Icon::Expand })
                    .small()
                    .tooltip(if large { "Leave full screen (f)" } else { "Full screen (f)" })
                    .on_click(cx.listener(|this, _, _, cx| this.media.film_large(cx))),
            )
    }

    /// Nothing to press while the length is not known yet.
    fn scrubber(&self, pos: u64, length: Option<u64>, t: &Theme, cx: &mut Context<Self>) -> Div {
        let end = length.unwrap_or(0);
        let line =
            || crate::rule::line(Along::Across, Parts::Marks).absolute().top(px(9.)).left_0().rounded_full();
        let segments = (0..SCRUB_SEGMENTS).filter(|_| end > 0).map(|i| {
            let ms = end * i as u64 / SCRUB_SEGMENTS as u64;
            div()
                .flex_1()
                .h_full()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        let me = cx.entity();
                        crate::drag::start(SCRUB, move |_, cx| {
                            me.update(cx, |this, cx| this.media.film_do(cx, |p| p.seek(pos)))
                        });
                        this.media.film_do(cx, |p| p.seek(ms))
                    }),
                )
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                    if crate::drag::over(SCRUB, ev) {
                        this.media.film_do(cx, |p| p.seek(ms))
                    }
                }))
        });
        div()
            .relative()
            .flex_1()
            .min_w(px(80.))
            .h(px(20.))
            .child(line().w_full().bg(t.border))
            .child(line().w(relative(pos.min(end) as f32 / end.max(1) as f32)).bg(t.accent))
            .child(div().absolute().inset_0().flex().children(segments))
    }
}

impl super::state::Media {
    pub(super) fn close_film(&mut self, cx: &mut Context<Main>) {
        if let Some(film) = self.film.take() {
            forget(film.player.shown().map(|(_, p)| p.clone()), cx);
        }
    }

    /// One press of the player: what it changes, and the steps that show it.
    pub(super) fn film_do(&mut self, cx: &mut Context<Main>, press: impl FnOnce(&mut Player)) {
        let Some(film) = self.film.as_mut() else { return };
        press(&mut film.player);
        self.run_film(cx);
        crate::frames::notify(cx);
    }

    pub(super) fn leave_full(&mut self, cx: &mut Context<Main>) {
        self.film_full = false;
        crate::frames::notify(cx);
    }

    /// Full screen, or out of it.
    pub(super) fn film_large(&mut self, cx: &mut Context<Main>) {
        if self.film_full {
            return self.leave_full(cx);
        }
        if self.film.is_some() {
            self.film_full = true;
            self.film_do(cx, |p| p.widen(player::MAX_SIDE));
        }
    }

    /// Steps the player while it plays or waits for a frame: one loop at a time.
    fn run_film(&mut self, cx: &mut Context<Main>) {
        if std::mem::replace(&mut self.film_ticking, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let step = |this: &mut Main, cx: &mut Context<Main>| {
                let Some(film) = this.media.film.as_mut() else {
                    this.media.film_ticking = false;
                    return false;
                };
                film.player.playing &= film.seen.get();
                let step = film.player.step(std::time::Instant::now());
                this.media.film_ticking = step.more;
                forget(step.old, cx);
                if step.changed {
                    crate::frames::notify(cx);
                }
                if let Some(why) = step.failed {
                    this.hand_to_the_system(&why, cx);
                }
                step.more
            };
            while this.update(cx, step).unwrap_or(false) {
                cx.background_executor().timer(player::tick()).await;
            }
        })
        .detach();
    }
}

/// `file` under a name that says what it is. What a description shows is kept without one, and a Mac picks the app
/// by the name.
pub(super) fn named(file: &Path) -> PathBuf {
    if file.extension().is_some() {
        return file.to_path_buf();
    }
    let mut head = Vec::new();
    let _ = std::fs::File::open(file).and_then(|f| f.take(12).read_to_end(&mut head));
    let ext = match head[..] {
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("mp4"),
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Some("webm"),
        _ => crate::clip::picture_kind(file, &head),
    };
    let Some(ext) = ext else { return file.to_path_buf() };
    let with = file.with_extension(ext);
    match with.exists() || std::fs::hard_link(file, &with).is_ok() {
        true => with,
        false => file.to_path_buf(),
    }
}

fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_kept_without_a_name_is_opened_under_one() {
        let made = tempfile::tempdir().unwrap();
        let dir = made.path();
        for (kept, bytes, opened) in [
            ("a", &b"\0\0\0\x18ftypisom"[..], "a.mp4"),
            ("b", b"\x1a\x45\xdf\xa3 webm", "b.webm"),
            ("g", b"GIF89a", "g.gif"),
            ("w", b"RIFF\0\0\0\0WEBPVP8X", "w.webp"),
            ("c.mov", b"\0\0\0\x18ftypqt  ", "c.mov"),
            ("d", b"not a recording", "d"),
        ] {
            std::fs::write(dir.join(kept), bytes).unwrap();
            for _ in 0..2 {
                assert_eq!(named(&dir.join(kept)), dir.join(opened));
                assert_eq!(std::fs::read(dir.join(opened)).unwrap(), bytes);
            }
        }
    }

    #[test]
    fn times_read_like_a_clock() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(65_400), "1:05");
        assert_eq!(clock(600_000), "10:00");
    }
}
