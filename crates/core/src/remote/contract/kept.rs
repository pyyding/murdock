use serde_json::Value;
use std::collections::BTreeSet;

use super::shapes::{LIST, OR_LEFT_OUT, OR_NULL, closed, is_tagged, split};

#[derive(Default)]
pub struct Drift {
    pub breaks: Vec<String>,
    pub later: BTreeSet<(String, String)>,
    pub asked: BTreeSet<String>,
}

struct Walk<'a> {
    old: &'a Value,
    new: &'a Value,
    seen: BTreeSet<(bool, String, String)>,
    out: Drift,
}

pub fn drift(old: &Value, new: &Value, replaced: &[&str]) -> Drift {
    let mut w = Walk { old, new, seen: BTreeSet::new(), out: Drift::default() };
    for (key, answers) in [("answers", true), ("sends", false)] {
        for (route, was) in old[key].as_object().unwrap() {
            match new[key].get(route) {
                Some(now) => w.field(answers, route, was.as_str().unwrap(), now.as_str().unwrap()),
                None if replaced.contains(&route.as_str()) => {}
                None => w.out.breaks.push(format!("{route} is gone")),
            }
        }
        for (route, _) in new[key].as_object().unwrap() {
            let name = |r: &str| r.trim_start_matches("/v").split_once('/').map(|(_, n)| n.to_string());
            if old[key].get(route).is_none() && !replaced.iter().any(|r| name(r) == name(route)) {
                w.out.asked.insert(route.clone());
            }
        }
    }
    for (route, was) in old["asks"].as_object().unwrap() {
        if let Some(now) = new["asks"].get(route) {
            w.asks(route, was.as_str().unwrap(), now.as_str().unwrap());
        }
    }
    w.out
}

impl Walk<'_> {
    fn asks(&mut self, route: &str, was: &str, now: &str) {
        let parts = |s: &str| -> Vec<String> { s.split(' ').map(str::to_string).collect() };
        let (was, now) = (parts(was), parts(now));
        if was[0] != now[0] {
            self.out.breaks.push(format!("{route} was {} and is {}", was[0], now[0]));
        }
        let bare = |a: &str| a.trim_end_matches('?').to_string();
        for a in &was[1..] {
            match now[1..].iter().find(|b| bare(b) == bare(a)) {
                None => self.out.breaks.push(format!("{route} no longer takes {a}")),
                Some(b) if a.ends_with('?') && !b.ends_with('?') => {
                    self.out.breaks.push(format!("{route} needs {b}, which an older phone may leave out"))
                }
                Some(b) if !a.ends_with('?') && b.ends_with('?') => {
                    self.out.asked.insert(format!("{route} without {a}"));
                }
                Some(_) => {}
            }
        }
        for b in now[1..].iter().filter(|b| !was[1..].iter().any(|a| bare(a) == bare(b))) {
            if b.ends_with('?') {
                self.out.asked.insert(format!("{route}?{}", bare(b)));
            } else {
                self.out.breaks.push(format!("{route} needs {b}, which an older phone does not send"));
            }
        }
    }

    fn field(&mut self, answers: bool, at: &str, was: &str, now: &str) {
        let ((a, how_a), (b, how_b)) = (split(was), split(now));
        let lists = |h: &str| h.matches(LIST).count();
        let (was_shape, now_shape) = (&self.old["shapes"][a], &self.new["shapes"][b]);
        let plain = was_shape.is_null() && now_shape.is_null();
        if lists(how_a) != lists(how_b) || was_shape.is_null() != now_shape.is_null() || (plain && a != b) {
            return self.out.breaks.push(format!("{at} was {was} and is {now}"));
        }
        let (says, reads) = if answers { (how_b, how_a) } else { (how_a, how_b) };
        for (mark, what) in [(OR_NULL, "null"), (OR_LEFT_OUT, "left out")] {
            if says.contains(mark) && !reads.contains(mark) {
                self.out.breaks.push(format!("{at} may be {what} on one side and not on the other"));
            }
            if !answers && how_b.contains(mark) && !how_a.contains(mark) {
                self.out.asked.insert(format!("{at} {what}"));
            }
        }
        if !plain && self.seen.insert((answers, a.into(), b.into())) {
            let (was, now) = (was_shape.clone(), now_shape.clone());
            self.shape(answers, b, &was, &now);
        }
    }

    fn shape(&mut self, answers: bool, name: &str, was: &Value, now: &Value) {
        let kind = |v: &Value| (v.is_array(), is_tagged(v));
        if kind(was) != kind(now) {
            return self.out.breaks.push(format!("{name} is another kind of type"));
        }
        if !was.is_array() && !is_tagged(was) {
            return self.fields(answers, name, was, now);
        }
        let choices = |v: &Value| -> BTreeSet<String> {
            match v {
                Value::Array(words) => words.iter().map(|w| w.as_str().unwrap().to_string()).collect(),
                _ => v.as_object().unwrap().keys().cloned().collect(),
            }
        };
        let (had, has) = (choices(was), choices(now));
        for c in has.difference(&had) {
            if !answers {
                self.out.asked.insert(format!("{name}:{c}"));
            } else if closed(name) {
                self.out.breaks.push(format!("{name} got `{c}`, which an older phone would misread"));
            }
        }
        for c in had.difference(&has).filter(|_| !answers) {
            self.out.breaks.push(format!("{name} no longer takes `{c}`"));
        }
        for c in had.intersection(&has).filter(|_| was.is_object()) {
            self.fields(answers, &format!("{name}.{c}"), &was[c], &now[c]);
        }
    }

    fn fields(&mut self, answers: bool, name: &str, was: &Value, now: &Value) {
        for (f, old) in was.as_object().unwrap() {
            match now.get(f) {
                Some(new) => {
                    self.field(answers, &format!("{name}.{f}"), old.as_str().unwrap(), new.as_str().unwrap())
                }
                None => self.out.breaks.push(format!("{name}.{f} is gone")),
            }
        }
        for f in now.as_object().unwrap().keys().filter(|f| was.get(f.as_str()).is_none()) {
            if answers {
                self.out.later.insert((name.into(), f.clone()));
            } else {
                self.out.asked.insert(format!("{name}.{f}"));
            }
        }
    }
}
