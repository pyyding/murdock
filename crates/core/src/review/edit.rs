use std::collections::BTreeMap;

use anyhow::{Result, bail};

use super::{Diff, FileDiff, Line};

const CONTEXT: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pick {
    pub path: String,
    pub new_no: u32,
}

pub fn delete_patch(diff: &Diff, picks: &[Pick]) -> Result<String> {
    let mut out = String::new();
    for file in &diff.files {
        let mut wanted: Vec<u32> = picks.iter().filter(|p| p.path == file.path).map(|p| p.new_no).collect();
        if wanted.is_empty() {
            continue;
        }
        wanted.sort_unstable();
        wanted.dedup();
        out.push_str(&file_patch(file, &wanted)?);
    }
    if out.is_empty() {
        bail!("none of the struck lines are in this diff any more");
    }
    Ok(out)
}

fn new_side(file: &FileDiff) -> BTreeMap<u32, &Line> {
    let mut side = BTreeMap::new();
    for hunk in &file.hunks {
        for line in &hunk.lines {
            if let Some(no) = line.new_no {
                side.insert(no, line);
            }
        }
    }
    side
}

fn contexts_would_meet(side: &BTreeMap<u32, &Line>, wanted: &[u32], last: u32, no: u32) -> bool {
    let between = no - last - 1;
    between <= 2 * CONTEXT as u32 && (last + 1..no).all(|n| side.contains_key(&n) && !wanted.contains(&n))
}

fn file_patch(file: &FileDiff, wanted: &[u32]) -> Result<String> {
    if file.binary {
        bail!("{} is binary", file.path);
    }
    let side = new_side(file);
    for no in wanted {
        let Some(line) = side.get(no) else {
            bail!("{}:{no} is not in this diff", file.path);
        };
        if line.no_newline {
            bail!("{}:{no} is the last line of a file that ends without a newline", file.path);
        }
    }

    // `git apply` refuses two hunks that share a line.
    let mut groups: Vec<(u32, u32)> = Vec::new();
    for no in wanted {
        match groups.last_mut() {
            Some((_, last)) if contexts_would_meet(&side, wanted, *last, *no) => *last = *no,
            _ => groups.push((*no, *no)),
        }
    }

    let mut body = String::new();
    let mut removed_above = 0u32;
    for (first, last) in groups {
        let mut before: Vec<&Line> = Vec::new();
        let mut no = first;
        while before.len() < CONTEXT && no > 1 {
            no -= 1;
            match side.get(&no) {
                Some(line) => before.push(line),
                None => break,
            }
        }
        before.reverse();
        let mut after: Vec<&Line> = Vec::new();
        let mut no = last;
        while after.len() < CONTEXT {
            no += 1;
            match side.get(&no) {
                Some(line) if !line.no_newline => after.push(line),
                _ => break,
            }
        }

        let deleted = wanted.iter().filter(|no| (first..=last).contains(no)).count() as u32;
        let old_start = before.first().and_then(|l| l.new_no).unwrap_or(first);
        let old_count = before.len() as u32 + (last - first + 1) + after.len() as u32;
        let new_count = old_count - deleted;
        let new_start = super::written_start(old_start.saturating_sub(removed_above), new_count);
        body.push_str(&format!("@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"));
        for line in &before {
            body.push_str(&format!(" {}\n", line.text));
        }
        for no in first..=last {
            let marker = if wanted.contains(&no) { '-' } else { ' ' };
            body.push_str(&format!("{marker}{}\n", side[&no].text));
        }
        for line in &after {
            body.push_str(&format!(" {}\n", line.text));
        }
        removed_above += deleted;
    }
    let path = &file.path;
    Ok(format!("--- a/{path}\n+++ b/{path}\n{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{Scope, parse};

    const ONE: &str = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,4 +1,7 @@
 fn main() {
+    // say hello
+    // then leave
     println!(\"hi\");
+    // done
 }
 fn other() {}
";

    fn pick(path: &str, no: u32) -> Pick {
        Pick { path: path.to_string(), new_no: no }
    }

    #[test]
    fn a_run_of_added_lines_comes_out_as_one_hunk_with_context_either_side() {
        let diff = parse(ONE, Scope::Uncommitted);
        let patch = delete_patch(&diff, &[pick("a.rs", 2), pick("a.rs", 3)]).unwrap();
        assert_eq!(
            patch,
            "\
--- a/a.rs
+++ b/a.rs
@@ -1,6 +1,4 @@
 fn main() {
-    // say hello
-    // then leave
     println!(\"hi\");
     // done
 }
"
        );
    }

    const FAR: &str = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,10 +1,12 @@
+// top note
 fn one() {}
 fn two() {}
 fn three() {}
 fn four() {}
 fn five() {}
 fn six() {}
 fn seven() {}
 fn eight() {}
 fn nine() {}
+// bottom note
 fn ten() {}
";

    #[test]
    fn runs_whose_context_would_meet_become_one_hunk() {
        let diff = parse(ONE, Scope::Uncommitted);
        let patch = delete_patch(&diff, &[pick("a.rs", 2), pick("a.rs", 5)]).unwrap();
        assert_eq!(
            patch,
            "\
--- a/a.rs
+++ b/a.rs
@@ -1,7 +1,5 @@
 fn main() {
-    // say hello
     // then leave
     println!(\"hi\");
-    // done
 }
 fn other() {}
"
        );
    }

    #[test]
    fn distant_runs_are_two_hunks_and_the_second_counts_what_the_first_took() {
        let diff = parse(FAR, Scope::Uncommitted);
        let patch = delete_patch(&diff, &[pick("a.rs", 1), pick("a.rs", 11)]).unwrap();
        let heads: Vec<&str> = patch.lines().filter(|l| l.starts_with("@@")).collect();
        assert_eq!(heads, ["@@ -1,4 +1,3 @@", "@@ -8,5 +7,4 @@"]);
        assert_eq!(patch.lines().filter(|l| l.starts_with('-') && !l.starts_with("---")).count(), 2);
    }

    #[test]
    fn a_line_at_the_top_of_the_file_takes_the_context_it_has() {
        let top = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,1 +1,2 @@
+// header
 fn main() {}
";
        let diff = parse(top, Scope::Uncommitted);
        let patch = delete_patch(&diff, &[pick("a.rs", 1)]).unwrap();
        assert_eq!(
            patch,
            "\
--- a/a.rs
+++ b/a.rs
@@ -1,2 +1,1 @@
-// header
 fn main() {}
"
        );
    }

    #[test]
    fn a_line_at_the_end_of_a_hunk_ends_the_patch_there() {
        let end = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,1 +1,2 @@
 fn main() {}
+// trailing note
";
        let diff = parse(end, Scope::Uncommitted);
        let patch = delete_patch(&diff, &[pick("a.rs", 2)]).unwrap();
        assert_eq!(
            patch,
            "\
--- a/a.rs
+++ b/a.rs
@@ -1,2 +1,1 @@
 fn main() {}
-// trailing note
"
        );
    }

    #[test]
    fn every_file_with_a_pick_gets_its_own_header_in_the_diffs_order() {
        let two = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,1 +1,2 @@
 fn a() {}
+// a note
diff --git a/b.rs b/b.rs
--- a/b.rs
+++ b/b.rs
@@ -1,1 +1,2 @@
 fn b() {}
+// b note
";
        let diff = parse(two, Scope::Uncommitted);
        let patch = delete_patch(&diff, &[pick("b.rs", 2), pick("a.rs", 2)]).unwrap();
        let heads: Vec<&str> = patch.lines().filter(|l| l.starts_with("+++")).collect();
        assert_eq!(heads, ["+++ b/a.rs", "+++ b/b.rs"]);
    }

    #[test]
    fn a_context_line_can_be_struck_too() {
        let diff = parse(ONE, Scope::Uncommitted);
        let patch = delete_patch(&diff, &[pick("a.rs", 4)]).unwrap();
        assert!(patch.contains("-    println!(\"hi\");"), "{patch}");
        assert!(patch.contains(" fn main() {"), "{patch}");
    }

    #[test]
    fn an_empty_line_goes_like_any_other() {
        let blanks = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,2 +1,4 @@
 fn one() {}
+
+
 fn two() {}
";
        let diff = parse(blanks, Scope::Uncommitted);
        let patch = delete_patch(&diff, &[pick("a.rs", 2), pick("a.rs", 3)]).unwrap();
        assert_eq!(
            patch,
            "\
--- a/a.rs
+++ b/a.rs
@@ -1,4 +1,2 @@
 fn one() {}
-
-
 fn two() {}
"
        );
    }

    #[test]
    fn a_line_the_diff_does_not_have_cannot_be_struck() {
        let diff = parse(ONE, Scope::Uncommitted);
        let gone = delete_patch(&diff, &[pick("a.rs", 99)]).unwrap_err().to_string();
        assert!(gone.contains("is not in this diff"), "{gone}");
        let elsewhere = delete_patch(&diff, &[pick("z.rs", 2)]).unwrap_err().to_string();
        assert!(elsewhere.contains("none of the struck lines"), "{elsewhere}");
    }
}
