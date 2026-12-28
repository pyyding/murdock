//! Mermaid charts on a host whose pages show one as its text (Bitbucket). What goes to it never holds a chart's
//! text: each is attached to the pull request as a picture with its text inside, and one plain line stands in
//! its place. What comes back has the chart where the line stood, so in the app a chart is in the text
//! everywhere, and is shown once. `cache::Cached` does both, at its edge.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};

pub use murdock_host_text::{Chart, HostText, found};
use murdock_host_text::{Read, read, replaced};

use super::Forge;
use crate::artifact_files::{self, Refused, attached};
use crate::diagram::{MOST_TEXT, picture};

/// A chart that could not be drawn goes up as its text in a file of this kind.
const TEXT: &str = "mmd";
const THERE: &str = "(in Attachments)";
const NOT_THERE: &str = "(could not be attached)";
/// How much the charts put back in one text may add to it. Past that a line stays.
const MOST_BACK: usize = 1_000_000;

/// A line that stands for a chart.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stands {
    whole: Range<usize>,
    name: String,
    /// It says the file is attached.
    there: bool,
}

fn stand_ins(text: &str) -> Vec<Stands> {
    if !text.contains(THERE) && !text.contains(NOT_THERE) {
        return Vec::new();
    }
    let code = read(text).code;
    let mut code = code.iter().peekable();
    let mut at = 0;
    let one = |line: &str| {
        at += line.len();
        let lead = line.find("Diagram: ")?;
        let start = at - line.len() + lead;
        let marks = |c: char| c.is_ascii_digit() || " \t>-*+.)".contains(c);
        while code.next_if(|c| c.end <= start).is_some() {}
        if !line[..lead].chars().all(marks) || code.peek().is_some_and(|c| c.start <= start) {
            return None;
        }
        let said = line[lead..].trim_end_matches(|c: char| c.is_whitespace() || c == '\u{200c}');
        let (name, there) = stands_for(said)?;
        Some(Stands { whole: start..start + said.len(), name, there })
    };
    text.split_inclusive('\n').filter_map(one).collect()
}

/// The files the lines of `text` name.
pub fn names(text: &str) -> BTreeSet<String> {
    stand_ins(text).into_iter().map(|s| s.name).collect()
}

/// Those of them that it says are attached.
pub fn names_attached(text: &str) -> BTreeSet<String> {
    stand_ins(text).into_iter().filter(|s| s.there).map(|s| s.name).collect()
}

/// The file `line` names and whether it says it is attached, when it stands for a chart. A host hands it back
/// with its marks escaped, or without them where it gives plain text.
fn stands_for(line: &str) -> Option<(String, bool)> {
    let plain = line.replace(['\\', '`'], "");
    let rest = plain.strip_prefix("Diagram: ")?;
    let there = rest.strip_suffix(THERE);
    let name = there.or_else(|| rest.strip_suffix(NOT_THERE))?.trim_end();
    let ours = attached::is_diagram(name) && (name.ends_with(".png") || name.ends_with(".mmd"));
    ours.then(|| (name.to_string(), there.is_some()))
}

/// The file a line that stands for a chart names.
pub fn named(line: &str) -> Option<String> {
    stands_for(line).map(|(name, _)| name)
}

/// What the app says in the place of such a line, when the chart itself is not here. Reads no file.
pub fn says(line: &str) -> Option<String> {
    let (name, there) = stands_for(line)?;
    let why = unread(&name).map(|why| format!(": {why}")).unwrap_or_default();
    Some(match there {
        true => format!("A diagram in the pull request's attachments, not read here{why}"),
        false => "A diagram that is only on its author's computer: it could not be attached".into(),
    })
}

/// The plain line that stands for a chart.
pub fn line(name: &str, there: bool) -> String {
    format!("Diagram: `{name}` {}", if there { THERE } else { NOT_THERE })
}

/// The same place on the next line of a quote or a list item: a list's mark is its first line's alone.
fn under(lead: &str) -> String {
    lead.chars().map(|c| if matches!(c, '>' | '\t') { c } else { ' ' }).collect()
}

/// `source` as a fence in a line that begins with `lead`.
fn fenced(source: &str, lead: &str) -> String {
    let mut run = 0;
    let longest = source.chars().map(|c| {
        run = if c == '`' { run + 1 } else { 0 };
        run
    });
    let mark = "`".repeat(longest.max().unwrap_or(0).max(2) + 1);
    let next = format!("\n{}", under(lead));
    let mut out = format!("{mark}mermaid");
    for l in source.split('\n').filter(|_| !source.is_empty()) {
        out.push_str(&next);
        out.push_str(l);
    }
    out + &next + &mark
}

/// What stands before `at` on its line.
fn before(text: &str, at: usize) -> &str {
    &text[text[..at].rfind('\n').map_or(0, |n| n + 1)..at]
}

/// `text` with every chart written the one way `back` writes it.
pub fn tidy(text: &str) -> String {
    replaced(text, &found(text), |c| &c.whole, |c| Some(fenced(&c.source, before(text, c.whole.start))))
}

/// `text` as the app shows it: the chart itself where its line stands, for each one whose file is here.
pub fn back(text: &str) -> String {
    let here = |(n, s): (usize, Stands)| Some((format!("# {n} {}", s.name), held(&s.name)?, s.whole));
    let all: Vec<(String, Arc<str>, Range<usize>)> =
        stand_ins(text).into_iter().enumerate().filter_map(here).collect();
    // Only where a fence is no words, as it is in a line set far in, or the next save would send it as them. A
    // heading can stand where a fence can.
    let tried = replaced(text, &all, |(.., at)| at, |(key, ..)| Some(key.clone()));
    let fits: HashSet<&str> =
        read(&tried).headings.iter().filter_map(|(at, _)| tried[*at..].lines().next()).collect();
    let mut room = MOST_BACK;
    let put = |(key, source, at): &(String, Arc<str>, Range<usize>)| {
        let lead = before(text, at.start);
        let size = source.len() + (source.matches('\n').count() + 3) * lead.len();
        room = room.checked_sub(size).filter(|_| fits.contains(key.as_str()))?;
        Some(fenced(source, lead))
    };
    replaced(text, &all, |(.., at)| at, put)
}

pub fn put_back(text: &mut String) {
    if !stand_ins(text).is_empty() {
        *text = back(text);
    }
}

/// The file for a chart under `heading`, and what is in it.
fn file_of(source: &str, heading: &str) -> (String, Vec<u8>) {
    let mut stem = String::new();
    for w in heading.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
        if stem.len() + w.len() > 48 {
            break;
        }
        if !stem.is_empty() {
            stem.push('-');
        }
        stem.push_str(w);
    }
    let stem = if stem.is_empty() { "Diagram".to_string() } else { stem };
    match picture::png(source, picture::Look::ATTACHED) {
        Ok(png) => (attached::diagram(&stem, "png", &png), png),
        Err(_) => (attached::diagram(&stem, TEXT, source.as_bytes()), source.into()),
    }
}

/// `text` for where a chart is no use to a reader, as a commit's message and a title: each is left out, with the
/// lines that stand for one, and with a heading that nothing is under then.
pub fn left_out(text: &str) -> HostText {
    let read = read(text);
    let mut out: Vec<Range<usize>> = read.charts.into_iter().map(|c| c.whole).collect();
    out.extend(stand_ins(text).into_iter().map(|s| s.whole));
    out.sort_by_key(|c| c.start);
    if out.is_empty() {
        return HostText::take_out(text, |_| String::new());
    }
    let mut at = 0;
    let mut lines: Vec<(Range<usize>, bool)> = Vec::new();
    for line in text.split_inclusive('\n') {
        lines.push((at..at + line.len(), true));
        at += line.len();
    }
    let mut from = 0;
    for chart in &out {
        from += lines[from..].partition_point(|(l, _)| l.end <= chart.start);
        for (_, stays) in lines[from..].iter_mut().take_while(|(l, _)| l.start < chart.end) {
            *stays = false;
        }
    }
    let headings: HashMap<usize, usize> = read.headings.into_iter().collect();
    // From the last line up: how deep the next thing that stays is, as a heading, and whether anything before it went.
    let (mut next, mut went) = (Some(0), false);
    for (line, stays) in lines.iter_mut().rev() {
        let deep = headings.get(&line.start);
        if !*stays {
            went = true;
        } else if deep.is_some_and(|deep| went && next.is_some_and(|next| next <= *deep)) {
            *stays = false;
        } else if !text[line.clone()].trim().is_empty() {
            (next, went) = (deep.copied(), false);
        }
    }
    let mut out = String::with_capacity(text.len());
    let (mut blank, mut gap) = (true, false);
    for (line, stays) in lines {
        let said = &text[line];
        let empty = said.trim().is_empty();
        gap |= !stays;
        if !stays || empty && gap && blank {
            continue;
        }
        (blank, gap) = (empty, gap && empty);
        out.push_str(said);
    }
    let out = if gap { out.trim_end() } else { &out };
    HostText::take_out(out, |_| String::new())
}

/// `text` as a host that draws no chart is sent it, by a road that attaches nothing: `cache::Cached` has put a line
/// in the place of each before. One that it missed stays on this computer, and its line says so.
pub fn sent(text: &str) -> Result<HostText> {
    let mut failed = None;
    let text = HostText::take_out(text, |c| {
        let (name, bytes) = file_of(&c.source, "");
        failed = keep(&name, &bytes).err().or(failed.take());
        because(&name, "it has not gone up yet");
        line(&name, false)
    });
    failed.map_or(Ok(text), |e| Err(e.context("keeping the diagram here first")))
}

/// The chart in the file `name`. One that is only here may be longer than any that is sent.
fn text_of(name: &str, bytes: &[u8], only_here: bool) -> Option<String> {
    ensure_whole(name, bytes).ok()?;
    match name.ends_with(".png") {
        true => picture::text_in(bytes),
        false => String::from_utf8(bytes.to_vec()).ok().filter(|t| only_here || t.len() <= MOST_TEXT),
    }
}

fn ensure_whole(name: &str, bytes: &[u8]) -> Result<()> {
    ensure!(attached::holds(name, bytes), "the attachment {name} is not the file it was");
    Ok(())
}

/// The charts written on this computer. One is never taken away: what the host has of it can go at any time.
fn kept_dir() -> Option<PathBuf> {
    let dir = if crate::brand::made_up_host() { crate::brand::cache_dir() } else { crate::brand::data_dir() };
    Some(dir?.join("charts"))
}

fn kept_file(name: &str) -> Option<PathBuf> {
    attached::is_diagram(name).then(|| Some(kept_dir()?.join(name)))?
}

/// Says why the host does not have it, and is there for as long as it does not.
fn why_file(name: &str) -> Option<PathBuf> {
    Some(kept_file(name)?.with_extension("why"))
}

static TEXTS: Mutex<Option<HashMap<String, Arc<str>>>> = Mutex::new(None);
/// Why each chart that is on this computer alone is so.
static ONLY_HERE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
static UNREAD: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
/// The files that a line says are attached and the host did not list when it was last asked.
static GONE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

fn is_kept(name: &str) -> bool {
    kept_file(name).is_some_and(|p| p.is_file())
}

fn file_here(name: &str) -> Option<PathBuf> {
    let cached = || artifact_files::cached(&attached::place(name));
    kept_file(name).filter(|_| is_kept(name)).or_else(cached)
}

/// The text of the chart kept in the file `name`, where that file has been on this computer.
fn held(name: &str) -> Option<Arc<str>> {
    if let Some(text) = lock(&TEXTS).get_or_insert_default().get(name) {
        return Some(text.clone());
    }
    let text: Arc<str> = text_of(name, &std::fs::read(file_here(name)?).ok()?, is_kept(name))?.into();
    if let Some(why) = why_file(name).and_then(|f| std::fs::read_to_string(f).ok()) {
        lock(&ONLY_HERE).get_or_insert_default().insert(name.into(), why);
    }
    lock(&TEXTS).get_or_insert_default().insert(name.into(), text.clone());
    Some(text)
}

/// As if this program had read no chart yet.
#[cfg(feature = "raw-comments")]
pub fn forget_for_a_test() {
    for of in [&ONLY_HERE, &UNREAD] {
        lock(of).take();
    }
    lock(&TEXTS).take();
    lock(&GONE).clear();
}

/// The picture a host was given of the chart `source`, where it is on this computer: shown where the chart
/// cannot be drawn.
pub fn picture_of(source: &str) -> Option<PathBuf> {
    let name = {
        let texts = lock(&TEXTS);
        let mut all = texts.as_ref()?.iter();
        all.find(|(n, t)| n.ends_with(".png") && &***t == source).map(|(n, _)| n.clone())?
    };
    file_here(&name)
}

/// Why the chart `source` is on this computer alone, when it is. Reads no file.
pub fn only_here(source: &str) -> Option<String> {
    let texts = lock(&TEXTS);
    let only = lock(&ONLY_HERE);
    let only = only.as_ref()?;
    texts.as_ref()?.iter().filter(|(_, t)| &***t == source).find_map(|(n, _)| only.get(n).cloned())
}

/// Why the file `name` could not be read when it was last asked for.
pub fn unread(name: &str) -> Option<String> {
    lock(&UNREAD).as_ref()?.get(name).cloned()
}

fn is_gone(source: &str) -> bool {
    let gone = lock(&GONE);
    !gone.is_empty() && lock(&TEXTS).iter().flatten().any(|(n, t)| **t == *source && gone.contains(n))
}

/// What the app says under the chart `source`, when the host does not have it. Reads no file.
pub fn stays(source: &str) -> Option<String> {
    let here = only_here(source)
        .map(|why| format!("Only on this computer, as it could not be attached to the pull request: {why}"));
    here.or_else(|| {
        is_gone(source).then(|| {
            "No longer attached to the pull request. It goes up again when this text is saved.".to_string()
        })
    })
}

/// Says in one line each which charts of `text`, as the app has it, are not on the host.
pub fn left_here(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in found(text) {
        let here = only_here(&c.source)
            .map(|why| format!("a diagram could not be attached and stays on this computer: {why}"));
        let says = here.or_else(|| {
            is_gone(&c.source)
                .then(|| "a diagram is no longer attached; saving this text attaches it again".into())
        });
        out.extend(says.filter(|s| !out.contains(s)));
    }
    out
}

/// Asks the host whether the files that `texts`, as the host has them, say are attached still are, and keeps the
/// answer for `stays`. True when it is another than before.
pub fn look<'a>(forge: &dyn Forge, pr: u64, texts: impl Iterator<Item = &'a str>) -> Result<bool> {
    let says: BTreeSet<String> = texts.flat_map(names_attached).collect();
    if says.is_empty() {
        return Ok(false);
    }
    let Some(there) = listed(forge, pr)? else { return Ok(false) };
    let mut gone = lock(&GONE);
    let before = gone.clone();
    gone.retain(|n| !says.contains(n));
    gone.extend(says.difference(&there).cloned());
    Ok(*gone != before)
}

/// The files attached to pull request `pr` by their names, or none where one of them has no name to know it by.
fn listed(forge: &dyn Forge, pr: u64) -> Result<Option<BTreeSet<String>>> {
    Ok(forge.attached_files(pr)?.into_iter().map(|f| f.name).collect())
}

/// The files pull request `pr` has. Where the host does not say, `names`, which a line says are there.
pub fn still_there(forge: &dyn Forge, pr: u64, mut names: BTreeSet<String>) -> BTreeSet<String> {
    match listed(forge, pr) {
        Ok(Some(there)) => return there,
        Ok(None) => {}
        Err(e) => tracing::warn!(target: "murdock::http", "#{pr}: its attachments were not listed: {e:#}"),
    }
    let only_here = lock(&ONLY_HERE);
    names.retain(|n| only_here.as_ref().is_none_or(|o| !o.contains_key(n)));
    names
}

fn keep(name: &str, bytes: &[u8]) -> Result<()> {
    let file = kept_file(name).context("no folder on this computer to keep the diagram in")?;
    crate::disk::write_whole(&file, bytes)
}

fn because(name: &str, why: &str) {
    if let Some(Err(e)) = why_file(name).map(|f| std::fs::write(f, why)) {
        tracing::warn!(target: "murdock::http", "why the diagram {name} is kept here was not written: {e}");
    }
    lock(&ONLY_HERE).get_or_insert_default().insert(name.into(), why.into());
}

/// Reads the files the lines of `texts` name, where they are not on this computer yet. One that does not
/// come leaves its line standing, and `unread` says why.
pub fn fetch<'a>(forge: &dyn Forge, pr: u64, texts: impl Iterator<Item = &'a str>) -> usize {
    let wanted: BTreeSet<String> = texts.flat_map(names).filter(|n| held(n).is_none()).collect();
    let mut got = 0;
    let mut stopped: Option<String> = None;
    for name in wanted {
        let read = match &stopped {
            Some(why) => Err(anyhow::anyhow!("{why}")),
            None => forge.read_attachment(pr, &name).and_then(|bytes| {
                ensure_whole(&name, &bytes)?;
                text_of(&name, &bytes, false).context("it holds no diagram this version can read")?;
                let to = artifact_files::cache_path(&attached::place(&name)).context("no cache folder")?;
                crate::disk::write_whole(&to, &bytes)
            }),
        };
        let mut unread = lock(&UNREAD);
        let unread = unread.get_or_insert_default();
        match read {
            Ok(()) => {
                unread.remove(&name);
                got += 1;
            }
            Err(e) => {
                tracing::warn!(target: "murdock::http", "#{pr}: the diagram {name} was not read: {e:#}");
                unread.insert(name, format!("{e:#}"));
                // A browser that is closed or signed out answers no better for the next one.
                if !Refused::about_the_file(&e) && e.chain().any(|c| c.is::<Refused>()) {
                    stopped = Some(format!("{e:#}"));
                }
            }
        }
    }
    got
}

/// Reads the files of every chart a pull request's description shows, and puts the charts in it.
pub fn read_pr(forge: &dyn Forge, pr: &mut super::PullRequest) {
    let id = pr.id;
    read_texts(forge, id, [Some(&mut pr.description), pr.description_raw.as_mut()].into_iter().flatten());
}

/// The same for the comments of pull request `pr`.
pub fn read_in(forge: &dyn Forge, pr: u64, comments: &mut [super::Comment]) {
    let live = comments.iter_mut().filter(|c| !c.deleted);
    read_texts(forge, pr, live.flat_map(|c| [Some(&mut c.body), c.body_raw.as_mut()]).flatten());
}

fn read_texts<'a>(forge: &dyn Forge, pr: u64, texts: impl Iterator<Item = &'a mut String>) {
    if forge.kind().draws_charts() {
        return;
    }
    let mut texts: Vec<&mut String> = texts.collect();
    fetch(forge, pr, texts.iter().map(|t| t.as_str()));
    texts.iter_mut().for_each(|t| put_back(t));
}

/// `text` with each chart replaced by a line that says what becomes of it when it is sent. `attaches` is
/// whether anything here can attach a file.
pub fn planned(text: &str, attaches: bool) -> String {
    let says = |c: &Chart| match (attaches, crate::diagram::drawable(&c.source)) {
        (false, _) => "[a diagram: stays on this computer, as nothing here can attach it]",
        _ if c.source.len() > MOST_TEXT => "[a diagram: stays on this computer, as it is too long to attach]",
        (true, true) => "[a diagram: becomes an attached picture]",
        (true, false) => "[a diagram: becomes an attached text file, as it cannot be drawn]",
    };
    HostText::take_out(text, |c| says(c).into()).into()
}

/// A text with its charts taken out, and the files they are in, which are to be attached.
pub struct Out {
    parts: String,
    files: Vec<String>,
    there: BTreeSet<String>,
    /// Those that are not to go up at all.
    stay: BTreeSet<String>,
}

/// Takes every chart out of `text`, each kept on this computer until the host has it. `was` are the files that the
/// text before it named, used again for the chart in them, whoever put them up, and `there` those the host has.
pub fn take_out(text: &str, was: &BTreeSet<String>, there: BTreeSet<String>) -> Result<Option<Out>> {
    let Read { charts, headings, .. } = read(text);
    let mut wanted = names(text);
    if charts.is_empty() && wanted.is_empty() {
        return Ok(None);
    }
    // One chart shown twice is one file.
    let mut named: HashMap<Arc<str>, String> =
        was.iter().filter_map(|n| Some((held(n)?, n.clone()))).collect();
    for c in &charts {
        if !named.contains_key(&*c.source) {
            let above = headings.partition_point(|(at, _)| *at < c.whole.start);
            let heading = above.checked_sub(1).and_then(|n| text[headings[n].0..].lines().next());
            let (name, bytes) = file_of(&c.source, heading.unwrap_or_default());
            keep(&name, &bytes).context("keeping the diagram here first")?;
            named.insert(held(&name).context("the diagram's file does not read back")?, name);
        }
        wanted.insert(named[&*c.source].clone());
    }
    let parts = replaced(text, &charts, |c| &c.whole, |c| Some(line(&named[&*c.source], true)));
    let (mut files, mut stay) = (Vec::new(), BTreeSet::new());
    // The one way for a file to go up. A line whose file is not here is as it was.
    for name in wanted.into_iter().filter(|n| !there.contains(n)) {
        match held(&name) {
            Some(source) if source.len() > MOST_TEXT => {
                because(&name, TOO_LONG);
                stay.insert(name);
            }
            Some(_) => files.push(name),
            None => {}
        }
    }
    Ok(Some(Out { parts, files, there, stay }))
}

const TOO_LONG: &str = "it is longer than the 50,000 letters a diagram may have";

/// `text` as the host has it now, where each line that says one of `missing` is attached says it is not.
pub fn not_attached(text: &str, missing: &BTreeSet<String>) -> String {
    let ours = |s: &Stands| (s.there && missing.contains(&s.name)).then(|| line(&s.name, false));
    replaced(text, &stand_ins(text), |s| &s.whole, ours)
}

impl Out {
    /// The text as it goes to the host, each line saying whether its file is there.
    pub fn text(&self, missing: &BTreeSet<String>) -> String {
        let stands = stand_ins(&self.parts);
        let put = |s: &Stands| {
            let missing = missing.contains(&s.name) || self.stay.contains(&s.name);
            let known = missing || self.files.contains(&s.name) || self.there.contains(&s.name);
            known.then(|| line(&s.name, !missing))
        };
        replaced(&self.parts, &stands, |s| &s.whole, put)
    }

    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// Attaches the files to pull request `pr`; those that did not go up are kept here, each with why.
    pub fn attach(&self, forge: &dyn Forge, pr: u64) -> BTreeSet<String> {
        let mut missing = BTreeSet::new();
        let mut stopped: Option<String> = None;
        for name in &self.files {
            let put = match &stopped {
                Some(why) => Err(anyhow::anyhow!("{why}")),
                None => attach(forge, pr, name),
            };
            if let Err(e) = put {
                let why = format!("{e:#}");
                tracing::warn!(target: "murdock::http", "#{pr}: the diagram {name} was not attached: {why}");
                // What was in the cache alone is not to be lost with it.
                if !is_kept(name)
                    && let Some(bytes) = file_here(name).and_then(|f| std::fs::read(f).ok())
                {
                    let _ = keep(name, &bytes);
                }
                because(name, &why);
                missing.insert(name.clone());
                if !Refused::about_the_file(&e) {
                    stopped = Some(why);
                }
            }
        }
        missing
    }
}

fn attach(forge: &dyn Forge, pr: u64, name: &str) -> Result<()> {
    let bytes = std::fs::read(file_here(name).context("its file is not on this computer")?)?;
    ensure_whole(name, &bytes)?;
    forge.put_attachment(pr, name, &bytes)?;
    // The same chart may have had another name before, after another heading.
    let source = held(name);
    lock(&GONE).retain(|n| held(n) != source);
    lock(&ONLY_HERE).get_or_insert_default().remove(name);
    why_file(name).map(std::fs::remove_file);
    Ok(())
}

/// Takes off pull request `pr` the files `gone` that nothing in `said`, all its text now, names. Only those
/// the host says are this account's.
pub fn drop_unnamed(
    forge: &dyn Forge,
    pr: u64,
    gone: BTreeSet<String>,
    said: &[String],
) -> Result<Vec<String>> {
    let named: BTreeSet<String> = said.iter().flat_map(|t| names_attached(t)).collect();
    let gone: BTreeSet<String> = gone.difference(&named).cloned().collect();
    if gone.is_empty() {
        return Ok(Vec::new());
    }
    let there = forge.attached_files(pr)?;
    let mut off = Vec::new();
    for name in gone {
        let theirs = |f: &&attached::File| f.name.as_deref() == Some(&*name);
        // With another account's file of that name there, the host cannot be told which one to take off.
        let all: Vec<_> = there.iter().filter(theirs).collect();
        if !all.is_empty() && all.iter().all(|f| f.mine == Some(true)) {
            forge.detach_file(pr, &name)?;
            off.push(name);
        }
    }
    Ok(off)
}
