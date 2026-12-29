use super::{
    model::{FileBlock, FileRow, PageItem, PageModel, StepPane, across, change_section},
    tree::{parent_row, repo_tree, shown_rows, tree},
};
use crate::change::{Change, DiffRow};
use crate::long_line::columns;
use gpui::{SharedString, UniformListScrollHandle, px};
use murdock_core::review::FileStatus;
use std::{cell::Cell, rc::Rc, sync::Arc};

use murdock_core::git::{Commit, CommitMessage};

#[test]
fn a_closed_file_tab_comes_back_where_it_stood() {
    let mut pane = super::StepPane { open: vec![3, 5, 7], active: Some(5), ..Default::default() };
    assert_eq!(pane.close(5), Some(1));
    assert_eq!((pane.open.as_slice(), pane.active), ([3, 7].as_slice(), Some(3)));
    pane.reopen(5, 1);
    assert_eq!((pane.open.as_slice(), pane.active), ([3, 5, 7].as_slice(), Some(5)));
    assert_eq!(pane.close(9), None, "a file with no tab was not closed");
    pane.close(3);
    pane.close(7);
    pane.reopen(7, 2);
    assert_eq!(pane.open, [5, 7], "a place past the strip's end is its end");
}

use murdock_core::review::{Scope, parse};

use crate::change::tests::local_pr;
use crate::session::{CommitDetail, Docs, DraftDetail};

const DIFF: &str = "\
diff --git a/dir/a.rs b/dir/a.rs
--- a/dir/a.rs
+++ b/dir/a.rs
@@ -1,2 +1,2 @@
-one
+ONE
 two
@@ -10,2 +10,2 @@
-ten
+TEN
 eleven
diff --git a/b.rs b/b.rs
--- a/b.rs
+++ b/b.rs
@@ -1,1 +1,1 @@
-b
+B
";

pub(super) fn of_diff(diff: &str) -> Change {
    Change::from_local_pr(DraftDetail::of(local_pr(), parse(diff, Scope::Staged), Docs::default()))
}

#[test]
fn a_file_offers_more_lines_only_where_it_hides_some() {
    let file = |head: &str, hunk: &str| format!("diff --git a/a.rs b/a.rs\n{head}\n{hunk}\n");
    let offers = |c: &Change| -> Vec<(bool, bool)> {
        c.rows
            .iter()
            .filter_map(|r| if let DiffRow::Hunk { grow, .. } = r { Some(*grow) } else { None })
            .collect()
    };
    let new = file("new file mode 100644\n--- /dev/null\n+++ b/a.rs", "@@ -0,0 +1,2 @@\n+one\n+two");
    let gone = file("deleted file mode 100644\n--- a/a.rs\n+++ /dev/null", "@@ -1,2 +0,0 @@\n-one\n-two");
    let short = file("--- a/a.rs\n+++ b/a.rs", "@@ -1,2 +1,2 @@\n-one\n+ONE\n two");
    // Such a file is shown whole, with no heading over it.
    for diff in [new, gone, short] {
        let c = of_diff(&diff);
        assert_eq!(offers(&c), [], "{diff}");
        let line = c.rows.iter().position(|r| matches!(r, DiffRow::Line { .. })).unwrap();
        assert!(c.hunk_of(line).is_some(), "its lines are still of a hunk: {diff}");
    }
    let hunk = "@@ -5,7 +5,7 @@\n l5\n l6\n l7\n-l8\n+L8\n l9\n l10\n l11";
    let mut c = of_diff(&file("--- a/a.rs\n+++ b/a.rs", hunk));
    assert_eq!(offers(&c), [(true, true)]);
    let lines: String = (1..=11).map(|n| if n == 8 { "L8\n".into() } else { format!("l{n}\n") }).collect();
    assert!(c.expand(0, 0, false, &lines), "nothing came, and there is one offer less");
    assert_eq!(offers(&c), [(true, false)]);
    assert!(c.expand(0, 0, true, &lines));
    assert_eq!(offers(&c), [], "all of it is shown");
}

/// The first line at or under each stop.
fn stops(c: &Change) -> Vec<u32> {
    let rows: Vec<usize> = (0..c.rows.len()).collect();
    let no = |at: usize| {
        c.rows[at..].iter().find_map(|r| {
            if let DiffRow::Line { old_no, new_no, .. } = r { old_no.or(*new_no) } else { None }
        })
    };
    c.stops(&rows).into_iter().filter_map(no).collect()
}

/// It is one change, so there is nothing further down to stop at.
#[test]
fn a_new_file_has_one_stop_its_top() {
    let added: String = (1..=60).map(|n| format!("+l{n}\n")).collect();
    let head = "diff --git a/a.rs b/a.rs\nnew file mode 100644\n--- /dev/null\n+++ b/a.rs";
    assert_eq!(stops(&of_diff(&format!("{head}\n@@ -0,0 +1,60 @@\n{added}"))), [1]);
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig { cases: 256, failure_persistence: None, ..Default::default() })]

    /// The law of next and previous change: however much of a file is opened, they stop where git began its parts.
    #[test]
    fn opening_a_file_moves_no_stop(
        changed in proptest::collection::btree_set(1..=90usize, 1..9),
        opens in proptest::collection::vec((0..9usize, proptest::bool::ANY), 0..8),
    ) {
        let near = |n: usize| changed.iter().any(|c| c.abs_diff(n) <= 3);
        let row = |n: usize| match changed.contains(&n) {
            true => format!("-l{n}\n+L{n}\n"),
            false => format!(" l{n}\n"),
        };
        let shown: Vec<usize> = (1..=90).filter(|n| near(*n)).collect();
        let parts: Vec<&[usize]> = shown.chunk_by(|a, b| a + 1 == *b).collect();
        let hunk = |part: &&[usize]| {
            let lines: String = part.iter().map(|n| row(*n)).collect();
            format!("@@ -{0},{1} +{0},{1} @@\n{lines}", part[0], part.len())
        };
        let hunks: String = parts.iter().map(hunk).collect();
        let mut c = of_diff(&format!("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n{hunks}"));
        let begin: Vec<u32> = parts.iter().map(|part| part[0] as u32).collect();
        proptest::prop_assert_eq!(&stops(&c), &begin);
        let new: String =
            (1..=90).map(|n| format!("{}{n}\n", if changed.contains(&n) { "L" } else { "l" })).collect();
        for (hunk, above) in opens {
            c.expand(0, hunk, above, &new);
            proptest::prop_assert_eq!(&stops(&c), &begin, "after opening {} {}", hunk, above);
        }
        c.expand_all(0, &new);
        proptest::prop_assert_eq!(&stops(&c), &begin);
    }
}

fn change() -> Change {
    of_diff(DIFF)
}

pub(crate) fn commit_change() -> Change {
    commit_of(DIFF)
}

pub(crate) fn commit_of(diff: &str) -> Change {
    let sha = "a".repeat(40);
    let diff = parse(diff, Scope::Commit(sha.clone()));
    Change::from_commit(CommitDetail {
        commit: Commit {
            sha,
            author: "Ada Lovelace".into(),
            date: "2026-09-01T10:00:00+00:00".into(),
            message: CommitMessage { subject: "Rename one and ten".into(), body: "Why.".into() },
        },
        diff,
        docs: Docs::default(),
    })
}

#[test]
fn a_commit_with_no_document_is_its_message_over_one_editor_of_every_file() {
    let c = commit_change();
    let m = PageModel::build(&c);
    assert_eq!(m.title.text, "Rename one and ten");
    assert_eq!(m.body.first().and_then(|b| b.prose()).map(|p| p.text.as_ref()), Some("Why."));
    assert!(m.eyebrow.starts_with("aaaaaaa · Ada Lovelace · "), "{}", m.eyebrow);
    assert!(matches!(m.items[..], [PageItem::Head, PageItem::Ide(0)]));
    let files = &m.sections[0].files;
    assert_eq!(files.iter().map(|f| f.path.as_ref()).collect::<Vec<_>>(), ["dir/a.rs", "b.rs"]);
    assert_eq!((files[0].added, files[0].removed), (2, 2), "both hunks of the file");
    assert!(files[0].rows.iter().all(|r| !matches!(c.rows[*r], DiffRow::File { .. })));
}

#[test]
fn the_change_is_one_editor_holding_every_file_in_the_order_the_change_lists_them() {
    let c = change();
    let s = change_section(&c);
    assert_eq!(s.files.len(), c.file_list.len());
    for (ix, block) in s.files.iter().enumerate() {
        assert_eq!(block.path, c.file_list[ix].path);
    }
    let a = &s.files[0];
    assert!(a.rows.iter().all(|r| !matches!(c.rows[*r], DiffRow::File { .. })));
    assert!(a.rows.iter().any(|r| matches!(c.rows[*r], DiffRow::Hunk { .. })));
    assert_eq!((a.added, a.removed), (2, 2), "both hunks of the file, not one step's");
    assert!(a.note.is_none());
}

#[test]
fn a_file_the_diff_carries_without_lines_says_what_it_is_instead_of_showing_nothing() {
    let binary =
        format!("{DIFF}diff --git a/logo.png b/logo.png\nBinary files a/logo.png and b/logo.png differ\n");
    let c = of_diff(&binary);
    let s = change_section(&c);
    let png = s.files.iter().find(|f| f.path == "logo.png").expect("the binary file is a file");
    assert!(png.rows.is_empty());
    assert_eq!(png.note.as_ref().map(|n| n.as_ref()), Some("Binary file"));

    let mut diff = parse(DIFF, Scope::Staged);
    assert_eq!(diff.hold_back(1), 1);
    let s = change_section(&Change::from_local_pr(DraftDetail::of(local_pr(), diff, Docs::default())));
    let b = s.files.iter().find(|f| f.path == "b.rs").expect("a file held back is a file");
    assert_eq!(b.note.as_ref().map(|n| n.as_ref()), Some("Not shown: the change is too large"));
    assert_eq!((b.added, b.removed), (1, 1));
}

#[test]
fn a_files_width_is_its_longest_line_and_a_tab_is_four_of_it() {
    assert_eq!(columns("fn main() {"), 11);
    assert_eq!(columns("\tlet x = 1;"), 14, "a tab is the four columns an editor shows");
    let s = change_section(&change());
    assert_eq!(s.files[0].widest, 6, "`eleven`, the longest line of both hunks");
    assert_eq!(s.files[1].widest, 1);
}

#[test]
fn a_file_is_pushed_no_further_than_its_longest_line() {
    let m = PageModel::of_section(change_section(&change()));
    let (panes, code) = (m.panes(), vec![UniformListScrollHandle::new()]);
    let cells = vec![Rc::new(Cell::new(px(0.)))];
    let ch = px(10.);
    let a = across(&m, &panes, &code, &cells, 0, ch);
    assert_eq!((a.at, a.max), (px(0.), px(80.)));
    cells[0].set(px(-500.));
    assert_eq!(across(&m, &panes, &code, &cells, 0, ch).at, px(-80.));
    assert_eq!(cells[0].get(), px(-80.));
    let mut shut = panes.clone();
    shut[0].active = None;
    assert_eq!(across(&m, &shut, &code, &cells, 0, ch).max, px(0.));
}

fn drawn(rows: &[FileRow]) -> Vec<String> {
    rows.iter()
        .map(|r| {
            let kind = if r.leaf { "" } else { "/" };
            format!("{}{}{kind} +{} -{} span{}", "  ".repeat(r.depth), r.label, r.added, r.removed, r.span)
        })
        .collect()
}

fn blocks(paths: &[&'static str], added: usize, removed: usize) -> Vec<FileBlock> {
    paths
        .iter()
        .map(|p| FileBlock {
            path: (*p).into(),
            name: p.rsplit('/').next().unwrap_or(p).into(),
            rows: Vec::new(),
            added,
            removed,
            widest: 0,
            note: None,
            status: FileStatus::Modified,
            unpushed: false,
            outside: false,
        })
        .collect()
}

#[test]
fn the_files_tab_lists_the_repository_folders_first_and_opens_on_the_change() {
    let files = blocks(&["src/b.rs"], 2, 1);
    let repo: Vec<SharedString> =
        ["README.md", "docs/x.md", "src/a.rs", "src/b.rs", "src/deep/c.rs", "Cargo.toml"]
            .into_iter()
            .map(SharedString::from)
            .collect();
    let rows = repo_tree(&repo, &files);
    assert_eq!(
        drawn(&rows),
        [
            "docs/ +0 -0 span1",
            "  x.md +0 -0 span0",
            "src/ +2 -1 span4",
            "  deep/ +0 -0 span1",
            "    c.rs +0 -0 span0",
            "  a.rs +0 -0 span0",
            "  b.rs +2 -1 span0",
            "Cargo.toml +0 -0 span0",
            "README.md +0 -0 span0",
        ]
    );
    assert_eq!(rows[6].file, Some(0), "the change's file is its block");
    assert_eq!(rows[5].file, None, "a file nobody opened is read when it is");
    assert!(rows[5].leaf && !rows[3].leaf);
    let shut: Vec<&str> = rows.iter().filter(|r| r.shut).map(|r| r.label.as_ref()).collect();
    assert_eq!(shut, ["docs", "deep"], "only the way to the change is open");
}

#[test]
fn a_file_outside_the_change_opens_beside_it_and_survives_a_reread() {
    let mut c = change();
    let diff = c.file_list.len();
    let ix = c.open_outside(crate::change::Outside::new(None, "lib/other.rs", "fn one() {}\nfn two() {}\n"));
    assert_eq!(ix, diff, "after the diff's files");
    assert!(c.is_outside(ix) && !c.is_outside(0));
    assert_eq!(c.diff_files(), diff);
    assert_eq!(c.open_outside(crate::change::Outside::new(None, "lib/other.rs", "")), ix, "opened once");
    let s = change_section(&c);
    assert!(s.files[ix].outside);
    assert_eq!(s.files[ix].rows.len(), 2, "every line of it");
    assert!(!s.tree.iter().any(|r| r.file == Some(ix)), "not a row of the change's tree");
    let back = |open: &[usize]| {
        super::tabs::back_to_change(
            &s,
            &StepPane { open: open.to_vec(), active: Some(ix), ..Default::default() },
        )
    };
    assert_eq!(back(&[1, ix]), Some((1, true)), "the changed file that has a tab");
    let first = s.tree.iter().find_map(|n| n.file).unwrap();
    assert_eq!(back(&[ix]), Some((first, false)), "with none open, the first of the list");
    let row = c.row_at_line(ix, Some(2));
    assert!(matches!(&c.rows[row], DiffRow::Line { text, .. } if text.whole().as_ref() == "fn two() {}"));
    assert!(s.files[ix].rows.iter().all(|row| c.hunk_of(*row).is_none()), "nothing in it changed");
    c.browse.repo =
        Some(Arc::new(["b.rs", "dir/a.rs", "lib/other.rs", "zzz.md"].map(SharedString::from).to_vec()));
    c.browse.on = true;
    let files_tab = change_section(&c);
    let leaf = |p: &str| files_tab.tree.iter().find(|r| r.leaf && r.path.as_ref() == p).map(|r| r.file);
    assert_eq!(leaf("zzz.md"), Some(None), "listed, not read");
    assert_eq!(leaf("lib/other.rs"), Some(Some(ix)), "the opened one is its block");
    assert_eq!(leaf("b.rs"), Some(Some(1)));
    let mut again = change();
    again.carry_over(&c, &[diff].into());
    assert_eq!(again.file_list.len(), diff + 1);
    assert!(again.browse.on, "the tab the reader was in");
    assert!(again.is_outside(diff));
}

#[test]
fn one_file_under_a_run_of_directories_is_one_folder_row() {
    let s = change_section(&change());
    assert_eq!(drawn(&s.tree), ["dir/ +2 -2 span1", "  a.rs +2 -2 span0", "b.rs +1 -1 span0"]);
    assert_eq!(s.files.len(), 2);
    let deep = tree(&blocks(&["src/main/java/App.java"], 1, 0));
    assert_eq!(drawn(&deep), ["src/main/java/ +1 -0 span1", "  App.java +1 -0 span0"]);
}

#[test]
fn a_folder_holds_what_branches_under_it_and_swallows_what_does_not() {
    let files = blocks(&["src/services/one.ts", "src/services/two.ts", "src/utils/u.ts", "top.md"], 1, 0);
    assert_eq!(
        drawn(&tree(&files)),
        [
            "src/ +3 -0 span5",
            "  services/ +2 -0 span2",
            "    one.ts +1 -0 span0",
            "    two.ts +1 -0 span0",
            "  utils/ +1 -0 span1",
            "    u.ts +1 -0 span0",
            "top.md +1 -0 span0",
        ]
    );
}

#[test]
fn a_step_opens_on_its_first_file_with_the_tree_open_and_the_tabs_behave() {
    let m = PageModel::of_section(change_section(&change()));
    let mut tabs = m.panes();
    assert!(tabs[0].folded.is_empty(), "a step opens with every folder showing");
    tabs[0].toggle(0);
    assert!(tabs[0].folded.contains(&0));
    tabs[0].toggle(0);
    assert!(tabs[0].folded.is_empty(), "and a second click opens it again");
    assert_eq!((tabs[0].open.as_slice(), tabs[0].active), ([0].as_slice(), Some(0)));
    tabs[0].open(1);
    assert_eq!((tabs[0].open.as_slice(), tabs[0].active), ([0, 1].as_slice(), Some(1)));
    tabs[0].cycle(1);
    assert_eq!(tabs[0].active, Some(0), "the switch goes to the file read before");
    tabs[0].cycle(-1);
    assert_eq!(tabs[0].active, Some(1));
    tabs[0].settle();
    tabs[0].close(1);
    assert_eq!((tabs[0].open.as_slice(), tabs[0].active), ([0].as_slice(), Some(0)));
    tabs[0].close(0);
    assert_eq!(tabs[0].active, None, "closing the last tab leaves the pane empty, not wrong");
}

#[test]
fn ctrl_tab_walks_the_files_in_the_order_they_were_read() {
    let mut pane = StepPane { open: vec![0, 1, 2], ..StepPane::default() };
    pane.open(0);
    pane.open(2);
    pane.open(1);
    pane.cycle(1);
    assert_eq!(pane.active, Some(2), "one press: the file before");
    pane.cycle(1);
    assert_eq!(pane.active, Some(0), "held: further back");
    pane.settle();
    pane.cycle(1);
    assert_eq!(pane.active, Some(1), "after ctrl is let go, back is the file just left");
    pane.settle();
    pane.cycle(-1);
    assert_eq!(pane.active, Some(2), "shift goes the other way: the oldest");
    pane.settle();
    pane.close(1);
    assert_eq!(pane.active, Some(2), "closing goes back to the file read before it");
}

#[test]
fn the_rows_the_tree_draws_are_the_rows_the_arrows_walk() {
    let rows = tree(&blocks(&["src/a.ts", "src/deep/b.ts", "z.md"], 1, 0));
    let mut pane = StepPane::default();
    assert_eq!(shown_rows(&rows, &pane), [0, 1, 2, 3, 4]);
    pane.toggle(2);
    assert_eq!(shown_rows(&rows, &pane), [0, 1, 2, 4], "deep/ hides its file");
    pane.toggle(0);
    assert_eq!(shown_rows(&rows, &pane), [0, 4], "src/ hides the rest of itself");
}

#[test]
fn every_row_knows_the_folder_holding_it() {
    let rows = tree(&blocks(&["src/a.ts", "src/deep/b.ts", "z.md"], 1, 0));
    assert_eq!(parent_row(&rows, 0), None, "src/ is at the top of the tree");
    assert_eq!(parent_row(&rows, 1), Some(0), "a.ts is in src/");
    assert_eq!(parent_row(&rows, 2), Some(0), "so is deep/");
    assert_eq!(parent_row(&rows, 3), Some(2), "and b.ts is in deep/");
    assert_eq!(parent_row(&rows, 4), None, "z.md is at the top too");
}

#[test]
fn a_tree_as_deep_as_a_path_can_go_is_walked_on_the_smallest_stack() {
    let n = 3000;
    let paths: Vec<SharedString> = (1..=n).map(|d| format!("{}f", "d/".repeat(d)).into()).collect();
    let rows = murdock_core::work::on_smallest_stack(|| repo_tree(&paths, &[]));
    assert_eq!(rows.len(), 2 * n);
    assert_eq!(rows.iter().map(|r| r.depth).max(), Some(n));
    assert_eq!(rows[0].span, 2 * n - 1);
}
