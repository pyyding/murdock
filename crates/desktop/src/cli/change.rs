use super::stack::said;
use crate::{
    highlight::{self, FileSyntax},
    session::connect,
};
use anyhow::Context as _;
use anyhow::{Result, bail};
use murdock_core::{
    check, cli,
    git::{
        Git,
        grep::{Grep, Stop},
    },
    review::{Diff, FileDiff, FileStatus, LineKind, Scope, kinds},
};

pub(super) fn diff(args: &[String]) -> Result<()> {
    let usage = concat!(
        "usage: ",
        cli!(),
        " diff <PR | uncommitted | staged | unstaged | rev | base..head | base...head> [--kind KIND] [--patch]"
    );
    let target = args.first().filter(|a| !a.starts_with("--")).context(usage)?;
    let kind = match args.iter().position(|a| a == "--kind").map(|at| args.get(at + 1)) {
        None => None,
        Some(k) => Some(k.and_then(|k| kinds::Kind::parse(k)).with_context(|| {
            let all: Vec<_> = kinds::Kind::ALL.iter().map(|k| k.key()).collect();
            format!("--kind takes one of {}", all.join(", "))
        })?),
    };
    let cwd = std::env::current_dir().context("reading the working directory")?;
    let mut read_on = None;
    let d = match murdock_core::session::pull_request_number(target) {
        Some(id) => {
            let pr = said(connect()?.load_pr_or_told(id)?);
            if let Some(ahead) = &pr.ahead {
                eprintln!(
                    "read from the local branch, ahead of the host: {} line{} not pushed{}",
                    ahead.lines,
                    if ahead.lines == 1 { "" } else { "s" },
                    if ahead.rewritten { " (rewritten since the push)" } else { "" },
                );
            }
            read_on = pr.head;
            pr.diff
        }
        None => Git::open(&cwd)?.diff_target(target)?,
    };
    let rules = match Git::open(&cwd) {
        Ok(git) => kinds::Rules::load(git.root())?,
        Err(_) => kinds::Rules::default(),
    };
    let split = kinds::split(&d, &rules);
    let d = match kind {
        Some(k) => kinds::only(&d, &rules, k),
        None => d,
    };
    if kind.is_none() {
        let parts: Vec<String> = split
            .iter()
            .map(|(k, c)| {
                format!(
                    "{} +{} -{} ({} file{})",
                    k.key(),
                    c.added,
                    c.removed,
                    c.files,
                    if c.files == 1 { "" } else { "s" }
                )
            })
            .collect();
        println!("kinds  {}", parts.join("  ·  "));
    }
    if let Some(head) = read_on {
        println!("head {head}");
    }
    print_diff(&d, args.iter().any(|a| a == "--patch"));
    Ok(())
}

pub(super) fn check_cmd(args: &[String]) -> Result<()> {
    let target = args.first().filter(|a| !a.starts_with("--")).context(concat!(
        "usage: ",
        cli!(),
        " check <TARGET> [--json] [--only NAME]"
    ))?;
    let cfg = murdock_core::config::Config::load()?;
    if cfg.checks.is_empty() {
        bail!(
            "no analysers configured. Add one, e.g.\n\n\
             [checks.biome]\n\
             command = \"npx --yes @biomejs/biome check --reporter=json {{files}}\"\n\
             format = \"biome\"\n\n\
             `format` is `lines` (path:line:col: message, the default), `biome` or `semgrep`."
        );
    }
    let only = args.iter().position(|a| a == "--only").and_then(|at| args.get(at + 1));
    if let Some(name) = only.filter(|name| !cfg.checks.contains_key(*name)) {
        let all: Vec<&str> = cfg.checks.keys().map(String::as_str).collect();
        bail!(super::safe::Misuse(format!("no analyser is called `{name}`: there is {}", all.join(", "))));
    }
    let cwd = std::env::current_dir().context("reading the working directory")?;
    let git = Git::open(&cwd)?;
    let (diff, base, head) = match murdock_core::session::pull_request_number(target) {
        Some(id) => {
            let pr = said(connect()?.load_pr_or_told(id)?);
            let (base, head) = pr.sides;
            (pr.diff, base, Some(head))
        }
        None => {
            let (base, head) = check::sides(&git, target)?;
            (git.diff_target(target)?, base, head)
        }
    };

    let mut reports = Vec::new();
    for (name, checker) in &cfg.checks {
        if only.is_some_and(|want| want != name) {
            continue;
        }
        reports.push(check::run(&git, name, checker, &diff, &base, head.as_deref())?);
    }
    if wants(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&reports)?);
        return Ok(());
    }
    println!("{} · base {} · {} files", diff.scope, murdock_core::git::twelve(&base), diff.files.len());
    for report in &reports {
        print_check(report);
    }
    Ok(())
}

fn print_check(r: &check::Report) {
    println!(
        "\n{}  ·  {} introduced, {} fixed  ·  {} findings at base, {} at head  ·  {}ms + {}ms",
        r.checker,
        r.introduced.len(),
        r.fixed,
        r.base_total,
        r.head_total,
        r.base_ms,
        r.head_ms
    );
    if let Some(why) = &r.failed {
        println!("  ! the tool did not report cleanly, so this is not a subtraction: {why}");
        return;
    }
    if r.introduced.is_empty() {
        println!("  nothing this change introduced");
    }
    let mut file = "";
    for found in &r.introduced {
        if found.finding.path != file {
            file = &found.finding.path;
            println!("  {file}");
        }
        let at = if found.finding.line == 0 { "file".to_string() } else { found.finding.line.to_string() };
        println!(
            "{at:>8}  {:<10} {:<34} {}",
            found.finding.severity,
            murdock_core::text::truncate(&found.finding.rule, 34),
            murdock_core::text::truncate(&found.finding.message, 60)
        );
        if let Some(hunk) = &found.hunk {
            println!("          in {}", crate::intel::hunk_in_file(hunk));
        }
    }
}

pub(crate) fn wants(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

pub struct ChangeAt {
    pub diff: Diff,
    pub rev: Option<String>,
}

pub fn change_of(s: &crate::session::Session, target: &str) -> Result<ChangeAt> {
    match murdock_core::session::pull_request_number(target) {
        Some(id) => {
            let d = said(s.load_pr_or_told(id)?);
            let rev =
                d.pr.source_commit
                    .clone()
                    .unwrap_or_else(|| murdock_core::git::on_origin(&d.pr.source_branch));
            Ok(ChangeAt { diff: d.diff, rev: Some(rev) })
        }
        None => {
            let diff = s.diff_target(target)?;
            let rev = match &diff.scope {
                Scope::Commit(sha) => Some(sha.clone()),
                _ => None,
            };
            Ok(ChangeAt { diff, rev })
        }
    }
}

/// The word for the repository's trunk, as its page shows it.
pub(super) const TRUNK: &str = "trunk";
const LINES_FOUND: usize = 200;

pub(super) fn browse_cmd(args: &[String]) -> Result<()> {
    let search = super::packs::flag(args, "--search");
    let named = args.iter().position(|a| a == "--search");
    let args: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(i, _)| named.is_none_or(|n| *i != n && *i != n + 1))
        .map(|(_, a)| a)
        .collect();
    let target = args.first().context(concat!(
        "usage: ",
        cli!(),
        " browse <trunk | PR | uncommitted | staged | unstaged | rev | base..head> [PATH[:LINE]] [--search TEXT]"
    ))?;
    let s = connect()?;
    let trunk = (target.as_str() == TRUNK).then(|| s.trunk_at()).transpose()?;
    let (diff, rev) = match &trunk {
        Some(at) => (Diff { scope: Scope::Commit(at.sha.clone()), files: Vec::new() }, Some(at.sha.clone())),
        None => {
            let ChangeAt { diff, rev } = change_of(&s, target)?;
            (diff, rev)
        }
    };
    if let Some(text) = search {
        if args.len() > 1 {
            bail!("--search looks in every file: leave the PATH out");
        }
        let Some(rev) = rev else {
            bail!("--search looks in a commit: name {TRUNK}, a pull request or a revision, not {target}")
        };
        return search_at(s.git()?, text, &rev);
    }
    if let (Some(at), None) = (&trunk, args.get(1)) {
        let read = s.read_trunk(at.clone())?;
        let place = if at.on_origin { "on origin" } else { "on this computer: origin has no such branch" };
        println!("{} {place}", at.branch);
        let commit = &read.commit;
        println!("{} {}", commit.short(), commit.message.subject);
        println!("{}, {}", commit.author, crate::when::ago(&commit.date));
        println!("{} files", read.files.len());
        read.files.iter().for_each(|path| println!("   {path}"));
        return Ok(());
    }
    let git = s.git()?;
    let changed: std::collections::HashMap<&str, &FileDiff> =
        diff.files.iter().map(|f| (f.path.as_str(), f)).collect();
    let Some(wanted) = args.get(1) else {
        let files = git.list_files(rev.as_deref())?;
        println!(
            "{} files at {}  ({} in the change)",
            files.len(),
            rev.as_deref().unwrap_or("the worktree"),
            changed.len()
        );
        for path in &files {
            match changed.get(path.as_str()) {
                Some(f) => {
                    let (tag, _) = crate::change::status_tag(f.status);
                    let count =
                        |k: LineKind| f.hunks.iter().flat_map(|h| &h.lines).filter(|l| l.kind == k).count();
                    println!("{tag:>2} {path}  +{} -{}", count(LineKind::Added), count(LineKind::Removed))
                }
                None => println!("   {path}"),
            }
        }
        for f in diff.files.iter().filter(|f| f.status == FileStatus::Deleted) {
            println!(" D {}  (deleted by the change)", f.path);
        }
        return Ok(());
    };
    let (path, from) = match wanted.rsplit_once(':') {
        Some((p, n)) if n.parse::<usize>().is_ok() => (p, n.parse::<usize>().ok()),
        _ => (wanted.as_str(), None),
    };
    let text = git.show_file(rev.as_deref(), path)?;
    let touched: std::collections::HashSet<u32> = changed
        .get(path)
        .map(|f| {
            f.hunks
                .iter()
                .flat_map(|h| h.lines.iter())
                .filter(|l| l.kind == LineKind::Added)
                .filter_map(|l| l.new_no)
                .collect()
        })
        .unwrap_or_default();
    let what = match (&trunk, changed.contains_key(path)) {
        (Some(at), _) => format!("{} at {}", at.branch, at.sha.get(..7).unwrap_or(&at.sha)),
        (None, true) => "in the change".to_string(),
        (None, false) => "not in this change".to_string(),
    };
    println!("{path}  ({what})");
    let start = from.unwrap_or(1).max(1);
    let end = from.map_or(usize::MAX, |f| f + 20);
    for (n, line) in
        text.lines().enumerate().map(|(i, l)| (i + 1, l)).filter(|(n, _)| (start..end).contains(n))
    {
        let mark = if touched.contains(&(n as u32)) { '>' } else { ' ' };
        println!("{mark}{n:>6}  {line}");
    }
    Ok(())
}

fn search_at(git: &Git, text: &str, rev: &str) -> Result<()> {
    let how = Grep { case: false, word: false, regex: false };
    let hits = git.grep_text(text, how, Some(rev), LINES_FOUND + 1, &Stop::default())?;
    hits.iter().take(LINES_FOUND).for_each(|h| println!("{}:{}  {}", h.path, h.line, h.text.trim()));
    if hits.len() > LINES_FOUND {
        println!("The first {LINES_FOUND} lines. There are more.");
    } else if hits.is_empty() {
        println!("No line has “{text}”.");
    }
    Ok(())
}

pub(super) fn highlight_cmd(args: &[String]) -> Result<()> {
    let target = args.first().context(concat!(
        "usage: ",
        cli!(),
        " highlight <PR | uncommitted | staged | unstaged | rev | base..head> [PATH]"
    ))?;
    let s = connect()?;
    let ChangeAt { diff, rev } = change_of(&s, target)?;
    let git = s.git()?;
    println!("scope {}  {} files", diff.scope, diff.files.len());
    let wanted = args.get(1);
    for (ix, planned) in highlight::plan(Some(git.root()), &diff.files) {
        let Some(file) = diff.files.get(ix) else { continue };
        if wanted.is_some_and(|w| !file.path.contains(w.as_str())) {
            continue;
        }
        let lang = match planned {
            Ok(lang) => lang,
            Err(why) => {
                println!("{:>3}  {:<10} {}  — {why}", ix + 1, "plain", file.path);
                continue;
            }
        };
        let name = lang.name();
        match highlight::parse_file(git, rev.as_deref(), file) {
            Err(why) => println!("{:>3}  {name:<10} {}  — {why}", ix + 1, file.path),
            Ok(parsed) => {
                let deleted = matches!(file.status, murdock_core::review::FileStatus::Deleted);
                let side = if deleted { &parsed.old } else { &parsed.new };
                let coloured = side.iter().filter(|l| !l.spans.is_empty()).count();
                let blank = side.iter().filter(|l| l.len == 0).count();
                println!(
                    "{:>3}  {name:<10} {}  — {coloured}/{} lines coloured ({blank} blank)",
                    ix + 1,
                    file.path,
                    side.iter().len()
                );
                if wanted.is_some() {
                    print_tokens(git, rev.as_deref(), file, &parsed);
                }
            }
        }
    }
    Ok(())
}

fn print_tokens(git: &Git, rev: Option<&str>, file: &FileDiff, parsed: &FileSyntax) {
    let text = match file.status {
        FileStatus::Deleted => String::new(),
        _ => git.show_file(rev, &file.path).unwrap_or_default(),
    };
    for (n, (line, syntax)) in text.split('\n').zip(parsed.new.iter()).enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let runs: Vec<String> = syntax
            .spans
            .iter()
            .filter_map(|s| line.get(s.range()).map(|text| format!("{}:{text:?}", s.token().label())))
            .collect();
        println!("{:>6}  {line}", n + 1);
        println!("        {}", if runs.is_empty() { "— plain".to_string() } else { runs.join("  ") });
    }
}

fn print_diff(d: &Diff, patch: bool) {
    println!("scope {}  {} files, +{} -{}", d.scope, d.files.len(), d.added(), d.removed());
    for f in &d.files {
        println!("{:?} {}{}", f.status, f.path, if f.binary { " (binary)" } else { "" });
        for h in &f.hunks {
            let plus = h.lines.iter().filter(|l| l.kind == LineKind::Added).count();
            let minus = h.lines.iter().filter(|l| l.kind == LineKind::Removed).count();
            println!(
                "  {}  -{},{} +{},{}  +{plus} -{minus}  {}",
                h.id, h.old_start, h.old_count, h.new_start, h.new_count, h.context
            );
            if patch {
                for l in &h.lines {
                    let mark = match l.kind {
                        LineKind::Added => '+',
                        LineKind::Removed => '-',
                        LineKind::Context => ' ',
                    };
                    println!("    {mark}{}", l.text);
                }
            }
        }
    }
}
