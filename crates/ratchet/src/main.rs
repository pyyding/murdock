//! `murdock-ratchet [--list] [ROOT]`: fails on a recursive function or type that does not say
//! what bounds it, which functions it goes round, and name a deep test on the smallest stack
//! (`recursion.rs`); on a mark left on something that no longer recurses; and on a file it
//! cannot read. `--list` prints every recursion, marked or not.
//!
//! Threads are not this crate's: clippy refuses every way to start one but `murdock_core::work`
//! and the desktop's `off` (`clippy.toml`).

use std::path::PathBuf;
use std::process::ExitCode;

use murdock_ratchet::recursion::{Cycle, MARK, Scan};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let list = args.iter().any(|a| a == "--list");
    let root =
        args.iter().find(|a| !a.starts_with("--")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let scan = match Scan::workspace(&root) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("recursion ratchet:\n{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut bad = Vec::new();
    let mut report = |cycle: &Cycle, types: bool| {
        let shown: Vec<String> = cycle
            .members
            .iter()
            .map(|&i| {
                if types {
                    let t = &scan.types[i];
                    format!("{}:{} type {}", t.file.display(), t.line, t.name)
                } else {
                    let f = &scan.funcs[i];
                    format!("{}:{} {}", f.file.display(), f.line, f.label())
                }
            })
            .collect();
        let verdict = scan.verdict(cycle, types);
        if list {
            let how = match &verdict {
                Ok(m) => format!("ok: {m}"),
                Err(e) => format!("UNMARKED: {e}"),
            };
            println!("{}\n    {how}", shown.join("\n  → "));
        }
        if let Err(e) = verdict {
            bad.push(format!("{}\n    ({e})", shown.join("\n  → ")));
        }
    };
    let calls = scan.call_cycles();
    let types = scan.type_cycles();
    for c in &calls {
        report(c, false);
    }
    for c in &types {
        report(c, true);
    }
    for m in scan.stale_marks(&calls, &types) {
        bad.push(format!("{m}\n    (marked `{MARK}` but no longer recursive: take the mark off)"));
    }
    if bad.is_empty() {
        return ExitCode::SUCCESS;
    }
    eprintln!(
        "recursion ratchet: {} recursion{} with nothing to say what bounds them. A stack overflow kills \
         the app (a Mac background thread has 512 KiB). Walk a worklist with a visited set, or mark the \
         first function `{MARK} <what bounds it>; cycle: <each member>; deep test: <test fn>` (a function \
         alone needs no `cycle:`) and write that test with core's `work::on_smallest_stack`, calling a \
         member:",
        bad.len(),
        if bad.len() == 1 { "" } else { "s" }
    );
    for b in bad {
        eprintln!("  {b}");
    }
    ExitCode::FAILURE
}
