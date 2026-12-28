use gpui::{Bounds, Pixels, point, px, size};
use serde::{Deserialize, Serialize};

use crate::app::{Answered, Kept};

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    #[serde(flatten)]
    answered: Answered,
    list: Kept,
    agent_line_closed: bool,
}

const FILE: &str = "window";
const SMALLEST_SIDE: f32 = 200.;

fn read() -> Option<Saved> {
    crate::instance::load(FILE)
}

fn write(s: &Saved) {
    crate::instance::save(FILE, s);
}

pub fn load() -> Option<Bounds<Pixels>> {
    let s = read()?;
    if s.w < SMALLEST_SIDE || s.h < SMALLEST_SIDE {
        return None;
    }
    Some(Bounds { origin: point(px(s.x), px(s.y)), size: size(px(s.w), px(s.h)) })
}

pub fn save(b: Bounds<Pixels>) {
    let mut s = read().unwrap_or_default();
    (s.x, s.y) = (f32::from(b.origin.x), f32::from(b.origin.y));
    (s.w, s.h) = (f32::from(b.size.width), f32::from(b.size.height));
    write(&s);
}

/// What the list was of as the app closed.
pub fn kept() -> Kept {
    read().unwrap_or_default().list
}

pub fn keep(list: &Kept) {
    let mut s = read().unwrap_or_default();
    s.list = list.clone();
    write(&s);
}

pub fn answered() -> Answered {
    read().unwrap_or_default().answered
}

pub fn save_answered(answered: &Answered) {
    let mut s = read().unwrap_or_default();
    s.answered = answered.clone();
    write(&s);
}

/// The line at the foot of home about the coding agent was closed.
pub fn agent_line_closed() -> bool {
    read().unwrap_or_default().agent_line_closed
}

pub fn close_agent_line() {
    write(&Saved { agent_line_closed: true, ..read().unwrap_or_default() });
}
