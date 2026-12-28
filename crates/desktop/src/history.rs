use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub struct Trail<T> {
    entries: VecDeque<T>,
    depth: usize,
}

impl<T> Trail<T> {
    pub fn new(depth: usize) -> Self {
        Self { entries: VecDeque::new(), depth }
    }

    pub fn push(&mut self, entry: T) {
        self.entries.push_back(entry);
        if self.entries.len() > self.depth {
            self.entries.pop_front();
        }
    }

    pub fn pop(&mut self) -> Option<T> {
        self.entries.pop_back()
    }

    pub fn retain(&mut self, keep: impl FnMut(&mut T) -> bool) {
        self.entries.retain_mut(keep);
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.entries.iter_mut()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.entries.iter()
    }
}

#[derive(Debug, Clone)]
pub struct History<T> {
    past: Trail<T>,
    future: Vec<T>,
}

impl<T> History<T> {
    pub fn new(depth: usize) -> Self {
        Self { past: Trail::new(depth), future: Vec::new() }
    }

    pub fn record(&mut self, before: T) {
        self.past.push(before);
        self.future.clear();
    }

    pub fn undo(&mut self, now: T) -> Option<T> {
        let before = self.past.pop()?;
        self.future.push(now);
        Some(before)
    }

    pub fn redo(&mut self, now: T) -> Option<T> {
        let after = self.future.pop()?;
        self.past.push(now);
        Some(after)
    }

    pub fn each(&mut self, change: impl FnMut(&mut T)) {
        self.past.entries.iter_mut().chain(&mut self.future).for_each(change);
    }

    pub fn clear(&mut self) {
        self.past.clear();
        self.future.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_and_redo_walk_the_states_in_both_directions() {
        let mut h = History::new(10);
        let mut now = "a";
        for next in ["ab", "abc"] {
            h.record(now);
            now = next;
        }
        now = h.undo(now).unwrap();
        assert_eq!(now, "ab");
        now = h.undo(now).unwrap();
        assert_eq!(now, "a");
        assert_eq!(h.undo(now), None, "nothing before the first state");
        now = h.redo(now).unwrap();
        assert_eq!(now, "ab");
        now = h.redo(now).unwrap();
        assert_eq!(now, "abc");
        assert_eq!(h.redo(now), None);
    }

    #[test]
    fn a_new_edit_after_an_undo_ends_the_redo() {
        let mut h = History::new(10);
        h.record("a");
        let now = h.undo("ab").unwrap();
        h.record(now);
        assert_eq!(h.redo("ax"), None);
        assert_eq!(h.undo("ax"), Some("a"));
    }

    #[test]
    fn a_history_keeps_its_depth_of_undo() {
        let mut h = History::new(2);
        for s in [1, 2, 3] {
            h.record(s);
        }
        assert_eq!(h.undo(4), Some(3));
        assert_eq!(h.undo(3), Some(2));
        assert_eq!(h.undo(2), None);
    }
}
