use super::model::{FileBlock, FileRow, Section, StepPane};
use gpui::SharedString;
use std::collections::{HashMap, HashSet};

struct Node {
    name: String,
    file: Option<usize>,
    kids: Vec<usize>,
}

struct Leaf {
    path: SharedString,
    file: Option<usize>,
    added: usize,
    removed: usize,
}

pub(super) fn tree(files: &[FileBlock]) -> Vec<FileRow> {
    let leaves: Vec<Leaf> = files
        .iter()
        .enumerate()
        .filter(|(_, f)| !f.outside)
        .map(|(i, f)| Leaf { path: f.path.clone(), file: Some(i), added: f.added, removed: f.removed })
        .collect();
    tree_of(&leaves)
}

pub(super) fn repo_tree(repo: &[SharedString], files: &[FileBlock]) -> Vec<FileRow> {
    let known: std::collections::HashMap<&str, usize> =
        files.iter().enumerate().map(|(i, f)| (f.path.as_ref(), i)).collect();
    let mut paths: Vec<&str> = repo.iter().map(|p| p.as_ref()).collect();
    // One from outside the change that is not there is gone. One the change deletes is a part of it.
    let own = files.iter().filter(|f| !f.outside).map(|f| f.path.as_ref());
    paths.extend(own.filter(|p| !repo.iter().any(|r| r == p)));
    paths.sort_by(|a, b| folders_first(a, b));
    paths.dedup();
    let leaves: Vec<Leaf> = paths
        .into_iter()
        .map(|p| {
            let file = known.get(p).copied();
            let (added, removed) = file.map_or((0, 0), |f| (files[f].added, files[f].removed));
            Leaf { path: p.to_string().into(), file, added, removed }
        })
        .collect();
    let mut rows = tree_of(&leaves);
    let shut: Vec<usize> = (0..rows.len())
        .filter(|&r| {
            !rows[r].leaf
                && !rows[r + 1..=r + rows[r].span].iter().any(|n| n.file.is_some_and(|f| !files[f].outside))
        })
        .collect();
    for r in shut {
        rows[r].shut = true;
    }
    rows
}

/// Every file of a repository that no change is laid over, all its folders shut.
pub fn whole_tree(paths: &[SharedString]) -> Vec<FileRow> {
    repo_tree(paths, &[])
}

/// The folders that are shut before anybody touched one.
pub fn shut_at_first(tree: &[FileRow]) -> HashSet<usize> {
    (0..tree.len()).filter(|row| tree[*row].shut).collect()
}

/// The row of the section's file `file`. In a repository's page the rows know no files.
pub fn row_of_file(section: &Section, file: usize) -> Option<usize> {
    let known = section.tree.iter().position(|n| n.file == Some(file));
    known.or_else(|| {
        let path = &section.files.get(file)?.path;
        section.tree.iter().position(|n| n.leaf && n.path == *path)
    })
}

/// Opens every folder over `row`.
pub fn uncover(tree: &[FileRow], row: usize, folded: &mut HashSet<usize>) {
    let mut at = row;
    while let Some(up) = parent_row(tree, at) {
        folded.remove(&up);
        at = up;
    }
}

fn folders_first(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.split('/').peekable(), b.split('/').peekable());
    loop {
        match (x.next(), y.next()) {
            (Some(p), Some(q)) => {
                let (pd, qd) = (x.peek().is_some(), y.peek().is_some());
                if pd != qd {
                    return if pd { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
                }
                match p.cmp(q) {
                    std::cmp::Ordering::Equal => continue,
                    o => return o,
                }
            }
            (a, b) => return a.is_some().cmp(&b.is_some()),
        }
    }
}

fn tree_of(files: &[Leaf]) -> Vec<FileRow> {
    let mut nodes = vec![Node { name: String::new(), file: None, kids: Vec::new() }];
    for (i, f) in files.iter().enumerate() {
        let mut at = 0;
        let mut segments = f.path.split('/').peekable();
        while let Some(seg) = segments.next() {
            let leaf = segments.peek().is_none();
            let found = (!leaf)
                .then(|| {
                    nodes[at]
                        .kids
                        .iter()
                        .rev()
                        .copied()
                        .find(|k| nodes[*k].file.is_none() && nodes[*k].name == seg)
                })
                .flatten();
            at = match found {
                Some(k) => k,
                None => {
                    nodes.push(Node { name: seg.to_string(), file: leaf.then_some(i), kids: Vec::new() });
                    let k = nodes.len() - 1;
                    nodes[at].kids.push(k);
                    k
                }
            };
        }
    }
    let mut out = Vec::new();
    for kid in nodes[0].kids.clone() {
        emit(&nodes, kid, files, &mut out);
    }
    number(&mut out);
    out
}

/// Gives each row its place among those in the same folder.
fn number(rows: &mut [FileRow]) {
    let mut todo = vec![(0, rows.len())];
    while let Some((start, end)) = todo.pop() {
        let next = |at: &usize| Some(at + rows[*at].span + 1).filter(|at| *at < end);
        let kids: Vec<usize> = std::iter::successors(Some(start).filter(|at| *at < end), next).collect();
        for (n, &kid) in kids.iter().enumerate() {
            rows[kid].among = (n + 1, kids.len());
            todo.push((kid + 1, kid + 1 + rows[kid].span));
        }
    }
}

/// Which of the rows that show, `rows`, the keys are on: the last one they came to or the file in front, and the
/// folder it is in where that is shut.
pub fn stands_at(section: &Section, open: &StepPane, rows: &[usize]) -> Option<usize> {
    let row = open.cursor.or_else(|| row_of_file(section, open.active?)).unwrap_or(0);
    rows.iter().rposition(|r| *r <= row)
}

/// Whether a file's name is told from its neighbours by its end: more of its start than of its end is the same.
fn told_by_the_end(name: &str, beside: &[&str]) -> bool {
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| {
        a.zip(b).take_while(|(a, b)| a == b).count()
    };
    let start = beside.iter().map(|b| same(&mut name.chars(), &mut b.chars())).max().unwrap_or(0);
    let end = beside.iter().map(|b| same(&mut name.chars().rev(), &mut b.chars().rev())).max().unwrap_or(0);
    start > end
}

/// `at` and everything under it as rows, each folder before what it holds and a folder with
/// one folder in it on one line. A path is as deep as the repository's folders, so the walk keeps
/// its own stack; a folder's span and sums are put in as the rows after it are.
fn emit(nodes: &[Node], at: usize, files: &[Leaf], out: &mut Vec<FileRow>) {
    let mut todo = vec![(at, String::new(), 0, false)];
    // The folders still open: their row, and their depth.
    let mut folders: Vec<(usize, usize)> = Vec::new();
    let close = |out: &mut Vec<FileRow>, folders: &mut Vec<(usize, usize)>, down_to: usize| {
        while folders.last().is_some_and(|&(_, d)| d >= down_to) {
            let (row, _) = folders.pop().unwrap();
            out[row].span = out.len() - row - 1;
            let (added, removed) = (out[row].added, out[row].removed);
            if let Some(&(parent, _)) = folders.last() {
                out[parent].added += added;
                out[parent].removed += removed;
            }
        }
    };
    while let Some((at, prefix, depth, tail)) = todo.pop() {
        close(out, &mut folders, depth);
        let path = format!("{prefix}{}", nodes[at].name);
        if let Some(f) = nodes[at].file {
            let Leaf { added, removed, file, .. } = files[f];
            let label = nodes[at].name.clone().into();
            out.push(FileRow {
                depth,
                label,
                path: path.into(),
                file,
                leaf: true,
                tail,
                shut: false,
                span: 0,
                among: (0, 0),
                added,
                removed,
            });
            if let Some(&(parent, _)) = folders.last() {
                out[parent].added += added;
                out[parent].removed += removed;
            }
            continue;
        }
        let (mut cur, mut label, mut path) = (at, nodes[at].name.clone(), path);
        while let &[only] = nodes[cur].kids.as_slice() {
            if nodes[only].file.is_some() {
                break;
            }
            cur = only;
            label = format!("{label}/{}", nodes[cur].name);
            path = format!("{path}/{}", nodes[cur].name);
        }
        folders.push((out.len(), depth));
        out.push(FileRow {
            depth,
            label: label.into(),
            path: path.clone().into(),
            file: None,
            leaf: false,
            tail: false,
            shut: false,
            span: 0,
            among: (0, 0),
            added: 0,
            removed: 0,
        });
        let inside = format!("{path}/");
        // They stand in the order of their names, so the most alike are next to each other.
        let kids = &nodes[cur].kids;
        let file = |at: Option<&usize>| at.map(|&k| &nodes[k]).filter(|n| n.file.is_some());
        todo.extend(kids.iter().enumerate().rev().map(|(n, &kid)| {
            let beside = [n.checked_sub(1).and_then(|b| kids.get(b)), kids.get(n + 1)];
            let beside: Vec<&str> = beside.into_iter().filter_map(file).map(|n| n.name.as_str()).collect();
            (kid, inside.clone(), depth + 1, told_by_the_end(&nodes[kid].name, &beside))
        }));
    }
    close(out, &mut folders, 0);
}

pub fn shown_rows(tree: &[FileRow], open: &StepPane) -> Vec<usize> {
    let (mut out, mut row) = (Vec::new(), 0);
    while let Some(node) = tree.get(row) {
        out.push(row);
        row += match !node.leaf && open.folded.contains(&row) {
            true => node.span + 1,
            false => 1,
        };
    }
    out
}

/// The folded folders of `was` in `now`, the tree of other files. A new folder is as it comes.
pub fn folds_moved(was: &[FileRow], now: &[FileRow], folded: &HashSet<usize>) -> HashSet<usize> {
    let before: HashMap<&str, usize> = was.iter().enumerate().map(|(ix, n)| (n.path.as_ref(), ix)).collect();
    let is_folded = |ix: &usize| {
        let node = &now[*ix];
        // Folders with one folder in them stand on one row, so what was a row may be a part of one.
        let own = node.path.len() - node.label.len();
        let ends = node.path[own..].match_indices('/').map(|(at, _)| own + at).chain([node.path.len()]);
        let mut there = ends.filter_map(|end| before.get(&node.path[..end])).peekable();
        !node.leaf && if there.peek().is_none() { node.shut } else { there.any(|was| folded.contains(was)) }
    };
    (0..now.len()).filter(is_folded).collect()
}

/// The row of `now` for a row of `was`, once `file` says where a file is.
pub fn row_moved(
    was: &[FileRow],
    now: &[FileRow],
    row: usize,
    file: impl Fn(usize) -> Option<usize>,
) -> Option<usize> {
    let row = was.get(row)?;
    match row.file.and_then(file) {
        Some(to) => now.iter().position(|n| n.file == Some(to)),
        None => now.iter().position(|n| n.path == row.path),
    }
}

pub fn parent_row(tree: &[FileRow], row: usize) -> Option<usize> {
    (0..row).rev().find(|&q| !tree[q].leaf && q + tree[q].span >= row)
}

#[cfg(test)]
mod told {
    use super::told_by_the_end;

    #[test]
    fn a_name_keeps_the_part_its_neighbours_do_not_have() {
        assert!(told_by_the_end("file_with_a_long_name_120.rs", &["file_with_a_long_name_40.rs"]));
        assert!(told_by_the_end("oracle_git_undo_cut.rs", &["oracle_git_undo.rs", "oracle_intel.rs"]));
        assert!(!told_by_the_end("login_screen_test.tsx", &["orders_screen_test.tsx"]));
        assert!(!told_by_the_end("a_long_name_alone_in_its_folder.rs", &[]));
    }
}
