//! Law: two copies of the stack store saved one after the other keep both copies' changes
//! (`stack::Store::save`).
//!
//! Source: `docs/stacking-model.md` decision 13 — a save writes its own changes field by field
//! over what the ref holds by then, "a title typed while a rebase ran and the base that rebase
//! recorded both stay"; "a branch either side let go of is gone, whatever the other wrote on it";
//! a dismissal is one value, so the later save's answer stands (`docs/oracle.md` 2026-12-05).
//! Domain: a stored start of up to four branches, two copies loaded from it, each edited —
//! parent, base, title, description, upstream, a branch added or let go, a dismissal set or
//! cleared, a merged branch kept or not, `opens_onto` — then saved, the second over the first.
//! Reference: `three_way` below, written from those sentences.
//! Production path: `murdock_core::stack::Store::{load, save}` on a real repository's
//! `refs/murdock/data`, the path every stack write takes.
//! Prove it rejects: `the_reference_tells_a_lost_change_apart`.

mod oracle;

use std::collections::BTreeMap;
use std::process::Command;

use murdock_core::forge::Member;
use murdock_core::git::Git;
use murdock_core::stack::placed::OnHost;
use murdock_core::stack::{LetGo, NotHere, Pushed, Store, Tracked, Upstream};
use proptest::prelude::*;

const NAMES: [&str; 4] = ["a", "b", "c", "d"];
const VALUES: [&str; 3] = ["x", "y", "z"];

fn tracked(parent: &str) -> Tracked {
    Tracked { parent: parent.into(), base: "x".into(), ..Default::default() }
}

#[derive(Debug, Clone)]
enum Edit {
    Parent(usize, usize),
    Base(usize, usize),
    Title(usize, Option<usize>),
    Description(usize, Option<usize>),
    Reviewers(usize, Option<usize>),
    Upstream(usize, Option<usize>),
    Pushed(usize, Option<usize>),
    NotHere(usize, Option<usize>),
    OnHost(usize, Option<usize>),
    InWorktree(usize, Option<usize>),
    Add(usize, usize),
    LetGo(usize),
    Dismiss(usize, usize),
    Undismiss(usize),
    OpensOnto(Option<usize>),
    Kept(usize, Option<usize>),
    Under(usize, Option<usize>),
}

fn edit() -> impl Strategy<Value = Edit> {
    let b = 0..NAMES.len();
    let v = 0..VALUES.len();
    prop_oneof![
        (b.clone(), v.clone()).prop_map(|(b, v)| Edit::Parent(b, v)),
        (b.clone(), v.clone()).prop_map(|(b, v)| Edit::Base(b, v)),
        (b.clone(), prop::option::of(v.clone())).prop_map(|(b, v)| Edit::Title(b, v)),
        (b.clone(), prop::option::of(v.clone())).prop_map(|(b, v)| Edit::Description(b, v)),
        (b.clone(), prop::option::of(v.clone())).prop_map(|(b, v)| Edit::Reviewers(b, v)),
        (b.clone(), prop::option::of(v.clone())).prop_map(|(b, v)| Edit::Upstream(b, v)),
        (b.clone(), prop::option::of(v.clone())).prop_map(|(b, v)| Edit::Pushed(b, v)),
        (b.clone(), prop::option::of(v.clone())).prop_map(|(b, v)| Edit::NotHere(b, v)),
        (b.clone(), prop::option::of(v.clone())).prop_map(|(b, v)| Edit::OnHost(b, v)),
        (b.clone(), prop::option::of(v.clone())).prop_map(|(b, v)| Edit::InWorktree(b, v)),
        (b.clone(), v.clone()).prop_map(|(b, v)| Edit::Add(b, v)),
        b.clone().prop_map(Edit::LetGo),
        (b.clone(), v.clone()).prop_map(|(b, v)| Edit::Dismiss(b, v)),
        b.clone().prop_map(Edit::Undismiss),
        (b.clone(), prop::option::of(v.clone())).prop_map(|(b, v)| Edit::Kept(b, v)),
        (b, prop::option::of(v.clone())).prop_map(|(b, v)| Edit::Under(b, v)),
        prop::option::of(v).prop_map(Edit::OpensOnto),
    ]
}

fn apply(s: &mut Store, edits: &[Edit]) {
    let val = |v: usize| VALUES[v].to_string();
    for e in edits {
        match *e {
            Edit::Parent(b, v) => s.branches.get_mut(NAMES[b]).into_iter().for_each(|t| t.parent = val(v)),
            Edit::Base(b, v) => s.branches.get_mut(NAMES[b]).into_iter().for_each(|t| t.base = val(v)),
            Edit::Title(b, v) => s.branches.get_mut(NAMES[b]).into_iter().for_each(|t| t.title = v.map(val)),
            Edit::Description(b, v) => {
                s.branches.get_mut(NAMES[b]).into_iter().for_each(|t| t.description = v.map(val))
            }
            Edit::Reviewers(b, v) => {
                let one = |v: usize| Member { id: val(v), name: val(v), avatar: None, handle: val(v) };
                let who = v.map(|v| vec![one(v)]);
                s.branches.get_mut(NAMES[b]).into_iter().for_each(|t| t.reviewers.clone_from(&who))
            }
            Edit::Upstream(b, v) => s
                .branches
                .get_mut(NAMES[b])
                .into_iter()
                .for_each(|t| t.upstream = v.map(|v| Upstream::at(NAMES[b], &val(v)))),
            Edit::Pushed(b, v) => {
                let one = v.map(|v| Pushed { commit: val(v), over: None });
                let all: Vec<Pushed> = one.into_iter().collect();
                s.branches.get_mut(NAMES[b]).into_iter().for_each(|t| t.pushed.clone_from(&all))
            }
            Edit::NotHere(b, v) => {
                let at = v.map(|v| NotHere {
                    fold: val(v),
                    from: "x".into(),
                    folded: "b".into(),
                    had: vec![val(v)],
                });
                s.branches.get_mut(NAMES[b]).into_iter().for_each(|t| t.not_here.clone_from(&at))
            }
            Edit::OnHost(b, v) => {
                let on = v.map(|v| OnHost { pr: 7, onto: val(v) });
                s.branches.get_mut(NAMES[b]).into_iter().for_each(|t| t.on_host.clone_from(&on))
            }
            Edit::InWorktree(b, v) => {
                let at = v.map(|v| v as u64);
                s.branches.get_mut(NAMES[b]).into_iter().for_each(|t| t.in_worktree = at)
            }
            Edit::Add(b, v) => {
                s.branches.entry(NAMES[b].into()).or_insert_with(|| tracked(VALUES[v]));
            }
            Edit::LetGo(b) => {
                s.branches.remove(NAMES[b]);
            }
            Edit::Dismiss(b, v) => {
                s.dismissed.insert(NAMES[b].into(), val(v));
            }
            Edit::Undismiss(b) => {
                s.dismissed.remove(NAMES[b]);
            }
            Edit::Kept(b, v) => {
                s.kept.remove(NAMES[b]);
                s.kept.extend(v.map(|v| (NAMES[b].to_string(), v as u64)));
            }
            Edit::Under(b, v) => {
                let went = |v| LetGo { branch: val(v), base: String::new(), made: Vec::new() };
                s.let_go.remove(NAMES[b]);
                s.let_go.extend(v.map(|v| (NAMES[b].to_string(), went(v))));
            }
            Edit::OpensOnto(v) => s.opens_onto = v.map(val),
        }
    }
}

/// Field by field: what the second copy changed since the read, over what the first wrote. A
/// branch either side let go of is gone. A branch both added is the second's, keeping what only
/// the first wrote on it.
fn three_way(read: &Store, first: &Store, second: &Store) -> Store {
    fn pick<T: Clone + PartialEq>(r: &T, mine: &T, theirs: &T) -> T {
        if mine != r { mine.clone() } else { theirs.clone() }
    }
    let mut out = Store::default();
    let names: std::collections::BTreeSet<&String> =
        read.branches.keys().chain(first.branches.keys()).chain(second.branches.keys()).collect();
    for b in names {
        let (r, t, m) = (read.branches.get(b), first.branches.get(b), second.branches.get(b));
        let kept = match (r, t, m) {
            (Some(_), None, _) | (Some(_), _, None) => None,
            (Some(r), Some(t), Some(m)) => Some(Tracked {
                parent: pick(&r.parent, &m.parent, &t.parent),
                base: pick(&r.base, &m.base, &t.base),
                adopted: pick(&r.adopted, &m.adopted, &t.adopted),
                upstream: pick(&r.upstream, &m.upstream, &t.upstream),
                pushed: pick(&r.pushed, &m.pushed, &t.pushed),
                seen: pick(&r.seen, &m.seen, &t.seen),
                kept: pick(&r.kept, &m.kept, &t.kept),
                not_here: pick(&r.not_here, &m.not_here, &t.not_here),
                on_host: pick(&r.on_host, &m.on_host, &t.on_host),
                in_worktree: pick(&r.in_worktree, &m.in_worktree, &t.in_worktree),
                title: pick(&r.title, &m.title, &t.title),
                description: pick(&r.description, &m.description, &t.description),
                reviewers: pick(&r.reviewers, &m.reviewers, &t.reviewers),
            }),
            (None, Some(t), Some(m)) => Some(Tracked {
                upstream: m.upstream.clone().or(t.upstream.clone()),
                pushed: if m.pushed.is_empty() { t.pushed.clone() } else { m.pushed.clone() },
                seen: if m.seen.is_empty() { t.seen.clone() } else { m.seen.clone() },
                kept: m.kept.clone().or(t.kept.clone()),
                not_here: m.not_here.clone().or(t.not_here.clone()),
                on_host: m.on_host.clone().or(t.on_host.clone()),
                in_worktree: m.in_worktree.or(t.in_worktree),
                title: m.title.clone().or(t.title.clone()),
                description: m.description.clone().or(t.description.clone()),
                reviewers: m.reviewers.clone().or(t.reviewers.clone()),
                ..m.clone()
            }),
            (None, x, y) => y.or(x).cloned(),
        };
        if let Some(k) = kept {
            out.branches.insert(b.clone(), k);
        }
    }
    out.dismissed = each(&read.dismissed, &first.dismissed, &second.dismissed);
    out.kept = each(&read.kept, &first.kept, &second.kept);
    out.let_go = each(&read.let_go, &first.let_go, &second.let_go);
    out.opens_onto = pick(&read.opens_onto, &second.opens_onto, &first.opens_onto);
    out
}

/// For each name the second copy's answer where it gave one since the read, else the first's.
fn each<T: Clone + PartialEq>(
    read: &BTreeMap<String, T>,
    first: &BTreeMap<String, T>,
    second: &BTreeMap<String, T>,
) -> BTreeMap<String, T> {
    let names = NAMES.iter().map(|b| b.to_string());
    let answer = |b: &String| {
        let (r, t, m) = (read.get(b), first.get(b), second.get(b));
        if m != r { m.cloned() } else { t.cloned() }
    };
    names.filter_map(|b| Some((b.clone(), answer(&b)?))).collect()
}

fn repo() -> (tempfile::TempDir, Git) {
    let dir = tempfile::tempdir().unwrap();
    let ok = Command::new("git").args(["init", "-q", "-b", "main"]).arg(dir.path()).status().unwrap();
    assert!(ok.success());
    let git = Git::open(dir.path()).unwrap();
    (dir, git)
}

type Content = (
    BTreeMap<String, Tracked>,
    BTreeMap<String, String>,
    BTreeMap<String, u64>,
    BTreeMap<String, LetGo>,
    Option<String>,
);

fn content(s: &Store) -> Content {
    (s.branches.clone(), s.dismissed.clone(), s.kept.clone(), s.let_go.clone(), s.opens_onto.clone())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 256, ..oracle::config() })]

    #[test]
    fn two_copies_saved_in_turn_keep_both_copies_changes(
        start in prop::collection::vec(edit(), 0..6),
        first_edits in prop::collection::vec(edit(), 0..5),
        second_edits in prop::collection::vec(edit(), 0..5),
    ) {
        let (_dir, git) = repo();
        let mut s = Store::load(&git).unwrap();
        apply(&mut s, &start);
        s.save(&git, "start").unwrap();
        let read = Store::load(&git).unwrap();
        let (mut first, mut second) = (read.clone(), read.clone());
        apply(&mut first, &first_edits);
        apply(&mut second, &second_edits);
        let want = three_way(&read, &first, &second);
        first.save(&git, "first").unwrap();
        second.save(&git, "second").unwrap();
        let got = Store::load(&git).unwrap();
        prop_assert_eq!(content(&got), content(&want));
    }
}

#[test]
fn the_reference_tells_a_lost_change_apart() {
    let mut read = Store::default();
    read.branches.insert("a".into(), tracked("main"));
    let mut first = read.clone();
    first.branches.get_mut("a").unwrap().base = "y".into();
    let mut second = read.clone();
    second.branches.get_mut("a").unwrap().title = Some("typed".into());
    let both = three_way(&read, &first, &second);
    assert_eq!(both.branches["a"].base, "y", "the rebase's base stays");
    assert_eq!(both.branches["a"].title.as_deref(), Some("typed"), "the typed title stays");
    assert_ne!(content(&both), content(&second));
}
