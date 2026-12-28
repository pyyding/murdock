use std::collections::{HashMap, HashSet};

use super::{Diff, LineKind};
use crate::forge::InlineAnchor;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineMap {
    files: HashMap<String, (String, Vec<Span>)>,
}

type Span = (u32, u32, u32, u32);

impl LineMap {
    pub fn from_diff(diff: &Diff) -> Self {
        let files = diff
            .files
            .iter()
            .map(|f| {
                let from = f.old_path.clone().unwrap_or_else(|| f.path.clone());
                let hunks =
                    f.hunks.iter().map(|h| (h.old_start, h.old_count, h.new_start, h.new_count)).collect();
                (from, (f.path.clone(), hunks))
            })
            .collect();
        Self { files }
    }

    /// This map between two bases, for the file that is `path` in a pull request: of which `was` and `now` are the maps
    /// from its base to its head, that know its name there.
    pub fn of_file(&self, path: &str, was: &Self, now: &Self) -> Self {
        let from = was.files.iter().find(|(_, (to, _))| to == path).map_or(path, |(from, _)| from);
        let (to, hunks) = self.files.get(from).cloned().unwrap_or_else(|| (from.to_string(), Vec::new()));
        let to = now.files.get(&to).map_or(to, |(head, _)| head.clone());
        Self { files: [(path.to_string(), (to, hunks))].into() }
    }

    pub fn forward(&self, path: &str, n: u32) -> Option<(String, u32)> {
        match self.files.get(path) {
            None => Some((path.to_string(), n)),
            Some((to, hunks)) => shift(hunks, n, false).map(|m| (to.clone(), m)),
        }
    }

    pub fn back(&self, path: &str, n: u32) -> Option<(String, u32)> {
        match self.files.iter().find(|(_, (to, _))| to == path) {
            None => Some((path.to_string(), n)),
            Some((from, (_, hunks))) => shift(hunks, n, true).map(|m| (from.clone(), m)),
        }
    }
}

fn shift(hunks: &[Span], n: u32, back: bool) -> Option<u32> {
    let mut delta: i64 = 0;
    for &(os, oc, ns, nc) in hunks {
        let (fs, fc, ts, tc) = if back { (ns, nc, os, oc) } else { (os, oc, ns, nc) };
        if fc > 0 && n >= fs && n < fs + fc {
            return None;
        }
        let after = super::first_line_of(fs, fc) + fc;
        if n < after {
            break;
        }
        delta = i64::from(super::first_line_of(ts, tc) + tc) - i64::from(after);
    }
    u32::try_from(i64::from(n) + delta).ok()
}

#[derive(Debug, Clone, Default)]
pub struct Ahead {
    head: LineMap,
    base: LineMap,
    removed: HashMap<String, HashSet<u32>>,
    pub rewritten: bool,
    pub lines: usize,
}

impl Ahead {
    pub fn new(host: &Diff, local: &Diff, head: LineMap, base: LineMap, rewritten: bool) -> Self {
        let mut removed: HashMap<String, HashSet<u32>> = HashMap::new();
        for f in &host.files {
            let lines = f.hunks.iter().flat_map(|h| &h.lines).filter(|l| l.kind == LineKind::Removed);
            removed.entry(f.path.clone()).or_default().extend(lines.filter_map(|l| l.old_no));
        }
        let mut ahead = Self { head, base, removed, rewritten, lines: 0 };
        ahead.lines = local
            .files
            .iter()
            .flat_map(|f| f.hunks.iter().flat_map(|h| &h.lines).map(move |l| (f, l)))
            .filter(|(f, l)| ahead.unpushed(&f.path, l.kind, l.old_no, l.new_no))
            .count();
        ahead
    }

    pub fn moved(head: LineMap, base: LineMap) -> Self {
        Self { head, base, ..Self::default() }
    }

    pub fn unpushed(&self, path: &str, kind: LineKind, old_no: Option<u32>, new_no: Option<u32>) -> bool {
        match kind {
            LineKind::Context => false,
            LineKind::Added => new_no.is_some_and(|n| self.head.back(path, n).is_none()),
            LineKind::Removed => old_no.is_some_and(|n| match self.base.back(path, n) {
                None => true,
                Some((p, m)) => !self.removed.get(&p).is_some_and(|s| s.contains(&m)),
            }),
        }
    }

    pub fn to_local(&self, a: &InlineAnchor) -> Option<InlineAnchor> {
        self.carry(a, false)
    }

    pub fn to_host(&self, a: &InlineAnchor) -> Option<InlineAnchor> {
        self.carry(a, true)
    }

    fn carry(&self, a: &InlineAnchor, back: bool) -> Option<InlineAnchor> {
        let side = |map: &LineMap, n: u32| if back { map.back(&a.path, n) } else { map.forward(&a.path, n) };
        let mut out = a.clone();
        out.start_to = a.start_to.and_then(|s| side(&self.head, s)).map(|(_, n)| n);
        out.start_from = a.start_from.and_then(|s| side(&self.base, s)).map(|(_, n)| n);
        match (a.to, a.from) {
            (Some(to), from) => {
                let (path, to) = side(&self.head, to)?;
                out.path = path;
                out.to = Some(to);
                out.from = from.and_then(|f| side(&self.base, f)).map(|(_, n)| n);
            }
            (None, Some(from)) => {
                let (path, from) = side(&self.base, from)?;
                out.path = path;
                out.from = Some(from);
            }
            (None, None) => {}
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{Scope, parse};

    fn map(text: &str) -> LineMap {
        LineMap::from_diff(&parse(text, Scope::Staged))
    }

    const INSERTED: &str = "\
diff --git a/f b/f
--- a/f
+++ b/f
@@ -5,0 +6,2 @@
+x
+y
";

    const REPLACED: &str = "\
diff --git a/f b/f
--- a/f
+++ b/f
@@ -3,2 +3 @@
-a
-b
+c
";

    #[test]
    fn an_insertion_moves_what_is_under_it_and_nothing_above() {
        let m = map(INSERTED);
        assert_eq!(m.forward("f", 5), Some(("f".into(), 5)));
        assert_eq!(m.forward("f", 6), Some(("f".into(), 8)));
        assert_eq!(m.back("f", 6), None, "an inserted line was not there before");
        assert_eq!(m.back("f", 8), Some(("f".into(), 6)));
        assert_eq!(m.forward("other", 9), Some(("other".into(), 9)), "a file the diff never names");
    }

    #[test]
    fn a_replaced_run_is_gone_both_ways_and_shifts_what_follows() {
        let m = map(REPLACED);
        assert_eq!(m.forward("f", 3), None);
        assert_eq!(m.forward("f", 4), None);
        assert_eq!(m.forward("f", 5), Some(("f".into(), 4)));
        assert_eq!(m.back("f", 3), None);
        assert_eq!(m.back("f", 4), Some(("f".into(), 5)));
        assert_eq!(m.back("f", 2), Some(("f".into(), 2)));
    }

    fn ahead() -> Ahead {
        let host = parse(
            "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,3 @@\n a\n+pushed\n-gone\n+b\n",
            Scope::PullRequest(1),
        );
        let local = parse(
            "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,5 @@\n a\n+pushed\n-gone\n+b\n+new\n+newer\n",
            Scope::PullRequest(1),
        );
        Ahead::new(
            &host,
            &local,
            map("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -3,0 +4,2 @@\n+new\n+newer\n"),
            LineMap::default(),
            false,
        )
    }

    #[test]
    fn only_the_lines_the_host_has_not_got_are_unpushed() {
        let a = ahead();
        assert!(!a.unpushed("f", LineKind::Added, None, Some(2)));
        assert!(!a.unpushed("f", LineKind::Removed, Some(2), None), "the host's diff removes it too");
        assert!(a.unpushed("f", LineKind::Added, None, Some(4)));
        assert!(a.unpushed("f", LineKind::Added, None, Some(5)));
        assert!(!a.unpushed("f", LineKind::Context, Some(1), Some(1)));
        assert_eq!(a.lines, 2);
    }

    #[test]
    fn a_removal_the_host_does_not_make_is_unpushed() {
        let host =
            parse("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-x\n+y\n", Scope::PullRequest(1));
        let a = Ahead::new(&host, &host, LineMap::default(), LineMap::default(), false);
        assert!(!a.unpushed("f", LineKind::Removed, Some(1), None));
        assert!(a.unpushed("f", LineKind::Removed, Some(7), None));
    }

    #[test]
    fn comments_are_carried_to_where_their_line_is_now_and_back() {
        let none = Diff { scope: Scope::Staged, files: Vec::new() };
        let a = Ahead::new(&none, &none, map(INSERTED), LineMap::default(), false);
        let host = InlineAnchor::line("f", Some(7), None);
        let local = a.to_local(&host).unwrap();
        assert_eq!(local.to, Some(9));
        assert_eq!(a.to_host(&local), Some(host));
        assert_eq!(a.to_host(&InlineAnchor::line("f", Some(6), None)), None, "not on the host yet");
        let old = InlineAnchor::line("f", None, Some(6));
        assert_eq!(a.to_local(&old), Some(old.clone()), "the base did not move");
    }
}
