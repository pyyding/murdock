mod map;

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use murdock_core::brand::CLI;
use murdock_core::git::Git;
use murdock_core::intel::entrypoints::sight::{self, Why};
use murdock_core::intel::entrypoints::{self, Door, Evidence};
use murdock_core::intel::reach_labels::{self, Labels, Score, Verdict};
use murdock_core::intel::{Index, framework, impact};
use murdock_core::text::{plural, shell_arg};

use crate::intel::{change_of, here, index_of};

pub fn run(args: &[String]) -> Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("label") => label(rest),
        Some("why") => why(rest),
        Some("check") => check(rest),
        Some("teach") => teach(rest),
        Some("map") => map::run(rest),
        _ => bail!(
            "usage: {CLI} reach label <rev> [N[,N…] real|wrong [WHY…] | --missed LABEL PATH [WHY…] | --gap LABEL PATH WHY | --rename LABEL PATH NEW_LABEL NEW_PATH | --drop LABEL PATH] | label --gap LABEL PATH WHY | why <rev> <N> | check [--since REV] [--save] | teach [FOLDER] | map [--to FOLDER]"
        ),
    }
}

const SKILL: &str = include_str!("../../../skills/murdock-framework/SKILL.md");

fn teach(args: &[String]) -> Result<()> {
    let git = here()?;
    let root = git.root();
    let setup = murdock_core::intel::reach_setup::check(root);
    if setup.here().next().is_some() {
        println!(
            "{} cannot use part of this repository's Reach setup. Put each right, then run `{CLI} reach teach` again\n\
             until this list is gone. Nothing is carried over from an earlier build: write a pack again, do not\n\
             move it, and ask the person before you change or delete a committed file.",
            murdock_core::brand::NAME
        );
        for p in setup.here() {
            println!("  {}\n      → {}", p.says(), p.remedy(&setup.clone));
        }
        println!();
    }
    let found = framework::load(root);
    println!("Reach finds a change's front doors with framework packs. Here:");
    if found.applied.is_empty() {
        println!("  no pack applies (`{CLI} frameworks list` says what each looked for)");
    }
    for a in &found.applied {
        let m = &a.framework.manifest;
        let scope = if a.scopes.is_empty() { String::new() } else { format!(" in {}", a.scopes.join(", ")) };
        println!("  {}{scope}  ·  {}  ·  {}", m.name, a.because, a.framework.source.label());
    }
    if let Some(folder) = args.first() {
        let folder = folder.trim_end_matches('/');
        let read: Vec<&str> = found
            .applied
            .iter()
            .filter(|a| a.reads_doors(&format!("{folder}/x")))
            .map(|a| a.framework.manifest.name.as_str())
            .collect();
        if read.is_empty() {
            println!("\n{folder} is read by no pack: find how it is entered and write one for it.");
        } else {
            println!(
                "\n{folder} is read by {}: when a door there is missing, fix that pack.",
                read.join(", ")
            );
        }
    }
    let dir = framework::clone_dir(root).context("not a git repository")?;
    println!(
        "\nWrite the pack in this clone's own folder, {}/<name>/, not in .{}/frameworks/.\n\
         Git never sees it and every worktree of this clone reads it. Move it to .{}/frameworks/\n\
         and commit it only when the person asks to share it with their team; a pack of the same\n\
         name there replaces this one.\n",
        dir.display(),
        murdock_core::brand::ID,
        murdock_core::brand::ID,
    );
    let body = SKILL.splitn(3, "---\n").nth(2).unwrap_or(SKILL);
    print!("{}", body.trim_start());
    Ok(())
}

fn walk(commit: &str) -> Result<(Git, Vec<Door>)> {
    walk_in(&index_of(&here()?, false)?, commit)
}

/// Labelled commits walked at once by `check`; each walk reads its files on threads of its own.
const WALKS: usize = 4;

fn walk_all(git: &Git, all: &[Labels]) -> Result<Vec<Vec<Door>>> {
    if all.is_empty() {
        return Ok(Vec::new());
    }
    let index = &index_of(git, false)?;
    let mut out = Vec::with_capacity(all.len());
    for some in all.chunks(WALKS) {
        for doors in murdock_core::work::each("reach", WALKS, some, |l| Ok(walk_in(index, &l.commit)?.1)) {
            out.push(doors.unwrap_or_else(|_| bail!("a walk ended early"))?);
        }
    }
    Ok(out)
}

fn walk_in(index: &Index, commit: &str) -> Result<(Git, Vec<Door>)> {
    let (git, diff, rev) = change_of(&format!("{commit}^..{commit}"))?;
    let found = impact::impact(&git, &diff, rev.as_deref(), index);
    let frameworks = framework::load(git.root());
    let mut doors =
        entrypoints::entrypoints(index, &git, rev.as_deref(), &diff, &found.touched, &frameworks).doors;
    doors.sort_by(|a, b| (!a.intended, &a.label, &a.path).cmp(&(!b.intended, &b.label, &b.path)));
    Ok((git, doors))
}

fn full_commit(rev: &str) -> Result<(String, String)> {
    let git = here()?;
    let commit = git.rev_parse(rev).with_context(|| format!("{rev} is not a commit here"))?;
    let subject = git
        .subjects(&format!("{commit}^"), &commit)
        .ok()
        .and_then(|s| s.into_iter().next())
        .unwrap_or_default();
    Ok((commit, subject))
}

fn strength(d: &Door) -> &'static str {
    if d.intended { "intended" } else { "reached" }
}

/// `--rename LABEL PATH NEW_LABEL NEW_PATH`: a verdict under the name a pack now gives the door.
/// `--drop LABEL PATH`: a verdict taken away. Only this clone's: the team's file is the team's.
fn relabel(commit: &str, rest: &[String]) -> Result<()> {
    let root = here()?.root().to_path_buf();
    let mut labels = reach_labels::load(&root, commit)?;
    let (label, path) = match (rest.get(1), rest.get(2)) {
        (Some(l), Some(p)) => (l.as_str(), p.as_str()),
        _ => {
            bail!("usage: {CLI} reach label <rev> --rename LABEL PATH NEW_LABEL NEW_PATH | --drop LABEL PATH")
        }
    };
    if reach_labels::is_teams(&root, commit, label, path)? {
        bail!("{label} ({path}): the team's verdict, in the repository's labels: change it there");
    }
    let done = if rest[0] == "--drop" {
        labels.drop(label, path)
    } else {
        let (Some(new_label), Some(new_path)) = (rest.get(3), rest.get(4)) else {
            bail!("usage: {CLI} reach label <rev> --rename LABEL PATH NEW_LABEL NEW_PATH");
        };
        labels.rename(label, path, new_label, new_path)
    };
    if !done {
        bail!("{label} ({path}) has no verdict for {}", short(commit));
    }
    let file = reach_labels::save(&root, &labels)?;
    println!(
        "{label} ({path}): {}  ({})",
        if rest[0] == "--drop" { "dropped" } else { "renamed" },
        file.display()
    );
    Ok(())
}

/// The line a door is listed at: where it is registered, as `intel entrypoints` prints it.
fn line_of(d: &Door) -> u32 {
    d.chain.first().map_or(d.line, |h| h.line)
}

/// `--gap LABEL PATH WHY`: real, not found, and known. Of one commit, or of none: the packs do not see it at all.
fn gap(commit: &str, subject: &str, rest: &[String]) -> Result<()> {
    let (Some(label), Some(path), true) = (rest.get(1), rest.get(2), rest.len() > 3) else {
        bail!("usage: {CLI} reach label [<rev>] --gap LABEL PATH WHY");
    };
    let git = here()?;
    let mut labels = reach_labels::load(git.root(), commit)?;
    if labels.subject.is_empty() {
        labels.subject = subject.to_string();
    }
    labels.set_gap(label, path, &rest[3..].join(" "));
    let file = reach_labels::save(git.root(), &labels)?;
    println!("{label}: a known gap, said in every check  ({})", file.display());
    Ok(())
}

fn short(commit: &str) -> &str {
    if commit == reach_labels::ALWAYS { "every commit" } else { &commit[..12] }
}

fn label(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("--gap") => return gap(reach_labels::ALWAYS, "", args),
        Some("--drop") => return relabel(reach_labels::ALWAYS, args),
        _ => {}
    }
    let rev = args.first().context(concat!("usage: ", murdock_core::cli!(), " reach label <rev> …"))?;
    let (commit, subject) = full_commit(rev)?;
    if matches!(args.get(1).map(String::as_str), Some("--rename" | "--drop")) {
        return relabel(&commit, &args[1..]);
    }
    if args.get(1).is_some_and(|a| a == "--gap") {
        return gap(&commit, &subject, &args[1..]);
    }
    let (git, doors) = walk(&commit)?;
    let mut labels = reach_labels::load(git.root(), &commit)?;
    if labels.subject.is_empty() {
        labels.subject = subject;
    }
    let rest = &args[1..];
    if rest.first().map(String::as_str) == Some("--missed") {
        let (Some(label), Some(path)) = (rest.get(1), rest.get(2)) else {
            bail!("usage: {CLI} reach label <rev> --missed LABEL PATH [WHY…]");
        };
        labels.set(label, path, true, &format!("missed: {}", rest[3..].join(" ")));
        let file = reach_labels::save(git.root(), &labels)?;
        println!("{label}: real, and the walk does not list it  ({})", file.display());
        return Ok(());
    }
    if let (Some(which), Some(verdict)) = (rest.first(), rest.get(1)) {
        let real = match verdict.as_str() {
            "real" | "yes" => true,
            "wrong" | "no" => false,
            other => bail!("`{other}`: a verdict is real or wrong"),
        };
        let why = rest[2..].join(" ");
        for n in which.split(',') {
            let n: usize = n.trim().parse().with_context(|| format!("`{n}` is not a door number"))?;
            let d = doors
                .get(n.wrapping_sub(1))
                .with_context(|| format!("no door {n}: {} are listed", doors.len()))?;
            labels.set(&d.label, &d.path, real, &why);
            println!("[{n}] {}: {}", d.label, if real { "real" } else { "wrong" });
        }
        let file = reach_labels::save(git.root(), &labels)?;
        println!("written to {}", file.display());
        return Ok(());
    }
    println!("{}  {}", &commit[..12], labels.subject);
    println!(
        "verdict: real / wrong as given, — not judged yet  ·  intended: the change edits the handler  ·  reached: the handler calls into what changed\n\
         chain: → a call known by its type or an import  ⇢ an implementation of the one below"
    );
    if doors.is_empty() {
        println!(
            "\nthe walk lists no door for this change: write down the ones it should with --missed, and `{CLI} frameworks` shows which packs apply"
        );
    }
    for (i, d) in doors.iter().enumerate() {
        let verdict = match labels.verdict(&d.path, &d.label) {
            Some(v) if v.real => "real ",
            Some(_) => "wrong",
            None => "  —  ",
        };
        println!("\n[{}] {verdict}  {:9} {}  ({}:{})", i + 1, strength(d), d.label, d.path, line_of(d));
        for h in d.chain.iter().skip(1).take(4) {
            println!("        {} {}  {}:{}", mark(h.evidence), h.at, h.path, h.line);
        }
        if d.chain.len() > 5 {
            println!("        … {} more ({CLI} reach why {} {})", d.chain.len() - 5, &commit[..12], i + 1);
        }
    }
    let listed = reach_labels::listed(&doors);
    let missed: Vec<_> = labels
        .doors
        .iter()
        .filter(|v| v.real && !listed.contains(&(v.path.clone(), v.label.clone())))
        .collect();
    if !missed.is_empty() {
        println!("\nreal, and not listed by the walk:");
        for v in missed {
            println!("        {}  ({})", v.label, v.path);
        }
    }
    println!(
        "\n{CLI} reach label {} N[,N…] real|wrong [WHY]   — a reviewer of this change should (not) open it\n\
         {CLI} reach label {} --missed LABEL PATH [WHY]  — a door it should list and does not\n\
         {CLI} reach why {} N                           — the chain a door stands on, line by line",
        &commit[..12],
        &commit[..12],
        &commit[..12]
    );
    Ok(())
}

fn mark(e: Evidence) -> &'static str {
    match e {
        Evidence::Typed => "→",
        Evidence::Implements => "⇢",
        Evidence::Name => "→",
    }
}

fn why(args: &[String]) -> Result<()> {
    let (Some(rev), Some(n)) = (args.first(), args.get(1)) else {
        bail!("usage: {CLI} reach why <rev> <N>");
    };
    let (commit, _) = full_commit(rev)?;
    let (git, doors) = walk(&commit)?;
    let n: usize = n.parse().with_context(|| format!("`{n}` is not a door number"))?;
    let d =
        doors.get(n.wrapping_sub(1)).with_context(|| format!("no door {n}: {} are listed", doors.len()))?;
    println!("{}  ({}, {})  {}:{}", d.label, strength(d), d.framework, d.path, line_of(d));
    if d.chain.len() <= 1 {
        println!(
            "\n  intended: the change edits this handler itself{}, so there is no chain to follow",
            if d.contract.is_empty() { "" } else { " or a type its signature carries" }
        );
    }
    for (i, h) in d.chain.iter().enumerate().skip(1) {
        // A door taken away stands on a line of the file as it was.
        let removed = h.at.ends_with(entrypoints::REMOVED);
        let text = git
            .show_file(None, &h.path)
            .ok()
            .filter(|_| !removed)
            .and_then(|t| t.lines().nth(h.line.saturating_sub(1) as usize).map(|l| l.trim().to_string()))
            .unwrap_or_default();
        let because = match (h.evidence, i + 1 == d.chain.len()) {
            (_, true) if removed => "the door the change takes away",
            (_, true) => "what the change edits",
            (Evidence::Typed, _) => {
                "typed: the receiver's declared type, the caller's own class, or an import of the callee's file says so"
            }
            (Evidence::Implements, _) => "implements: the declaration above is this one's interface or base",
            (Evidence::Name, _) => "a call of that name (the walk follows no call that only matches by name)",
        };
        println!("\n  {} {}  {}:{}\n      {}\n      {because}", mark(h.evidence), h.at, h.path, h.line, text);
    }
    for c in &d.contract {
        println!(
            "\n  contract: {} {}{}",
            c.how,
            c.ty,
            c.via.as_ref().map(|v| format!(" (through {v})")).unwrap_or_default()
        );
    }
    Ok(())
}

type Baseline = BTreeMap<String, reach_labels::Listed>;

fn baseline(path: &Path) -> Result<Baseline> {
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
}

/// What the packs see beside `base`. The lines of what they lost, but for the gaps `always` holds.
fn sight(git: &Git, since: Option<&str>, always: &Labels) -> Result<(Vec<String>, Option<String>)> {
    let (base, what) = match since {
        Some(rev) => (git.rev_parse(rev)?, "as asked".to_string()),
        None => sight::base(git)?,
    };
    let seen = sight::compare(git, &base)?;
    println!("what the packs see, beside {} ({what})", &base[..12]);
    for (kind, (was, now)) in &seen.counts {
        let beside = |n: usize, old: usize| if n == old { n.to_string() } else { format!("{n} (was {old})") };
        let mut said = vec![format!("{kind:<16} {}", beside(now.doors, was.doors))];
        if now.calls + was.calls > 0 {
            said.push(format!("{} with a known caller", beside(now.asked, was.asked)));
            said.push(format!("calls read: {}", beside(now.calls, was.calls)));
        }
        println!("  {}", said.join("  ·  "));
    }
    if !seen.unkept.is_empty() {
        println!(
            "  kept in this clone only, so an edit of its queries is not compared: {}",
            seen.unkept.join(", ")
        );
    }
    for i in &seen.gone {
        println!("  went away with the change: {}  ({})", i.label, i.path);
    }
    for v in always.doors.iter().filter(|v| v.gap) {
        let again = seen.seen.contains(&(v.label.clone(), v.path.clone()));
        let done = if again { "  (seen now: drop it with `label --drop`)" } else { "" };
        println!("  known gap: {}  ({})  {}{done}", v.label, v.path, v.why);
    }
    let (mut lost, mut first) = (Vec::new(), None);
    for l in &seen.lost {
        let (label, path) = (&l.item.label, &l.item.path);
        if always.gap(label, path).is_some() {
            continue;
        }
        let why = match &l.why {
            Why::Written { path, line } => format!("still written at {path}:{line}, where no pack reads it"),
            Why::Named { name, path, line } => format!("now asked for as {name}, which {path}:{line} holds"),
            Why::Renamed { name, path, line } => {
                format!("the same code is called {name} now, at {path}:{line}")
            }
            Why::Asked { calls } => {
                let first: Vec<String> = calls.iter().take(3).map(|(p, n)| format!("{p}:{n}")).collect();
                let more = if calls.len() > 3 { ", …" } else { "" };
                format!("still asked for by {}{more}, and no door answers", first.join(", "))
            }
        };
        lost.push(format!("{label}  ({path})\n      {why}"));
        let accept = format!("{CLI} reach label --gap {} {} WHY", shell_arg(label), shell_arg(path));
        first.get_or_insert(accept);
    }
    println!();
    Ok((lost, first))
}

fn check(args: &[String]) -> Result<()> {
    let git = here()?;
    let (mut save, mut since) = (false, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--save" => save = true,
            "--since" => {
                since = Some(rest.next().context("--since REV: the commit to compare with")?.as_str())
            }
            other => bail!("`{other}`: usage: {CLI} reach check [--since REV] [--save]"),
        }
    }
    let always = reach_labels::load(git.root(), reach_labels::ALWAYS)?;
    let (lost, accept) = sight(&git, since, &always)?;
    let all = reach_labels::load_all(git.root())?;
    let base_path = reach_labels::baseline_path(git.root());
    let before: Option<Baseline> = match base_path.is_file().then(|| baseline(&base_path)).transpose() {
        // It is written anew.
        Err(_) if save => None,
        read => read.with_context(|| {
            format!("{} does not read; `{CLI} reach check --save` writes a new baseline", base_path.display())
        })?,
    };
    let (mut score, mut now) = (Score::default(), Baseline::new());
    let (mut regressed, mut unmet, mut gaps) = (Vec::new(), Vec::new(), Vec::new());
    for (labels, doors) in all.iter().zip(walk_all(&git, &all)?) {
        let found = reach_labels::listed(&doors);
        let mut one = Score::default();
        one.add(labels, &found);
        score.add(labels, &found);
        let at = &labels.commit[..12];
        println!(
            "{at}  real listed {}/{}  wrong listed {}  no verdict {}  {}",
            one.real_listed,
            one.real,
            one.listed - one.listed_real,
            one.unlabelled,
            labels.subject
        );
        let mut had = reach_labels::Listed::new();
        if let Some(before) = before.as_ref().and_then(|b| b.get(&labels.commit)) {
            had = before.clone();
            regressed.extend(
                reach_labels::regressions(labels, &always, &had, &found)
                    .into_iter()
                    .map(|r| format!("{at}: {r}")),
            );
        }
        let (asked, known) = reach_labels::unlisted(labels, &always, &found);
        let line = |v: &&Verdict| format!("{at}: {}  ({})  {}", v.label, v.path, v.why);
        // One the baseline had is a regression, said once; saving a new baseline does not take it away.
        let once = |v: &&Verdict| save || !had.contains(&(v.path.clone(), v.label.clone()));
        unmet.extend(asked.iter().copied().filter(once).map(|v| line(&v)));
        gaps.extend(known.iter().map(line));
        now.insert(labels.commit.clone(), found);
    }
    if all.is_empty() {
        println!(
            "no labels in {}, so no walk is checked: `{CLI} reach label <rev>` writes the first",
            reach_labels::dir(git.root()).display()
        );
    } else {
        summary(&score);
    }
    match &before {
        None if !save && !all.is_empty() => {
            println!("no baseline yet: `{CLI} reach check --save` keeps this run as one")
        }
        Some(_) if regressed.is_empty() => {
            println!("against the baseline: no real door lost, no wrong door back")
        }
        _ => {}
    }
    say("KNOWN GAP", "real doors the walk does not list, and the team knows", &gaps);
    say("LOST", "the packs saw these, the code still has them, and no pack sees them now", &lost);
    if let Some(accept) = accept {
        println!("  teach the pack to read it again, or, if the loss is meant: `{accept}`");
    }
    say("REGRESSION", &format!("against {}", base_path.display()), &regressed);
    say("MISSING", "labelled real, and the walk does not list them", &unmet);
    if !unmet.is_empty() {
        println!("  to live with one: `{CLI} reach label <rev> --gap LABEL PATH WHY`");
    }
    // Saving is how a regression is accepted. What the labels or the code ask for is not.
    let failed = lost.len() + unmet.len() + if save { 0 } else { regressed.len() };
    if failed > 0 {
        bail!(
            "{} lost from sight, {} regression{}, {} missing{}",
            lost.len(),
            regressed.len(),
            plural(regressed.len()),
            unmet.len(),
            if save { ": no baseline written" } else { "" }
        );
    }
    if save {
        let to = reach_labels::baseline_to(git.root());
        std::fs::create_dir_all(to.parent().context("a baseline has a folder")?)?;
        std::fs::write(&to, serde_json::to_string_pretty(&now)?)?;
        println!("baseline written: {}", to.display());
    }
    Ok(())
}

fn say(what: &str, means: &str, lines: &[String]) {
    if !lines.is_empty() {
        println!("\n{what}  {means}");
        lines.iter().for_each(|l| println!("  {l}"));
    }
}

fn summary(score: &Score) {
    let pct = |n: usize, d: usize| (100 * n).checked_div(d).map_or("-".to_string(), |p| format!("{p}%"));
    println!(
        "\nrecall     {}/{} real doors listed ({})",
        score.real_listed,
        score.real,
        pct(score.real_listed, score.real)
    );
    println!(
        "precision  {}/{} labelled doors listed are real ({})",
        score.listed_real,
        score.listed,
        pct(score.listed_real, score.listed)
    );
    if score.unlabelled > 0 {
        println!("{} listed doors have no verdict: `{CLI} reach label <rev>` shows them", score.unlabelled);
    }
}
