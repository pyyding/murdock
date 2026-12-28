use super::{
    safe::{self, Plan, kept},
    stack::{print_json, said, write_text_hint},
    workspace::git,
};
use crate::session::connect;
use anyhow::Context as _;
use anyhow::{Result, bail};
use murdock_core::{
    brand::{CLI, NAME},
    cli,
    forge::{
        Before, Build, BuildState, CiRun, CiStep, Comment, Forge, InlineAnchor, Member, NewComment, PrState,
        ProviderKind, PullRequest, TestFailure, Unsure, Verdict, build_summary,
        filter::{self, Filter},
        log_tail, stack_order,
    },
    git::journal::Recording,
    link::Which,
    review::{Hunk, Line, LineKind, Scope},
    session::{Answer, Session, Shown, pull_request_number},
    stack::{
        Store,
        asked::{self, By, ToAsk},
        destinations, new_pr, pr_of,
    },
    text::{plural, truncate},
    work::beside,
};

pub(super) fn pr_number(arg: Option<&str>, usage: &str) -> Result<u64> {
    arg.with_context(|| format!("usage: {CLI} {usage}"))?.parse().context("PR number")
}

pub(super) fn prs(args: &[String]) -> Result<()> {
    let mut limit = 50;
    let mut json = false;
    let mut words = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json = true,
            "--limit" => limit = it.next().and_then(|n| n.parse().ok()).context("--limit takes a number")?,
            _ => words.push(a.as_str()),
        }
    }
    let s = connect()?;
    if !words.is_empty() {
        let filter = Filter::parse(&words.join(" "));
        let prs = said(s.of_the_host(|forge| forge.list_prs(&filter, limit))?);
        if json {
            return print_json(&prs.iter().map(|pr| pr_json(&s, pr)).collect::<Vec<_>>());
        }
        println!("{} — {} matching `{filter}`", s.repo.full_name(), prs.len());
        for pr in &prs {
            let state = filter::Status::of(pr.state).map_or("?", filter::Status::word);
            println!(
                "#{:<5} {:<8} {:<60} {} → {}  [{}]  {}",
                pr.id,
                state,
                truncate(&pr.title, 60),
                pr.source_branch,
                pr.goes_to(),
                pr.author,
                pr.updated_on.get(..10).unwrap_or(&pr.updated_on)
            );
        }
        return Ok(());
    }
    let (prs, down) = s.of_the_host(|forge| forge.list_open_prs())?;
    let online = down.is_none();
    let prs = said((prs, down));
    if json {
        return print_json(&prs.iter().map(|pr| pr_json(&s, pr)).collect::<Vec<_>>());
    }
    println!("{} — {} open", s.repo.full_name(), prs.len());
    let found = s.bases_of(&prs, online);
    let prs: Vec<Based> = prs.iter().map(|p| Based(p, found.contains(&p.source_branch))).collect();
    for (depth, Based(pr, base)) in stack_order(&prs) {
        println!(
            "{}#{:<5} {:<60} {} → {}  [{}]{}",
            "  ".repeat(depth),
            pr.id,
            truncate(&pr.title, 60),
            pr.source_branch,
            pr.destination_branch,
            pr.author,
            pr.stack
                .as_ref()
                .map(|st| format!("  stack {} {}/{}", st.number, st.position, st.size))
                .unwrap_or_default()
        );
        if *base {
            println!("{}  (a base: a stack ends here)", "  ".repeat(depth));
        }
    }
    Ok(())
}

fn pr_json(s: &Session, pr: &PullRequest) -> serde_json::Value {
    serde_json::json!({
        "id": pr.id,
        "title": pr.title,
        "description": pr.description,
        "state": format!("{:?}", pr.state),
        "draft": pr.draft,
        "author": pr.author,
        "mine": pr.author_is_me,
        "source": pr.source_branch,
        "destination": pr.goes_to(),
        "updated": pr.updated_on,
        "url": pr.url,
        "link": s.place.url(&Which::Number(pr.id)),
    })
}

struct Based<'a>(&'a PullRequest, bool);

impl murdock_core::forge::Stackable for Based<'_> {
    fn source(&self) -> &str {
        self.0.source()
    }
    fn destination(&self) -> &str {
        self.0.destination()
    }
    fn updated_sort_key(&self) -> &str {
        self.0.updated_sort_key()
    }
    fn is_base(&self) -> bool {
        self.1
    }
}

const BUILDS_USAGE: &str = concat!(
    "usage: ",
    cli!(),
    " builds <PR> [RUN] [--step NAME] [--log [--full | --lines N]] [--tests] [--json] | <PR> rerun NAME"
);

const LOG_TAIL: usize = 80;

#[derive(Default)]
struct BuildsAsk {
    run: Option<String>,
    step: Option<String>,
    log: bool,
    lines: Option<usize>,
    full: bool,
    tests: bool,
    json: bool,
}

impl BuildsAsk {
    fn parse(args: &[String]) -> Result<Self> {
        let mut ask = BuildsAsk::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--step" => ask.step = Some(it.next().context("--step takes a step's name")?.clone()),
                "--log" => ask.log = true,
                "--full" => (ask.log, ask.full) = (true, true),
                "--lines" => {
                    ask.log = true;
                    ask.lines =
                        Some(it.next().and_then(|n| n.parse().ok()).context("--lines takes a number")?);
                }
                "--tests" => ask.tests = true,
                "--json" => ask.json = true,
                f if f.starts_with("--") => bail!("{BUILDS_USAGE}\nno flag {f}"),
                run if ask.run.is_none() => ask.run = Some(run.to_string()),
                _ => bail!("{BUILDS_USAGE}"),
            }
        }
        Ok(ask)
    }

    fn digs(&self) -> bool {
        self.run.is_some() || self.step.is_some() || self.log || self.tests
    }
}

fn find_build<'a>(builds: &'a [Build], name: &str) -> Option<&'a Build> {
    builds
        .iter()
        .find(|b| b.name == name)
        .or_else(|| builds.iter().find(|b| b.name.to_lowercase().contains(&name.to_lowercase())))
}

pub(super) fn builds(args: &[String]) -> Result<()> {
    let id: u64 = args.first().and_then(|a| pull_request_number(a)).context(BUILDS_USAGE)?;
    let s = connect()?;
    // Only the plain answer says when the pull request was updated.
    let ask_pr = || (args.len() == 1).then(|| s.forge.get_pr(id));
    let (builds, pr) = beside("pull request", ask_pr, || s.forge.builds(id));
    let builds = builds?;
    if let [_, verb, name] = args
        && verb == "rerun"
    {
        let b = find_build(&builds, name).with_context(|| format!("#{id} has no build named {name}"))?;
        anyhow::ensure!(s.forge.can_rerun(b), "{} is not a run {} can start again", b.name, s.forge.kind());
        s.forge.rerun_build(b)?;
        println!("#{id}: running {} again", b.name);
        return Ok(());
    }
    let ask = BuildsAsk::parse(&args[1..])?;
    if ask.digs() {
        return dig_builds(s.forge.as_ref(), id, &builds, &ask);
    }
    if ask.json {
        return print_json(&builds);
    }
    match build_summary(&builds) {
        None => println!("#{id}: the host has no builds for this pull request"),
        Some((summary, _)) => println!("#{id} {summary}"),
    }
    if let Some(Some(Ok(pr))) = pr {
        println!("pull request updated {}", pr.updated_on);
    }
    for b in &builds {
        println!(
            "{:<8} {:<48} {:<26} {}",
            b.state.label(),
            truncate(&b.name, 48),
            b.updated_on,
            b.url.as_deref().unwrap_or("(no link)")
        );
        if let Some(d) = &b.description {
            println!("         {d}");
        }
        for l in &b.links {
            println!("         → {} {}", l.url, l.title);
        }
    }
    if builds.iter().any(|b| b.state == BuildState::Failed) {
        println!("why: {} builds {id} --log --tests", CLI);
    }
    Ok(())
}

#[derive(serde::Serialize)]
struct BuildDetail<'a> {
    build: &'a Build,
    run: Option<CiRun>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    logs: Vec<StepLog>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tests: Option<Vec<TestFailure>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tests_error: Option<String>,
}

#[derive(serde::Serialize)]
struct StepLog {
    step: String,
    omitted: usize,
    text: String,
}

fn dig_builds(forge: &dyn Forge, id: u64, builds: &[Build], ask: &BuildsAsk) -> Result<()> {
    let picked: Vec<&Build> = match &ask.run {
        Some(name) => {
            vec![find_build(builds, name).with_context(|| format!("#{id} has no build named {name}"))?]
        }
        None => {
            builds.iter().filter(|b| matches!(b.state, BuildState::Failed | BuildState::Stopped)).collect()
        }
    };
    if picked.is_empty() && !ask.json {
        println!("#{id}: no build failed — name one: {CLI} builds {id} RUN");
        return Ok(());
    }
    let tail = if ask.full { None } else { Some(ask.lines.unwrap_or(LOG_TAIL)) };
    let mut details = Vec::new();
    // GitLab's jobs share one pipeline.
    let mut runs_read = std::collections::HashSet::new();
    for b in picked {
        let run_id = forge.ci_run_of(b)?;
        let run = match &run_id {
            Some(r) if runs_read.insert(r.clone()) => Some(forge.ci_run(r)?),
            Some(_) => continue,
            None => None,
        };
        let mut detail = BuildDetail { build: b, run, logs: Vec::new(), tests: None, tests_error: None };
        if let (Some(r), Some(run)) = (&run_id, &detail.run) {
            let steps: Vec<&CiStep> = match &ask.step {
                Some(w) => {
                    let w = w.to_lowercase();
                    let named: Vec<_> = run
                        .steps
                        .iter()
                        .filter(|s| s.id == w || s.name.to_lowercase() == w)
                        .chain(run.steps.iter().filter(|s| s.name.to_lowercase().contains(&w)))
                        .take(1)
                        .collect();
                    anyhow::ensure!(!named.is_empty(), "{} has no step named {w}", b.name);
                    named
                }
                None => run
                    .steps
                    .iter()
                    .filter(|s| matches!(s.state, BuildState::Failed | BuildState::Stopped))
                    .collect(),
            };
            if ask.log {
                for st in &steps {
                    let full = forge.ci_log(r, &st.id)?;
                    let total = full.lines().count();
                    let text = log_tail(&full, tail);
                    detail.logs.push(StepLog {
                        step: st.name.clone(),
                        omitted: total.saturating_sub(text.lines().count()),
                        text,
                    });
                }
            }
            if ask.tests {
                let step = ask.step.as_ref().and(steps.first().map(|s| s.name.as_str()));
                match forge.ci_tests(r, step) {
                    Ok(t) => detail.tests = Some(t),
                    Err(e) => detail.tests_error = Some(format!("{e:#}")),
                }
            }
        }
        details.push(detail);
    }
    if ask.json {
        return print_json(&details);
    }
    for d in &details {
        print_build_detail(d, ask);
    }
    Ok(())
}

fn print_build_detail(d: &BuildDetail, ask: &BuildsAsk) {
    let b = d.build;
    println!("{:<8} {}  {}", b.state.label(), b.name, b.url.as_deref().unwrap_or("(no link)"));
    let Some(run) = &d.run else {
        println!("         a status another service published: its steps and log are on its page");
        println!();
        return;
    };
    if run.name != b.name {
        println!("         {} · {}", run.name, run.state.label());
    }
    if run.steps.is_empty() && run.done {
        println!(
            "         the run has no steps: the CI did not start any (a workflow or pipeline file that does not parse?)"
        );
    }
    for st in &run.steps {
        let time = st.seconds.map(duration).unwrap_or_default();
        println!("  {:<8} {:<48} {:>8}", st.state.label(), truncate(&st.name, 48), time);
    }
    for log in &d.logs {
        println!();
        match log.omitted {
            0 => println!("── {} · log", log.step),
            n => println!(
                "── {} · last {} lines ({n} above; --full for all)",
                log.step,
                log.text.lines().count()
            ),
        }
        println!("{}", log.text);
    }
    if let Some(e) = &d.tests_error {
        println!();
        println!("── failed tests not read: {e}");
    }
    if let Some(tests) = &d.tests {
        println!();
        match tests.len() {
            0 => println!("── no failed tests in the host's test reports"),
            n => println!("── {n} failed test{}", plural(n)),
        }
        for t in tests {
            println!(
                "  ✗ {} · {}{}",
                t.step,
                t.name,
                t.at.as_deref().map(|a| format!("  ({a})")).unwrap_or_default()
            );
            if let Some(m) = &t.message {
                for l in m.lines().take(12) {
                    println!("      {l}");
                }
            }
        }
    }
    if !ask.log && !ask.tests && run.steps.iter().any(|s| s.state == BuildState::Failed) {
        println!("         --log for the failed steps' last {LOG_TAIL} lines, --tests for the failed tests");
    }
    println!();
}

fn duration(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m {:02}s", s / 60, s % 60),
        s => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

pub(super) fn issues(args: &[String]) -> Result<()> {
    let usage = concat!("usage: ", cli!(), " issues <PR> | KEY…");
    let arg = args.first().map(String::as_str).context(usage)?;
    let Some(id) = pull_request_number(arg) else { return issues_by_key(args) };
    let s = connect()?;
    let Some(tracker) = &s.tracker else {
        println!(
            "#{id}: this repository's connection has no tracker (`tracker = {{ provider = \"jira\", … }}` on its [[connections]] entry)"
        );
        return Ok(());
    };
    let pr = s.forge.get_pr(id)?;
    let tasks = s.tasks_of(&pr);
    if tasks.keys.is_empty() {
        println!("#{id}: names no task in its title, description or branch");
        return Ok(());
    }
    if let Some(e) = &tasks.error {
        bail!("#{id} names {}; {} did not answer: {e}", tasks.keys.join(", "), tracker.kind());
    }
    println!("#{id} names {} · {} knows {}", tasks.keys.join(", "), tracker.kind(), tasks.issues.len());
    for i in &tasks.issues {
        let whose = i.assignee.as_deref().map(|a| format!(" · {a}")).unwrap_or_default();
        println!("{}{whose}", task(i));
    }
    for k in tasks.keys.iter().filter(|k| !tasks.issues.iter().any(|i| &i.key == *k)) {
        println!("{k:<10} (not a task {} knows, or not one this account may see)", tracker.kind());
    }
    Ok(())
}

fn task(i: &murdock_core::tracker::Issue) -> String {
    format!(
        "{:<10} {:<16} {:<8} {}\n           {}",
        i.key,
        truncate(&i.status, 16),
        truncate(i.kind.as_deref().unwrap_or(""), 8),
        truncate(&i.summary, 60),
        i.url
    )
}

fn issues_by_key(args: &[String]) -> Result<()> {
    let (keys, to) = match args.iter().position(|a| a == "--to") {
        Some(at) => {
            let to = args.get(at + 1).context(concat!("usage: ", cli!(), " issues KEY… --to STATUS"))?;
            (&args[..at], (!to.is_empty()).then(|| args[at + 1..].join(" ")))
        }
        None => (args, None),
    };
    let s = connect()?;
    let tracker = s
        .tracker
        .as_ref()
        .context("this repository's connection has no tracker (`tracker = { provider = \"jira\", … }` on its [[connections]] entry)")?;
    println!("{} signs in as {}", tracker.kind(), tracker.whoami()?);
    if let Some(to) = &to {
        for k in keys {
            match murdock_core::tracker::move_to(tracker.as_ref(), k, to)? {
                Some(t) => println!("{k} → {} ({})", t.to, t.name),
                None => println!("{k}: already {to}, or its workflow has no way there"),
            }
        }
    }
    let issues = tracker.issues(keys)?;
    for k in keys {
        match issues.iter().find(|i| &i.key == k) {
            Some(i) => println!("{}", task(i)),
            None => {
                println!("{k:<10} (not a task {} knows, or not one this account may see)", tracker.kind())
            }
        }
    }
    Ok(())
}

/// The conversation comment `one` is in.
fn with_comment<'a>(live: &[&'a Comment], id: u64, one: u64) -> Result<Vec<&'a Comment>> {
    let mut threads = murdock_core::forge::conversations(live).into_iter().map(|(_, thread)| thread);
    threads
        .find(|t| t.iter().any(|c| c.id == one))
        .with_context(|| format!("no comment {one} on pull request {id}"))
}

pub(super) fn comments(args: &[String]) -> Result<()> {
    let usage = concat!("usage: ", cli!(), " comments <PR> [COMMENT_ID]");
    let mut named = args.iter().map(String::as_str).filter(|a| !a.starts_with("--"));
    let id: u64 = named.next().and_then(pull_request_number).context(usage)?;
    let one: Option<u64> = match named.next() {
        Some(a) => Some(a.trim_matches(['#', '[', ']']).parse().ok().context(usage)?),
        None => None,
    };
    let s = connect()?;
    if args.iter().any(|a| a == "--json") {
        let (mut all, down) = s.comments_or_last(id)?;
        if down.is_none() {
            murdock_core::forge::charts::read_in(s.forge.as_ref(), id, &mut all);
        }
        let all = said((all, down));
        let live: Vec<Comment> = all.into_iter().filter(|c| !c.deleted).collect();
        let Some(one) = one else { return print_json(&live) };
        let all: Vec<&Comment> = live.iter().collect();
        return print_json(&with_comment(&all, id, one)?);
    }
    let mut d = said(s.load_pr_or_told(id)?);
    if d.comments.iter().any(|c| c.pending && c.body.contains('@')) {
        let people = s.forge.members().unwrap_or_default();
        for c in d.comments.iter_mut().filter(|c| c.pending) {
            c.body = murdock_core::forge::with_names(&c.body, &people);
        }
    }
    let live: Vec<&Comment> = d.comments.iter().filter(|c| !c.deleted).collect();
    if let Some(one) = one {
        let thread = with_comment(&live, id, one)?;
        let page = murdock_core::review::quote::Page { pr: &d.pr, diff: &d.diff, ahead: d.ahead.as_deref() };
        let said = thread.iter().map(|c| (*c, c.body.clone()));
        print!("{}", murdock_core::review::quote::markdown(page, thread[0].inline.as_ref(), said));
        return Ok(());
    }
    println!(
        "#{} {}  {} → {}  {} comment{}",
        d.pr.id,
        d.pr.title,
        d.pr.source_branch,
        d.pr.goes_to(),
        live.len(),
        plural(live.len())
    );
    let general: Vec<&Comment> = live.iter().copied().filter(|c| c.inline.is_none()).collect();
    if !general.is_empty() {
        println!("\ngeneral");
        print_threads(&general, &Default::default());
    }
    let mut on_line: std::collections::BTreeMap<(usize, usize), (&Hunk, &Line, Vec<&Comment>)> =
        std::collections::BTreeMap::new();
    let mut elsewhere: Vec<&Comment> = Vec::new();
    let mut ranges = std::collections::HashMap::new();
    for c in live.iter().copied().filter(|c| c.inline.is_some()) {
        let a = c.inline.as_ref().unwrap();
        let a = match &d.ahead {
            Some(ahead) => match ahead.to_local(a) {
                Some(a) => a,
                None => {
                    elsewhere.push(c);
                    continue;
                }
            },
            None => a.clone(),
        };
        match d.diff.locate(&a.path, a.to, a.from) {
            Some((h, l)) => {
                ranges.extend(a.range().map(|r| (c.id, r)));
                let key = (
                    d.diff.position(&h.id).unwrap_or(usize::MAX),
                    h.lines.iter().position(|x| std::ptr::eq(x, l)).unwrap_or(0),
                );
                on_line.entry(key).or_insert_with(|| (h, l, Vec::new())).2.push(c);
            }
            None => elsewhere.push(c),
        }
    }
    for (h, l, thread) in on_line.values() {
        let (sign, no) = match l.kind {
            LineKind::Added => ('+', l.new_no),
            LineKind::Removed => ('-', l.old_no),
            LineKind::Context => (' ', l.new_no),
        };
        println!("\n{}  line {}", h.id, no.unwrap_or(0));
        println!("  {sign} {}", l.text);
        print_threads(thread, &ranges);
    }
    let mut seen = Vec::new();
    for c in &elsewhere {
        let a = c.inline.as_ref().unwrap();
        if seen.contains(&a) {
            continue;
        }
        seen.push(a);
        let thread: Vec<&Comment> =
            elsewhere.iter().copied().filter(|c| c.inline.as_ref() == Some(a)).collect();
        let old = if a.to.is_none() { "old " } else { "" };
        let line = match (a.range(), a.to.or(a.from)) {
            (Some((first, last)), _) => format!("{old}lines {first}–{last}"),
            (None, Some(n)) => format!("{old}line {n}"),
            _ => String::new(),
        };
        println!("\n{} {line}  (not in this diff)", a.path);
        print_threads(&thread, &Default::default());
    }
    Ok(())
}

pub(super) fn threads_cmd(args: &[String]) -> Result<()> {
    let [action, pr, comment, words @ ..] = args else {
        bail!("usage: {CLI} threads reply <PR> <COMMENT_ID> <TEXT>");
    };
    if action != "reply" {
        bail!("usage: {CLI} threads reply <PR> <COMMENT_ID> <TEXT>");
    }
    let id = pull_request_number(pr).context("invalid pull request id")?;
    let target: u64 = comment
        .trim_start_matches('#')
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .context("invalid comment id")?;
    let body = words.join(" ");
    if body.trim().is_empty() {
        bail!("a reply needs text; usage: {CLI} threads reply <PR> <COMMENT_ID> <TEXT>");
    }
    let session = connect()?;
    let comments = session.forge.comments(id)?;
    let mut root = target;
    let mut seen = std::collections::HashSet::new();
    loop {
        if !seen.insert(root) {
            bail!("comment #{target} has a cyclic parent chain");
        }
        let current = comments.iter().find(|c| c.id == root).with_context(|| {
            format!(
                "comment #{root} is not on pull request #{id}; list its comments with `{CLI} comments {id}`"
            )
        })?;
        if current.deleted || current.pending {
            bail!("comment #{root} cannot be replied to");
        }
        match current.parent {
            Some(parent) => root = parent,
            None => break,
        }
    }
    let posted = say(&session, id, &NewComment::reply(root, body.trim()), Before::Read(&comments))?;
    println!("replied to thread #{root} on pull request #{id} as comment #{}", posted.id);
    Ok(())
}

fn say(s: &Session, id: u64, c: &NewComment, before: Before) -> Result<Comment> {
    s.post(id, c, before).map_err(|e| match e.is::<Unsure>() {
        true => e.context(format!("look with `{CLI} comments {id}` before you send it again")),
        false => e,
    })
}

fn print_threads(all: &[&Comment], ranges: &std::collections::HashMap<u64, (u32, u32)>) {
    let known = |id: u64| all.iter().any(|c| c.id == id);
    // As deep as the replies go: a stack of open comments, as in `change::push_threads`.
    let mut open = vec![(None, 1, 0)];
    let mut opened = std::collections::HashSet::new();
    while let Some(top) = open.last_mut() {
        let (parent, depth) = (top.0, top.1);
        let Some(i) = (top.2..all.len()).find(|&i| match parent {
            None => all[i].parent.is_none_or(|p| !known(p)),
            Some(p) => all[i].parent == Some(p),
        }) else {
            open.pop();
            continue;
        };
        top.2 = i + 1;
        let c = all[i];
        let is_root = parent.is_none();
        let pad = "  ".repeat(depth);
        let mut lines = c.body.lines();
        let when = c.created_on.get(..10).unwrap_or(&c.created_on);
        let resolved = if c.resolved { " (resolved)" } else { "" };
        let on = ranges.get(&c.id).filter(|_| is_root).map(|(a, b)| format!(" lines {a}–{b}"));
        let on = on.unwrap_or_default();
        println!("{pad}[{}] {} {when}{on}{resolved}: {}", c.id, c.author, lines.next().unwrap_or(""));
        for l in lines {
            println!("{pad}    {l}");
        }
        if opened.insert(c.id) {
            open.push((Some(c.id), depth + 1, 0));
        }
    }
}

fn send_review(s: &Session, id: u64, verb: &str, read: Option<&str>, asked: &[String]) -> Result<()> {
    let verdict = match verb {
        "approve" => Some(Verdict::Approve),
        "request-changes" => Some(Verdict::RequestChanges),
        _ => None,
    };
    let batch = match s.pending() {
        Ok(lib) => lib.load(&Scope::PullRequest(id))?.unwrap_or_default(),
        Err(_) => Default::default(),
    };
    let head = match (verdict, read) {
        (Some(_), None) => s.pr_now(id)?.source_commit,
        _ => read.map(str::to_string),
    };
    if !batch.is_empty() || safe::must_ask() {
        let at = match &head {
            Some(head) => Some(head.clone()),
            None => s.pr_now(id)?.source_commit,
        };
        let at = at.map(|c| format!(" at {}", murdock_core::git::twelve(&c))).unwrap_or_default();
        let with = verdict.map_or(String::new(), |v| format!(" with \"{}\"", v.done()));
        let mut said = Plan::new();
        said.say(format!("Goes to #{id}{at}{with}:"));
        for c in &batch.comments {
            let at = c.inline.as_ref().map_or("on the change".to_string(), |a| {
                format!("{}:{}", a.path, a.to.or(a.from).map_or("?".to_string(), |n| n.to_string()))
            });
            say_under(&mut said, &at, &c.body);
        }
        if !batch.summary.trim().is_empty() {
            say_under(&mut said, "summary", batch.summary.trim());
        }
        if !said.ask(asked, "Send it?")? {
            return Ok(());
        }
    }
    let words = Some(batch.summary).filter(|w| !w.trim().is_empty());
    let sent = s.send_review(
        id,
        &Answer { held: Some(Shown::of(batch.comments.iter().map(|c| &c.body))), words, verdict, read: head },
    );
    println!("#{id}: {}", sent?.says());
    Ok(())
}

fn say_under(said: &mut Plan, at: &str, text: &str) {
    let mut lines = text.lines();
    said.say(format!("  {at}  {}", lines.next().unwrap_or_default()));
    for l in lines {
        said.say(format!("    {l}"));
    }
}

fn print_checks(forge: &dyn Forge, id: u64) -> Result<()> {
    use murdock_core::forge::rules::{Rule, Standing, Word};
    let pr = forge.get_pr(id)?;
    let Some(rules) = forge.merge_rules(&pr)? else {
        println!("{} does not say what it requires before a merge", forge.kind().label());
        return Ok(());
    };
    let rules = rules.judged(&pr);
    println!("#{id} into {}", pr.destination_branch);
    if rules.auto_merge == Some(true) {
        println!("auto-merge is on. Cancel with `{CLI} pr {id} auto-merge cancel`");
    } else if rules.can_schedule()
        && let Some(head) = &pr.source_commit
    {
        println!(
            "merge when the builds pass with `{CLI} pr {id} auto-merge {head} --into {}`",
            pr.destination_branch
        );
    }
    for c in &rules.checks {
        let mark = match c.own_word() {
            Word::Ready => "✓",
            Word::Waiting => "…",
            Word::Blocked => "✗",
            Word::Unknown => "?",
        };
        let soft = if c.standing != Standing::Met && !c.blocks { " (does not stop the merge)" } else { "" };
        println!("{mark} {}{soft}", c.says());
    }
    if let Some(ways) = &rules.strategies {
        let ways: Vec<&str> = ways.iter().map(|w| w.label()).collect();
        println!("merges by: {}", ways.join(", "));
    }
    let finishes = rules.only_waits() && rules.blocking().all(|c| c.rule != Rule::External);
    match rules.word() {
        _ if rules.refusal().is_none() => println!("the host would merge it now"),
        w @ Word::Waiting if finishes => println!("{}: the host would merge it once those finish", w.says()),
        w @ Word::Waiting => println!("{}: the host would merge it once those marked … are met", w.says()),
        w => println!("{}: the host would refuse it now", w.says()),
    }
    if rules.over().is_some() {
        println!("you may merge over the rules, and a merge from here does");
    }
    Ok(())
}

pub(super) fn pr_cmd(args: &[String]) -> Result<()> {
    const USAGE: &str = concat!(
        "usage: ",
        cli!(),
        " pr new [--onto BRANCH]\n       ",
        cli!(),
        " pr conventions\n       ",
        cli!(),
        " pr <PR | BRANCH> [show] [--json]\n       ",
        cli!(),
        " pr <PR | BRANCH> title | description   (print it)\n       ",
        cli!(),
        " pr <PR | BRANCH> title TEXT\n       ",
        cli!(),
        " pr <PR | BRANCH> description TEXT | --file FILE | -\n       ",
        cli!(),
        " pr <PR> auto-merge HEAD --into BRANCH | cancel [--yes]\n       ",
        cli!(),
        " pr <PR> checks   (what the host requires before it merges)\n       ",
        cli!(),
        " pr <PR | BRANCH> commits [--json]\n       ",
        cli!(),
        " pr <PR | BRANCH> reviewers [add NAME | remove NAME | rerequest NAME]\n       ",
        cli!(),
        " pr <PR> draft on|off\n       ",
        cli!(),
        " pr <PR> approve [HEAD] | unapprove | request-changes [HEAD] | unrequest-changes | send-review\n       ",
        cli!(),
        " pr <PR> comment add TEXT [--at PATH:LINE HEAD] | <ID> resolve|reopen|delete|edit TEXT\n       ",
        cli!(),
        " pr <PR> attach FILE [ALT]"
    );
    let id: u64 = match args.first().map(String::as_str) {
        Some("new") => return safe::recorded(|rec| pr_new(kept(rec)?, args)),
        Some("conventions") => {
            println!("{}", pr_conventions(&connect()?));
            return Ok(());
        }
        Some(n)
            if matches!(
                args.get(1).map(String::as_str),
                None | Some("title" | "description" | "commits" | "reviewers" | "show" | "--json")
            ) && n.parse::<u64>().is_err()
                && !n.starts_with("pull-request:") =>
        {
            return pr_text_local(n, &args[1..]);
        }
        Some(n) => pull_request_number(n).with_context(|| USAGE.to_string())?,
        None => bail!("{USAGE}"),
    };
    let s = connect()?;
    let forge: &dyn Forge = s.forge.as_ref();
    let rest: Vec<&str> = args[1..].iter().map(String::as_str).collect();
    let asked: Vec<String> =
        rest.iter().filter(|a| matches!(**a, "--yes" | "-y")).map(|_| "--yes".to_string()).collect();
    match rest.as_slice() {
        [] | ["show"] | ["--json"] | ["show", "--json"] => {
            print_pr_text(&s, &read_pr(&s, id)?, rest.contains(&"--json"))?;
        }
        ["title"] => println!("{}", said(s.pr_or_last(id)?).title),
        ["description"] => println!("{}", read_pr(&s, id)?.description),
        [field @ ("title" | "description"), value @ ..] => {
            let text = pr_text_arg(value)?;
            let pr = match *field {
                "title" => forge.update_pr_text(id, Some(&text), None)?,
                _ => {
                    let was = forge.get_pr(id)?;
                    media_up(forge, &was.source_branch, id, was.written(), &text)?
                }
            };
            println!("#{}: {field} saved — {}", pr.id, pr.title);
            if *field == "description" {
                say_left_here(pr.written());
            }
        }
        ["checks"] => print_checks(forge, id)?,
        ["commits"] | ["commits", "--json"] => {
            print_commits(&said(s.load_pr_or_told(id)?).commits, rest.len() > 1)?
        }
        ["auto-merge", "cancel"] | ["auto-merge", "cancel", "--yes"] => {
            let pr = forge.get_pr(id)?;
            let rules = forge.merge_rules(&pr)?.context("Auto-merge is unavailable here")?;
            anyhow::ensure!(rules.auto_merge == Some(true), "No auto-merge for #{id}");
            let at = pr.source_commit.as_deref().unwrap_or_default();
            let at = murdock_core::git::twelve(at);
            let mut said = Plan::new();
            said.say(format!("Cancel auto-merge for #{id} ({})", pr.title));
            said.say(format!("{} at {at} → {}", pr.source_branch, pr.destination_branch));
            if said.ask(&asked, "Cancel it?")? {
                forge.cancel_auto_merge(id)?;
                println!("Cancelled auto-merge for #{id}");
            }
        }
        ["auto-merge", head, "--into", into] | ["auto-merge", head, "--into", into, "--yes"] => {
            use murdock_core::forge::rules;
            use murdock_core::stack::merge::{Shown, schedule};
            let pr = forge.get_pr(id)?;
            let shown = s.git().ok().and_then(|git| Shown::now(git, &pr));
            let req = rules::to_schedule(forge, &pr, (*head, *into), s.merge)?;
            let mut plan = Plan::new();
            plan.say(format!(
                "{} #{id} at {head} into {into} when the builds pass. Keep the source branch.",
                req.strategy.verb()
            ));
            if plan.ask(&asked, "Let the host merge it?")? {
                let done = schedule(s.git().ok(), forge, (id, into), &req, shown.as_ref())?;
                println!("{}", done.says(id));
            }
        }
        ["auto-merge", ..] => bail!(
            "say which commit and branch you read: {CLI} pr {id} auto-merge HEAD --into BRANCH. `{CLI} pr {id} checks` prints both"
        ),
        ["reviewers"] => print_reviewers(&s, &said(s.pr_or_last(id)?))?,
        ["reviewers", verb @ ("add" | "remove"), name] => {
            let pr = forge.get_pr(id)?;
            let who = one_member(forge, name)?;
            let (add, off) = if *verb == "add" { (vec![&*who.id], vec![]) } else { (vec![], vec![&*who.id]) };
            safe::recorded(|rec| {
                let done = asked::change(rec, forge, &pr, &add, &off)?;
                match done.unasked {
                    none if none.is_empty() => {
                        println!("{} {}", if *verb == "add" { "added" } else { "removed" }, who.name)
                    }
                    said => said.iter().for_each(|s| println!("{s}")),
                }
                print_reviewers(&s, &done.pr)
            })?;
        }
        ["reviewers", "rerequest", name] => {
            let who = one_member(forge, name)?;
            forge.rerequest_review(id, &who.id)?;
            println!("asked {} to review #{id} again", who.name);
        }
        ["draft", "on"] => {
            forge.set_draft(id, true)?;
            println!("#{id} is a draft");
        }
        ["draft", "off", _yes @ ..] => {
            let pr = forge.get_pr(id)?;
            let waits = s.git().map_or(Ok(Vec::new()), |g| asked::waiting(g, &pr))?;
            let names = asked::names_of(&waits);
            if !waits.is_empty() || safe::must_ask() {
                let mut said = Plan::new();
                if pr.draft {
                    said.say(format!("#{id} is marked ready for review"));
                }
                let who = if waits.is_empty() { "nobody" } else { &names };
                said.say(format!("#{id} asks {who} to review it"));
                if !said.ask(&asked, "Ask them?")? {
                    return Ok(());
                }
            }
            let ids: Vec<&str> = waits.iter().map(|m| m.id.as_str()).collect();
            safe::recorded(|rec| {
                let done = asked::ready(rec, forge, &pr, &ids)?;
                println!("#{id} is ready for review");
                let told: Vec<Member> = waits.iter().filter(|m| done.pr.asks(&m.id)).cloned().collect();
                if !told.is_empty() {
                    println!("asked {} to review it", asked::names_of(&told));
                }
                done.unasked.iter().for_each(|s| println!("{s}"));
                Ok(())
            })?;
        }
        [verb @ ("approve" | "request-changes" | "send-review"), args @ ..] => {
            let head = args.iter().find(|a| !a.starts_with('-'));
            send_review(&s, id, verb, head.copied(), &asked)?;
        }
        ["unapprove"] => {
            forge.unapprove(id)?;
            println!("#{id}: your approval is taken back");
        }
        ["unrequest-changes"] => {
            forge.unrequest_changes(id)?;
            println!("#{id}: request for changes taken back");
        }
        ["comment", _, verb, ..] if *verb != "delete" && safe::must_ask() => {
            bail!(safe::Misuse("--yes=CODE is for a plan, and only a comment's delete prints one".into()))
        }
        ["comment", cid, verb @ ("resolve" | "reopen")] => {
            forge.resolve_comment(id, cid.parse().context("comment id")?, *verb == "resolve")?;
            println!("[{cid}] {}", if *verb == "resolve" { "resolved" } else { "reopened" });
        }
        ["comment", "add", text, at @ ..] => {
            let c = NewComment::general(text.trim());
            let c = match at {
                [] => c,
                ["--at", place, head] => {
                    let (path, line) = place.rsplit_once(':').context("--at takes PATH:LINE")?;
                    let line = line.parse().context("--at takes PATH:LINE")?;
                    anyhow::ensure!(head.len() >= 12, "HEAD needs at least 12 characters of the commit");
                    let inline = Some(InlineAnchor::line(path, Some(line), None));
                    NewComment { inline, head: Some((*head).into()), ..c }
                }
                ["--at", _] => bail!(
                    "say which commit you read that line on: --at PATH:LINE HEAD. `{CLI} diff {id}` prints it"
                ),
                _ => bail!(
                    "put the comment in quotes: {CLI} pr {id} comment add \"TEXT\" [--at PATH:LINE HEAD]"
                ),
            };
            if text.trim().is_empty() {
                bail!("a comment needs text");
            }
            let c = say(&s, id, &c, Before::Unread)?;
            println!("[{}] {}: {}", c.id, c.author, c.body);
            say_left_here(&c.body);
        }
        ["comment", cid, "delete", _yes @ ..] => {
            let comment: u64 = cid.parse().context("comment id")?;
            let all = forge.comments(id)?;
            let c = all.iter().find(|c| c.id == comment && !c.deleted);
            let c = c.with_context(|| format!("#{id} has no comment {comment}"))?;
            let mut said = Plan::new();
            said.say(format!("[{comment}] {}: {}", c.author, c.body));
            let replies = all.iter().filter(|r| r.parent == Some(comment) && !r.deleted).count();
            if replies > 0 {
                said.say(format!("{replies} repl{} under it", if replies == 1 { "y is" } else { "ies are" }));
            }
            if !said.ask(&asked, "Delete it? It cannot be brought back.")? {
                return Ok(());
            }
            forge.delete_comment(id, comment)?;
            println!("[{comment}] deleted");
        }
        ["comment", cid, "edit", text] => {
            let c = forge.update_comment(id, cid.parse().context("comment id")?, text)?;
            println!("[{}] {}: {}", c.id, c.author, c.body);
            say_left_here(&c.body);
        }
        ["attach", file, alt @ ..] => {
            let pr = forge.get_pr(id)?;
            let git = s.git.as_ref().context("attach needs a checkout of the repository")?;
            let branch = pr.branch_here()?;
            let alt = alt.join(" ");
            let caption = (!alt.is_empty()).then_some(alt.as_str());
            murdock_core::review::assets::add(git, branch, std::path::Path::new(file), caption, true)?;
            let done = murdock_core::review::assets::publish(git, forge, branch, id)?;
            for href in &done.sent {
                println!("#{id}: attached {href}");
            }
            if let Some(why) = done.waiting {
                bail!("still queued: {why}");
            }
        }
        _ => bail!("{USAGE}"),
    }
    Ok(())
}

/// Pull request `id` with the charts of its description, read from its attachments where they are kept there.
fn read_pr(s: &Session, id: u64) -> Result<PullRequest> {
    let forge = s.forge.as_ref();
    // Looking for charts reads the comments, which are kept by then.
    let comments = || (!forge.kind().draws_charts()).then(|| forge.comments(id));
    let (read, _) = beside("comments", comments, || s.pr_or_last(id));
    let (mut pr, down) = read?;
    if down.is_some() {
        return Ok(said((pr, down)));
    }
    murdock_core::forge::charts::read_pr(forge, &mut pr);
    if let Err(e) = forge.look_for_charts(id) {
        tracing::debug!(target: "murdock::http", "#{id}: its attachments were not listed: {e:#}");
    }
    Ok(pr)
}

fn say_left_here(text: &str) {
    murdock_core::forge::charts::left_here(text).iter().for_each(|l| println!("{l}"));
}

fn pr_conventions(s: &crate::session::Session) -> String {
    let own = s.git().ok().and_then(murdock_core::conventions::own);
    let rules = own.unwrap_or_else(|| murdock_core::conventions::OURS.trim().to_string());
    format!(
        "How to write a pull request's title and description here:\n\n{}\n\nRead what it says now with `{CLI} pr <PR | BRANCH>` (or `… title` / `… description` alone); write them with `{CLI} pr <PR | BRANCH> title TEXT` and `{CLI} pr <PR | BRANCH> description TEXT | --file FILE | -` (a branch is its local PR; an open one is written by its number); a local PR not made yet takes them at birth: `{CLI} track [PARENT] --title TEXT --description-file FILE`.",
        rules.trim()
    )
}

/// A description written to host pull request `pr`, its pictures and recordings named by file or
/// `asset:N` filed as the branch's assets and sent up through the connection's artifact storage, each where
/// it stands (`put_description`). Each file is printed as it goes up: an upload cannot be taken
/// back, even when a later one fails.
fn media_up(
    forge: &dyn Forge,
    branch: &str,
    pr: u64,
    before: &str,
    text: &str,
) -> Result<murdock_core::forge::PullRequest> {
    use murdock_core::review::assets;
    let (_, git) = git()?;
    let cwd = std::env::current_dir()?;
    let takes = assets::Takes { cwd: &cwd, before: Some(before) };
    let mut written = None;
    assets::put_description(
        &git,
        forge,
        branch,
        pr,
        &takes,
        text,
        &mut |f| match f.new {
            true => println!("sent {} to the host: {}", f.name, f.url),
            false => println!("{} was sent before: {}", f.name, f.url),
        },
        |text| {
            written = Some(forge.update_pr_text(pr, None, Some(text))?);
            Ok(())
        },
    )?;
    written.context("the description was not written")
}

/// The same for a local PR: filed now, sent up when `push` makes the pull request.
pub(super) fn media_in(
    git: &murdock_core::git::Git,
    branch: &str,
    before: Option<&str>,
    text: &str,
) -> Result<String> {
    let cwd = std::env::current_dir()?;
    let takes = murdock_core::review::assets::Takes { cwd: &cwd, before };
    murdock_core::review::assets::take_in(git, branch, text, &takes)
}

fn pr_text_arg(value: &[&str]) -> Result<String> {
    let text = match value {
        ["--file", path] => std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?,
        ["-"] => std::io::read_to_string(std::io::stdin()).context("reading stdin")?,
        [] => bail!("say what to write: TEXT, `--file FILE` or `-` for stdin"),
        words => words.join(" "),
    };
    Ok(text.trim().to_string())
}

fn pr_text_local(branch: &str, args: &[String]) -> Result<()> {
    let (s, git) = git()?;
    let git = &git;
    let rest: Vec<&str> = args.iter().map(String::as_str).collect();
    if matches!(rest.as_slice(), ["commits"] | ["commits", "--json"]) {
        let commits = match open_pr_of(git, s.forge.as_ref(), branch) {
            Ok(Some(pr)) => said(s.load_pr_or_told(pr.id)?).commits,
            _ => {
                let mut all = s.load_draft(branch, None)?.commits;
                // The window marks none of a branch that was never sent.
                if git.rev_parse(&murdock_core::git::on_origin(branch)).is_err() {
                    all.iter_mut().for_each(|row| row.unpushed = true);
                }
                all
            }
        };
        return print_commits(&commits, rest.len() > 1);
    }
    if matches!(
        rest.as_slice(),
        [] | ["show"] | ["--json"] | ["show", "--json"] | ["title"] | ["description"]
    ) {
        if let Ok(Some(pr)) = open_pr_of(git, s.forge.as_ref(), branch) {
            return match rest.as_slice() {
                ["title"] => {
                    println!("{}", pr.title);
                    Ok(())
                }
                ["description"] => {
                    println!("{}", read_pr(&s, pr.id)?.description);
                    Ok(())
                }
                _ => print_pr_text(&s, &read_pr(&s, pr.id)?, rest.contains(&"--json")),
            };
        }
        return read_local_pr(&s, git, branch, &rest);
    }
    if let ["reviewers", rest @ ..] = rest.as_slice() {
        return match rest {
            [] => local_reviewers(&s, git, None, branch, rest),
            _ => safe::recorded(|rec| local_reviewers(&s, git, rec, branch, rest)),
        };
    }
    let (field, value) = match rest.as_slice() {
        ["title", v @ ..] => (murdock_core::stack::PrField::Title, v),
        ["description", v @ ..] => (murdock_core::stack::PrField::Description, v),
        _ => bail!("usage: {CLI} pr BRANCH title TEXT | description TEXT|--file FILE|-"),
    };
    only_local(git, s.forge.as_ref(), branch, &[field])?;
    let text = pr_text_arg(value)?;
    safe::recorded(|rec| {
        let git = kept(rec)?;
        let store = Store::load(git)?;
        let parent = store.branches.get(branch).map(|t| t.parent.clone());
        let text = match field {
            murdock_core::stack::PrField::Description => {
                let before = murdock_core::stack::local_pr(git, &store, branch, parent.as_deref()).ok();
                media_in(git, branch, before.map(|pr| pr.description).as_deref(), &text)?
            }
            _ => text.clone(),
        };
        let parent = parent.map_or_else(|| git.trunk(), Ok)?;
        println!("{}", murdock_core::stack::set_pr_text(git, branch, &parent, field, &text)?);
        Ok(())
    })
}

/// Refuses words for the local pull request of a branch that the host has open, and says how those are written.
pub(super) fn only_local(
    git: &murdock_core::git::Git,
    forge: &dyn Forge,
    branch: &str,
    fields: &[murdock_core::stack::PrField],
) -> Result<()> {
    use murdock_core::stack::{PrField, open_as};
    let Some(id) = open_as(git, forge, branch)? else { return Ok(()) };
    let how = fields.iter().map(|f| match f {
        PrField::Title => format!("`{CLI} pr {id} title TEXT`"),
        PrField::Description => format!("`{CLI} pr {id} description --file FILE`"),
    });
    let how = how.collect::<Vec<_>>().join(" and ");
    bail!(
        "{branch} is open as #{id}, and by its name only a local pull request is written; nothing was changed. \
         On the host: {how}"
    )
}

/// Whom a local pull request asks once it is pushed.
fn local_reviewers(
    s: &Session,
    git: &murdock_core::git::Git,
    rec: Option<&Recording>,
    branch: &str,
    rest: &[&str],
) -> Result<()> {
    let forge = s.forge.as_ref();
    let store = Store::load(git)?;
    anyhow::ensure!(git.branch_exists(branch), "no local branch {branch}");
    if let Some(pr) = open_pr_of(git, forge, branch)? {
        bail!("{branch} is open as #{0}: `{CLI} pr {0} reviewers`", pr.id);
    }
    match rest {
        [] => {}
        [verb @ ("add" | "remove"), name] => {
            let add = *verb == "add";
            let who = match add {
                true => one_member(forge, name)?,
                // Somebody who left the workspace is in no member list, and can still be taken off.
                false => one_of(&asked::of(git, forge, &store, branch).people, name)?,
            };
            let parent = match store.get(branch) {
                Some(t) => t.parent.clone(),
                None => git.trunk()?,
            };
            asked::choose(kept(rec)?, forge, branch, &parent, &who, add)?;
        }
        _ => bail!("usage: {CLI} pr BRANCH reviewers [add NAME | remove NAME]"),
    }
    let to_ask = asked::of(git, forge, &Store::load(git)?, branch);
    println!("{branch}: {}", to_ask.why(forge.kind()));
    for m in &to_ask.people {
        println!("{:<28} asked when it is pushed", m.name);
    }
    Ok(())
}

/// `members default`: whom a new pull request asks here, and the list of ours where the host has none.
fn default_reviewers(args: &[&str]) -> Result<()> {
    use murdock_core::config::{Config, DefaultReviewer};
    let s = connect()?;
    let forge = s.forge.as_ref();
    let now = asked::by_default(&s.repo, forge);
    let now = match args {
        [] => now,
        [verb @ ("add" | "remove"), name] => {
            let kind = forge.kind().label();
            if now.by == By::Host && *verb == "add" {
                bail!("{kind} sets the default reviewers here; change them on {kind}");
            }
            let mut people = asked::set_here(&s.repo);
            if *verb == "add" {
                let who = one_member(forge, name)?;
                people.retain(|m| m.id != who.id);
                people.push(who);
            } else {
                let who = one_of(&people, name)?;
                people.retain(|m| m.id != who.id);
            }
            let who = |m: &Member| DefaultReviewer { id: m.id.clone(), name: m.name.clone() };
            Config::write_repo_reviewers(&s.repo, &people.iter().map(who).collect::<Vec<_>>())?;
            asked::by_default(&s.repo, forge)
        }
        _ => bail!("usage: {CLI} members default [add NAME | remove NAME]"),
    };
    println!("A new pull request in {}: {}", s.repo.full_name(), now.why(forge.kind()));
    now.people.iter().for_each(|m| println!("{}", m.name));
    Ok(())
}

/// Numbered as the window numbers them.
fn print_commits(all: &[murdock_core::session::CommitRow], json: bool) -> Result<()> {
    if json {
        let one = |(ix, row): (usize, &murdock_core::session::CommitRow)| {
            let c = &row.commit;
            serde_json::json!({
                "number": ix + 1,
                "sha": c.sha,
                "title": c.message.subject,
                "author": c.author,
                "date": c.date,
                "pushed": !row.unpushed,
            })
        };
        return print_json(&all.iter().enumerate().map(one).collect::<Vec<_>>());
    }
    if all.is_empty() {
        println!("no commits to list");
    }
    let wide = all.len().to_string().len();
    for (ix, row) in all.iter().enumerate() {
        let left = if row.unpushed { "  (not pushed)" } else { "" };
        let c = &row.commit;
        println!("{:>wide$}  {}  {}  [{}]{left}", ix + 1, c.short(), c.message.subject, c.author);
    }
    Ok(())
}

fn print_pr_text(s: &Session, pr: &PullRequest, json: bool) -> Result<()> {
    if json {
        return print_json(&pr_json(s, pr));
    }
    let draft = if pr.draft { ", draft" } else { "" };
    println!("#{} {}", pr.id, pr.title);
    println!("{} → {}  ({:?}{draft}, by {})", pr.source_branch, pr.goes_to(), pr.state, pr.author);
    println!();
    println!("{}", if pr.description.trim().is_empty() { "(no description)" } else { pr.description.trim() });
    Ok(())
}

fn read_local_pr(s: &Session, git: &murdock_core::git::Git, branch: &str, rest: &[&str]) -> Result<()> {
    let store = Store::load(git)?;
    let parent = store.branches.get(branch).map(|t| t.parent.clone());
    let pr = murdock_core::stack::local_pr(git, &store, branch, parent.as_deref())?;
    match rest {
        ["title"] => println!("{}", pr.title),
        ["description"] => println!("{}", pr.description),
        _ if rest.contains(&"--json") => print_json(&serde_json::json!({
            "branch": pr.branch,
            "parent": pr.parent,
            "title": pr.title,
            "description": pr.description,
            "title_written": pr.title_written,
            "description_written": pr.description_written,
            "reviewers": to_ask(s, git, &store, branch).map(|(a, _)| a.people.into_iter().map(|m| m.name).collect::<Vec<_>>()),
            "commits": pr.commits,
            "local": true,
            "link": s.place.url(&Which::Branch(branch.to_string())),
        }))?,
        _ => {
            let from = |w: bool| if w { "written" } else { "from the commits" };
            println!("{} (local PR)", pr.title);
            println!(
                "{branch} → {}  ({} commit{}; title {}, description {})",
                pr.parent.as_deref().unwrap_or("no destination yet"),
                pr.commits,
                plural(pr.commits),
                from(pr.title_written),
                from(pr.description_written)
            );
            if let Some((asks, kind)) = to_ask(s, git, &store, branch) {
                let who = if asks.people.is_empty() { "nobody".into() } else { asks.names() };
                println!("asks {who} when it is pushed ({})", asks.why(kind));
            }
            println!();
            println!(
                "{}",
                if pr.description.trim().is_empty() { "(no description)" } else { pr.description.trim() }
            );
        }
    }
    Ok(())
}

fn open_pr_of(git: &murdock_core::git::Git, forge: &dyn Forge, branch: &str) -> Result<Option<PullRequest>> {
    Ok(pr_of(git, forge, branch)?.filter(|p| p.state == PrState::Open))
}

/// Read only where the host can be asked: a checkout with no account reads its local pull requests too.
fn to_ask(
    s: &Session,
    git: &murdock_core::git::Git,
    store: &Store,
    branch: &str,
) -> Option<(ToAsk, ProviderKind)> {
    let forge = s.forge.as_ref();
    if open_pr_of(git, forge, branch).ok()?.is_some() {
        return None;
    }
    Some((asked::of(git, forge, store, branch), forge.kind())).filter(|(_, k)| *k != ProviderKind::Local)
}

fn pr_new(git: &Recording, args: &[String]) -> Result<()> {
    let branch = git.current_branch()?;
    let onto = args.iter().position(|a| a == "--onto").and_then(|i| args.get(i + 1)).map(String::as_str);
    if onto.is_none() {
        let candidates = destinations(git, &branch)?;
        println!(
            "{branch} was cut from {}",
            candidates.first().cloned().unwrap_or_else(|| format!("nothing {NAME} can see"))
        );
        if candidates.len() > 1 {
            println!("other branches holding that commit: {}", candidates[1..].join(", "));
        }
    }
    let t = new_pr(git, &branch, onto)?;
    println!("{branch} → {}  (local; `{CLI} push` opens it)", t.parent);
    write_text_hint(&branch, false);
    Ok(())
}

fn print_reviewers(s: &Session, pr: &PullRequest) -> Result<()> {
    let waits = s.git().map_or(Ok(Vec::new()), |g| asked::waiting(g, pr))?;
    if pr.reviewers.is_empty() && waits.is_empty() {
        println!("#{}: no reviewers", pr.id);
    }
    let held = pr.draft && !s.forge.kind().tells_on_drafts();
    for r in &pr.reviewers {
        let verdict = if r.approved {
            "approved"
        } else if r.changes_requested {
            "requested changes"
        } else if held {
            "asked once it is marked ready"
        } else {
            "no verdict yet"
        };
        println!("{:<28} {verdict}{}", r.name, if r.is_me { "  (you)" } else { "" });
    }
    for m in &waits {
        let when = match pr.draft {
            true => "asked once it is marked ready".into(),
            false => format!("not asked yet: `{CLI} pr {} draft off` asks", pr.id),
        };
        println!("{:<28} {when}", m.name);
    }
    Ok(())
}

fn one_member(forge: &dyn Forge, name: &str) -> Result<Member> {
    one_of(&forge.members()?, name)
}

fn one_of(all: &[Member], name: &str) -> Result<Member> {
    let found = Member::named(all, name);
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] => bail!("nobody here matches `{name}`; `{CLI} members` lists everyone"),
        many => bail!(
            "`{name}` could be any of: {}",
            many.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")
        ),
    }
}

pub(super) fn members(args: &[String]) -> Result<()> {
    if args.first().is_some_and(|a| a == "default") {
        return default_reviewers(&args[1..].iter().map(String::as_str).collect::<Vec<_>>());
    }
    let query = args.iter().map(String::as_str).find(|a| !a.starts_with("--"));
    let s = connect()?;
    let all = s.forge.members()?;
    let shown = Member::find(&all, query.unwrap_or_default(), all.len());
    if args.iter().any(|a| a == "--json") {
        return print_json(&shown);
    }
    if shown.is_empty() {
        match query {
            Some(q) => println!("nobody matches `{q}` among {} members", all.len()),
            None => println!("no members"),
        }
    }
    for m in shown {
        println!("{:<28} {}", m.name, m.handle);
    }
    Ok(())
}
