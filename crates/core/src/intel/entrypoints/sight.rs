//! What the packs see of a checkout, and what they stopped seeing since a commit.
//!
//! A pack finds a call by how it is written (`useRead('/v1/tree')`), so a tidy-up can hide it: the hook gets
//! another name, the path moves into a constant. Nothing fails then: the walk lists less, and less of it is wrong.
//! Something seen before the change and not seen now is **lost** when the code still says it is there:
//! - what the pack read is still written, and no pack reads it there (`Why::Written`);
//! - a constant holds it, and the file that lost it now uses that constant (`Why::Named`);
//! - the declaration stands under another name (`Why::Renamed`);
//! - it is a door, and a call the packs read still asks for it (`Why::Asked`).
//!
//! With none of these it went away with the change, and is only named (`Sight::gone`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::rc::Rc;

use anyhow::{Context as _, Result, bail};
use tree_sitter::{Node, Query, QueryCursor, StreamingIterator as _, Tree};

use super::super::deps::plain;
use super::super::framework::{self, Before, Checkout, Frameworks, Source};
use super::super::lang::Lang;
use super::super::tree::walk;
use super::super::{MAX_BYTES, facts};
use super::{
    PREFETCH_THREADS, around, askings_in, asks_for, doors_in, join_route, label_of, method_in, page_in,
    spliced, templated,
};
use crate::git::Git;
use crate::review::FileStatus;
use crate::review::kinds::{Kind, Rules};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Door,
    /// A call that asks for a door by its path.
    Call,
    /// The front part of the routes in a class, or of a class mounted elsewhere.
    Prefix,
}

/// One thing a pack reads in the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub role: Role,
    pub kind: String,
    /// `GET /v1/tree`, `call route /v1/tree`, `prefix /v1`.
    pub label: String,
    pub path: String,
    pub line: u32,
    /// What the code writes: the path, or the name of a door without one.
    written: String,
    /// It is written as a name, not as a string.
    named: bool,
    route: String,
    method: Option<&'static str>,
    /// A named door's declaration, before and after its name.
    body: Option<Body>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Body {
    kind: String,
    head: String,
    tail: String,
}

impl Body {
    /// The name `node` has, where it is this declaration in all else.
    fn name_in(&self, node: Node, text: &str) -> Option<Range<usize>> {
        let said = text.get(node.byte_range()).filter(|_| node.kind() == self.kind)?;
        let name = said.strip_prefix(self.head.as_str())?.strip_suffix(self.tail.as_str())?;
        let from = node.start_byte() + self.head.len();
        let word = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        word.then(|| from..from + name.len())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    Written { path: String, line: u32 },
    Named { name: String, path: String, line: u32 },
    Renamed { name: String, path: String, line: u32 },
    Asked { calls: Vec<(String, u32)> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lost {
    pub item: Item,
    pub why: Why,
}

/// How much of one kind the packs see.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub doors: usize,
    /// Of those, the ones a call the packs read asks for.
    pub asked: usize,
    pub calls: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sight {
    /// By kind: at the base, and now.
    pub counts: BTreeMap<String, (Count, Count)>,
    pub lost: Vec<Lost>,
    /// Seen at the base, and nowhere in the code now.
    pub gone: Vec<Item>,
    /// The label and file of everything seen now.
    pub seen: BTreeSet<(String, String)>,
    /// Packs git does not keep, so read as they are now on both sides.
    pub unkept: Vec<String>,
}

/// The commit a checkout is compared with, and what it is.
pub fn base(git: &Git) -> Result<(String, String)> {
    let head = git.rev_parse("HEAD")?;
    let mut left: Option<String> = None;
    let trunk = git.trunk().unwrap_or_default();
    let mine = git.current_branch().is_ok_and(|b| b == trunk);
    let of = |r: String| git.merge_base("HEAD", &r).ok();
    let theirs = of(format!("refs/remotes/origin/{trunk}"));
    let here = if mine { None } else { of(format!("refs/heads/{trunk}")) };
    for at in [theirs, here].into_iter().flatten() {
        if left.as_ref().is_none_or(|l| git.is_ancestor(l, &at)) {
            left = Some(at);
        }
    }
    match left.filter(|l| *l != head) {
        Some(left) => Ok((left, format!("where this work left {trunk}"))),
        None if !git.changed_paths()?.is_empty() => Ok((head, "the last commit".into())),
        None => match git.rev_parse("HEAD^") {
            Ok(before) => Ok((before, "the commit before this one".into())),
            Err(_) => bail!(
                "no earlier commit here to compare with (a shallow clone has none): fetch more, or name one with --since REV"
            ),
        },
    }
}

/// The checkout as its files are now, beside commit `base`, each side read with its own packs.
pub fn compare(git: &Git, base: &str) -> Result<Sight> {
    let root = git.root();
    let before = before(git, base)?;
    let now = Checkout::now(root);
    let was = Checkout { root, before: &before };
    let (packs, packs_before) = (framework::load(root), framework::load_in(was));
    let rules = Rules::load_or_default(root);
    let listed = git.list_files(None)?;
    let files: BTreeSet<&str> = listed
        .iter()
        .chain(before.keys())
        .map(String::as_str)
        .filter(|p| rules.kind_of(p) == Kind::Code && Lang::of_path_in(root, p).is_some())
        .collect();
    let files: Vec<&str> = files.into_iter().collect();

    let same = alike(&packs, &packs_before);
    let mut pages = read(now, &packs, &files);
    let again: Vec<&str> = files.iter().copied().filter(|p| !same || before.contains_key(*p)).collect();
    let mut old = read(was, &packs_before, &again);
    for (path, page) in &pages {
        if same && !before.contains_key(path) {
            old.insert(path.clone(), page.clone());
        }
    }
    for (checkout, packs, pages) in [(now, &packs, &mut pages), (was, &packs_before, &mut old)] {
        for op in packs.operations_in(checkout).into_values().flatten() {
            pages.entry(op.file.clone()).or_default().items.push(Item {
                role: Role::Door,
                label: format!("{} {}", op.verb, op.path),
                kind: op.kind,
                path: op.file,
                line: 0,
                written: op.path.clone(),
                named: false,
                route: op.path,
                method: method_in(&op.verb),
                body: None,
            });
        }
    }

    let unkept = packs.applied.iter().map(|a| &a.framework);
    let unkept = unkept.filter(|f| matches!(f.source, Source::Clone(_) | Source::Dev(_)));
    let mut sight = Sight {
        seen: pages.values().flat_map(|p| &p.items).map(|i| (i.label.clone(), i.path.clone())).collect(),
        unkept: unkept.map(|f| f.manifest.name.clone()).collect(),
        ..Sight::default()
    };
    for (kind, count) in counts(&old) {
        sight.counts.entry(kind).or_default().0 = count;
    }
    for (kind, count) in counts(&pages) {
        sight.counts.entry(kind).or_default().1 = count;
    }
    let change =
        Change { was, now, old: &old, pages: &pages, files: &files, again: &again, code: Kept::default() };
    for (item, why) in change.missing() {
        match why {
            Some(why) => sight.lost.push(Lost { item: item.clone(), why }),
            None => sight.gone.push(item.clone()),
        }
    }
    let order = |a: &Item, b: &Item| (&a.path, a.line, &a.label).cmp(&(&b.path, b.line, &b.label));
    sight.lost.sort_by(|a, b| order(&a.item, &b.item));
    sight.gone.sort_by(order);
    Ok(sight)
}

fn before(git: &Git, base: &str) -> Result<Before> {
    let mut out = Before::new();
    let tracked = git.tracked_paths()?;
    for path in git.list_files(None)?.into_iter().filter(|p| !tracked.contains(p)) {
        out.insert(path, None);
    }
    for file in git.diff_since(base).with_context(|| format!("comparing with {base}"))?.files {
        let old = file.old_path.clone().unwrap_or_else(|| file.path.clone());
        if old != file.path {
            out.insert(file.path.clone(), None);
        }
        let had = match file.status {
            FileStatus::Added => None,
            _ if file.binary => None,
            _ => {
                // One taken out of git may still be on the disk, and is then nobody's new side.
                let now = (file.status != FileStatus::Deleted).then(|| git.root().join(&file.path));
                let text = now.and_then(|at| plain::source(&at)).unwrap_or_default();
                Some(file.old_side(&text.lines().collect::<Vec<_>>()).join("\n") + "\n")
            }
        };
        out.insert(old, had);
    }
    Ok(out)
}

fn alike(a: &Frameworks, b: &Frameworks) -> bool {
    let of = |f: &Frameworks| -> Vec<(String, String, Vec<String>)> {
        let applied = f.applied.iter();
        applied
            .map(|a| (a.framework.manifest.name.clone(), a.framework.digest.clone(), a.scopes.clone()))
            .collect()
    };
    of(a) == of(b)
}

/// One file as the packs read it.
#[derive(Debug, Clone, Default)]
struct Page {
    items: Vec<Item>,
    /// Where the code writes what they read.
    read: BTreeSet<(usize, usize)>,
}

type Pages = BTreeMap<String, Page>;

fn read(checkout: Checkout, packs: &Frameworks, files: &[&str]) -> Pages {
    let mut queries: BTreeMap<&str, Vec<(String, Query)>> = BTreeMap::new();
    let mut asked: Vec<(&str, Lang)> = Vec::new();
    for path in files {
        let Some(lang) = Lang::of_path_in(checkout.root, path) else { continue };
        let ours = queries.entry(lang.name()).or_insert_with(|| {
            let Some(language) = lang.language() else { return Vec::new() };
            let of = |(pack, text): (&str, &str)| Some((pack.to_string(), Query::new(&language, text).ok()?));
            packs.queries_for(lang.name()).into_iter().filter_map(of).collect()
        });
        if ours.iter().any(|(pack, _)| packs.covers(pack, path)) {
            asked.push((path, lang));
        }
    }
    let page = |&(path, lang): &(&str, Lang)| -> Option<(String, Page)> {
        let text = checkout.read(path).filter(|t| t.len() as u64 <= MAX_BYTES as u64)?;
        let queries: Vec<&(String, Query)> =
            queries[lang.name()].iter().filter(|(pack, _)| packs.covers(pack, path)).collect();
        let tree = facts::parse(lang, &text)?;
        Some((path.to_string(), page_of(&tree, &text, path, packs, &queries)))
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, PREFETCH_THREADS);
    let chunk = asked.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let running: Vec<_> = asked
            .chunks(chunk)
            .map(|some| {
                let page = &page;
                crate::work::spawn_scoped(scope, "sight", move || {
                    some.iter().filter_map(page).collect::<Vec<_>>()
                })
            })
            .collect();
        running.into_iter().flat_map(|r| r.join().unwrap_or_default()).collect()
    })
}

fn page_of(tree: &Tree, text: &str, path: &str, packs: &Frameworks, queries: &[&(String, Query)]) -> Page {
    let mut read = BTreeSet::new();
    let mut names: BTreeSet<&str> = BTreeSet::new();
    let mut bodies: BTreeMap<(u32, &str), Body> = BTreeMap::new();
    for (_, query) in queries {
        let captures = query.capture_names();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
        while let Some(m) = matches.next() {
            let (mut door, mut name) = (None, None);
            for c in m.captures() {
                let capture = captures[c.index as usize];
                match capture {
                    "path" | "name" | "prefix.path" | "mount.path" => {
                        read.insert((c.node.start_byte(), c.node.end_byte()));
                        if !c.node.kind().contains("string") {
                            names.insert(&text[c.node.byte_range()]);
                        }
                    }
                    _ => {}
                }
                match capture {
                    "name" => name = Some(c.node),
                    c_ if c_.starts_with("door.") => door = Some(c.node),
                    _ => {}
                }
            }
            if let (Some(door), Some(name)) = (door, name) {
                let body = Body {
                    kind: door.kind().to_string(),
                    head: text[door.start_byte()..name.start_byte()].to_string(),
                    tail: text[name.end_byte()..door.end_byte()].to_string(),
                };
                bodies.insert((row(name), &text[name.byte_range()]), body);
            }
        }
    }
    let (mut doors, prefixes) = doors_in(tree, text, queries);
    templated(&mut doors, packs, path);
    let item = |role, kind: &str, label: String, line, written: &str, method| Item {
        role,
        kind: kind.to_string(),
        label,
        path: path.to_string(),
        line,
        named: names.contains(written),
        written: written.to_string(),
        route: written.to_string(),
        method,
        body: None,
    };
    let mut items: Vec<Item> = Vec::new();
    for d in doors.iter().filter(|d| d.kind != "component") {
        let line = if d.name.is_empty() { d.start } else { d.name_line };
        let label = page_in(path, label_of(d, &prefixes, line, None));
        let over = around(&prefixes, line).into_iter().map(|p| p.path.as_str());
        items.push(Item {
            route: join_route(over.chain(d.path.as_deref())),
            body: bodies.get(&(d.name_line, d.name.as_str())).cloned(),
            ..item(
                Role::Door,
                &d.kind,
                label,
                line,
                d.path.as_deref().unwrap_or(&d.name),
                d.verb.as_deref().and_then(method_in),
            )
        });
    }
    for a in askings_in(tree, text, queries) {
        let asked = item(
            Role::Call,
            &a.kind,
            format!("call {} {}", a.kind, plain(&a.path)),
            a.line,
            &a.path,
            a.method,
        );
        // Two patterns over one call are one call.
        if !items.contains(&asked) {
            items.push(asked);
        }
    }
    for p in &prefixes {
        let kind = if p.target.is_some() { "mount" } else { "prefix" };
        items.push(item(Role::Prefix, kind, format!("{kind} {}", p.path), p.start, &p.path, None));
    }
    Page { items, read }
}

fn row(node: Node) -> u32 {
    node.start_position().row as u32 + 1
}

fn counts(pages: &Pages) -> BTreeMap<String, Count> {
    let mut out: BTreeMap<String, Count> = BTreeMap::new();
    let items = || pages.values().flat_map(|p| &p.items);
    let mut seen = BTreeSet::new();
    for i in items() {
        match i.role {
            Role::Door if seen.insert((&i.path, &i.label)) => {
                let count = out.entry(i.kind.clone()).or_default();
                count.doors += 1;
                count.asked += usize::from(items().any(|c| answers(i, c)));
            }
            Role::Call => out.entry(i.kind.clone()).or_default().calls += 1,
            _ => {}
        }
    }
    out
}

/// Whether `call` asks for `door`, as the walk goes from one to the other.
fn answers(door: &Item, call: &Item) -> bool {
    let other = call.method.is_some() && door.method.is_some() && call.method != door.method;
    call.role == Role::Call && call.kind == door.kind && !other && asks_for(&call.written, &door.route)
}

/// A path as both sides of a move write it: `/v1/plan` of `/v1/plan${query({ op })}`, `/orders/{}` of `/orders/${id}`.
fn plain(written: &str) -> String {
    let path = spliced(written);
    match path.split(['?', '#']).next() {
        Some(path) if !path.is_empty() => path.to_string(),
        _ => written.to_string(),
    }
}

/// Where the code writes `want`, and the name it is given there.
struct Place {
    at: (usize, usize),
    line: u32,
    name: Option<String>,
    /// The outermost name around it, where it is outside every function: what another file imports.
    shared: Option<String>,
}

fn places(tree: &Tree, text: &str, want: &str, named: bool) -> Vec<Place> {
    let mut out = Vec::new();
    walk(tree, |node| {
        let kind = node.kind();
        if !node.is_named() || kind.contains("comment") {
            return false;
        }
        let range = node.byte_range();
        let string = kind.contains("string") && !node.parent().is_some_and(|p| p.kind().contains("string"));
        let found = match named {
            true => range.len() == want.len() && &text[range.clone()] == want,
            false => string && writes(&text[range.clone()], want),
        };
        if found {
            let (name, shared) = holder(node, text);
            out.push(Place { at: (range.start, range.end), line: row(node), name, shared });
        }
        !(found && named)
    });
    out
}

/// Whether a string as the code writes it holds the path, or its end from a slash on (`BASE + '/tree'`).
fn writes(string: &str, want: &str) -> bool {
    let quote = |c| matches!(c, '"' | '\'' | '`');
    let (Some(from), Some(to)) = (string.find(quote), string.rfind(quote)) else { return false };
    let said = plain(string.get(from + 1..to).unwrap_or_default());
    said == want || said.starts_with('/') && says_something(&said) && want.ends_with(&said)
}

fn says_something(path: &str) -> bool {
    path.contains(|c: char| c.is_alphanumeric())
}

/// The name a value is kept under, and the outermost one: `home` and `PATHS` of `const PATHS = { home: '/v1/home' }`.
fn holder(node: Node, text: &str) -> (Option<String>, Option<String>) {
    let last_word = |said: &str| {
        let mut words = said.rsplit(|c: char| !(c.is_alphanumeric() || c == '_'));
        words.find(|w| !w.is_empty()).map(str::to_string)
    };
    let (mut name, mut outer) = (None, None);
    let (mut near, mut inside) = (true, false);
    let mut at = node;
    while let Some(up) = at.parent() {
        let kind = up.kind();
        near &= !["call", "argument", "block", "body"].iter().any(|k| kind.contains(k));
        inside |= ["function", "method", "closure", "lambda", "arrow"].iter().any(|k| kind.contains(k));
        let held = ["name", "key", "left", "pattern"].iter().find_map(|f| up.child_by_field_name(f));
        if let Some(said) = held.filter(|h| h.id() != at.id()).and_then(|h| last_word(&text[h.byte_range()]))
        {
            if near && name.is_none() {
                name = Some(said.clone());
            }
            outer = Some(said);
        }
        at = up;
    }
    (name, outer.filter(|_| !inside))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Was,
    Now,
}

struct Code {
    text: String,
    tree: Option<Tree>,
}

type Kept = RefCell<BTreeMap<(Side, String), Option<Rc<Code>>>>;

struct Change<'a> {
    was: Checkout<'a>,
    now: Checkout<'a>,
    old: &'a Pages,
    pages: &'a Pages,
    files: &'a [&'a str],
    /// The files that read otherwise on the two sides.
    again: &'a [&'a str],
    /// What was parsed to find out where something went.
    code: Kept,
}

/// The places in one file that no pack reads: how many there were, and those there are.
struct Unread {
    path: String,
    before: usize,
    now: Vec<Place>,
}

/// What is not where it was, of one text, role and kind.
struct Missing<'a> {
    had: Vec<&'a Item>,
    /// As many that were nowhere before: it may have moved there.
    new: usize,
}

/// The items of one text that each side has.
type Sides<'a> = (Vec<&'a Item>, Vec<&'a Item>);

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl<'a> Change<'a> {
    fn missing(&self) -> Vec<(&'a Item, Option<Why>)> {
        let mut sides: BTreeMap<_, Sides<'a>> = BTreeMap::new();
        let key = |i: &'a Item| (plain(&i.written), i.named, i.role, i.kind.as_str());
        for i in self.old.values().flat_map(|p| &p.items) {
            sides.entry(key(i)).or_default().0.push(i);
        }
        for i in self.pages.values().flat_map(|p| &p.items) {
            sides.entry(key(i)).or_default().1.push(i);
        }
        let mut texts: BTreeMap<(String, bool), Vec<Missing<'a>>> = BTreeMap::new();
        for ((want, named, ..), (mut had, mut have)) in sides {
            have.retain(|n| match had.iter().position(|h| h.path == n.path && h.label == n.label) {
                Some(at) => {
                    had.remove(at);
                    false
                }
                None => true,
            });
            if !had.is_empty() {
                texts.entry((want, named)).or_default().push(Missing { had, new: have.len() });
            }
        }
        let holding = self.holding(texts.keys().map(|(want, _)| want.as_str()));
        let mut out = Vec::new();
        for ((want, named), missing) in &texts {
            self.settle(want, *named, missing, &holding, &mut out);
        }
        out
    }

    /// The files whose text has each of `wants` in it, all read once.
    fn holding<'w>(&self, wants: impl Iterator<Item = &'w str>) -> BTreeMap<String, Vec<&'a str>> {
        let mut out: BTreeMap<String, Vec<&'a str>> = wants.map(|w| (w.to_string(), Vec::new())).collect();
        if !out.is_empty() {
            for path in self.files {
                let Some(text) = self.now.read(path) else { continue };
                for (_, files) in out.iter_mut().filter(|(want, _)| text.contains(longest(want))) {
                    files.push(path);
                }
            }
        }
        out
    }

    /// Say of each that is missing why it is lost, or that it is gone.
    fn settle(
        &self,
        want: &str,
        named: bool,
        missing: &[Missing<'a>],
        holding: &BTreeMap<String, Vec<&'a str>>,
        out: &mut Vec<(&'a Item, Option<Why>)>,
    ) {
        let unread = self.unread(want, named);
        let owners: BTreeSet<&str> = missing.iter().flat_map(|m| &m.had).map(|i| i.path.as_str()).collect();
        // The places a file that lost it asks through: those are its own, and nobody else's.
        let mut taken: BTreeSet<(String, u32)> = BTreeSet::new();
        let mut left: Vec<(Vec<&'a Item>, usize)> = Vec::new();
        for m in missing {
            let mut others = Vec::new();
            for i in &m.had {
                let here = unread.iter().find(|u| u.path == i.path && u.now.len() > u.before);
                if let Some(u) = here {
                    out.push((i, Some(Why::Written { path: u.path.clone(), line: u.now[0].line })));
                } else if let Some((name, path, line)) = self.constant(i, want, &holding[want]) {
                    taken.insert((path.clone(), line));
                    out.push((i, Some(Why::Named { name, path, line })));
                } else {
                    others.push(*i);
                }
            }
            left.push((others, m.new));
        }
        for (others, new) in left {
            for i in others.into_iter().skip(new) {
                let elsewhere = unread.iter().find_map(|u| {
                    let free = |p: &&Place| !taken.contains(&(u.path.clone(), p.line));
                    let theirs = owners.contains(u.path.as_str());
                    let now: Vec<&Place> = u.now.iter().filter(free).collect();
                    // A bare word is written for many reasons; a path, or a file that moved, is not.
                    let moved = || {
                        self.code(Side::Now, &i.path).is_none() && file_name(&u.path) == file_name(&i.path)
                    };
                    let telling = want.contains('/') || moved();
                    (telling && !theirs && now.len() > u.before)
                        .then(|| Why::Written { path: u.path.clone(), line: now[0].line })
                });
                out.push((i, elsewhere.or_else(|| self.renamed(i)).or_else(|| self.asked(i))));
            }
        }
    }

    fn code(&self, side: Side, path: &str) -> Option<Rc<Code>> {
        let key = (side, path.to_string());
        if let Some(code) = self.code.borrow().get(&key) {
            return code.clone();
        }
        let checkout = if side == Side::Now { self.now } else { self.was };
        let code = checkout.read(path).map(|text| {
            let tree = Lang::of_path_in(checkout.root, path).and_then(|lang| facts::parse(lang, &text));
            Rc::new(Code { text, tree })
        });
        self.code.borrow_mut().insert(key, code.clone());
        code
    }

    /// Where `want` is written in one file, but for the places a pack reads.
    fn places(&self, side: Side, path: &str, want: &str, named: bool) -> Vec<Place> {
        let Some(code) = self.code(side, path).filter(|c| c.text.contains(longest(want))) else {
            return Vec::new();
        };
        let Some(tree) = &code.tree else { return Vec::new() };
        let page = if side == Side::Now { self.pages.get(path) } else { self.old.get(path) };
        let mut found = places(tree, &code.text, want, named);
        found.retain(|p| !page.is_some_and(|page| page.read.contains(&p.at)));
        found
    }

    fn unread(&self, want: &str, named: bool) -> Vec<Unread> {
        if !says_something(want) {
            return Vec::new();
        }
        let each = self.again.iter().map(|path| Unread {
            path: path.to_string(),
            before: self.places(Side::Was, path, want, named).len(),
            now: self.places(Side::Now, path, want, named),
        });
        each.filter(|u| u.before + u.now.len() > 0).collect()
    }

    /// A constant that holds it, there before or not, and that the item's file now uses more than it did.
    fn constant(&self, item: &Item, want: &str, holding: &[&str]) -> Option<(String, String, u32)> {
        if item.named || !says_something(want) {
            return None;
        }
        let uses = |side, name: &str| self.places(side, &item.path, name, true).len();
        for path in holding {
            for place in self.places(Side::Now, path, want, false) {
                let Some(name) = place.name else { continue };
                let known =
                    **path == item.path || place.shared.is_some_and(|outer| uses(Side::Now, &outer) > 0);
                if known && uses(Side::Now, &name) > uses(Side::Was, &name) {
                    return Some((name, path.to_string(), place.line));
                }
            }
        }
        None
    }

    fn renamed(&self, item: &Item) -> Option<Why> {
        let body = item.body.as_ref()?;
        self.again.iter().find_map(|path| {
            let before: BTreeSet<String> =
                self.same(Side::Was, path, body).into_iter().map(|(n, _)| n).collect();
            let mut now = self.same(Side::Now, path, body).into_iter();
            let (name, line) = now.find(|(name, _)| !before.contains(name))?;
            Some(Why::Renamed { name, path: path.to_string(), line })
        })
    }

    /// The names of the declarations in one file that are `body` in all else, but for those a pack reads.
    fn same(&self, side: Side, path: &str, body: &Body) -> Vec<(String, u32)> {
        let mut out = Vec::new();
        let Some(code) = self.code(side, path) else { return out };
        let Some(tree) = &code.tree else { return out };
        let page = if side == Side::Now { self.pages.get(path) } else { None };
        walk(tree, |node| {
            if let Some(name) = body.name_in(node, &code.text)
                && !page.is_some_and(|p| p.read.contains(&(name.start, name.end)))
            {
                out.push((code.text[name].to_string(), row(node)));
            }
            true
        });
        out
    }

    fn asked(&self, item: &Item) -> Option<Why> {
        let items = || self.pages.values().flat_map(|p| &p.items);
        if item.role != Role::Door {
            return None;
        }
        let calls: Vec<(String, u32)> = items()
            .filter(|c| answers(item, c) && !items().any(|d| d.role == Role::Door && answers(d, c)))
            .map(|c| (c.path.clone(), c.line))
            .collect();
        (!calls.is_empty()).then_some(Why::Asked { calls })
    }
}

/// The part of a path that is in every text that writes it.
fn longest(want: &str) -> &str {
    want.split('/').filter(|s| *s != "{}").max_by_key(|s| s.len()).unwrap_or(want)
}
