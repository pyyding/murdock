use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use murdock_core::brand::CLI;
use murdock_core::cli;
use murdock_core::git::Git;
use murdock_core::intel::click::{self, Click, Fetching, Patience, Pressed};
use murdock_core::intel::deps::{self, library};
use murdock_core::intel::exact::{self, Says};
use murdock_core::intel::impact::{self, Impact, Lead};
use murdock_core::intel::index::{Index, Mention};
use murdock_core::intel::nothing;
use murdock_core::intel::peek::{self, Peeked};
use murdock_core::intel::shortcuts;
use murdock_core::intel::symbols::{self, Kind, Shape};
use murdock_core::intel::{Lang, MAX_BYTES};
use murdock_core::intel::{entrypoints, framework, rows};
use murdock_core::review::Scope;
use murdock_core::text::{plural, visible};

use crate::cli::wants;
use crate::session::connect;

pub fn run(args: &[String]) -> Result<()> {
    let sub = args.first().map(String::as_str);
    let rest = args.get(1..).unwrap_or_default();
    match sub {
        Some("impact") => impact_cmd(rest),
        Some("entrypoints") => entrypoints_cmd(rest),
        Some("tree") => tree_cmd(rest),
        Some("doors") => {
            let path = rest.first().context(concat!("usage: ", cli!(), " intel doors <PATH>"))?;
            let git = here()?;
            for line in entrypoints::doors_in_file(git.root(), path, &framework::load(git.root()))? {
                println!("{line}");
            }
            Ok(())
        }
        Some("uses") => uses_cmd(rest),
        Some("peek") => peek_cmd(rest),
        Some("deps") => deps_cmd(rest),
        Some("symbols") => symbols_cmd(rest),
        Some("index") => index_cmd(rest),
        _ => bail!(
            "usage: {CLI} intel impact <target> [--json] | entrypoints <target> [--all] [--json] | doors <PATH> | tree <PATH> [--lines A-B] [--all] | uses <NAME>... [--calls] [--json] | peek <NAME> [--from PATH] [--here] [--json] | deps [PATH] [--json] | symbols <PATH> | index [--rebuild]"
        ),
    }
}

pub(crate) fn hunk_in_file(id: &str) -> String {
    id.rsplit_once(":h").map_or_else(|| id.to_string(), |(_, n)| format!("h{n}"))
}

fn flag(args: &[String], flag: &str) -> Option<String> {
    let at = args.iter().position(|a| a == flag)?;
    args.get(at + 1).filter(|v| !v.starts_with("--")).cloned()
}

pub(crate) fn here() -> Result<Git> {
    let cwd = std::env::current_dir().context("reading the working directory")?;
    Git::open(&cwd)
}

pub(crate) fn index_of(git: &Git, rebuild: bool) -> Result<Index> {
    if rebuild {
        let _ = std::fs::remove_file(Index::path_in(git.git_dir()));
    }
    Index::build(git)
}

pub(crate) fn change_of(target: &str) -> Result<(Git, murdock_core::review::Diff, Option<String>)> {
    match murdock_core::session::pull_request_number(target) {
        Some(_) => {
            let s = connect()?;
            let crate::cli::ChangeAt { diff, rev } = crate::cli::change_of(&s, target)?;
            Ok((s.git()?.clone(), diff, rev))
        }
        None => {
            let git = here()?;
            let diff = git.diff_target(target)?;
            let rev = match &diff.scope {
                Scope::Commit(sha) => Some(sha.clone()),
                _ => None,
            };
            Ok((git, diff, rev))
        }
    }
}

fn impact_cmd(args: &[String]) -> Result<()> {
    let target = args.first().filter(|a| !a.starts_with("--")).context(concat!(
        "usage: ",
        cli!(),
        " intel impact <PR | uncommitted | staged | rev | base..head> [--json]"
    ))?;
    let (git, diff, rev) = change_of(target)?;
    let index = index_of(&git, wants(args, "--rebuild"))?;
    let found = impact::impact(&git, &diff, rev.as_deref(), &index);
    if wants(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&found)?);
        return Ok(());
    }
    print_impact(&found);
    Ok(())
}

fn entrypoints_cmd(args: &[String]) -> Result<()> {
    let target = args.first().filter(|a| !a.starts_with("--")).context(concat!(
        "usage: ",
        cli!(),
        " intel entrypoints <PR | uncommitted | staged | rev | base..head> [--all] [--json]"
    ))?;
    let (git, diff, rev) = change_of(target)?;
    let index = index_of(&git, wants(args, "--rebuild"))?;
    let found = impact::impact(&git, &diff, rev.as_deref(), &index);
    let frameworks = framework::load(git.root());
    let doors = entrypoints::entrypoints(&index, &git, rev.as_deref(), &diff, &found.touched, &frameworks);
    if wants(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&doors)?);
        return Ok(());
    }
    let c = &found.coverage;
    println!(
        "scope {}  ·  index {} files  ·  checkout {}  ·  walked {} declarations up from the change",
        found.scope, c.indexed_files, c.worktree, doors.visited
    );
    if !doors.limits.is_empty() {
        println!("limit  the walk stopped early: {}", doors.limits.join("; "));
    }
    if let Some(rev) = &c.revision_gap {
        let short = murdock_core::git::twelve(rev);
        if c.revision_drift.is_empty() {
            println!(
                "note   callers are read from the checkout as it is now, not at {short}; the change's own files read the same in both"
            );
        } else {
            println!(
                "note   callers are read from the checkout as it is now, not at {short}, and {} of the change's code files changed since ({}): a door or caller added or removed since may differ",
                c.revision_drift.len(),
                clip(&c.revision_drift.join(", "), 120)
            );
        }
    }
    for (name, because) in &doors.frameworks {
        println!("framework {name}  ·  {because}");
    }
    // The setup's problems, checked on their own; a query the walk refused is among them.
    for p in murdock_core::intel::reach_setup::check(git.root()).problems {
        println!("refused   {}", p.says());
    }
    let quiet = print_not_followed(&doors.not_followed);
    if doors.frameworks.is_empty() {
        println!(
            "\nno framework pack applies to this repository, so nothing here is a front door \
             (`{CLI} frameworks` lists what was looked for). To teach it: `{CLI} reach teach`"
        );
        return Ok(());
    }
    if !doors.migrations.is_empty() {
        println!("\nmigrations");
        for m in &doors.migrations {
            println!("  {}", m.path);
            for st in &m.statements {
                println!("      {}", clip(st, 100));
            }
        }
    }
    let contracts: Vec<_> = doors.doors.iter().filter(|d| !d.contract.is_empty()).collect();
    if !contracts.is_empty() {
        println!("\ncontract  (types in a handler's signature that the change edits)");
        for d in contracts {
            println!("  {}", d.label);
            for c in &d.contract {
                let hunks = c.hunks.iter().map(|h| hunk_in_file(h)).collect::<Vec<_>>().join(" ");
                match &c.via {
                    Some(via) if c.extends => {
                        println!("      {:<9} {}  (extended by {via})  {hunks}", c.how, c.ty)
                    }
                    Some(via) => println!("      {:<9} {}  (a field of {via})  {hunks}", c.how, c.ty),
                    None => println!("      {:<9} {}  {hunks}", c.how, c.ty),
                }
            }
        }
    }
    println!(
        "\nintended: the change edits this handler, or a type its signature carries  ·  also reached: the handler is untouched and calls into what changed\n\
         asked for by: who calls that route, by its path  ·  still asked for by: the change takes it away, and nothing answers in its place\n\
         new, removed, edited: the change adds the door, takes it away, or edits its own lines; one with none of these is only reached, and nothing of a contract is compared\n\
         every call on a chain is known by its type, an implementation, or an import; a call that only matches by name is not followed"
    );
    for folder in &doors.unread {
        println!(
            "\nnot read: {}: the change edits code there and no pack reads how it is entered. To teach it: `{CLI} reach teach {}`",
            murdock_core::text::visible(folder),
            murdock_core::text::shell_arg(folder)
        );
    }
    print_causes(&doors.doors);
    print_rows(&doors.doors, target, wants(args, "--all"));
    if doors.doors.is_empty() && !quiet {
        println!(
            "\nno front door reached. Not proof of none: `{CLI} frameworks` shows which packs apply, `{CLI} intel doors PATH` what they find in a handler's file, and `{CLI} intel impact` what the change touches"
        );
    }
    println!("\na door missing, or one that should not be here: `{CLI} reach teach` says how to fix it");
    Ok(())
}

/// The one line that an empty list needs where nothing was looked at. Whether it was said.
fn print_not_followed(files: &[entrypoints::NotFollowed]) -> bool {
    const NAMED: usize = 3;
    if files.is_empty() {
        return false;
    }
    let named = files.iter().take(NAMED);
    let named = named.map(|f| format!("{} ({})", murdock_core::text::visible(&f.path), f.counts_as));
    let more = match files.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    println!(
        "\nnot followed: this change edits no file that counts as code, so what it reaches is not known: {}{more}",
        named.collect::<Vec<_>>().join(", ")
    );
    true
}

/// The doors in rows, nearest first: those past `rows::NEAR` calls behind one line, unless `all`.
fn print_rows(doors: &[entrypoints::Door], target: &str, all: bool) {
    let rows = rows::rows(doors);
    for (title, intended) in [
        ("also reached  (a door here is untouched: it calls into what changed)", false),
        ("intended  (the change edits the handler, or a type its signature carries)", true),
    ] {
        let shown: Vec<_> = rows.iter().filter(|r| r.intended == intended && (all || r.is_near())).collect();
        if shown.is_empty() {
            continue;
        }
        println!("\n{title}, nearest first");
        for row in shown {
            print_row(doors, row);
        }
    }
    let far: Vec<_> = rows.iter().filter(|r| !all && !r.is_near()).collect();
    if let (Some(least), Some(most)) = (far.iter().map(|r| r.calls).min(), far.iter().map(|r| r.calls).max())
    {
        let n: usize = far.iter().map(|r| r.doors.len()).sum();
        let away = if least == most { least.to_string() } else { format!("{least} to {most}") };
        println!(
            "\n{n} more door{}, {away} calls away: `{CLI} intel entrypoints {} --all` lists them too",
            plural(n),
            murdock_core::text::shell_arg(target)
        );
    }
}

fn print_row(doors: &[entrypoints::Door], row: &rows::Row) {
    let all = || row.doors.iter().map(|&i| &doors[i]);
    let askers: Vec<_> = all().filter(|d| d.asks.is_some()).collect();
    let mut listed = all().filter(|d| d.asks.is_none());
    match (listed.next(), askers.first().and_then(|d| Some((d, d.asks.as_ref()?)))) {
        (Some(first), _) => {
            print_door(first, row);
            print_askers(&askers);
            print_steps(&first.chain[1.min(first.chain.len())..]);
        }
        // Asked for, and no door of the list itself: the way down is its nearest asker's.
        (None, Some((nearest, r))) => {
            println!("  {:<28} {:<36} {}:{}", r.label, "", r.path, r.line);
            print_askers(&askers);
            print_steps(&nearest.chain[(r.through + 1).min(nearest.chain.len())..]);
        }
        (None, None) => {}
    }
    // Another handler of the same route.
    for d in listed {
        print_door(d, row);
        print_steps(&d.chain[1.min(d.chain.len())..]);
    }
    for d in all() {
        if let Some(why) = &d.not_read {
            let whose = if row.route { format!("{}: ", d.label) } else { String::new() };
            println!("      not read  {whose}{why}");
        }
    }
    all().for_each(print_clients);
}

fn print_door(d: &entrypoints::Door, row: &rows::Row) {
    let at = if d.at == d.label { "" } else { &d.at };
    let line = d.chain.first().map_or(d.line, |h| h.line);
    // One the change edits, in a row with others it does not: what it is, is not in the heading.
    let state = rows::state(d).or((d.intended && !row.intended).then_some("edited"));
    let state = state.map(|s| format!("  {s}")).unwrap_or_default();
    println!("  {:<28} {at:<36} {}:{line}{state}", d.label, d.path);
}

fn print_steps(chain: &[entrypoints::Hop]) {
    for hop in chain.iter().filter(|h| !h.at.ends_with(entrypoints::REMOVED)) {
        let how = match hop.evidence {
            entrypoints::Evidence::Implements => "implemented by",
            entrypoints::Evidence::Typed | entrypoints::Evidence::Name => "calls",
        };
        println!("      {how:<18} {}  {}:{}", hop.at, hop.path, hop.line);
    }
}

/// Who asks for a route, on one line for each kind and folder: `13 phone screens in apps/…/app:
/// Assets (assets.tsx:15), Build (build.tsx:23 through useBuild)`.
fn print_askers(askers: &[&entrypoints::Door]) {
    use murdock_core::intel::causes;
    let gone = askers.iter().any(|d| d.left_behind());
    let mut by: Vec<((String, &str), Vec<String>)> = Vec::new();
    for d in askers {
        let kind = causes::kind_of(d).replace('-', " ");
        let (folder, file) = d.path.rsplit_once('/').unwrap_or(("", &d.path));
        let name = d.label.strip_prefix(&kind).map_or(d.label.as_str(), str::trim_start);
        let state = rows::state(d).map(|s| format!(", {s}")).unwrap_or_default();
        let line = d.chain.first().map_or(d.line, |h| h.line);
        let steps = d.asks.as_ref().map_or(0, |r| r.through);
        let steps = d.chain.iter().skip(1).take(steps).map(|h| h.at.as_str());
        // A page that hands on to the component of its own name says nothing new by it.
        let steps: Vec<&str> = steps.filter(|at| *at != name).collect();
        let through = if steps.is_empty() { String::new() } else { format!(" through {}", steps.join(", ")) };
        let said = format!("{name} ({file}:{line}{through}{state})");
        match by.iter_mut().find(|((k, f), _)| *k == kind && *f == folder) {
            Some((_, all)) => all.push(said),
            None => by.push(((kind, folder), vec![said])),
        }
    }
    for ((kind, folder), all) in by {
        let how = if gone { "still asked for by" } else { "asked for by" };
        let within = if folder.is_empty() { String::new() } else { format!(" in {folder}") };
        println!(
            "      {how:<18} {} {}{within}: {}",
            all.len(),
            causes::noun(&kind, all.len()),
            all.join(", ")
        );
    }
}

fn print_clients(d: &entrypoints::Door) {
    const MOST: usize = 12;
    for client in &d.clients {
        println!("      client  {}  {}:{}", client.operation, client.path, client.line);
        for (how, all) in [("used in", &client.users), ("then by", &client.used_by)] {
            for u in all.iter().take(MOST) {
                println!("          {how}  {}  {}:{}", u.at, u.path, u.line);
            }
            if all.len() > MOST {
                println!("          … {} more", all.len() - MOST);
            }
        }
    }
}

fn print_causes(all: &[entrypoints::Door]) {
    use murdock_core::intel::causes;
    let collateral = causes::reached(all);
    let found = causes::by_cause(&collateral);
    if found.groups.is_empty() {
        return;
    }
    let reached = found.causes_of(0..collateral.len());
    println!(
        "\nby cause  ({} reached through {} changed declaration{})",
        collateral.len(),
        reached,
        plural(reached)
    );
    for g in &found.groups {
        println!("  {} reach {}  {}:{}", causes::counted(&g.kinds), g.cause, g.path, g.line);
        if let Some(t) = &g.through {
            println!("      most through {} ({} of {})", t.at, t.count, g.doors.len());
        }
    }
    if !found.loose.is_empty() {
        let others = found.causes_of(found.loose.iter().copied());
        println!(
            "  {} more, through {} other changed declaration{}",
            found.loose.len(),
            others,
            plural(others)
        );
    }
}

fn frameworks_test(args: &[String]) -> Result<()> {
    let git = here()?;
    let name = args.first().filter(|a| !a.starts_with("--"));
    let bless = wants(args, "--bless");
    let (mut passed, mut failed, mut blessed, mut skipped) = (0, 0, 0, 0);
    for f in framework::every(git.root()) {
        if name.is_some_and(|n| *n != f.manifest.name) {
            continue;
        }
        let samples = framework::samples(&f);
        if samples.is_empty() {
            println!("{:<20} no tests/ (add a sample file there, then --bless)", f.manifest.name);
            continue;
        }
        for sample in samples {
            let file = sample.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let Some(lang) = Lang::of_path(&file).filter(|l| l.language().is_some()) else {
                let ext = file.rsplit('.').next().unwrap_or("");
                println!(
                    "{:<20} tests/{file}: skipped, no grammar for .{ext} here (`{CLI} packs`)",
                    f.manifest.name
                );
                skipped += 1;
                continue;
            };
            let text = std::fs::read_to_string(&sample.file)?;
            let got = entrypoints::doors_in_text(lang, &file, &text, &framework::only(f.clone())).join("\n");
            let expected = sample.expected.as_deref().map(str::trim_end);
            if bless {
                std::fs::write(format!("{}.doors", sample.file.display()), format!("{got}\n"))?;
                let n = got.lines().count();
                println!("{:<20} tests/{file}: blessed, {n} line{}", f.manifest.name, plural(n));
                blessed += 1;
            } else if expected == Some(got.trim_end()) {
                passed += 1;
                println!("{:<20} tests/{file}: ok", f.manifest.name);
            } else {
                failed += 1;
                println!("{:<20} tests/{file}: FAILED", f.manifest.name);
                let want: Vec<&str> = expected.unwrap_or("").lines().collect();
                let have: Vec<&str> = got.lines().collect();
                for l in want.iter().filter(|l| !have.contains(l)) {
                    println!("    - {l}");
                }
                for l in have.iter().filter(|l| !want.contains(l)) {
                    println!("    + {l}");
                }
                if expected.is_none() {
                    println!("    (no tests/{file}.doors yet: --bless writes it)");
                }
            }
        }
    }
    println!(
        "\n{passed} ok, {failed} failed{}{}",
        if skipped > 0 { format!(", {skipped} skipped") } else { String::new() },
        if bless { format!(", {blessed} blessed") } else { String::new() }
    );
    if failed > 0 {
        bail!("{failed} pack test{} failed", plural(failed));
    }
    Ok(())
}

fn tree_cmd(args: &[String]) -> Result<()> {
    let path = args.first().filter(|a| !a.starts_with("--")).context(concat!(
        "usage: ",
        cli!(),
        " intel tree <PATH> [--lines A-B] [--all]"
    ))?;
    let git = here()?;
    let lang = Lang::of_path_in(git.root(), path).with_context(|| format!("no grammar reads {path}"))?;
    let text = std::fs::read_to_string(git.root().join(path)).with_context(|| path.clone())?;
    let lines = flag(args, "--lines")
        .map(|v| {
            let (a, b) = v.split_once('-').unwrap_or((&v, &v));
            Ok::<_, anyhow::Error>((a.trim().parse::<u32>()?, b.trim().parse::<u32>()?))
        })
        .transpose()
        .context("--lines A-B: two line numbers")?;
    let options = murdock_core::intel::tree::Options { lines, anonymous: wants(args, "--all") };
    print!("{}", murdock_core::intel::tree::render(lang, &text, options)?);
    Ok(())
}

pub fn frameworks(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("keygen") => {
            let (seed, public) = framework::keygen();
            println!("private seed (keep it off this machine once copied): {seed}");
            println!("public key (CATALOG_KEY in crates/core/src/intel/framework.rs):  {public}");
            Ok(())
        }
        Some("sign") => {
            let dir = args.get(1).context(concat!("usage: ", cli!(), " frameworks sign DIR --key FILE"))?;
            let key = flag(args, "--key").context("--key FILE: the 32-byte hex seed")?;
            let seed = std::fs::read_to_string(&key).with_context(|| key.clone())?;
            for line in framework::sign(std::path::Path::new(dir), &seed)? {
                println!("signed {line}");
            }
            Ok(())
        }
        Some("test") => frameworks_test(&args[1..]),
        None | Some("list") => {
            let git = here()?;
            let found = framework::load(git.root());
            let operations = found.operations(git.root());
            for a in &found.applied {
                let m = &a.framework.manifest;
                println!(
                    "applies  {} {}  ·  {}  ·  {}",
                    m.name,
                    m.version,
                    a.because,
                    a.framework.source.label()
                );
                let languages = a.framework.queries.keys().cloned().collect::<Vec<_>>().join(", ");
                if languages.is_empty() {
                    if !m.covers.is_empty() {
                        println!("         {}", m.covers);
                    }
                } else {
                    println!("         {}  ({languages})", m.covers);
                }
                if !m.specs.is_empty() {
                    let ops: Vec<_> =
                        operations.values().flatten().filter(|o| o.framework == m.name).collect();
                    let mut files: Vec<&str> = ops.iter().map(|o| o.file.as_str()).collect();
                    files.sort();
                    files.dedup();
                    if ops.is_empty() {
                        let globs: Vec<&str> =
                            m.specs.iter().flat_map(|r| r.files.iter().map(String::as_str)).collect();
                        println!(
                            "         specs: NO operation found — no file here matches {} with operations under `paths`",
                            globs.join(", ")
                        );
                    } else {
                        println!("         specs: {} operations from {}", ops.len(), files.join(", "));
                    }
                }
                if !a.migrations.is_empty() {
                    let from = a.migrations_from.as_deref().unwrap_or("the pack's default");
                    println!("         migrations {}  ({from})", a.migrations.join(", "));
                }
            }
            for f in &found.idle {
                println!(
                    "idle     {} {}  ·  no detect rule matched  ·  {}",
                    f.manifest.name,
                    f.manifest.version,
                    f.source.label()
                );
            }
            for p in murdock_core::intel::reach_setup::check(git.root()).problems {
                println!("refused  {}", p.says());
            }
            if found.applied.is_empty() && found.idle.is_empty() {
                println!(
                    "no framework packs: none in the catalog cache, Murdock's checkout, .{}/frameworks/, or MURDOCK_FRAMEWORKS",
                    murdock_core::brand::ID
                );
            }
            Ok(())
        }
        Some(other) => {
            bail!("unknown `frameworks {other}`: {CLI} frameworks [list | sign DIR --key FILE | keygen]")
        }
    }
}

fn print_impact(found: &Impact) {
    let c = &found.coverage;
    println!(
        "scope {}  ·  index {} files ({} parsed, {} reused) in {}ms  ·  worktree {}",
        found.scope, c.indexed_files, c.parsed, c.reused, c.index_ms, c.worktree
    );
    if c.skipped > 0 {
        println!(
            "note   {} file{} held empty, as reading ran past its budget: names there are not found \
             (`intel index` says which)",
            c.skipped,
            plural(c.skipped)
        );
    }
    if let Some(rev) = &c.revision_gap {
        println!(
            "note   the index is the worktree, not {rev}: a caller that exists only on that \
             revision is not in it"
        );
    }
    let mut by_reason: std::collections::BTreeMap<&str, Vec<&str>> = Default::default();
    for (path, why) in &c.unread {
        by_reason.entry(why.as_str()).or_default().push(path.as_str());
    }
    for (why, paths) in by_reason {
        println!("note   {} not read ({why}): {}", paths.len(), clip(&paths.join(", "), 90));
    }

    println!("\ntouched  ({} declarations)", found.touched.len());
    let mut file = "";
    for t in &found.touched {
        if t.path != file {
            file = &t.path;
            println!("  {file}");
        }
        println!(
            "    {:<8} {:<9} {:<40} :{:<6} {}",
            t.how.label(),
            t.kind.label(),
            t.qualified,
            t.line,
            t.hunks.iter().map(|h| hunk_in_file(h)).collect::<Vec<_>>().join(" ")
        );
    }

    let listed: usize = found.leads.iter().map(|l| l.sites.len()).sum();
    println!(
        "\nleads  ({listed} places write these names, {} files read) — same-name matches, not \
         resolved callers",
        c.files_read
    );
    let mut left = TOTAL_SITES;
    let mut cut = 0usize;
    for lead in &found.leads {
        let whole = lead.sites.len() <= left;
        print_lead(lead, whole);
        if whole {
            left -= lead.sites.len();
        } else {
            cut += 1;
        }
    }
    if cut > 0 {
        println!(
            "\n  {cut} lead{} past the first {TOTAL_SITES} places: only the head line. `{CLI} intel uses NAME` lists one, `--json` all",
            plural(cut)
        );
    }
    let quiet: Vec<&str> = found
        .touched
        .iter()
        .filter(|t| t.kind != Kind::Impl)
        .map(|t| t.name.as_str())
        .filter(|n| !found.leads.iter().any(|l| l.name == *n))
        .collect();
    if !quiet.is_empty() {
        let mut names = quiet;
        names.sort_unstable();
        names.dedup();
        println!("\n  no match within this index's coverage (not proof of no use): {}", names.join(", "));
    }
}

const TOTAL_SITES: usize = 400;

fn print_lead(l: &Lead, whole: bool) {
    let files = l.sites.iter().map(|m| m.path.as_str()).collect::<std::collections::BTreeSet<_>>();
    println!(
        "\n  {}  ·  {} places in {} files  ·  written in {} of {} indexed files  ·  {}",
        l.name,
        l.sites.len() + l.more,
        files.len(),
        l.frequency.0,
        l.frequency.1,
        l.of.join(", ")
    );
    if let Some(cmd) = &l.expand {
        println!("    too common to read here; `{cmd}` asks anyway");
        return;
    }
    if !whole {
        println!("    `{CLI} intel uses {}` lists them", l.name);
        return;
    }
    let mut file = "";
    for m in &l.sites {
        if m.path != file {
            file = &m.path;
            println!("    {file}");
        }
        println!(
            "{:>10}  {:<12} {:<26} {}",
            m.line,
            m.shape.label(),
            m.symbol.as_deref().unwrap_or("—"),
            clip(&m.text, 66)
        );
    }
    if l.more > 0 {
        println!("    … and {} more", l.more);
    }
}

fn uses_cmd(args: &[String]) -> Result<()> {
    let names: Vec<String> = args.iter().take_while(|a| !a.starts_with("--")).cloned().collect();
    if names.is_empty() {
        bail!("usage: {CLI} intel uses <NAME>... [--calls] [--json]");
    }
    let git = here()?;
    let index = index_of(&git, wants(args, "--rebuild"))?;
    let root = git.root().to_path_buf();
    let found = index.mentions_of(&root, &names, &Default::default());
    let only_calls = wants(args, "--calls");
    let keep = |m: &Mention| !only_calls || matches!(m.shape, Shape::Call | Shape::Comparison);

    if wants(args, "--json") {
        let out: BTreeMap<&String, Vec<&Mention>> = names
            .iter()
            .map(|n| {
                let sites = found.found.get(n).map(Vec::as_slice).unwrap_or_default();
                (n, sites.iter().filter(|m| keep(m)).collect())
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }

    println!(
        "index {} files  ·  {} read{}",
        index.files.len(),
        found.files_read,
        if only_calls { "  ·  calls only" } else { "" }
    );
    for name in &names {
        let sites: Vec<&Mention> =
            found.found.get(name).map(Vec::as_slice).unwrap_or_default().iter().filter(|m| keep(m)).collect();
        let declared = impact::declarations(&index, name);
        let files = sites.iter().map(|m| m.path.as_str()).collect::<std::collections::BTreeSet<_>>();
        println!(
            "\n`{name}`  ·  declared {}  ·  written {} times in {} files",
            declared.len(),
            sites.len(),
            files.len()
        );
        for (path, sym, qualified) in &declared {
            println!("  declared  {}:{:<5} {:<9} {qualified}", path, sym.line, sym.kind.label());
        }
        let mut file = "";
        for m in sites {
            if m.path != file {
                file = &m.path;
                println!("  {file}");
            }
            println!(
                "{:>8}  {:<22} {:<28} {}",
                m.line,
                m.shape.label(),
                m.symbol.as_deref().unwrap_or("—"),
                clip(&m.text, 58)
            );
        }
    }
    Ok(())
}

fn peek_cmd(args: &[String]) -> Result<()> {
    let name = args.first().filter(|a| !a.starts_with("--")).context(concat!(
        "usage: ",
        cli!(),
        " intel peek <NAME> [--from PATH] [--at LINE[:COLUMN]] [--rev REV] [--on RECEIVER] [--here] [--fetch] [--lines N] [--json]"
    ))?;
    let (is_here, is_pressed) = (wants(args, "--here"), wants(args, "--fetch"));
    ensure!(!(is_here && is_pressed), "--here asks nobody but that file, so it goes without --fetch");
    let is_on = library::may_fetch();
    ensure!(
        !is_pressed || is_on,
        "fetching a library’s code is switched off, in Settings or by `[ui] fetch_libraries`"
    );
    let from = flag(args, "--from");
    let on = flag(args, "--on");
    let lines = match flag(args, "--lines") {
        Some(n) => n.parse().context("--lines takes a number")?,
        None => peek::LINES,
    };
    let git = here()?;
    let mut pressed =
        Pressed { on, rev: flag(args, "--rev"), lines, ..Pressed::named(name, from.as_deref()) };
    if let Some(at) = flag(args, "--at") {
        let path = from.as_deref().context("--at needs --from PATH: the file it is a line of")?;
        let (line, column) = match at.split_once(':') {
            Some((line, column)) => (line, Some(column.parse().context("--at takes LINE or LINE:COLUMN")?)),
            None => (at.as_str(), None),
        };
        let line = line.parse().context("--at takes LINE or LINE:COLUMN")?;
        pressed = pressed.at(&git, line, column);
        ensure!(pressed.spot.is_some(), "{path}:{at} does not say {name}");
    }
    let mut click = Click::new(git.clone(), pressed.clone(), Patience::ONCE);
    let found = if is_here {
        let path = from.context("--here needs --from PATH: it is one file's declarations")?;
        // The places of a word are not only of this file.
        let first = click.first().map(|first| first.peeked).filter(|first| first.places.is_none());
        let near = || peek::near(&git, &path, name, pressed.on.as_deref(), pressed.spot.as_ref(), lines);
        first.unwrap_or_else(near)
    } else {
        // Without a place no tool is asked, and what the file says is only the start.
        let first = pressed.spot.as_ref().and_then(|_| click.first()).filter(|first| first.certain);
        match first {
            Some(first) => first.peeked,
            None => click.whole(&index_of(&git, wants(args, "--rebuild"))?),
        }
    };
    let found = match &found.tool {
        // It ends with this command, so it is waited for as long as it reads.
        Some(Says::Reading { title }) => {
            eprintln!("{title}’s own tool is reading the project…");
            let late = std::iter::repeat_with(|| click.late(Duration::from_secs(1))).flatten().next();
            if let Some(why) = click.silent().and_then(|says| says.is_over()) {
                eprintln!("{why}");
            }
            late.filter(|late| !late.is_empty()).unwrap_or(Peeked { tool: None, ..found })
        }
        _ => found,
    };
    // With `--here` nobody but this file is asked.
    let ctx = deps::Ctx::new(git.root(), pressed.from.as_deref().unwrap_or("."));
    let is_fetched = Cell::new(false);
    let fetch = |want: &deps::Want| {
        eprintln!("fetching the code of {} {} from {}…", want.package, want.version, want.host());
        is_fetched.set(true);
        library::fetch(want, &ctx)
    };
    let by = Fetching { ask_the_shell: &exact::ask_the_shell, fetch: &fetch };
    let mut found = found;
    if is_on && !is_here && found.wants().is_some() {
        found = click::with_library(&git, &pressed, found, false, &by);
    }
    // One command fetches one library, as one click does.
    if is_pressed && !is_fetched.get() && found.offers().is_some() {
        if let Some(asks) = found.asks_for() {
            library::allow(git.root(), asks)?;
            let (names, host) = (asks.asks.as_ref().map_or("", |a| &a.names), asks.registry.as_deref());
            eprintln!("kept: {} may be told names of {names} in this project", host.unwrap_or_default());
        }
        found = click::with_library(&git, &pressed, found, true, &by);
    }
    exact::stop();
    if wants(args, "--json") {
        /// The answer, and how it was found.
        #[derive(serde::Serialize)]
        struct Said<'a> {
            how: Option<peek::How>,
            #[serde(flatten)]
            found: &'a Peeked,
        }
        println!("{}", serde_json::to_string_pretty(&Said { how: found.how(), found: &found })?);
        return Ok(());
    }
    print_peek(&found);
    if is_on && !is_here {
        if let Some((says, want)) = found.offers() {
            println!("\n  {says}\n  Fetch it from {}: the same command with --fetch", want.host());
        } else if let Some(says) = found.is_not_followed() {
            println!("\n  {says}");
        }
    }
    Ok(())
}

fn print_peek(p: &Peeked) {
    if let Some(why) = &p.nothing {
        println!("`{}`  ·  {why}", p.name);
        p.library.iter().for_each(print_unresolved);
        print_tool(p);
        return;
    }
    let how = p.how().map_or("", peek::How::label);
    if let Some(says) = p.by_word() {
        let hidden = if p.more > 0 { format!("  ·  {} not shown", p.more) } else { String::new() };
        println!("`{}`  ·  {}{hidden}", p.name, says);
        // Of places one is read in full and the others are lines to choose from.
        for (ix, d) in p.found.iter().enumerate() {
            let said = d.text.get((d.line - d.start) as usize).map_or("", |line| line.trim());
            println!("  {:<40}  {}  ·  {}", d.place(), clip(said, 80), d.why.label());
            if ix == 0 {
                print_excerpt(d);
            }
        }
        print_tool(p);
        return;
    }
    let all = p.found.len() + p.more;
    println!(
        "`{}`  ·  {how}  ·  {all} declaration{}{}",
        p.name,
        plural(all),
        if p.more > 0 { format!(", {} not shown", p.more) } else { String::new() }
    );
    for d in &p.found {
        println!(
            "\n  {:<9} {}  ·  {}  ·  {}  ·  {}",
            d.kind.label(),
            d.qualified,
            visible(&d.place()),
            d.lang.map_or("", |lang| lang.name()),
            d.why.label()
        );
        if let Some(l) = &d.library {
            match l.import.is_empty() {
                true if d.why == peek::Why::Exact => println!("            {}", l.ecosystem),
                true => println!("            {}  ·  named in the code", l.ecosystem),
                false => println!("            {}  ·  {}", l.ecosystem, l.import),
            }
            println!("            file {}", visible(&l.file.display().to_string()));
            if let Some(from) = &l.fetched {
                let checked = if from.checked { "" } else { ", which has no hash of it" };
                println!("            from {}, at the version of {}{checked}", from.registry, from.lock);
            }
            if let Some(docs) = &l.docs {
                println!("            docs {docs}");
            }
        }
        print_excerpt(d);
    }
    print_tool(p);
}

fn print_excerpt(d: &peek::Declaration) {
    for (i, line) in d.text.iter().enumerate() {
        println!("{:>8}  {}", d.start as usize + i, clip(line, 96));
    }
    if d.more > 0 {
        println!("          … {} more line{}", d.more, plural(d.more));
    }
}

fn print_tool(p: &Peeked) {
    let can = if p.found.is_empty() { "find it" } else { "say which it is" };
    match &p.tool {
        Some(Says::Asks { title, .. }) => {
            println!("\n  {title}’s own tool can {can}, after your yes: `{CLI} packs allow`");
        }
        Some(Says::Fetching { title, .. }) => {
            println!("\n  {title}’s own tool can {can}, and is being fetched");
        }
        Some(Says::Missing { title, why }) => {
            let why = why.as_ref().map(|why| format!(" ({why})")).unwrap_or_default();
            println!("\n  {title}’s own tool can {can}, and is not here yet{why}: `{CLI} packs fetch`");
        }
        Some(says) => {
            let nothing = p.nothing.as_deref().unwrap_or_default();
            let why = says.is_over().filter(|why| !nothing::says_already(nothing, why));
            why.into_iter().for_each(|why| println!("\n  {why}"));
        }
        None => {}
    }
}

fn print_unresolved(miss: &deps::Unresolved) {
    if !miss.import.is_empty() {
        println!("  import  {}", miss.import);
    }
    for at in &miss.looked {
        println!("  looked  {at}");
    }
    if let Some(docs) = &miss.docs {
        println!("  docs    {docs}");
    }
}

/// The file of the project that an import leads to.
fn in_the_project(lead: &shortcuts::Lead) -> Option<&str> {
    match lead {
        shortcuts::Lead::File { path, .. } => Some(path),
        _ => None,
    }
}

fn deps_cmd(args: &[String]) -> Result<()> {
    let git = here()?;
    let path = args.first().filter(|a| !a.starts_with("--")).cloned();
    let (specs, problems) = deps::report(git.root(), path.as_deref());
    if wants(args, "--json") {
        let imports: Vec<_> = path
            .as_deref()
            .map(|p| deps::imports_of(git.root(), p))
            .unwrap_or_default()
            .into_iter()
            .map(|(spec, b, lead)| {
                serde_json::json!({
                    "spec": spec, "import": b.import, "package": b.package, "module": b.module,
                    "name": b.name, "binds": b.bound(), "wildcard": b.wildcard, "file": in_the_project(&lead),
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({ "specs": specs, "imports": imports, "problems": problems })
            )?
        );
        return Ok(());
    }
    for p in &problems {
        println!("problem  {p}");
    }
    for s in &specs {
        println!("{:<8} {}  ·  {}  ·  {}", s.name, s.label, s.languages.join(", "), s.origin);
        if s.declared > 0 {
            println!("           {} dependencies declared by the project's build files", s.declared);
        }
        for (at, n) in &s.sources {
            println!("  {:>6}  {at}", n);
        }
    }
    if let Some(path) = path {
        println!("\n{path}");
        let imports = deps::imports_of(git.root(), &path);
        if imports.is_empty() {
            println!("  no import of it is read by any spec");
        }
        for (spec, b, lead) in imports {
            let what = match (&b.name, b.wildcard) {
                (_, true) => "*".to_string(),
                (Some(n), _) => n.clone(),
                (None, _) => "(module)".to_string(),
            };
            println!(
                "  {spec:<7} {:<28} {:<24} binds {:<16} ← {}",
                match &lead {
                    shortcuts::Lead::File { .. } | shortcuts::Lead::Gone(_) | shortcuts::Lead::Unknown =>
                        "(this project)".into(),
                    _ => b.package.clone().unwrap_or_else(|| "(by file)".into()),
                },
                match (in_the_project(&lead), b.module.is_empty()) {
                    (Some(file), _) => format!("{file}·{what}"),
                    (None, true) => what,
                    (None, false) => format!("{}·{what}", b.module.join("/")),
                },
                b.bound().unwrap_or("-"),
                clip(&b.import, 60)
            );
        }
    }
    Ok(())
}

fn symbols_cmd(args: &[String]) -> Result<()> {
    let path = args.first().context(concat!("usage: ", cli!(), " intel symbols <PATH>"))?;
    let root = here()?.root().to_path_buf();
    let full = if std::path::Path::new(path).is_absolute() { path.into() } else { root.join(path) };
    let lang = Lang::of_path_in(&root, path).with_context(|| format!("no grammar reads {path}"))?;
    let text = murdock_core::intel::deps::plain::text(&full)
        .with_context(|| format!("reading {}", full.display()))?;
    if text.len() > MAX_BYTES {
        bail!("{} bytes, over the {MAX_BYTES} limit", text.len());
    }
    let parsed = symbols::parse(lang, &text);
    println!(
        "{path}  ·  {}  ·  {} declarations, {} names",
        lang.name(),
        parsed.symbols.len(),
        parsed.mentions.len()
    );
    for sym in &parsed.symbols {
        let mut depth = 0;
        let mut at = sym.parent;
        while let Some(p) = at {
            depth += 1;
            at = parsed.symbols.get(p).and_then(|s| s.parent);
        }
        println!(
            "{:>6}  {}{:<9} {}   [{}–{}]",
            sym.line,
            "  ".repeat(depth),
            sym.kind.label(),
            sym.name,
            sym.start,
            sym.end
        );
    }
    Ok(())
}

fn index_cmd(args: &[String]) -> Result<()> {
    let git = here()?;
    let index = index_of(&git, wants(args, "--rebuild"))?;
    let stats = index.stats;
    println!(
        "{} files in {}ms  ({} parsed, {} reused, {} too big, {} skipped)",
        index.files.len(),
        stats.ms,
        stats.parsed,
        stats.reused,
        stats.too_big,
        stats.skipped
    );
    for (path, entry) in index.files.iter().filter(|(_, e)| e.skipped) {
        println!(
            "  skipped {path}: parse past its budget ({} build{} in a row)",
            entry.skips,
            plural(entry.skips as usize)
        );
    }
    let mut by_lang: std::collections::BTreeMap<&str, (usize, usize, usize)> = Default::default();
    for entry in index.files.values() {
        let row = by_lang.entry(entry.lang.name()).or_default();
        row.0 += 1;
        row.1 += entry.symbols.len();
        row.2 += entry.names.len();
    }
    for (lang, (files, syms, names)) in by_lang {
        println!("  {lang:<12} {files:>6} files  {syms:>7} declarations  {names:>8} names");
    }
    let path = Index::path_in(git.git_dir());
    let size = murdock_core::trace::metadata(&path).map(|m| m.len()).unwrap_or(0);
    println!("cache {} ({} KB)", path.display(), size / 1024);
    let (read, coloured): (Vec<Lang>, Vec<Lang>) = Lang::all().iter().copied().partition(|l| l.indexed());
    println!(
        "\ngrammars  indexed: {}\n          coloured only (no declarations anybody calls): {}",
        read.iter().map(|l| l.name()).collect::<Vec<_>>().join(", "),
        coloured.iter().map(|l| l.name()).collect::<Vec<_>>().join(", ")
    );
    println!(
        "          every grammar is a language pack (`{CLI} packs` lists them with where each came \n\
         \x20         from); `{CLI} packs install DIR` adds one"
    );
    Ok(())
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect::<String>() + "…"
}
