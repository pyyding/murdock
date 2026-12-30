//! Law: a row is marked as a base where another row lands on it and it has more than `MAX_STACK_RUN` commits that
//! no other branch has, unless it was tracked by hand and has one stacked on it, and
//! nowhere else.
//!
//! Source: `docs/stacking-model.md` 21.
//! Domain: up to five branches, each cut from trunk or from any before it, of a few commits or about the limit, some
//! with another merged in, pushed or not, landed on trunk here, on origin or on neither; tracked or with an open
//! pull request, which a sync took into the record or not yet.
//! Reference: git asked for each branch alone (`Git::holds`).
//! Production path: the list (`stack::branch_states`), which does not ask where commits over trunk settle it.
//! Prove it rejects: it fails when a branch that trunk holds is not asked for either, when the limit is one off, and when
//! what is stacked here is not looked at.

mod oracle;
mod support;

use murdock_core::forge::fake::{FakeForge, opens};
use murdock_core::forge::{Forge, ProviderKind};
use murdock_core::stack::{Store, adopt, branch_states, state::MAX_STACK_RUN, track};
use proptest::prelude::*;
use std::fmt::Write as _;
use support::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Landed {
    No,
    Here,
    Origin,
}

#[derive(Debug, Clone)]
struct Made {
    /// Counted back from it; nothing that far back is trunk.
    onto: usize,
    commits: usize,
    /// The one this far before what it was cut from is merged into it.
    takes: Option<usize>,
    pushed: bool,
    landed: Landed,
    tracked: bool,
}

fn made() -> impl Strategy<Value = Made> {
    let onto = prop_oneof![4 => Just(1usize), 1 => 0..4usize];
    let commits = prop_oneof![1 => 1..3usize, 2 => MAX_STACK_RUN - 1..MAX_STACK_RUN + 3];
    let takes = prop::option::weighted(0.2, 1..3usize);
    let landed = prop_oneof![3 => Just(Landed::No), 1 => Just(Landed::Here), 1 => Just(Landed::Origin)];
    (onto, commits, takes, any::<bool>(), landed, any::<bool>()).prop_map(
        |(onto, commits, takes, pushed, landed, tracked)| Made {
            onto,
            commits,
            takes,
            pushed,
            landed,
            tracked,
        },
    )
}

/// Which branch the `n`th was cut from.
fn under(of: &[Made], n: usize) -> Option<usize> {
    n.checked_sub(of[n].onto).filter(|_| of[n].onto > 0)
}

/// All the commits and refs in one go: a process for each commit would be a hundred a case.
fn stream(of: &[Made], main: &str) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let (mut out, mut mark) = (String::new(), 0);
    let mut commit = |out: &mut String, on: &str, from: &str, merge: Option<&String>| {
        mark += 1;
        let merge = merge.map(|m| format!("merge {m}\n")).unwrap_or_default();
        write!(
            out,
            "commit {on}\nmark :{mark}\ncommitter T <t@example.com> {now} +0000\ndata 1\nx\nfrom {from}\n{merge}\
             M 100644 inline f{mark}\ndata 1\nx\n"
        )
        .unwrap();
        format!(":{mark}")
    };
    let mut tips: Vec<String> = Vec::new();
    let (mut here, mut origin) = (main.to_string(), main.to_string());
    for (n, m) in of.iter().enumerate() {
        let from = under(of, n);
        let mut tip = from.map_or(main.to_string(), |p| tips[p].clone());
        let mut takes = m.takes.and_then(|back| from?.checked_sub(back)).map(|t| tips[t].clone());
        for _ in 0..m.commits {
            tip = commit(&mut out, &format!("refs/heads/b{n}"), &tip, takes.take().as_ref());
        }
        if m.pushed {
            write!(out, "reset refs/remotes/origin/b{n}\nfrom {tip}\n\n").unwrap();
        }
        match m.landed {
            Landed::No => {}
            Landed::Here => here = commit(&mut out, "refs/heads/main", &here, Some(&tip)),
            Landed::Origin => origin = commit(&mut out, "refs/remotes/origin/main", &origin, Some(&tip)),
        }
        tips.push(tip);
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 32).max(16), ..oracle::config() })]

    #[test]
    fn a_base_is_what_others_land_on_with_a_long_run_of_its_own(of in prop::collection::vec(made(), 2..6)) {
        let (dir, work, git) = repo();
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let main = sh(&work, &["rev-parse", "main"]);
        sh(&work, &["checkout", "-q", "--detach"]);
        let said = dir.path().join("said");
        std::fs::write(&said, stream(&of, &main)).unwrap();
        let mut import = std::process::Command::new("git");
        import.arg("-C").arg(&work).args(["fast-import", "--quiet"]).stdin(std::fs::File::open(&said).unwrap());
        prop_assert!(import.status().unwrap().success());
        for n in 0..of.len() {
            let (name, parent) = (format!("b{n}"), under(&of, n).map_or("main".into(), |p| format!("b{p}")));
            if !of[n].tracked || track(&git, &name, &parent).is_err() {
                forge.create_pr(&opens(&name, &parent)).unwrap();
            }
        }
        if of[0].pushed {
            adopt(&git, &forge).unwrap();
        }
        let store = Store::load(&git).unwrap();
        let rows = branch_states(&git, &forge, &store, &[]).unwrap();
        prop_assert!(rows.len() >= of.len(), "{rows:?}");
        for row in &rows {
            let landed_on = rows.iter().any(|r| r.parent.as_ref() == Some(&row.branch));
            let own = git.holds(&row.branch).unwrap().own;
            let by_hand = |b: &String| store.get(b).is_some_and(|t| !t.adopted);
            let linked = by_hand(&row.branch) && store.branches.values().any(|t| t.parent == row.branch);
            prop_assert_eq!(row.base, landed_on && !linked && own > MAX_STACK_RUN, "{} has {} of its own", &row.branch, own);
        }
    }
}
