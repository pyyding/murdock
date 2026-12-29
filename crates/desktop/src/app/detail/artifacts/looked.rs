//! What the page needs to know of its artifacts' files: how large a picture is, the rows of a table, the
//! text of a page its comment only names. It is looked up off the drawing thread, and drawing reads what came.

use super::lined::Lined;
use super::pieces::{Piece, What};
use crate::app::Main;
use crate::app::media::Kind;
use crate::change::{Change, MOST_TEXT, ShownArtifact, as_read};
use crate::markdown::Block;
use crate::off::Off as _;
use gpui::{Context, SharedString, Task};
use murdock_core::forge::artifacts::{self, page::Stamp};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(super) const MOST_ROWS: usize = 500;

/// How many lines of a text a tile shows.
pub(super) const ON_A_TILE: usize = 6;

/// How many blocks of a long document stand for it until all of it is asked for: more than a window shows.
const FIRST_BLOCKS: usize = 120;

/// How often the file shown large is looked at for what was written to it since.
pub(super) const FOLLOWS: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(super) enum Seen {
    Picture(PathBuf, (f32, f32)),
    Rows(Arc<Vec<Vec<String>>>),
    Text(Arc<Vec<Block>>),
    /// How a longer one begins. All of it is read once it is shown large, and it stands there as this until then.
    Begins(Arc<Vec<Block>>),
    /// Of a file that is read as lines.
    Lines(Arc<Lined>),
    /// How a longer one begins, as `Begins`.
    Start(Arc<Lined>),
    /// A file kept here that cannot be read, and why.
    Unread(SharedString),
    /// Not on this computer, or not what it is called.
    Nothing,
}

impl Seen {
    /// The lines there are to show, be it all of them or how they begin.
    pub(super) fn lines(&self) -> Option<&Arc<Lined>> {
        match self {
            Seen::Lines(of) | Seen::Start(of) => Some(of),
            _ => None,
        }
    }

    fn blocks(&self) -> Option<&Arc<Vec<Block>>> {
        match self {
            Seen::Text(of) | Seen::Begins(of) => Some(of),
            _ => None,
        }
    }

    pub(super) fn goes_on(&self) -> bool {
        matches!(self, Seen::Start(_) | Seen::Begins(_))
    }

    /// Whether what `was` says stands in it where it stood, whatever comes after.
    fn goes_on_from(&self, was: &Seen) -> bool {
        match (self, was) {
            (Seen::Rows(now), Seen::Rows(was)) => now.starts_with(was),
            (_, Seen::Rows(_)) => false,
            _ => was.lines().is_none_or(|was| self.lines().is_some_and(|now| now.goes_on(was))),
        }
    }

    /// What is kept of it once it is not shown large any more.
    fn start(&self, file: &Path) -> Self {
        match self {
            Seen::Lines(of) => of.start(file).map(|start| Seen::Start(Arc::new(start))),
            Seen::Text(of) if of.len() > FIRST_BLOCKS => {
                Some(Seen::Begins(Arc::new(of[..FIRST_BLOCKS].to_vec())))
            }
            _ => None,
        }
        .unwrap_or_else(|| self.clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum As {
    Picture,
    Rows,
    /// A page at the host, where a copy of it is here.
    Page,
    /// A page or a document that is a file here.
    Kept(artifacts::Kind),
    /// Any other file, which may hold a text.
    Lines,
}

impl As {
    /// The text of a page or a document.
    fn text_of(s: &ShownArtifact) -> Self {
        if s.file.is_some() { As::Kept(s.a.kind) } else { As::Page }
    }

    /// Whether it is read again once it is shown large, for all of it and for what its file holds by then.
    fn is_text(self) -> bool {
        self != As::Picture
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Ask {
    /// The address or the path it has in the change.
    source: String,
    what: As,
    /// All of a text, and not how it begins.
    all: bool,
}

/// What a look gives.
struct Found {
    seen: Seen,
    /// What is kept of it for a tile.
    start: Seen,
    /// What its file was before it was read: what is written meanwhile is another stamp.
    stamp: Stamp,
    /// It was written to just then, so what stands there still does, and it is looked at again.
    soon: bool,
}

/// The one shown large, which alone is held whole.
struct Large {
    source: String,
    what: As,
    seen: Option<Seen>,
    /// What its file was as `seen` was read. None while it is read.
    stamp: Option<Stamp>,
    /// It is read again, whatever its file is by then.
    soon: bool,
    follows: Option<Task<()>>,
}

#[derive(Default)]
pub(super) struct Looked {
    /// The read of the change this was looked up for: another one is looked up again, as a picture may
    /// have come since, and shown as it was until that is done.
    of: usize,
    /// What was asked for, and by which ask: an answer to an earlier one says what is not so any more.
    asked: HashMap<Ask, u64>,
    asks: u64,
    /// What the tiles need.
    seen: HashMap<String, Seen>,
    large: Option<Large>,
}

impl Looked {
    pub(super) fn at(&self, source: &str) -> Option<&Seen> {
        let large = self.large.as_ref().filter(|large| large.source == source);
        large.and_then(|large| large.seen.as_ref()).or_else(|| self.seen.get(source))
    }

    /// The page's artifacts as they are now, of its read `of`, and the one that is shown large. Gives what is still to
    /// be looked up, each with the number its answer comes back with.
    fn turns(&mut self, of: usize, mut wants: Vec<Ask>, large: Option<(String, As)>) -> Vec<(u64, Ask)> {
        if self.of != of {
            self.of = of;
            self.asked.clear();
            let here: HashSet<&String> = wants.iter().map(|ask| &ask.source).collect();
            self.seen.retain(|source, _| here.contains(source));
        }
        if self.large.as_ref().map(|held| &held.source) != large.as_ref().map(|(source, _)| source) {
            self.let_go();
            self.large = large.map(|(source, what)| Large {
                source,
                what,
                seen: None,
                stamp: None,
                soon: false,
                follows: None,
            });
        }
        // What is held whole is read again whole, or its tile would say something newer than it does.
        let held = self.large.as_ref().filter(|large| large.seen.is_some()).map(|large| &large.source);
        wants.retain(|ask| ask.all || held != Some(&ask.source));
        let new = wants.into_iter().filter_map(|ask| {
            // One at a time: the same file may stand on the page twice.
            (!self.asked.contains_key(&ask)).then(|| (self.asks_anew(ask.clone()), ask))
        });
        new.collect()
    }

    /// The file of the one shown large is as `now`. Says whether that is to be read.
    fn is_now(&mut self, source: &str, now: Stamp) -> bool {
        let Some(large) = self.large.as_mut().filter(|large| large.source == source) else { return false };
        if large.stamp.is_none_or(|was| was == now && !large.soon) {
            return false;
        }
        large.stamp = None;
        self.asked.remove(&Ask { source: source.into(), what: large.what, all: true }).is_some()
    }

    fn asks_anew(&mut self, ask: Ask) -> u64 {
        self.asks += 1;
        self.asked.insert(ask, self.asks);
        self.asks
    }

    /// Says whether other lines stand where some stood.
    fn lands(&mut self, ask: Ask, nth: u64, found: Found) -> bool {
        if self.asked.get(&ask) != Some(&nth) {
            return false;
        }
        if !ask.all {
            self.seen.insert(ask.source, found.start);
            return false;
        }
        match self.large.as_mut().filter(|large| found.soon && large.source == ask.source) {
            Some(large) if large.seen.is_some() => {
                (large.stamp, large.soon) = (Some(found.stamp), true);
                false
            }
            _ => self.whole(ask, found),
        }
    }

    /// All of a text came: its tile says how that begins, and not what was read for it before.
    fn whole(&mut self, ask: Ask, Found { seen, start, stamp, soon }: Found) -> bool {
        let others = self.at(&ask.source).is_some_and(|was| !seen.goes_on_from(was));
        self.asks_anew(Ask { all: false, ..ask.clone() });
        self.seen.insert(ask.source.clone(), start);
        if let Some(large) = self.large.as_mut().filter(|large| large.source == ask.source) {
            (large.seen, large.stamp, large.soon) = (Some(seen), Some(stamp), soon);
        }
        others
    }

    fn is_large(&self, source: &str) -> bool {
        self.large.as_ref().is_some_and(|large| large.source == source)
    }

    /// Whether all of the one shown large is here.
    fn is_whole(&self) -> bool {
        self.large.as_ref().is_some_and(|large| large.seen.is_some())
    }

    /// All of the one shown large goes, and an answer that is still to come for it.
    pub(super) fn let_go(&mut self) {
        if let Some(Large { source, what, .. }) = self.large.take() {
            self.asked.remove(&Ask { source, what, all: true });
            crate::memory::soon();
        }
    }
}

/// How large a picture is on the screen at its own size. One as long as a window was taken at two pixels a
/// point, and a tall one is a phone's.
fn points(file: &std::path::Path) -> Option<(f32, f32)> {
    let (w, h) = murdock_core::artifact_files::picture_size(file)?;
    let k = if w.max(h) >= 1600 { 0.5 } else { 1. };
    (w > 0 && h > 0).then_some((w as f32 * k, h as f32 * k))
}

fn look(ask: &Ask) -> Found {
    let file = Path::new(&ask.source);
    let stamp = Stamp::of(file);
    let (seen, soon) = match seen_of(ask, file) {
        Ok(seen) => (seen, false),
        Err(e) => (Seen::Unread(e.to_string().into()), artifacts::page::is_written_to(&e)),
    };
    Found { start: seen.start(file), seen, stamp, soon }
}

fn seen_of(Ask { source, what, all }: &Ask, file: &Path) -> anyhow::Result<Seen> {
    Ok(match what {
        // A host's word: never the way to a file of this computer's.
        As::Page if !artifacts::on_the_web(source) => Seen::Nothing,
        As::Page => {
            let copy = murdock_core::artifact_files::cached(source);
            let Some(text) = copy.and_then(|copy| artifacts::page::of_file(&copy).ok()) else {
                return Ok(Seen::Nothing);
            };
            Seen::Text(Arc::new(crate::markdown::blocks(&artifacts::reading(&text))))
        }
        As::Kept(kind) => {
            let text = match kind {
                // Its words may stand after any length of styles.
                artifacts::Kind::Html => artifacts::reading(&artifacts::page::of_file(file)?),
                _ if *all => artifacts::page::of_file(file)?,
                _ => artifacts::page::start_of(file, MOST_TEXT)?,
            };
            Seen::Text(as_read(&text))
        }
        As::Lines if *all => match artifacts::page::text_of_any(file)? {
            Some(text) => Seen::Lines(Arc::new(Lined::of(file, text))),
            None => Seen::Nothing,
        },
        As::Lines => match artifacts::page::start_of_any(file)? {
            Some((text, true)) => Seen::Lines(Arc::new(Lined::of(file, text))),
            Some((text, false)) => Seen::Start(Arc::new(Lined::of(file, text))),
            None => Seen::Nothing,
        },
        As::Picture | As::Rows => {
            let here = match source.contains("://") {
                true => murdock_core::artifact_files::cached(source),
                false => Some(file.to_path_buf()).filter(|p| p.is_file()),
            };
            let found = here.and_then(|here| match what {
                As::Rows => {
                    Some(Seen::Rows(Arc::new(murdock_core::review::drawn::table(&here, MOST_ROWS + 1))))
                }
                _ => points(&here).map(|size| Seen::Picture(here, size)),
            });
            found.unwrap_or(Seen::Nothing)
        }
    })
}

impl super::Arts {
    /// A page that ran was read for it: what it says stays here once it has ended.
    pub(in crate::app) fn read_by_its_run(&mut self, s: &ShownArtifact, says: Arc<Vec<Block>>, stamp: Stamp) {
        let Some(source) = s.read_from() else { return };
        let ask = Ask { source, what: As::text_of(s), all: true };
        self.looked.asks_anew(ask.clone());
        let seen = Seen::Text(says);
        self.looked.whole(ask, Found { start: seen.start(Path::new("")), seen, stamp, soon: false });
        self.close.waits = false;
    }

    /// It is opened: what is in its file now. Until that is read it shows as it was.
    pub(in crate::app) fn look_again(&mut self, s: &ShownArtifact) {
        if let Some(file) = s.file.as_ref().and_then(|_| s.read_from()) {
            self.looked.asked.retain(|ask, _| ask.source != file);
        }
    }

    /// Why nothing of `s` can be read here, once that is known.
    pub(super) fn unread(&self, s: &ShownArtifact) -> Option<SharedString> {
        match self.looked.at(&s.read_from()?)? {
            Seen::Unread(why) => Some(why.clone()),
            _ => None,
        }
    }

    /// Whether `s`'s text is still to be read from its file.
    pub(super) fn to_be_read(&self, s: &ShownArtifact) -> bool {
        s.file.is_some() && s.read_from().is_some_and(|at| self.looked.at(&at).is_none())
    }
}

/// Where a piece's file is looked for.
pub(super) fn source_of(p: &Piece) -> Option<String> {
    match &p.what {
        What::Picture { url } => Some(url.clone()),
        What::Film { .. } => None,
        What::Own(_, a) => matches!(a.kind, Kind::Picture | Kind::Table | Kind::File)
            .then(|| a.path.to_string_lossy().into_owned()),
    }
}

/// Where a piece is looked up, and as what.
fn wanted(c: &Change, p: &Piece) -> Option<(String, As)> {
    let what = match &p.what {
        What::Own(_, a) => match a.kind {
            Kind::Table => As::Rows,
            Kind::File => As::Lines,
            Kind::Artifact(_) | Kind::Kept(_) => {
                let s = a.artifact(c).filter(|s| s.reading.is_empty())?;
                return Some((s.read_from()?, As::text_of(s)));
            }
            _ => As::Picture,
        },
        _ => As::Picture,
    };
    Some((source_of(p)?, what))
}

impl Main {
    /// Looks up what the artifacts in front are and nothing is known of. Before every frame.
    pub(super) fn look_up_artifacts(&mut self, cx: &mut Context<Self>) {
        let reading: &crate::app::state::OnScreen = &self.reading;
        let Some(crate::app::Load::Ready(c)) = reading.detail() else { return };
        let of = Arc::as_ptr(&c.rows) as *const () as usize;
        let mut wants: Vec<Ask> = Vec::new();
        let mut large = None;
        let stands = reading.arts.filled || reading.stand().panel.is_some();
        for (n, p) in reading.arts.pieces.iter().enumerate() {
            let Some((source, what)) = wanted(c, p) else { continue };
            let front = n == reading.chosen_at() && what.is_text();
            // One held whole is shown large, or stands there still behind another part of the change, where it is
            // come back to as it was left.
            if front && (reading.shows_artifact() || stands && reading.arts.looked.is_large(&source)) {
                large = Some((source.clone(), what));
                // A page that starts is read for that, and says itself what it says.
                let starts = self.artifact_in_front_starts();
                wants.extend((!starts).then(|| Ask { source: source.clone(), what, all: true }));
            }
            wants.push(Ask { source, what, all: false });
        }
        let store = &mut self.reading.arts.looked;
        if store.of != of {
            self.media.pages.read_again();
            crate::app::media::forget_missing_faces();
        }
        // It is come back to where it was left, which how it begins may not reach.
        if let Some((source, _)) = large.as_ref().filter(|(source, _)| !store.is_large(source)) {
            let begins = store.seen.get(source).is_some_and(Seen::goes_on);
            self.reading.arts.close.waits = begins && self.reading.arts.close.is_scrolled();
        }
        let new = store.turns(of, wants, large);
        if let Some(large) = store.large.as_mut().filter(|l| l.follows.is_none() && l.what != As::Page) {
            large.follows = Some(Self::follow_file(large.source.clone(), cx));
        }
        // A long log holds up no document, no picture's size, and not its own first lines.
        let (mut texts, mut rest, mut alone) = (Vec::new(), Vec::new(), Vec::new());
        for new in new {
            match new.1 {
                Ask { all: true, .. } | Ask { what: As::Lines, .. } => alone.push(vec![new]),
                Ask { what: As::Kept(_), .. } => texts.push(new),
                _ => rest.push(new),
            }
        }
        for asks in [texts, rest].into_iter().chain(alone).filter(|asks| !asks.is_empty()) {
            let looks = cx
                .background_executor()
                .off(move || asks.into_iter().map(|(nth, ask)| (look(&ask), nth, ask)).collect::<Vec<_>>());
            cx.spawn(async move |this, cx| {
                let looked = looks.await;
                let _ = this.update(cx, |this, cx| {
                    for (found, nth, ask) in looked {
                        let arts = &mut this.reading.arts;
                        if ask.all {
                            this.media.pages.read_again();
                        }
                        let others = arts.looked.lands(ask, nth, found);
                        arts.close.waits &= !arts.looked.is_whole();
                        if others {
                            this.other_lines_stand();
                        }
                    }
                    crate::frames::notify(cx);
                });
            })
            .detach();
        }
    }

    /// The artifact shown large says something else now: what was selected in it is not there any more.
    fn other_lines_stand(&mut self) {
        let column = crate::select::column::artifact(self.reading.chosen_at());
        if self.code.selection.is_some_and(|sel| sel.column == column) {
            self.drop_selection();
        }
    }

    /// The file shown large is read again when something was written to it, or it went away.
    fn follow_file(source: String, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FOLLOWS).await;
                let file = PathBuf::from(&source);
                let now = cx.background_executor().off(move || Stamp::of(&file)).await;
                let looked = this.update(cx, |this, cx| {
                    // Behind another part of the change it is left as it was until it is come back to.
                    if this.reading.shows_artifact() && this.reading.arts.looked.is_now(&source, now) {
                        crate::frames::notify(cx);
                    }
                });
                if looked.is_err() {
                    return;
                }
            }
        })
    }

    fn artifact_in_front_starts(&self) -> bool {
        let front = self.reading.artifact_in_front().map(|s| s.key);
        let run = self.media.page.as_ref().filter(|run| Some(run.key) == front);
        run.is_some_and(|run| matches!(run.shown, crate::app::artifact_page::Shown::Starting(_)))
    }

    /// Whether `column` is a long text of which only how it begins is read yet.
    pub(in crate::app) fn is_still_read(&self, column: crate::select::Column) -> bool {
        let at = self.reading.chosen_at();
        let Some(crate::app::Load::Ready(c)) = self.reading.detail() else { return false };
        let piece = self.reading.arts.pieces.get(at);
        let piece = piece.filter(|_| column == crate::select::column::artifact(at));
        let source = piece.and_then(|p| wanted(c, p));
        source.and_then(|(source, _)| self.reading.arts.looked.at(&source)).is_some_and(Seen::goes_on)
    }

    pub(super) fn piece_seen(&self, p: &Piece) -> Option<&Seen> {
        self.reading.arts.looked.at(&source_of(p)?)
    }

    /// The blocks of the document `piece`.
    pub(in crate::app) fn document(&self, piece: &str) -> Option<Arc<Vec<Block>>> {
        let Some(crate::app::Load::Ready(c)) = self.reading.detail() else { return None };
        match &self.reading.arts.pieces.iter().find(|p| p.id == piece)?.what {
            What::Own(_, a) => a.artifact(c).map(|s| self.text_seen(s)),
            _ => None,
        }
    }

    /// What an artifact says: in its comment, in the page that names, where that is on this computer, or in its
    /// file.
    pub(super) fn text_seen(&self, s: &ShownArtifact) -> Arc<Vec<Block>> {
        let run = self.media.page.as_ref().filter(|r| r.key == s.key).and_then(|r| r.text.clone());
        let now = self.reading.arts.looked.at(&s.read_from().unwrap_or_default());
        match now.filter(|_| s.reading.is_empty()) {
            // Its file may say something else than it did for the run, or be gone.
            Some(Seen::Unread(_)) => s.reading.clone(),
            Some(Seen::Text(says)) => says.clone(),
            now => run.or(now.and_then(Seen::blocks).cloned()).unwrap_or_else(|| s.reading.clone()),
        }
    }
}

/// What a page calls itself: its first heading, or how it begins.
pub(super) fn heading(blocks: &[Block]) -> Option<SharedString> {
    let headings = blocks.iter().filter_map(|b| match b {
        Block::Heading { text, .. } => Some(text.text.clone()),
        _ => None,
    });
    headings.chain(first_lines(blocks, 1)).next()
}

/// The first lines of a text, each as the plain words it holds.
pub(super) fn first_lines(blocks: &[Block], most: usize) -> Vec<SharedString> {
    let says = blocks.iter().filter_map(|b| match b {
        Block::Heading { text, .. } | Block::Paragraph(text) | Block::Item { text, .. } => {
            Some(text.text.clone())
        }
        _ => None,
    });
    says.take(most).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Long texts, each version of which says its number in every line.
    fn says(version: usize) -> String {
        format!("{version}\n").repeat(40_000)
    }

    static TEXTS: std::sync::LazyLock<Vec<Arc<Lined>>> = std::sync::LazyLock::new(|| {
        (0..42).map(|v| Arc::new(Lined::of(Path::new("a.log"), says(v)))).collect()
    });

    static STARTS: std::sync::LazyLock<Vec<Seen>> = std::sync::LazyLock::new(|| {
        TEXTS.iter().map(|of| Seen::Lines(of.clone()).start(Path::new("a.log"))).collect()
    });

    fn version(seen: &Seen) -> usize {
        seen.lines().expect("a text").first(1)[0].parse().unwrap()
    }

    #[derive(Debug, Clone)]
    enum Step {
        Write(usize),
        /// This one is shown large, or none is.
        Front(Option<usize>),
        ReadAgain,
        /// The file shown large is looked at.
        Notice,
        /// One of the answers that are still to come, whichever it is.
        Land(usize),
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            2 => (0usize..2).prop_map(Step::Write),
            2 => prop::option::weighted(0.7, 0usize..2).prop_map(Step::Front),
            1 => Just(Step::ReadAgain),
            2 => Just(Step::Notice),
            5 => (0usize..8).prop_map(Step::Land),
        ]
    }

    fn stamp(version: usize) -> Stamp {
        Stamp(Some((version as u64, std::time::SystemTime::UNIX_EPOCH)))
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

        /// Only the file shown large is held whole. What stands for a file never becomes an older text of it, whatever
        /// order the answers come in, its tile and its page say the same, and once all have come it is what the file holds.
        #[test]
        fn what_stands_is_the_newest_read_and_whole_only_where_it_is_large(steps in prop::collection::vec(step(), 1..40)) {
            let whole = |v: usize| Seen::Lines(TEXTS[v].clone());
            let (mut looked, mut files, mut newest) = (Looked::default(), [1, 1], 1);
            let (mut front, mut of, mut shown) = (None, 1, [0, 0]);
            let mut coming: Vec<(u64, Ask, usize)> = Vec::new();
            let mut left = steps.into_iter();
            loop {
                let step = left.next();
                let ending = step.is_none();
                let todo = match step {
                    Some(step) => vec![step],
                    None => vec![Step::Notice, Step::Land(0)],
                };
                for step in todo {
                    match step {
                        Step::Write(file) => (newest, files[file]) = (newest + 1, newest + 1),
                        Step::Front(to) => front = to,
                        Step::ReadAgain => of += 1,
                        Step::Notice => {
                            if let Some(n) = front {
                                looked.is_now(&n.to_string(), stamp(files[n]));
                            }
                        }
                        Step::Land(which) if !coming.is_empty() => {
                            let (nth, ask, v) = coming.remove(which % coming.len());
                            let (seen, start) = (whole(v), STARTS[v].clone());
                            looked.lands(ask, nth, Found { seen, start, stamp: stamp(v), soon: false });
                        }
                        Step::Land(_) => {}
                    }
                    let ask = |n: usize, all| Ask { source: n.to_string(), what: As::Lines, all };
                    let mut wants = vec![ask(0, false), ask(1, false)];
                    wants.extend(front.map(|n| ask(n, true)));
                    let large = front.map(|n| (n.to_string(), As::Lines));
                    for (nth, ask) in looked.turns(of, wants, large) {
                        let v = files[ask.source.parse::<usize>().unwrap()];
                        coming.push((nth, ask, v));
                    }
                    for (n, shown) in shown.iter_mut().enumerate() {
                        let source = n.to_string();
                        let Some(seen) = looked.at(&source) else { continue };
                        prop_assert!(version(seen) >= *shown, "{} after {}", version(seen), *shown);
                        *shown = version(seen);
                        prop_assert_eq!(version(&looked.seen[&source]), *shown);
                        prop_assert!(looked.seen[&source].goes_on(), "a tile holds how it begins");
                        prop_assert!(seen.goes_on() || front == Some(n), "whole, and not shown large");
                    }
                }
                let read = front.is_none_or(|n| !looked.at(&n.to_string()).is_none_or(Seen::goes_on));
                let noticed = front.is_none_or(|n| shown[n] == files[n]);
                if ending && coming.is_empty() && read && noticed {
                    break;
                }
                prop_assert!(!ending || !coming.is_empty() || !noticed, "nothing is asked, and it is not there");
            }
        }
    }
}
