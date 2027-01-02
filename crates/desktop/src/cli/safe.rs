use super::Args;
use anyhow::{Context as _, Result, bail};
use murdock_core::brand::CLI;
use murdock_core::git::Git;
use murdock_core::git::journal::{self, By, Entry, Journal, Record, Recording, State, Told, Way};
use murdock_core::git::undo::Pushed;
use murdock_core::stack::said::submodules;
use murdock_core::stack::{deed::Deed, undo};
use murdock_core::text::plural;
use std::cell::{Cell, RefCell};
use std::io::{BufRead as _, IsTerminal as _, Write as _};

const MISUSED: i32 = 2;
const WAITS: i32 = 3;

/// Refuses a yes that names no plan, for a command an agent runs on what a person said yes to.
pub(super) fn a_code_with_yes(args: &Args) -> Result<()> {
    match args.on("--yes") {
        true => Err(Misuse(
            "show the person the plan first, and give its code: --yes=CODE\nnothing was changed".into(),
        )
        .into()),
        false => Ok(()),
    }
}

#[derive(Debug)]
enum NeedsYes {
    Printed(String),
    Another { given: String, now: String },
    Gone(String),
}

impl std::fmt::Display for NeedsYes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let now = match self {
            NeedsYes::Printed(now) => {
                write!(f, "nothing was changed. ")?;
                now
            }
            NeedsYes::Another { given, now } => {
                write!(f, "nothing was changed: {given} is not the code of this plan, as it is now. ")?;
                now
            }
            NeedsYes::Gone(given) => {
                return write!(
                    f,
                    "nothing was changed: the plan {given} was the code of is not there any more"
                );
            }
        };
        write!(f, "If that is what you want, run {now}")
    }
}

impl std::error::Error for NeedsYes {}

#[derive(Debug)]
pub(super) struct Misuse(pub String);

impl std::fmt::Display for Misuse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for Misuse {}

pub(crate) fn report(e: &anyhow::Error) -> i32 {
    if waits(e) {
        eprintln!("{e}");
        return WAITS;
    }
    eprintln!("error: {e:#}");
    use murdock_core::artifact_files::{Kind, Refused};
    if Refused::kind_of(e) == Kind::NotAllowed {
        eprintln!("to allow it: `{} artifact storage allow`", murdock_core::brand::CLI);
    }
    match e.downcast_ref::<Misuse>().is_some() || e.to_string().starts_with("usage: ") {
        true => MISUSED,
        false => 1,
    }
}

/// What a person at a terminal has to say yes to, once nobody else is kept waiting for it.
#[derive(Debug)]
struct Asked {
    question: String,
    code: String,
}

impl std::fmt::Display for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.question)
    }
}

impl std::error::Error for Asked {}

thread_local! {
    static GIVEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Whether what runs is run again by `asking`.
    static RUNS_AGAIN: Cell<bool> = const { Cell::new(false) };
    /// What a plan said that was said before: shown if it is another one now.
    static UNSAID: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn show(line: &str) {
    UNSAID.with_borrow_mut(|unsaid| match unsaid {
        Some(unsaid) => *unsaid += &format!("{line}\n"),
        None => println!("{line}"),
    });
}

/// Runs what has the repository to itself, up to what it asks. That is asked with the repository free for
/// others, and the yes is to that plan alone: another one by then is shown and asked again.
fn asking(run: impl Fn() -> Result<()>) -> Result<()> {
    let outer = RUNS_AGAIN.replace(true);
    let mut out = run();
    while let Some(Asked { question, code }) = out.as_ref().err().and_then(|e| e.downcast_ref()) {
        if !agrees(question)? {
            println!("nothing was changed");
            return Ok(());
        }
        GIVEN.set(vec![code.clone()]);
        UNSAID.set(Some(String::new()));
        out = run();
        if let Some(unsaid) = UNSAID.take() {
            print!("{unsaid}");
        }
    }
    RUNS_AGAIN.set(outer);
    out
}

const CODE: usize = 8;

pub(super) fn is_code(code: &str) -> bool {
    code.len() == CODE && code.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn given(codes: Vec<String>, run: impl FnOnce() -> Result<()>) -> Result<()> {
    GIVEN.set(codes);
    let out = run();
    match GIVEN.take() {
        codes if out.is_ok() && !codes.is_empty() => Err(NeedsYes::Gone(codes.join(", ")).into()),
        _ => out,
    }
}

pub(super) fn must_ask() -> bool {
    GIVEN.with_borrow(|g| !g.is_empty())
}

fn code_of(text: &str) -> String {
    murdock_core::remote::hash(text)[..CODE].to_string()
}

pub(super) fn code_for(deed: &Deed) -> String {
    code_of(&deed.offer())
}

/// A yes to one thing at a time, for a command that does the rest without any.
pub(super) struct Yeses {
    /// The codes that were given and nothing had yet.
    pub codes: Vec<String>,
    all: bool,
    pub asks: bool,
}

impl Yeses {
    pub fn given(args: &Args) -> Self {
        let (codes, all) = (GIVEN.take(), args.on("--yes"));
        let asks = codes.is_empty() && !all && somebody_is_there();
        Self { codes, all, asks }
    }

    pub fn to(&mut self, deed: &Deed) -> Result<bool> {
        let (code, given) = (code_for(deed), self.codes.len());
        self.codes.retain(|c| *c != code);
        Ok(self.all || self.codes.len() < given || (self.asks && agrees(&deed.offer())?))
    }
}

/// What was said, and how the command is run again where that is not as it was typed. The code is of the lines
/// that were printed and the question, and of nothing else, so a person can see why it is another one.
pub(super) struct Plan(String, Option<String>);

impl Plan {
    pub fn new() -> Self {
        Plan(String::new(), None)
    }

    pub fn run_as(self, words: String) -> Self {
        Plan(self.0, Some(words))
    }

    fn again(&self, code: &str) -> String {
        match &self.1 {
            Some(words) => format!("{CLI} {words} --yes={code}"),
            None => format!("it again with --yes={code}"),
        }
    }

    pub fn say(&mut self, line: impl AsRef<str>) {
        show(line.as_ref());
        self.0.push_str(line.as_ref());
        self.0.push('\n');
    }

    pub fn aside(&self, line: impl AsRef<str>) {
        show(line.as_ref());
    }

    pub fn code(&self, question: &str) -> String {
        code_of(&format!("{}{question}", self.0))
    }

    /// For what a bare `--yes` does not cover, as whoever typed it was not shown it.
    pub fn ask_by_code(self, args: &Args, question: &str) -> Result<bool> {
        self.ask(&args.without("--yes"), question)
    }

    pub fn ask(self, args: &Args, question: &str) -> Result<bool> {
        let (given, now) = (GIVEN.take(), self.code(question));
        if let Some(unsaid) = UNSAID.take() {
            if given.contains(&now) {
                return Ok(true);
            }
            print!("this is not the same any more:\n{unsaid}");
            return Err(Asked { question: question.into(), code: now }.into());
        }
        if args.on("--dry-run") {
            println!("dry run: nothing was changed");
            return Ok(false);
        }
        if !given.is_empty() {
            return match given.contains(&now) {
                true => Ok(true),
                false => Err(NeedsYes::Another { given: given.join(", "), now: self.again(&now) }.into()),
            };
        }
        if args.on("--yes") {
            return Ok(true);
        }
        // One that was not read to its end is not agreed to.
        if !somebody_is_there() || crate::printed::reader_left() {
            return Err(NeedsYes::Printed(self.again(&now)).into());
        }
        if RUNS_AGAIN.get() {
            return Err(Asked { question: question.into(), code: now }.into());
        }
        if agrees(question)? {
            return Ok(true);
        }
        println!("nothing was changed");
        Ok(false)
    }
}

pub(super) fn waits(e: &anyhow::Error) -> bool {
    e.downcast_ref::<NeedsYes>().is_some()
}

pub(super) fn somebody_is_there() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

fn agrees(question: &str) -> Result<bool> {
    if crate::printed::reader_left() {
        return Ok(false);
    }
    Ok(matches!(typed(&format!("{question} [y/N] "))?.to_lowercase().as_str(), "y" | "yes"))
}

pub(super) fn typed(prompt: &str) -> Result<String> {
    eprint!("{prompt}");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

pub(super) fn confirm_rewrite(r: &murdock_core::stack::RewritesShared) -> Result<bool> {
    if !std::io::stdin().is_terminal() || crate::printed::reader_left() {
        return Ok(false);
    }
    eprintln!("{} is {} other work lands on. This push replaces on origin:", r.branch, r.kind);
    for l in &r.lost {
        eprintln!("  {l}");
    }
    let ask =
        format!("Anyone who has these commits will have to fix their copy. Type {} to go ahead: ", r.branch);
    let said = journal::let_go(|| typed(&ask))??;
    Ok(said == r.branch)
}

/// Runs a command that moves branches, or only shows what it would do, which waits for nobody.
pub(super) fn moving(reads: bool, run: impl Fn(Option<&Recording>) -> Result<()>) -> Result<()> {
    match here() {
        Some(git) if reads => journal::reading(&git, |rec| run(Some(rec))),
        _ => recorded(run),
    }
}

/// Runs what moves branches, or the stack's record of them, written down where it runs in a checkout.
pub(super) fn recorded(run: impl Fn(Option<&Recording>) -> Result<()>) -> Result<()> {
    let Some(git) = here() else { return run(None) };
    asking(|| {
        let was = git.rev_parse("HEAD").ok();
        let (out, record) = journal::recorded(&git, By::Command, as_typed(), |rec| run(Some(rec)))?;
        if git.rev_parse("HEAD").ok() != was {
            submodules(&git).iter().for_each(|line| eprintln!("{line}"));
        }
        say(&record);
        out
    })
}

fn here() -> Option<Git> {
    std::env::current_dir().ok().and_then(|dir| Git::open(&dir).ok())
}

/// Says which command before this one was cut off, and how to go on from there.
pub(super) fn name_cut_off() {
    let Some(git) = here() else { return };
    match Journal::of(&git).and_then(|j| j.cut_off()) {
        Ok(all) => all.iter().filter_map(|e| Some((e, e.cut_off()?))).for_each(|(e, said)| {
            let there =
                if e.root == git.root() { String::new() } else { format!(", in {}", e.root.display()) };
            eprintln!("{said}{there}");
        }),
        Err(e) => eprintln!("what was cut off here before cannot be read: {e:#}"),
    }
}

/// What a command that moves something says where it was run outside of a checkout.
pub(super) fn kept(rec: Option<&Recording>) -> Result<&Recording> {
    rec.context("run this inside a checkout")
}

fn say(record: &Record) {
    for p in &record.pushed {
        eprintln!("{}", describe_push(p));
    }
    if let Some(why) = &record.failed {
        eprintln!("(how it ended could not be written down: {why})");
    }
    match &record.entry {
        Some(e @ Entry { way: Way::Back(_), .. }) => eprintln!("undo with `{CLI} undo {}`", e.id()),
        Some(Entry { way: Way::None(why), .. }) if record.moved => {
            eprintln!("no undo covers this:");
            why.iter().for_each(|t| eprintln!("  {}", by_hand(t)));
        }
        _ => {}
    }
}

fn by_hand(Told { what, by_hand }: &Told) -> String {
    format!("{what}. By hand: {by_hand}")
}

fn as_typed() -> String {
    let words: Vec<String> = std::env::args().skip(1).filter(|w| !w.starts_with("--yes=")).collect();
    let line = murdock_core::text::visible(&words.join(" ")).replace('\n', " ");
    murdock_core::text::truncate(&format!("{CLI} {line}"), 72)
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

pub(super) fn describe_push(p: &Pushed) -> String {
    let to = short(&p.after);
    match &p.before {
        None => format!("origin/{}  new, at {to}", p.branch),
        Some(b) if p.replaced == 0 => format!("origin/{}  {} → {to}", p.branch, short(b)),
        Some(b) => {
            let n = p.replaced;
            let gone = match p.without_twin.as_slice() {
                [] => "the same changes, rebased".to_string(),
                some => format!(
                    "{} of them changed or dropped: {}",
                    some.len(),
                    some.iter().take(3).map(|s| format!("“{s}”")).collect::<Vec<_>>().join(", ")
                ),
            };
            format!(
                "origin/{}  {} → {to}, force-pushed with a lease over {n} commit{} ({gone})",
                p.branch,
                short(b),
                plural(n)
            )
        }
    }
}

pub(super) fn undo_cmd(args: &Args) -> Result<()> {
    let git = Git::open(&std::env::current_dir()?).context("run this inside a checkout")?;
    if args.on("--list") {
        return list(&Journal::of(&git)?, git.root(), args.on("--json"));
    }
    // The yes is to the one that was shown, whatever is the newest by then.
    let shown = RefCell::new(None);
    asking(|| undo_one(&git, args, &shown))
}

fn undo_one(git: &Git, args: &Args, shown: &RefCell<Option<String>>) -> Result<()> {
    let _lock = journal::lock(git.git_common_dir(), &as_typed())?;
    let journal = Journal::of(git)?;
    let here = git.root().to_path_buf();
    let asked = args.word(0).map(String::from).or_else(|| shown.borrow().clone());
    let entry = match &asked {
        Some(id) => journal
            .named(id)?
            .with_context(|| format!("nothing here is called {id}: `{CLI} undo --list` has what there is"))?,
        None => match journal.newest(&here)? {
            Some(newest) => {
                unread(&journal)?.iter().for_each(|line| eprintln!("{line}"));
                newest
            }
            None => {
                println!("nothing to undo: no command has moved branches from this checkout");
                unread(&journal)?.iter().for_each(|line| println!("{line}"));
                return Ok(());
            }
        },
    };
    let id = entry.id();
    if asked.is_none() && (must_ask() || args.on("--yes")) {
        bail!(Misuse(format!(
            "say which: `{CLI} undo {id} --yes` is {}, {}. Nothing was changed",
            entry.what, entry.by
        )));
    }
    if entry.root != here && entry.state != State::Unread {
        match entry.root.exists() {
            true => bail!("{id} was done in {}; undo it there", entry.root.display()),
            false => bail!("{id} was done in {}, which is gone", entry.root.display()),
        }
    }
    if entry.state == State::Undone {
        bail!("{id} was undone already; nothing was changed");
    }
    entry.in_turn(git)?;
    *shown.borrow_mut() = Some(id.clone());
    let mut plan = Plan::new().run_as(format!("undo {id}"));
    plan.say(format!("{id}  {}, {}", entry.what, entry.by));
    plan.aside(format!("  ({})", ago(entry.at)));
    plan.say(format!("  in {}", here.display()));
    let question = match (&entry.state, &entry.way) {
        (State::UndoCutOff, _) => {
            plan.say("its undo was cut off, and goes on from there:");
            "Finish it?"
        }
        (_, Way::None(why)) => {
            why.iter().for_each(|t| plan.say(format!("  {}", by_hand(t))));
            bail!("{id} cannot be undone, and nothing was changed; `{CLI} history` has what came before it")
        }
        (state, Way::Back(_)) => {
            if *state == State::CutOff {
                plan.say("it was cut off, and this is what it had changed by then:");
            }
            "Put this back?"
        }
    };
    for line in entry.says(git) {
        plan.say(format!("  {line}"));
    }
    if matches!(&entry.way, Way::Back(undo) if undo.pushes()) {
        plan.say("origin is pushed to, all or nothing, and only if it is still where that left it");
    }
    entry.check(git)?;
    let host = entry.pushes().then(crate::session::connect).transpose()?;
    let forge = host.as_ref().map(|s| s.forge.as_ref());
    let met = undo::meets(git, forge, &entry)?;
    met.iter().for_each(|m| plan.say(m.to_string()));
    let agreed = if met.is_empty() { plan.ask(args, question)? } else { plan.ask_by_code(args, question)? };
    if !agreed {
        return Ok(());
    }
    // A yes runs all of this again, so the host was asked a moment ago.
    for line in undo::undo_met(git, &entry, &met)? {
        println!("{line}");
    }
    Ok(())
}

/// The records nothing can be undone from, which are not to pass for none.
fn unread(journal: &Journal) -> Result<Vec<String>> {
    let mut all = Vec::new();
    for e in journal.list()?.iter().filter(|e| e.state == State::Unread) {
        let Way::None(why) = &e.way else { continue };
        all.push(format!("{}: {}", e.id(), why.iter().map(by_hand).collect::<Vec<_>>().join("; ")));
    }
    Ok(all)
}

fn list(journal: &Journal, here: &std::path::Path, json: bool) -> Result<()> {
    let all = journal.list()?.into_iter().rev();
    let mine: Vec<Entry> = all.filter(|e| e.root == here || e.state == State::Unread).collect();
    let why_not = |e: &Entry| match &e.way {
        Way::Back(_) => None,
        Way::None(why) => Some(why.iter().map(by_hand).collect::<Vec<_>>().join("; ")),
    };
    if json {
        let rows: Vec<_> = mine
            .iter()
            .map(|e| {
                let why = why_not(e);
                serde_json::json!({ "id": e.id(), "command": e.what, "by": e.by, "at": e.at,
                    "state": e.state, "undoable": why.is_none(), "why_not": why })
            })
            .collect();
        return super::stack::print_json(&rows);
    }
    if mine.is_empty() {
        println!("no command has moved branches from this checkout");
    }
    for e in &mine {
        let why = match (e.state, why_not(e)) {
            (State::UndoCutOff, _) => "  its undo was cut off: undo it again to finish".into(),
            (State::CutOff, None) => "  cut off".into(),
            (_, why) => why.map(|why| format!("  ✗ {why}")).unwrap_or_default(),
        };
        let by = if e.state == State::Unread { String::new() } else { format!(", {}", e.by) };
        println!("{:<5} {:<14} {}{by}{why}", e.id(), ago(e.at), e.what);
    }
    Ok(())
}

fn ago(at: u64) -> String {
    match chrono::DateTime::from_timestamp(at as i64, 0).filter(|_| at > 0) {
        Some(t) => crate::when::ago(&t.to_rfc3339()),
        None => "?".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_says_what_it_replaced() {
        let p = |before: Option<&str>, replaced, without_twin: &[&str]| {
            describe_push(&Pushed {
                branch: "a".into(),
                before: before.map(String::from),
                after: "2222222222".into(),
                replaced,
                without_twin: without_twin.iter().map(|s| s.to_string()).collect(),
            })
        };
        assert_eq!(p(None, 0, &[]), "origin/a  new, at 2222222");
        assert_eq!(p(Some("1111111111"), 0, &[]), "origin/a  1111111 → 2222222");
        assert!(p(Some("1111111111"), 1, &[]).ends_with("over 1 commit (the same changes, rebased)"));
        assert!(
            p(Some("1111111111"), 2, &["fix"]).ends_with("2 commits (1 of them changed or dropped: “fix”)")
        );
    }

    #[test]
    fn a_code_is_of_what_was_said_and_of_nothing_beside_it() {
        let plan = |lines: &[&str], aside: &str| {
            let mut plan = Plan::new();
            plan.aside(aside);
            lines.iter().for_each(|l| plan.say(l));
            plan.code("Go?")
        };
        assert!(is_code(&plan(&["a at 1"], "(now)")));
        assert_eq!(plan(&["a at 1"], "(now)"), plan(&["a at 1"], "(5m ago)"));
        assert_ne!(plan(&["a at 1"], ""), plan(&["a at 2"], ""));
        assert_ne!(plan(&["a", "b"], ""), plan(&["b", "a"], ""));
    }

    #[test]
    fn a_code_is_a_yes_to_one_plan_once() {
        let plan = |line: &str| {
            let mut plan = Plan::new();
            plan.say(line);
            plan
        };
        let ask = |line: &str| plan(line).ask(&Args::default(), "Go?");
        let code = plan("a").code("Go?");
        given(vec![code.clone()], || {
            assert!(must_ask());
            assert!(ask("a")?);
            assert!(!must_ask());
            Ok(())
        })
        .unwrap();
        let other = given(vec![code.clone()], || ask("b").map(|_| ())).unwrap_err();
        assert!(waits(&other) && other.to_string().contains(&plan("b").code("Go?")), "{other}");
        let gone = given(vec![code], || Ok(())).unwrap_err();
        assert_eq!(report(&gone), 3, "a command that had nothing to ask did not do it");
        given(Vec::new(), || Ok(())).unwrap();
    }

    #[test]
    fn waiting_for_a_yes_and_misuse_have_codes_of_their_own() {
        assert_eq!(report(&NeedsYes::Printed("1a2b3c4d".into()).into()), 3);
        assert_eq!(report(&NeedsYes::Gone("1a2b3c4d".into()).into()), 3);
        assert_eq!(report(&Misuse("no".into()).into()), 2);
        assert_eq!(report(&anyhow::anyhow!("usage: x")), 2);
        assert_eq!(report(&anyhow::anyhow!("it broke")), 1);
    }
}
