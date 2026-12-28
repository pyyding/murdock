//! Where a word is written, for a name that nothing here can look up: any text file, in a language nobody prepared.
//!
//! It says no more than that. The places are in order of how much the line looks like the one the name is made on, told by
//! what stands around it and by the indents, never by a language or a word of one. Only the first is said to look
//! like it, and only where it does so clearly. A change to what counts here is
//! measured again.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use super::click::Pressed;
use super::deps::plain;
use super::index::{Index, Mention};
use super::lang::{self, Lang};
use super::peek::{self, Declaration, Peeked, Spot, Why};
use super::symbols::{Kind, Shape, Symbol};
use super::words::LONGEST;
use crate::git::Git;
use crate::text::plural;

/// Places listed.
pub const LISTED: usize = 24;
/// What a line has to look like for it to be said.
const CLEARLY: f32 = 4.0;
/// Declarations of the same name in another spelling that are listed.
const OTHERS: usize = 3;

/// How many lines write it, and in how many files. None where only the pressed one does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    pub places: usize,
    pub files: usize,
    /// Why there is no more than this.
    pub why: String,
}

impl Places {
    /// "6 places in 4 files"
    pub fn count(&self) -> String {
        let (places, files) = (self.places, self.files);
        if places == 0 {
            return "written nowhere else".to_string();
        }
        format!("{places} place{} in {files} file{}", plural(places), plural(files))
    }
}

/// Whether names in the file at `path` are looked up by what is declared, variables too: the lines that write a word
/// add nothing to that.
pub fn is_read(root: &Path, path: &str) -> bool {
    Lang::of_path_in(root, path).is_some_and(Lang::reads_variables)
}

/// Whether a name of the file at `path` is what is declared under it, wherever else it is written.
pub fn is_settled(root: &Path, path: &str) -> bool {
    Lang::of_path_in(root, path).is_some_and(Lang::knows_locals)
}

/// Whether what is declared under a name in the file at `path` is looked up, whatever else it may be.
fn is_declared_by(root: &Path, path: &str) -> bool {
    Lang::of_path_in(root, path).is_some_and(Lang::looks_up)
}

#[derive(Debug, Clone)]
struct Place {
    path: String,
    /// Zero: the file itself is called that.
    line: u32,
    text: String,
    score: f32,
}

/// The places of one word, the likeliest first.
#[derive(Debug, Clone)]
struct Word {
    /// The word as it is written there: `wrap-params`, where `wrap` was pressed.
    name: String,
    places: Vec<Place>,
    lines: usize,
    files: usize,
    /// The first looks like where it is made.
    is_clear: bool,
}

/// What was pressed, everywhere it is written.
#[derive(Debug, Clone)]
pub struct Written {
    word: Word,
    /// The longer word around it, written nowhere else as it is: `order-row`, where `row` was pressed.
    wide: Option<Word>,
}

/// The `$` that some languages write before a name is no part of it, unless it is all of it.
fn unsigned(name: &str) -> &str {
    Some(name.trim_start_matches('$')).filter(|rest| !rest.is_empty()).unwrap_or(name)
}

pub fn written(git: &Git, pressed: &Pressed) -> Written {
    let (core, from) = (unsigned(&pressed.name), pressed.from.as_deref());
    let text = from.and_then(|from| git.show_file(pressed.rev.as_deref(), from).ok()).unwrap_or_default();
    let own: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let mut lines: Vec<(String, u32, String)> = git.grep_words_in(&[core], &[], &[]).unwrap_or_else(|e| {
        tracing::warn!(target: "murdock::intel", "`{core}` was not looked for: {e:#}");
        Vec::new()
    });
    if let Some(from) = from {
        // As it was read, which may be another version than the one on disk.
        lines.retain(|(path, ..)| path != from);
        let said = own.iter().zip(1u32..).filter(|(l, _)| l.contains(core));
        lines.extend(said.map(|(l, n)| (from.to_string(), n, l.to_string())));
    }
    let hits: Vec<Hit> = lines
        .iter()
        .flat_map(|(path, line, text)| {
            let all = whole_words(text, core).into_iter();
            all.map(move |(start, end)| Hit { path, line: *line, text, start, end })
        })
        .collect();
    let spot = pressed.spot.as_ref();
    let sign = pressed.name.len() - core.len();
    let pressed_at = |s: &Spot| s.column as usize + sign;
    let spot = spot.filter(|s| s.text.get(pressed_at(s)..).is_some_and(|rest| rest.starts_with(core)));
    let start = spot.map_or(0, pressed_at);
    let wide = spot.map(|s| (widened(&s.text, start, start + core.len()), s.text.as_str()));
    let wide = wide.map(|((a, b), text)| (a, &text[a..b])).filter(|(_, name)| *name != core);
    if let Some((start, name)) = wide {
        let whole = hits.iter().map(|hit| {
            let (start, end) = widened(hit.text, hit.start, hit.end);
            Hit { start, end, ..*hit }
        });
        let theirs: Vec<Hit> = whole.filter(|hit| &hit.text[hit.start..hit.end] == name).collect();
        let wide = ranked(git, from, spot, &own, name, start, &theirs);
        let word = || ranked(git, from, spot, &own, core, start, &hits);
        if theirs.iter().all(|hit| (hit.path, hit.line) == (theirs[0].path, theirs[0].line)) {
            return Written { word: word(), wide: Some(wide) };
        }
        // In `Order? a` and `user?.name` the sign is no part of it, and in `valid?` every line that writes it is there.
        return Written { word: if name.contains('-') { wide } else { word() }, wide: None };
    }
    Written { word: ranked(git, from, spot, &own, core, start, &hits), wide: None }
}

/// One time the word is written, and its place in the line.
#[derive(Clone, Copy)]
struct Hit<'a> {
    path: &'a str,
    line: u32,
    text: &'a str,
    start: usize,
    end: usize,
}

fn ranked(
    git: &Git,
    from: Option<&str>,
    spot: Option<&Spot>,
    own: &[&str],
    name: &str,
    start: usize,
    hits: &[Hit],
) -> Word {
    let own = Indents::of(own);
    let at = spot.map(|s| s.line as usize).filter(|n| *n <= own.0.len());
    let before = spot.and_then(|s| s.text.get(..start)).unwrap_or_default();
    let is_wide = name.contains(['-', '?', '!']);
    let is_member = before.ends_with(['.', ':']) || before.ends_with('/') && is_wide;
    // What it was reached through may be what its file is called.
    let through: HashSet<String> = match is_member {
        true => path_of(before).split(|c: char| !is_word(c)).map(plain).filter(|w| !w.is_empty()).collect(),
        false => HashSet::new(),
    };
    let top = at.map(|n| own.block(n));
    let first = top.zip(at).map(|(top, n)| {
        let here = hits.iter().filter(|h| Some(h.path) == from).map(|h| h.line as usize);
        here.filter(|k| *k >= top).min().unwrap_or(n)
    });
    let mut said: HashMap<&str, usize> = HashMap::new();
    for hit in hits {
        *said.entry(left(hit.text, hit.start)).or_default() += 1;
    }
    let pressed_after = left(before, before.len());
    let ending = from.map(ending);
    let mut best: HashMap<(&str, u32), (f32, &str)> = HashMap::new();
    for hit in hits {
        let line = hit.line as usize;
        let is_here = Some(hit.path) == from;
        if is_here && Some(line) == at {
            continue;
        }
        let look = looks_made(hit.text, hit.start, hit.end);
        let mut score = look;
        let is_seen = is_here && at.is_some_and(|n| own.is_visible(line.min(n), line.max(n)));
        let above = at.is_some_and(|n| line < n);
        let after = left(hit.text, hit.start);
        if !(is_seen && above) && !after.is_empty() {
            score -= 0.5 * (said[after] as f32).log2().min(5.0);
            score -= if at.is_some() && after == pressed_after { 1.5 } else { 0.0 };
        }
        let (a, b) = widened(hit.text, hit.start, hit.end);
        score -= if &hit.text[a..b] != name { 2.0 } else { 0.0 };
        let dir = from.map_or(0, |from| steps(from, hit.path));
        let indent = indent(hit.text);
        // Where it stands makes no line look like it that does not at all: `let b = made(a)` makes no `made`.
        let looks_at_all = look + indents(indent) > 0.0;
        if is_here {
            score += 1.5;
            score -= if !is_seen && indent > 0 { 2.0 } else { 0.0 };
            score += if is_seen && !above { 1.0 } else { 0.0 };
            if let (false, true, Some(n), Some(top)) = (is_member, looks_at_all, at, top)
                && top <= line
                && line < n
            {
                score += if is_seen { 2.5 } else { 0.0 };
                score += if Some(line) == first { 2.0 } else { 0.0 };
                score += 1.5 * (1.0 - (n - line).min(60) as f32 / 60.0);
            }
        } else {
            score += if through.contains(&stem(hit.path)) { 3.0 } else { 0.0 };
            score -= 0.35 * dir.min(6) as f32;
            score -= if ending.is_some_and(|e| e != self::ending(hit.path)) { 3.0 } else { 0.0 };
            score -= if indent > 4 { 1.0 } else { 0.0 };
            score -= if indent > 8 { 0.5 } else { 0.0 };
            score -= if is_aside(hit.path) && !from.is_some_and(is_aside) { 2.0 } else { 0.0 };
        }
        let kept = best.entry((hit.path, hit.line)).or_insert((score, hit.text));
        kept.0 = kept.0.max(score);
    }
    let lines: BTreeSet<(&str, u32)> = hits.iter().map(|h| (h.path, h.line)).collect();
    let files: BTreeSet<&str> = lines.iter().map(|(path, _)| *path).collect();
    let mut places: Vec<Place> = best
        .into_iter()
        .map(|((path, line), (score, text))| Place { path: path.into(), line, text: text.into(), score })
        .collect();
    if name.chars().count() > 2 && !is_member {
        for path in named(git, name).into_iter().filter(|path| Some(path.as_str()) != from) {
            let away = from.map_or(0, |from| steps(from, &path)).min(6) as f32;
            let other = ending.is_some_and(|e| e != self::ending(&path));
            let score = 3.5 - 0.35 * away - if other { 3.0 } else { 0.0 };
            places.push(Place { path, line: 0, text: String::new(), score });
        }
    }
    let away = |p: &Place| from.map_or(0, |from| steps(from, &p.path));
    places.sort_by(|a, b| {
        b.score.total_cmp(&a.score).then_with(|| (away(a), &a.path, a.line).cmp(&(away(b), &b.path, b.line)))
    });
    // Pressed where it is made, or a word that is everywhere: no other line is said to be it.
    let own_look = spot.map(|s| looks_made(&s.text, start, (start + name.len()).min(s.text.len())));
    let is_clear = places.first().is_some_and(|first| {
        let alike = || {
            lang::repo_files(git.root())
                .iter()
                .filter(|p| self::ending(p) == self::ending(&first.path))
                .count()
        };
        let is_everywhere =
            Some(first.path.as_str()) != from && files.len() > 20 && files.len() * 4 > alike();
        first.line > 0
            && first.score >= CLEARLY
            && own_look.is_none_or(|own| own + 4.0 < first.score)
            && !is_everywhere
    });
    Word { name: name.to_string(), lines: lines.len(), files: files.len(), places, is_clear }
}

impl Word {
    /// The line that looks like where it is made.
    fn made(&self) -> Option<&Place> {
        self.places.first().filter(|_| self.is_clear)
    }

    fn is_made_in(&self, path: &str) -> bool {
        self.made().is_some_and(|place| place.path == path)
    }
}

/// The whole name, where the pressed word is a part of one with a dash and its language's declarations are read:
/// `build-docker` for its `build`. It may be a minus too, which only the declarations tell.
pub fn dashed(git: &Git, pressed: &Pressed) -> Option<Pressed> {
    let (from, spot) = (pressed.from.as_deref()?, pressed.spot.as_ref()?);
    let start = spot.column as usize;
    let (a, b) = widened(&spot.text, start, start + pressed.name.len());
    let name = &spot.text[a..b];
    let is_open = || is_declared_by(git.root(), from) && !is_read(git.root(), from);
    (name.contains('-') && name != pressed.name && is_open()).then(|| Pressed {
        name: name.to_string(),
        spot: Some(Spot { column: a as u32, ..spot.clone() }),
        ..pressed.clone()
    })
}

/// The whole name that was pressed, where its language was taught what a name may hold (`words::Rules::in_names`).
pub fn whole_name(git: &Git, pressed: &Pressed) -> Option<Pressed> {
    let (from, spot) = (pressed.from.as_deref()?, pressed.spot.as_ref()?);
    let words = Lang::of_path_in(git.root(), from)?.pack().words.as_ref()?;
    let start = spot.column as usize;
    let whole = words.name_at(&spot.text, start..start + pressed.name.len())?;
    let name = spot.text[whole.clone()].to_string();
    (name != pressed.name).then(|| Pressed {
        name,
        on: pressed.on.clone().filter(|_| whole.start >= start),
        spot: Some(Spot { column: whole.start as u32, ..spot.clone() }),
        ..pressed.clone()
    })
}

/// What there is to show of a name before the project is read by what it declares: the places it is written in, where the
/// first of them is clear enough to stay first whatever is found after.
pub fn at_once(git: &Git, written: &Written, pressed: &Pressed) -> Option<Peeked> {
    let from = pressed.from.as_deref()?;
    // What the longer word is, only the whole answer knows, and what the project declares.
    let is_sure = written.word.is_clear
        && written.wide.is_none()
        && dashed(git, pressed).is_none()
        && (written.word.is_made_in(from) || !is_declared_by(git.root(), from));
    let at_once =
        (is_sure && !is_read(git.root(), from)).then(|| shown(git, &written.word, pressed, Vec::new()));
    at_once.filter(|shown| shown.found.first().is_some_and(|d| d.why == Why::Made))
}

/// The whole answer: what was found by what is declared, with what is known of the word where that is nothing, or
/// where the file it was pressed in is not read.
pub fn answer(git: &Git, index: &Index, pressed: &Pressed, written: &Written, found: Peeked) -> Peeked {
    let is_read = pressed.from.as_deref().is_some_and(|from| is_read(git.root(), from));
    let bare = !pressed.spot.as_ref().is_some_and(Spot::is_a_member) && pressed.on.is_none();
    let Written { word, wide } = written;
    let same = |word| Some((word, others(git, index, word, pressed))).filter(|(_, same)| !same.is_empty());
    // The longer word first: `OrderRow` for the `row` of `<order-row>`.
    let of_wide = || wide.as_ref().and_then(same);
    if is_read {
        // Our own reading said what it is not, so the places that write it are only told as such.
        let is_open = found.found.is_empty() && found.library.is_none() && bare && !found.is_a_word;
        return match is_open.then(|| of_wide().or_else(|| same(word))).flatten() {
            Some((word, same)) => Peeked { name: word.name.clone(), found: same, nothing: None, ..found },
            None => found,
        };
    }
    let is_declared_by = pressed.from.as_deref().is_some_and(|from| is_declared_by(git.root(), from));
    if is_declared_by && found.is_a_word {
        return found;
    }
    if let Some(whole) = dashed(git, pressed) {
        let Pressed { name, from, spot, lines, .. } = &whole;
        let named = peek::peek(git, index, name, from.as_deref(), None, spot.as_ref(), *lines).found;
        match wide.iter().chain([word]).find(|word| word.name == *name) {
            Some(word) if !named.is_empty() => {
                return Peeked { indexed: found.indexed, ..shown(git, word, &whole, named) };
            }
            // Then the dash is a minus: `total-fee`.
            _ if !found.found.is_empty() => return found,
            _ => {}
        }
    }
    // A sign behind a name its own language declares is no part of it: `OrderRow? b`.
    let is_declared = is_declared_by && !found.found.is_empty();
    if let Some((wide, same)) = of_wide().filter(|_| !is_declared) {
        return Peeked { indexed: found.indexed, ..shown(git, wide, pressed, same) };
    }
    // What is declared under the pressed part of a longer name is not that name.
    let is_it = word.name == unsigned(&found.name);
    let mut declared = if is_it { found.found.clone() } else { Vec::new() };
    if declared.is_empty() && !word.is_clear {
        declared = others(git, index, word, pressed);
    }
    match shown(git, word, pressed, declared) {
        // None of its places could be read: the reason why nothing is declared still holds.
        shown if shown.found.is_empty() => Peeked { found: Vec::new(), ..found },
        shown => Peeked { indexed: found.indexed, ..shown },
    }
}

/// The places of it, for a name with nothing to show, whose `uses` the index gave: those in files that no index
/// holds, or all of them where the index has none, as for a word that is only in comments.
pub fn unlisted(git: &Git, index: &Index, written: &Written, uses: &[Mention]) -> Vec<Mention> {
    let is_unread = |path: &str| !index.files.contains_key(path) && !is_read(git.root(), path);
    let places = written.word.places.iter().filter(|p| p.line > 0 && (uses.is_empty() || is_unread(&p.path)));
    let mention = |p: &Place| Mention {
        path: p.path.clone(),
        line: p.line,
        symbol: None,
        text: p.text.trim().to_string(),
        shape: Shape::Text,
        in_changed_file: false,
    };
    places.map(mention).collect()
}

fn shown(git: &Git, word: &Word, pressed: &Pressed, mut declared: Vec<Declaration>) -> Peeked {
    let mut texts: HashMap<&str, Option<String>> = HashMap::new();
    let is_declared: HashSet<(String, u32)> = declared.iter().map(|d| (d.path.clone(), d.line)).collect();
    let room = LISTED.saturating_sub(declared.len());
    let places = word.places.iter().enumerate();
    // A file called so shows its first line.
    let is_called: HashSet<&str> =
        word.places.iter().filter(|p| p.line == 0).map(|p| p.path.as_str()).collect();
    let is_new = |p: &Place| {
        !is_declared.contains(&(p.path.clone(), p.line.max(1)))
            && !(p.line == 1 && is_called.contains(p.path.as_str()))
    };
    let family = |path: &str| Lang::of_path_in(git.root(), path).map(Lang::family);
    let from = pressed.from.as_deref();
    let here = from.and_then(family);
    let is_declared_here = declared.first().is_some_and(|d| Some(d.path.as_str()) == from);
    // Of those declared in other files and as near as the first, the one whose line looks like where it is made goes first.
    let is_made = |d: &Declaration| word.made().is_some_and(|p| p.path == d.path && p.line == d.line);
    if let Some(at) = declared
        .iter()
        .position(is_made)
        .filter(|at| !is_declared_here && declared[*at].why == declared[0].why)
    {
        declared[..=at].rotate_right(1);
    }
    // Its own language says where it is declared, and only a line of the pressed file is likelier than another file.
    let is_settled = is_declared_here
        || from.is_some_and(|from| is_declared_by(git.root(), from) && !word.is_made_in(from))
            && declared.first().is_some_and(|d| d.why != Why::OtherSpelling && family(&d.path) == here);
    let mut found: Vec<Declaration> = Vec::new();
    for (ix, place) in places.filter(|(_, p)| is_new(p)) {
        if found.len() == room {
            break;
        }
        let rev = pressed.rev.as_ref().filter(|_| pressed.from.as_ref() == Some(&place.path));
        let read = || git.show_file(rev.map(String::as_str), &place.path).ok();
        let Some(text) = texts.entry(&place.path).or_insert_with(read) else { continue };
        let why = match place.line {
            0 => Why::FileName,
            _ if ix == 0 && word.is_clear && !is_settled => Why::Made,
            _ => Why::Written,
        };
        let is_on_disk = || plain::source(&git.root().join(&place.path)).is_some_and(|now| now == *text);
        let rev = rev.filter(|_| !is_on_disk()).cloned();
        found.extend(
            excerpt(git, place, &word.name, text, why, pressed.lines).map(|d| Declaration { rev, ..d }),
        );
    }
    // What another language declares under the same name stands behind a line that is clear, and behind the first few
    // where the file writes the word itself: that is likelier its own, unless the declaration is beside it or named in it.
    // To a template the language of the code in it is no other one: Ruby in an .erb file.
    let is_near =
        declared.first().is_some_and(|d| d.why < Why::Elsewhere || here.is_some() && family(&d.path) == here);
    let is_its_own = !is_near
        && !declared.first().is_some_and(is_made)
        && word.places.iter().any(|p| p.line > 0 && pressed.from.as_ref() == Some(&p.path));
    let behind = match found.first().is_some_and(|d| d.why == Why::Made) {
        true => 1,
        false if is_its_own => OTHERS.min(found.len()),
        false => 0,
    };
    found.splice(behind..behind, declared);
    let lines = word.lines;
    let writes: HashSet<(&str, u32)> = word.places.iter().map(|p| (p.path.as_str(), p.line)).collect();
    let listed = found.iter().filter(|d| writes.contains(&(d.path.as_str(), d.line))).count();
    let why = from.and_then(|from| super::nothing::not_read(git.root(), from)).unwrap_or_default();
    let is_alone = lines == 1 && pressed.spot.is_some();
    let (counted, files) = if is_alone { (0, 0) } else { (lines, word.files) };
    let places = Some(Places { places: counted, files, why });
    let more = lines.saturating_sub(listed + usize::from(pressed.spot.is_some()));
    Peeked { places, more, ..Peeked::partial(&word.name, found) }
}

fn excerpt(git: &Git, place: &Place, name: &str, text: &str, why: Why, lines: usize) -> Option<Declaration> {
    let line = place.line.max(1);
    let sym = Symbol {
        name: name.to_string(),
        kind: Kind::Word,
        start: line,
        end: line,
        line,
        parent: None,
        bases: None,
        body: None,
    };
    let all: Vec<&str> = text.split('\n').collect();
    peek::cut(
        &place.path,
        Lang::of_path_in(git.root(), &place.path),
        &all,
        &sym,
        name.to_string(),
        why,
        lines,
    )
}

/// What is declared under the same name written another way (`orders` and `Order`, `order-row` and `OrderRow`), and the
/// files that are called so. Each says that this is why it is here.
fn others(git: &Git, index: &Index, word: &Word, pressed: &Pressed) -> Vec<Declaration> {
    let name = one_of(&word.name);
    if name.chars().count() < 3 {
        return Vec::new();
    }
    let away = |path: &str| pressed.from.as_deref().map_or(0, |from| steps(from, path));
    let mut same: Vec<(usize, &str, &[Symbol], usize)> = Vec::new();
    for (path, entry) in &index.files {
        for (ix, sym) in entry.symbols.iter().enumerate() {
            let is_it = sym.name != word.name && sym.kind != Kind::Impl && one_of(&sym.name) == name;
            if is_it && !peek::is_typing(path) {
                same.push((away(path), path, &entry.symbols, ix));
            }
        }
    }
    // The nearest, and of those in one file what holds the others.
    same.sort_by_key(|(away, path, symbols, ix)| {
        (*away, symbols[*ix].parent.is_some(), *path, symbols[*ix].line)
    });
    let of = same.into_iter().take(OTHERS).filter_map(|(_, path, symbols, ix)| {
        let qualified = super::symbols::qualified(symbols, ix);
        peek::excerpt(git, path, &symbols[ix], qualified, Why::OtherSpelling, pressed.lines)
    });
    let mut found: Vec<Declaration> = of.collect();
    if found.is_empty() {
        let files = lang::repo_files(git.root());
        let is_other = |path: &&String| Some(*path) != pressed.from.as_ref() && one_of(&stem(path)) == name;
        let mut files: Vec<String> = files.iter().filter(is_other).cloned().collect();
        files.sort_by_key(|path| (away(path), path.clone()));
        found.extend(files.into_iter().take(OTHERS).filter_map(|path| {
            let text = git.show_file(None, &path).ok()?;
            let why = if stem(&path) == plain(&word.name) { Why::FileName } else { Why::OtherSpelling };
            let place = Place { path, line: 0, text: String::new(), score: 0.0 };
            excerpt(git, &place, &word.name, &text, why, pressed.lines)
        }));
    }
    found
}

/// The name without what tells its spellings apart: capitals, `_`, `-` and the plural.
fn one_of(name: &str) -> String {
    let plain = plain(name);
    let cut = |end: &str| plain.strip_suffix(end).filter(|rest| rest.len() > 2);
    if let Some(rest) = cut("ies") {
        return format!("{rest}y");
    }
    let es = ["sses", "xes", "ches", "shes"].iter().any(|end| plain.ends_with(end));
    match if es { cut("es") } else { cut("s").filter(|rest| !rest.ends_with(['s', 'u', 'i'])) } {
        Some(rest) => rest.to_string(),
        None => plain,
    }
}

/// The files that are called `name`.
fn named(git: &Git, name: &str) -> Vec<String> {
    let name = plain(name);
    lang::repo_files(git.root()).iter().filter(|path| stem(path) == name).cloned().collect()
}

/// How much a line looks like the one the word at `start..end` is made on.
fn looks_made(line: &str, start: usize, end: usize) -> f32 {
    static WORDS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[^\w=]*(?:[\w@&?!'\-]+(?:<[^=]*>|\[[^=]*\])?[?*&]*[\s(]+){1,5}(?:\w+\.)?[*&\[{(]*$")
            .expect("a pattern")
    });
    static LISTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[(\[,{|]\s*(?:[\w<>?.]+[\s&*]+)?$").expect("a pattern"));
    static OPENS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:\{|\(|->|=|:|\bdo|=>|\[)\s*$").expect("a pattern"));
    if line.len() > LONGEST || is_note(line) {
        return -6.0;
    }
    if is_quoted(line, start) {
        return -5.0;
    }
    let (before, indent) = (&line[..start], indent(line));
    // The sign that some languages write before a name: `@user = `.
    let bare = before.trim_end_matches(['@', '$']);
    let before = if bare.is_empty() || bare.ends_with(char::is_whitespace) { bare } else { before };
    let after = line[end..].trim_start();
    let mut rest = after.chars();
    let (one, two) = (rest.next(), rest.next());
    let then = match (one, two) {
        (Some('='), two) if !matches!(two, Some('=' | '>' | '~')) => '=',
        (Some(':'), Some('=')) | (Some('<'), Some('-')) => '=',
        (Some(':'), _) => ':',
        (Some('('), _) => '(',
        (Some('{'), _) => '{',
        (None, _) => '\n',
        (Some('<'), Some(two)) if is_word(two) => '<',
        (Some(',' | ')'), _) => ',',
        (Some(only @ ('.' | ';' | '[')), _) => only,
        _ => 'w',
    };
    let mut looks = 0.0;
    let is_words = !before.trim().is_empty() && WORDS.is_match(before);
    if before.trim().is_empty() {
        looks += match then {
            '=' => 4.0,
            ':' => 3.0,
            '(' if indent == 0 => 4.0,
            '{' => 2.0,
            '\n' | ',' => 1.5,
            '<' | 'w' => 1.0,
            _ => 0.0,
        };
        looks += if indent == 0 && matches!(then, '=' | ':' | 'w') { 1.0 } else { 0.0 };
    } else if is_words {
        looks += match then {
            '=' => 5.0,
            '{' => 4.5,
            ':' => 4.0,
            '(' | '<' => 3.5,
            '\n' | 'w' | '[' => 3.0,
            ';' => 1.5,
            ',' => 1.0,
            _ => 0.0,
        };
    } else if LISTED.is_match(before) {
        looks += match then {
            ':' => 2.0,
            ',' | '=' => 1.5,
            'w' => 0.5,
            _ => 0.0,
        };
    } else if before.ends_with(char::is_whitespace) && before.trim_end().ends_with(is_word) {
        looks += match then {
            '=' => 3.0,
            ':' => 2.0,
            '(' => 1.0,
            _ => 0.5,
        };
    }
    looks -= if before.ends_with('.') && !is_words { 3.0 } else { 0.0 };
    looks += if OPENS.is_match(line) { 1.0 } else { 0.0 };
    looks - indents(indent)
}

/// What an indent takes off the look of a line.
fn indents(indent: usize) -> f32 {
    indent.min(24) as f32 / 12.0
}

/// A comment, as most languages write one.
fn is_note(line: &str) -> bool {
    let line = line.trim_start();
    let hash = line.strip_prefix('#').map(|rest| rest.chars().next());
    hash.is_some_and(|next| !next.is_some_and(|c| c == '[' || c == '{' || is_word(c)))
        || ["//", "%", ";", "*", "(*", "--", "<!--", "/*", "\"\"\"", "'''"]
            .iter()
            .any(|n| line.starts_with(n))
}

/// In a text: between two `"`, or between two `'` with a space in it.
fn is_quoted(line: &str, at: usize) -> bool {
    static DOUBLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""(?:[^"\\]|\\.)*""#).expect("a pattern"));
    if DOUBLE.find_iter(line).any(|m| m.start() < at && at < m.end()) {
        return true;
    }
    let mut from = 0;
    while let Some(open) = line[from..].find('\'').map(|n| n + from) {
        from = open + 1;
        let Some(close) = line[from..].find('\'').map(|n| n + from) else { return false };
        let is_text = !line[..open].ends_with(is_word)
            && line[from..close].contains(char::is_whitespace)
            && !line[close + 1..].starts_with(is_word);
        if is_text {
            if open < at && at <= close {
                return true;
            }
            from = close + 1;
        }
    }
    false
}

/// The indent of each line and whether it only closes something, `None` for an empty one.
struct Indents(Vec<Option<Indent>>);

struct Indent {
    of: usize,
    closes: bool,
    is_note: bool,
    /// More of the same is on the next line.
    goes_on: bool,
}

impl Indents {
    fn of(lines: &[&str]) -> Indents {
        let each = lines.iter().map(|line| {
            let said = line.trim();
            (!said.is_empty()).then(|| Indent {
                of: indent(line),
                closes: said.starts_with([')', ']', '}', '|']),
                is_note: is_note(line),
                goes_on: said.ends_with(','),
            })
        });
        Indents(each.collect())
    }

    /// The line the outermost block around line `n` starts on.
    fn block(&self, n: usize) -> usize {
        let starts = |line: &Option<Indent>| {
            line.as_ref().is_some_and(|line| line.of == 0 && !line.closes && !line.is_note)
        };
        (1..=n).rev().find(|k| starts(&self.0[k - 1])).unwrap_or(1)
    }

    /// Whether the block that line `k` stands in is still open at line `n`, by the indents alone.
    fn is_visible(&self, k: usize, n: usize) -> bool {
        if k == n {
            return true;
        }
        let of = |k: usize| self.0[k - 1].as_ref().map_or(0, |line| line.of);
        let between =
            |least: usize| self.0[k..n - 1].iter().flatten().all(|line| line.of >= least || line.closes);
        match of(k) > of(n) {
            // An argument on a line of its own, over what it is the argument of.
            true => self.0[k - 1].as_ref().is_some_and(|line| line.goes_on) && between(of(n)),
            false => between(of(k)),
        }
    }
}

fn indent(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).count()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where `word` is written whole in `line`.
pub(super) fn whole_words(line: &str, word: &str) -> Vec<(usize, usize)> {
    let all = line.match_indices(word).map(|(at, _)| (at, at + word.len()));
    all.filter(|(a, b)| !line[..*a].ends_with(is_word) && !line[*b..].starts_with(is_word)).collect()
}

/// The same word with the signs that some languages write in a name: `wrap-params`, `nil?`, `x'`.
fn widened(line: &str, start: usize, end: usize) -> (usize, usize) {
    let is_part = |c: char| is_word(c) || matches!(c, '-' | '?' | '!' | '\'' | '*');
    let end = end + line[end..].find(|c| !is_part(c)).unwrap_or(line.len() - end);
    let start = line[..start]
        .rfind(|c| !is_part(c))
        .map_or(0, |at| at + line[at..].chars().next().map_or(1, char::len_utf8));
    let said = line[start..end].trim_start_matches(['-', '\'', '*', '!', '?']);
    let start = end - said.len();
    (start, start + said.trim_end_matches(['-', '\'']).len())
}

/// The word or the sign before `start`.
fn left(line: &str, start: usize) -> &str {
    let before = line[..start].trim_end();
    let word = before.trim_end_matches(is_word);
    match word.len() == before.len() {
        true => before.char_indices().next_back().map_or("", |(at, _)| &before[at..]),
        false => &before[word.len()..],
    }
}

/// The path that ends here: `Cohttp.Cookie.` in `make (Cohttp.Cookie.`.
fn path_of(before: &str) -> &str {
    let rest = before.trim_end_matches(|c| is_word(c) || matches!(c, '.' | ':' | '/'));
    &before[rest.len()..]
}

fn plain(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn stem(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    plain(file.split('.').next().unwrap_or(file))
}

fn ending(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, ending)| ending)
}

/// How many folders lie between two files.
fn steps(a: &str, b: &str) -> usize {
    let folders = |path: &str| -> Vec<String> {
        let mut all: Vec<String> = path.split('/').map(str::to_string).collect();
        all.pop();
        all
    };
    let (a, b) = (folders(a), folders(b));
    let same = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    a.len() + b.len() - 2 * same
}

fn is_aside(path: &str) -> bool {
    ["test", "example", "bench", "doc"].iter().any(|word| path.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_name_is_told_in_its_spellings() {
        for (a, b) in [
            ("orders", "Order"),
            ("order-row", "OrderRow"),
            ("ORDER_ROW", "orderRows"),
            ("companies", "Company"),
            ("boxes", "Box"),
        ] {
            assert_eq!(one_of(a), one_of(b), "{a} {b}");
        }
        for (a, b) in [("status", "statu"), ("address", "addres"), ("is", "i"), ("order", "border")] {
            assert_ne!(one_of(a), one_of(b), "{a} {b}");
        }
    }

    #[test]
    fn a_name_is_as_wide_as_its_line_writes_it() {
        for (line, word, want) in [
            ("(wrap-params app)", "wrap", "wrap-params"),
            ("a - b", "a", "a"),
            ("x.nil?", "nil", "nil?"),
            ("f x' y", "x", "x"),
            ("--order", "order", "order"),
            ("éa-b", "b", "éa-b"),
        ] {
            let at = line.find(word).unwrap();
            let (start, end) = widened(line, at, at + word.len());
            assert_eq!(&line[start..end], want, "{line}");
        }
    }

    /// The first of each pair looks more like where `it` is made.
    #[test]
    fn a_line_that_makes_a_name_looks_more_like_it() {
        for (made, used) in [
            ("fn it(a) {", "let b = it(a)"),
            ("let it = 1", "print(it)"),
            ("@it = find(1)", "show(@it)"),
            ("def it(self):", "# it is old"),
            ("type it struct {", "x.it = 2"),
            ("it := 3", "if it == 3 {"),
            ("public it: string", "say \"it: here\""),
            ("(defn it", "(it 1)"),
        ] {
            let look = |line: &str| {
                let at = whole_words(line, "it")[0];
                looks_made(line, at.0, at.1)
            };
            assert!(look(made) > look(used), "{made} {} {used} {}", look(made), look(used));
        }
    }
}
