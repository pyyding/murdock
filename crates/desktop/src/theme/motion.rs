use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui::{Hsla, Rgba};

use super::{Syntax, Theme};

pub const DEFAULT_MS: u32 = 220;
const STEPS: usize = 24;

struct Fade {
    target: &'static Theme,
    started: Instant,
    length: Duration,
    frames: Vec<&'static Theme>,
}

static FADE: Mutex<Option<Fade>> = Mutex::new(None);

pub fn frame(target: &'static Theme, ms: u32) -> (&'static Theme, bool) {
    let mut fade = FADE.lock().unwrap();
    let now = Instant::now();
    let Some(f) = fade.as_mut() else {
        *fade = Some(Fade { target, started: now, length: Duration::ZERO, frames: vec![] });
        return (target, false);
    };
    if !std::ptr::eq(f.target, target) {
        let shown = at(f, now);
        *f = Fade {
            target,
            started: now,
            length: Duration::from_millis(ms.into()),
            frames: if ms == 0 || std::ptr::eq(shown, target) { vec![] } else { steps(shown, target) },
        };
    }
    let shown = at(f, now);
    (shown, !std::ptr::eq(shown, f.target))
}

fn at(f: &Fade, now: Instant) -> &'static Theme {
    let gone = now.saturating_duration_since(f.started);
    if f.frames.is_empty() || gone >= f.length {
        return f.target;
    }
    let ix = (gone.as_secs_f32() / f.length.as_secs_f32() * STEPS as f32) as usize;
    f.frames[ix.min(STEPS - 1)]
}

fn steps(from: &'static Theme, to: &'static Theme) -> Vec<&'static Theme> {
    (1..=STEPS)
        .map(|i| {
            let t = ease(i as f32 / STEPS as f32);
            let code = match (from.code, to.code) {
                (None, None) => None,
                _ => Some(&*Box::leak(Box::new(blend(from.code(), to.code(), t, None)))),
            };
            &*Box::leak(Box::new(blend(from, to, t, code)))
        })
        .collect()
}

fn ease(t: f32) -> f32 {
    if t < 0.5 { 4. * t * t * t } else { 1. - (-2. * t + 2.).powi(3) / 2. }
}

pub(super) fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }.into()
}

fn blend(a: &Theme, b: &Theme, t: f32, code: Option<&'static Theme>) -> Theme {
    macro_rules! build {
        ([$($f:ident),*], [$($s:ident),*]) => {
            Theme {
                $($f: mix(a.$f, b.$f, t),)*
                syntax: Syntax { $($s: mix(a.syntax.$s, b.syntax.$s, t),)* },
                code,
            }
        };
    }
    roles!(build)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{GITHUB_DARK, PAPER};

    #[test]
    fn a_fade_ends_on_the_target() {
        let frames = steps(&GITHUB_DARK, &PAPER);
        assert_eq!(frames.len(), STEPS);
        let last = frames[STEPS - 1];
        let (x, y) = (Rgba::from(last.editor), Rgba::from(PAPER.editor));
        assert!((x.r - y.r).abs() < 1e-3 && (x.g - y.g).abs() < 1e-3);
        let mid = Rgba::from(frames[STEPS / 2].editor);
        assert!(mid.r > Rgba::from(GITHUB_DARK.editor).r && mid.r < y.r);
    }

    #[test]
    fn easing_is_pinned_at_both_ends() {
        assert_eq!(ease(0.), 0.);
        assert_eq!(ease(1.), 1.);
        assert!(ease(0.25) < 0.25 && ease(0.75) > 0.75);
    }
}
