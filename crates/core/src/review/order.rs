use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::kinds::{Kind, Rules};
use super::{Diff, FileDiff};

pub fn for_review(diff: &mut Diff, rules: &Rules) {
    let files = std::mem::take(&mut diff.files);
    diff.files = order(files, rules);
}

fn tier(kind: Kind) -> u8 {
    match kind {
        Kind::Code | Kind::Tests => 0,
        Kind::Docs => 1,
        Kind::Config | Kind::Evals => 2,
        Kind::Generated => 3,
    }
}

fn module_name(path: &str) -> &str {
    match stem(path) {
        "mod" | "index" | "__init__" | "lib" | "main" => folder_name(path),
        name => name,
    }
}

fn imported_before_importers(sources: &[usize], imports: &BTreeMap<usize, BTreeSet<usize>>) -> Vec<usize> {
    let mut remaining: BTreeSet<usize> = sources.iter().copied().collect();
    let mut waiting: BTreeMap<usize, usize> = imports.iter().map(|(&i, d)| (i, d.len())).collect();
    let mut importers: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (&i, deps) in imports {
        for &d in deps {
            importers.entry(d).or_default().push(i);
        }
    }
    let mut ready: BTreeSet<usize> = waiting.iter().filter(|(_, n)| **n == 0).map(|(&i, _)| i).collect();
    let mut code_order: Vec<usize> = Vec::with_capacity(sources.len());
    while let Some(&first) = remaining.first() {
        let next = ready.pop_first().unwrap_or(first);
        remaining.remove(&next);
        ready.remove(&next);
        code_order.push(next);
        for &i in importers.get(&next).into_iter().flatten() {
            if let Some(n) = waiting.get_mut(&i) {
                *n -= 1;
                if *n == 0 && remaining.contains(&i) {
                    ready.insert(i);
                }
            }
        }
    }
    code_order
}

fn order(files: Vec<FileDiff>, rules: &Rules) -> Vec<FileDiff> {
    let kinds: Vec<Kind> = files.iter().map(|f| rules.kind_of(&f.path)).collect();
    let sources: Vec<usize> = (0..files.len()).filter(|&i| kinds[i] == Kind::Code).collect();

    let mut by_module: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_name: BTreeMap<String, Option<usize>> = BTreeMap::new();
    for &i in &sources {
        by_module.insert(strip_ext(&files[i].path).to_string(), i);
        by_name.entry(module_name(&files[i].path).to_string()).and_modify(|e| *e = None).or_insert(Some(i));
    }
    let imports: BTreeMap<usize, BTreeSet<usize>> =
        sources.iter().map(|&i| (i, imports_of(&files[i], i, &by_module, &by_name))).collect();

    let code_order = imported_before_importers(&sources, &imports);

    let position: BTreeMap<usize, usize> = code_order.iter().enumerate().map(|(p, &i)| (i, p)).collect();
    let mut first_under: HashMap<&str, usize> = HashMap::new();
    for (i, f) in files.iter().enumerate().rev().filter(|(_, f)| !f.path.contains("test")) {
        let mut dir = f.path.as_str();
        while let Some((up, _)) = dir.rsplit_once('/') {
            first_under.insert(up, i);
            dir = up;
        }
    }
    let mut tests: Vec<(usize, usize)> = (0..files.len())
        .filter(|&i| kinds[i] == Kind::Tests)
        .map(|i| {
            let covered = covered_source(&files[i].path, &by_name, &by_module, &first_under)
                .and_then(|s| position.get(&s).copied())
                .unwrap_or(usize::MAX);
            (covered, i)
        })
        .collect();
    tests.sort();

    let mut out_ix: Vec<usize> = Vec::with_capacity(files.len());
    let mut t = 0;
    for (p, &i) in code_order.iter().enumerate() {
        out_ix.push(i);
        while t < tests.len() && tests[t].0 == p {
            out_ix.push(tests[t].1);
            t += 1;
        }
    }
    out_ix.extend(tests[t..].iter().map(|(_, i)| *i));
    let mut rest: Vec<usize> =
        (0..files.len()).filter(|i| !matches!(kinds[*i], Kind::Code | Kind::Tests)).collect();
    rest.sort_by_key(|i| (tier(kinds[*i]), *i));
    out_ix.extend(rest);

    let mut slots: Vec<Option<FileDiff>> = files.into_iter().map(Some).collect();
    out_ix.into_iter().filter_map(|i| slots[i].take()).collect()
}

fn imports_of(
    file: &FileDiff,
    me: usize,
    by_module: &BTreeMap<String, usize>,
    by_name: &BTreeMap<String, Option<usize>>,
) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for line in file.hunks.iter().flat_map(|h| &h.lines) {
        for spec in specifiers(&line.text) {
            let target = resolve(&file.path, &spec, by_module, by_name);
            if let Some(t) = target.filter(|t| *t != me) {
                out.insert(t);
            }
        }
    }
    out
}

fn specifiers(text: &str) -> Vec<String> {
    let t = text.trim_start();
    let head = [
        "import ", "from ", "export ", "use ", "pub use ", "mod ", "pub mod ", "#include", "@import",
        "require",
    ];
    let is_import = head.iter().any(|h| t.starts_with(h)) || t.contains("require(") || t.contains(" from ");
    if !is_import {
        return Vec::new();
    }
    let quoted: Vec<String> = t
        .split(['"', '\'', '`'])
        .skip(1)
        .step_by(2)
        .filter(|s| !s.is_empty() && !s.contains(' '))
        .map(|s| s.split('?').next().unwrap_or(s).to_string())
        .collect();
    if !quoted.is_empty() {
        return quoted;
    }
    t.split(|c: char| c.is_whitespace() || matches!(c, ';' | ',' | '{' | '}' | '(' | ')' | '*'))
        .filter(|w| {
            !w.is_empty()
                && !matches!(
                    *w,
                    "import" | "from" | "use" | "pub" | "mod" | "static" | "as" | "type" | "export"
                )
        })
        .map(|w| w.replace("::", "."))
        .collect()
}

fn resolve(
    from: &str,
    spec: &str,
    by_module: &BTreeMap<String, usize>,
    by_name: &BTreeMap<String, Option<usize>>,
) -> Option<usize> {
    if spec.starts_with('.') && spec.contains('/') {
        let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
        let joined = crate::text::join(folder, spec)?;
        let bare = strip_ext(&joined).to_string();
        return by_module.get(&bare).or_else(|| by_module.get(&format!("{bare}/index"))).copied();
    }
    spec.split(['.', '/'])
        .rev()
        .filter(|s| !s.is_empty() && !matches!(*s, "crate" | "self" | "super"))
        .find_map(|seg| by_name.get(seg).copied().flatten())
}

fn covered_source(
    path: &str,
    by_name: &BTreeMap<String, Option<usize>>,
    by_module: &BTreeMap<String, usize>,
    first_under: &HashMap<&str, usize>,
) -> Option<usize> {
    let file = path.rsplit('/').next().unwrap_or(path);
    let mut name = strip_test_marks(file);
    loop {
        if let Some(Some(i)) = by_name.get(&name) {
            return Some(*i);
        }
        match name.rfind('.') {
            Some(dot) if dot > 0 => name.truncate(dot),
            _ => break,
        }
    }
    let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let dir = dir.strip_suffix("/tests").unwrap_or(dir);
    by_module
        .get(&format!("{dir}/mod"))
        .or_else(|| by_module.get(dir))
        .or_else(|| first_under.get(dir))
        .copied()
}

fn strip_test_marks(file: &str) -> String {
    let mut name = strip_ext(file).to_string();
    for mark in [".test", ".spec", "_test", "_spec", "Test", "Tests", "Spec"] {
        if let Some(rest) = name.strip_suffix(mark) {
            name = rest.to_string();
            break;
        }
    }
    if let Some(rest) = name.strip_prefix("test_") {
        name = rest.to_string();
    }
    name.replace(".test.", ".").replace(".spec.", ".")
}

fn strip_ext(path: &str) -> &str {
    let slash = path.rfind('/').map_or(0, |s| s + 1);
    match path[slash..].rfind('.') {
        Some(dot) if dot > 0 => &path[..slash + dot],
        _ => path,
    }
}

fn stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.split('.').next().unwrap_or(file)
}

fn folder_name(path: &str) -> &str {
    path.rsplit('/').nth(1).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{FileStatus, Hunk, Line, LineKind, Scope};

    fn file(path: &str, lines: &[&str]) -> FileDiff {
        FileDiff {
            path: path.into(),
            old_path: None,
            status: FileStatus::Modified,
            binary: false,
            held: None,
            hunks: vec![Hunk {
                id: format!("{path}:h1"),
                old_start: 1,
                old_count: 1,
                new_start: 1,
                new_count: 1,
                context: String::new(),
                lines: lines
                    .iter()
                    .map(|t| Line {
                        kind: LineKind::Added,
                        text: t.to_string(),
                        old_no: None,
                        new_no: Some(1),
                        no_newline: false,
                        emphasis: Vec::new(),
                    })
                    .collect(),
            }],
        }
    }

    fn ordered(files: Vec<FileDiff>) -> Vec<String> {
        let mut d = Diff { scope: Scope::Staged, files };
        for_review(&mut d, &Rules::default());
        d.files.into_iter().map(|f| f.path).collect()
    }

    #[test]
    fn what_is_imported_comes_first_and_tests_follow_their_source() {
        let got = ordered(vec![
            file("src/api/orders.controller.ts", &["import { total } from '../service/pricing';"]),
            file("src/api/orders.controller.test.ts", &["import { create } from './orders.controller';"]),
            file("src/service/pricing.ts", &["import { Order } from '../model/order';"]),
            file("src/service/pricing.test.ts", &[]),
            file("src/model/order.ts", &["export type Order = {}"]),
            file("pnpm-lock.yaml", &["x"]),
            file("README.md", &["x"]),
        ]);
        assert_eq!(
            got,
            [
                "src/model/order.ts",
                "src/service/pricing.ts",
                "src/service/pricing.test.ts",
                "src/api/orders.controller.ts",
                "src/api/orders.controller.test.ts",
                "README.md",
                "pnpm-lock.yaml",
            ]
        );
    }

    #[test]
    fn java_and_rust_imports_name_files_by_their_last_segment() {
        let got = ordered(vec![
            file("src/main/java/shop/api/OrdersController.java", &["import shop.service.OrderService;"]),
            file("src/main/java/shop/service/OrderService.java", &["package shop.service;"]),
            file("src/test/java/shop/service/OrderServiceTest.java", &[]),
            file("crates/app/src/view.rs", &["use crate::reachcard::{self, Data};"]),
            file("crates/app/src/reachcard.rs", &["pub struct Data;"]),
        ]);
        let at = |p: &str| got.iter().position(|g| g.ends_with(p)).unwrap();
        assert!(at("OrderService.java") < at("OrdersController.java"));
        assert_eq!(at("OrderServiceTest.java"), at("OrderService.java") + 1);
        assert!(at("reachcard.rs") < at("view.rs"));
    }

    #[test]
    fn a_cycle_is_broken_in_the_diffs_order_after_what_is_ready() {
        let got = ordered(vec![
            file("b.ts", &["import { a } from './a';"]),
            file("a.ts", &["import { b } from './b';"]),
            file("c.ts", &[]),
        ]);
        assert_eq!(got, ["c.ts", "b.ts", "a.ts"]);
    }

    #[test]
    fn a_change_of_tens_of_thousands_of_files_is_ordered_in_a_moment() {
        let n = 20_000;
        let files = (0..n)
            .map(|i| {
                let import = format!("import {{ x }} from './f{}';", i + 1);
                let lines = [import.as_str()];
                file(&format!("src/f{i}.ts"), if i + 1 < n { &lines[..] } else { &[] })
            })
            .collect();
        let started = std::time::Instant::now();
        let got = ordered(files);
        assert_eq!(got.first().map(String::as_str), Some("src/f19999.ts"));
        assert_eq!(got.last().map(String::as_str), Some("src/f0.ts"));
        assert!(started.elapsed().as_secs() < 20, "took {:?}", started.elapsed());
    }
}
