//! The order a person gave their repositories. It names more than is listed at a time: one that is hidden, or
//! was not used for long, has its place when it is back. One it does not name yet comes last.

use serde::Deserialize;

use crate::config::RepoRef;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Order(Vec<RepoRef>);

impl Order {
    pub fn named(&self) -> &[RepoRef] {
        &self.0
    }

    fn place(&self, repo: &RepoRef) -> Option<usize> {
        self.0.iter().position(|r| r.same(repo))
    }

    /// What a list is sorted by, one that keeps equals as they stood: those it does not name come last.
    pub fn rank(&self, repo: &RepoRef) -> usize {
        self.place(repo).unwrap_or(usize::MAX)
    }

    /// Names all of `listed`, which stand as it has them, so that whatever joins them comes after.
    pub fn keep(&mut self, listed: &[RepoRef]) {
        for repo in listed {
            if self.place(repo).is_none() {
                self.0.push(repo.clone());
            }
        }
    }

    /// The one at `from` of `listed` goes to `to`. Every other keeps its place among the rest, those that are
    /// not listed too.
    pub fn put(&mut self, listed: &[RepoRef], from: usize, to: usize) {
        self.keep(listed);
        let (Some(repo), Some(beside)) = (listed.get(from), listed.get(to)) else { return };
        if repo.same(beside) {
            return;
        }
        self.0.retain(|r| !r.same(repo));
        let at = self.place(beside).map_or(self.0.len(), |at| at + usize::from(from < to));
        self.0.insert(at, repo.clone());
    }

    /// `new` is what `old` is called from now on.
    pub fn rename(&mut self, old: &RepoRef, new: &RepoRef) {
        if let Some(at) = self.place(old) {
            self.0.retain(|r| r.same(old) || !r.same(new));
            let at = self.place(old).unwrap_or(at);
            self.0[at] = new.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, edit_order_in, hide_repo_in, show_repo_in};
    use crate::forge::ProviderKind;
    use proptest::prelude::*;

    fn repo(n: usize) -> RepoRef {
        RepoRef { provider: Some(ProviderKind::GitHub), workspace: "team".into(), repo: format!("r{n}") }
    }

    /// What a person does to a list: an index picks among those it can be done to.
    #[derive(Debug, Clone)]
    enum Act {
        Drag(prop::sample::Index, prop::sample::Index),
        /// Dragged, and put back before it was let go.
        Cancel,
        Hide(prop::sample::Index),
        Show(prop::sample::Index),
        /// One that was never listed joins.
        Join,
        Restart,
    }

    fn acts() -> impl Strategy<Value = Vec<Act>> {
        let ix = any::<prop::sample::Index>;
        let act = prop_oneof![
            4 => (ix(), ix()).prop_map(|(a, b)| Act::Drag(a, b)),
            1 => Just(Act::Cancel),
            2 => ix().prop_map(Act::Hide),
            2 => ix().prop_map(Act::Show),
            2 => Just(Act::Join),
            2 => Just(Act::Restart),
        ];
        prop::collection::vec(act, 1..14)
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..Default::default() })]

        /// The law of the order: of every two repositories, the one that stands first goes on doing so until one
        /// of the two is dragged past the other. Hiding one, showing it again, a new one and a restart change
        /// nothing in that, and a new one comes last.
        #[test]
        fn only_a_drag_moves_anything(start in 1..6usize, acts in acts()) {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("config.toml");
            // Every other one is cloned, and stays in the file while it is hidden.
            let cloned = |n: usize| n.is_multiple_of(2);
            (0..20).filter(|n| cloned(*n)).for_each(|n| {
                std::fs::create_dir_all(dir.path().join(format!("r{n}/.git"))).unwrap();
            });
            let entry = |n: usize| {
                let at = dir.path().join(format!("r{n}"));
                let path = if cloned(n) { format!("path = {:?}\n", at.display().to_string()) } else { String::new() };
                format!("[[repos]]\nprovider = \"github\"\nworkspace = \"team\"\nrepo = \"r{n}\"\n{path}\n")
            };
            let append = |n: usize| {
                let text = std::fs::read_to_string(&path).unwrap();
                std::fs::write(&path, text + "\n" + &entry(n)).unwrap();
            };
            let first: String = (0..start).map(entry).collect();
            std::fs::write(&path, format!("# mine\n[ui]\ntheme = \"paper\"\n\n{first}")).unwrap();
            // What a list on paper holds: every repository in its place, and whether it is hidden.
            let mut paper: Vec<(usize, bool)> = (0..start).map(|n| (n, false)).collect();
            let load = || Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let mut order = load().ui.order;
            for act in acts {
                let listed: Vec<usize> = paper.iter().filter(|(_, gone)| !gone).map(|(n, _)| *n).collect();
                let shown: Vec<RepoRef> = listed.iter().map(|n| repo(*n)).collect();
                match act {
                    Act::Drag(from, to) if !listed.is_empty() => {
                        let (from, to) = (from.index(listed.len()), to.index(listed.len()));
                        order = edit_order_in(&path, |o| o.put(&shown, from, to)).unwrap();
                        let at = |p: &[(usize, bool)], n: usize| p.iter().position(|(m, _)| *m == n).unwrap();
                        let (it, beside) = (listed[from], listed[to]);
                        if it != beside {
                            let one = paper.remove(at(&paper, it));
                            let at = at(&paper, beside) + usize::from(from < to);
                            paper.insert(at, one);
                        }
                    }
                    Act::Drag(..) | Act::Cancel => {}
                    Act::Hide(ix) if !listed.is_empty() => {
                        // As the app does before it lets one go.
                        order = edit_order_in(&path, |o| o.keep(&shown)).unwrap();
                        let gone = listed[ix.index(listed.len())];
                        hide_repo_in(&path, &repo(gone)).unwrap();
                        paper.iter_mut().find(|(n, _)| *n == gone).unwrap().1 = true;
                    }
                    Act::Show(ix) => {
                        let hidden: Vec<usize> = paper.iter().filter(|(_, g)| *g).map(|(n, _)| *n).collect();
                        if !hidden.is_empty() {
                            let back = hidden[ix.index(hidden.len())];
                            match cloned(back) {
                                true => show_repo_in(&path, &repo(back)).unwrap(),
                                false => append(back),
                            }
                            paper.iter_mut().find(|(n, _)| *n == back).unwrap().1 = false;
                        }
                    }
                    Act::Hide(_) => {}
                    Act::Join => {
                        let new = paper.len();
                        append(new);
                        paper.push((new, false));
                    }
                    Act::Restart => order = load().ui.order,
                }
                let config = load();
                let mut seen: Vec<RepoRef> = config.shown().map(|p| p.repo.clone()).collect();
                seen.sort_by_key(|r| order.rank(r));
                let want: Vec<RepoRef> = paper.iter().filter(|(_, g)| !g).map(|(n, _)| repo(*n)).collect();
                prop_assert_eq!(&seen, &want);
                prop_assert_eq!(config.ui.theme.as_deref(), Some("paper"));
                prop_assert!(std::fs::read_to_string(&path).unwrap().contains("# mine"));
            }
        }

        /// A new name stands where the old one stood, and is there once.
        #[test]
        fn a_new_name_keeps_the_place(n in 1..8usize, old: prop::sample::Index, knew in any::<Option<prop::sample::Index>>()) {
            let names: Vec<RepoRef> = (0..n).map(repo).collect();
            let old = old.index(n);
            let new = knew.map_or(repo(n), |k| repo(k.index(n)));
            let mut order = Order(names.clone());
            order.rename(&names[old], &new);
            let mut want = names.clone();
            want.retain(|r| r.same(&names[old]) || !r.same(&new));
            want.iter_mut().filter(|r| r.same(&names[old])).for_each(|r| *r = new.clone());
            prop_assert_eq!(order.0, want);
        }
    }
}
